//! Copying one file so that a bad copy cannot be mistaken for a good one.
//!
//! The source is read once. Each chunk goes to a BLAKE3 hasher and to `<name>.skwad-part`. The part
//! file is flushed to disk, read back and hashed again. Only when the two hashes agree, and the
//! source is still the file that was first looked at, is the part file renamed to its final name.
//! A final name therefore only ever holds a complete, verified file.
//!
//! A file that already has the final name is never overwritten or deleted: the same bytes make it
//! `AlreadyPresent`, different bytes are a `Conflict`.
//!
//! Limit: the read-back goes through the operating system, so it can be served from the cache
//! rather than the disk. It proves the write path; the office re-hash and the second copy are what
//! cover the disk itself.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::error::{ioe, IngestError, Result};
use crate::fsutil::{check_cancel, safe_relative, sync_dir, PART_SUFFIX};

pub const DEFAULT_CHUNK: usize = 1 << 20;

/// What identifies a file's content: its length and its BLAKE3 hash (64 hex characters).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDigest {
    pub size: u64,
    pub blake3: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyOutcome {
    /// The file was written, verified and published.
    Copied(FileDigest),
    /// The final name already held exactly these bytes, so nothing was written.
    AlreadyPresent(FileDigest),
}

impl CopyOutcome {
    pub fn digest(&self) -> &FileDigest {
        match self {
            Self::Copied(digest) | Self::AlreadyPresent(digest) => digest,
        }
    }
}

#[derive(Clone, Copy)]
pub struct CopyOptions<'a> {
    /// Bytes read at a time. Small values are for tests.
    pub chunk_size: usize,
    /// Checked between chunks. When it turns true the copy stops and leaves nothing behind.
    pub cancel: Option<&'a AtomicBool>,
}

impl Default for CopyOptions<'_> {
    fn default() -> Self {
        Self {
            chunk_size: DEFAULT_CHUNK,
            cancel: None,
        }
    }
}

/// Test hooks: let a test change the world at the two moments that matter.
#[derive(Default)]
pub(crate) struct Hooks<'a> {
    /// Called after each chunk with the bytes read so far.
    pub after_chunk: Option<&'a mut dyn FnMut(u64)>,
    /// Called once the part file is on disk, before it is read back.
    pub after_write: Option<&'a mut dyn FnMut(&Path)>,
}

/// Hashes a file by reading it.
pub fn hash_file(path: &Path) -> Result<FileDigest> {
    hash_file_with(path, &CopyOptions::default())
}

pub(crate) fn hash_file_with(path: &Path, opts: &CopyOptions<'_>) -> Result<FileDigest> {
    let mut file = File::open(path).map_err(|e| ioe("open", path, e))?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; opts.chunk_size.max(1)];
    let mut size = 0u64;
    loop {
        check_cancel(opts.cancel)?;
        let read = read_chunk(&mut file, &mut buffer, path)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok(FileDigest {
        size,
        blake3: hasher.finalize().to_hex().to_string(),
    })
}

/// Copies `source` to `<dest_dir>/<name>` with the checks described in the module notes. `name` is a
/// `/`-separated relative path; the folders it names are created.
pub fn copy_verified(source: &Path, dest_dir: &Path, name: &str, opts: &CopyOptions<'_>) -> Result<CopyOutcome> {
    copy_with_hooks(source, dest_dir, name, opts, &mut Hooks::default())
}

