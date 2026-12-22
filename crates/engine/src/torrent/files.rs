//! The files of a torrent on the disk, for the library.

use super::*;

#[derive(Default)]
pub(super) struct Slot {
    pub(super) file: Option<Arc<PartFile>>,
    pub(super) wanted: bool,
}

/// The files of one torrent. They are created when the first byte arrives, so
/// files nobody chose never appear. Pieces can reach into such a file; those
/// bytes wait in `rest`, a folder of Thrust's own.
pub(super) struct Store {
    pub(super) root: PathBuf,
    pub(super) rest: PathBuf,
    pub(super) single: bool,
    pub(super) read_only: bool,
    pub(super) piece: u64,
    pub(super) files: Arc<Vec<TorrentFile>>,
    pub(super) slots: Vec<RwLock<Slot>>,
    pub(super) open: AtomicUsize,
}

impl Store {
    pub(super) fn new(plan: &Plan, root: PathBuf, rest: PathBuf, read_only: bool) -> Self {
        Store {
            root,
            rest,
            single: plan.single,
            read_only,
            piece: plan.piece,
            files: plan.files.clone(),
            slots: plan.files.iter().map(|_| RwLock::default()).collect(),
            open: AtomicUsize::new(0),
        }
    }

    pub(super) fn main(&self, i: usize) -> PathBuf {
        match below(&self.files[i].path) {
            Some(rel) if !self.single => self.root.join(rel),
            _ => self.root.clone(),
        }
    }
    pub(super) fn spare(&self, i: usize) -> PathBuf {
        self.rest.join(i.to_string())
    }

    pub(super) fn get(&self, i: usize, write: bool) -> std::io::Result<Arc<PartFile>> {
        let slot = self.slots.get(i).ok_or(std::io::ErrorKind::NotFound)?;
        if let Some(f) = &slot.read().unwrap().file {
            return Ok(f.clone());
        }
        if self.open.load(Relaxed) >= MOST_OPEN {
            self.close(Some(i));
        }
        let mut slot = slot.write().unwrap();
        if let Some(f) = &slot.file {
            return Ok(f.clone());
        }
        let main = self.main(i);
        let path = if slot.wanted || main.exists() {
            main
        } else {
            self.spare(i)
        };
        let size = self.files[i].size;
        let f = if self.read_only {
            PartFile::look(&path)?
        } else if path.exists() {
            PartFile::light(&path, size)?
        } else if write {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            PartFile::light(&path, size)?
        } else {
            return Err(std::io::ErrorKind::NotFound.into());
        };
        let f = Arc::new(f);
        slot.file = Some(f.clone());
        self.open.fetch_add(1, Relaxed);
        Ok(f)
    }

    /// Work with a file that nobody moves meanwhile: `choose` waits for us. Bytes
    /// written through an older file would stay behind.
    pub(super) fn with<T>(
        &self,
        i: usize,
        write: bool,
        work: impl FnOnce(&PartFile) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        loop {
            self.get(i, write)?;
            // Closed again since then: once more.
            if let Some(f) = &self.slots[i].read().unwrap().file {
                return work(f);
            }
        }
    }

    /// Let go of the files; they are opened again when needed.
    pub(super) fn close(&self, but: Option<usize>) {
        for (i, s) in self.slots.iter().enumerate() {
            if Some(i) != but
                && let Some(_) = s.write().unwrap().file.take()
            {
                self.open.fetch_sub(1, Relaxed);
            }
        }
    }

    /// Choose other files. Bytes that were kept aside move to their place.
    pub(super) fn choose(&self, want: &BTreeSet<usize>) -> std::io::Result<()> {
        for (i, s) in self.slots.iter().enumerate() {
            let mut s = s.write().unwrap();
            let (now, before) = (want.contains(&i), s.wanted);
            s.wanted = now;
            let spare = self.spare(i);
            if !now || before || self.read_only || self.files[i].pad || !spare.exists() {
                continue;
            }
            if s.file.take().is_some() {
                self.open.fetch_sub(1, Relaxed);
            }
            let (main, size) = (self.main(i), self.files[i].size);
            if let Some(dir) = main.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let from = PartFile::light(&spare, size)?;
            let to = PartFile::light(&main, size)?;
            // Only the pieces at both ends can have been written.
            let head = 0..self.piece.min(size);
            let tail = size.saturating_sub(self.piece).max(head.end)..size;
            for r in [head, tail] {
                let mut buf = vec![0; (r.end - r.start) as usize];
                from.read_at(&mut buf, r.start)?;
                to.write_at(&buf, r.start)?;
            }
            drop(from);
            let _ = std::fs::remove_file(spare);
        }
        Ok(())
    }

    /// All chosen files safely on the disk, and nothing else.
    pub(super) fn finish(&self) -> std::io::Result<()> {
        for (i, f) in self.files.iter().enumerate().filter(|(_, f)| !f.pad) {
            if self.slots[i].read().unwrap().wanted {
                // Empty files have no piece that would have created them.
                let part = self.get(i, true)?;
                if part.size().map_err(std::io::Error::other)? != f.size {
                    return Err(std::io::Error::other("a file has the wrong length"));
                }
                part.finish()?;
                drop(part);
                if self.slots[i].write().unwrap().file.take().is_some() {
                    self.open.fetch_sub(1, Relaxed);
                }
            }
        }
        self.close(None);
        for (i, s) in self.slots.iter().enumerate() {
            if !self.single && !self.files[i].pad && !s.read().unwrap().wanted {
                let _ = std::fs::remove_file(self.main(i)); // was started, then unticked
            }
        }
        Ok(())
    }
}

/// What the library holds. After a pause it gets a new hand, and late writes
/// through the old one go nowhere.
pub(super) struct Hand {
    pub(super) store: Arc<Store>,
    pub(super) off: AtomicBool,
}

impl Hand {
    pub(super) fn on(&self) -> anyhow::Result<&Store> {
        anyhow::ensure!(!self.off.load(Relaxed), "this torrent was paused");
        Ok(&self.store)
    }
}

impl TorrentStorage for Hand {
    fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<()> {
        Ok(())
    }
    fn pread_exact(&self, i: usize, at: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        Ok(self.on()?.with(i, false, |f| f.read_at(buf, at))?)
    }
    fn pwrite_all(&self, i: usize, at: u64, buf: &[u8]) -> anyhow::Result<()> {
        let s = self.on()?;
        anyhow::ensure!(!s.read_only, "shared files are never changed");
        Ok(s.with(i, true, |f| f.write_at(buf, at))?)
    }
    fn remove_file(&self, _: usize, _: &Path) -> anyhow::Result<()> {
        Ok(()) // deleting is ours
    }
    fn remove_directory_if_empty(&self, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
    fn ensure_file_length(&self, _: usize, _: u64) -> anyhow::Result<()> {
        Ok(()) // every file gets its length when it is created
    }
    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        self.on()?;
        self.off.store(true, Relaxed);
        Ok(Box::new(Hand {
            store: self.store.clone(),
            off: AtomicBool::new(false),
        }))
    }
}

#[derive(Clone)]
pub(super) struct Maker(pub(super) Arc<Store>);

impl StorageFactory for Maker {
    type Storage = Hand;
    fn create(&self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<Hand> {
        Ok(Hand {
            store: self.0.clone(),
            off: AtomicBool::new(false),
        })
    }
    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}
