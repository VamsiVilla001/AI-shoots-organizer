//! The office side of ingest: check a batch against its manifest, then promote what is verified.
//!
//! Step 8 of the plan. The landing folder (a batch folder that came in over link A or from a docked
//! child NAS) is re-hashed against the manifest. Every file that matches is copied to the parent
//! library at `<parent>/<event>/<shooter>/<batch id>/<name>` by the same verified, never-overwrite
//! copy the venue used. The landing folder is never changed or cleared here: clearing the child is a
//! separate, later decision.
//!
//! A ledger per event and shooter (`.skwad-ledger.jsonl`) records the hash and size of everything
//! promoted. A file whose content is already in the ledger is reported as already present and not
//! promoted again, so running the same batch twice, or ingesting the same card under a new batch
//! id, creates no duplicates for that event and shooter. Identical bytes for a different shooter or
//! event are not merged: that would be a decision about rights, not about bytes.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::copy::{copy_verified, CopyOptions, CopyOutcome};
use crate::error::{ioe, IngestError, Result};
use crate::fsutil::{check_cancel, now_rfc3339, safe_relative, safe_segment};
use crate::jsonl::JsonlLog;
use crate::manifest::{check_directory, DirectoryReport, Manifest};

pub const LEDGER_FILE: &str = ".skwad-ledger.jsonl";

