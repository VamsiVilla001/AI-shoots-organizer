//! Review frames a worker has uploaded but the server has not accepted yet.
//!
//! A frame reaches the cache the review screens read only when the result that
//! goes with it commits. Until then it waits here, under the job and the lease
//! token it was uploaded with. A worker whose lease has moved on can therefore
//! neither put a frame in the cache nor disturb the frames of the machine that
//! holds the job now: the old token's folder is never read again.

use std::path::{Path, PathBuf};

use skwad_app_core::analysis::ReviewFrame;
use skwad_app_core::AppState;
use skwad_database::repo::jobs;
use skwad_database::{Database, DbError};
use skwad_media_core::VideoFrameCache;

/// Staged frames use the live cache's own file layout; the key only names a folder.
const STAGED: &str = "staged";

/// Where staged frames live: beside the live cache, never inside it.
pub fn staging_root(core: &AppState) -> PathBuf {
    core.paths.face_cache.join("video_frames_staging")
}

/// The staging for one lease. `None` unless `token` is plain letters, digits
/// and dashes, which every token the queue issues is: the token becomes a
/// folder name, so nothing else from a request is allowed to.
fn staging(root: &Path, job_id: i64, token: &str) -> Option<VideoFrameCache> {
    let plain = !token.is_empty() && token.len() <= 64 && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain.then(|| VideoFrameCache::new(root.join(job_id.to_string()).join(token)))
}

/// Runs `write` while `machine_id` holds the lease `token` on the job, and
/// returns `None`, without running it, when it does not. The job row stays
/// locked until `write` returns, and the reaper and a new claim both have to
/// update that row, so the lease cannot change hands part way through: the
/// write either happens under the lease or does not happen.
pub fn while_held<T, E: std::fmt::Display>(
    db: &Database,
    job_id: i64,
    machine_id: &str,
    token: &str,
    write: impl FnOnce() -> Result<T, E>,
) -> skwad_database::Result<Option<T>> {
    db.transaction(|tx| {
        let Some(job) = jobs::lock_held(tx, job_id, token)? else {
            return Ok(None);
        };
        if job.owner.as_deref() != Some(machine_id) {
            return Ok(None);
        }
        write().map(Some).map_err(|error| DbError::other(error.to_string()))
    })
}

/// Keeps one frame aside for the lease. `false` when `machine_id` does not hold it.
pub fn stage(
    db: &Database,
    root: &Path,
    job_id: i64,
    machine_id: &str,
    token: &str,
    timestamp: f64,
    jpeg: &[u8],
) -> skwad_database::Result<bool> {
    let Some(cache) = staging(root, job_id, token) else {
        return Ok(false);
    };
    let staged = while_held(db, job_id, machine_id, token, || cache.store_encoded(jpeg, STAGED, timestamp))?;
    Ok(staged.is_some())
}

/// The frames kept aside for the lease, oldest first.
pub fn take(root: &Path, job_id: i64, token: &str) -> Vec<ReviewFrame> {
    let Some(cache) = staging(root, job_id, token) else {
        return Vec::new();
    };
    match cache.frames(STAGED) {
        Ok(frames) => frames
            .into_iter()
            .map(|(timestamp, jpeg)| ReviewFrame { timestamp, jpeg })
            .collect(),
        Err(error) => {
            tracing::warn!(job = job_id, %error, "could not read the staged review frames");
            Vec::new()
        }
    }
}

/// Drops what one lease kept aside.
pub fn discard(root: &Path, job_id: i64, token: &str) {
    if let Some(cache) = staging(root, job_id, token) {
        remove_folder(cache.root());
    }
}

/// Drops everything kept aside for a job, whichever lease it was under.
pub fn discard_job(root: &Path, job_id: i64) {
    remove_folder(&root.join(job_id.to_string()));
}

