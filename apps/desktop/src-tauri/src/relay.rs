//! A client's one way to its server, with the server's certificate pinned.
//!
//! The webview cannot be told to trust one particular certificate: Windows'
//! WebView2 and macOS's WebKit only trust what the operating system trusts.
//! So in client mode the webview never talks to the server itself. It talks
//! to this relay, on loopback, over plain HTTP, and the relay makes the real
//! request with [`skwad_app_core::tls_pin`]: public authorities, or the
//! fingerprint the person confirmed. The same rule then holds on both
//! platforms, and for the Premiere bridge and the worker, which use it too.
//!
//! * Bound to 127.0.0.1 on a port the operating system picks, and every path
//!   starts with a random prefix made at launch, so another local program or
//!   web page cannot find it by guessing. It adds no credentials: every
//!   request still carries the person's own session token.
//! * Responses stream, so the event stream and video ranges work as before.
//! * The server address and pin are read for every request, so confirming a
//!   new address or fingerprint takes effect without a restart.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use parking_lot::Mutex;
use tower_http::cors::{AllowOrigin, CorsLayer};

use crate::client::ClientMode;

/// Uploads are bounded well under the server's own 512 MiB catalogue limit.
const MAX_REQUEST_BYTES: usize = 520 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the relay answers, for the webview: `http://127.0.0.1:<port>/<prefix>`.
pub struct RelayAddress(pub String);

/// The pinned connection to the server, shared by the relay and the
/// Premiere bridge. Rebuilt when the pin changes.
pub struct ServerLink {
    pub mode: Arc<ClientMode>,
    client: Mutex<Option<(Option<String>, reqwest::Client)>>,
}

impl ServerLink {
    pub fn new(mode: Arc<ClientMode>) -> Arc<Self> {
        Arc::new(Self {
            mode,
            client: Mutex::new(None),
        })
    }

    /// The server's address and a client that trusts it the way the person
    /// decided.
    pub fn target(&self) -> Result<(String, reqwest::Client), String> {
        let config = self.mode.config();
        let server = config
            .server_url
            .clone()
            .ok_or("this installation is not connected to a server")?;
        let pin = config.certificate_pin.clone();
        let mut cached = self.client.lock();
        if let Some((cached_pin, client)) = cached.as_ref() {
            if *cached_pin == pin {
                return Ok((server, client.clone()));
            }
        }
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(skwad_app_core::tls_pin::client_config(pin.as_deref())?)
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .map_err(|error| format!("could not build an HTTP client: {error}"))?;
        *cached = Some((pin, client.clone()));
        Ok((server, client))
    }

    /// Runs one server command as the person signed in on this computer.
    /// For the Premiere bridge, which has no webview to ask.
    pub async fn invoke(
        &self,
        command: &str,
        args: serde_json::Value,
    ) -> Result<serde_json::Value, (StatusCode, String)> {
        let token = self.mode.session().ok_or((
            StatusCode::UNAUTHORIZED,
            "sign in to SKWAD on this computer first".to_string(),
        ))?;
        let (server, client) = self
            .target()
            .map_err(|error| (StatusCode::SERVICE_UNAVAILABLE, error))?;
        let answer = client
            .post(format!("{server}/api/invoke/{command}"))
            .header("x-skwad-api", skwad_app_core::work_api::API_VERSION.to_string())
            .bearer_auth(token)
            .json(&args)
            .send()
            .await
            .map_err(|error| (StatusCode::BAD_GATEWAY, explain(&server, &error)))?;
        let status = StatusCode::from_u16(answer.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let body: serde_json::Value = answer.json().await.unwrap_or(serde_json::Value::Null);
        if status.is_success() {
            Ok(body)
        } else {
            let message = body
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("the server refused the request")
                .to_string();
            Err((status, message))
        }
    }
}

/// A message a person can act on, for a request that never got an answer.
pub fn explain(server: &str, error: &reqwest::Error) -> String {
    let mut chain = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(inner) = source {
        chain.push_str(": ");
        chain.push_str(&inner.to_string());
        source = inner.source();
    }
    if chain.contains("certificate") || chain.contains("UnknownIssuer") {
        format!(
            "{server} presented a certificate this computer has not been told to trust. If the server's \
             certificate was replaced, check its new fingerprint with whoever runs the server and confirm it here"
        )
    } else if error.is_connect() || error.is_timeout() {
        format!("nothing answered at {server}: check the address and that the server is running")
    } else {
        format!("the request to {server} failed: {chain}")
    }
}

struct RelayState {
    link: Arc<ServerLink>,
    prefix: String,
}

/// Starts the relay on its own thread and answers with its address.
pub fn start(link: Arc<ServerLink>) -> Result<String, String> {
    let listener =
        std::net::TcpListener::bind("127.0.0.1:0").map_err(|error| format!("could not open the relay: {error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("could not open the relay: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("could not open the relay: {error}"))?
        .port();
    let prefix = uuid::Uuid::new_v4().simple().to_string();
    let state = Arc::new(RelayState {
        link,
        prefix: prefix.clone(),
    });
    std::thread::Builder::new()
        .name("skwad-server-relay".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(error) => {
                    tracing::error!(%error, "could not start the server relay");
                    return;
                }
            };
            runtime.block_on(async move {
                let listener = match tokio::net::TcpListener::from_std(listener) {
                    Ok(listener) => listener,
                    Err(error) => {
                        tracing::error!(%error, "could not start the server relay");
                        return;
                    }
                };
                if let Err(error) = axum::serve(listener, router(state)).await {
                    tracing::error!(%error, "the server relay stopped");
                }
            });
        })
        .map_err(|error| format!("could not start the relay: {error}"))?;
    tracing::info!(port, "server relay listening on loopback");
    Ok(format!("http://127.0.0.1:{port}/{prefix}"))
}

