//! The file on disk. Pieces go straight to their final place, so there is no
//! joining step at 99%.

use crate::error::{Error, Result};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct PartFile {
    file: Arc<File>,
    /// Windows handles one request at a time per open file, and makes all
    /// writers wait while that handle is flushed. So writers get their own.
    writers: Arc<[File]>,
    turn: Arc<AtomicUsize>,
}

const WRITERS: usize = if cfg!(windows) { 8 } else { 0 };

impl PartFile {
    pub fn create(path: &Path, size: Option<u64>) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        if let Some(size) = size {
            // Sparse first: without it, Windows fills every byte before the
            // write position with zeros and a big file appears frozen.
            set_sparse(&file, true);
            file.set_len(size)?;
        }
        Self::with(file, path)
    }

    pub fn open(path: &Path) -> Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Self::with(file, path)
    }

    /// One handle instead of nine, for torrents with many files. Creates it.
    pub fn light(path: &Path, size: u64) -> std::io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        if file.metadata()?.len() != size {
            set_sparse(&file, true);
            file.set_len(size)?;
        }
        Ok(Self::one(file))
    }

    /// Only to read.
    pub fn look(path: &Path) -> std::io::Result<Self> {
        Ok(Self::one(File::open(path)?))
    }

    fn one(file: File) -> Self {
        PartFile {
            file: Arc::new(file),
            writers: Arc::new([]),
            turn: Arc::default(),
        }
    }

    fn with(file: File, path: &Path) -> Result<Self> {
        let writers = (0..WRITERS)
            .map(|_| OpenOptions::new().write(true).open(path))
            .collect::<std::io::Result<Vec<_>>>()?;
        Ok(PartFile {
            file: Arc::new(file),
            writers: writers.into(),
            turn: Arc::default(),
        })
    }

    pub fn size(&self) -> Result<u64> {
        Ok(self.file.metadata()?.len())
    }

    pub fn write_at(&self, data: &[u8], offset: u64) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::write_all_at(&*self.file, data, offset)
        }
        #[cfg(windows)]
        {
            let turn = self.turn.fetch_add(1, Ordering::Relaxed);
            let file = match self.writers.len() {
                0 => &*self.file,
                n => &self.writers[turn % n],
            };
            let mut done = 0;
            while done < data.len() {
                let n = std::os::windows::fs::FileExt::seek_write(
                    file,
                    &data[done..],
                    offset + done as u64,
                )?;
                if n == 0 {
                    return Err(std::io::ErrorKind::WriteZero.into());
                }
                done += n;
            }
            Ok(())
        }
    }

    pub fn read_at(&self, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::read_exact_at(&*self.file, buf, offset)
        }
        #[cfg(windows)]
        {
            let mut done = 0;
            while done < buf.len() {
                let n = std::os::windows::fs::FileExt::seek_read(
                    &*self.file,
                    &mut buf[done..],
                    offset + done as u64,
                )?;
                if n == 0 {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                done += n;
            }
            Ok(())
        }
    }

    pub fn sync(&self) -> std::io::Result<()> {
        self.file.sync_data()
    }

    /// Short fingerprint of a byte range on disk.
    pub fn hash_range(&self, start: u64, end: u64) -> std::io::Result<blake3::Hash> {
        let mut h = blake3::Hasher::new();
        self.each_block(start, end, |b| {
            h.update(b);
            true
        })?;
        Ok(h.finalize())
    }

    /// SHA-256 of the whole file; `None` if `keep_going` said stop.
    pub fn sha256(
        &self,
        size: u64,
        keep_going: impl Fn() -> bool,
    ) -> std::io::Result<Option<String>> {
        use sha2::Digest;
        let mut h = sha2::Sha256::new();
        let whole = self.each_block(0, size, |b| {
            h.update(b);
            keep_going()
        })?;
        Ok(whole.then(|| hex(&h.finalize())))
    }

    fn each_block(
        &self,
        start: u64,
        end: u64,
        mut f: impl FnMut(&[u8]) -> bool,
    ) -> std::io::Result<bool> {
        let mut buf = vec![0u8; 1 << 20];
        let mut at = start;
        while at < end {
            let n = ((end - at) as usize).min(buf.len());
            self.read_at(&mut buf[..n], at)?;
            if !f(&buf[..n]) {
                return Ok(false);
            }
            at += n as u64;
        }
        Ok(true)
    }

    pub fn finish(&self) -> std::io::Result<()> {
        self.file.sync_all()?;
        set_sparse(&self.file, false);
        Ok(())
    }
}