pub(crate) fn copy_with_hooks(
    source: &Path,
    dest_dir: &Path,
    name: &str,
    opts: &CopyOptions<'_>,
    hooks: &mut Hooks<'_>,
) -> Result<CopyOutcome> {
    let relative = safe_relative(name)?;
    let final_path = dest_dir.join(relative);
    check_cancel(opts.cancel)?;

    let before = fs::metadata(source).map_err(|e| ioe("stat", source, e))?;
    if !before.is_file() {
        return Err(ioe(
            "read",
            source,
            std::io::Error::new(ErrorKind::InvalidInput, "not a regular file"),
        ));
    }

    match fs::symlink_metadata(&final_path) {
        Ok(existing) => return compare_with_existing(source, &before, &final_path, &existing, opts),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(ioe("stat", &final_path, e)),
    }

    let parent = final_path
        .parent()
        .ok_or_else(|| IngestError::InvalidDestination(format!("{} has no parent folder", final_path.display())))?;
    fs::create_dir_all(parent).map_err(|e| ioe("create", parent, e))?;

    let part_path = part_path_for(&final_path);
    let digest = match write_and_verify(source, &part_path, &before, opts, hooks) {
        Ok(digest) => digest,
        Err(error) => {
            let _ = fs::remove_file(&part_path);
            return Err(error);
        }
    };

    // The name was free when we started. Check again just before publishing, so a file that
    // appeared meanwhile is reported instead of replaced. (A create-only landing zone on the NAS
    // closes the remaining gap between this check and the rename.)
    match fs::symlink_metadata(&final_path) {
        Ok(_) => {
            let _ = fs::remove_file(&part_path);
            return Err(IngestError::Conflict {
                path: final_path,
                existing: "a file that appeared while this one was being copied".into(),
                incoming: digest.blake3,
            });
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            return Err(ioe("stat", &final_path, e));
        }
    }
    if let Err(e) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        return Err(ioe("publish", &final_path, e));
    }
    sync_dir(parent);
    Ok(CopyOutcome::Copied(digest))
}

/// The final name is taken. Equal bytes are fine; anything else is refused without touching it.
fn compare_with_existing(
    source: &Path,
    before: &fs::Metadata,
    final_path: &Path,
    existing: &fs::Metadata,
    opts: &CopyOptions<'_>,
) -> Result<CopyOutcome> {
    let incoming = hash_file_with(source, opts)?;
    ensure_unchanged(source, before, incoming.size)?;
    if existing.is_file() && existing.len() == incoming.size {
        let present = hash_file_with(final_path, opts)?;
        if present.blake3 == incoming.blake3 {
            return Ok(CopyOutcome::AlreadyPresent(present));
        }
        return Err(IngestError::Conflict {
            path: final_path.to_path_buf(),
            existing: present.blake3,
            incoming: incoming.blake3,
        });
    }
    Err(IngestError::Conflict {
        path: final_path.to_path_buf(),
        existing: if existing.is_file() {
            format!("a file of {} bytes", existing.len())
        } else {
            "something that is not a regular file".into()
        },
        incoming: incoming.blake3,
    })
}

fn write_and_verify(
    source: &Path,
    part_path: &Path,
    before: &fs::Metadata,
    opts: &CopyOptions<'_>,
    hooks: &mut Hooks<'_>,
) -> Result<FileDigest> {
    let mut input = File::open(source).map_err(|e| ioe("open", source, e))?;
    // A part file left by an earlier crash is ours to replace.
    let mut output = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(part_path)
        .map_err(|e| ioe("create", part_path, e))?;

    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; opts.chunk_size.max(1)];
    let mut total = 0u64;
    loop {
        check_cancel(opts.cancel)?;
        let read = read_chunk(&mut input, &mut buffer, source)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        output
            .write_all(&buffer[..read])
            .map_err(|e| ioe("write", part_path, e))?;
        total += read as u64;
        if let Some(hook) = hooks.after_chunk.as_mut() {
            hook(total);
        }
    }
    output.flush().map_err(|e| ioe("flush", part_path, e))?;
    output.sync_all().map_err(|e| ioe("flush", part_path, e))?;
    drop(output);

    ensure_unchanged(source, before, total)?;

    if let Some(hook) = hooks.after_write.as_mut() {
        hook(part_path);
    }

    let read_hash = hasher.finalize().to_hex().to_string();
    let written = hash_file_with(part_path, opts)?;
    if written.size != total || written.blake3 != read_hash {
        return Err(IngestError::HashMismatch {
            path: part_path.to_path_buf(),
            expected: read_hash,
            actual: written.blake3,
        });
    }
    Ok(FileDigest {
        size: total,
        blake3: read_hash,
    })
}

