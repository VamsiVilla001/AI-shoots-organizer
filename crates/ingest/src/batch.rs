//! A batch: one camera card, two verified copies, a journal, a manifest and a release gate.
//!
//! ```text
//! copying -> copy_1_verified -> copy_2_verified -> card_released -> queued
//!         -> at_office -> verified_at_parent -> catalogued
//! ```
//!
//! States only move forward, one step at a time. [`Batch::run`] makes both copies and reaches
//! `copy_2_verified`; [`Batch::release_card`] is the only way to `card_released` and it refuses
//! unless the two copies are on separate storage and every file is verified at both with the same
//! hash. The later states are moved by [`Batch::advance`] as the batch travels.
//!
//! The card is only ever opened for reading. Everything a batch records goes to an append-only
//! journal in the copy 2 folder, so a crash or a pulled card resumes where it stopped: files already
//! verified are skipped, and a half-copied file (still named `.skwad-part`) is replaced.
//!
//! Limits: what separate storage means, and what the operating system cannot show, is in
//! [`crate::storage`]. The caller must still carry the child NAS and the laptop copy apart.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::copy::{copy_verified, hash_file, CopyOptions, CopyOutcome, FileDigest, DEFAULT_CHUNK};
use crate::error::{ioe, IngestError, Result};
use crate::fsutil::{check_cancel, modified_rfc3339, now_rfc3339, rel_to_name, safe_relative, safe_segment};
use crate::jsonl::JsonlLog;
use crate::manifest::{CardInfo, Manifest, ManifestFile, JOURNAL_FILE, MANIFEST_FILE, MANIFEST_VERSION};
use crate::storage::{judge, Independence, Probe};

/// Folders that belong to the operating system, not to the camera. They are not ingested.
const IGNORED_ENTRIES: [&str; 5] = [
    "System Volume Information",
    "$RECYCLE.BIN",
    ".Trashes",
    ".Spotlight-V100",
    ".fseventsd",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchState {
    Copying,
    #[serde(rename = "copy_1_verified")]
    Copy1Verified,
    #[serde(rename = "copy_2_verified")]
    Copy2Verified,
    CardReleased,
    Queued,
    AtOffice,
    VerifiedAtParent,
    Catalogued,
}

impl BatchState {
    pub fn next(self) -> Option<Self> {
        Some(match self {
            Self::Copying => Self::Copy1Verified,
            Self::Copy1Verified => Self::Copy2Verified,
            Self::Copy2Verified => Self::CardReleased,
            Self::CardReleased => Self::Queued,
            Self::Queued => Self::AtOffice,
            Self::AtOffice => Self::VerifiedAtParent,
            Self::VerifiedAtParent => Self::Catalogued,
            Self::Catalogued => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Copying => "copying",
            Self::Copy1Verified => "copy_1_verified",
            Self::Copy2Verified => "copy_2_verified",
            Self::CardReleased => "card_released",
            Self::Queued => "queued",
            Self::AtOffice => "at_office",
            Self::VerifiedAtParent => "verified_at_parent",
            Self::Catalogued => "catalogued",
        }
    }
}

impl std::fmt::Display for BatchState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Checks that the card and both copy roots exist, are folders, and are separate from one another.
/// Nothing is written, so a caller can run it before anything touches a folder that might be wrong.
pub fn check_roots(source: &Path, copy1_root: &Path, copy2_root: &Path) -> Result<()> {
    let source = canonical_dir(source, "the card")?;
    let root1 = canonical_dir(copy1_root, "copy 1 (the child NAS)")?;
    let root2 = canonical_dir(copy2_root, "copy 2 (the laptop)")?;
    refuse_overlap(&[("the card", &source), ("copy 1", &root1), ("copy 2", &root2)])
}

/// Refuses unless two copy folders are on storage that cannot fail together: disks the operating
/// system shows to be separate, or storage it cannot name that the office operator has approved.
/// Nothing is written, so a caller can refuse to start a copy whose card could never be released.
pub fn check_storage(copy1: &Path, copy2: &Path, storage: Probe, approved: bool) -> Result<()> {
    match judge(&storage(copy1), &storage(copy2)) {
        Independence::Proven => Ok(()),
        Independence::Unknown if approved => Ok(()),
        Independence::Unknown => Err(IngestError::ReleaseRefused(
            "this tool cannot tell whether the two copies are on separate storage, \
             and the office operator has not approved this pair of folders"
                .into(),
        )),
        Independence::Shared(what) => Err(IngestError::ReleaseRefused(format!(
            "both copies are on {what}, where one failure would lose both"
        ))),
    }
}

/// The name this tool gives itself in manifests.
pub fn default_tool() -> String {
    format!("skwad-ingest {}", env!("CARGO_PKG_VERSION"))
}

#[derive(Debug, Clone)]
pub struct BatchSpec {
    pub event: String,
    pub shooter: String,
    /// The id from the child NAS's `.skwad-source-id` marker (see [`crate::marker`]).
    pub child_source_id: String,
    pub card: CardInfo,
    /// The card, read as a folder. Opened for reading only.
    pub source: PathBuf,
    /// Copy 1: the root of the portable child NAS.
    pub copy1_root: PathBuf,
    /// Copy 2: the root on the laptop SSD or a second drive. The journal lives here.
    pub copy2_root: PathBuf,
    /// `None` starts a new batch (UUIDv7). `Some` resumes that batch, or starts it with that id.
    pub batch_id: Option<String>,
    pub tool: String,
    /// Asked what each copy is stored on before the card is released: [`crate::storage::probe`],
    /// except in tests.
    pub storage: Probe,
    /// The office operator has traced the two copy roots to separate storage. It counts only where
    /// the operating system cannot tell: copies it shows on one disk or share are refused anyway.
    pub storage_approved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedFile {
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub captured_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    FileCopied {
        copy: u8,
        name: String,
        size: u64,
    },
    /// Already verified, nothing written.
    FileSkipped {
        copy: u8,
        name: String,
    },
    StateChanged(BatchState),
}

#[derive(Clone, Copy)]
pub struct RunOptions<'a> {
    pub chunk_size: usize,
    /// Checked between files and between chunks. A cancelled run can be resumed.
    pub cancel: Option<&'a AtomicBool>,
}

impl Default for RunOptions<'_> {
    fn default() -> Self {
        Self {
            chunk_size: DEFAULT_CHUNK,
            cancel: None,
        }
    }
}

/// How hard [`Batch::release_card`] looks at the copies on disk before it lets the card go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseVerify {
    /// Size-only preflight. Even a clean preflight leaves the card unreleased.
    Quick,
    /// Every file is read again and its BLAKE3 compared. Slow on a full card.
    Full,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Entry {
    Started {
        batch_id: String,
        event: String,
        shooter: String,
        child_source_id: String,
        tool: String,
        at: String,
    },
    Planned {
        files: Vec<PlannedFile>,
        skipped: Vec<String>,
    },
    FileVerified {
        copy: u8,
        name: String,
        size: u64,
        blake3: String,
        at: String,
    },
    StateChanged {
        state: BatchState,
        at: String,
    },
}

struct Replay {
    started: bool,
    child_source_id: Option<String>,
    plan: Option<(Vec<PlannedFile>, Vec<String>)>,
    verified: [BTreeMap<String, FileDigest>; 2],
    state: BatchState,
}

fn replay(text: &str) -> Result<Replay> {
    let mut replayed = Replay {
        started: false,
        child_source_id: None,
        plan: None,
        verified: [BTreeMap::new(), BTreeMap::new()],
        state: BatchState::Copying,
    };
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let entry: Entry =
            serde_json::from_str(line).map_err(|e| IngestError::Journal(format!("line {}: {e}", index + 1)))?;
        match entry {
            Entry::Started { child_source_id, .. } => {
                replayed.started = true;
                replayed.child_source_id = Some(child_source_id);
            }
            Entry::Planned { files, skipped } => replayed.plan = Some((files, skipped)),
            Entry::FileVerified {
                copy,
                name,
                size,
                blake3,
                ..
            } => {
                let slot = match copy {
                    1 => 0,
                    2 => 1,
                    _ => {
                        return Err(IngestError::Journal(format!(
                            "line {}: copy must be 1 or 2, not {copy}",
                            index + 1
                        )))
                    }
                };
                replayed.verified[slot].insert(name, FileDigest { size, blake3 });
            }
            Entry::StateChanged { state, .. } => {
                if state < replayed.state {
                    return Err(IngestError::Journal(format!(
                        "line {}: the state went back from {} to {state}",
                        index + 1,
                        replayed.state
                    )));
                }
                replayed.state = state;
            }
        }
    }
    Ok(replayed)
}