/// SHA-256 of a finished file.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    use std::io::Read;
    let mut f = File::open(path)?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(hex(&h.finalize())),
            n => h.update(&buf[..n]),
        }
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(windows)]
fn set_sparse(file: &File, on: bool) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{FILE_SET_SPARSE_BUFFER, FSCTL_SET_SPARSE};
    let arg = FILE_SET_SPARSE_BUFFER { SetSparse: on };
    let mut got = 0u32;
    // SAFETY: the handle is open for the whole call, and the buffer and its
    // length describe `arg`. Drives without sparse support just say no.
    unsafe {
        DeviceIoControl(
            file.as_raw_handle() as _,
            FSCTL_SET_SPARSE,
            &arg as *const _ as *const _,
            std::mem::size_of::<FILE_SET_SPARSE_BUFFER>() as u32,
            std::ptr::null_mut(),
            0,
            &mut got,
            std::ptr::null_mut(),
        );
    }
}
#[cfg(not(windows))]
fn set_sparse(_: &File, _: bool) {} // files are already sparse here

pub fn check_space(dir: &Path, needed: u64) -> Result<()> {
    match fs4::available_space(dir) {
        Ok(free) if free < needed => Err(Error::DiskFull { needed, free }),
        _ => Ok(()), // unknown is not a reason to stop
    }
}

/// `movie.mp4` -> `movie.mp4.part`
pub fn part_path(target: &Path) -> PathBuf {
    with_suffix(target, ".part")
}
pub fn journal_path(target: &Path) -> PathBuf {
    with_suffix(target, ".part.thrust")
}
fn with_suffix(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(s);
    o.into()
}

/// Names that downloads of this program have chosen, also before their files exist.
static CLAIMED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Holds a name as long as it lives.
pub struct Claim(String);

impl Drop for Claim {
    fn drop(&mut self) {
        CLAIMED.lock().unwrap().remove(&self.0);
    }
}

/// `free_name`, and nobody else gets the same one. Between choosing a name and
/// creating the file a server may be asked something, and another download with the
/// same name may begin.
pub fn claim(dir: &Path, name: &str) -> (PathBuf, Claim) {
    claim_beside(dir, name, &BTreeSet::new())
}

/// The same, and none of `others` (as `key` writes them): places of downloads that
/// rest and have no file yet.
pub(crate) fn claim_beside(dir: &Path, name: &str, others: &BTreeSet<String>) -> (PathBuf, Claim) {
    let mut all = CLAIMED.lock().unwrap();
    let p = free(dir, name, &|k| all.contains(k) || others.contains(k));
    let key = key(&p);
    all.insert(key.clone());
    (p, Claim(key))
}

/// Go on at a place that was chosen before. None: somebody else works there.
pub(crate) fn claim_again(p: &Path) -> Option<Claim> {
    let key = key(p);
    let new = CLAIMED.lock().unwrap().insert(key.clone());
    new.then(|| Claim(key))
}

/// Windows does not tell large letters from small ones.
pub(crate) fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// A name nobody uses: `a.zip`, `a (1).zip`, `a (2).zip`...
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let all = CLAIMED.lock().unwrap();
    free(dir, name, &|k| all.contains(k))
}

fn free(dir: &Path, name: &str, claimed: &dyn Fn(&String) -> bool) -> PathBuf {
    let (stem, ext) = crate::filename::split_ext(name);
    let mut i = 0;
    loop {
        let p = dir.join(if i == 0 {
            name.to_string()
        } else {
            format!("{stem} ({i}){ext}")
        });
        let taken = p.exists() || part_path(&p).exists() || journal_path(&p).exists();
        if !taken && !claimed(&key(&p)) {
            return p;
        }
        i += 1;
    }
}

