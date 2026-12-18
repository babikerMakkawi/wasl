//! The file on disk. Pieces go straight to their final place, so there is no
//! joining step at 99%.

use crate::error::{Error, Result};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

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
    with_suffix(target, ".part.wasl")
}
fn with_suffix(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(s);
    o.into()
}

/// A name nobody uses: `a.zip`, `a (1).zip`, `a (2).zip`...
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = crate::filename::split_ext(name);
    let mut i = 0;
    loop {
        let p = dir.join(if i == 0 {
            name.to_string()
        } else {
            format!("{stem} ({i}){ext}")
        });
        if !p.exists() && !part_path(&p).exists() && !journal_path(&p).exists() {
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