fn remove_folder(folder: &Path) {
    match std::fs::remove_dir_all(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(folder = %folder.display(), %error, "could not clear staged review frames"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    use skwad_database::models::JobKind;
    use skwad_database::repo::shoots;
    use skwad_database::Db;

    use super::*;

    /// A job claimed by `machine-a`. Returns its id and lease token.
    fn claimed_by_a(db: &Database) -> (i64, String) {
        let mut conn = db.conn().unwrap();
        let shoot = shoots::create(&mut conn, "S", "C:\\s").unwrap();
        let id = jobs::enqueue(&mut conn, shoot.id, JobKind::AnalysePhoto, None, 100, None).unwrap();
        let job = jobs::claim_next(&mut conn, None, "machine-a").unwrap().unwrap();
        (id, job.token().unwrap().to_string())
    }

    /// The lease lapses by the clock. The reaper has not yet run when `reap` is false.
    fn lapse(db: &Database, job_id: i64, reap: bool) {
        let mut conn = db.conn().unwrap();
        conn.exec(
            "UPDATE jobs SET lease_expires_at = '2000-01-01T00:00:00Z' WHERE id = $1",
            skwad_database::params![job_id],
        )
        .unwrap();
        if reap {
            jobs::reap_expired(&mut conn).unwrap();
        }
    }

    #[test]
    fn a_frame_is_kept_for_the_lease_that_uploaded_it_and_for_no_other() {
        let db = Database::open_test().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (job, token) = claimed_by_a(&db);

        assert!(stage(&db, dir.path(), job, "machine-a", &token, 1.5, &[1, 2, 3]).unwrap());
        assert!(!stage(&db, dir.path(), job, "machine-a", "not-the-token", 2.0, &[9]).unwrap(), "wrong token");
        assert!(!stage(&db, dir.path(), job, "machine-b", &token, 2.0, &[9]).unwrap(), "right token, wrong machine");

        let taken = take(dir.path(), job, &token);
        assert_eq!(taken.len(), 1);
        assert_eq!((taken[0].timestamp, taken[0].jpeg.as_slice()), (1.5, &[1u8, 2, 3][..]));
        assert!(take(dir.path(), job, "not-the-token").is_empty());
    }

    #[test]
    fn a_lease_that_was_reissued_stages_nothing_and_the_new_holder_is_undisturbed() {
        let db = Database::open_test().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (job, old) = claimed_by_a(&db);
        assert!(stage(&db, dir.path(), job, "machine-a", &old, 1.0, &[1]).unwrap());

        lapse(&db, job, true);
        let new = {
            let mut conn = db.conn().unwrap();
            jobs::claim_next(&mut conn, None, "machine-b").unwrap().unwrap().token().unwrap().to_string()
        };
        assert!(stage(&db, dir.path(), job, "machine-b", &new, 3.0, &[3]).unwrap());

        assert!(!stage(&db, dir.path(), job, "machine-a", &old, 2.0, &[2]).unwrap(), "the old holder is refused");
        // Refusing it, and clearing what it kept, leave the new holder's frames alone.
        discard(dir.path(), job, &old);
        let kept: Vec<f64> = take(dir.path(), job, &new).iter().map(|f| f.timestamp).collect();
        assert_eq!(kept, vec![3.0]);

        discard_job(dir.path(), job);
        assert!(take(dir.path(), job, &new).is_empty());
        assert!(take(dir.path(), job, &old).is_empty());
    }

    #[test]
    fn a_token_that_is_not_a_plain_token_names_no_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("staging");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(dir.path().join("keep.txt"), b"keep").unwrap();

        for token in ["../..", "..", "a/b", "a\\b", "", &"x".repeat(65)] {
            assert!(staging(&root, 1, token).is_none(), "{token:?}");
            discard(&root, 1, token);
            assert!(take(&root, 1, token).is_empty());
        }
        assert!(dir.path().join("keep.txt").is_file(), "nothing outside the staging folder was touched");
    }

    /// The moment a paused worker comes back: its lease has lapsed by the clock
    /// but the reaper has not run. The check has passed, the write is under way,
    /// and the reaper starts. The write has to finish before the lease can change
    /// hands, and afterwards the old token writes nothing.
    #[test]
    fn the_lease_cannot_change_hands_while_a_frame_is_being_written() {
        let db = Arc::new(Database::open_test().unwrap());
        let (job, token) = claimed_by_a(&db);
        lapse(&db, job, false);

        let written = Arc::new(AtomicBool::new(false));
        let (inside_tx, inside_rx) = mpsc::channel();
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let writer = {
            let (db, written, token) = (Arc::clone(&db), Arc::clone(&written), token.clone());
            std::thread::spawn(move || {
                while_held(&db, job, "machine-a", &token, || -> Result<(), String> {
                    inside_tx.send(()).unwrap();
                    go_rx.recv_timeout(Duration::from_secs(20)).map_err(|e| e.to_string())?;
                    written.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .unwrap()
            })
        };
        inside_rx.recv_timeout(Duration::from_secs(20)).expect("the check passed and the write started");

        let reaper = {
            let (db, written) = (Arc::clone(&db), Arc::clone(&written));
            std::thread::spawn(move || {
                let mut conn = db.conn().unwrap();
                jobs::reap_expired(&mut conn).unwrap();
                written.load(Ordering::SeqCst)
            })
        };
        std::thread::sleep(Duration::from_millis(500));
        assert!(!reaper.is_finished(), "the reaper waits while a frame is written under the lease");

        go_tx.send(()).unwrap();
        assert_eq!(writer.join().unwrap(), Some(()));
        assert!(reaper.join().unwrap(), "the write was finished before the lease changed hands");

        let late = while_held(&db, job, "machine-a", &token, || -> Result<(), String> { panic!("the old token must not write") });
        assert_eq!(late.unwrap(), None);
    }
}
