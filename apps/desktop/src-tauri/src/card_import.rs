//! Importing a camera card from the desktop: two verified copies, then the shoot.
//!
//! The copying is `skwad-ingest`'s. This module runs one batch at a time on a background thread
//! and keeps a small record file, so that a restart finds an unfinished import and carries it on.
//! The card is released only by [`Batch::release_card`] with the full re-read, and only a released
//! import ever reports "released". Everything else, including a copy nobody has looked at since
//! the app closed, reports "do not format".
//!
//! Making the shoot on the server is the screen's job, because the screen is what talks to the
//! server. It asks with the batch id, which the server answers once however often it is asked, and
//! clears the record only after the answer arrives.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use skwad_ingest::batch::{check_storage, default_tool, Batch, BatchSpec, Progress, ReleaseVerify, RunOptions};
use skwad_ingest::manifest::CardInfo;
use skwad_ingest::storage::Probe;
use skwad_ingest::{marker, IngestError};
use tauri::State;

use crate::commands::{CommandError, Result};

const RECORD_FILE: &str = "card-import.json";
const SHOOTER: &str = "import";

/// A pair of copy folders the administrator approved, as the library settings hold it.
#[derive(Debug, Clone, Deserialize)]
pub struct Approval {
    pub copy1: String,
    pub copy2: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRequest {
    /// What the shoot will be called. The batch folder is named after it.
    pub name: String,
    /// The card, read as a folder.
    pub card: String,
    /// Where copy 1 goes: a folder the server can read, so it can make the shoot from it.
    pub copy1_root: String,
    /// Where copy 2 goes: a different drive.
    pub copy2_root: String,
    /// The pair of folders the administrator approved, if any. It applies only when it names these
    /// two folders, and only where this machine cannot tell for itself that they are separate.
    pub storage_approval: Option<Approval>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Stage {
    Copying,
    Released,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    batch_id: String,
    name: String,
    card: String,
    copy1_root: String,
    copy2_root: String,
    event: String,
    approved: bool,
    stage: Stage,
    /// Copy 1's batch folder, spelled as the server will be asked to read it.
    source_path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportState {
    /// Nothing is being imported and nothing is waiting.
    #[default]
    Idle,
    /// Copying or checking. The card must stay in.
    Copying,
    /// Both copies are verified and the card may be formatted.
    Released,
    /// Anything else with a card involved: stopped, failed, refused, or left over from before a restart.
    DoNotFormat,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: ImportState,
    pub batch_id: Option<String>,
    pub name: Option<String>,
    /// Copy 1's batch folder: what the shoot is made from.
    pub source_path: Option<String>,
    pub files_total: usize,
    pub copy1_done: usize,
    pub copy2_done: usize,
    /// Why the card is not released, or what is happening now.
    pub message: Option<String>,
}

struct Inner {
    running: Option<Arc<AtomicBool>>,
    status: Status,
}

/// The one import this machine may run at a time.
pub struct CardImports {
    operations: Mutex<()>,
    record_file: PathBuf,
    probe: Probe,
    inner: Arc<Mutex<Inner>>,
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(60).collect();
    if out.is_empty() {
        "card".into()
    } else {
        out
    }
}

/// Two spellings of one folder: separators, a trailing separator, and case on Windows.
fn same_folder(a: &str, b: &str) -> bool {
    let normal = |text: &str| {
        let text = text.trim().replace('\\', "/");
        let text = text.trim_end_matches('/').to_string();
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text
        }
    };
    let (a, b) = (normal(a), normal(b));
    !a.is_empty() && a == b
}

fn write_record(file: &Path, record: &Record) -> std::result::Result<(), String> {
    let bytes = serde_json::to_vec_pretty(record).map_err(|e| e.to_string())?;
    let mut temp = file.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("could not keep a record of the import: {e}"))?;
    }
    fs::write(&temp, bytes).map_err(|e| format!("could not keep a record of the import: {e}"))?;
    fs::rename(&temp, file).map_err(|e| format!("could not keep a record of the import: {e}"))
}

fn read_record(file: &Path) -> Option<Record> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

