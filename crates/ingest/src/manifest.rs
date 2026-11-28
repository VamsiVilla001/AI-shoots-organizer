//! The manifest: what a batch holds, in a form the office can check without trusting the venue.
//!
//! It is written next to the batch's files. [`check_directory`] re-hashes every listed file and
//! reports what is missing, what differs, what is half-copied and what is in the folder but not in
//! the manifest. A folder is only trustworthy when the report is clean.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::copy::{hash_file_with, CopyOptions, FileDigest};
use crate::error::{ioe, IngestError, Result};
use crate::fsutil::{rel_to_name, safe_relative, write_atomic, PART_SUFFIX, TEMP_SUFFIX};

pub const MANIFEST_FILE: &str = "manifest.json";
pub const JOURNAL_FILE: &str = ".skwad-ingest-journal.jsonl";
pub const MANIFEST_VERSION: u32 = 1;

fn manifest_version() -> u32 {
    MANIFEST_VERSION
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardInfo {
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub camera: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    /// Path of the file inside the batch folder, `/`-separated, spelled as on the card.
    pub name: String,
    pub size: u64,
    /// BLAKE3 of the content, 64 hex characters.
    pub blake3: String,
    /// The file's modified time. The ingest tool may replace it with the EXIF capture time.
    #[serde(default)]
    pub captured_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default = "manifest_version")]
    pub version: u32,
    /// UUIDv7.
    pub batch_id: String,
    /// The id in the `.skwad-source-id` marker of the child NAS the batch was written to.
    pub child_source_id: String,
    pub event: String,
    pub shooter: String,
    pub card: CardInfo,
    pub files: Vec<ManifestFile>,
    pub tool: String,
    pub completed_at: String,
}

impl Manifest {
    /// Writes `<dir>/manifest.json` by temp file and rename.
    pub fn write(&self, dir: &Path) -> Result<()> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| IngestError::Manifest(e.to_string()))?;
        write_atomic(&dir.join(MANIFEST_FILE), &bytes)
    }

    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.join(MANIFEST_FILE);
        let bytes = fs::read(&path).map_err(|e| ioe("read", &path, e))?;
        let manifest: Self =
            serde_json::from_slice(&bytes).map_err(|e| IngestError::Manifest(format!("{}: {e}", path.display())))?;
        if manifest.version != MANIFEST_VERSION {
            return Err(IngestError::Manifest(format!(
                "{}: version {} is not supported (this tool reads version {MANIFEST_VERSION})",
                path.display(),
                manifest.version
            )));
        }
        manifest.validate()?;
        Ok(manifest)
    }

    /// Every name must be a safe relative path, listed once, with a well-formed hash.
    pub fn validate(&self) -> Result<()> {
        let mut seen = BTreeSet::new();
        for file in &self.files {
            safe_relative(&file.name)?;
            if !is_blake3_hex(&file.blake3) {
                return Err(IngestError::Manifest(format!(
                    "{}: the hash is not 64 hexadecimal characters",
                    file.name
                )));
            }
            if !seen.insert(file.name.as_str()) {
                return Err(IngestError::Manifest(format!("{} is listed twice", file.name)));
            }
        }
        Ok(())
    }
}

fn is_blake3_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    pub name: String,
    pub expected: FileDigest,
    pub actual: FileDigest,
}

/// What a folder holds compared with its manifest. All lists are sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirectoryReport {
    /// Listed, present, and the hash matches.
    pub verified: Vec<String>,
    /// Listed but not in the folder.
    pub missing: Vec<String>,
    /// Listed and present, but the size or hash differs.
    pub mismatched: Vec<Mismatch>,
    /// In the folder but not in the manifest. Includes links, which are never followed.
    pub unlisted: Vec<String>,
    /// Files still carrying the `.skwad-part` suffix: a copy that did not finish.
    pub partial: Vec<String>,
}

impl DirectoryReport {
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.mismatched.is_empty() && self.unlisted.is_empty() && self.partial.is_empty()
    }
}

