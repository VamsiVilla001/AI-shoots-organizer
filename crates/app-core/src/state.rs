//! Shared application state.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use skwad_database::Database;
use skwad_catalogue::CatalogueSummary;
use skwad_media_core::{ThumbnailCache, VideoFrameCache, VideoProxyCache};
use zeroize::Zeroizing;

use crate::paths::AppPaths;
use crate::settings::AppSettings;
use crate::throttle::{AttemptLimiter, Policy};

/// A `.skwad` catalogue somebody opened in this process, kept decrypted in
/// memory for as long as it is being browsed. Keyed by the front end — the
/// desktop uses the package id, a server scopes the key by session so one
/// person's catalogue is never visible to another.
pub struct LoadedCatalogue {
    pub package_id: String,
    pub revision_id: String,
    pub summary: CatalogueSummary,
    /// The decrypted portable catalogue bytes. Zeroed on drop.
    pub catalogue: Zeroizing<Vec<u8>>,
}

/// A file the Premiere panel should import once it next polls (§ premiere_api).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PremiereJobFile {
    pub path: String,
    pub filename: String,
    pub is_video: bool,
}

/// One "send to Premiere" request, queued by a context-menu action in this
/// app and picked up by the UXP panel's poll loop — the desktop process has
/// no way to call into Premiere's scripting API itself.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PremiereJob {
    pub id: String,
    pub label: String,
    pub files: Vec<PremiereJobFile>,
    /// `Some(name)` creates/reuses a bin with that name (a Collection send —
    /// its files belong together as a set). `None` imports straight into the
    /// project root: a one-off file (or an ad-hoc multi-select) someone can
    /// bin themselves if they want to, rather than one auto-named bin per
    /// send.
    pub bin: Option<String>,
}

pub struct AppState {
    pub db: Database,
    pub paths: AppPaths,
    pub thumbnails: ThumbnailCache,
    pub proxies: VideoProxyCache,
    pub video_frames: VideoFrameCache,
    /// Base URL the webview uses to fetch media through our custom protocol.
    pub media_url_base: String,
    /// This installation's identity on the job queue — the `owner` written
    /// into every lease it claims. See `machine.rs`.
    pub machine_id: String,
    /// Where this installation keeps the machine half of its settings.
    machine_settings_file: PathBuf,

    settings: RwLock<AppSettings>,
    /// Bumped whenever *anything* about this machine's effective settings
    /// changes. Local workers watch this and rebuild their inference
    /// sessions, so a threshold or accelerator change takes effect without
    /// restarting the application.
    settings_version: AtomicU64,
    /// Bumped only when the library-wide half changes — the half every
    /// machine must agree on. This is what remote workers are told about on
    /// the heartbeat; a machine-local change is nobody else's business.
    library_version: AtomicU64,

    /// Per-shoot cancellation flags, checked inside long-running stages.
    cancellations: Mutex<HashMap<i64, Arc<AtomicBool>>>,
    /// Cancellation flags of exports that span shoots, by export id. Kept
    /// apart from the per-shoot flags so stopping one never pauses a shoot.
    export_cancellations: Mutex<HashMap<i64, (String, Arc<AtomicBool>)>>,
    /// Why a shoot's queue is stalled (missing FFmpeg, missing models), kept
    /// only in memory: a blockage is a fact about this run, not about the
    /// stored job. Entries age out on their own once work resumes.
    /// Keyed by shoot and by the machine that hit the blockage (`None` for
    /// this one), so one laptop without FFmpeg does not look like the
    /// whole library being stuck.
    blockages: Mutex<HashMap<(i64, Option<String>), Blockage>>,
    /// Global pause for the worker pool.
    paused: AtomicBool,
    /// Whether seeded and reset accounts must change their password before
    /// they can sign in. Off for a local app operating on its own library —
    /// the testing posture it always had — and turned on by the server, where
    /// a seeded shared password on a LAN listener would be a security bug.
    enforce_password_change: AtomicBool,
    /// Wrong-password counter for sign-in, per account.
    pub sign_in_limiter: AttemptLimiter,
    scheduler: Mutex<Scheduler>,
    shutdown: Arc<AtomicBool>,
    pub loaded_catalogues: Mutex<HashMap<String, LoadedCatalogue>>,
    /// Jobs waiting for the Premiere panel's next poll. Drained (not just
    /// read) on fetch: the one local panel is the only consumer, so there is
    /// no ack protocol to build — whatever is queued when it polls is the
    /// answer.
    /// Keyed by the account that sent them: on a shared server each person's
    /// panel picks up their own sends and nobody else's.
    premiere_queue: Mutex<HashMap<String, Vec<PremiereJob>>>,
}