impl CardImports {
    pub fn new(data_dir: &Path, probe: Probe) -> Self {
        Self {
            operations: Mutex::new(()),
            record_file: data_dir.join(RECORD_FILE),
            probe,
            inner: Arc::new(Mutex::new(Inner {
                running: None,
                status: Status::default(),
            })),
        }
    }

    pub fn status(&self) -> Status {
        let inner = self.inner.lock();
        if inner.running.is_some() {
            return inner.status.clone();
        }
        let Some(record) = read_record(&self.record_file) else {
            return Status::default();
        };
        // The thread that last ran this batch knows its counts and why it stopped; after a
        // restart nobody does, and the record is all there is.
        let mut status = if inner.status.batch_id.as_deref() == Some(record.batch_id.as_str()) {
            inner.status.clone()
        } else {
            Status {
                batch_id: Some(record.batch_id.clone()),
                name: Some(record.name.clone()),
                source_path: Some(record.source_path.clone()),
                state: ImportState::DoNotFormat,
                message: Some("This import was interrupted. Do not format the card. Resume it to carry on.".into()),
                ..Status::default()
            }
        };
        // Only the record can say released: it is written after the card was released, not before.
        if record.stage == Stage::Released {
            status.state = ImportState::Released;
            status.message = None;
        }
        status
    }

    pub fn start(&self, request: StartRequest) -> std::result::Result<Status, String> {
        let _operation = self.operations.lock();
        self.refuse_if_busy()?;
        match read_record(&self.record_file).map(|record| record.stage) {
            Some(Stage::Copying) => {
                return Err("An earlier card import is not finished. Resume it, or forget it, first.".into())
            }
            Some(Stage::Released) => return Err("An earlier card import still has to be added to the library.".into()),
            None => {}
        }
        let name = request.name.trim().to_string();
        if name.is_empty() {
            return Err("give the shoot a name".into());
        }
        let approved = request.storage_approval.as_ref().is_some_and(|pair| {
            same_folder(&pair.copy1, &request.copy1_root) && same_folder(&pair.copy2, &request.copy2_root)
        });
        let (card, copy1, copy2) = (
            PathBuf::from(request.card.trim()),
            PathBuf::from(request.copy1_root.trim()),
            PathBuf::from(request.copy2_root.trim()),
        );
        // Before anything is written: a pair that could never release the card is not worth copying to.
        skwad_ingest::batch::check_roots(&card, &copy1, &copy2).map_err(|e| e.to_string())?;
        check_storage(&copy1, &copy2, self.probe, approved).map_err(|e| e.to_string())?;

        let event = slug(&name);
        let mut record = Record {
            batch_id: String::new(),
            name,
            card: request.card.trim().to_string(),
            copy1_root: request.copy1_root.trim().to_string(),
            copy2_root: request.copy2_root.trim().to_string(),
            event,
            approved,
            stage: Stage::Copying,
            source_path: String::new(),
        };
        let batch = Batch::open(self.spec(&record, None)?).map_err(|e| e.to_string())?;
        record.batch_id = batch.batch_id().to_string();
        record.source_path = copy1
            .join("_ingest")
            .join(&record.event)
            .join(SHOOTER)
            .join(&record.batch_id)
            .to_string_lossy()
            .into_owned();
        write_record(&self.record_file, &record)?;
        Ok(self.spawn(batch, record))
    }

    /// Carries on the import the record describes, from what its journal says is verified.
    pub fn resume(&self) -> std::result::Result<Status, String> {
        let _operation = self.operations.lock();
        self.refuse_if_busy()?;
        let record = read_record(&self.record_file).ok_or("there is no import to resume")?;
        if record.stage == Stage::Released {
            return Err("this import is already finished; it only has to be added to the project".into());
        }
        let batch = Batch::open(self.spec(&record, Some(record.batch_id.clone()))?).map_err(|e| e.to_string())?;
        Ok(self.spawn(batch, record))
    }

