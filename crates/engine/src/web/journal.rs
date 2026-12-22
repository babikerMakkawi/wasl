//! The memory of a download. One short line is added after each finished
//! piece, so a crash or power cut never costs more than the last moments.
//!
//! Every line starts with a checksum of itself. A half-written last line is
//! recognised and dropped. Cookies and passwords are never written here.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Header {
    pub v: u32,
    pub url: String,
    pub mirrors: Vec<String>,
    pub size: u64,
    pub piece: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub sha256: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Entry {
    /// Written again whenever the link or the mirrors change; the last one counts.
    Head(Header),
    /// Piece finished: number, fingerprint, and which sources delivered it.
    P(u32, String, u32),
    /// Piece found to be bad later.
    Bad(u32),
}

pub struct Journal {
    file: File,
}

pub struct Loaded {
    pub journal: Journal,
    pub header: Header,
    /// Finished pieces, oldest first.
    pub pieces: Vec<(u32, String, u32)>,
}

impl Journal {
    pub fn create(path: &Path, h: &Header) -> Result<Self> {
        let mut o = OpenOptions::new();
        o.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600); // links can be private
        let file = o.open(path)?;
        lock(&file)?;
        file.set_len(0)?;
        let mut j = Journal { file };
        j.append(&[Entry::Head(h.clone())])?;
        Ok(j)
    }

    pub fn load(path: &Path) -> Result<Loaded> {
        let nothing = || Error::NothingToResume(path.display().to_string());
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|_| nothing())?;
        lock(&file)?;
        let mut raw = Vec::new();
        file.read_to_end(&mut raw)?;
        let mut good = 0usize;
        let mut header = None;
        let mut pieces: Vec<(u32, String, u32)> = Vec::new();
        for line in raw.split_inclusive(|b| *b == b'\n') {
            let Some(entry) = parse(line) else { break };
            good += line.len();
            match entry {
                Entry::Head(h) => header = Some(h),
                Entry::P(n, h, s) => pieces.push((n, h, s)),
                Entry::Bad(n) => pieces.retain(|p| p.0 != n),
            }
        }
        let header: Header = header.ok_or_else(nothing)?;
        if header.v != 1 || header.piece == 0 || header.size == 0 {
            return Err(nothing());
        }
        let count = header.size.div_ceil(header.piece);
        pieces.retain(|p| (p.0 as u64) < count);
        // Drop the damaged tail so new lines start clean.
        file.set_len(good as u64)?;
        file.seek(SeekFrom::End(0))?;
        Ok(Loaded {
            journal: Journal { file },
            header,
            pieces,
        })
    }

    /// Append and force to disk.
    pub fn append(&mut self, entries: &[Entry]) -> Result<()> {
        let mut out = String::new();
        for e in entries {
            let body = serde_json::to_string(e).expect("plain data");
            out.push_str(&check(&body));
            out.push(' ');
            out.push_str(&body);
            out.push('\n');
        }
        self.file.write_all(out.as_bytes())?;
        self.file.sync_data()?;
        Ok(())
    }
}

/// One download, one program.
fn lock(f: &File) -> Result<()> {
    match f.try_lock() {
        Ok(()) => Ok(()),
        Err(std::fs::TryLockError::WouldBlock) => Err(Error::AlreadyRunning),
        Err(std::fs::TryLockError::Error(_)) => Ok(()), // drive without locks
    }
}

fn check(body: &str) -> String {
    blake3::hash(body.as_bytes()).to_hex()[..8].to_string()
}

fn parse(line: &[u8]) -> Option<Entry> {
    let s = std::str::from_utf8(line).ok()?.strip_suffix('\n')?;
    let (c, body) = s.split_once(' ')?;
    (c == check(body)).then(|| serde_json::from_str(body).ok())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head() -> Header {
        Header {
            v: 1,
            url: "https://x/ملف.zip".into(),
            mirrors: vec![],
            size: 100,
            piece: 10,
            etag: None,
            last_modified: None,
            sha256: None,
        }
    }

    /// Cut the journal at every possible byte: it must always load cleanly,
    /// and only ever lose the line that was being written.
    #[test]
    fn survives_a_power_cut_at_any_byte() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("j");
        let mut j = Journal::create(&p, &head()).unwrap();
        for i in 0..5 {
            j.append(&[Entry::P(i, format!("h{i}"), 1)]).unwrap();
        }
        drop(j);
        let raw = std::fs::read(&p).unwrap();
        let first = raw.iter().position(|b| *b == b'\n').unwrap() + 1;
        for cut in 0..=raw.len() {
            std::fs::write(&p, &raw[..cut]).unwrap();
            match Journal::load(&p) {
                Ok(mut l) => {
                    assert!(cut >= first);
                    let want = raw[first..cut].iter().filter(|b| **b == b'\n').count();
                    assert_eq!(l.pieces.len(), want);
                    l.journal.append(&[Entry::P(9, "new".into(), 1)]).unwrap();
                    drop(l);
                    assert_eq!(Journal::load(&p).unwrap().pieces.len(), want + 1);
                }
                Err(e) => {
                    assert!(cut < first);
                    assert!(matches!(e, Error::NothingToResume(_)));
                }
            }
        }
    }

    #[test]
    fn damage_in_the_middle_stops_there() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("j");
        let mut j = Journal::create(&p, &head()).unwrap();
        j.append(&[
            Entry::P(1, "a".into(), 1),
            Entry::P(2, "b".into(), 1),
            Entry::Bad(1),
        ])
        .unwrap();
        drop(j);
        assert_eq!(Journal::load(&p).unwrap().pieces, vec![(2, "b".into(), 1)]);
        let mut raw = std::fs::read(&p).unwrap();
        let second = raw.iter().position(|b| *b == b'\n').unwrap() + 12;
        raw[second] ^= 1;
        std::fs::write(&p, raw).unwrap();
        assert!(Journal::load(&p).unwrap().pieces.is_empty());
    }

    #[test]
    fn two_windows_cannot_share_one_download() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("j");
        let _j = Journal::create(&p, &head()).unwrap();
        assert!(matches!(Journal::load(&p), Err(Error::AlreadyRunning)));
        assert!(matches!(
            Journal::create(&p, &head()),
            Err(Error::AlreadyRunning)
        ));
    }
}