/// The source must still be the file first looked at: all of it was read, and its length and
/// modification time are unchanged.
fn ensure_unchanged(source: &Path, before: &fs::Metadata, bytes_read: u64) -> Result<()> {
    let after = fs::metadata(source).map_err(|e| ioe("stat", source, e))?;
    if bytes_read < before.len() {
        return Err(IngestError::ShortRead {
            path: source.to_path_buf(),
            expected: before.len(),
            actual: bytes_read,
        });
    }
    if bytes_read != before.len() || after.len() != before.len() || after.modified().ok() != before.modified().ok() {
        return Err(IngestError::SourceChanged {
            path: source.to_path_buf(),
        });
    }
    Ok(())
}

pub(crate) fn part_path_for(final_path: &Path) -> PathBuf {
    let mut part = final_path.as_os_str().to_owned();
    part.push(PART_SUFFIX);
    PathBuf::from(part)
}

fn read_chunk(file: &mut File, buffer: &mut [u8], path: &Path) -> Result<usize> {
    loop {
        match file.read(buffer) {
            Ok(read) => return Ok(read),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(ioe("read", path, e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn small() -> CopyOptions<'static> {
        CopyOptions {
            chunk_size: 8,
            cancel: None,
        }
    }

    fn setup(content: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("card.bin");
        fs::write(&source, content).unwrap();
        let dest = dir.path().join("dest");
        fs::create_dir(&dest).unwrap();
        (dir, source, dest)
    }

    fn names_in(dir: &Path) -> Vec<String> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), out);
                } else {
                    out.push(name);
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, "", &mut out);
        out.sort();
        out
    }

    #[test]
    fn copies_and_verifies_with_the_blake3_of_the_content() {
        let content = b"a frame of footage, longer than one chunk of eight bytes".to_vec();
        let (_keep, source, dest) = setup(&content);

        let outcome = copy_verified(&source, &dest, "DCIM/100CANON/IMG_0001.CR3", &small()).unwrap();

        let expected = blake3::hash(&content).to_hex().to_string();
        assert_eq!(
            outcome,
            CopyOutcome::Copied(FileDigest {
                size: content.len() as u64,
                blake3: expected
            })
        );
        assert_eq!(fs::read(dest.join("DCIM/100CANON/IMG_0001.CR3")).unwrap(), content);
        assert_eq!(
            names_in(&dest),
            vec!["DCIM/100CANON/IMG_0001.CR3"],
            "no part file is left behind"
        );
    }

    #[test]
    fn an_empty_file_is_copied() {
        let (_keep, source, dest) = setup(b"");
        let outcome = copy_verified(&source, &dest, "empty.bin", &small()).unwrap();
        assert_eq!(outcome.digest().size, 0);
        assert!(dest.join("empty.bin").is_file());
    }

    #[test]
    fn the_same_bytes_already_there_are_left_alone() {
        let (_keep, source, dest) = setup(b"same bytes");
        copy_verified(&source, &dest, "a.bin", &small()).unwrap();
        let again = copy_verified(&source, &dest, "a.bin", &small()).unwrap();
        assert!(matches!(again, CopyOutcome::AlreadyPresent(_)));
    }

    #[test]
    fn a_different_file_with_the_name_is_never_overwritten() {
        let (_keep, source, dest) = setup(b"incoming bytes!");
        fs::write(dest.join("a.bin"), b"incoming bytes?").unwrap(); // same length, one byte different
        let error = copy_verified(&source, &dest, "a.bin", &small()).unwrap_err();
        assert!(matches!(error, IngestError::Conflict { .. }), "{error}");
        assert_eq!(fs::read(dest.join("a.bin")).unwrap(), b"incoming bytes?");

        fs::write(dest.join("b.bin"), b"short").unwrap(); // a different length
        let error = copy_verified(&source, &dest, "b.bin", &small()).unwrap_err();
        assert!(matches!(error, IngestError::Conflict { .. }), "{error}");
        assert_eq!(fs::read(dest.join("b.bin")).unwrap(), b"short");
    }

    #[test]
    fn a_source_that_grows_during_the_copy_is_rejected_and_leaves_nothing() {
        let (_keep, source, dest) = setup(&[7u8; 64]);
        let appended = source.clone();
        let mut grow = move |read_so_far: u64| {
            if read_so_far == 8 {
                let mut file = OpenOptions::new().append(true).open(&appended).unwrap();
                file.write_all(b"more").unwrap();
            }
        };
        let mut hooks = Hooks {
            after_chunk: Some(&mut grow),
            after_write: None,
        };
        let error = copy_with_hooks(&source, &dest, "a.bin", &small(), &mut hooks).unwrap_err();
        assert!(matches!(error, IngestError::SourceChanged { .. }), "{error}");
        assert!(names_in(&dest).is_empty(), "no part file and no final file");
    }

    #[test]
    fn a_source_that_shrinks_during_the_copy_is_a_short_read() {
        let (_keep, source, dest) = setup(&[7u8; 64]);
        let truncated = source.clone();
        let mut shrink = move |read_so_far: u64| {
            if read_so_far == 8 {
                OpenOptions::new()
                    .write(true)
                    .open(&truncated)
                    .unwrap()
                    .set_len(16)
                    .unwrap();
            }
        };
        let mut hooks = Hooks {
            after_chunk: Some(&mut shrink),
            after_write: None,
        };
        let error = copy_with_hooks(&source, &dest, "a.bin", &small(), &mut hooks).unwrap_err();
        assert!(matches!(error, IngestError::ShortRead { .. }), "{error}");
        assert!(names_in(&dest).is_empty());
    }

    #[test]
    fn a_corrupted_write_is_caught_by_the_read_back() {
        let (_keep, source, dest) = setup(&[1u8; 40]);
        let mut corrupt = |part: &Path| {
            let mut bytes = fs::read(part).unwrap();
            bytes[20] ^= 0xFF;
            fs::write(part, bytes).unwrap();
        };
        let mut hooks = Hooks {
            after_chunk: None,
            after_write: Some(&mut corrupt),
        };
        let error = copy_with_hooks(&source, &dest, "a.bin", &small(), &mut hooks).unwrap_err();
        assert!(matches!(error, IngestError::HashMismatch { .. }), "{error}");
        assert!(names_in(&dest).is_empty(), "the bad copy is not published");
    }

    #[test]
    fn a_part_file_left_by_a_crash_is_replaced() {
        let (_keep, source, dest) = setup(b"the real bytes");
        fs::write(dest.join("a.bin.skwad-part"), b"half of somethi").unwrap();
        copy_verified(&source, &dest, "a.bin", &small()).unwrap();
        assert_eq!(fs::read(dest.join("a.bin")).unwrap(), b"the real bytes");
        assert_eq!(names_in(&dest), vec!["a.bin"]);
    }

    #[test]
    fn a_cancelled_copy_leaves_nothing_behind() {
        let (_keep, source, dest) = setup(&[3u8; 64]);
        let cancel = AtomicBool::new(false);
        let flag = &cancel;
        let mut stop = |read_so_far: u64| {
            if read_so_far >= 16 {
                flag.store(true, Ordering::Relaxed);
            }
        };
        let mut hooks = Hooks {
            after_chunk: Some(&mut stop),
            after_write: None,
        };
        let opts = CopyOptions {
            chunk_size: 8,
            cancel: Some(&cancel),
        };
        let error = copy_with_hooks(&source, &dest, "a.bin", &opts, &mut hooks).unwrap_err();
        assert!(matches!(error, IngestError::Cancelled), "{error}");
        assert!(names_in(&dest).is_empty());
    }

    #[test]
    fn unsafe_names_are_refused_before_anything_is_written() {
        let (_keep, source, dest) = setup(b"x");
        for bad in ["../escape.bin", "/abs.bin", "a\\b.bin", "x.skwad-part"] {
            let error = copy_verified(&source, &dest, bad, &small()).unwrap_err();
            assert!(matches!(error, IngestError::InvalidName { .. }), "{bad}: {error}");
        }
        assert!(names_in(&dest).is_empty());
    }

    #[test]
    fn the_source_is_not_changed_by_copying_it() {
        let (_keep, source, dest) = setup(b"original");
        let before = fs::metadata(&source).unwrap();
        copy_verified(&source, &dest, "a.bin", &small()).unwrap();
        let after = fs::metadata(&source).unwrap();
        assert_eq!(before.len(), after.len());
        assert_eq!(before.modified().unwrap(), after.modified().unwrap());
        assert_eq!(fs::read(&source).unwrap(), b"original");
    }
}