    /// Stops copying after the file in hand. The import stays resumable.
    pub fn cancel(&self) {
        if let Some(cancel) = &self.inner.lock().running {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Forgets the import: after the shoot was made, or to give up on one that is not released.
    pub fn clear(&self) -> std::result::Result<(), String> {
        let _operation = self.operations.lock();
        self.refuse_if_busy()?;
        match fs::remove_file(&self.record_file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("could not clear the import: {e}")),
        }
        self.inner.lock().status = Status::default();
        Ok(())
    }

    fn refuse_if_busy(&self) -> std::result::Result<(), String> {
        if self.inner.lock().running.is_some() {
            return Err("a card is already being imported".into());
        }
        Ok(())
    }

    fn spec(&self, record: &Record, batch_id: Option<String>) -> std::result::Result<BatchSpec, String> {
        let copy1 = PathBuf::from(&record.copy1_root);
        let child_source_id = marker::read_or_create(&copy1).map_err(|e| e.to_string())?.to_string();
        Ok(BatchSpec {
            event: record.event.clone(),
            shooter: SHOOTER.into(),
            child_source_id,
            card: CardInfo::default(),
            source: PathBuf::from(&record.card),
            copy1_root: copy1,
            copy2_root: PathBuf::from(&record.copy2_root),
            batch_id,
            tool: default_tool(),
            storage: self.probe,
            storage_approved: record.approved,
        })
    }

    fn spawn(&self, batch: Batch, record: Record) -> Status {
        let cancel = Arc::new(AtomicBool::new(false));
        let status = Status {
            state: ImportState::Copying,
            batch_id: Some(record.batch_id.clone()),
            name: Some(record.name.clone()),
            source_path: Some(record.source_path.clone()),
            files_total: batch.planned().len(),
            message: Some("Copying. Keep the card in.".into()),
            ..Status::default()
        };
        {
            let mut inner = self.inner.lock();
            inner.running = Some(Arc::clone(&cancel));
            inner.status = status.clone();
        }
        let inner = Arc::clone(&self.inner);
        let record_file = self.record_file.clone();
        std::thread::spawn(move || drive(&inner, &record_file, batch, record, &cancel));
        status
    }
}

/// Runs a batch to its end and records how it ended. The last thing it does is let go of `running`.
fn drive(inner: &Mutex<Inner>, record_file: &Path, mut batch: Batch, mut record: Record, cancel: &AtomicBool) {
    let update = |change: &dyn Fn(&mut Status)| change(&mut inner.lock().status);
    let options = RunOptions {
        cancel: Some(cancel),
        ..RunOptions::default()
    };
    // Files verified before an interruption are reported as skipped, so they count here too.
    let outcome = batch
        .run(&options, &mut |progress| match progress {
            Progress::FileCopied { copy, .. } | Progress::FileSkipped { copy, .. } => update(&|status| {
                if *copy == 1 {
                    status.copy1_done += 1;
                } else {
                    status.copy2_done += 1;
                }
            }),
            Progress::StateChanged(_) => {}
        })
        .and_then(|_| {
            update(&|status| status.message = Some("Checking both copies against the card. Keep it in.".into()));
            batch.release_card(ReleaseVerify::Full)
        });

    let (state, message) = match outcome {
        Ok(()) => {
            record.stage = Stage::Released;
            match write_record(record_file, &record) {
                Ok(()) => (ImportState::Released, None),
                // Not recorded means not released as far as the next start can tell.
                Err(e) => (ImportState::DoNotFormat, Some(e)),
            }
        }
        Err(IngestError::Cancelled) => (
            ImportState::DoNotFormat,
            Some("Stopped. Resume it to carry on.".to_string()),
        ),
        Err(error) => (ImportState::DoNotFormat, Some(error.to_string())),
    };
    let mut inner = inner.lock();
    inner.status.state = state;
    inner.status.message = message;
    inner.running = None;
}

// --- the IPC commands ------------------------------------------------------------

fn run_blocking<T: Send + 'static>(
    imports: &Arc<CardImports>,
    work: impl FnOnce(&CardImports) -> std::result::Result<T, String> + Send + 'static,
) -> impl std::future::Future<Output = Result<T>> {
    let imports = Arc::clone(imports);
    async move {
        tauri::async_runtime::spawn_blocking(move || work(&imports))
            .await
            .map_err(|e| CommandError {
                message: format!("the command stopped unexpectedly: {e}"),
            })?
            .map_err(CommandError::from)
    }
}