#[derive(Default)]
struct Scheduler {
    paused_shoots: HashSet<i64>,
    last_compute_shoot: Option<i64>,
    last_io_shoot: Option<i64>,
}

impl AppState {
    /// A blockage is re-recorded every few seconds while it persists, so an
    /// entry older than this belongs to work that has since moved on.
    const BLOCKAGE_TTL: Duration = Duration::from_secs(20);

    pub fn new(
        db: Database,
        paths: AppPaths,
        settings: AppSettings,
        media_url_base: String,
        machine_id: impl Into<String>,
        machine_settings_file: impl Into<PathBuf>,
    ) -> Self {
        let thumbnails = ThumbnailCache::new(&paths.thumbnails);
        let proxies = VideoProxyCache::new(&paths.proxies);
        let video_frames = VideoFrameCache::new(paths.face_cache.join("video_frames"));
        Self {
            db,
            thumbnails,
            proxies,
            video_frames,
            paths,
            media_url_base,
            machine_id: machine_id.into(),
            machine_settings_file: machine_settings_file.into(),
            settings: RwLock::new(settings),
            settings_version: AtomicU64::new(1),
            library_version: AtomicU64::new(1),
            cancellations: Mutex::new(HashMap::new()),
            export_cancellations: Mutex::new(HashMap::new()),
            blockages: Mutex::new(HashMap::new()),
            paused: AtomicBool::new(false),
            enforce_password_change: AtomicBool::new(false),
            sign_in_limiter: AttemptLimiter::new(Policy::SIGN_IN),
            scheduler: Mutex::new(Scheduler::default()),
            shutdown: Arc::new(AtomicBool::new(false)),
            loaded_catalogues: Mutex::new(HashMap::new()),
            premiere_queue: Mutex::new(HashMap::new()),
        }
    }

    /// Queues a "send to Premiere" job for `account`'s panel to pick up on its
    /// next poll. `bin` names the bin to create/reuse, or `None` to import
    /// straight into the project root. A panel that never polls does not grow
    /// the queue without limit: past [`Self::PREMIERE_QUEUE_LIMIT`] the oldest
    /// job goes.
    pub fn enqueue_premiere_job(
        &self,
        account: &str,
        label: String,
        bin: Option<String>,
        files: Vec<PremiereJobFile>,
    ) -> PremiereJob {
        let job = PremiereJob {
            id: uuid::Uuid::new_v4().to_string(),
            label,
            files,
            bin,
        };
        let mut queues = self.premiere_queue.lock();
        let queue = queues.entry(account.to_owned()).or_default();
        queue.push(job.clone());
        if queue.len() > Self::PREMIERE_QUEUE_LIMIT {
            let excess = queue.len() - Self::PREMIERE_QUEUE_LIMIT;
            queue.drain(..excess);
        }
        job
    }

    /// Returns every job queued for `account` since its last drain, clearing
    /// that account's queue only.
    pub fn drain_premiere_queue(&self, account: &str) -> Vec<PremiereJob> {
        self.premiere_queue.lock().remove(account).unwrap_or_default()
    }

    /// Jobs kept per account for a panel that is not polling.
    pub const PREMIERE_QUEUE_LIMIT: usize = 50;