/// Re-hashes every file the manifest lists and compares the folder with it. The manifest and the
/// journal themselves are not reported as unlisted.
pub fn check_directory(manifest: &Manifest, dir: &Path, cancel: Option<&AtomicBool>) -> Result<DirectoryReport> {
    manifest.validate()?;
    let opts = CopyOptions {
        cancel,
        ..CopyOptions::default()
    };
    let present = list_folder(dir)?;

    let mut report = DirectoryReport::default();
    let listed: BTreeSet<&str> = manifest.files.iter().map(|f| f.name.as_str()).collect();

    for file in &manifest.files {
        let path = dir.join(safe_relative(&file.name)?);
        if !present.files.contains(&file.name) {
            report.missing.push(file.name.clone());
            continue;
        }
        let actual = hash_file_with(&path, &opts)?;
        let expected = FileDigest {
            size: file.size,
            blake3: file.blake3.to_ascii_lowercase(),
        };
        if actual == expected {
            report.verified.push(file.name.clone());
        } else {
            report.mismatched.push(Mismatch {
                name: file.name.clone(),
                expected,
                actual,
            });
        }
    }

    report.partial = present.partial;
    report.unlisted = present
        .files
        .iter()
        .filter(|name| !listed.contains(name.as_str()))
        .cloned()
        .chain(present.links)
        .collect();
    report.unlisted.sort();
    report.verified.sort();
    report.missing.sort();
    report.mismatched.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(report)
}

struct Folder {
    files: BTreeSet<String>,
    partial: Vec<String>,
    links: Vec<String>,
}

fn list_folder(root: &Path) -> Result<Folder> {
    let mut folder = Folder {
        files: BTreeSet::new(),
        partial: Vec::new(),
        links: Vec::new(),
    };
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| ioe("list", &dir, e))? {
            let entry = entry.map_err(|e| ioe("list", &dir, e))?;
            let path = entry.path();
            let file_type = entry.file_type().map_err(|e| ioe("inspect", &path, e))?;
            let relative = path
                .strip_prefix(root)
                .map_err(|_| IngestError::State(format!("{} is outside {}", path.display(), root.display())))?;
            let name = rel_to_name(relative)?;
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_symlink() {
                folder.links.push(name);
            } else if is_bookkeeping(&name) {
                // The manifest and the journal describe the batch; they are not part of it.
            } else if name.ends_with(PART_SUFFIX) {
                folder.partial.push(name);
            } else {
                folder.files.insert(name);
            }
        }
    }
    folder.partial.sort();
    folder.links.sort();
    Ok(folder)
}

