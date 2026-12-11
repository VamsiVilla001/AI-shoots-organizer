//! Small file-system helpers shared by the ingest modules.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, SecondsFormat, Utc};

use crate::error::{ioe, IngestError, Result};

/// A file with this ending is a copy in progress. It never holds a final name.
pub(crate) const PART_SUFFIX: &str = ".skwad-part";
/// A file with this ending is a small file being replaced atomically.
pub(crate) const TEMP_SUFFIX: &str = ".skwad-tmp";

/// Accepts only a plain relative path: segments separated by `/`, none empty, none `.` or `..`,
/// no backslash, colon or NUL. This keeps a name from a card or a manifest inside its folder.
pub(crate) fn safe_relative(name: &str) -> Result<PathBuf> {
    let bad = |reason: &'static str| IngestError::InvalidName {
        name: name.to_string(),
        reason,
    };
    if name.is_empty() {
        return Err(bad("it is empty"));
    }
    if name.contains('\\') || name.contains('\0') {
        return Err(bad("it contains a backslash or a NUL"));
    }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        check_segment(part).map_err(bad)?;
        out.push(part);
    }
    Ok(out)
}

/// A name that must be exactly one path segment (an event, a shooter, a batch id).
pub(crate) fn safe_segment(name: &str) -> Result<&str> {
    let bad = |reason: &'static str| IngestError::InvalidName {
        name: name.to_string(),
        reason,
    };
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err(bad("it must be a single name without slashes"));
    }
    check_segment(name).map_err(bad)?;
    Ok(name)
}

fn check_segment(part: &str) -> std::result::Result<(), &'static str> {
    if part.is_empty() {
        return Err("it has an empty path segment");
    }
    if part == "." || part == ".." {
        return Err("it has a . or .. segment");
    }
    if part.contains(':') {
        return Err("it contains a colon");
    }
    if part.ends_with(PART_SUFFIX) || part.ends_with(TEMP_SUFFIX) {
        return Err("it ends with a suffix reserved for files in progress");
    }
    Ok(())
}

/// A relative path as the `/`-separated name used in manifests. Names that are not valid Unicode are
/// refused rather than altered, so a name always round-trips.
pub(crate) fn rel_to_name(rel: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for component in rel.components() {
        let part = component.as_os_str().to_str().ok_or_else(|| IngestError::InvalidName {
            name: rel.to_string_lossy().into_owned(),
            reason: "it is not valid Unicode",
        })?;
        parts.push(part);
    }
    Ok(parts.join("/"))
}

pub(crate) fn check_cancel(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(IngestError::Cancelled);
    }
    Ok(())
}

/// Writes `bytes` to a temporary file beside `path`, flushes it, then renames it into place, so a
/// reader sees the old file or the whole new one and never half of it. Replaces an existing file:
/// only use it for files this crate owns (manifests).
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(TEMP_SUFFIX);
    let temp = PathBuf::from(temp);
    {
        let mut file = File::create(&temp).map_err(|e| ioe("create", &temp, e))?;
        file.write_all(bytes).map_err(|e| ioe("write", &temp, e))?;
        file.sync_all().map_err(|e| ioe("flush", &temp, e))?;
    }
    fs::rename(&temp, path).map_err(|e| ioe("rename into place", path, e))?;
    if let Some(parent) = path.parent() {
        sync_dir(parent);
    }
    Ok(())
}

/// Best effort: asks the operating system to make a directory entry durable. Windows has no portable
/// way to do this through the standard library, so there it does nothing.
#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

#[cfg(not(unix))]
pub(crate) fn sync_dir(dir: &Path) {
    let _ = dir;
}

pub(crate) fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(crate) fn modified_rfc3339(meta: &fs::Metadata) -> Option<String> {
    meta.modified()
        .ok()
        .map(|time| DateTime::<Utc>::from(time).to_rfc3339_opts(SecondsFormat::Secs, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_their_folder() {
        assert!(safe_relative("DCIM/100CANON/IMG_0001.CR3").is_ok());
        for bad in [
            "",
            "/abs",
            "a//b",
            "a/",
            "../x",
            "a/../x",
            "./x",
            "a\\b",
            "C:/x",
            "x.skwad-part",
            "d/x.skwad-tmp",
        ] {
            assert!(safe_relative(bad).is_err(), "{bad:?} should be refused");
        }
        assert!(safe_segment("final-2026").is_ok());
        assert!(safe_segment("a/b").is_err());
        assert!(safe_segment("..").is_err());
    }

    #[test]
    fn a_name_round_trips() {
        let rel = safe_relative("Día 1/Ünï.jpg").unwrap();
        assert_eq!(rel_to_name(&rel).unwrap(), "Día 1/Ünï.jpg");
    }

    #[test]
    fn an_atomic_write_replaces_whole_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1);
    }
}
