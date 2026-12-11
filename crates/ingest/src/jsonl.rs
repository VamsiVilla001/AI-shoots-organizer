//! An append-only log of JSON lines that survives a crash in the middle of a write.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{ioe, IngestError, Result};

pub(crate) struct JsonlLog {
    file: File,
    path: PathBuf,
}

impl JsonlLog {
    /// Opens (creating if needed) the log and returns its complete lines. Anything after the last
    /// newline is a write that did not finish; it is cut off so the next entry starts on a clean line.
    /// Losing that last entry is safe for every caller: what it recorded is checked again from disk.
    pub(crate) fn open(path: &Path) -> Result<(Self, String)> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|e| ioe("open", path, e))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| ioe("read", path, e))?;
        let keep = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        if keep < bytes.len() {
            file.set_len(keep as u64).map_err(|e| ioe("trim", path, e))?;
            file.sync_all().map_err(|e| ioe("flush", path, e))?;
        }
        file.seek(SeekFrom::Start(keep as u64))
            .map_err(|e| ioe("seek", path, e))?;
        let text = String::from_utf8(bytes[..keep].to_vec())
            .map_err(|_| IngestError::Journal(format!("{} is not valid UTF-8", path.display())))?;
        Ok((
            Self {
                file,
                path: path.to_path_buf(),
            },
            text,
        ))
    }

    /// Appends one entry and forces it to disk before returning.
    pub(crate) fn append<T: Serialize>(&mut self, entry: &T) -> Result<()> {
        let mut line = serde_json::to_vec(entry).map_err(|e| IngestError::Journal(e.to_string()))?;
        line.push(b'\n');
        self.file
            .write_all(&line)
            .map_err(|e| ioe("append to", &self.path, e))?;
        self.file.sync_data().map_err(|e| ioe("flush", &self.path, e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_torn_last_line_is_cut_off_and_the_next_entry_is_clean() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        fs::write(&path, "{\"n\":1}\n{\"n\":2}\n{\"n\":3").unwrap();

        let (mut log, text) = JsonlLog::open(&path).unwrap();
        assert_eq!(text, "{\"n\":1}\n{\"n\":2}\n");
        log.append(&serde_json::json!({"n": 4})).unwrap();

        let all = fs::read_to_string(&path).unwrap();
        assert_eq!(all, "{\"n\":1}\n{\"n\":2}\n{\"n\":4}\n");
    }

    #[test]
    fn a_new_log_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let (_, text) = JsonlLog::open(&dir.path().join("j.jsonl")).unwrap();
        assert!(text.is_empty());
    }
}
