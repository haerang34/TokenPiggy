use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata},
    io::{self, BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
};

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    len: u64,
    modified: DateTime<Utc>,
    file_id: FileId,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileId {
    volume: u64,
    index: u64,
}

impl FileStamp {
    pub fn read(path: &Path, since: DateTime<Utc>) -> io::Result<Option<Self>> {
        let metadata = fs::metadata(path)?;
        if !is_candidate(&metadata, since)? {
            return Ok(None);
        }
        #[cfg(windows)]
        let stamp = Self::from_file(&File::open(path)?)?;
        #[cfg(not(windows))]
        let stamp = Self::from_metadata(&metadata)?;
        Ok((stamp.modified >= since).then_some(stamp))
    }

    #[cfg(not(windows))]
    fn from_metadata(metadata: &Metadata) -> io::Result<Self> {
        #[cfg(unix)]
        let file_id = {
            use std::os::unix::fs::MetadataExt;
            FileId {
                volume: metadata.dev(),
                index: metadata.ino(),
            }
        };
        #[cfg(not(unix))]
        let file_id = FileId::default();
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?.into(),
            file_id,
        })
    }

    #[cfg(not(windows))]
    fn from_file(file: &File) -> io::Result<Self> {
        Self::from_metadata(&file.metadata()?)
    }

    #[cfg(windows)]
    fn from_file(file: &File) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };

        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // The borrowed file handle remains valid for the whole call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let metadata = file.metadata()?;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?.into(),
            file_id: FileId {
                volume: u64::from(info.dwVolumeSerialNumber),
                index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
            },
        })
    }
}

fn is_candidate(metadata: &Metadata, since: DateTime<Utc>) -> io::Result<bool> {
    Ok(metadata.is_file() && DateTime::<Utc>::from(metadata.modified()?) >= since)
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Tail {
    files: BTreeMap<PathBuf, Cursor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Cursor {
    stamp: FileStamp,
    offset: u64,
    pending_reset: bool,
    #[serde(default)]
    retry: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReadOutcome {
    pub reset: bool,
    pub lines: usize,
}

impl Tail {
    pub fn read(
        &mut self,
        path: &Path,
        since: DateTime<Utc>,
        mut on_line: impl FnMut(&[u8]),
    ) -> io::Result<ReadOutcome> {
        self.read_with_reset(path, since, |_, line| on_line(line))
    }

    pub fn read_with_reset(
        &mut self,
        path: &Path,
        since: DateTime<Utc>,
        mut on_line: impl FnMut(bool, &[u8]),
    ) -> io::Result<ReadOutcome> {
        let metadata = fs::metadata(path)?;
        if !is_candidate(&metadata, since)? {
            return Ok(ReadOutcome::default());
        }
        #[cfg(not(windows))]
        {
            let looked_up = FileStamp::from_metadata(&metadata)?;
            if self.unchanged(path, &looked_up) {
                return Ok(ReadOutcome::default());
            }
        }

        let file = File::open(path)?;
        let stamp = FileStamp::from_file(&file)?;
        if stamp.modified < since || self.unchanged(path, &stamp) {
            return Ok(ReadOutcome::default());
        }

        let previous = self.files.get(path);
        let reset = previous.is_none_or(|cursor| {
            stamp.len < cursor.stamp.len
                || stamp.len < cursor.offset
                || stamp.file_id != cursor.stamp.file_id
        });
        let mut cursor = if reset {
            Cursor {
                stamp: stamp.clone(),
                offset: 0,
                pending_reset: true,
                retry: false,
            }
        } else {
            previous
                .expect("cursor exists when the file is unchanged or appended")
                .clone()
        };

        let mut reader = BufReader::new(file);
        reader.seek(SeekFrom::Start(cursor.offset))?;
        let mut lines = 0;
        let mut line = Vec::new();
        let read_result = loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(_) if line.last() == Some(&b'\n') => {
                    on_line(cursor.pending_reset, &line[..line.len() - 1]);
                    cursor.pending_reset = false;
                    cursor.offset += line.len() as u64;
                    lines += 1;
                }
                Ok(_) => break Ok(()),
                Err(error) => break Err(error),
            }
        };
        // A failed read can still have delivered complete lines. Retry from their offset.
        cursor.retry = read_result.is_err();
        cursor.stamp = stamp;
        self.files.insert(path.to_owned(), cursor);
        read_result.map(|()| ReadOutcome { reset, lines })
    }

    fn unchanged(&self, path: &Path, stamp: &FileStamp) -> bool {
        self.files
            .get(path)
            .is_some_and(|cursor| !cursor.retry && cursor.stamp == *stamp)
    }

    pub fn prune(&mut self, since: DateTime<Utc>) {
        self.files
            .retain(|_, cursor| cursor.stamp.modified >= since);
    }

    pub fn forget(&mut self, path: &Path) {
        self.files.remove(path);
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_dir;
    use std::io::Write;

    #[test]
    fn incomplete_line_waits_for_append_and_offsets_survive_restart() {
        let dir = test_dir();
        let path = dir.path().join("test.jsonl");
        fs::write(&path, b"first\nlast").unwrap();
        let mut tail = Tail::default();
        let mut lines = Vec::new();
        tail.read_with_reset(&path, DateTime::<Utc>::UNIX_EPOCH, |reset, line| {
            lines.push((reset, line.to_vec()));
        })
        .unwrap();
        assert_eq!(lines, vec![(true, b"first".to_vec())]);

        let bytes = serde_json::to_vec(&tail).unwrap();
        tail = serde_json::from_slice(&bytes).unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b" line\n").unwrap();
        drop(file);
        tail.read_with_reset(&path, DateTime::<Utc>::UNIX_EPOCH, |reset, line| {
            lines.push((reset, line.to_vec()));
        })
        .unwrap();
        assert_eq!(
            lines,
            vec![(true, b"first".to_vec()), (false, b"last line".to_vec())]
        );
        assert_eq!(
            tail.read(&path, DateTime::<Utc>::UNIX_EPOCH, |_| unreachable!())
                .unwrap(),
            ReadOutcome::default()
        );
    }

    #[test]
    fn truncation_and_replacement_rewind() {
        let dir = test_dir();
        let path = dir.path().join("test.jsonl");
        let replacement = dir.path().join("next.jsonl");
        let mut tail = Tail::default();
        let mut lines = Vec::new();
        let since = DateTime::<Utc>::UNIX_EPOCH;
        fs::write(&path, b"old longer content\n").unwrap();
        tail.read(&path, since, |_| ()).unwrap();
        fs::write(&path, b"x\n").unwrap();
        assert!(
            tail.read(&path, since, |line| lines.push(line.to_vec()))
                .unwrap()
                .reset
        );
        fs::write(&replacement, b"y\n").unwrap();
        fs::rename(&replacement, &path).unwrap();
        assert!(
            tail.read(&path, since, |line| lines.push(line.to_vec()))
                .unwrap()
                .reset
        );
        assert_eq!(lines, vec![b"x".to_vec(), b"y".to_vec()]);
    }

    #[test]
    fn excludes_files_outside_lookback() {
        let dir = test_dir();
        let path = dir.path().join("old.jsonl");
        fs::write(&path, b"unused\n").unwrap();
        let future = Utc::now() + chrono::TimeDelta::days(1);
        assert!(FileStamp::read(&path, future).unwrap().is_none());
        assert_eq!(
            Tail::default()
                .read(&path, future, |_| unreachable!())
                .unwrap(),
            ReadOutcome::default()
        );
    }
}