    pub fn settings(&self) -> AppSettings {
        self.settings.read().clone()
    }

    pub fn settings_version(&self) -> u64 {
        self.settings_version.load(Ordering::Acquire)
    }

    /// The version of the library-wide half only. See [`Self::library_version`]
    /// on the struct for why it is separate.
    pub fn library_version(&self) -> u64 {
        self.library_version.load(Ordering::Acquire)
    }

    /// Replaces the settings, persists each half to its own home and signals
    /// workers to reload. The library version only moves when the library
    /// half actually changed, so a machine-local tweak does not make every
    /// other worker in the fleet rebuild its sessions.
    pub fn update_settings(&self, next: AppSettings) -> skwad_database::Result<AppSettings> {
        let next = next.sanitised();
        let library_changed = {
            let current = self.settings.read();
            current.library() != next.library()
        };
        next.save(&self.db, &self.machine_settings_file)?;
        *self.settings.write() = next.clone();
        self.settings_version.fetch_add(1, Ordering::Release);
        if library_changed {
            self.library_version.fetch_add(1, Ordering::Release);
        }
        Ok(next)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn enforce_password_change(&self) -> bool {
        self.enforce_password_change.load(Ordering::Relaxed)
    }

    pub fn set_enforce_password_change(&self, enforce: bool) {
        self.enforce_password_change.store(enforce, Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn is_shoot_paused(&self, shoot_id: i64) -> bool {
        self.is_paused() || self.scheduler.lock().paused_shoots.contains(&shoot_id)
    }

    pub fn set_shoot_paused(&self, shoot_id: i64, paused: bool) {
        let mut scheduler = self.scheduler.lock();
        if paused {
            scheduler.paused_shoots.insert(shoot_id);
        } else {
            scheduler.paused_shoots.remove(&shoot_id);
        }
    }

    /// Serialize only claims, never decoding/inference. All compute workers
    /// share one cursor, so separate workers cannot each favour the first shoot.
    pub fn claim_job(
        &self,
        conn: &mut dyn skwad_database::Db,
        lane: skwad_database::repo::jobs::WorkerLane,
    ) -> skwad_database::Result<Option<skwad_database::models::Job>> {
        self.claim_job_as(conn, lane, &self.machine_id)
    }

    /// [`Self::claim_job`] with the lease recorded under another machine's
    /// id — what the server does on behalf of a client worker. Pause and
    /// cancellation apply exactly as they do to its own workers.
    pub fn claim_job_as(
        &self,
        conn: &mut dyn skwad_database::Db,
        lane: skwad_database::repo::jobs::WorkerLane,
        owner: &str,
    ) -> skwad_database::Result<Option<skwad_database::models::Job>> {
        use skwad_database::repo::jobs::{self, WorkerLane};
        let mut scheduler = self.scheduler.lock();
        if self.is_paused() || self.is_shutting_down() {
            return Ok(None);
        }
        let mut excluded: Vec<i64> = scheduler.paused_shoots.iter().copied().collect();
        excluded.extend(
            self.cancellations
                .lock()
                .iter()
                .filter(|(_, flag)| flag.load(Ordering::Relaxed))
                .map(|(id, _)| *id),
        );
        let cursor = match lane {
            WorkerLane::Io => &mut scheduler.last_io_shoot,
            _ => &mut scheduler.last_compute_shoot,
        };
        let job = jobs::claim_next_parallel(conn, lane, *cursor, &excluded, owner)?;
        if let Some(job) = &job {
            *cursor = Some(job.shoot_id);
        }
        Ok(job)
    }

    pub fn shutdown_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.shutdown)
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutdown.load(Ordering::Relaxed)
    }

    pub fn begin_shutdown(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        for flag in self.cancellations.lock().values() {
            flag.store(true, Ordering::Relaxed);
        }
        for (_, flag) in self.export_cancellations.lock().values() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// The cancellation flag of a running cross-shoot export, created when it starts.
    pub fn export_cancellation(&self, export_id: i64, owner: String) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.export_cancellations.lock().insert(export_id, (owner, Arc::clone(&flag)));
        flag
    }

    /// Stops a running cross-shoot export. False when none has that id.
    pub fn cancel_export_job(&self, export_id: i64, caller: &str) -> bool {
        match self.export_cancellations.lock().get(&export_id) {
            Some((owner, flag)) if owner == caller => {
                flag.store(true, Ordering::Relaxed);
                true
            }
            _ => false,
        }
    }

    /// Drops a finished cross-shoot export's flag.
    pub fn forget_export_job(&self, export_id: i64) {
        self.export_cancellations.lock().remove(&export_id);
    }

    /// Returns the cancellation flag for a shoot, creating it if needed.
    pub fn cancellation(&self, shoot_id: i64) -> Arc<AtomicBool> {
        Arc::clone(
            self.cancellations
                .lock()
                .entry(shoot_id)
                .or_insert_with(|| Arc::new(AtomicBool::new(false))),
        )
    }

    pub fn cancel_shoot(&self, shoot_id: i64) {
        self.cancellation(shoot_id).store(true, Ordering::Relaxed);
    }

    /// Clears a shoot's cancellation so processing can be started again.
    pub fn resume_shoot(&self, shoot_id: i64) {
        self.cancellation(shoot_id).store(false, Ordering::Relaxed);
        self.set_shoot_paused(shoot_id, false);
    }

    pub fn is_cancelled(&self, shoot_id: i64) -> bool {
        self.cancellations
            .lock()
            .get(&shoot_id)
            .is_some_and(|f| f.load(Ordering::Relaxed))
    }

    /// Records why a shoot's queue cannot move. Workers refresh this on every
    /// blocked attempt, so it stays current while the blockage lasts.
    pub fn record_blockage(&self, shoot_id: i64, kind: &str, reason: &str) {
        self.record_blockage_for(None, shoot_id, kind, reason);
    }

    /// [`Self::record_blockage`] on behalf of a named remote worker.
    pub fn record_blockage_for(&self, machine: Option<&str>, shoot_id: i64, kind: &str, reason: &str) {
        self.blockages.lock().insert(
            (shoot_id, machine.map(str::to_string)),
            Blockage {
                kind: kind.to_string(),
                reason: reason.to_string(),
                machine: machine.map(str::to_string),
                at: Instant::now(),
            },
        );
    }

    /// The current blockage for a shoot, if a worker hit one recently.
    ///
    /// Nothing clears these explicitly: the moment work runs again the entry
    /// stops being refreshed and expires, which is also how a blockage fixed
    /// outside the app (installing FFmpeg) disappears from the UI on its own.
    pub fn blockage(&self, shoot_id: i64) -> Option<Blockage> {
        let mut blockages = self.blockages.lock();
        blockages.retain(|_, blockage| blockage.at.elapsed() < Self::BLOCKAGE_TTL);
        // This machine's own blockage first: it is the one the person looking
        // at this screen can fix. Otherwise the most recent remote one.
        blockages
            .iter()
            .filter(|((shoot, _), _)| *shoot == shoot_id)
            .max_by_key(|((_, machine), blockage)| (machine.is_none(), blockage.at))
            .map(|(_, blockage)| blockage.clone())
    }
}

/// A stalled queue, remembered long enough to explain itself in the UI.
#[derive(Debug, Clone)]
pub struct Blockage {
    /// The [`skwad_database::models::JobKind`] that could not run.
    pub kind: String,
    pub reason: String,
    /// The remote worker that reported it; `None` for this machine.
    pub machine: Option<String>,
    at: Instant,
}

impl Blockage {
    /// The reason as the progress panel shows it, naming the machine when
    /// it is not this one.
    pub fn describe(&self) -> String {
        match &self.machine {
            Some(machine) => format!("{machine}: {}", self.reason),
            None => self.reason.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `row_one` below comes from the `Db` trait.
    use skwad_database::Db;

    fn state() -> AppState {
        let temp = std::env::temp_dir().join(format!("skwad-state-{}", std::process::id()));
        let paths = AppPaths::create(&temp).unwrap();
        AppState::new(
            Database::open_test().unwrap(),
            paths,
            AppSettings::default(),
            "skwadmedia://localhost".into(),
            "test-machine",
            temp.join(format!("machine-{}.json", uuid::Uuid::new_v4())),
        )
    }

    #[test]
    fn updating_settings_bumps_the_version() {
        let state = state();
        let before = state.settings_version();
        let library_before = state.library_version();

        let mut next = state.settings();
        next.recognition_threshold = 0.66;
        state.update_settings(next).unwrap();

        assert!(state.settings_version() > before, "workers need a signal to reload");
        assert!(state.library_version() > library_before, "a threshold is library-wide");
        assert!((state.settings().recognition_threshold - 0.66).abs() < 1e-6);
    }

    /// An accelerator or thread-count change is this machine's business only:
    /// local workers reload, but the library version — what the rest of the
    /// fleet watches — must not move.
    #[test]
    fn a_machine_local_change_does_not_bump_the_library_version() {
        let state = state();
        let before = state.settings_version();
        let library_before = state.library_version();

        let mut next = state.settings();
        next.accelerator = skwad_face_detection::Accelerator::Cpu;
        next.ffmpeg_directory = Some("C:\\tools\\ffmpeg".into());
        state.update_settings(next).unwrap();

        assert!(state.settings_version() > before);
        assert_eq!(state.library_version(), library_before);
    }

    #[test]
    fn settings_are_sanitised_on_the_way_in() {
        let state = state();
        let mut wild = state.settings();
        wild.recognition_threshold = 99.0;
        let stored = state.update_settings(wild).unwrap();
        assert!(stored.recognition_threshold <= 0.99);
    }

    #[test]
    fn cancellation_is_per_shoot_and_reversible() {
        let state = state();
        assert!(!state.is_cancelled(1));

        state.cancel_shoot(1);
        assert!(state.is_cancelled(1));
        assert!(!state.is_cancelled(2), "cancelling one shoot must not stop another");

        state.resume_shoot(1);
        assert!(!state.is_cancelled(1));
    }

    #[test]
    fn pausing_one_shoot_does_not_pause_other_shoots_or_consume_attempts() {
        use skwad_database::{
            models::JobKind,
            repo::{jobs, shoots},
        };
        let state = state();
        let mut conn = state.db.conn().unwrap();
        let a = shoots::create(&mut conn, "A", "A").unwrap();
        let b = shoots::create(&mut conn, "B", "B").unwrap();
        let a_job = jobs::enqueue(&mut conn, a.id, JobKind::AnalyseVideo, None, 120, None).unwrap();
        let b_job = jobs::enqueue(&mut conn, b.id, JobKind::AnalyseVideo, None, 120, None).unwrap();
        state.set_shoot_paused(a.id, true);
        assert!(state.is_shoot_paused(a.id));
        assert!(!state.is_shoot_paused(b.id));
        assert!(!state.is_paused());
        assert_eq!(
            state
                .claim_job(&mut conn, jobs::WorkerLane::Compute)
                .unwrap()
                .unwrap()
                .id,
            b_job
        );
        assert!(state.claim_job(&mut conn, jobs::WorkerLane::Compute).unwrap().is_none());
        let attempts: i64 = conn
            .row_one(
                "SELECT attempts FROM jobs WHERE id = $1",
                skwad_database::params![a_job],
            )
            .unwrap()
            .get(0);
        assert_eq!(attempts, 0);
        state.set_shoot_paused(a.id, false);
        assert_eq!(
            state
                .claim_job(&mut conn, jobs::WorkerLane::Compute)
                .unwrap()
                .unwrap()
                .id,
            a_job
        );
    }

    #[test]
    fn parallel_worker_claims_are_distinct_and_shared_across_shoots() {
        use skwad_database::{
            models::JobKind,
            repo::{jobs, shoots},
        };
        let state = Arc::new(state());
        {
            let mut conn = state.db.conn().unwrap();
            for name in ["A", "B"] {
                let shoot = shoots::create(&mut conn, name, name).unwrap();
                for _ in 0..4 {
                    jobs::enqueue(&mut conn, shoot.id, JobKind::AnalyseVideo, None, 120, None).unwrap();
                }
            }
        }
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let state = Arc::clone(&state);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    let mut conn = state.db.conn().unwrap();
                    state.claim_job(&mut conn, jobs::WorkerLane::Compute).unwrap().unwrap()
                })
            })
            .collect();
        let jobs: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(jobs.iter().map(|j| j.id).collect::<HashSet<_>>().len(), 4);
        let mut counts = HashMap::new();
        for job in jobs {
            *counts.entry(job.shoot_id).or_insert(0) += 1;
        }
        assert_eq!(counts.values().copied().collect::<Vec<_>>(), vec![2, 2]);
    }

    #[test]
    fn premiere_jobs_are_returned_once_and_only_once() {
        let state = state();
        assert!(state.drain_premiere_queue("me").is_empty());

        state.enqueue_premiere_job(
            "me",
            "Highlights".into(),
            Some("Highlights".into()),
            vec![PremiereJobFile {
                path: "/a.mp4".into(),
                filename: "a.mp4".into(),
                is_video: true,
            }],
        );
        state.enqueue_premiere_job("me", "a.mp4".into(), None, vec![]);

        let drained = state.drain_premiere_queue("me");
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].label, "Highlights");
        assert_eq!(
            drained[0].bin.as_deref(),
            Some("Highlights"),
            "a collection send creates its own bin"
        );
        assert_eq!(drained[1].label, "a.mp4");
        assert_eq!(
            drained[1].bin, None,
            "an ad-hoc file send goes to the project root, not a new bin"
        );
        assert!(
            state.drain_premiere_queue("me").is_empty(),
            "a second drain must come back empty"
        );
    }

    #[test]
    fn each_account_gets_its_own_premiere_jobs() {
        let state = state();
        state.enqueue_premiere_job("editor-a", "a's file".into(), None, vec![]);
        state.enqueue_premiere_job("editor-b", "b's file".into(), None, vec![]);
        let a = state.drain_premiere_queue("editor-a");
        assert_eq!(a.iter().map(|j| j.label.as_str()).collect::<Vec<_>>(), ["a's file"]);
        assert!(state.drain_premiere_queue("editor-a").is_empty());
        let b = state.drain_premiere_queue("editor-b");
        assert_eq!(b.iter().map(|j| j.label.as_str()).collect::<Vec<_>>(), ["b's file"], "a's drain left b's job alone");
    }

    #[test]
    fn a_panel_that_never_polls_keeps_only_the_newest_jobs() {
        let state = state();
        for n in 0..AppState::PREMIERE_QUEUE_LIMIT + 7 {
            state.enqueue_premiere_job("me", format!("job {n}"), None, vec![]);
        }
        let kept = state.drain_premiere_queue("me");
        assert_eq!(kept.len(), AppState::PREMIERE_QUEUE_LIMIT);
        assert_eq!(kept[0].label, "job 7", "the oldest went first");
        assert_eq!(kept.last().unwrap().label, format!("job {}", AppState::PREMIERE_QUEUE_LIMIT + 6));
    }

    #[test]
    fn shutdown_cancels_everything_in_flight() {
        let state = state();
        state.cancellation(1);
        state.cancellation(2);

        state.begin_shutdown();
        assert!(state.is_shutting_down());
        assert!(state.is_cancelled(1));
        assert!(state.is_cancelled(2));
    }
}