fn is_bookkeeping(name: &str) -> bool {
    name == MANIFEST_FILE || name == JOURNAL_FILE || name == format!("{MANIFEST_FILE}{TEMP_SUFFIX}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(bytes: &[u8]) -> String {
        blake3::hash(bytes).to_hex().to_string()
    }

    fn manifest_for(files: &[(&str, &[u8])]) -> Manifest {
        Manifest {
            version: MANIFEST_VERSION,
            batch_id: "0198a1b2-0000-7000-8000-000000000001".into(),
            child_source_id: "5c1f2c2e-0000-4000-8000-000000000002".into(),
            event: "final-2026".into(),
            shooter: "asha".into(),
            card: CardInfo {
                serial: Some("CARD123".into()),
                camera: Some("CAM456".into()),
            },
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
        }
    }

    fn write_files(dir: &Path, files: &[(&str, &[u8])]) {
        for (name, bytes) in files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    #[test]
    fn a_manifest_round_trips_and_names_its_fields_as_the_plan_does() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = manifest_for(&[("DCIM/IMG_1.CR3", b"one")]);
        manifest.write(dir.path()).unwrap();
        assert_eq!(Manifest::read(dir.path()).unwrap(), manifest);

        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.path().join(MANIFEST_FILE)).unwrap()).unwrap();
        for key in [
            "batch_id",
            "child_source_id",
            "event",
            "shooter",
            "card",
            "files",
            "tool",
            "completed_at",
        ] {
            assert!(json.get(key).is_some(), "missing {key}");
        }
        for key in ["name", "size", "blake3", "captured_at"] {
            assert!(json["files"][0].get(key).is_some(), "file entry is missing {key}");
        }
    }

    #[test]
    fn a_bad_manifest_is_refused() {
        let mut manifest = manifest_for(&[("a.jpg", b"a")]);
        manifest.files[0].blake3 = "nothex".into();
        assert!(manifest.validate().is_err());

        let mut manifest = manifest_for(&[("a.jpg", b"a"), ("b.jpg", b"b")]);
        manifest.files[1].name = "a.jpg".into();
        assert!(manifest.validate().is_err(), "duplicate names");

        let mut manifest = manifest_for(&[("a.jpg", b"a")]);
        manifest.files[0].name = "../a.jpg".into();
        assert!(manifest.validate().is_err(), "a name that leaves the folder");

        let dir = tempfile::tempdir().unwrap();
        let mut manifest = manifest_for(&[("a.jpg", b"a")]);
        manifest.version = 99;
        fs::write(dir.path().join(MANIFEST_FILE), serde_json::to_vec(&manifest).unwrap()).unwrap();
        assert!(Manifest::read(dir.path()).is_err(), "an unknown version");
    }

    #[test]
    fn a_matching_folder_is_clean_even_with_the_manifest_and_journal_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let files: &[(&str, &[u8])] = &[("DCIM/a.jpg", b"aaa"), ("b.mp4", b"bbbb")];
        write_files(dir.path(), files);
        let manifest = manifest_for(files);
        manifest.write(dir.path()).unwrap();
        fs::write(dir.path().join(JOURNAL_FILE), "{}\n").unwrap();

        let report = check_directory(&manifest, dir.path(), None).unwrap();
        assert!(report.is_clean(), "{report:?}");
        assert_eq!(report.verified, vec!["DCIM/a.jpg", "b.mp4"]);
    }

    #[test]
    fn a_file_in_the_folder_but_not_in_the_manifest_is_flagged() {
        let dir = tempfile::tempdir().unwrap();
        let files: &[(&str, &[u8])] = &[("a.jpg", b"aaa")];
        write_files(dir.path(), files);
        write_files(dir.path(), &[("surprise/extra.jpg", b"not listed")]);

        let report = check_directory(&manifest_for(files), dir.path(), None).unwrap();
        assert_eq!(report.unlisted, vec!["surprise/extra.jpg"]);
        assert!(!report.is_clean());
        assert_eq!(report.verified, vec!["a.jpg"]);
    }

    #[test]
    fn missing_changed_and_half_copied_files_are_each_reported() {
        let dir = tempfile::tempdir().unwrap();
        let files: &[(&str, &[u8])] = &[
            ("gone.jpg", b"gone"),
            ("changed.jpg", b"original"),
            ("fine.jpg", b"fine"),
        ];
        let manifest = manifest_for(files);
        write_files(
            dir.path(),
            &[
                ("changed.jpg", b"tampered"),
                ("fine.jpg", b"fine"),
                ("half.jpg.skwad-part", b"hal"),
            ],
        );

        let report = check_directory(&manifest, dir.path(), None).unwrap();
        assert_eq!(report.missing, vec!["gone.jpg"]);
        assert_eq!(report.mismatched.len(), 1);
        assert_eq!(report.mismatched[0].name, "changed.jpg");
        assert_eq!(report.mismatched[0].expected.blake3, hash(b"original"));
        assert_eq!(report.mismatched[0].actual.blake3, hash(b"tampered"));
        assert_eq!(report.partial, vec!["half.jpg.skwad-part"]);
        assert_eq!(report.verified, vec!["fine.jpg"]);
        assert!(
            report.unlisted.is_empty(),
            "a part file is reported as partial, not as unlisted"
        );
    }

    #[test]
    fn a_changed_length_with_the_same_start_is_a_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = manifest_for(&[("a.jpg", b"abcdef")]);
        write_files(dir.path(), &[("a.jpg", b"abc")]);
        let report = check_directory(&manifest, dir.path(), None).unwrap();
        assert_eq!(report.mismatched.len(), 1);
    }
}