#[derive(Serialize, Deserialize)]
struct LedgerEntry {
    blake3: String,
    size: u64,
    /// Where the content is, relative to the parent root, `/`-separated.
    path: String,
    batch_id: String,
    at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlreadyPresent {
    /// The name in the manifest.
    pub name: String,
    /// Where the same content already is, relative to the parent root.
    pub existing: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromoteReport {
    pub batch_id: String,
    /// `<parent>/<event>/<shooter>/<batch id>`
    pub destination: PathBuf,
    /// How many files the manifest lists.
    pub listed: usize,
    /// Copied to the parent in this run.
    pub promoted: Vec<String>,
    pub already_present: Vec<AlreadyPresent>,
    /// Verified at the landing folder, but a different file already holds the destination name.
    /// Nothing was overwritten.
    pub conflicts: Vec<String>,
    /// The landing folder compared with its manifest: missing, changed, half-copied and unlisted files.
    pub problems: DirectoryReport,
}

impl PromoteReport {
    /// True when the whole manifest is accounted for at the parent and nothing is amiss at the
    /// landing folder. Only then is it reasonable to move the batch to `verified_at_parent`.
    pub fn fully_verified(&self) -> bool {
        self.problems.is_clean()
            && self.conflicts.is_empty()
            && self.promoted.len() + self.already_present.len() == self.listed
    }
}

/// Verifies the batch in `landing_dir` and promotes its verified files under `parent_root`.
/// Safe to run again after any interruption.
pub fn promote(landing_dir: &Path, parent_root: &Path, cancel: Option<&AtomicBool>) -> Result<PromoteReport> {
    let manifest = Manifest::read(landing_dir)?;
    let event = safe_segment(&manifest.event)?;
    let shooter = safe_segment(&manifest.shooter)?;
    let batch_id = safe_segment(&manifest.batch_id)?;

    let problems = check_directory(&manifest, landing_dir, cancel)?;
    let verified: HashSet<String> = problems.verified.iter().cloned().collect();

    let scope = parent_root.join(event).join(shooter);
    let destination = scope.join(batch_id);
    fs::create_dir_all(&scope).map_err(|e| ioe("create", &scope, e))?;
    let (mut ledger, text) = JsonlLog::open(&scope.join(LEDGER_FILE))?;
    let mut known: HashMap<(String, u64), String> = HashMap::new();
    for (index, line) in text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty()) {
        let entry: LedgerEntry =
            serde_json::from_str(line).map_err(|e| IngestError::Journal(format!("ledger line {}: {e}", index + 1)))?;
        known.insert((entry.blake3, entry.size), entry.path);
    }

    let mut report = PromoteReport {
        batch_id: batch_id.to_string(),
        destination: destination.clone(),
        listed: manifest.files.len(),
        promoted: Vec::new(),
        already_present: Vec::new(),
        conflicts: Vec::new(),
        problems,
    };
    let opts = CopyOptions {
        cancel,
        ..CopyOptions::default()
    };

    for file in &manifest.files {
        check_cancel(cancel)?;
        if !verified.contains(&file.name) {
            continue;
        }
        let key = (file.blake3.to_ascii_lowercase(), file.size);

        if let Some(existing) = known.get(&key) {
            if exists_with_size(parent_root, existing, file.size) {
                report.already_present.push(AlreadyPresent {
                    name: file.name.clone(),
                    existing: existing.clone(),
                });
                continue;
            }
        }

        let source = landing_dir.join(safe_relative(&file.name)?);
        match copy_verified(&source, &destination, &file.name, &opts) {
            Ok(outcome) => {
                let fresh = matches!(outcome, CopyOutcome::Copied(_));
                let digest = outcome.digest();
                if digest.blake3 != key.0 || digest.size != key.1 {
                    // The landing file changed between the check and the copy.
                    return Err(IngestError::HashMismatch {
                        path: source,
                        expected: key.0,
                        actual: digest.blake3.clone(),
                    });
                }
                let path = format!("{event}/{shooter}/{batch_id}/{}", file.name);
                if known.get(&key) != Some(&path) {
                    ledger.append(&LedgerEntry {
                        blake3: key.0.clone(),
                        size: key.1,
                        path: path.clone(),
                        batch_id: batch_id.to_string(),
                        at: now_rfc3339(),
                    })?;
                    known.insert(key, path.clone());
                }
                if fresh {
                    report.promoted.push(file.name.clone());
                } else {
                    report.already_present.push(AlreadyPresent {
                        name: file.name.clone(),
                        existing: path,
                    });
                }
            }
            Err(IngestError::Conflict { .. }) => report.conflicts.push(file.name.clone()),
            Err(other) => return Err(other),
        }
    }
    Ok(report)
}

fn exists_with_size(root: &Path, relative: &str, size: u64) -> bool {
    safe_relative(relative)
        .ok()
        .and_then(|rel| fs::symlink_metadata(root.join(rel)).ok())
        .is_some_and(|meta| meta.is_file() && meta.len() == size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{CardInfo, ManifestFile, MANIFEST_VERSION};

    fn hash(bytes: &[u8]) -> String {
        blake3::hash(bytes).to_hex().to_string()
    }

    /// A landing folder holding `files`, with a manifest for `batch` / `shooter`.
    fn landing(root: &Path, batch: &str, shooter: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let dir = root.join(format!("landing-{batch}"));
        for (name, bytes) in files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        let manifest = Manifest {
            version: MANIFEST_VERSION,
            batch_id: batch.into(),
            child_source_id: "5c1f2c2e-1111-4222-8333-444455556666".into(),
            event: "final-2026".into(),
            shooter: shooter.into(),
            card: CardInfo::default(),
            files: files
                .iter()
                .map(|(name, bytes)| ManifestFile {
                    name: (*name).into(),
                    size: bytes.len() as u64,
                    blake3: hash(bytes),
                    captured_at: None,
                })
                .collect(),
            tool: "test".into(),
            completed_at: "2026-11-28T10:00:00.000Z".into(),
        };
        manifest.write(&dir).unwrap();
        dir
    }

    const A: &[u8] = b"photo a";
    const B: &[u8] = b"photo bb";

    #[test]
    fn a_verified_batch_is_promoted_and_the_landing_folder_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        fs::create_dir(&parent).unwrap();
        let dir = landing(root.path(), "batch-1", "asha", &[("DCIM/a.jpg", A), ("b.jpg", B)]);

        let report = promote(&dir, &parent, None).unwrap();
        assert!(report.fully_verified(), "{report:?}");
        assert_eq!(report.promoted, vec!["DCIM/a.jpg", "b.jpg"]);
        assert_eq!(fs::read(parent.join("final-2026/asha/batch-1/DCIM/a.jpg")).unwrap(), A);
        assert_eq!(fs::read(dir.join("DCIM/a.jpg")).unwrap(), A, "the landing copy stays");
    }

    #[test]
    fn running_the_same_batch_again_promotes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        fs::create_dir(&parent).unwrap();
        let dir = landing(root.path(), "batch-1", "asha", &[("a.jpg", A), ("b.jpg", B)]);

        promote(&dir, &parent, None).unwrap();
        let again = promote(&dir, &parent, None).unwrap();
        assert!(again.promoted.is_empty());
        assert_eq!(again.already_present.len(), 2);
        assert!(again.fully_verified());
    }

    #[test]
    fn the_same_bytes_under_a_new_batch_id_are_not_promoted_twice() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        fs::create_dir(&parent).unwrap();
        let first = landing(root.path(), "batch-1", "asha", &[("a.jpg", A)]);
        let reingest = landing(root.path(), "batch-2", "asha", &[("a.jpg", A)]);