pub struct Batch {
    spec: BatchSpec,
    batch_id: String,
    source: PathBuf,
    copy_dirs: [PathBuf; 2],
    journal: JsonlLog,
    plan: Vec<PlannedFile>,
    skipped: Vec<String>,
    verified: [BTreeMap<String, FileDigest>; 2],
    state: BatchState,
}

impl Batch {
    /// Starts a batch, or resumes one: reads the card, makes the batch folders and opens the journal.
    /// Nothing is copied until [`Batch::run`].
    pub fn open(spec: BatchSpec) -> Result<Self> {
        safe_segment(&spec.event)?;
        safe_segment(&spec.shooter)?;
        Uuid::parse_str(&spec.child_source_id)
            .map_err(|_| IngestError::InvalidDestination("the child source id is not a valid id".into()))?;
        let batch_id = match &spec.batch_id {
            Some(id) => {
                Uuid::parse_str(id).map_err(|_| IngestError::InvalidName {
                    name: id.clone(),
                    reason: "a batch id is a UUID",
                })?;
                id.clone()
            }
            None => Uuid::now_v7().to_string(),
        };

        let source = canonical_dir(&spec.source, "the card")?;
        let root1 = canonical_dir(&spec.copy1_root, "copy 1")?;
        let root2 = canonical_dir(&spec.copy2_root, "copy 2")?;
        refuse_overlap(&[("the card", &source), ("copy 1", &root1), ("copy 2", &root2)])?;

        let relative = Path::new("_ingest")
            .join(&spec.event)
            .join(&spec.shooter)
            .join(&batch_id);
        let copy_dirs = [root1.join(&relative), root2.join(&relative)];
        for dir in &copy_dirs {
            fs::create_dir_all(dir).map_err(|e| ioe("create", dir, e))?;
        }

        let (mut journal, text) = JsonlLog::open(&copy_dirs[1].join(JOURNAL_FILE))?;
        let replayed = replay(&text)?;

        if let Some(recorded) = &replayed.child_source_id {
            if recorded != &spec.child_source_id {
                return Err(IngestError::State(format!(
                    "batch {batch_id} was started for child NAS {recorded}, not {}",
                    spec.child_source_id
                )));
            }
        }
        if !replayed.started {
            journal.append(&Entry::Started {
                batch_id: batch_id.clone(),
                event: spec.event.clone(),
                shooter: spec.shooter.clone(),
                child_source_id: spec.child_source_id.clone(),
                tool: spec.tool.clone(),
                at: now_rfc3339(),
            })?;
        }
        let (plan, skipped) = match replayed.plan {
            Some(recorded) => recorded,
            None => {
                let (files, skipped) = scan_card(&source)?;
                journal.append(&Entry::Planned {
                    files: files.clone(),
                    skipped: skipped.clone(),
                })?;
                (files, skipped)
            }
        };

        Ok(Self {
            spec,
            batch_id,
            source,
            copy_dirs,
            journal,
            plan,
            skipped,
            verified: replayed.verified,
            state: replayed.state,
        })
    }

