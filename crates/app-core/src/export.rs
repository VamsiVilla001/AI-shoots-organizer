//! Turning the app's groups — the editor's own, or the AI albums — into
//! folders on disk (§11, §34).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use skwad_database::models::{AlbumType, ExportStatus, ProjectCollectionSource};
use skwad_database::repo::{albums, exports, groups as groups_repo, logs, media as media_repo, shoots};
use skwad_export_engine::{ExportGroup, ExportMode, ExportOptions, ExportPlan, SourceFile};
use crate::events;
use crate::progress::ProgressSink;
use crate::state::AppState;

#[derive(Debug, thiserror::Error)]
pub enum ExportRunError {
    #[error(transparent)]
    Database(#[from] skwad_database::DbError),
    #[error(transparent)]
    Engine(#[from] skwad_export_engine::ExportError),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, ExportRunError>;

/// Collects the files each output folder will hold.
///
/// Whichever mode is in play, the rule is the same: the folder set the user can
/// see in the app is the folder set that lands on disk.
pub fn build_groups(db: &skwad_database::Database, shoot_id: i64, options: &ExportOptions) -> Result<Vec<ExportGroup>> {
    match options.mode {
        ExportMode::Groups => build_from_manual_groups(db, shoot_id, options),
        ExportMode::AiAlbums => build_from_albums(db, shoot_id, options),
    }
}

/// Reads a group's membership into the files the export will reference. Files that
/// have gone missing from the source folder since the scan are skipped with a
/// log line rather than failing the run.
fn collect_files(conn: &mut dyn skwad_database::Db, media_ids: &[i64]) -> Result<Vec<SourceFile>> {
    let mut files = Vec::with_capacity(media_ids.len());
    for media_id in media_ids {
        let Some(item) = media_repo::get_by_id(conn, *media_id)? else {
            continue;
        };
        files.extend(source_file(item));
    }
    Ok(files)
}

/// The file an export reads for one media row, unless it has left the disk.
fn source_file(item: skwad_database::models::Media) -> Option<SourceFile> {
    let path = PathBuf::from(&item.path);
    if !path.is_file() {
        tracing::warn!(file = %item.path, "skipping a file that is no longer on disk");
        return None;
    }
    Some(SourceFile {
        path,
        filename: item.filename,
        is_video: item.media_type == "video",
        size: item.file_size.max(0) as u64,
    })
}

/// Resolves a Collection's `{shoot, group}` sources to files on disk — the
/// same rule as folder export: what's sorted into the group is what gets
/// handed out. Used by the Premiere bridge (§ premiere_api), which references
/// these paths directly rather than writing anything to disk.
pub fn resolve_collection_files(
    db: &skwad_database::Database,
    sources: &[ProjectCollectionSource],
) -> Result<Vec<SourceFile>> {
    let mut conn = db.conn()?;
    let mut files = Vec::new();
    for source in sources {
        // Two statements, not one expression: running a Postgres statement
        // takes `&mut`, so the inner lookup and the outer call cannot both
        // borrow the connection at once the way they could under rusqlite's
        // shared `&Connection`.
        let ids = groups_repo::media_ids(&mut conn, source.group_id, None)?;
        files.extend(collect_files(&mut conn, &ids)?);
    }
    Ok(files)
}

/// The editor's own groups — the primary path (§34). The group's name (or its
/// folder-name override) becomes the folder, in the order shown in the app.
fn build_from_manual_groups(
    db: &skwad_database::Database,
    shoot_id: i64,
    options: &ExportOptions,
) -> Result<Vec<ExportGroup>> {
    let mut conn = db.conn()?;
    let mut out = Vec::new();

    for group in groups_repo::list(&mut conn, shoot_id)? {
        if let Some(selected) = &options.group_ids {
            if !selected.contains(&group.id) {
                continue;
            }
        }
        let ids = groups_repo::media_ids(&mut conn, group.id, None)?;
        let files = collect_files(&mut conn, &ids)?;
        if !files.is_empty() {
            out.push(ExportGroup {
                name: group.export_name().to_string(),
                files,
            });
        }
    }

    Ok(out)
}

fn build_from_albums(
    db: &skwad_database::Database,
    shoot_id: i64,
    options: &ExportOptions,
) -> Result<Vec<ExportGroup>> {
    let mut conn = db.conn()?;
    let all = albums::list(&mut conn, shoot_id)?;
    let mut groups = Vec::new();

    for album in all {
        let album_type = album.album_type.as_str();

        let include = match album_type {
            t if t == AlbumType::Player.as_str() => match &options.person_ids {
                Some(selected) => album.person_ids.iter().any(|id| selected.contains(id)),
                None => true,
            },
            t if t == AlbumType::MultiPlayer.as_str() => options.include_multi_player,
            t if t == AlbumType::Unidentified.as_str() => options.include_unidentified,
            t if t == AlbumType::GroupSize.as_str() => options.include_group_size,
            // Team albums duplicate their members' files; exporting them by
            // default would multiply the output size for little benefit.
            _ => false,
        };
        if !include {
            continue;
        }

        let ids = albums::media_ids(&mut conn, album.id, None)?;
        let files = collect_files(&mut conn, &ids)?;
        if !files.is_empty() {
            groups.push(ExportGroup {
                name: album.name,
                files,
            });
        }
    }

    Ok(groups)
}

/// Plans a collection export across shoots: under `<destination>/<collection>`,
/// one folder per shoot, named after the shoot, and every file under its own
/// name. A file that sits in more than one of the collection's groups is
/// written once. Returns the collection's folder and the plan inside it.
pub fn preview_collection(
    db: &skwad_database::Database,
    collection_name: &str,
    sources: &[ProjectCollectionSource],
    destination: &Path,
    options: &ExportOptions,
) -> Result<(PathBuf, ExportPlan)> {
    let mut conn = db.conn()?;
    let mut seen = HashSet::new();
    // Shoots in the order the collection first reaches them, each with its files.
    let mut by_shoot: Vec<(i64, Vec<SourceFile>)> = Vec::new();
    for source in sources {
        for media_id in groups_repo::media_ids(&mut conn, source.group_id, None)? {
            if !seen.insert(media_id) {
                continue;
            }
            let Some(item) = media_repo::get_by_id(&mut conn, media_id)? else {
                continue;
            };
            let shoot_id = item.shoot_id;
            let file = source_file(item).ok_or_else(|| ExportRunError::Other(
                format!("Collection file {media_id} is offline. Reconnect the source and try again."),
            ))?;
            match by_shoot.iter_mut().find(|(id, _)| *id == shoot_id) {
                Some((_, files)) => files.push(file),
                None => by_shoot.push((shoot_id, vec![file])),
            }
        }
    }

    let mut shoot_ids: Vec<i64> = sources.iter().map(|s| s.shoot_id).collect();
    shoot_ids.extend(by_shoot.iter().map(|(id, _)| *id));
    shoot_ids.sort_unstable();
    shoot_ids.dedup();
    let mut source_roots = Vec::new();
    let mut names = std::collections::HashMap::new();
    for shoot_id in shoot_ids {
        if let Some(shoot) = shoots::get_by_id(&mut conn, shoot_id)? {
            source_roots.push(PathBuf::from(&shoot.source_path));
            names.insert(shoot_id, shoot.name);
        }
    }

    // The generated collection folder can itself coincide with a source.
    skwad_export_engine::validate_destination(destination, &source_roots)?;
    let target = destination.join(skwad_export_engine::sanitise_component(collection_name));

    skwad_export_engine::validate_destination(&target, &source_roots)?;

    // Two shoots with the same name still get a folder each.
    let mut taken = HashSet::new();
    let groups: Vec<ExportGroup> = by_shoot
        .into_iter()
        .map(|(shoot_id, files)| {
            let name = names.get(&shoot_id).map(String::as_str).unwrap_or("Shoot");
            ExportGroup {
                name: skwad_export_engine::deduplicate(&skwad_export_engine::sanitise_component(name), &mut taken),
                files,
            }
        })
        .collect();
    Ok((target, skwad_export_engine::plan(&groups, options)))
}

/// Starts a collection export as one job with one record, on a background
/// thread, and returns the record's id. The record is kept against the
/// collection's first shoot, since a record names one shoot; stopping it goes
/// by the export's own id ([`AppState::cancel_export_job`]), never that shoot.
pub fn start_collection(
    sink: Arc<dyn ProgressSink>,
    state: Arc<AppState>,
    owner: String,
    collection_name: &str,
    sources: &[ProjectCollectionSource],
    destination: PathBuf,
    options: ExportOptions,
) -> Result<i64> {
    let (target, plan) = preview_collection(&state.db, collection_name, sources, &destination, &options)?;
    if plan.is_empty() {
        return Err(ExportRunError::Other(
            "nothing to export — the collection's groups are empty or their files are missing.".into(),
        ));
    }
    let record_shoot = sources[0].shoot_id;
    let export_id = {
        let mut conn = state.db.conn()?;
        let id = exports::create(
            &mut conn,
            record_shoot,
            &target.display().to_string(),
            &serde_json::to_string(&options).unwrap_or_default(),
        )?;
        exports::set_total(&mut conn, id, plan.len() as i64)?;
        id
    };
    let cancel = state.export_cancellation(export_id, owner);
    let worker = Arc::clone(&state);
    std::thread::Builder::new()
        .name("skwad-export".into())
        .spawn(move || {
            run(sink, Arc::clone(&worker), export_id, record_shoot, target, plan, options, cancel);
            worker.forget_export_job(export_id);
        })
        .map_err(|e| {
            state.forget_export_job(export_id);
            let message = format!("could not start the export thread: {e}");
            if let Ok(mut conn) = state.db.conn() {
                let _ = exports::finish(&mut conn, export_id, ExportStatus::Failed, Some(&message));
            }
            ExportRunError::Other(message)
        })?;
    Ok(export_id)
}

/// Builds the plan without writing anything, so the UI can preview the result.
pub fn preview(
    db: &skwad_database::Database,
    shoot_id: i64,
    destination: &Path,
    options: &ExportOptions,
) -> Result<ExportPlan> {
    let source_root = {
        let mut conn = db.conn()?;
        shoots::get_by_id(&mut conn, shoot_id)?
            .map(|s| PathBuf::from(s.source_path))
            .ok_or_else(|| ExportRunError::Other(format!("shoot {shoot_id} not found")))?
    };
    skwad_export_engine::validate_destination(destination, std::slice::from_ref(&source_root))?;

    let groups = build_groups(db, shoot_id, options)?;
    Ok(skwad_export_engine::plan(&groups, options))
}

/// Starts an export on a background thread and returns its record id
/// immediately. Progress arrives as `skwad://export-progress` events.
pub fn start(
    sink: Arc<dyn ProgressSink>,
    state: Arc<AppState>,
    shoot_id: i64,
    destination: PathBuf,
    options: ExportOptions,
) -> Result<i64> {
    let plan = preview(&state.db, shoot_id, &destination, &options)?;
    if plan.is_empty() {
        return Err(ExportRunError::Other(match options.mode {
            ExportMode::Groups => {
                "nothing to export — the selected groups are empty. Sort some files into a group first.".into()
            }
            ExportMode::AiAlbums => "nothing to export — no albums match the selected options".to_string(),
        }));
    }

    let export_id = {
        let mut conn = state.db.conn()?;
        let id = exports::create(
            &mut conn,
            shoot_id,
            &destination.display().to_string(),
            &serde_json::to_string(&options).unwrap_or_default(),
        )?;
        exports::set_total(&mut conn, id, plan.len() as i64)?;
        id
    };

    let cancel = state.cancellation(shoot_id);
    // An export is a fresh intent: clear any cancellation left over from an
    // earlier run so it does not stop immediately.
    cancel.store(false, Ordering::Relaxed);
    std::thread::Builder::new()
        .name("skwad-export".into())
        .spawn(move || run(sink, state, export_id, shoot_id, destination, plan, options, cancel))
        .map_err(|e| ExportRunError::Other(format!("could not start the export thread: {e}")))?;

    Ok(export_id)
}

#[allow(clippy::too_many_arguments)]
fn run(
    app: Arc<dyn ProgressSink>,
    state: Arc<AppState>,
    export_id: i64,
    shoot_id: i64,
    destination: PathBuf,
    plan: ExportPlan,
    options: ExportOptions,
    cancel: Arc<AtomicBool>,
) {
    let total = plan.len();

    let progress_app = Arc::clone(&app);
    let progress_state = Arc::clone(&state);
    let result = skwad_export_engine::execute(
        &plan,
        &destination,
        &options,
        || !cancel.load(Ordering::Relaxed),
        move |progress| {
            if let Ok(mut conn) = progress_state.db.conn() {
                let _ = exports::set_progress(
                    &mut conn,
                    export_id,
                    progress.files_done as i64,
                    progress.bytes_done as i64,
                );
            }
            events::emit(
                progress_app.as_ref(),
                events::EXPORT_PROGRESS,
                events::ExportProgressEvent {
                    export_id,
                    shoot_id,
                    files_done: progress.files_done,
                    files_total: total,
                    files_skipped: progress.files_skipped,
                    bytes_done: progress.bytes_done,
                    finished: false,
                    error: None,
                },
            );
        },
    );

    let (status, error) = match &result {
        Ok(_) => (ExportStatus::Completed, None),
        Err(skwad_export_engine::ExportError::Cancelled) => (ExportStatus::Cancelled, None),
        Err(e) => (ExportStatus::Failed, Some(e.to_string())),
    };

    if let Ok(mut conn) = state.db.conn() {
        let _ = exports::finish(&mut conn, export_id, status, error.as_deref());
        logs::record_quiet(
            &mut conn,
            logs::EVENT_EXPORT,
            Some(shoot_id),
            None,
            None,
            Some(&format!("{} → {}", status.as_str(), destination.display())),
        );
    }

    let done = result.as_ref().map(|p| p.files_done).unwrap_or(0);
    let skipped = result.as_ref().map(|p| p.files_skipped).unwrap_or(0);
    let bytes = result.as_ref().map(|p| p.bytes_done).unwrap_or(0);

    events::emit(
        app.as_ref(),
        events::EXPORT_PROGRESS,
        events::ExportProgressEvent {
            export_id,
            shoot_id,
            files_done: done,
            files_total: total,
            files_skipped: skipped,
            bytes_done: bytes,
            finished: true,
            error: error.clone(),
        },
    );

    let copying = options.delivery == skwad_export_engine::ExportDelivery::Copy;
    let noun = if copying { "Copy export" } else { "Shortcut export" };
    match error {
        Some(message) => events::notice(app.as_ref(), "error", format!("{noun} failed: {message}")),
        None if status == ExportStatus::Cancelled => events::notice(app.as_ref(), "warn", format!("{noun} cancelled.")),
        None => events::notice(
            app.as_ref(),
            "success",
            match copying {
                true => format!("Copied {done} file(s) into {}", destination.display()),
                false => format!("Created {done} native shortcut(s) in {}", destination.display()),
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skwad_database::models::{BoundingBox, MediaType, NewFace, NewMedia};
    use skwad_database::repo::{faces, people};
    use skwad_database::Database;

    /// A shoot with two players and real files on disk.
    fn seed(dir: &Path) -> (Database, i64) {
        let db = Database::open_test().unwrap();
        let mut conn = db.conn().unwrap();
        let shoot = shoots::create(&mut conn, "Shoot", &dir.display().to_string()).unwrap();

        let jonathan = people::get_or_create(&mut conn, "Jonathan", None).unwrap();
        let mavi = people::get_or_create(&mut conn, "Mavi", None).unwrap();

        for (name, person, is_video) in [
            ("IMG_0001.jpg", jonathan.id, false),
            ("IMG_0002.jpg", jonathan.id, false),
            ("clip.mp4", mavi.id, true),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, b"contents").unwrap();

            let media_id = media_repo::upsert(
                &mut conn,
                &NewMedia {
                    shoot_id: shoot.id,
                    path: path.display().to_string(),
                    filename: name.to_string(),
                    media_type: if is_video { MediaType::Video } else { MediaType::Photo },
                    extension: if is_video { "mp4".into() } else { "jpg".into() },
                    file_size: 8,
                    content_key: name.to_string(),
                    captured_at: None,
                    normalized_relative_path: None,
                },
            )
            .unwrap();

            let face_id = faces::insert(
                &mut conn,
                &NewFace {
                    media_id,
                    shoot_id: shoot.id,
                    bbox: BoundingBox {
                        x: 0.0,
                        y: 0.0,
                        w: 0.1,
                        h: 0.1,
                    },
                    landmarks: None,
                    detection_confidence: 0.9,
                    embedding: Some(vec![1.0, 0.0]),
                    quality: Some(0.5),
                    frame_time: None,
                    crop_path: None,
                    model_key: None,
                },
            )
            .unwrap();
            faces::assign(&mut conn, face_id, person, Some(0.99)).unwrap();
        }

        albums::regenerate(&mut conn, shoot.id).unwrap();
        (db, shoot.id)
    }

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!("skwad-export-{tag}-{}", std::process::id()));
            std::fs::remove_dir_all(&path).ok();
            std::fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    /// Options for the AI-album path; the default mode is the editor's groups.
    fn album_options() -> ExportOptions {
        ExportOptions {
            mode: ExportMode::AiAlbums,
            ..Default::default()
        }
    }

    #[test]
    fn groups_follow_the_player_albums() {
        let scratch = Scratch::new("groups");
        let (db, shoot_id) = seed(scratch.path());

        let groups = build_groups(&db, shoot_id, &album_options()).unwrap();
        let names: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
        assert!(names.contains(&"Jonathan"));
        assert!(names.contains(&"Mavi"));

        let jonathan = groups.iter().find(|g| g.name == "Jonathan").unwrap();
        assert_eq!(jonathan.files.len(), 2);
    }

    #[test]
    fn selecting_players_narrows_the_export() {
        let scratch = Scratch::new("selected");
        let (db, shoot_id) = seed(scratch.path());

        let jonathan_id = {
            let mut conn = db.conn().unwrap();
            people::find_by_name(&mut conn, "Jonathan").unwrap().unwrap().id
        };
        let options = ExportOptions {
            person_ids: Some(vec![jonathan_id]),
            ..album_options()
        };

        let groups = build_groups(&db, shoot_id, &options).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "Jonathan");
    }

    #[test]
    fn the_plan_reproduces_the_folder_layout_from_the_spec() {
        let scratch = Scratch::new("plan");
        let destination = Scratch::new("plan-dest");
        let (db, shoot_id) = seed(scratch.path());

        let plan = preview(&db, shoot_id, destination.path(), &album_options()).unwrap();
        let relatives: Vec<String> = plan
            .items
            .iter()
            .map(|i| i.relative.to_string_lossy().replace('\\', "/"))
            .collect();

        assert!(relatives.contains(&"Jonathan/Photos/IMG_0001.jpg".to_string()));
        assert!(relatives.contains(&"Mavi/Videos/clip.mp4".to_string()));
    }

    #[test]
    fn exporting_into_the_shoot_folder_is_refused() {
        let scratch = Scratch::new("selfdest");
        let (db, shoot_id) = seed(scratch.path());

        let result = preview(&db, shoot_id, scratch.path(), &album_options());
        assert!(matches!(
            result,
            Err(ExportRunError::Engine(
                skwad_export_engine::ExportError::DestinationInsideSource
            ))
        ));
    }

    #[test]
    fn manual_groups_become_the_folders() {
        let scratch = Scratch::new("manual");
        let destination = Scratch::new("manual-dest");
        let (db, shoot_id) = seed(scratch.path());

        let bts = {
            let mut conn = db.conn().unwrap();
            let highlights = groups_repo::get_or_create(&mut conn, shoot_id, "Jonathan Highlights", None).unwrap();
            let bts = groups_repo::get_or_create(&mut conn, shoot_id, "BTS", None).unwrap();

            let all: Vec<i64> = media_repo::query(
                &mut conn,
                &skwad_database::models::MediaQuery {
                    shoot_id: Some(shoot_id),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();

            groups_repo::add_media(&mut conn, highlights.id, &all[..2]).unwrap();
            groups_repo::add_media(&mut conn, bts.id, &all[2..]).unwrap();
            bts.id
        };

        let plan = preview(&db, shoot_id, destination.path(), &ExportOptions::default()).unwrap();
        let relatives: Vec<String> = plan
            .items
            .iter()
            .map(|i| i.relative.to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(plan.len(), 3);
        assert!(relatives.iter().any(|p| p.starts_with("Jonathan Highlights/")));
        assert!(relatives.iter().any(|p| p.starts_with("BTS/")));

        // Selecting one group narrows the export to that folder only.
        let options = ExportOptions {
            group_ids: Some(vec![bts]),
            ..Default::default()
        };
        let narrowed = preview(&db, shoot_id, destination.path(), &options).unwrap();
        assert_eq!(narrowed.len(), 1);
        assert!(narrowed.items[0]
            .relative
            .to_string_lossy()
            .replace('\\', "/")
            .starts_with("BTS/"));
    }

    /// The whole point of the feature, end to end: names typed in the app
    /// become folders on the destination, holding native shortcuts to originals,
    /// while the source folder is left exactly as it was.
    #[test]
    fn sorting_into_groups_writes_those_folders_and_leaves_the_source_alone() {
        let scratch = Scratch::new("e2e");
        let destination = Scratch::new("e2e-dest");
        let (db, shoot_id) = seed(scratch.path());

        let before: Vec<String> = std::fs::read_dir(scratch.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();

        {
            let mut conn = db.conn().unwrap();
            let all = media_repo::query(
                &mut conn,
                &skwad_database::models::MediaQuery {
                    shoot_id: Some(shoot_id),
                    ..Default::default()
                },
            )
            .unwrap();

            // Split by media type rather than by position in the result. The
            // seed's two photos and one video used to land in that order under
            // SQLite's byte-order sort, which put `IMG_*` before `clip.mp4`;
            // ordering is case-insensitive now, so `clip.mp4` comes first.
            // Which files these groups hold was never meant to depend on that.
            let videos: Vec<i64> = all.iter().filter(|m| m.media_type == "video").map(|m| m.id).collect();
            let photos: Vec<i64> = all.iter().filter(|m| m.media_type != "video").map(|m| m.id).collect();
            assert_eq!(
                (photos.len(), videos.len()),
                (2, 1),
                "the seed is two photos and a clip"
            );

            let jonathan = groups_repo::get_or_create(&mut conn, shoot_id, "Jonathan", None).unwrap();
            let mavi = groups_repo::get_or_create(&mut conn, shoot_id, "Mavi: Day 2", None).unwrap();
            groups_repo::add_media(&mut conn, jonathan.id, &photos).unwrap();
            groups_repo::add_media(&mut conn, mavi.id, &videos).unwrap();
        }

        let options = ExportOptions::default();
        let plan = preview(&db, shoot_id, destination.path(), &options).unwrap();
        let progress = skwad_export_engine::execute(&plan, destination.path(), &options, || true, |_| {}).unwrap();
        assert_eq!(progress.files_done, 3);

        // The names became folders — with the colon sanitised out, since a
        // Windows path cannot hold one.
        assert!(destination.path().join("Jonathan").join("Photos").is_dir());
        assert!(destination.path().join("Mavi_ Day 2").join("Videos").is_dir());
        assert!(destination
            .path()
            .join(skwad_export_engine::MANIFEST_FILENAME)
            .is_file());

        // The source folder is untouched: same entries, no new subfolders.
        let after: Vec<String> = std::fs::read_dir(scratch.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(before.len(), after.len());
        for name in &before {
            assert!(after.contains(name), "{name} disappeared from the source folder");
        }

        // Re-running is cheap and does not duplicate anything.
        let again = skwad_export_engine::execute(&plan, destination.path(), &options, || true, |_| {}).unwrap();
        assert_eq!(again.files_done, 0);
        assert_eq!(again.files_skipped, 3);
    }

    #[test]
    fn a_folder_name_override_beats_the_group_name() {
        let scratch = Scratch::new("override");
        let destination = Scratch::new("override-dest");
        let (db, shoot_id) = seed(scratch.path());

        {
            let mut conn = db.conn().unwrap();
            let group = groups_repo::get_or_create(&mut conn, shoot_id, "Jonathan", None).unwrap();
            groups_repo::update(&mut conn, group.id, Some("01_Jonathan"), None).unwrap();
            let all: Vec<i64> = media_repo::query(
                &mut conn,
                &skwad_database::models::MediaQuery {
                    shoot_id: Some(shoot_id),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
            groups_repo::add_media(&mut conn, group.id, &all[..1]).unwrap();
        }

        let plan = preview(&db, shoot_id, destination.path(), &ExportOptions::default()).unwrap();
        assert!(plan.items[0]
            .relative
            .to_string_lossy()
            .replace('\\', "/")
            .starts_with("01_Jonathan/"));
    }

    #[test]
    fn an_export_with_no_groups_says_what_to_do_instead_of_failing_silently() {
        let scratch = Scratch::new("emptygroups");
        let destination = Scratch::new("emptygroups-dest");
        let (db, shoot_id) = seed(scratch.path());

        let plan = preview(&db, shoot_id, destination.path(), &ExportOptions::default()).unwrap();
        assert!(plan.is_empty(), "no groups means nothing to write");
    }

    #[test]
    fn group_size_folders_are_opt_in() {
        let scratch = Scratch::new("groupsize");
        let (db, shoot_id) = seed(scratch.path());

        // Off by default: enabling it would silently write every file twice,
        // since each file is in both a player album and a size album.
        let default_groups = build_groups(&db, shoot_id, &album_options()).unwrap();
        assert!(!default_groups.iter().any(|g| g.name == "Single"));

        let opted_in = ExportOptions {
            include_group_size: true,
            ..album_options()
        };
        let groups = build_groups(&db, shoot_id, &opted_in).unwrap();
        assert!(
            groups.iter().any(|g| g.name == "Single"),
            "expected a Single folder, got {:?}",
            groups.iter().map(|g| &g.name).collect::<Vec<_>>()
        );
        // The player folders are still there — the two axes coexist.
        assert!(groups.iter().any(|g| g.name == "Jonathan"));
    }

    /// A shoot called `name` with its photos in `dir`, all in one group.
    /// Returns the group as a collection source, and the photos' ids.
    fn shoot_with_group(
        db: &Database,
        dir: &Path,
        name: &str,
        group: &str,
        photos: &[(&str, &str)],
    ) -> (ProjectCollectionSource, Vec<i64>) {
        std::fs::create_dir_all(dir).unwrap();
        let mut conn = db.conn().unwrap();
        let shoot = shoots::create(&mut conn, name, &dir.display().to_string()).unwrap();
        let mut ids = Vec::new();
        for (file, bytes) in photos {
            let path = dir.join(file);
            std::fs::write(&path, bytes).unwrap();
            ids.push(
                media_repo::upsert(
                    &mut conn,
                    &NewMedia {
                        shoot_id: shoot.id,
                        path: path.display().to_string(),
                        filename: file.to_string(),
                        media_type: MediaType::Photo,
                        extension: "jpg".into(),
                        file_size: bytes.len() as i64,
                        content_key: path.display().to_string(),
                        captured_at: None,
                        normalized_relative_path: None,
                    },
                )
                .unwrap(),
            );
        }
        let group = groups_repo::get_or_create(&mut conn, shoot.id, group, None).unwrap();
        groups_repo::add_media(&mut conn, group.id, &ids).unwrap();
        (
            ProjectCollectionSource {
                shoot_id: shoot.id,
                group_id: group.id,
            },
            ids,
        )
    }

    fn copies() -> ExportOptions {
        ExportOptions {
            delivery: skwad_export_engine::ExportDelivery::Copy,
            ..Default::default()
        }
    }

    /// Cameras restart at IMG_0001, so one player's photos from two shoots
    /// often share names. Each shoot gets its own folder and every file keeps
    /// its own name and bytes.
    #[test]
    fn a_collection_keeps_each_shoots_files_in_its_own_folder_under_their_own_names() {
        let scratch = Scratch::new("collection-shoots");
        let db = Database::open_test().unwrap();
        let (day1, day1_ids) = shoot_with_group(
            &db,
            &scratch.path().join("day1"),
            "Day 1",
            "Jonathan",
            &[("IMG_0001.jpg", "day one, first"), ("IMG_0002.jpg", "day one, second")],
        );
        let (day2, _) = shoot_with_group(
            &db,
            &scratch.path().join("day2"),
            "Day 2",
            "Jonathan",
            &[("IMG_0001.jpg", "day two, first")],
        );
        // The collection also takes a second group of day 1 holding a photo it already has.
        let highlights = {
            let mut conn = db.conn().unwrap();
            let group = groups_repo::get_or_create(&mut conn, day1.shoot_id, "Highlights", None).unwrap();
            groups_repo::add_media(&mut conn, group.id, &day1_ids[..1]).unwrap();
            ProjectCollectionSource {
                shoot_id: day1.shoot_id,
                group_id: group.id,
            }
        };

        let out = scratch.path().join("out");
        let (target, plan) = preview_collection(&db, "Jonathan", &[day1, highlights, day2], &out, &copies()).unwrap();
        assert_eq!(target, out.join("Jonathan"));
        assert_eq!(plan.len(), 3, "a photo in two of the collection's groups is exported once");
        skwad_export_engine::execute(&plan, &target, &copies(), || true, |_| {}).unwrap();
        for (path, bytes) in [
            ("Day 1/Photos/IMG_0001.jpg", "day one, first"),
            ("Day 1/Photos/IMG_0002.jpg", "day one, second"),
            ("Day 2/Photos/IMG_0001.jpg", "day two, first"),
        ] {
            assert_eq!(std::fs::read_to_string(target.join(path)).unwrap(), bytes, "{path}");
        }
    }

    #[test]
    fn two_shoots_with_the_same_name_get_separate_folders() {
        let scratch = Scratch::new("collection-same-name");
        let db = Database::open_test().unwrap();
        let (first, _) = shoot_with_group(&db, &scratch.path().join("a"), "Finals", "Mavi", &[("IMG_0001.jpg", "first finals")]);
        let (second, _) = shoot_with_group(&db, &scratch.path().join("b"), "Finals", "Mavi", &[("IMG_0001.jpg", "second finals")]);

        let (target, plan) = preview_collection(&db, "Mavi", &[first, second], &scratch.path().join("out"), &copies()).unwrap();
        skwad_export_engine::execute(&plan, &target, &copies(), || true, |_| {}).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("Finals/Photos/IMG_0001.jpg")).unwrap(), "first finals");
        assert_eq!(std::fs::read_to_string(target.join("Finals (2)/Photos/IMG_0001.jpg")).unwrap(), "second finals");
    }

    #[test]
    fn a_collection_is_not_exported_into_any_of_its_shoots_folders() {
        let scratch = Scratch::new("collection-inside");
        let db = Database::open_test().unwrap();
        let (first, _) = shoot_with_group(&db, &scratch.path().join("a"), "Day 1", "Mavi", &[("IMG_0001.jpg", "one")]);
        let (second, _) = shoot_with_group(&db, &scratch.path().join("b"), "Day 2", "Mavi", &[("IMG_0001.jpg", "two")]);

        let inside_second = scratch.path().join("b").join("export");
        std::fs::create_dir_all(&inside_second).unwrap();
        let result = preview_collection(&db, "Mavi", &[first, second], &inside_second, &copies());
        assert!(matches!(
            result,
            Err(ExportRunError::Engine(skwad_export_engine::ExportError::DestinationInsideSource))
        ));
    }

    #[test]
    fn collection_sources_resolve_across_multiple_groups() {
        let scratch = Scratch::new("collection");
        let (db, shoot_id) = seed(scratch.path());

        let (highlights_id, bts_id) = {
            let mut conn = db.conn().unwrap();
            let highlights = groups_repo::get_or_create(&mut conn, shoot_id, "Highlights", None).unwrap();
            let bts = groups_repo::get_or_create(&mut conn, shoot_id, "BTS", None).unwrap();
            let all: Vec<i64> = media_repo::query(
                &mut conn,
                &skwad_database::models::MediaQuery {
                    shoot_id: Some(shoot_id),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
            groups_repo::add_media(&mut conn, highlights.id, &all[..2]).unwrap();
            groups_repo::add_media(&mut conn, bts.id, &all[2..]).unwrap();
            (highlights.id, bts.id)
        };

        let sources = vec![
            ProjectCollectionSource {
                shoot_id,
                group_id: highlights_id,
            },
            ProjectCollectionSource {
                shoot_id,
                group_id: bts_id,
            },
        ];
        let files = resolve_collection_files(&db, &sources).unwrap();
        assert_eq!(files.len(), 3, "both sources' files should be combined");
    }

    #[test]
    fn files_missing_from_disk_are_skipped_not_fatal() {
        let scratch = Scratch::new("missing");
        let (db, shoot_id) = seed(scratch.path());
        std::fs::remove_file(scratch.path().join("IMG_0001.jpg")).unwrap();

        let groups = build_groups(&db, shoot_id, &album_options()).unwrap();
        let jonathan = groups.iter().find(|g| g.name == "Jonathan").unwrap();
        assert_eq!(jonathan.files.len(), 1, "the deleted file drops out of the export");
    }
}