        promote(&first, &parent, None).unwrap();
        let report = promote(&reingest, &parent, None).unwrap();
        assert!(report.promoted.is_empty());
        assert_eq!(
            report.already_present,
            vec![AlreadyPresent {
                name: "a.jpg".into(),
                existing: "final-2026/asha/batch-1/a.jpg".into()
            }]
        );
        assert!(
            !parent.join("final-2026/asha/batch-2/a.jpg").exists(),
            "no duplicate file"
        );
    }

    #[test]
    fn identical_bytes_from_another_shooter_are_kept_separately() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        fs::create_dir(&parent).unwrap();
        let asha = landing(root.path(), "batch-1", "asha", &[("a.jpg", A)]);
        let ravi = landing(root.path(), "batch-2", "ravi", &[("a.jpg", A)]);

        promote(&asha, &parent, None).unwrap();
        let report = promote(&ravi, &parent, None).unwrap();
        assert_eq!(report.promoted, vec!["a.jpg"]);
        assert!(parent.join("final-2026/ravi/batch-2/a.jpg").is_file());
    }

    #[test]
    fn a_changed_file_is_flagged_and_not_promoted_but_good_files_are() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        fs::create_dir(&parent).unwrap();
        let dir = landing(root.path(), "batch-1", "asha", &[("a.jpg", A), ("b.jpg", B)]);
        fs::write(dir.join("a.jpg"), b"corrupted in transit").unwrap();

        let report = promote(&dir, &parent, None).unwrap();
        assert_eq!(report.problems.mismatched.len(), 1);
        assert_eq!(report.problems.mismatched[0].name, "a.jpg");
        assert_eq!(report.promoted, vec!["b.jpg"]);
        assert!(!parent.join("final-2026/asha/batch-1/a.jpg").exists());
        assert!(!report.fully_verified());
    }

    #[test]
    fn a_file_missing_from_the_manifest_is_flagged_and_not_promoted() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        fs::create_dir(&parent).unwrap();
        let dir = landing(root.path(), "batch-1", "asha", &[("a.jpg", A)]);
        fs::write(dir.join("stray.jpg"), b"nobody listed me").unwrap();

        let report = promote(&dir, &parent, None).unwrap();
        assert_eq!(report.problems.unlisted, vec!["stray.jpg"]);
        assert_eq!(report.promoted, vec!["a.jpg"]);
        assert!(!parent.join("final-2026/asha/batch-1/stray.jpg").exists());
        assert!(!report.fully_verified());
    }

    #[test]
    fn a_different_file_already_at_the_destination_is_never_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        let taken = parent.join("final-2026/asha/batch-1");
        fs::create_dir_all(&taken).unwrap();
        fs::write(taken.join("a.jpg"), b"someone else's file").unwrap();
        let dir = landing(root.path(), "batch-1", "asha", &[("a.jpg", A)]);

        let report = promote(&dir, &parent, None).unwrap();
        assert_eq!(report.conflicts, vec!["a.jpg"]);
        assert!(report.promoted.is_empty());
        assert_eq!(fs::read(taken.join("a.jpg")).unwrap(), b"someone else's file");
        assert!(!report.fully_verified());
    }

    #[test]
    fn a_lost_ledger_or_a_lost_file_heals_on_the_next_run() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        fs::create_dir(&parent).unwrap();
        let dir = landing(root.path(), "batch-1", "asha", &[("a.jpg", A), ("b.jpg", B)]);
        promote(&dir, &parent, None).unwrap();

        // The ledger is lost: the files are found where they should be and recorded again.
        fs::remove_file(parent.join("final-2026/asha").join(LEDGER_FILE)).unwrap();
        let report = promote(&dir, &parent, None).unwrap();
        assert!(report.promoted.is_empty());
        assert_eq!(report.already_present.len(), 2);
        assert!(parent.join("final-2026/asha").join(LEDGER_FILE).is_file());

        // A promoted file is lost: it is promoted again rather than trusted from the ledger.
        fs::remove_file(parent.join("final-2026/asha/batch-1/b.jpg")).unwrap();
        let report = promote(&dir, &parent, None).unwrap();
        assert_eq!(report.promoted, vec!["b.jpg"]);
        assert!(report.fully_verified());
    }

    #[test]
    fn a_manifest_that_could_escape_its_folder_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        fs::create_dir(&parent).unwrap();
        let dir = landing(root.path(), "batch-1", "../asha", &[("a.jpg", A)]);
        assert!(matches!(
            promote(&dir, &parent, None),
            Err(IngestError::InvalidName { .. })
        ));
    }
}