/// The webview's own origins: Windows, macOS, and the development server.
const WEBVIEW_ORIGINS: &[&str] = &[
    "http://tauri.localhost",
    "https://tauri.localhost",
    "tauri://localhost",
    "http://localhost:1420",
    "http://127.0.0.1:1420",
];

fn router(state: Arc<RelayState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(
            WEBVIEW_ORIGINS
                .iter()
                .filter_map(|origin| origin.parse::<HeaderValue>().ok()),
        ))
        .allow_credentials(true)
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::RANGE,
            HeaderName::from_static("x-skwad-api"),
        ])
        .expose_headers([
            HeaderName::from_static("x-skwad-session-token"),
            header::CONTENT_RANGE,
            header::ACCEPT_RANGES,
            header::CONTENT_LENGTH,
        ]);
    Router::new().fallback(forward).layer(cors).with_state(state)
}

/// Headers that describe one connection, not the message, and are not passed on.
fn hop_by_hop(name: &HeaderName) -> bool {
    matches!(
        name.as_str(),
        "connection" | "keep-alive" | "proxy-connection" | "transfer-encoding" | "te" | "trailer" | "upgrade"
    )
}

async fn forward(State(relay): State<Arc<RelayState>>, request: Request) -> Response {
    let path = request.uri().path();
    let Some(rest) = path
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(relay.prefix.as_str()))
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let rest = rest.to_string();
    let query = request.uri().query().map(|q| format!("?{q}")).unwrap_or_default();

    let (server, client) = match relay.link.target() {
        Ok(target) => target,
        Err(message) => return message_response(StatusCode::SERVICE_UNAVAILABLE, &message),
    };
    let method = request.method().clone();
    let mut outgoing = client.request(method, format!("{server}{rest}{query}"));
    for (name, value) in request.headers() {
        // The server sees a plain client, not the webview: no origin, no
        // cookies, and identity encoding so bytes pass through unchanged.
        if hop_by_hop(name)
            || matches!(
                name.as_str(),
                "host" | "origin" | "referer" | "cookie" | "content-length" | "accept-encoding"
            )
        {
            continue;
        }
        outgoing = outgoing.header(name.as_str(), value.as_bytes());
    }
    let body = match axum::body::to_bytes(request.into_body(), MAX_REQUEST_BYTES).await {
        Ok(body) => body,
        Err(_) => return message_response(StatusCode::PAYLOAD_TOO_LARGE, "the request is too large"),
    };
    let answer = match outgoing.body(body).send().await {
        Ok(answer) => answer,
        Err(error) => return message_response(StatusCode::BAD_GATEWAY, &explain(&server, &error)),
    };

    let status = StatusCode::from_u16(answer.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut response = Response::builder().status(status);
    for (name, value) in answer.headers() {
        if hop_by_hop(name) || name == header::SET_COOKIE {
            continue;
        }
        response = response.header(name.as_str(), value.as_bytes());
    }
    response
        .body(Body::from_stream(answer.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

fn message_response(status: StatusCode, message: &str) -> Response {
    (status, axum::Json(serde_json::json!({ "message": message }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{ClientConfig, ClientMode};
    use axum::routing::{get, post};

    #[test]
    fn connection_headers_are_not_passed_on() {
        assert!(hop_by_hop(&header::CONNECTION));
        assert!(hop_by_hop(&header::TRANSFER_ENCODING));
        assert!(!hop_by_hop(&header::AUTHORIZATION));
        assert!(!hop_by_hop(&header::RANGE));
        assert!(!hop_by_hop(&HeaderName::from_static("x-skwad-api")));
    }

    /// An https server with a certificate it made itself, like an office
    /// server. Answers with its address and the certificate's fingerprint.
    fn office_server(dir: &std::path::Path) -> (String, String) {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string(), "localhost".to_string()]).unwrap();
        let fingerprint = skwad_app_core::tls_pin::fingerprint(made.cert.der());
        let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
        std::fs::write(&cert, made.cert.pem()).unwrap();
        std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
                    .await
                    .unwrap();
                // Echoes what reached it, so a test can see what the relay passed on.
                let echo = |headers: axum::http::HeaderMap| async move {
                    let seen = |name: &str| {
                        headers
                            .get(name)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string()
                    };
                    let body = serde_json::json!({
                        "authorization": seen("authorization"),
                        "api": seen("x-skwad-api"),
                        "origin": seen("origin"),
                    });
                    ([("x-skwad-session-token", "issued-token")], axum::Json(body))
                };
                let refuse = || async {
                    (
                        StatusCode::FORBIDDEN,
                        axum::Json(serde_json::json!({ "message": "not yours" })),
                    )
                };
                let app = Router::new()
                    .route("/health", get(|| async { "ok" }))
                    .route("/api/invoke/echo", post(echo))
                    .route("/api/invoke/refuse", post(refuse));
                axum_server::from_tcp_rustls(listener, config)
                    .serve(app.into_make_service())
                    .await
                    .unwrap();
            });
        });
        (format!("https://127.0.0.1:{port}"), fingerprint)
    }

    fn client_of(dir: &std::path::Path, server: &str, pin: Option<String>) -> Arc<ServerLink> {
        let paths = skwad_app_core::AppPaths::create(dir.join(uuid::Uuid::new_v4().simple().to_string())).unwrap();
        let config = ClientConfig {
            server_url: Some(server.to_string()),
            certificate_pin: pin,
            ..Default::default()
        };
        ServerLink::new(Arc::new(ClientMode::new(
            dir.to_path_buf(),
            paths,
            "test-machine".into(),
            config,
        )))
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// Retries until the servers on their own threads are listening.
    async fn get_with_retry(client: &reqwest::Client, url: &str) -> reqwest::Response {
        for _ in 0..100 {
            if let Ok(answer) = client.get(url).send().await {
                return answer;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("nothing answered at {url}");
    }

    #[test]
    fn the_webview_reaches_a_pinned_server_through_the_relay() {
        let dir = tempfile::tempdir().unwrap();
        let (server, fingerprint) = office_server(dir.path());
        let relay = start(client_of(dir.path(), &server, Some(fingerprint))).unwrap();
        let plain = reqwest::Client::new();
        runtime().block_on(async {
            let health = get_with_retry(&plain, &format!("{relay}/health")).await;
            assert_eq!(health.status(), 200);
            assert_eq!(health.text().await.unwrap(), "ok");

            let echoed = plain
                .post(format!("{relay}/api/invoke/echo"))
                .header("authorization", "Bearer the-persons-token")
                .header("x-skwad-api", "1")
                .header("origin", "http://tauri.localhost")
                .body("{}")
                .send()
                .await
                .unwrap();
            assert_eq!(echoed.status(), 200);
            assert_eq!(
                echoed.headers().get("x-skwad-session-token").unwrap(),
                "issued-token",
                "the sign-in header comes back to the webview"
            );
            let seen: serde_json::Value = echoed.json().await.unwrap();
            assert_eq!(seen["authorization"], "Bearer the-persons-token");
            assert_eq!(seen["api"], "1");
            assert_eq!(seen["origin"], "", "the server sees a plain client, not the webview");

            let refused = plain.post(format!("{relay}/api/invoke/refuse")).send().await.unwrap();
            assert_eq!(
                refused.status(),
                403,
                "the server's own answers pass through as they are"
            );
        });
    }

    #[test]
    fn a_server_whose_certificate_is_not_the_pinned_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (server, _) = office_server(dir.path());
        let wrong = skwad_app_core::tls_pin::fingerprint(b"some other certificate");
        let unpinned = start(client_of(dir.path(), &server, None)).unwrap();
        let mispinned = start(client_of(dir.path(), &server, Some(wrong))).unwrap();
        let plain = reqwest::Client::new();
        runtime().block_on(async {
            for relay in [unpinned, mispinned] {
                let answer = get_with_retry(&plain, &format!("{relay}/health")).await;
                assert_eq!(answer.status(), 502);
                let body: serde_json::Value = answer.json().await.unwrap();
                let message = body["message"].as_str().unwrap();
                assert!(message.contains("certificate"), "{message}");
            }
        });
    }

    #[test]
    fn only_the_prefix_and_only_the_webview_get_in() {
        let dir = tempfile::tempdir().unwrap();
        let (server, fingerprint) = office_server(dir.path());
        let relay = start(client_of(dir.path(), &server, Some(fingerprint))).unwrap();
        let port_only = relay.rsplit_once('/').unwrap().0.to_string();
        let plain = reqwest::Client::new();
        runtime().block_on(async {
            assert_eq!(get_with_retry(&plain, &format!("{relay}/health")).await.status(), 200);
            for guess in [
                format!("{port_only}/health"),
                format!("{port_only}/0123/health"),
                format!("{relay}x/health"),
            ] {
                assert_eq!(plain.get(&guess).send().await.unwrap().status(), 404, "{guess}");
            }

            let preflight = |origin: &'static str| {
                plain
                    .request(Method::OPTIONS, format!("{relay}/api/invoke/echo"))
                    .header("origin", origin)
                    .header("access-control-request-method", "POST")
                    .header(
                        "access-control-request-headers",
                        "authorization,content-type,x-skwad-api",
                    )
                    .send()
            };
            let windows = preflight("http://tauri.localhost").await.unwrap();
            assert_eq!(
                windows
                    .headers()
                    .get("access-control-allow-origin")
                    .and_then(|v| v.to_str().ok()),
                Some("http://tauri.localhost")
            );
            let mac = preflight("tauri://localhost").await.unwrap();
            assert!(mac.headers().get("access-control-allow-origin").is_some());
            let page = preflight("https://some-website.example").await.unwrap();
            assert!(
                page.headers().get("access-control-allow-origin").is_none(),
                "a web page in a browser is not let in"
            );
        });
    }

    #[test]
    fn the_premiere_bridge_asks_the_server_as_the_person_signed_in_here() {
        let dir = tempfile::tempdir().unwrap();
        let (server, fingerprint) = office_server(dir.path());
        let link = client_of(dir.path(), &server, Some(fingerprint));
        let warm = start(Arc::clone(&link)).unwrap();
        runtime().block_on(async {
            get_with_retry(&reqwest::Client::new(), &format!("{warm}/health")).await;

            let signed_out = link.invoke("echo", serde_json::json!({})).await.unwrap_err();
            assert_eq!(signed_out.0, StatusCode::UNAUTHORIZED);

            link.mode.set_session(Some("bridge-token".into()));
            let seen = link.invoke("echo", serde_json::json!({})).await.unwrap();
            assert_eq!(seen["authorization"], "Bearer bridge-token");
            assert_eq!(seen["api"], skwad_app_core::work_api::API_VERSION.to_string());

            let refused = link.invoke("refuse", serde_json::json!({})).await.unwrap_err();
            assert_eq!(refused, (StatusCode::FORBIDDEN, "not yours".to_string()));

            link.mode.set_session(None);
            assert_eq!(
                link.invoke("echo", serde_json::json!({})).await.unwrap_err().0,
                StatusCode::UNAUTHORIZED
            );
        });
    }
}
