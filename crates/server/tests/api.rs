//! The front door end to end: boot against a private test schema, sign in,
//! run a command, and check the gates — no session, no version header, no
//! admin role — answer the way a client can act on.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use skwad_app_core::AppPaths;
use skwad_database::Database;
use skwad_server::{auth, router, ServerConfig};
use tower::ServiceExt;

struct Harness {
    app: axum::Router,
    /// Taken by `Drop`, so the pool closes on a plain thread rather than
    /// when the field falls out of scope on the runtime thread.
    state: Option<Arc<skwad_server::ServerState>>,
    workers: Option<skwad_app_core::WorkerPool>,
    _dir: tempfile::TempDir,
}

impl Drop for Harness {
    fn drop(&mut self) {
        // Shutting the workers down and closing the pool both touch the
        // synchronous database client, which must not run on the test's
        // async runtime thread — same reason the boot happens off-thread.
        let workers = self.workers.take();
        let state = self.state.take().expect("dropped once");
        let app = std::mem::replace(&mut self.app, axum::Router::new());
        std::thread::spawn(move || {
            state.core.begin_shutdown();
            if let Some(workers) = workers {
                workers.join();
            }
            drop(app);
            drop(state);
        })
        .join()
        .unwrap();
    }
}

impl Harness {
    fn state(&self) -> &skwad_server::ServerState {
        self.state.as_ref().expect("still alive")
    }

    /// The one media root the server was started with.
    fn media_root(&self) -> &std::path::Path {
        self._dir.path()
    }
}

fn harness() -> Harness {
    harness_with(|_, _| {})
}

/// [`harness`] with the configuration adjusted first. The second argument is
/// the temporary folder that is the server's one media root.
fn harness_with(configure: impl FnOnce(&mut ServerConfig, &std::path::Path) + Send + 'static) -> Harness {
    // The database client is synchronous and drives its own runtime, which
    // cannot be started from inside the test's async runtime — so the boot
    // happens on a plain thread, exactly as `main` does it.
    std::thread::spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        let mut config = ServerConfig {
            library_root: library.clone(),
            machine_settings_file: Some(dir.path().join("machine").join("machine-settings.json")),
            media_roots: vec![dir.path().to_path_buf()],
            // The tests drive the queue themselves; a local AI slot would
            // race the remote worker for the same jobs.
            local_analysis: false,
            ..Default::default()
        };
        configure(&mut config, dir.path());
        let paths = AppPaths::create(&library).unwrap();
        let db = Database::open_test().unwrap();
        let (state, workers) = skwad_server::boot_with(config, paths, db).unwrap();
        let app = router(Arc::clone(&state));
        Harness {
            app,
            state: Some(state),
            workers: Some(workers),
            _dir: dir,
        }
    })
    .join()
    .unwrap()
}

async fn body_json(response: axum::response::Response) -> serde_json::Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(&bytes).to_string()))
    }
}

fn invoke(command: &str, args: serde_json::Value, token: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(format!("/api/invoke/{command}"))
        .header("x-skwad-api", "1")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder.body(Body::from(args.to_string())).unwrap()
}

#[tokio::test]
async fn health_answers_without_a_session_but_hides_details() {
    let h = harness();
    let response = h
        .app
        .clone()
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let json = body_json(response).await;
    assert_eq!(json["apiVersion"], 1);
    let checks = json["checks"].as_array().unwrap();
    assert!(checks.iter().any(|c| c["name"] == "database" && c["ok"] == true));
    assert!(checks.iter().all(|c| c.get("detail").is_none()), "details are for signed-in callers");
}

#[tokio::test]
async fn every_api_call_must_name_its_version() {
    let h = harness();
    let no_header = Request::builder()
        .method("POST")
        .uri("/api/invoke/catalogue_session_status")
        .body(Body::empty())
        .unwrap();
    let response = h.app.clone().oneshot(no_header).await.unwrap();
    assert_eq!(response.status(), StatusCode::UPGRADE_REQUIRED);

    let wrong = Request::builder()
        .method("POST")
        .uri("/api/invoke/catalogue_session_status")
        .header("x-skwad-api", "99")
        .body(Body::empty())
        .unwrap();
    let response = h.app.clone().oneshot(wrong).await.unwrap();
    assert_eq!(response.status(), StatusCode::UPGRADE_REQUIRED);
    let json = body_json(response).await;
    assert!(json["message"].as_str().unwrap().contains("version 99"));
}

#[tokio::test]
async fn sign_in_hands_out_a_session_that_gates_everything_else() {
    let h = harness();

    // Signed out: the public command works, the rest is refused.
    let status = h
        .app
        .clone()
        .oneshot(invoke("catalogue_session_status", serde_json::Value::Null, None))
        .await
        .unwrap();
    assert_eq!(status.status(), StatusCode::OK);
    assert_eq!(body_json(status).await["authenticatedOnce"], false);

    let refused = h
        .app
        .clone()
        .oneshot(invoke("list_shoots", serde_json::Value::Null, None))
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);

    // An account, created the way a headless box gets its first one.
    let auth_path = h.state().auth_dir.join("credentials.json");
    skwad_app_core::api::catalogue::upsert_user(
        &auth_path,
        "editor@example.com",
        "Editor",
        "correct horse battery",
        skwad_app_core::api::UserRole::Member,
    )
    .unwrap();

    let wrong = h
        .app
        .clone()
        .oneshot(invoke(
            "sign_in_skwad",
            serde_json::json!({ "email": "editor@example.com", "password": "nope" }),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);

    let signed_in = h
        .app
        .clone()
        .oneshot(invoke(
            "sign_in_skwad",
            serde_json::json!({ "email": "editor@example.com", "password": "correct horse battery" }),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(signed_in.status(), StatusCode::OK);
    let cookie = signed_in
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(cookie.starts_with(&format!("{}=", auth::COOKIE_NAME)), "{cookie}");
    let token = signed_in
        .headers()
        .get(auth::SESSION_HEADER)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let json = body_json(signed_in).await;
    assert_eq!(json["authenticatedOnce"], true);
    assert_eq!(json["email"], "editor@example.com");

    // The token opens the door — as a bearer header…
    let shoots = h
        .app
        .clone()
        .oneshot(invoke("list_shoots", serde_json::Value::Null, Some(&token)))
        .await
        .unwrap();
    assert_eq!(shoots.status(), StatusCode::OK);
    assert_eq!(body_json(shoots).await, serde_json::json!([]));

    // …and as the cookie, which is what `<img>` and `EventSource` send.
    let with_cookie = Request::builder()
        .method("POST")
        .uri("/api/invoke/catalogue_session_status")
        .header("x-skwad-api", "1")
        .header(header::COOKIE, format!("{}={token}", auth::COOKIE_NAME))
        .body(Body::empty())
        .unwrap();
    let response = h.app.clone().oneshot(with_cookie).await.unwrap();
    assert_eq!(body_json(response).await["authenticatedOnce"], true);

    // Bad arguments are the caller's problem, not a crash.
    let bad = h
        .app
        .clone()
        .oneshot(invoke("get_shoot", serde_json::json!({ "shootId": "seven" }), Some(&token)))
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    // A member cannot wipe everyone's embeddings.
    let forbidden = h
        .app
        .clone()
        .oneshot(invoke("clear_all_embeddings", serde_json::Value::Null, Some(&token)))
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    // Media needs the session too, and answers 404 for an unknown id rather
    // than leaking whether anything exists.
    let media = Request::builder()
        .uri("/media/thumb/1")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = h.app.clone().oneshot(media).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let anonymous = Request::builder().uri("/media/thumb/1").body(Body::empty()).unwrap();
    assert_eq!(h.app.clone().oneshot(anonymous).await.unwrap().status(), StatusCode::UNAUTHORIZED);

    // Signing out revokes the token.
    let out = h
        .app
        .clone()
        .oneshot(invoke("sign_out_skwad", serde_json::Value::Null, Some(&token)))
        .await
        .unwrap();
    assert_eq!(out.status(), StatusCode::OK);
    let after = h
        .app
        .clone()
        .oneshot(invoke("list_shoots", serde_json::Value::Null, Some(&token)))
        .await
        .unwrap();
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_administrator_may_run_maintenance_and_it_is_audited() {
    let h = harness();
    let auth_path = h.state().auth_dir.join("credentials.json");
    skwad_app_core::api::catalogue::upsert_user(
        &auth_path,
        "admin@example.com",
        "Admin",
        "correct horse battery",
        skwad_app_core::api::UserRole::Admin,
    )
    .unwrap();
    let signed_in = h
        .app
        .clone()
        .oneshot(invoke(
            "sign_in_skwad",
            serde_json::json!({ "email": "admin@example.com", "password": "correct horse battery" }),
            None,
        ))
        .await
        .unwrap();
    let token = signed_in.headers().get(auth::SESSION_HEADER).unwrap().to_str().unwrap().to_string();

    let cleared = h
        .app
        .clone()
        .oneshot(invoke("clear_all_embeddings", serde_json::Value::Null, Some(&token)))
        .await
        .unwrap();
    assert_eq!(cleared.status(), StatusCode::OK);

    let logs = h
        .app
        .clone()
        .oneshot(invoke("recent_logs", serde_json::json!({ "shootId": null, "limit": 20 }), Some(&token)))
        .await
        .unwrap();
    let entries = body_json(logs).await;
    assert!(
        entries
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "admin_action" && e["detail"].as_str().unwrap().contains("admin@example.com ran clear_all_embeddings")),
        "{entries}"
    );
}

// --- worker machines -------------------------------------------------------------

fn machine_request(method: &str, uri: &str, machine_token: &str, lease: Option<&str>, body: Body) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-skwad-api", "1")
        .header(header::CONTENT_TYPE, "application/json")
        .header(skwad_app_core::work_api::MACHINE_TOKEN_HEADER, machine_token);
    if let Some(lease) = lease {
        builder = builder.header(skwad_app_core::work_api::LEASE_TOKEN_HEADER, lease);
    }
    builder.body(body).unwrap()
}

/// The database client is synchronous; anything that touches it from a test
/// runs on a plain thread, as the harness itself does.
fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(f).join().unwrap()
}