    /// The ids of batches for this event and shooter under `copy2_root` whose card has not been
    /// released yet, so a restarted tool can offer to resume them.
    pub fn unfinished(copy2_root: &Path, event: &str, shooter: &str) -> Result<Vec<String>> {
        safe_segment(event)?;
        safe_segment(shooter)?;
        let base = copy2_root.join("_ingest").join(event).join(shooter);
        let entries = match fs::read_dir(&base) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ioe("list", &base, e)),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| ioe("list", &base, e))?;
            if !entry
                .file_type()
                .map_err(|e| ioe("inspect", &entry.path(), e))?
                .is_dir()
            {
                continue;
            }
            let journal = entry.path().join(JOURNAL_FILE);
            let text = match fs::read_to_string(&journal) {
                Ok(text) => text,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(ioe("read", &journal, e)),
            };
            let complete = &text[..text.rfind('\n').map_or(0, |i| i + 1)];
            if replay(complete)?.state < BatchState::CardReleased {
                found.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        found.sort();
        Ok(found)
    }

    pub fn batch_id(&self) -> &str {
        &self.batch_id
    }

    pub fn state(&self) -> BatchState {
        self.state
    }

    pub fn planned(&self) -> &[PlannedFile] {
        &self.plan
    }

    /// Entries on the card that were not ingested: links and anything that is not a regular file.
    pub fn skipped(&self) -> &[String] {
        &self.skipped
    }

    /// The folder on the child NAS, where the batch's files and manifest are.
    pub fn copy1_dir(&self) -> &Path {
        &self.copy_dirs[0]
    }

    /// The folder on the laptop or second drive, where the journal is.
    pub fn copy2_dir(&self) -> &Path {
        &self.copy_dirs[1]
    }

    /// Files recorded as verified at copy 1 or copy 2.
    pub fn verified_count(&self, copy: u8) -> usize {
        match copy {
            1 => self.verified[0].len(),
            2 => self.verified[1].len(),
            _ => 0,
        }
    }

    /// Makes both copies, one after the other, and writes the manifest into each. Safe to call again
    /// after a failure or a cancel: it carries on from the journal. Ends in `copy_2_verified`.
    pub fn run(&mut self, opts: &RunOptions<'_>, on_progress: &mut dyn FnMut(&Progress)) -> Result<BatchState> {
        for copy in [1u8, 2u8] {
            let target = if copy == 1 {
                BatchState::Copy1Verified
            } else {
                BatchState::Copy2Verified
            };
            if self.state >= target {
                continue;
            }
            let plan = self.plan.clone();
            for file in &plan {
                check_cancel(opts.cancel)?;
                self.copy_one(copy, file, opts, on_progress)?;
            }
            self.record_state(target)?;
            on_progress(&Progress::StateChanged(target));
        }
        self.write_manifests()?;
        Ok(self.state)
    }

    fn dir(&self, copy: u8) -> PathBuf {
        self.copy_dirs[usize::from(copy - 1)].clone()
    }

    fn copy_one(
        &mut self,
        copy: u8,
        file: &PlannedFile,
        opts: &RunOptions<'_>,
        on_progress: &mut dyn FnMut(&Progress),
    ) -> Result<()> {
        let dest = self.dir(copy);
        let slot = usize::from(copy - 1);

        if let Some(done) = self.verified[slot].get(&file.name) {
            if present_with_size(&dest, &file.name, done.size) {
                on_progress(&Progress::FileSkipped {
                    copy,
                    name: file.name.clone(),
                });
                return Ok(());
            }
        }

        let source = self.source.join(safe_relative(&file.name)?);
        let copy_opts = CopyOptions {
            chunk_size: opts.chunk_size,
            cancel: opts.cancel,
        };
        let outcome = copy_verified(&source, &dest, &file.name, &copy_opts)?;
        let fresh = matches!(outcome, CopyOutcome::Copied(_));
        let digest = match outcome {
            CopyOutcome::Copied(digest) | CopyOutcome::AlreadyPresent(digest) => digest,
        };

        if digest.size != file.size {
            return Err(IngestError::SourceChanged { path: source });
        }
        if copy == 2 {
            if let Some(first) = self.verified[0].get(&file.name) {
                if first.blake3 != digest.blake3 {
                    // The card gave different bytes the second time it was read.
                    return Err(IngestError::HashMismatch {
                        path: source,
                        expected: first.blake3.clone(),
                        actual: digest.blake3,
                    });
                }
            }
        }

        self.journal.append(&Entry::FileVerified {
            copy,
            name: file.name.clone(),
            size: digest.size,
            blake3: digest.blake3.clone(),
            at: now_rfc3339(),
        })?;
        self.verified[slot].insert(file.name.clone(), digest);
        on_progress(&if fresh {
            Progress::FileCopied {
                copy,
                name: file.name.clone(),
                size: file.size,
            }
        } else {
            Progress::FileSkipped {
                copy,
                name: file.name.clone(),
            }
        });
        Ok(())
    }

    fn record_state(&mut self, state: BatchState) -> Result<()> {
        self.journal.append(&Entry::StateChanged {
            state,
            at: now_rfc3339(),
        })?;
        self.state = state;
        Ok(())
    }

    fn build_manifest(&self) -> Result<Manifest> {
        let mut files = Vec::with_capacity(self.plan.len());
        for planned in &self.plan {
            let digest = self.verified[0]
                .get(&planned.name)
                .ok_or_else(|| IngestError::State(format!("{} has no verified record at copy 1", planned.name)))?;
            files.push(ManifestFile {
                name: planned.name.clone(),
                size: digest.size,
                blake3: digest.blake3.clone(),
                captured_at: planned.captured_at.clone(),
            });
        }
        Ok(Manifest {
            version: MANIFEST_VERSION,
            batch_id: self.batch_id.clone(),
            child_source_id: self.spec.child_source_id.clone(),
            event: self.spec.event.clone(),
            shooter: self.spec.shooter.clone(),
            card: self.spec.card.clone(),
            files,
            tool: self.spec.tool.clone(),
            completed_at: now_rfc3339(),
        })
    }

    /// Each copy carries its own manifest, so either one can be checked alone at the office.
    fn write_manifests(&self) -> Result<()> {
        if self.copy_dirs.iter().all(|dir| dir.join(MANIFEST_FILE).is_file()) {
            return Ok(());
        }
        let manifest = self.build_manifest()?;
        for dir in &self.copy_dirs {
            manifest.write(dir)?;
        }
        Ok(())
    }

    /// [`check_storage`] for this batch's two folders, where the files really are.
    pub fn check_storage(&self) -> Result<()> {
        check_storage(
            &self.copy_dirs[0],
            &self.copy_dirs[1],
            self.spec.storage,
            self.spec.storage_approved,
        )
    }

    /// Lets the card go: the caller may now tell the shooter it is safe to format. Refuses unless
    /// both copies are verified and on separate storage, every file is recorded at both with the
    /// same hash, both folders still hold the files, and both manifests list exactly what was
    /// verified.
    pub fn release_card(&mut self, verify: ReleaseVerify) -> Result<()> {
        // A previous release is historical. Recheck both folders before
        // presenting a new assurance, even when resuming an old journal.
        if self.state < BatchState::Copy2Verified {
            return Err(IngestError::ReleaseRefused(format!(
                "both copies must be verified first (the batch is {})",
                self.state
            )));
        }
        if self.plan.is_empty() {
            return Err(IngestError::ReleaseRefused("nothing was copied from this card".into()));
        }
        self.check_storage()?;

        for file in &self.plan {
            let first = self.verified[0].get(&file.name);
            let second = self.verified[1].get(&file.name);
            let (Some(first), Some(second)) = (first, second) else {
                return Err(IngestError::ReleaseRefused(format!(
                    "{} is not verified at both copies",
                    file.name
                )));
            };
            if first != second {
                return Err(IngestError::ReleaseRefused(format!(
                    "{} differs between the two copies",
                    file.name
                )));
            }
            for (number, dir) in self.copy_dirs.iter().enumerate() {
                let path = dir.join(safe_relative(&file.name)?);
                let meta = fs::symlink_metadata(&path).map_err(|_| {
                    IngestError::ReleaseRefused(format!("{} is missing from copy {}", file.name, number + 1))
                })?;
                if !meta.is_file() || meta.len() != first.size {
                    return Err(IngestError::ReleaseRefused(format!(
                        "{} in copy {} is not the verified file",
                        file.name,
                        number + 1
                    )));
                }
                if verify == ReleaseVerify::Full && hash_file(&path)? != *first {
                    return Err(IngestError::ReleaseRefused(format!(
                        "{} in copy {} no longer matches its hash",
                        file.name,
                        number + 1
                    )));
                }
            }
        }

        let expected = self.build_manifest()?;
        for (number, dir) in self.copy_dirs.iter().enumerate() {
            let manifest = Manifest::read(dir)
                .map_err(|e| IngestError::ReleaseRefused(format!("copy {} has no usable manifest: {e}", number + 1)))?;
            if manifest.files != expected.files {
                return Err(IngestError::ReleaseRefused(format!(
                    "the manifest in copy {} does not list what was verified",
                    number + 1
                )));
            }
        }

        if verify == ReleaseVerify::Quick {
            return Err(IngestError::ReleaseRefused(
                "size checks alone cannot release a card. Resume with --verify full".into(),
            ));
        }
        if self.state >= BatchState::CardReleased {
            return Ok(());
        }
        self.record_state(BatchState::CardReleased)
    }

    /// Moves a released batch along its journey. Only the next state is allowed, and the states up
    /// to `card_released` are reached through [`Batch::run`] and [`Batch::release_card`] instead.
    pub fn advance(&mut self, to: BatchState) -> Result<()> {
        if to == self.state {
            return Ok(());
        }
        if to <= BatchState::CardReleased {
            return Err(IngestError::State(format!(
                "{to} is reached through run() and release_card(), not advance()"
            )));
        }
        if self.state.next() != Some(to) {
            return Err(IngestError::State(format!(
                "cannot go from {} to {to}; the next state is {}",
                self.state,
                self.state.next().map_or("none", BatchState::as_str)
            )));
        }
        self.record_state(to)
    }
}