/// Put the finished file in place without ever overwriting another file.
pub fn publish(part: &Path, target: &Path, overwrite: bool) -> Result<PathBuf> {
    let mut to = target.to_path_buf();
    if !overwrite {
        let dir = target.parent().unwrap_or(Path::new("."));
        let name = target
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (stem, ext) = crate::filename::split_ext(&name);
        let mut i = 0;
        // Reserving the name first closes the gap between "is it free?" and "use it".
        loop {
            match OpenOptions::new().write(true).create_new(true).open(&to) {
                Ok(_) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    i += 1;
                    to = dir.join(format!("{stem} ({i}){ext}"));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
    // Antivirus programs often hold a new file for a moment. Wait for them
    // instead of failing at the very end.
    let mut tries = 0;
    loop {
        match std::fs::rename(part, &to) {
            Ok(()) => break,
            Err(_) if tries < 40 && cfg!(windows) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            Err(e) => {
                if !overwrite {
                    let _ = std::fs::remove_file(&to); // our empty reservation
                }
                return Err(e.into());
            }
        }
    }
    #[cfg(unix)]
    if let Some(dir) = to.parent()
        && let Ok(d) = File::open(dir)
    {
        let _ = d.sync_all();
    }
    Ok(to)
}

/// The same for a folder: a free name, and never into a folder that is there.
pub fn publish_folder(part: &Path, target: &Path) -> Result<PathBuf> {
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target.file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    let (mut to, mut i, mut tries) = (target.to_path_buf(), 0, 0);
    loop {
        while to.exists() {
            i += 1;
            to = dir.join(format!("{name} ({i})"));
        }
        match std::fs::rename(part, &to) {
            Ok(()) => return Ok(to),
            // A virus scanner may still be looking at a file inside.
            Err(_) if tries < 40 && cfg!(windows) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Move one file or folder, also to another disk. `to` must be free.
fn carry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    let error = loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => break e,
            // A virus scanner may still be looking at it.
            Err(_) if tries < 20 && cfg!(windows) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            Err(e) => return Err(e),
        }
    };
    drop(error);
    // Another disk: the old one goes only when the new one is complete.
    let copied = copy_all(from, to);
    if copied.is_err() {
        let _ = remove_all(to);
        return copied;
    }
    let _ = remove_all(from);
    Ok(())
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        std::fs::copy(from, to)?;
        return OpenOptions::new().write(true).open(to)?.sync_all();
    }
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        copy_all(&e.path(), &to.join(e.file_name()))?;
    }
    Ok(())
}

fn bytes_of(p: &Path) -> std::io::Result<u64> {
    if !p.is_dir() {
        return Ok(std::fs::metadata(p)?.len());
    }
    let mut all = 0;
    for e in std::fs::read_dir(p)? {
        all += bytes_of(&e?.path())?;
    }
    Ok(all)
}

/// A second one of a finished file or folder, in another folder. It gets its name
/// only when it is complete. Gives the place it got.
pub fn duplicate(from: &Path, dir: &Path) -> Result<PathBuf> {
    if dir.starts_with(from) {
        return Err(std::io::Error::other("a folder cannot go into itself").into());
    }
    std::fs::create_dir_all(dir)?;
    check_space(dir, bytes_of(from)?)?;
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let (to, _claim) = claim(dir, &name);
    let half = to.file_name().unwrap_or_default().to_string_lossy();
    let half = free_name(dir, &format!("{half}.copying"));
    if let Err(e) = copy_all(from, &half).and_then(|()| carry(&half, &to)) {
        let _ = remove_all(&half);
        return Err(e.into());
    }
    Ok(to)
}

fn remove_all(p: &Path) -> std::io::Result<()> {
    match p.is_dir() {
        true => std::fs::remove_dir_all(p),
        false => std::fs::remove_file(p),
    }
}

/// Put a download somewhere else, finished or not. Nothing may be working on
/// it. Gives the place it really got, as other files are never overwritten.
pub fn relocate(from: &Path, to: &Path) -> Result<PathBuf> {
    let dir = to.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let (to, _claim) = claim(dir, &name); // two may move to one name at once
    if from.exists() {
        carry(from, &to)?;
        return Ok(to);
    }
    // The journal is copied first and deleted last. If we are stopped on the
    // way, one complete pair is always left.
    let (old, new) = (journal_path(from), journal_path(&to));
    std::fs::copy(&old, &new)?;
    if let Err(e) = carry(&part_path(from), &part_path(&to)) {
        let _ = std::fs::remove_file(&new);
        return Err(e.into());
    }
    let _ = std::fs::remove_file(&old);
    Ok(to)
}

/// Remove what an unfinished download has left: its parts, in a file or a
/// folder, and its journal. Never the finished file.
pub fn wipe_part(target: &Path) {
    let part = part_path(target);
    let _ = remove_all(&part);
    let _ = std::fs::remove_file(journal_path(target));
}

/// Bytes free where this folder is, or will be.
pub fn free_space(dir: &Path) -> Option<u64> {
    let there = dir.ancestors().find(|d| d.exists())?;
    fs4::available_space(there).ok()
}

/// Tell Windows the file came from the internet, like browsers do, so its own
/// safety checks keep working. Only the site is recorded, never the full link.
pub fn mark_from_internet(path: &Path, origin: &str) {
    if cfg!(windows) {
        let mut p = path.as_os_str().to_owned();
        p.push(":Zone.Identifier");
        let _ = std::fs::write(
            PathBuf::from(p),
            format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={origin}\r\n"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_that_move_to_one_name_at_once() {
        for round in 0..40 {
            let d = tempfile::tempdir().unwrap();
            let go = |n: &'static str| {
                let (from, to) = (d.path().join(n), d.path().join("new/same.zip"));
                std::fs::write(&from, n).unwrap();
                move || (relocate(&from, &to).unwrap(), n)
            };
            let (a, b) = (go("one"), go("two"));
            let (a, b) = (std::thread::spawn(a), std::thread::spawn(b));
            for (at, n) in [a.join().unwrap(), b.join().unwrap()] {
                assert_eq!(std::fs::read_to_string(at).unwrap(), n, "round {round}");
            }
        }
    }

    #[test]
    fn a_download_moves_with_everything_and_overwrites_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a.zip"), d.path().join("new/b.zip"));
        std::fs::create_dir(d.path().join("new")).unwrap();
        std::fs::write(&b, "somebody else's").unwrap();
        // Unfinished: the parts and the journal go together.
        std::fs::write(part_path(&a), "part").unwrap();
        std::fs::write(journal_path(&a), "journal").unwrap();
        let to = relocate(&a, &b).unwrap();
        assert_eq!(to, d.path().join("new/b (1).zip"));
        assert_eq!(std::fs::read(part_path(&to)).unwrap(), b"part");
        assert_eq!(std::fs::read(journal_path(&to)).unwrap(), b"journal");
        assert!(!part_path(&a).exists() && !journal_path(&a).exists());
        // Finished, into a folder that is not there yet.
        std::fs::write(&a, "whole").unwrap();
        let to = relocate(&a, &d.path().join("x/y/c.zip")).unwrap();
        assert!(!a.exists() && std::fs::read(to).unwrap() == b"whole");
        assert_eq!(std::fs::read(&b).unwrap(), b"somebody else's");
        // Nothing there: an error, and no half of a journal somewhere.
        assert!(relocate(&a, &d.path().join("z.zip")).is_err());
        assert!(!journal_path(&d.path().join("z.zip")).exists());
        assert!(free_space(&d.path().join("not/yet")).unwrap() > 0);
    }

    #[test]
    fn copying_to_another_disk_takes_folders_along() {
        let d = tempfile::tempdir().unwrap();
        let from = d.path().join("film");
        std::fs::create_dir_all(from.join("subs")).unwrap();
        std::fs::write(from.join("subs/ar.srt"), "x").unwrap();
        let to = d.path().join("there");
        copy_all(&from, &to).unwrap();
        assert_eq!(std::fs::read(to.join("subs/ar.srt")).unwrap(), b"x");
    }

    #[test]
    fn a_copy_is_whole_or_not_there() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join("film"), d.path().join("to"));
        std::fs::create_dir_all(from.join("cd1")).unwrap();
        std::fs::write(from.join("cd1/a.mkv"), "abc").unwrap();
        for name in ["film", "film (1)"] {
            assert_eq!(duplicate(&from, &to).unwrap(), to.join(name));
            assert_eq!(
                std::fs::read(to.join(name).join("cd1/a.mkv")).unwrap(),
                b"abc"
            );
        }
        assert_eq!(
            std::fs::read_dir(&to).unwrap().count(),
            2,
            "nothing half is left"
        );
        // Into itself it would never end.
        assert!(duplicate(&from, &from.join("cd1")).is_err());
        assert!(duplicate(&d.path().join("gone"), &to).is_err());
    }
}