#[tauri::command]
pub async fn card_import_start(imports: State<'_, Arc<CardImports>>, request: StartRequest) -> Result<Status> {
    run_blocking(imports.inner(), move |imports| imports.start(request)).await
}

#[tauri::command]
pub async fn card_import_resume(imports: State<'_, Arc<CardImports>>) -> Result<Status> {
    run_blocking(imports.inner(), |imports| imports.resume()).await
}

#[tauri::command]
pub fn card_import_status(imports: State<'_, Arc<CardImports>>) -> Status {
    imports.status()
}

#[tauri::command]
pub fn card_import_cancel(imports: State<'_, Arc<CardImports>>) {
    imports.cancel();
}

#[tauri::command]
pub fn card_import_clear(imports: State<'_, Arc<CardImports>>) -> Result<()> {
    imports.clear().map_err(CommandError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use skwad_ingest::storage::Backing;
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    /// Folders called copy-1 sit on one drive and everything else on another, as a NAS and a laptop would.
    fn two_drives(folder: &Path) -> Backing {
        let on_the_nas = folder.components().any(|part| part.as_os_str() == "copy-1");
        Backing {
            disks: vec![if on_the_nas { 1 } else { 2 }],
            volumes: Vec::new(),
        }
    }

    fn one_disk(_: &Path) -> Backing {
        Backing {
            disks: vec![1],
            volumes: Vec::new(),
        }
    }

    fn nothing_known(_: &Path) -> Backing {
        Backing::default()
    }

    struct Venue {
        _root: tempfile::TempDir,
        data: PathBuf,
        card: PathBuf,
        copy1: PathBuf,
        copy2: PathBuf,
    }

    fn venue() -> Venue {
        let root = tempfile::tempdir().unwrap();
        let make = |name: &str| {
            let dir = root.path().join(name);
            fs::create_dir(&dir).unwrap();
            dir
        };
        let (data, card, copy1, copy2) = (make("data"), make("card"), make("copy-1"), make("copy-2"));
        for (name, size, fill) in [
            ("DCIM/100CANON/IMG_0001.CR3", 3000usize, 1u8),
            ("DCIM/100CANON/IMG_0002.CR3", 4500, 2),
            ("PRIVATE/clip.mp4", 20_000, 3),
        ] {
            let path = card.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![fill; size]).unwrap();
        }
        Venue {
            _root: root,
            data,
            card,
            copy1,
            copy2,
        }
    }

    impl Venue {
        fn request(&self) -> StartRequest {
            StartRequest {
                name: "Finals Day 1".into(),
                card: self.card.to_string_lossy().into_owned(),
                copy1_root: self.copy1.to_string_lossy().into_owned(),
                copy2_root: self.copy2.to_string_lossy().into_owned(),
                storage_approval: None,
            }
        }
    }

    fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Vec<u8>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), out);
                } else {
                    out.insert(name, fs::read(entry.path()).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(dir, "", &mut out);
        out
    }

    fn settled(imports: &CardImports) -> Status {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let status = imports.status();
            if status.state != ImportState::Copying {
                return status;
            }
            assert!(Instant::now() < until, "the import never finished: {status:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_card_is_released_only_when_both_copies_are_whole_and_the_record_says_so() {
        let v = venue();
        let card_before = snapshot(&v.card);
        let imports = CardImports::new(&v.data, two_drives);
        assert_eq!(imports.status().state, ImportState::Idle);

        let started = imports.start(v.request()).unwrap();
        assert_eq!(started.state, ImportState::Copying);
        assert_eq!(started.files_total, 3);

        let done = settled(&imports);
        assert_eq!(done.state, ImportState::Released, "{done:?}");
        assert_eq!((done.copy1_done, done.copy2_done), (3, 3));
        let batch_id = done.batch_id.clone().unwrap();
        for root in [&v.copy1, &v.copy2] {
            let dir = root.join("_ingest/finals-day-1/import").join(&batch_id);
            assert!(dir.join("manifest.json").is_file());
            assert_eq!(fs::read(dir.join("PRIVATE/clip.mp4")).unwrap(), vec![3u8; 20_000]);
        }
        let source = PathBuf::from(done.source_path.unwrap());
        assert!(
            source.join("manifest.json").is_file(),
            "the shoot is made from copy 1: {source:?}"
        );
        assert_eq!(snapshot(&v.card), card_before, "nothing is written to the card");

        // After a restart a released import is still released, and waits only to be added to a project.
        let restarted = CardImports::new(&v.data, two_drives);
        assert_eq!(restarted.status().state, ImportState::Released);
        assert!(
            restarted.start(v.request()).is_err(),
            "one finished import must be added or cleared first"
        );
        restarted.clear().unwrap();
        assert_eq!(restarted.status().state, ImportState::Idle);
    }

    #[test]
    fn copies_that_could_be_lost_together_are_refused_before_anything_is_written() {
        let v = venue();
        let imports = CardImports::new(&v.data, one_disk);
        let refused = imports.start(v.request()).unwrap_err();
        assert!(refused.contains("disk 1"), "{refused}");
        assert!(
            snapshot(&v.copy1).is_empty() && snapshot(&v.copy2).is_empty(),
            "no folder was touched"
        );
        assert!(!v.data.join(RECORD_FILE).exists());
        assert_eq!(imports.status().state, ImportState::Idle);

        // The administrator's word does not change what the operating system can see.
        let mut approved = v.request();
        approved.storage_approval = Some(Approval {
            copy1: v.copy1.to_string_lossy().into_owned(),
            copy2: v.copy2.to_string_lossy().into_owned(),
        });
        assert!(imports.start(approved).is_err());
    }

    #[test]
    fn the_administrators_approval_covers_the_pair_it_names_and_no_other() {
        let v = venue();
        let imports = CardImports::new(&v.data, nothing_known);
        let refused = imports.start(v.request()).unwrap_err();
        assert!(refused.contains("cannot tell"), "{refused}");
        assert!(snapshot(&v.copy1).is_empty() && snapshot(&v.copy2).is_empty());

        // Approved for other folders, or for the same ones spelled with the wrong drive: not this pair.
        let elsewhere = tempfile::tempdir().unwrap();
        let mut other = v.request();
        other.storage_approval = Some(Approval {
            copy1: elsewhere.path().join("x").to_string_lossy().into_owned(),
            copy2: v.copy2.to_string_lossy().into_owned(),
        });
        assert!(imports.start(other).is_err());

        // The same pair with a trailing separator is the same pair.
        let mut named = v.request();
        named.storage_approval = Some(Approval {
            copy1: format!("{}/", v.copy1.to_string_lossy()),
            copy2: v.copy2.to_string_lossy().into_owned(),
        });
        imports.start(named).unwrap();
        assert_eq!(settled(&imports).state, ImportState::Released);
    }

    /// What a power cut during copy 2 leaves behind: a journal two files into copy 1, a record file.
    fn interrupt_after(v: &Venue, files: usize) -> String {
        let imports = CardImports::new(&v.data, two_drives);
        let request = v.request();
        let record = Record {
            batch_id: String::new(),
            name: request.name.clone(),
            card: request.card.clone(),
            copy1_root: request.copy1_root.clone(),
            copy2_root: request.copy2_root.clone(),
            event: slug(&request.name),
            approved: false,
            stage: Stage::Copying,
            source_path: String::new(),
        };
        let mut batch = Batch::open(imports.spec(&record, None).unwrap()).unwrap();
        let cancel = AtomicBool::new(false);
        let mut copied = 0;
        let result = batch.run(
            &RunOptions {
                cancel: Some(&cancel),
                ..RunOptions::default()
            },
            &mut |progress| {
                if matches!(progress, Progress::FileCopied { .. }) {
                    copied += 1;
                    if copied == files {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
            },
        );
        assert!(matches!(result, Err(IngestError::Cancelled)));
        let id = batch.batch_id().to_string();
        let source = v.copy1.join("_ingest").join(&record.event).join(SHOOTER).join(&id);
        write_record(
            &v.data.join(RECORD_FILE),
            &Record {
                batch_id: id.clone(),
                source_path: source.to_string_lossy().into_owned(),
                ..record
            },
        )
        .unwrap();
        id
    }

    #[test]
    fn an_import_cut_off_part_way_is_found_after_a_restart_and_carried_on() {
        let v = venue();
        let card_before = snapshot(&v.card);
        // Four files in is the second copy's first file: both copies are part-way.
        let id = interrupt_after(&v, 4);

        let restarted = CardImports::new(&v.data, two_drives);
        let found = restarted.status();
        assert_eq!(found.state, ImportState::DoNotFormat, "{found:?}");
        assert_eq!(found.batch_id.as_deref(), Some(id.as_str()));
        assert!(found.message.unwrap().contains("interrupted"));
        assert!(
            restarted.start(v.request()).is_err(),
            "an unfinished import is resumed, not replaced"
        );

        restarted.resume().unwrap();
        let done = settled(&restarted);
        assert_eq!(done.state, ImportState::Released, "{done:?}");
        assert_eq!(done.batch_id.as_deref(), Some(id.as_str()), "the same batch carried on");

        for root in [&v.copy1, &v.copy2] {
            let dir = root.join("_ingest/finals-day-1/import").join(&id);
            let batches: Vec<_> = fs::read_dir(dir.parent().unwrap()).unwrap().collect();
            assert_eq!(batches.len(), 1, "no second batch was made");
            assert_eq!(
                fs::read(dir.join("DCIM/100CANON/IMG_0002.CR3")).unwrap(),
                vec![2u8; 4500]
            );
        }
        assert_eq!(snapshot(&v.card), card_before);
    }

    #[test]
    fn a_different_file_at_a_destination_keeps_its_bytes_and_the_card_stays_unreleased() {
        let v = venue();
        let id = "0198a1b2-0000-7000-8000-0000000000aa";
        let slug = slug("Finals Day 1");
        let landing = v.copy2.join("_ingest").join(&slug).join(SHOOTER).join(id);
        fs::create_dir_all(landing.join("DCIM/100CANON")).unwrap();
        fs::write(landing.join("DCIM/100CANON/IMG_0002.CR3"), b"somebody else's file").unwrap();
        let request = v.request();
        write_record(
            &v.data.join(RECORD_FILE),
            &Record {
                batch_id: id.into(),
                name: request.name,
                card: request.card,
                copy1_root: request.copy1_root,
                copy2_root: request.copy2_root,
                event: slug,
                approved: false,
                stage: Stage::Copying,
                source_path: String::new(),
            },
        )
        .unwrap();

        let imports = CardImports::new(&v.data, two_drives);
        imports.resume().unwrap();
        let stopped = settled(&imports);
        assert_eq!(stopped.state, ImportState::DoNotFormat, "{stopped:?}");
        assert!(stopped.message.unwrap().contains("never overwritten"));
        assert_eq!(
            fs::read(landing.join("DCIM/100CANON/IMG_0002.CR3")).unwrap(),
            b"somebody else's file",
            "the file that was there survives"
        );
        assert_eq!(read_record(&v.data.join(RECORD_FILE)).unwrap().stage, Stage::Copying);

        // After a restart it is still not released.
        assert_eq!(
            CardImports::new(&v.data, two_drives).status().state,
            ImportState::DoNotFormat
        );
    }

    #[test]
    fn names_and_folders_are_compared_the_way_a_person_would() {
        assert_eq!(slug("BGIS 2026: Day 1"), "bgis-2026-day-1");
        assert_eq!(slug("  "), "card");
        assert!(same_folder(r"\\nas\footage\ingest\", "//nas/footage/ingest"));
        assert!(!same_folder("", ""));
        assert!(!same_folder(r"\\nas\footage\a", r"\\nas\footage\b"));
    }
}