#[tokio::test]
async fn a_worker_machine_claims_computes_and_delivers_through_the_work_routes() {
    use skwad_database::models::{JobKind, MediaType, NewMedia, ProcessingStatus};
    use skwad_database::repo::{faces, jobs, media as media_repo, shoots};

    let h = harness();
    let auth_path = h.state().auth_dir.join("credentials.json");
    for (email, role) in [
        ("admin@example.com", skwad_app_core::api::UserRole::Admin),
        ("editor@example.com", skwad_app_core::api::UserRole::Member),
    ] {
        skwad_app_core::api::catalogue::upsert_user(&auth_path, email, "Someone", "correct horse battery", role).unwrap();
    }
    let sign_in = |email: &'static str| {
        let app = h.app.clone();
        async move {
            let response = app
                .oneshot(invoke(
                    "sign_in_skwad",
                    serde_json::json!({ "email": email, "password": "correct horse battery" }),
                    None,
                ))
                .await
                .unwrap();
            response.headers().get(auth::SESSION_HEADER).unwrap().to_str().unwrap().to_string()
        }
    };
    let admin = sign_in("admin@example.com").await;
    let editor = sign_in("editor@example.com").await;

    // The server's model pair: content, not names, is what a worker matches.
    let models_dir = h.state().core.paths.models.clone();
    std::fs::write(models_dir.join("scrfd_test.onnx"), b"detector bytes").unwrap();
    std::fs::write(models_dir.join("arcface_test.onnx"), b"embedder bytes").unwrap();

    // Enrolment is an administrator act.
    let refused = h
        .app
        .clone()
        .oneshot(invoke("enrol_machine", serde_json::json!({ "name": "Laptop", "machineId": "laptop-1" }), Some(&editor)))
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let enrolled = h
        .app
        .clone()
        .oneshot(invoke("enrol_machine", serde_json::json!({ "name": "Laptop", "machineId": "laptop-1" }), Some(&admin)))
        .await
        .unwrap();
    assert_eq!(enrolled.status(), StatusCode::OK);
    let enrolled = body_json(enrolled).await;
    let machine_token = enrolled["token"].as_str().unwrap().to_string();
    assert_eq!(enrolled["machine"]["id"], "laptop-1");

    // Worker routes take the machine token and nothing else.
    let anonymous = Request::builder()
        .uri("/api/work/settings")
        .header("x-skwad-api", "1")
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(h.app.clone().oneshot(anonymous).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    let settings = h
        .app
        .clone()
        .oneshot(machine_request("GET", "/api/work/settings", &machine_token, None, Body::empty()))
        .await
        .unwrap();
    assert_eq!(settings.status(), StatusCode::OK);
    let settings = body_json(settings).await;
    let detector_hash = settings["detectorHash"].as_str().unwrap().to_string();
    let embedder_hash = settings["embedderHash"].as_str().unwrap().to_string();
    assert!(settings["settings"].is_object());

    let models = body_json(
        h.app
            .clone()
            .oneshot(machine_request("GET", "/api/models", &machine_token, None, Body::empty()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(models["models"].as_array().unwrap().len(), 2);
    let model_file = h
        .app
        .clone()
        .oneshot(machine_request("GET", &format!("/api/models/{embedder_hash}"), &machine_token, None, Body::empty()))
        .await
        .unwrap();
    assert_eq!(model_file.status(), StatusCode::OK);
    assert_eq!(model_file.into_body().collect().await.unwrap().to_bytes().as_ref(), b"embedder bytes");

    // Three photos waiting for analysis, indexed and with real bytes.
    let source_dir = h.state().core.paths.root.join("shoot");
    std::fs::create_dir_all(&source_dir).unwrap();
    let core = Arc::clone(&h.state().core);
    let source = source_dir.clone();
    let (shoot_id, media_ids) = on_thread(move || {
        let mut conn = core.db.conn().unwrap();
        let shoot = shoots::create(&mut conn, "Match day", &source.to_string_lossy()).unwrap();
        let mut ids = Vec::new();
        for name in ["a.jpg", "b.jpg", "c.jpg"] {
            let path = source.join(name);
            std::fs::write(&path, format!("bytes of {name}")).unwrap();
            let id = media_repo::upsert(
                &mut conn,
                &NewMedia {
                    shoot_id: shoot.id,
                    path: path.to_string_lossy().into_owned(),
                    filename: name.into(),
                    media_type: MediaType::Photo,
                    extension: "jpg".into(),
                    file_size: 1,
                    content_key: format!("key-{name}"),
                    captured_at: None,
                    normalized_relative_path: None,
                },
            )
            .unwrap();
            media_repo::set_status(&mut conn, id, ProcessingStatus::Thumbnailed, None).unwrap();
            jobs::enqueue(&mut conn, shoot.id, JobKind::AnalysePhoto, Some(id), 300, None).unwrap();
            ids.push(id);
        }
        // A finishing stage the remote lane must never hand out.
        jobs::enqueue(&mut conn, shoot.id, JobKind::Albums, None, 500, None).unwrap();
        (shoot.id, ids)
    });

    // Wrong models: refused, so foreign vectors never reach the library.
    let mismatched = serde_json::json!({ "capabilities": {
        "appVersion": "test", "gpu": null, "detectorHash": detector_hash, "embedderHash": "different",
        "aiWorkers": 1, "onBattery": false } });
    let refused = h
        .app
        .clone()
        .oneshot(machine_request("POST", "/api/work/claim", &machine_token, None, Body::from(mismatched.to_string())))
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::CONFLICT);

    let capabilities = serde_json::json!({ "capabilities": {
        "appVersion": "test", "gpu": "DirectML", "detectorHash": detector_hash, "embedderHash": embedder_hash,
        "aiWorkers": 2, "onBattery": false } });
    let claim = || {
        let app = h.app.clone();
        let body = capabilities.to_string();
        let token = machine_token.clone();
        async move {
            let response = app
                .oneshot(machine_request("POST", "/api/work/claim", &token, None, Body::from(body)))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            body_json(response).await
        }
    };

    // --- job one: computed and delivered ---
    let first = claim().await;
    let job = &first["job"];
    assert!(job.is_object(), "{first}");
    assert_eq!(job["job"]["kind"], "analysePhoto");
    assert_eq!(job["job"]["owner"], "laptop-1");
    assert_eq!(job["media"]["id"], media_ids[0]);
    assert!(job["clientPath"].is_null(), "no share mapping on this shoot");
    let job_id = job["job"]["id"].as_i64().unwrap();
    let lease = job["job"]["leaseToken"].as_str().unwrap().to_string();

    let beat = body_json(
        h.app
            .clone()
            .oneshot(machine_request(
                "POST",
                &format!("/api/work/{job_id}/heartbeat"),
                &machine_token,
                None,
                Body::from(serde_json::json!({ "token": lease }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(beat["status"], "alive");

    // The bytes, for a worker that cannot see the share.
    let original = h
        .app
        .clone()
        .oneshot(machine_request("GET", &format!("/api/work/{job_id}/original"), &machine_token, Some(&lease), Body::empty()))
        .await
        .unwrap();
    assert_eq!(original.status(), StatusCode::OK);
    assert_eq!(original.into_body().collect().await.unwrap().to_bytes().as_ref(), b"bytes of a.jpg");
    let wrong_lease = h
        .app
        .clone()
        .oneshot(machine_request("GET", &format!("/api/work/{job_id}/original"), &machine_token, Some("nope"), Body::empty()))
        .await
        .unwrap();
    assert_eq!(wrong_lease.status(), StatusCode::CONFLICT);

    let frame = h
        .app
        .clone()
        .oneshot(machine_request(
            "POST",
            &format!("/api/work/{job_id}/artifact?t=1.5"),
            &machine_token,
            Some(&lease),
            Body::from(vec![0xFF, 0xD8, 0xFF, 0xD9]),
        ))
        .await
        .unwrap();
    assert_eq!(frame.status(), StatusCode::NO_CONTENT);
    assert!(
        h.state().core.video_frames.read("key-a.jpg", 1.5).unwrap().is_none(),
        "an uploaded frame waits for the result to commit"
    );

    let output = serde_json::json!({
        "token": lease,
        "output": {
            "orientation": null,
            "faces": [{ "bbox": { "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.3 }, "landmarks": null,
                        "detectionConfidence": 0.93, "embedding": null, "quality": 0.7, "frameTime": null }],
            "sampleTimes": [],
            "skipped": null,
            "embedderKey": embedder_hash,
            "framesAnalysed": 1
        }
    });
    let delivered = body_json(
        h.app
            .clone()
            .oneshot(machine_request("POST", &format!("/api/work/{job_id}/result"), &machine_token, None, Body::from(output.to_string())))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(delivered["settled"], true);
    assert!(
        h.state().core.video_frames.read("key-a.jpg", 1.5).unwrap().is_some(),
        "and is cached once it has"
    );
    let core = Arc::clone(&h.state().core);
    let media_a = media_ids[0];
    let (face_count, model_key, job_state, media_status) = on_thread(move || {
        let mut conn = core.db.conn().unwrap();
        let faces = faces::for_media(&mut conn, media_a).unwrap();
        let job = jobs::get_by_id(&mut conn, job_id).unwrap().unwrap();
        let media = media_repo::get_by_id(&mut conn, media_a).unwrap().unwrap();
        (faces.len(), faces[0].model_key.clone(), job.state, media.processing_status)
    });
    assert_eq!(face_count, 1);
    assert_eq!(model_key.as_deref(), Some(embedder_hash.as_str()));
    assert_eq!(job_state, "done");
    assert_eq!(media_status, "analysed");

    // A second delivery of the same job is refused: the lease is gone.
    let again = h
        .app
        .clone()
        .oneshot(machine_request("POST", &format!("/api/work/{job_id}/result"), &machine_token, None, Body::from(output.to_string())))
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::CONFLICT);

    // --- job two: failed on the worker ---
    let second = claim().await;
    let job_id = second["job"]["job"]["id"].as_i64().unwrap();
    let lease = second["job"]["job"]["leaseToken"].as_str().unwrap().to_string();
    let failed = body_json(
        h.app
            .clone()
            .oneshot(machine_request(
                "POST",
                &format!("/api/work/{job_id}/fail"),
                &machine_token,
                None,
                Body::from(serde_json::json!({ "token": lease, "error": "decode failed" }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(failed["state"], "queued", "first failure goes back for a retry");

    // --- job three: blocked on the worker, handed back with the reason ---
    let third = claim().await;
    let job_id = third["job"]["job"]["id"].as_i64().unwrap();
    let lease = third["job"]["job"]["leaseToken"].as_str().unwrap().to_string();
    let released = body_json(
        h.app
            .clone()
            .oneshot(machine_request(
                "POST",
                &format!("/api/work/{job_id}/release"),
                &machine_token,
                None,
                Body::from(serde_json::json!({ "token": lease, "blocked": "FFmpeg is not installed" }).to_string()),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(released["settled"], true);
    let blockage = h.state().core.blockage(shoot_id).expect("recorded against the shoot");
    assert_eq!(blockage.machine.as_deref(), Some("Laptop"));
    assert_eq!(blockage.describe(), "Laptop: FFmpeg is not installed");

    // The roster shows the machine and what it did.
    let roster = body_json(
        h.app
            .clone()
            .oneshot(invoke("list_machines", serde_json::Value::Null, Some(&editor)))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(roster[0]["id"], "laptop-1");
    assert_eq!(roster[0]["completed"], 1);
    assert_eq!(roster[0]["capabilities"]["gpu"], "DirectML");
    assert!(roster[0]["lastSeen"].is_string());

    // Revoked: the token stops working at the next call.
    let revoked = h
        .app
        .clone()
        .oneshot(invoke("revoke_machine", serde_json::json!({ "machineId": "laptop-1" }), Some(&admin)))
        .await
        .unwrap();
    assert_eq!(body_json(revoked).await, serde_json::json!(true));
    let after = h
        .app
        .clone()
        .oneshot(machine_request("POST", "/api/work/claim", &machine_token, None, Body::from(capabilities.to_string())))
        .await
        .unwrap();
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
}

// --- the three audit findings ----------------------------------------------------

const SEED_ADMIN: &str = "naresh.nallamothu@tesseractesports.com";
const SEED_MEMBER: &str = "yash.patle@tesseractesports.com";
/// Public: it is in this repository's history. Nothing may accept it.
const RETIRED_SEED_PASSWORD: &str = "Tess@123";

fn add_user(h: &Harness, email: &str, password: &str, role: skwad_app_core::api::UserRole) {
    let auth_path = h.state().auth_dir.join("credentials.json");
    skwad_app_core::api::catalogue::upsert_user(&auth_path, email, "Person", password, role).unwrap();
}

async fn sign_in(h: &Harness, email: &str, password: &str) -> axum::response::Response {
    h.app
        .clone()
        .oneshot(invoke(
            "sign_in_skwad",
            serde_json::json!({ "email": email, "password": password }),
            None,
        ))
        .await
        .unwrap()
}

async fn token_for(h: &Harness, email: &str, password: &str) -> String {
    let response = sign_in(h, email, password).await;
    assert_eq!(response.status(), StatusCode::OK);
    response
        .headers()
        .get(auth::SESSION_HEADER)
        .expect("a session")
        .to_str()
        .unwrap()
        .to_string()
}

/// Finding 1. What the audit did against a running server: sign in to an
/// account nobody has claimed with the password every seeded account shared,
/// set a new password for it, and come away with its session.
#[tokio::test]
async fn an_unclaimed_account_cannot_be_taken_over_with_the_old_shared_password() {
    let h = harness();

    for email in [SEED_ADMIN, SEED_MEMBER] {
        let response = sign_in(&h, email, RETIRED_SEED_PASSWORD).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{email}");
        assert!(response.headers().get(auth::SESSION_HEADER).is_none());

        let claim = h
            .app
            .clone()
            .oneshot(invoke(
                "change_initial_password",
                serde_json::json!({
                    "email": email,
                    "currentPassword": RETIRED_SEED_PASSWORD,
                    "newPassword": "chosen-by-a-stranger",
                }),
                None,
            ))
            .await
            .unwrap();
        assert_eq!(claim.status(), StatusCode::BAD_REQUEST, "{email}");
        assert!(claim.headers().get(auth::SESSION_HEADER).is_none());
        assert!(claim.headers().get(header::SET_COOKIE).is_none());

        // And the stranger's password did not take.
        let after = sign_in(&h, email, "chosen-by-a-stranger").await;
        assert_eq!(after.status(), StatusCode::BAD_REQUEST, "{email}");
    }
}

/// Finding 1, the other half: the person who runs the server can still get
/// in, with a password that exists only in a file beside the credentials.
#[tokio::test]
async fn the_first_administrator_gets_in_with_the_one_time_password_file() {
    let h = harness();
    let file = h.state().auth_dir.join("first-admin-password.txt");
    let text = std::fs::read_to_string(&file).expect("the one-time password file");
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .map(|value| value.trim().to_string())
            .unwrap()
    };
    assert_eq!(field("email:"), SEED_ADMIN);
    let one_time = field("password:");
    assert_ne!(one_time, RETIRED_SEED_PASSWORD);

    // It is a temporary password: no session until it has been replaced.
    let first = sign_in(&h, SEED_ADMIN, &one_time).await;
    assert_eq!(first.status(), StatusCode::OK);
    assert!(first.headers().get(auth::SESSION_HEADER).is_none());
    assert_eq!(body_json(first).await["passwordChangeRequired"], true);

    // It opens the administrator and nobody else.
    assert_eq!(sign_in(&h, SEED_MEMBER, &one_time).await.status(), StatusCode::BAD_REQUEST);

    let claimed = h
        .app
        .clone()
        .oneshot(invoke(
            "change_initial_password",
            serde_json::json!({
                "email": SEED_ADMIN,
                "currentPassword": one_time,
                "newPassword": "the-admins-own-password",
            }),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(claimed.status(), StatusCode::OK);
    let token = claimed.headers().get(auth::SESSION_HEADER).unwrap().to_str().unwrap().to_string();
    assert!(!file.exists(), "the one-time password file outlived its password");

    // A new account has to be given a password; there is no default one.
    let no_password = h
        .app
        .clone()
        .oneshot(invoke(
            "create_local_user",
            serde_json::json!({ "user": {
                "email": "new@example.com", "displayName": "New", "role": "member", "password": null
            } }),
            Some(&token),
        ))
        .await
        .unwrap();
    assert_eq!(no_password.status(), StatusCode::BAD_REQUEST);
    assert!(body_json(no_password).await["message"].as_str().unwrap().contains("temporary password"));

    let created = h
        .app
        .clone()
        .oneshot(invoke(
            "create_local_user",
            serde_json::json!({ "user": {
                "email": "new@example.com", "displayName": "New", "role": "member", "password": "handed-over-once"
            } }),
            Some(&token),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    assert_eq!(sign_in(&h, "new@example.com", RETIRED_SEED_PASSWORD).await.status(), StatusCode::BAD_REQUEST);
}

/// Finding 2.
#[tokio::test]
async fn wrong_passwords_are_cut_off_after_a_few_tries() {
    let h = harness();
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    add_user(&h, "other@example.com", "another password", skwad_app_core::api::UserRole::Member);

    let limit = skwad_app_core::throttle::Policy::SIGN_IN.max_failures;
    for attempt in 0..limit {
        let wrong = sign_in(&h, "editor@example.com", &format!("guess-{attempt}")).await;
        assert_eq!(wrong.status(), StatusCode::BAD_REQUEST, "attempt {attempt}");
    }

    // Now even the right password is refused, by either door that checks one.
    let locked = sign_in(&h, "editor@example.com", "correct horse battery").await;
    assert_eq!(locked.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(locked.headers().get(auth::SESSION_HEADER).is_none());
    assert!(body_json(locked).await["message"].as_str().unwrap().contains("try again in"));

    let by_change = h
        .app
        .clone()
        .oneshot(invoke(
            "change_initial_password",
            serde_json::json!({
                "email": "Editor@Example.com",
                "currentPassword": "correct horse battery",
                "newPassword": "something-else-entirely",
            }),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(by_change.status(), StatusCode::TOO_MANY_REQUESTS);

    // Somebody else signing in is not affected.
    assert_eq!(sign_in(&h, "other@example.com", "another password").await.status(), StatusCode::OK);
}

/// A NAS login is handed to Windows only for a share that holds a media root,
/// and only by somebody signed in. Neither refusal reaches Windows.
#[tokio::test]
async fn a_nas_login_is_refused_for_a_share_outside_the_media_roots() {
    let h = harness();
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;
    let login = serde_json::json!({ "host": "10.9.8.7", "share": "elsewhere", "username": "u", "password": "p" });

    let anonymous = h.app.clone().oneshot(invoke("connect_share", login.clone(), None)).await.unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    let outside = h.app.clone().oneshot(invoke("connect_share", login, Some(&token))).await.unwrap();
    assert_eq!(outside.status(), StatusCode::FORBIDDEN);
    let message = body_json(outside).await["message"].as_str().unwrap().to_string();
    assert!(message.contains(r"\\10.9.8.7\elsewhere"), "{message}");
}

/// Finding 3. The media roots confine the command, not only the picker.
#[tokio::test]
async fn a_shoot_cannot_be_made_from_a_folder_outside_the_media_roots() {
    let h = harness();
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;

    let inside = h.media_root().join("shoots").join("day-1");
    std::fs::create_dir_all(&inside).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("roster.csv"), "name,team\nA,B\n").unwrap();

    let create = |source: String| {
        invoke(
            "create_shoot",
            serde_json::json!({ "name": "Day 1", "sourcePath": source }),
            Some(&token),
        )
    };

    let outside = h.app.clone().oneshot(create(elsewhere.path().to_string_lossy().into_owned())).await.unwrap();
    assert_eq!(outside.status(), StatusCode::FORBIDDEN);

    // Out of the root by `..`, whatever is on the other side.
    let escape = inside.join("..").join("..").join("..");
    let climbed = h.app.clone().oneshot(create(escape.to_string_lossy().into_owned())).await.unwrap();
    assert_eq!(climbed.status(), StatusCode::FORBIDDEN);

    let shoots = h
        .app
        .clone()
        .oneshot(invoke("list_shoots", serde_json::Value::Null, Some(&token)))
        .await
        .unwrap();
    assert_eq!(body_json(shoots).await, serde_json::json!([]), "a refused shoot was created anyway");

    // The same goes for the other commands that read a path they are given.
    let roster = h
        .app
        .clone()
        .oneshot(invoke(
            "preview_roster_file",
            serde_json::json!({ "path": elsewhere.path().join("roster.csv").to_string_lossy() }),
            Some(&token),
        ))
        .await
        .unwrap();
    assert_eq!(roster.status(), StatusCode::FORBIDDEN);

    // Inside the root it works, and the shoot records the plain spelling.
    let roundabout = inside.join("..").join("day-1");
    let made = h.app.clone().oneshot(create(roundabout.to_string_lossy().into_owned())).await.unwrap();
    assert_eq!(made.status(), StatusCode::OK);
    let shoot = body_json(made).await;
    let recorded = shoot["sourcePath"].as_str().unwrap();
    assert!(recorded.ends_with("day-1") && !recorded.contains(".."), "{recorded}");
}

// --- what the first round of fixes left open -------------------------------------

/// Task 12. A desktop that never heard back about a card's shoot asks again with the same batch.
#[tokio::test]
async fn a_card_batch_asked_for_twice_is_one_shoot_with_one_scan() {
    let h = harness();
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;

    let folder = h.media_root().join("ingest").join("0198a1b2-0000-7000-8000-000000000001");
    std::fs::create_dir_all(&folder).unwrap();
    let ask = |name: &str| {
        serde_json::json!({
            "name": name,
            "sourcePath": folder.to_string_lossy(),
            "ingestBatchId": "0198a1b2-0000-7000-8000-000000000001",
        })
    };

    let (status, first) = call(&h, "create_shoot", ask("Finals card 1"), &token).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, again) = call(&h, "create_shoot", ask("Finals card 1"), &token).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["id"], first["id"], "the repeat is given the shoot the first call made");

    let (_, shoots) = call(&h, "list_shoots", serde_json::Value::Null, &token).await;
    assert_eq!(shoots.as_array().unwrap().len(), 1, "{shoots}");

    let shoot_id = first["id"].as_i64().unwrap();
    let core = Arc::clone(&h.state().core);
    let scans: i64 = on_thread(move || {
        use skwad_database::Db as _;
        let mut conn = core.db.conn().unwrap();
        conn.row_one(
            "SELECT count(*) FROM jobs WHERE shoot_id = $1 AND kind = 'scan'",
            skwad_database::params![shoot_id],
        )
        .unwrap()
        .get(0)
    });
    assert_eq!(scans, 1, "the repeat queued nothing");

    // The same folder added by hand, with no batch, is still a shoot of its own.
    let by_hand = serde_json::json!({ "name": "By hand", "sourcePath": folder.to_string_lossy() });
    let (status, other) = call(&h, "create_shoot", by_hand, &token).await;
    assert_eq!(status, StatusCode::OK, "{other}");
    assert_ne!(other["id"], first["id"]);
}

/// The Start button on a loaded folder is only for a folder that is waiting.
#[tokio::test]
async fn start_processing_needs_a_session_and_a_folder_that_is_waiting() {
    let h = harness();
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;

    let folder = h.media_root().join("loaded");
    std::fs::create_dir_all(&folder).unwrap();
    // Made the way an older desktop makes it: no hold, so analysis is never waiting.
    let by_hand = serde_json::json!({ "name": "Old way", "sourcePath": folder.to_string_lossy() });
    let (status, shoot) = call(&h, "create_shoot", by_hand, &token).await;
    assert_eq!(status, StatusCode::OK, "{shoot}");
    let args = serde_json::json!({ "shootId": shoot["id"] });

    let anonymous = h.app.clone().oneshot(invoke("start_processing", args.clone(), None)).await.unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    let (status, refused) = call(&h, "start_processing", args, &token).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert!(refused["message"].as_str().unwrap().contains("not waiting"), "{refused}");
}

fn get(uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header("x-skwad-api", "1")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

/// Export options as the client sends them; only the destination matters here.
fn export_options() -> serde_json::Value {
    serde_json::json!({
        "mode": "groups", "groupIds": null, "splitPhotosVideos": true, "includeUnidentified": true,
        "personIds": null, "preserveMetadata": true, "existing": "skip", "includeMultiPlayer": false,
        "includeGroupSize": false, "writeManifest": true
    })
}

/// What the real listener attaches to every request: where it came from.
fn from_address(mut request: Request<Body>, address: &str) -> Request<Body> {
    let peer = std::net::SocketAddr::new(address.parse().unwrap(), 40_000);
    request.extensions_mut().insert(axum::extract::ConnectInfo(peer));
    request
}

/// A server that listens on the network and was never told which folders it
/// may open does not open any. On loopback the same configuration stays open,
/// which is what `sign_in_hands_out_a_session…` and the rest already run on.
#[tokio::test]
async fn a_network_server_without_media_roots_opens_no_folder_for_anyone() {
    let h = harness_with(|config, _| {
        config.bind = "0.0.0.0:8420".parse().unwrap();
        config.media_roots.clear();
    });
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_string_lossy().into_owned();

    let roots = h.app.clone().oneshot(get("/api/fs/roots", &token)).await.unwrap();
    assert_eq!(roots.status(), StatusCode::BAD_REQUEST);
    let message = body_json(roots).await["message"].as_str().unwrap().to_string();
    assert!(message.contains("SKWAD_SERVER_MEDIA_ROOTS"), "{message}");

    let query = format!("/api/fs/list?path={}", path.replace('\\', "%5C").replace(':', "%3A").replace(' ', "%20"));
    let list = h.app.clone().oneshot(get(&query, &token)).await.unwrap();
    assert_eq!(list.status(), StatusCode::BAD_REQUEST);

    let shoot = h
        .app
        .clone()
        .oneshot(invoke(
            "create_shoot",
            serde_json::json!({ "name": "Day 1", "sourcePath": path }),
            Some(&token),
        ))
        .await
        .unwrap();
    assert_eq!(shoot.status(), StatusCode::BAD_REQUEST);
    assert!(body_json(shoot).await["message"].as_str().unwrap().contains("SKWAD_SERVER_MEDIA_ROOTS"));

    let export = h
        .app
        .clone()
        .oneshot(invoke(
            "start_export",
            serde_json::json!({ "shootId": 1, "destination": path, "options": export_options() }),
            Some(&token),
        ))
        .await
        .unwrap();
    assert_eq!(export.status(), StatusCode::BAD_REQUEST);

    let shoots = h
        .app
        .clone()
        .oneshot(invoke("list_shoots", serde_json::Value::Null, Some(&token)))
        .await
        .unwrap();
    assert_eq!(body_json(shoots).await, serde_json::json!([]));
}

/// An export is a write. It goes inside the output roots or it does not go.
#[tokio::test]
async fn an_export_cannot_be_written_outside_the_output_roots() {
    let h = harness_with(|config, dir| {
        std::fs::create_dir_all(dir.join("sorted")).unwrap();
        config.media_roots = vec![dir.join("shoots")];
        config.output_roots = vec![dir.join("sorted")];
    });
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;

    let source = h.media_root().join("shoots").join("day-1");
    std::fs::create_dir_all(&source).unwrap();
    let made = h
        .app
        .clone()
        .oneshot(invoke(
            "create_shoot",
            serde_json::json!({ "name": "Day 1", "sourcePath": source.to_string_lossy() }),
            Some(&token),
        ))
        .await
        .unwrap();
    assert_eq!(made.status(), StatusCode::OK);
    let shoot_id = body_json(made).await["id"].as_i64().unwrap();

    let elsewhere = tempfile::tempdir().unwrap();
    let export = |command: &str, destination: &std::path::Path| {
        invoke(
            command,
            serde_json::json!({ "shootId": shoot_id, "destination": destination.to_string_lossy(), "options": export_options() }),
            Some(&token),
        )
    };

    let sorted = h.media_root().join("sorted");
    let refused = [
        elsewhere.path().join("exported"),
        elsewhere.path().to_path_buf(),
        // A media root is somewhere to read from, not to write to, once output roots exist.
        h.media_root().join("shoots").join("exported"),
        sorted.join("..").join("library").join("auth"),
        sorted.join("not-yet").join("..").join("..").join("library"),
    ];
    for destination in &refused {
        for command in ["preview_export", "start_export"] {
            let response = h.app.clone().oneshot(export(command, destination)).await.unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{command} to {destination:?}");
        }
    }
    assert!(!elsewhere.path().join("exported").exists(), "a refused export wrote something");
    assert!(std::fs::read_dir(elsewhere.path()).unwrap().next().is_none());

    // Inside the output root, to a folder that does not exist yet, the check lets it through.
    let allowed = h
        .app
        .clone()
        .oneshot(export("preview_export", &sorted.join("day-1").join("by-player")))
        .await
        .unwrap();
    assert_ne!(allowed.status(), StatusCode::FORBIDDEN);
    assert_eq!(allowed.status(), StatusCode::OK, "{}", body_json(allowed).await);
}

/// The per-account limit stops many guesses at one account. This stops a few
/// guesses at each of many accounts from one place.
#[tokio::test]
async fn one_address_guessing_at_many_accounts_is_cut_off() {
    let h = harness();
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let guess = |n: u32, address: &str| {
        from_address(
            invoke(
                "sign_in_skwad",
                serde_json::json!({ "email": format!("person-{n}@example.com"), "password": "Winter2026!" }),
                None,
            ),
            address,
        )
    };
    let real = |address: &str| {
        from_address(
            invoke(
                "sign_in_skwad",
                serde_json::json!({ "email": "editor@example.com", "password": "correct horse battery" }),
                None,
            ),
            address,
        )
    };

    let limit = skwad_server::SIGN_IN_BY_ADDRESS.max_failures;
    for n in 0..limit {
        // A different account every time, so no account's own limit is reached.
        let wrong = h.app.clone().oneshot(guess(n, "203.0.113.7")).await.unwrap();
        assert_eq!(wrong.status(), StatusCode::BAD_REQUEST, "guess {n}");
    }
    let cut_off = h.app.clone().oneshot(guess(limit, "203.0.113.7")).await.unwrap();
    assert_eq!(cut_off.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(body_json(cut_off).await["message"].as_str().unwrap().contains("network address"));

    // The address is locked, not the accounts: a real sign-in from there waits too…
    assert_eq!(h.app.clone().oneshot(real("203.0.113.7")).await.unwrap().status(), StatusCode::TOO_MANY_REQUESTS);
    // …in either spelling of the same address…
    assert_eq!(
        h.app.clone().oneshot(real("::ffff:203.0.113.7")).await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    // …while the same person signs in from anywhere else.
    assert_eq!(h.app.clone().oneshot(real("203.0.113.8")).await.unwrap().status(), StatusCode::OK);

    // This machine itself is never limited by address.
    for n in 0..limit + 5 {
        let local = h.app.clone().oneshot(guess(1000 + n, "127.0.0.1")).await.unwrap();
        assert_eq!(local.status(), StatusCode::BAD_REQUEST, "local guess {n}");
    }
}

// --- server and client: Premiere per person, export folders --------------------------

/// Each person's "Send to Premiere" jobs reach their own panel and nobody
/// else's, and the panel's three questions are answered by the server.
#[tokio::test]
async fn premiere_jobs_and_projects_belong_to_the_person_who_asks() {
    let h = harness();
    let auth_path = h.state().auth_dir.join("credentials.json");
    let a_id = skwad_app_core::api::catalogue::upsert_user(
        &auth_path,
        "editor-a@example.com",
        "Editor A",
        "correct horse battery",
        skwad_app_core::api::UserRole::Member,
    )
    .unwrap();
    add_user(&h, "editor-b@example.com", "another password", skwad_app_core::api::UserRole::Member);
    let a = token_for(&h, "editor-a@example.com", "correct horse battery").await;
    let b = token_for(&h, "editor-b@example.com", "another password").await;

    h.state().core.enqueue_premiere_job(&a_id, "A's send".into(), None, vec![]);

    let ask = |command: &str, token: &str| invoke(command, serde_json::json!({}), Some(token));
    let b_jobs = body_json(h.app.clone().oneshot(ask("take_premiere_jobs", &b)).await.unwrap()).await;
    assert_eq!(b_jobs, serde_json::json!([]), "B's panel does not see A's send");
    let a_jobs = body_json(h.app.clone().oneshot(ask("take_premiere_jobs", &a)).await.unwrap()).await;
    assert_eq!(a_jobs.as_array().unwrap().len(), 1);
    assert_eq!(a_jobs[0]["label"], "A's send");
    let again = body_json(h.app.clone().oneshot(ask("take_premiere_jobs", &a)).await.unwrap()).await;
    assert_eq!(again, serde_json::json!([]), "a job is handed out once");

    let projects = h.app.clone().oneshot(ask("premiere_projects", &a)).await.unwrap();
    assert_eq!(projects.status(), StatusCode::OK);
    let projects = body_json(projects).await;
    assert_eq!(projects["email"], "editor-a@example.com");
    assert!(projects["projects"].is_array());

    let missing = h
        .app
        .clone()
        .oneshot(invoke("premiere_collection_media", serde_json::json!({ "collectionId": "nope" }), Some(&a)))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let anonymous = h.app.clone().oneshot(invoke("take_premiere_jobs", serde_json::json!({}), None)).await.unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
}

/// A client checks a folder it picked by asking the server to list it. For an
/// export destination that check uses the output roots, the same rule the
/// export itself follows.
#[tokio::test]
async fn an_export_folder_is_checked_against_the_output_roots() {
    let h = harness_with(|config, dir| {
        std::fs::create_dir_all(dir.join("sorted").join("day-1")).unwrap();
        std::fs::create_dir_all(dir.join("shoots")).unwrap();
        config.media_roots = vec![dir.join("shoots")];
        config.output_roots = vec![dir.join("sorted")];
    });
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;
    let list = |path: &std::path::Path, purpose: Option<&str>| {
        let mut uri = format!(
            "/api/fs/list?path={}",
            path.to_string_lossy().replace('\\', "%5C").replace(':', "%3A").replace(' ', "%20")
        );
        if let Some(purpose) = purpose {
            uri.push_str(&format!("&purpose={purpose}"));
        }
        get(&uri, &token)
    };
    let sorted = h.media_root().join("sorted").join("day-1");
    let shoots = h.media_root().join("shoots");

    // The bug: an export folder outside the media roots was refused at the picker.
    let as_source = h.app.clone().oneshot(list(&sorted, None)).await.unwrap();
    assert_eq!(as_source.status(), StatusCode::FORBIDDEN);
    let as_output = h.app.clone().oneshot(list(&sorted, Some("output"))).await.unwrap();
    assert_eq!(as_output.status(), StatusCode::OK);

    // And the other way round: shoots are not a place to export to.
    let shoots_as_output = h.app.clone().oneshot(list(&shoots, Some("output"))).await.unwrap();
    assert_eq!(shoots_as_output.status(), StatusCode::FORBIDDEN);
    let shoots_as_source = h.app.clone().oneshot(list(&shoots, Some("source"))).await.unwrap();
    assert_eq!(shoots_as_source.status(), StatusCode::OK);

    let output_roots = h.app.clone().oneshot(get("/api/fs/roots?purpose=output", &token)).await.unwrap();
    let roots = body_json(output_roots).await;
    let roots = roots.as_array().unwrap();
    assert_eq!(roots.len(), 1);
    assert!(roots[0]["path"].as_str().unwrap().ends_with("sorted"), "{roots:?}");
}

// ---------------------------------------------------------------------------
// Task 07: a second editor must not silently overwrite the first.
// ---------------------------------------------------------------------------

/// One shoot with one detected face and two players, made straight in the
/// database the way an analysis would have left them. Returns
/// `(shoot_id, face_id, first_player_id, second_player_id)`.
fn seed_one_face(h: &Harness) -> (i64, i64, i64, i64) {
    use skwad_database::models::{BoundingBox, MediaType, NewFace, NewMedia};
    use skwad_database::repo::{faces, media, people, shoots};
    let core = Arc::clone(&h.state().core);
    on_thread(move || {
        let mut conn = core.db.conn().unwrap();
        let shoot = shoots::create(&mut conn, "BGMS Finals", "C:\\raw").unwrap();
        let file = media::upsert(
            &mut conn,
            &NewMedia {
                shoot_id: shoot.id,
                path: "C:\\raw\\a.jpg".into(),
                filename: "a.jpg".into(),
                media_type: MediaType::Photo,
                extension: "jpg".into(),
                file_size: 10,
                content_key: "k".into(),
                captured_at: None,
                normalized_relative_path: None,
            },
        )
        .unwrap();
        let face = faces::insert(
            &mut conn,
            &NewFace {
                media_id: file,
                shoot_id: shoot.id,
                bbox: BoundingBox { x: 0.1, y: 0.1, w: 0.2, h: 0.2 },
                landmarks: None,
                detection_confidence: 0.9,
                embedding: None,
                quality: None,
                frame_time: None,
                crop_path: None,
                model_key: None,
            },
        )
        .unwrap();
        let first = people::get_or_create(&mut conn, "Jonathan", None).unwrap().id;
        let second = people::get_or_create(&mut conn, "Mavi", None).unwrap().id;
        (shoot.id, face, first, second)
    })
}

/// What one editor's screen holds for the face: the face as `list_faces`
/// returns it, including the revision to send back with a save.
async fn face_as_seen(h: &Harness, token: &str, shoot_id: i64, face_id: i64) -> serde_json::Value {
    let response = h
        .app
        .clone()
        .oneshot(invoke("list_faces", serde_json::json!({ "query": { "shootId": shoot_id } }), Some(token)))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    body_json(response)
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == face_id)
        .cloned()
        .expect("the face is listed")
}

fn assign_with(face_id: i64, player: i64, seen: Option<i64>, token: &str) -> Request<Body> {
    let mut args = serde_json::json!({ "faceIds": [face_id], "personId": player });
    if let Some(revision) = seen {
        args["expectedRevisions"] = serde_json::json!([{ "kind": "face", "id": face_id, "revision": revision }]);
    }
    invoke("assign_faces", args, Some(token))
}

#[tokio::test]
async fn a_second_editor_who_read_the_same_revision_is_told_to_reload_and_can_then_apply_deliberately() {
    let h = harness();
    add_user(&h, "editor-a@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    add_user(&h, "editor-b@example.com", "another password", skwad_app_core::api::UserRole::Member);
    let a = token_for(&h, "editor-a@example.com", "correct horse battery").await;
    let b = token_for(&h, "editor-b@example.com", "another password").await;
    let (shoot, face, jonathan, mavi) = seed_one_face(&h);

    // Both open the same face at the same revision.
    let seen_by_a = face_as_seen(&h, &a, shoot, face).await;
    let seen_by_b = face_as_seen(&h, &b, shoot, face).await;
    let revision = seen_by_a["editRevision"].as_i64().expect("a revision is sent");
    assert_eq!(seen_by_b["editRevision"].as_i64(), Some(revision));

    // The first save lands.
    let first = h.app.clone().oneshot(assign_with(face, jonathan, Some(revision), &a)).await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);

    // The second, made from the same revision, is refused and writes nothing.
    let second = h.app.clone().oneshot(assign_with(face, mavi, Some(revision), &b)).await.unwrap();
    assert_eq!(second.status(), StatusCode::PRECONDITION_FAILED);
    let message = body_json(second).await["message"].as_str().unwrap().to_string();
    assert!(message.contains("someone else changed"), "{message}");
    assert!(message.contains("face"), "it says what changed: {message}");
    assert!(message.contains("Open it again"), "it says what to do: {message}");
    let after_refusal = face_as_seen(&h, &b, shoot, face).await;
    assert_eq!(after_refusal["personId"], jonathan, "the first editor's correction is still there");

    // B reloads, sees the saved correction, and chooses to replace it.
    let reloaded = after_refusal["editRevision"].as_i64().unwrap();
    assert!(reloaded > revision, "the revision moved when A saved");
    let deliberate = h.app.clone().oneshot(assign_with(face, mavi, Some(reloaded), &b)).await.unwrap();
    assert_eq!(deliberate.status(), StatusCode::OK);

    // A fresh client sees the value that was chosen on purpose.
    let fresh = face_as_seen(&h, &a, shoot, face).await;
    assert_eq!(fresh["personId"], mavi);
}

#[tokio::test]
async fn a_request_with_no_revision_is_accepted_and_one_sent_to_a_command_that_ignores_it_is_refused() {
    let h = harness();
    add_user(&h, "editor-a@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let a = token_for(&h, "editor-a@example.com", "correct horse battery").await;
    let (shoot, face, jonathan, mavi) = seed_one_face(&h);

    // An older build of the app names no revision: it still works, unguarded.
    let revision = face_as_seen(&h, &a, shoot, face).await["editRevision"].as_i64().unwrap();
    assert_eq!(h.app.clone().oneshot(assign_with(face, jonathan, None, &a)).await.unwrap().status(), StatusCode::OK);
    // ...even over a revision that has since moved on.
    assert_eq!(h.app.clone().oneshot(assign_with(face, mavi, None, &a)).await.unwrap().status(), StatusCode::OK);
    assert!(face_as_seen(&h, &a, shoot, face).await["editRevision"].as_i64().unwrap() > revision);

    // A revision sent to a command that never checks one would be a promise
    // nothing keeps, so it is refused rather than quietly dropped.
    let asked = h
        .app
        .clone()
        .oneshot(invoke(
            "list_faces",
            serde_json::json!({
                "query": { "shootId": shoot },
                "expectedRevisions": [{ "kind": "face", "id": face, "revision": revision }],
            }),
            Some(&a),
        ))
        .await
        .unwrap();
    assert_eq!(asked.status(), StatusCode::BAD_REQUEST);
    assert!(body_json(asked).await["message"].as_str().unwrap().contains("expectedRevisions"));

    // A face that no longer exists (replaced by a re-analysis) is a conflict,
    // not a silent write onto nothing.
    let gone = h.app.clone().oneshot(assign_with(face + 1000, jonathan, Some(0), &a)).await.unwrap();
    assert_eq!(gone.status(), StatusCode::PRECONDITION_FAILED);
}

#[tokio::test]
async fn of_several_saves_made_at_once_from_one_revision_exactly_one_lands() {
    let h = harness();
    add_user(&h, "editor-a@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let a = token_for(&h, "editor-a@example.com", "correct horse battery").await;
    let (shoot, face, jonathan, mavi) = seed_one_face(&h);
    let revision = face_as_seen(&h, &a, shoot, face).await["editRevision"].as_i64().unwrap();

    let mut saves = tokio::task::JoinSet::new();
    for n in 0..8 {
        let app = h.app.clone();
        let request = assign_with(face, if n % 2 == 0 { jonathan } else { mavi }, Some(revision), &a);
        saves.spawn(async move { app.oneshot(request).await.unwrap().status() });
    }
    let mut landed = 0;
    let mut refused = 0;
    while let Some(status) = saves.join_next().await {
        match status.unwrap() {
            StatusCode::OK => landed += 1,
            StatusCode::PRECONDITION_FAILED => refused += 1,
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!((landed, refused), (1, 7), "the check and the write are one step, so only one save wins");
}

async fn call(h: &Harness, command: &str, args: serde_json::Value, token: &str) -> (StatusCode, serde_json::Value) {
    let response = h.app.clone().oneshot(invoke(command, args, Some(token))).await.unwrap();
    let status = response.status();
    (status, body_json(response).await)
}

fn seen(kind: &str, id: i64, revision: i64) -> serde_json::Value {
    serde_json::json!([{ "kind": kind, "id": id, "revision": revision }])
}

#[tokio::test]
async fn a_stale_player_group_or_rating_is_refused_just_like_a_stale_face() {
    let h = harness();
    add_user(&h, "editor-a@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    add_user(&h, "editor-b@example.com", "another password", skwad_app_core::api::UserRole::Member);
    let a = token_for(&h, "editor-a@example.com", "correct horse battery").await;
    let b = token_for(&h, "editor-b@example.com", "another password").await;
    let (shoot, face, jonathan, _) = seed_one_face(&h);
    let file = face_as_seen(&h, &a, shoot, face).await["mediaId"].as_i64().unwrap();

    // A player: renamed by A, then B tries to change the team from the old picture.
    let (_, people) = call(&h, "list_people", serde_json::json!({ "shootId": null }), &a).await;
    let player = people.as_array().unwrap().iter().find(|p| p["id"] == jonathan).unwrap().clone();
    let r = player["editRevision"].as_i64().unwrap();
    let (status, _) = call(&h, "rename_person", serde_json::json!({ "personId": jonathan, "name": "Jonny", "expectedRevisions": seen("person", jonathan, r) }), &a).await;
    assert_eq!(status, StatusCode::OK);
    let (status, message) = call(&h, "update_person", serde_json::json!({ "personId": jonathan, "team": "Team B", "notes": null, "expectedRevisions": seen("person", jonathan, r) }), &b).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    assert!(message["message"].as_str().unwrap().contains("player"), "{message}");

    // A group: a file put in by A makes B's rename from the old picture stale.
    let (_, group) = call(&h, "create_group", serde_json::json!({ "shootId": shoot, "name": "Selects" }), &a).await;
    let group_id = group["id"].as_i64().unwrap();
    let r = group["editRevision"].as_i64().unwrap();
    let (status, _) = call(&h, "add_media_to_group", serde_json::json!({ "shootId": shoot, "groupId": group_id, "groupName": null, "mediaIds": [file], "moveFiles": false, "expectedRevisions": seen("group", group_id, r) }), &a).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&h, "rename_group", serde_json::json!({ "groupId": group_id, "name": "Best of", "expectedRevisions": seen("group", group_id, r) }), &b).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);

    // A rating: A rates, B's different rating from the old picture is refused and A's stays.
    let (_, media) = call(&h, "get_media", serde_json::json!({ "mediaId": file }), &a).await;
    let r = media["editRevision"].as_i64().unwrap();
    let (status, _) = call(&h, "set_media_editorial", serde_json::json!({ "mediaIds": [file], "rating": 3, "pickState": null, "expectedRevisions": seen("media", file, r) }), &a).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&h, "set_media_editorial", serde_json::json!({ "mediaIds": [file], "rating": 5, "pickState": null, "expectedRevisions": seen("media", file, r) }), &b).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    let (_, media) = call(&h, "get_media", serde_json::json!({ "mediaId": file }), &b).await;
    assert_eq!(media["rating"], 3, "A's rating survived");
}

#[tokio::test]
async fn merging_two_players_keeps_their_photos_team_and_notes_and_refuses_an_old_picture_of_either() {
    let h = harness();
    add_user(&h, "editor@example.com", "correct horse battery", skwad_app_core::api::UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;
    let (shoot, face, kept, gone) = seed_one_face(&h);
    let (status, _) = h_assign(&h, face, gone, &token).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&h, "update_person", serde_json::json!({ "personId": gone, "team": "Nova", "notes": "IGL" }), &token).await;
    assert_eq!(status, StatusCode::OK);

    let revisions = |people: &serde_json::Value| {
        let of = |id: i64| people.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["editRevision"].as_i64().unwrap();
        serde_json::json!([{ "kind": "person", "id": kept, "revision": of(kept) }, { "kind": "person", "id": gone, "revision": of(gone) }])
    };
    let (_, before) = call(&h, "list_people", serde_json::json!({ "shootId": null }), &token).await;
    let old = revisions(&before);
    // Someone changes the second player after the dialog was opened.
    let (status, _) = call(&h, "update_person", serde_json::json!({ "personId": gone, "team": "Nova", "notes": "IGL since May" }), &token).await;
    assert_eq!(status, StatusCode::OK);
    let merge = |seen: serde_json::Value| serde_json::json!({ "targetId": kept, "sourceId": gone, "expectedRevisions": seen });
    let (status, _) = call(&h, "merge_people", merge(old), &token).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);

    let (_, now) = call(&h, "list_people", serde_json::json!({ "shootId": null }), &token).await;
    assert_eq!(now.as_array().unwrap().len(), 2, "the refused merge changed nothing");
    let (status, moved) = call(&h, "merge_people", merge(revisions(&now)), &token).await;
    assert_eq!((status, moved), (StatusCode::OK, serde_json::json!(1)));

    let (_, after) = call(&h, "list_people", serde_json::json!({ "shootId": null }), &token).await;
    let after = after.as_array().unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!((&after[0]["name"], &after[0]["team"], &after[0]["notes"]), (&"Jonathan".into(), &"Nova".into(), &"IGL since May".into()));
    assert_eq!(after[0]["mediaCount"], 1);
    assert_eq!(face_as_seen(&h, &token, shoot, face).await["personId"], kept);
}

async fn h_assign(h: &Harness, face: i64, player: i64, token: &str) -> (StatusCode, serde_json::Value) {
    let response = h.app.clone().oneshot(assign_with(face, player, None, token)).await.unwrap();
    let status = response.status();
    (status, body_json(response).await)
}

// --- task 08: which project a shoot belongs to is shared ---------------------

fn bgms_project() -> serde_json::Value {
    serde_json::json!({
        "id": "bgms-2026", "name": "BGMS 2026", "kind": "Esports tournament",
        "ownerAccountId": "", "ownerEmail": "", "organisation": null,
        "visibility": "private", "status": "active", "coverMediaId": null, "accessRole": "owner",
        "collections": [], "members": [], "mediaCount": 0, "createdAt": "", "updatedAt": ""
    })
}

async fn shoot_ids_in(h: &Harness, token: &str, project: &str) -> Option<Vec<i64>> {
    let (status, projects) = call(h, "list_projects", serde_json::json!({}), token).await;
    assert_eq!(status, StatusCode::OK, "{projects}");
    projects.as_array().unwrap().iter().find(|p| p["id"] == project).map(|p| {
        p["shootIds"].as_array().unwrap().iter().map(|id| id.as_i64().unwrap()).collect()
    })
}

#[tokio::test]
async fn a_shoot_put_in_a_project_by_one_editor_is_seen_by_another_client_and_guarded_from_strangers() {
    let h = harness();
    for (email, password) in [
        ("editor-a@example.com", "correct horse battery"),
        ("editor-b@example.com", "another password"),
        ("stranger@example.com", "yet another one"),
    ] {
        add_user(&h, email, password, skwad_app_core::api::UserRole::Member);
    }
    let a = token_for(&h, "editor-a@example.com", "correct horse battery").await;
    let b = token_for(&h, "editor-b@example.com", "another password").await;
    let stranger = token_for(&h, "stranger@example.com", "yet another one").await;
    let (shoot, _, _, _) = seed_one_face(&h);

    let (status, saved) = call(&h, "save_project", serde_json::json!({ "project": bgms_project() }), &a).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["shootIds"], serde_json::json!([]));
    let invite = serde_json::json!([{ "email": "editor-b@example.com", "displayName": null, "role": "editor", "invitationState": "invited" }]);
    let (status, shared) = call(&h, "replace_project_members", serde_json::json!({ "projectId": "bgms-2026", "members": invite }), &a).await;
    assert_eq!(status, StatusCode::OK, "{shared}");

    let (status, body) = call(&h, "set_shoot_project", serde_json::json!({ "shootId": shoot, "projectId": "bgms-2026" }), &a).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Editor A on a second PC, and editor B on theirs, both see it.
    let a_again = token_for(&h, "editor-a@example.com", "correct horse battery").await;
    assert_eq!(shoot_ids_in(&h, &a_again, "bgms-2026").await, Some(vec![shoot]));
    assert_eq!(shoot_ids_in(&h, &b, "bgms-2026").await, Some(vec![shoot]));

    // Someone outside the project can neither see it nor take the shoot.
    assert_eq!(shoot_ids_in(&h, &stranger, "bgms-2026").await, None);
    let (status, refused) = call(&h, "set_shoot_project", serde_json::json!({ "shootId": shoot, "projectId": null }), &stranger).await;
    assert_ne!(status, StatusCode::OK, "{refused}");
    assert!(refused.to_string().contains("belongs to a project you cannot change"), "{refused}");
    assert_eq!(shoot_ids_in(&h, &a, "bgms-2026").await, Some(vec![shoot]));

    // An invited editor may free it, and A sees that straight away.
    let (status, body) = call(&h, "set_shoot_project", serde_json::json!({ "shootId": shoot, "projectId": null }), &b).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(shoot_ids_in(&h, &a, "bgms-2026").await, Some(vec![]));
}

// --- task 10: one player across several shoots, in one export -------------------

/// One shoot in `folder` with one photo, sorted into a group called `group`.
/// Returns `(shoot_id, group_id)`.
fn shoot_with_one_photo(h: &Harness, name: &str, folder: std::path::PathBuf, group: &str, bytes: &'static [u8]) -> (i64, i64) {
    use skwad_database::models::{MediaType, NewMedia};
    use skwad_database::repo::{groups, media, shoots};
    let core = Arc::clone(&h.state().core);
    let (name, group) = (name.to_string(), group.to_string());
    on_thread(move || {
        std::fs::create_dir_all(&folder).unwrap();
        let photo = folder.join("IMG_0001.jpg");
        std::fs::write(&photo, bytes).unwrap();
        let mut conn = core.db.conn().unwrap();
        let shoot = shoots::create(&mut conn, &name, &folder.display().to_string()).unwrap();
        let file = media::upsert(
            &mut conn,
            &NewMedia {
                shoot_id: shoot.id,
                path: photo.display().to_string(),
                filename: "IMG_0001.jpg".into(),
                media_type: MediaType::Photo,
                extension: "jpg".into(),
                file_size: bytes.len() as i64,
                content_key: photo.display().to_string(),
                captured_at: None,
                normalized_relative_path: None,
            },
        )
        .unwrap();
        let group = groups::get_or_create(&mut conn, shoot.id, &group, None).unwrap();
        groups::add_media(&mut conn, group.id, &[file]).unwrap();
        (shoot.id, group.id)
    })
}

/// The release check for task 10's export: an editor exports one player's
/// collection, sourced from the same player's group in two shoots whose
/// photos share a file name, in one action. Each shoot gets a folder, both
/// photos arrive with their original bytes, someone outside the project is
/// refused, and the destination must be inside an output root.
#[tokio::test]
async fn one_players_collection_exports_from_every_shoot_in_one_job() {
    use skwad_app_core::api::UserRole;
    let h = harness_with(|config, dir| {
        for folder in ["shoots", "exports"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        config.media_roots = vec![dir.join("shoots")];
        config.output_roots = vec![dir.join("exports")];
    });
    add_user(&h, "editor@example.com", "correct horse battery", UserRole::Member);
    add_user(&h, "stranger@example.com", "yet another one", UserRole::Member);
    let editor = token_for(&h, "editor@example.com", "correct horse battery").await;
    let stranger = token_for(&h, "stranger@example.com", "yet another one").await;

    // A job ID alone is insufficient authority to stop another editor's copy.
    let owner = h.state().core.export_cancellation(999, "owner".to_string());
    let (status, stopped) = call(&h, "cancel_collection_export", serde_json::json!({"exportId":999}), &stranger).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stopped, false);
    assert!(!owner.load(std::sync::atomic::Ordering::Relaxed));
    assert!(h.state().core.cancel_export_job(999, "owner"));
    h.state().core.forget_export_job(999);

    let shoots_root = h.media_root().join("shoots");
    let (day1, group1) = shoot_with_one_photo(&h, "Day 1", shoots_root.join("day-1"), "Jonathan", b"day one photo");
    let (day2, group2) = shoot_with_one_photo(&h, "Day 2", shoots_root.join("day-2"), "Jonathan", b"day two photo");
    let mut project = bgms_project();
    project["collections"] = serde_json::json!([{
        "id": "jonathan", "projectId": "bgms-2026", "parentId": null, "name": "Jonathan", "notes": null, "sortOrder": 0,
        "sources": [{ "shootId": day1, "groupId": group1 }, { "shootId": day2, "groupId": group2 }],
        "createdAt": "", "updatedAt": ""
    }]);
    let (status, body) = call(&h, "save_project", serde_json::json!({ "project": project }), &editor).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let destination = h.media_root().join("exports").join("for-the-editor");
    let mut options = export_options();
    options["delivery"] = serde_json::json!("copy");
    let args = |destination: &std::path::Path| {
        serde_json::json!({ "projectId": "bgms-2026", "collectionId": "jonathan", "destination": destination.to_string_lossy(), "options": options })
    };

    // Outside the output roots, both commands are refused before anything runs.
    let elsewhere = tempfile::tempdir().unwrap();
    for command in ["preview_collection_export", "start_collection_export"] {
        let (status, body) = call(&h, command, args(elsewhere.path()), &editor).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{command}: {body}");
    }
    // Someone who cannot see the project cannot export its collection.
    for command in ["preview_collection_export", "start_collection_export"] {
        let (status, body) = call(&h, command, args(&destination), &stranger).await;
        assert_ne!(status, StatusCode::OK, "{command}: {body}");
    }
    assert!(!destination.exists(), "a refused export wrote something");

    let (status, preview) = call(&h, "preview_collection_export", args(&destination), &editor).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["fileCount"], 2, "{preview}");

    let (status, started) = call(&h, "start_collection_export", args(&destination), &editor).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let export_id = started.as_i64().unwrap();
    let core = Arc::clone(&h.state().core);
    let finished = on_thread(move || {
        for _ in 0..200 {
            let export = skwad_database::repo::exports::get_by_id(&mut core.db.conn().unwrap(), export_id).unwrap().unwrap();
            if !matches!(export.status.as_str(), "queued" | "running") {
                return export.status;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        "still running".to_string()
    });
    assert_eq!(finished, "completed");
    let collection = destination.join("Jonathan");
    assert_eq!(std::fs::read(collection.join("Day 1").join("Photos").join("IMG_0001.jpg")).unwrap(), b"day one photo");
    assert_eq!(std::fs::read(collection.join("Day 2").join("Photos").join("IMG_0001.jpg")).unwrap(), b"day two photo");
}

// --- task 13: a backup restores onto a clean server ---------------------------

fn test_database_url() -> String {
    std::env::var("SKWAD_TEST_DATABASE_URL").unwrap_or_else(|_| "postgres://postgres:postgres@localhost:5432/skwad_test".to_string())
}

/// The PostgreSQL client tools, when the ones matching the test server are not
/// where an operator's would be found.
fn test_pg_bin() -> Option<std::path::PathBuf> {
    std::env::var_os("SKWAD_TEST_PG_BIN").map(std::path::PathBuf::from)
}

/// A database of its own on the test server, for a restore to land in.
/// Dropped afterwards, even when the test fails.
struct ScratchDatabase(String);

impl ScratchDatabase {
    fn create() -> Self {
        let name = format!("skwad_restore_{}", uuid::Uuid::new_v4().simple());
        let statement = format!("CREATE DATABASE {name}");
        on_thread(move || {
            let mut admin = skwad_database::postgres::Client::connect(&test_database_url(), skwad_database::postgres::NoTls).unwrap();
            admin.batch_execute(&statement).unwrap();
        });
        ScratchDatabase(name)
    }

    fn config(&self, schema: &str) -> skwad_database::PgConfig {
        let mut config = skwad_database::PgConfig::from_url(&test_database_url()).unwrap();
        config.database = self.0.clone();
        config.schema = Some(schema.to_string());
        config
    }
}

impl Drop for ScratchDatabase {
    fn drop(&mut self) {
        let statement = format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.0);
        std::thread::spawn(move || {
            if let Ok(mut admin) = skwad_database::postgres::Client::connect(&test_database_url(), skwad_database::postgres::NoTls) {
                let _ = admin.batch_execute(&statement);
            }
        })
        .join()
        .unwrap();
    }
}

/// Every row of every table in the library's schema as JSON text, in a fixed
/// order: what "nothing was lost" is compared on. Thumbnail paths are left
/// out because they name the library folder, which a restore may move.
fn every_row(config: &skwad_database::PgConfig) -> std::collections::BTreeMap<String, Vec<String>> {
    let config = config.clone();
    on_thread(move || {
        let schema = config.schema.clone().unwrap();
        let mut client = config.to_postgres_config().connect(skwad_database::postgres::NoTls).unwrap();
        let tables: Vec<String> = client
            .query("SELECT tablename::text FROM pg_tables WHERE schemaname = $1 ORDER BY 1", &[&schema])
            .unwrap()
            .iter()
            .map(|row| row.get(0))
            .collect();
        tables
            .into_iter()
            .map(|table| {
                let sql = format!("SELECT (to_jsonb(t) - 'thumbnail_path')::text FROM \"{schema}\".\"{table}\" t ORDER BY 1");
                let rows = client.query(&sql, &[]).unwrap().iter().map(|row| row.get(0)).collect();
                (table, rows)
            })
            .collect()
    })
}

/// The bytes of every photo under `folder`, sorted.
fn photos_under(folder: &std::path::Path) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "jpg") {
                found.push(std::fs::read(&path).unwrap());
            }
        }
    }
    found.sort();
    found
}

/// The release check for task 13: everything editors made on one server is
/// backed up, restored onto a clean library and an empty database, and the
/// restored server serves it, signs people in again and exports the originals.
#[tokio::test]
async fn a_backup_restores_onto_a_clean_server_with_everything_editors_made() {
    use skwad_app_core::api::UserRole;
    use skwad_database::models::{BoundingBox, MediaType, NewFace, NewMedia};
    use skwad_database::repo::{faces, media, people, shoots};

    let h = harness_with(|config, dir| {
        for folder in ["shoots", "exports"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        config.media_roots = vec![dir.join("shoots")];
        config.output_roots = vec![dir.join("exports")];
    });
    add_user(&h, "editor@example.com", "correct horse battery", UserRole::Member);
    let token = token_for(&h, "editor@example.com", "correct horse battery").await;
    let paths = h.state().core.paths.clone();

    // What an installed server keeps in its library besides the database.
    std::fs::write(paths.models.join("face-model.onnx"), b"model weights").unwrap();
    skwad_server::tls::create(&paths.root, &["skwad-server".to_string()], false).unwrap();
    std::fs::create_dir_all(paths.root.join("auth").join("identities")).unwrap();
    std::fs::write(paths.root.join("auth").join("identities").join("editor.json"), b"{\"keypair\":1}").unwrap();

    // Two real photos on the "NAS", and the shoot an analysis would have left.
    let day = h.media_root().join("shoots").join("day-1");
    std::fs::create_dir_all(&day).unwrap();
    std::fs::write(day.join("a.jpg"), b"first original").unwrap();
    std::fs::write(day.join("b.jpg"), b"second original").unwrap();
    let thumbnail = paths.thumbnails.join("ab").join("a.webp");
    std::fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    std::fs::write(&thumbnail, b"thumbnail of a").unwrap();
    let core = Arc::clone(&h.state().core);
    let (day_dir, thumb) = (day.clone(), thumbnail.display().to_string());
    let (shoot, file_a, file_b, face_a, face_b, jonathan, mavi) = on_thread(move || {
        let mut conn = core.db.conn().unwrap();
        let shoot = shoots::create(&mut conn, "Day 1", &day_dir.display().to_string()).unwrap();
        let mut files = Vec::new();
        let mut found = Vec::new();
        for name in ["a.jpg", "b.jpg"] {
            let file = media::upsert(
                &mut conn,
                &NewMedia {
                    shoot_id: shoot.id,
                    path: day_dir.join(name).display().to_string(),
                    filename: name.into(),
                    media_type: MediaType::Photo,
                    extension: "jpg".into(),
                    file_size: 15,
                    content_key: name.into(),
                    captured_at: None,
                    normalized_relative_path: None,
                },
            )
            .unwrap();
            let face = faces::insert(
                &mut conn,
                &NewFace {
                    media_id: file,
                    shoot_id: shoot.id,
                    bbox: BoundingBox { x: 0.1, y: 0.1, w: 0.2, h: 0.2 },
                    landmarks: None,
                    detection_confidence: 0.9,
                    embedding: Some(vec![0.5; 4]),
                    quality: None,
                    frame_time: None,
                    crop_path: None,
                    model_key: None,
                },
            )
            .unwrap();
            files.push(file);
            found.push(face);
        }
        media::set_thumbnail(&mut conn, files[0], &thumb).unwrap();
        let jonathan = people::get_or_create(&mut conn, "Jonathan", None).unwrap().id;
        let mavi = people::get_or_create(&mut conn, "Mavi", None).unwrap().id;
        (shoot.id, files[0], files[1], found[0], found[1], jonathan, mavi)
    });

    // What editors do: confirm names (and correct one), group, rate, take
    // notes, and put the shoot in a project with a collection.
    for (face, player) in [(face_a, jonathan), (face_b, mavi), (face_b, jonathan)] {
        let (status, body) = call(&h, "assign_faces", serde_json::json!({ "faceIds": [face], "personId": player }), &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, group) = call(&h, "create_group", serde_json::json!({ "shootId": shoot, "name": "Selects" }), &token).await;
    assert_eq!(status, StatusCode::OK, "{group}");
    let group_id = group["id"].as_i64().unwrap();
    let edits = [
        ("add_media_to_group", serde_json::json!({ "shootId": shoot, "groupId": group_id, "groupName": null, "mediaIds": [file_a, file_b], "moveFiles": false })),
        ("set_media_editorial", serde_json::json!({ "mediaIds": [file_a], "rating": 4, "pickState": null })),
        ("update_group", serde_json::json!({ "groupId": group_id, "folderName": "Selects", "notes": "for the client" })),
        ("update_person", serde_json::json!({ "personId": jonathan, "team": "Team A", "notes": "captain" })),
    ];
    for (command, args) in edits {
        let (status, body) = call(&h, command, args, &token).await;
        assert_eq!(status, StatusCode::OK, "{command}: {body}");
    }
    let mut project = bgms_project();
    project["collections"] = serde_json::json!([{
        "id": "finals", "projectId": "bgms-2026", "parentId": null, "name": "Finals", "notes": "day one",
        "sortOrder": 0, "sources": [{ "shootId": shoot, "groupId": group_id }], "createdAt": "", "updatedAt": ""
    }]);
    let (status, body) = call(&h, "save_project", serde_json::json!({ "project": project }), &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(&h, "set_shoot_project", serde_json::json!({ "shootId": shoot, "projectId": "bgms-2026" }), &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Back it up.
    let core = Arc::clone(&h.state().core);
    let schema: String = on_thread(move || core.db.conn().unwrap().query_one("SELECT current_schema()::text", &[]).unwrap().get(0));
    let mut source = h.state().core.db.config().clone();
    source.schema = Some(schema.clone());
    let before = every_row(&source);
    for table in ["faces", "media", "media_group_items", "people", "project_collection_sources", "project_shoots", "projects"] {
        assert!(!before[table].is_empty(), "the fixture left {table} empty");
    }
    let backups = tempfile::tempdir().unwrap();
    let (from, to, bin) = (paths.clone(), backups.path().to_path_buf(), test_pg_bin());
    let made = on_thread(move || skwad_server::backup::backup(&from, &source, &to, bin.as_deref())).unwrap();
    assert!(made.folder.starts_with(backups.path()));
    assert!(made.folder.join("manifest.json").is_file());

    // Restore onto a clean library and an empty database.
    let scratch = ScratchDatabase::create();
    let target = scratch.config(&schema);
    let restored_dir = tempfile::tempdir().unwrap();
    let restored_library = restored_dir.path().join("library");
    let restored_paths = AppPaths::create(&restored_library).unwrap();
    let (into, db, folder, bin) = (restored_paths.clone(), target.clone(), made.folder.clone(), test_pg_bin());
    let report = on_thread(move || skwad_server::backup::restore(&into, &db, &folder, bin.as_deref())).unwrap();
    assert_eq!(report.files, made.files);
    assert_eq!(report.thumbnails_elsewhere, 0, "every thumbnail path moved to the new library");
    assert_eq!(every_row(&target), before, "every row came back as it was");

    // A second restore over it is refused, and changes nothing.
    let (into, db, folder, bin) = (restored_paths.clone(), target.clone(), made.folder.clone(), test_pg_bin());
    let again = on_thread(move || skwad_server::backup::restore(&into, &db, &folder, bin.as_deref()));
    assert!(again.is_err(), "restoring over a library that has accounts must be refused");

    // Boot the restored server, as an operator would after `restore`.
    let shoots_root = h.media_root().join("shoots");
    let exports = restored_dir.path().join("exports");
    std::fs::create_dir_all(&exports).unwrap();
    let (library, machine, outputs, db) = (
        restored_library.clone(),
        restored_dir.path().join("machine").join("machine-settings.json"),
        exports.clone(),
        target.clone(),
    );
    let (state, workers) = on_thread(move || {
        let config = ServerConfig {
            library_root: library,
            machine_settings_file: Some(machine),
            media_roots: vec![shoots_root],
            output_roots: vec![outputs],
            local_analysis: false,
            ..Default::default()
        };
        let db = Database::connect(db).unwrap();
        skwad_server::boot_with(config, restored_paths, db).unwrap()
    });
    let r = Harness {
        app: router(Arc::clone(&state)),
        state: Some(state),
        workers: Some(workers),
        _dir: restored_dir,
    };

    // Sessions are not carried over; accounts are.
    let (status, _) = call(&r, "list_people", serde_json::json!({ "shootId": null }), &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let token = token_for(&r, "editor@example.com", "correct horse battery").await;
    let (_, file) = call(&r, "get_media", serde_json::json!({ "mediaId": file_a }), &token).await;
    assert_eq!(file["rating"], 4, "{file}");
    assert_eq!(shoot_ids_in(&r, &token, "bgms-2026").await, Some(vec![shoot]));

    // The thumbnail is served from the new library, with the old one gone.
    std::fs::remove_file(&thumbnail).unwrap();
    let response = r.app.clone().oneshot(get(&format!("/media/thumb/{file_a}"), &token)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.into_body().collect().await.unwrap().to_bytes().as_ref(), b"thumbnail of a");
    for kept in [
        restored_library.join("models").join("face-model.onnx"),
        restored_library.join("auth").join("identities").join("editor.json"),
        restored_library.join(skwad_server::tls::TLS_DIR).join(skwad_server::tls::KEY_FILE),
    ] {
        assert!(kept.is_file(), "{} was not restored", kept.display());
    }

    // New rows carry on after the old ones rather than colliding with them.
    let core = Arc::clone(&r.state().core);
    let newcomer = on_thread(move || people::get_or_create(&mut core.db.conn().unwrap(), "Newcomer", None).unwrap().id);
    assert!(newcomer > jonathan.max(mavi));

    // And an export from the restored server copies the originals out.
    let destination = exports.join("day-1");
    let mut options = export_options();
    options["delivery"] = serde_json::json!("copy");
    let (status, started) = call(
        &r,
        "start_export",
        serde_json::json!({ "shootId": shoot, "destination": destination.to_string_lossy(), "options": options }),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let export_id = started.as_i64().unwrap();
    let core = Arc::clone(&r.state().core);
    let finished = on_thread(move || {
        for _ in 0..200 {
            let export = skwad_database::repo::exports::get_by_id(&mut core.db.conn().unwrap(), export_id).unwrap().unwrap();
            if !matches!(export.status.as_str(), "queued" | "running") {
                return export.status.as_str().to_string();
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        "still running".to_string()
    });
    assert_eq!(finished, "completed");
    assert_eq!(photos_under(&destination), vec![b"first original".to_vec(), b"second original".to_vec()]);

    drop(r);
    drop(scratch);
}

// --- worker leases and the review-frame cache ------------------------------------

const VIDEO_KEY: &str = "videokey";
const FRAME_FROM_A: &[u8] = &[0xFF, 0xD8, 0x0A, 0xFF, 0xD9];
const FRAME_FROM_B: &[u8] = &[0xFF, 0xD8, 0x0B, 0xFF, 0xD9];

struct QueuedVideo {
    media_id: i64,
    job_id: i64,
}

/// Two enrolled worker machines (`token-a`, `token-b`) and a video waiting for
/// analysis. The queue is driven directly: the claim route is not what the
/// lease tests below are about.
fn queue_a_video(h: &Harness) -> QueuedVideo {
    use skwad_database::models::{JobKind, MediaType, NewMedia};
    use skwad_database::repo::machines::{self, Capabilities};
    use skwad_database::repo::{jobs, media as media_repo, shoots};

    let core = Arc::clone(&h.state().core);
    on_thread(move || {
        let mut conn = core.db.conn().unwrap();
        let capabilities = Capabilities {
            app_version: "test".into(),
            gpu: None,
            detector_hash: None,
            embedder_hash: None,
            ai_workers: 1,
            on_battery: false,
        };
        for (id, token) in [("laptop-a", "token-a"), ("laptop-b", "token-b")] {
            machines::enrol(&mut conn, id, id, token, None, &capabilities).unwrap();
        }
        let shoot = shoots::create(&mut conn, "Match day", "C:\\shoot").unwrap();
        let media_id = media_repo::upsert(
            &mut conn,
            &NewMedia {
                shoot_id: shoot.id,
                path: "C:\\shoot\\clip.mp4".into(),
                filename: "clip.mp4".into(),
                media_type: MediaType::Video,
                extension: "mp4".into(),
                file_size: 1,
                content_key: VIDEO_KEY.into(),
                captured_at: None,
                normalized_relative_path: None,
            },
        )
        .unwrap();
        let job_id = jobs::enqueue(&mut conn, shoot.id, JobKind::AnalyseVideo, Some(media_id), 120, None).unwrap();
        QueuedVideo { media_id, job_id }
    })
}

/// The lease token `machine` is issued when it takes the next job.
fn take_the_job(h: &Harness, machine: &'static str) -> String {
    use skwad_database::repo::jobs;

    let core = Arc::clone(&h.state().core);
    on_thread(move || {
        let mut conn = core.db.conn().unwrap();
        let job = jobs::claim_next(&mut conn, None, machine).unwrap().expect("a job is waiting");
        job.token().unwrap().to_string()
    })
}

/// The holder goes quiet: its lease lapses and the reaper hands the job back.
fn let_the_lease_lapse(h: &Harness, job_id: i64) {
    use skwad_database::repo::jobs;
    use skwad_database::Db;

    let core = Arc::clone(&h.state().core);
    on_thread(move || {
        let mut conn = core.db.conn().unwrap();
        conn.exec(
            "UPDATE jobs SET lease_expires_at = '2000-01-01T00:00:00Z' WHERE id = $1",
            skwad_database::params![job_id],
        )
        .unwrap();
        jobs::reap_expired(&mut conn).unwrap();
    })
}

/// What the library holds for the job: its state, when it finished, and how
/// many faces its media has.
fn job_and_faces(h: &Harness, job_id: i64, media_id: i64) -> (String, Option<String>, usize) {
    use skwad_database::repo::{faces, jobs};

    let core = Arc::clone(&h.state().core);
    on_thread(move || {
        let mut conn = core.db.conn().unwrap();
        let job = jobs::get_by_id(&mut conn, job_id).unwrap().unwrap();
        (job.state, job.finished_at, faces::for_media(&mut conn, media_id).unwrap().len())
    })
}

async fn upload_frame(h: &Harness, machine_token: &str, job_id: i64, lease: &str, at: f64, jpeg: &[u8]) -> StatusCode {
    h.app
        .clone()
        .oneshot(machine_request(
            "POST",
            &format!("/api/work/{job_id}/artifact?t={at}"),
            machine_token,
            Some(lease),
            Body::from(jpeg.to_vec()),
        ))
        .await
        .unwrap()
        .status()
}

async fn deliver_video_result(h: &Harness, machine_token: &str, job_id: i64, lease: &str, at: f64) -> StatusCode {
    let body = serde_json::json!({
        "token": lease,
        "output": {
            "orientation": null,
            "faces": [{ "bbox": { "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.3 }, "landmarks": null,
                        "detectionConfidence": 0.93, "embedding": null, "quality": 0.7, "frameTime": at }],
            "sampleTimes": [at],
            "skipped": null,
            "embedderKey": "model-x",
            "framesAnalysed": 1
        }
    });
    h.app
        .clone()
        .oneshot(machine_request("POST", &format!("/api/work/{job_id}/result"), machine_token, None, Body::from(body.to_string())))
        .await
        .unwrap()
        .status()
}

fn cached_frame(h: &Harness, at: f64) -> Option<Vec<u8>> {
    h.state().core.video_frames.read(VIDEO_KEY, at).unwrap()
}

#[tokio::test]
async fn a_video_result_keeps_the_review_frames_its_worker_uploaded() {
    let h = harness();
    let video = queue_a_video(&h);
    let lease = take_the_job(&h, "laptop-a");

    assert_eq!(upload_frame(&h, "token-a", video.job_id, &lease, 1.5, FRAME_FROM_A).await, StatusCode::NO_CONTENT);
    assert_eq!(deliver_video_result(&h, "token-a", video.job_id, &lease, 1.5).await, StatusCode::OK);

    assert_eq!(
        cached_frame(&h, 1.5).as_deref(),
        Some(FRAME_FROM_A),
        "the frame the worker uploaded for the video is in the cache once the result has committed"
    );
}

/// Task 14. A worker that lost its lease can neither publish frames nor settle
/// the job, and the worker that holds it now commits exactly once.
#[tokio::test]
async fn a_worker_that_lost_its_lease_publishes_no_frames_and_settles_nothing() {
    let h = harness();
    let video = queue_a_video(&h);

    // A holds the lease and uploads a frame. It is kept aside: nothing
    // reaches the cache until a result commits.
    let lease_a = take_the_job(&h, "laptop-a");
    assert_eq!(upload_frame(&h, "token-a", video.job_id, &lease_a, 1.0, FRAME_FROM_A).await, StatusCode::NO_CONTENT);
    assert_eq!(cached_frame(&h, 1.0), None, "an uploaded frame waits for the result to commit");

    // A goes quiet and B takes the job over.
    let_the_lease_lapse(&h, video.job_id);
    let lease_b = take_the_job(&h, "laptop-b");

    // A comes back: its frame, its result and its attempt to settle are all refused.
    assert_eq!(upload_frame(&h, "token-a", video.job_id, &lease_a, 2.0, FRAME_FROM_A).await, StatusCode::CONFLICT);
    assert_eq!(deliver_video_result(&h, "token-a", video.job_id, &lease_a, 2.0).await, StatusCode::CONFLICT);
    assert_eq!(job_and_faces(&h, video.job_id, video.media_id), ("running".to_string(), None, 0));
    assert_eq!((cached_frame(&h, 1.0), cached_frame(&h, 2.0)), (None, None), "A published nothing");

    // B uploads and commits.
    assert_eq!(upload_frame(&h, "token-b", video.job_id, &lease_b, 3.0, FRAME_FROM_B).await, StatusCode::NO_CONTENT);
    assert_eq!(cached_frame(&h, 3.0), None, "B's frame waits too");
    assert_eq!(deliver_video_result(&h, "token-b", video.job_id, &lease_b, 3.0).await, StatusCode::OK);
    let (state, finished_at, faces) = job_and_faces(&h, video.job_id, video.media_id);
    assert_eq!((state.as_str(), faces), ("done", 1));
    assert!(finished_at.is_some());
    assert_eq!(cached_frame(&h, 3.0).as_deref(), Some(FRAME_FROM_B), "B's frame is the one in the cache");
    assert_eq!((cached_frame(&h, 1.0), cached_frame(&h, 2.0)), (None, None), "and none of A's is");

    // B's result delivered again, and A's arriving late: one result, one completion.
    assert_eq!(deliver_video_result(&h, "token-b", video.job_id, &lease_b, 3.0).await, StatusCode::CONFLICT);
    assert_eq!(deliver_video_result(&h, "token-a", video.job_id, &lease_a, 1.0).await, StatusCode::CONFLICT);
    assert_eq!(job_and_faces(&h, video.job_id, video.media_id), (state, finished_at, 1));
    assert_eq!(cached_frame(&h, 3.0).as_deref(), Some(FRAME_FROM_B));
}
