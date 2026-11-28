//! The `.skwad-source-id` marker: one file at the root of every source (a child NAS, a parent NAS).
//!
//! A NAS reached by several names, addresses or drive letters, or a portable NAS that gets a new
//! address at each venue, is still one source, because it is registered by the id in this file and
//! not by where it was found.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

use uuid::Uuid;

use crate::error::{ioe, IngestError, Result};

pub const MARKER_FILE: &str = ".skwad-source-id";

/// The id in the marker, or `None` when the source has none yet.
pub fn read(root: &Path) -> Result<Option<Uuid>> {
    let path = root.join(MARKER_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => Uuid::parse_str(text.trim())
            .map(Some)
            .map_err(|_| IngestError::Manifest(format!("{} does not hold a valid id", path.display()))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ioe("read", &path, e)),
    }
}

/// The id in the marker, writing a new one (UUIDv7) if the source has none. An existing marker is
/// never replaced: two devices racing to create it end up agreeing on whichever wrote first.
pub fn read_or_create(root: &Path) -> Result<Uuid> {
    if let Some(id) = read(root)? {
        return Ok(id);
    }
    let path = root.join(MARKER_FILE);
    let id = Uuid::now_v7();
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            writeln!(file, "{id}").map_err(|e| ioe("write", &path, e))?;
            file.sync_all().map_err(|e| ioe("flush", &path, e))?;
            Ok(id)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            read(root)?.ok_or_else(|| IngestError::Manifest(format!("{} exists but is empty", path.display())))
        }
        Err(e) => Err(ioe("create", &path, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_is_created_once_and_then_read_back() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()).unwrap(), None);
        let first = read_or_create(dir.path()).unwrap();
        let second = read_or_create(dir.path()).unwrap();
        assert_eq!(first, second);
        assert_eq!(read(dir.path()).unwrap(), Some(first));
    }

    #[test]
    fn an_existing_marker_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::now_v7();
        fs::write(dir.path().join(MARKER_FILE), format!("{id}\n")).unwrap();
        assert_eq!(read_or_create(dir.path()).unwrap(), id);
    }

    #[test]
    fn a_marker_with_garbage_in_it_is_an_error_not_a_new_id() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MARKER_FILE), "not an id").unwrap();
        assert!(read(dir.path()).is_err());
        assert!(read_or_create(dir.path()).is_err());
    }
}