fn present_with_size(dir: &Path, name: &str, size: u64) -> bool {
    safe_relative(name)
        .ok()
        .and_then(|relative| fs::symlink_metadata(dir.join(relative)).ok())
        .is_some_and(|meta| meta.is_file() && meta.len() == size)
}

fn canonical_dir(path: &Path, what: &str) -> Result<PathBuf> {
    let canonical = fs::canonicalize(path).map_err(|e| ioe("find", path, e))?;
    if !canonical.is_dir() {
        return Err(IngestError::InvalidDestination(format!(
            "{what} ({}) is not a folder",
            path.display()
        )));
    }
    Ok(canonical)
}

fn refuse_overlap(folders: &[(&str, &Path)]) -> Result<()> {
    for (i, (name_a, a)) in folders.iter().enumerate() {
        for (name_b, b) in &folders[i + 1..] {
            if a.starts_with(b) || b.starts_with(a) {
                return Err(IngestError::InvalidDestination(format!(
                    "{name_a} and {name_b} must be separate folders, but {} and {} overlap",
                    a.display(),
                    b.display()
                )));
            }
        }
    }
    Ok(())
}

/// Lists every regular file on the card. A folder that cannot be read is an error: a card is never
/// ingested partially without saying so.
fn scan_card(root: &Path) -> Result<(Vec<PlannedFile>, Vec<String>)> {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| ioe("list", &dir, e))? {
            let entry = entry.map_err(|e| ioe("list", &dir, e))?;
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if IGNORED_ENTRIES
                .iter()
                .any(|ignored| file_name.eq_ignore_ascii_case(ignored))
            {
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .map_err(|_| IngestError::State(format!("{} is outside the card", path.display())))?;
            let name = rel_to_name(relative)?;
            let file_type = entry.file_type().map_err(|e| ioe("inspect", &path, e))?;
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                safe_relative(&name)?;
                let meta = entry.metadata().map_err(|e| ioe("inspect", &path, e))?;
                files.push(PlannedFile {
                    name,
                    size: meta.len(),
                    captured_at: modified_rfc3339(&meta),
                });
            } else {
                skipped.push(name);
            }
        }
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    skipped.sort();
    Ok((files, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::check_directory;
    use crate::storage::Backing;
    use std::sync::atomic::Ordering;

    const EVENT: &str = "final-2026";
    const SHOOTER: &str = "asha";
    const CHILD: &str = "5c1f2c2e-1111-4222-8333-444455556666";

    struct Fixture {
        _root: tempfile::TempDir,
        card: PathBuf,
        nas: PathBuf,
        laptop: PathBuf,
    }

    impl Fixture {
        fn new(files: &[(&str, Vec<u8>)]) -> Self {
            let root = tempfile::tempdir().unwrap();
            let card = root.path().join("card");
            let nas = root.path().join("child-nas");
            let laptop = root.path().join("laptop");
            for dir in [&card, &nas, &laptop] {
                fs::create_dir(dir).unwrap();
            }
            for (name, bytes) in files {
                let path = card.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, bytes).unwrap();
            }
            Self {
                _root: root,
                card,
                nas,
                laptop,
            }
        }

        fn spec(&self, batch_id: Option<&str>) -> BatchSpec {
            BatchSpec {
                event: EVENT.into(),
                shooter: SHOOTER.into(),
                child_source_id: CHILD.into(),
                card: CardInfo {
                    serial: Some("CARD123".into()),
                    camera: Some("CAM456".into()),
                },
                source: self.card.clone(),
                copy1_root: self.nas.clone(),
                copy2_root: self.laptop.clone(),
                batch_id: batch_id.map(str::to_string),
                tool: "test".into(),
                storage: two_drives,
                storage_approved: false,
            }
        }
    }

    /// The fixture's folders are siblings on one disk. This answers as a NAS and a laptop would.
    fn two_drives(folder: &Path) -> Backing {
        let on_the_nas = folder.components().any(|part| part.as_os_str() == "child-nas");
        Backing {
            disks: vec![if on_the_nas { 1 } else { 2 }],
            volumes: Vec::new(),
        }
    }

    fn photos() -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("DCIM/100CANON/IMG_0001.CR3", vec![1u8; 100]),
            ("DCIM/100CANON/IMG_0002.CR3", vec![2u8; 150]),
            ("DCIM/100CANON/IMG_0003.CR3", vec![3u8; 90]),
            ("PRIVATE/clip.mp4", vec![9u8; 300]),
        ]
    }

    fn small() -> RunOptions<'static> {
        RunOptions {
            chunk_size: 16,
            cancel: None,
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

    fn run_collecting(batch: &mut Batch) -> (Result<BatchState>, Vec<Progress>) {
        let mut events = Vec::new();
        let result = batch.run(&small(), &mut |p| events.push(p.clone()));
        (result, events)
    }

    /// Runs until `after` files have been copied, then cancels. Returns the cancelled result.
    fn run_then_cancel(batch: &mut Batch, after: usize) -> Result<BatchState> {
        let cancel = AtomicBool::new(false);
        let opts = RunOptions {
            chunk_size: 16,
            cancel: Some(&cancel),
        };
        let mut copied = 0;
        batch.run(&opts, &mut |p| {
            if matches!(p, Progress::FileCopied { .. }) {
                copied += 1;
                if copied == after {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        })
    }

    #[test]
    fn a_card_yields_two_verified_copies_and_the_card_is_untouched() {
        let fixture = Fixture::new(&photos());
        let card_before = snapshot(&fixture.card);
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        assert_eq!(batch.planned().len(), 4);

        let (result, events) = run_collecting(&mut batch);
        assert_eq!(result.unwrap(), BatchState::Copy2Verified);

        let copied = |copy| {
            events
                .iter()
                .filter(|e| matches!(e, Progress::FileCopied { copy: c, .. } if *c == copy))
                .count()
        };
        assert_eq!((copied(1), copied(2)), (4, 4));

        for dir in [batch.copy1_dir(), batch.copy2_dir()] {
            let manifest = Manifest::read(dir).unwrap();
            assert_eq!(manifest.batch_id, batch.batch_id());
            assert_eq!(manifest.child_source_id, CHILD);
            assert_eq!(manifest.files.len(), 4);
            let report = check_directory(&manifest, dir, None).unwrap();
            assert!(report.is_clean(), "{report:?}");
        }
        assert_eq!(snapshot(&fixture.card), card_before, "nothing is written to the card");
    }

    #[test]
    fn the_card_is_released_only_after_both_copies_are_verified() {
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();

        let refused = batch.release_card(ReleaseVerify::Quick).unwrap_err();
        assert!(matches!(refused, IngestError::ReleaseRefused(_)), "{refused}");

        // Stopped part-way through copy 1.
        assert!(matches!(run_then_cancel(&mut batch, 2), Err(IngestError::Cancelled)));
        assert!(matches!(
            batch.release_card(ReleaseVerify::Quick),
            Err(IngestError::ReleaseRefused(_))
        ));
        assert_eq!(batch.state(), BatchState::Copying);

        let (result, _) = run_collecting(&mut batch);
        result.unwrap();
        batch.release_card(ReleaseVerify::Full).unwrap();
        assert_eq!(batch.state(), BatchState::CardReleased);
        batch.release_card(ReleaseVerify::Full).unwrap(); // releasing again is harmless
        let file = batch.copy_dirs[1].join(&batch.plan[0].name);
        fs::remove_file(file).unwrap();
        assert!(batch.release_card(ReleaseVerify::Full).is_err());
    }

    #[test]
    fn a_copy_that_lost_a_file_or_changed_bytes_blocks_the_release() {
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        run_collecting(&mut batch).0.unwrap();

        // Same length, one byte changed: the quick check cannot see it, the full one must.
        let victim = batch.copy1_dir().join("DCIM/100CANON/IMG_0002.CR3");
        let mut bytes = fs::read(&victim).unwrap();
        bytes[0] ^= 0xFF;
        fs::write(&victim, bytes).unwrap();
        assert!(matches!(
            batch.release_card(ReleaseVerify::Full),
            Err(IngestError::ReleaseRefused(_))
        ));
        assert_eq!(batch.state(), BatchState::Copy2Verified);

        // A file of a different length is caught by the quick check.
        let longer = batch.copy1_dir().join("DCIM/100CANON/IMG_0003.CR3");
        let original = fs::read(&longer).unwrap();
        let mut grown = original.clone();
        grown.push(0);
        fs::write(&longer, grown).unwrap();
        assert!(matches!(
            batch.release_card(ReleaseVerify::Quick),
            Err(IngestError::ReleaseRefused(_))
        ));
        fs::write(&longer, original).unwrap();

        // A file that went missing is caught by the quick check.
        fs::remove_file(batch.copy2_dir().join("PRIVATE/clip.mp4")).unwrap();
        assert!(matches!(
            batch.release_card(ReleaseVerify::Quick),
            Err(IngestError::ReleaseRefused(_))
        ));
        assert_eq!(batch.state(), BatchState::Copy2Verified);
    }

    #[test]
    fn copies_that_could_be_lost_together_block_the_release() {
        fn one_disk(_: &Path) -> Backing {
            Backing {
                disks: vec![1],
                volumes: Vec::new(),
            }
        }
        fn one_share(_: &Path) -> Backing {
            Backing {
                disks: Vec::new(),
                volumes: vec![r"\\nas\footage".into()],
            }
        }
        fn nothing_known(_: &Path) -> Backing {
            Backing::default()
        }
        let finished = |storage: Probe, storage_approved: bool| {
            let fixture = Fixture::new(&photos());
            let mut batch = Batch::open(BatchSpec {
                storage,
                storage_approved,
                ..fixture.spec(None)
            })
            .unwrap();
            run_collecting(&mut batch).0.unwrap();
            (fixture, batch)
        };

        // One disk or one share is refused whatever the operator approved. Storage that cannot be
        // named is refused until the operator has.
        let refusals: [(Probe, bool, &str); 4] = [
            (one_disk, false, "disk 1"),
            (one_disk, true, "disk 1"),
            (one_share, true, r"\\nas\footage"),
            (nothing_known, false, "cannot tell"),
        ];
        for (storage, approved, reason) in refusals {
            let (_fixture, mut batch) = finished(storage, approved);
            let refused = batch.release_card(ReleaseVerify::Full).unwrap_err();
            assert!(matches!(refused, IngestError::ReleaseRefused(_)), "{refused}");
            assert!(refused.to_string().contains(reason), "{refused}");
            assert_eq!(batch.state(), BatchState::Copy2Verified);
        }

        let (_fixture, mut batch) = finished(nothing_known, true);
        batch.release_card(ReleaseVerify::Full).unwrap();
        assert_eq!(batch.state(), BatchState::CardReleased);
    }

    /// Rewrites a batch's journal without the lines `drop` matches, as a damaged or lost journal would.
    /// Closes the batch, and returns its id.
    fn trim_journal(batch: Batch, remove: impl Fn(&str) -> bool) -> String {
        let journal = batch.copy2_dir().join(JOURNAL_FILE);
        let id = batch.batch_id().to_string();
        drop(batch);
        let text = fs::read_to_string(&journal).unwrap();
        let kept: String = text
            .lines()
            .filter(|line| !remove(line))
            .map(|line| format!("{line}\n"))
            .collect();
        fs::write(&journal, kept).unwrap();
        id
    }

    #[test]
    fn each_guard_of_the_release_gate_refuses_on_its_own() {
        // Guard 1, the state: a journal that lost its "copy 2 verified" line, with everything else in
        // order, must still not release. Running the batch again repairs it.
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        run_collecting(&mut batch).0.unwrap();
        let id = trim_journal(batch, |line| line.contains("\"state\":\"copy_2_verified\""));
        let mut reopened = Batch::open(fixture.spec(Some(&id))).unwrap();
        assert_eq!(reopened.state(), BatchState::Copy1Verified);
        let refused = reopened.release_card(ReleaseVerify::Quick).unwrap_err();
        assert!(
            refused.to_string().contains("both copies must be verified first"),
            "{refused}"
        );
        let (result, events) = run_collecting(&mut reopened);
        assert_eq!(result.unwrap(), BatchState::Copy2Verified);
        assert!(
            events.iter().all(|e| !matches!(e, Progress::FileCopied { .. })),
            "nothing needed copying again"
        );
        reopened.release_card(ReleaseVerify::Full).unwrap();

        // Guard 2, the journal: the state says both copies are done but a file has no record at copy 2.
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        run_collecting(&mut batch).0.unwrap();
        let id = trim_journal(batch, |line| line.contains("\"copy\":2") && line.contains("IMG_0002"));
        let mut reopened = Batch::open(fixture.spec(Some(&id))).unwrap();
        assert_eq!(reopened.state(), BatchState::Copy2Verified);
        let refused = reopened.release_card(ReleaseVerify::Quick).unwrap_err();
        assert!(refused.to_string().contains("not verified at both copies"), "{refused}");

        // Guard 4, the manifest: a manifest that no longer lists what was verified.
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        run_collecting(&mut batch).0.unwrap();
        let mut manifest = Manifest::read(batch.copy2_dir()).unwrap();
        manifest.files.pop();
        manifest.write(batch.copy2_dir()).unwrap();
        let refused = batch.release_card(ReleaseVerify::Quick).unwrap_err();
        assert!(refused.to_string().contains("manifest in copy 2"), "{refused}");
        assert_eq!(batch.state(), BatchState::Copy2Verified);
    }

    #[test]
    fn an_interrupted_run_resumes_and_copies_only_what_is_left() {
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        let id = batch.batch_id().to_string();
        assert!(matches!(run_then_cancel(&mut batch, 2), Err(IngestError::Cancelled)));
        assert_eq!(batch.verified_count(1), 2);
        drop(batch);

        assert_eq!(
            Batch::unfinished(&fixture.laptop, EVENT, SHOOTER).unwrap(),
            vec![id.clone()]
        );

        let mut resumed = Batch::open(fixture.spec(Some(&id))).unwrap();
        assert_eq!(resumed.verified_count(1), 2, "the journal remembers what was verified");
        let (result, events) = run_collecting(&mut resumed);
        assert_eq!(result.unwrap(), BatchState::Copy2Verified);

        let count = |copy: u8, skipped: bool| {
            events
                .iter()
                .filter(|e| match e {
                    Progress::FileSkipped { copy: c, .. } => skipped && *c == copy,
                    Progress::FileCopied { copy: c, .. } => !skipped && *c == copy,
                    Progress::StateChanged(_) => false,
                })
                .count()
        };
        assert_eq!(count(1, true), 2, "files already verified are not copied again");
        assert_eq!(count(1, false), 2);
        assert_eq!(count(2, false), 4);

        resumed.release_card(ReleaseVerify::Full).unwrap();
        assert!(Batch::unfinished(&fixture.laptop, EVENT, SHOOTER).unwrap().is_empty());
    }

    #[test]
    fn a_half_copied_file_from_a_power_loss_is_replaced_on_resume() {
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        let id = batch.batch_id().to_string();
        assert!(matches!(run_then_cancel(&mut batch, 1), Err(IngestError::Cancelled)));
        let leftover = batch.copy1_dir().join("DCIM/100CANON/IMG_0002.CR3.skwad-part");
        fs::write(&leftover, b"half a photo").unwrap();
        drop(batch);

        let mut resumed = Batch::open(fixture.spec(Some(&id))).unwrap();
        run_collecting(&mut resumed).0.unwrap();
        assert!(!leftover.exists());
        let report = check_directory(&Manifest::read(resumed.copy1_dir()).unwrap(), resumed.copy1_dir(), None).unwrap();
        assert!(report.is_clean(), "{report:?}");
    }

    #[test]
    fn running_a_finished_batch_again_changes_nothing() {
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        run_collecting(&mut batch).0.unwrap();
        let manifest_before = fs::read(batch.copy1_dir().join(MANIFEST_FILE)).unwrap();
        let copy1_before = snapshot(batch.copy1_dir());

        let (result, events) = run_collecting(&mut batch);
        assert_eq!(result.unwrap(), BatchState::Copy2Verified);
        assert!(events.is_empty());
        assert_eq!(
            fs::read(batch.copy1_dir().join(MANIFEST_FILE)).unwrap(),
            manifest_before
        );
        assert_eq!(snapshot(batch.copy1_dir()), copy1_before);
    }

    #[test]
    fn a_torn_journal_line_does_not_stop_a_resume() {
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        let id = batch.batch_id().to_string();
        assert!(matches!(run_then_cancel(&mut batch, 2), Err(IngestError::Cancelled)));
        let journal = batch.copy2_dir().join(JOURNAL_FILE);
        drop(batch);

        let mut text = fs::read_to_string(&journal).unwrap();
        text.push_str("{\"kind\":\"file_verified\",\"copy\":1,\"na"); // a write that never finished
        fs::write(&journal, text).unwrap();

        let mut resumed = Batch::open(fixture.spec(Some(&id))).unwrap();
        assert_eq!(run_collecting(&mut resumed).0.unwrap(), BatchState::Copy2Verified);
        resumed.release_card(ReleaseVerify::Full).unwrap();
    }

    #[test]
    fn the_two_copies_must_agree_with_each_other() {
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        let id = batch.batch_id().to_string();

        // Stop right after copy 1, then make the card return other bytes (same length).
        let cancel = AtomicBool::new(false);
        let opts = RunOptions {
            chunk_size: 16,
            cancel: Some(&cancel),
        };
        let stopped = batch.run(&opts, &mut |p| {
            if matches!(p, Progress::StateChanged(BatchState::Copy1Verified)) {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(stopped, Err(IngestError::Cancelled)));
        assert_eq!(batch.state(), BatchState::Copy1Verified);
        drop(batch);

        fs::write(fixture.card.join("DCIM/100CANON/IMG_0001.CR3"), vec![0xEEu8; 100]).unwrap();

        let mut resumed = Batch::open(fixture.spec(Some(&id))).unwrap();
        let error = run_collecting(&mut resumed).0.unwrap_err();
        assert!(matches!(error, IngestError::HashMismatch { .. }), "{error}");
        assert_eq!(resumed.state(), BatchState::Copy1Verified);
        assert!(matches!(
            resumed.release_card(ReleaseVerify::Quick),
            Err(IngestError::ReleaseRefused(_))
        ));
    }

    #[test]
    fn the_destinations_must_be_separate_folders() {
        let fixture = Fixture::new(&photos());

        let mut same = fixture.spec(None);
        same.copy2_root = fixture.nas.clone();
        assert!(matches!(Batch::open(same), Err(IngestError::InvalidDestination(_))));

        let mut inside_card = fixture.spec(None);
        inside_card.copy1_root = fixture.card.join("DCIM");
        assert!(matches!(
            Batch::open(inside_card),
            Err(IngestError::InvalidDestination(_))
        ));

        let nested = fixture.nas.join("laptop-copy");
        fs::create_dir(&nested).unwrap();
        let mut inside_copy1 = fixture.spec(None);
        inside_copy1.copy2_root = nested;
        assert!(matches!(
            Batch::open(inside_copy1),
            Err(IngestError::InvalidDestination(_))
        ));

        let mut unsafe_shooter = fixture.spec(None);
        unsafe_shooter.shooter = "../escape".into();
        assert!(matches!(
            Batch::open(unsafe_shooter),
            Err(IngestError::InvalidName { .. })
        ));
    }

    #[test]
    fn states_only_move_forward_one_step_at_a_time() {
        let fixture = Fixture::new(&photos());
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        run_collecting(&mut batch).0.unwrap();

        assert!(
            batch.advance(BatchState::Queued).is_err(),
            "not before the card is released"
        );
        assert!(
            batch.advance(BatchState::CardReleased).is_err(),
            "release has its own gate"
        );
        batch.release_card(ReleaseVerify::Full).unwrap();

        assert!(batch.advance(BatchState::AtOffice).is_err(), "no skipping");
        batch.advance(BatchState::Queued).unwrap();
        batch.advance(BatchState::Queued).unwrap(); // repeating the current state is a no-op
        assert!(batch.advance(BatchState::Copying).is_err(), "no going back");
        batch.advance(BatchState::AtOffice).unwrap();
        batch.advance(BatchState::VerifiedAtParent).unwrap();
        batch.advance(BatchState::Catalogued).unwrap();
        assert!(batch.advance(BatchState::Catalogued).is_ok());
        assert_eq!(BatchState::Catalogued.next(), None);

        // The journal remembers the state across a restart.
        let id = batch.batch_id().to_string();
        drop(batch);
        let reopened = Batch::open(fixture.spec(Some(&id))).unwrap();
        assert_eq!(reopened.state(), BatchState::Catalogued);
    }

    #[test]
    fn an_empty_card_is_not_released() {
        let fixture = Fixture::new(&[]);
        let mut batch = Batch::open(fixture.spec(None)).unwrap();
        run_collecting(&mut batch).0.unwrap();
        assert!(matches!(
            batch.release_card(ReleaseVerify::Quick),
            Err(IngestError::ReleaseRefused(_))
        ));
    }

    #[test]
    fn system_folders_are_left_out_and_odd_names_are_refused_up_front() {
        let mut files = photos();
        files.push(("System Volume Information/tracking.log", vec![1]));
        files.push(("$RECYCLE.BIN/junk", vec![1]));
        let fixture = Fixture::new(&files);
        let batch = Batch::open(fixture.spec(None)).unwrap();
        assert_eq!(batch.planned().len(), 4);

        let odd = Fixture::new(&[("half.skwad-part", vec![1])]);
        assert!(matches!(
            Batch::open(odd.spec(None)),
            Err(IngestError::InvalidName { .. })
        ));
    }

    #[test]
    fn state_names_in_the_journal_are_the_names_in_the_plan() {
        for state in [
            BatchState::Copying,
            BatchState::Copy1Verified,
            BatchState::Copy2Verified,
            BatchState::CardReleased,
            BatchState::Queued,
            BatchState::AtOffice,
            BatchState::VerifiedAtParent,
            BatchState::Catalogued,
        ] {
            assert_eq!(
                serde_json::to_string(&state).unwrap(),
                format!("\"{}\"", state.as_str())
            );
        }
        assert_eq!(BatchState::Copy2Verified.as_str(), "copy_2_verified");
    }

    #[test]
    fn a_batch_is_tied_to_its_child_nas() {
        let fixture = Fixture::new(&photos());
        let batch = Batch::open(fixture.spec(None)).unwrap();
        let id = batch.batch_id().to_string();
        drop(batch);

        let mut other = fixture.spec(Some(&id));
        other.child_source_id = "aaaaaaaa-1111-4222-8333-444455556666".into();
        assert!(matches!(Batch::open(other), Err(IngestError::State(_))));
    }
}
