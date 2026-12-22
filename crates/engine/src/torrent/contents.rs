//! What is inside a torrent file, and which files of it are ours on the disk.

use super::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TorrentFile {
    /// Below the torrent's own folder, always with `/`, and safe to create.
    pub path: String,
    pub size: u64,
    /// Filler between files; never saved and not worth showing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pad: bool,
}

/// The notes the Internet Archive adds to every torrent. They change later, so
/// they often cannot be completed any more, and nobody misses them.
pub fn is_note(files: &[TorrentFile], i: usize) -> bool {
    let is = |f: &TorrentFile, ends: &[&str]| {
        !f.path.contains('/') && ends.iter().any(|e| f.path.ends_with(e))
    };
    const NOTES: [&str; 6] = [
        "_meta.xml",
        "_files.xml",
        "_meta.sqlite",
        "_reviews.xml",
        "_archive.torrent",
        "__ia_thumb.jpg",
    ];
    files.get(i).is_some_and(|f| is(f, &NOTES)) && files.iter().any(|f| is(f, &NOTES[..1]))
}

/// What is fetched if nobody chooses: everything except fillers and notes.
pub fn usual(files: &[TorrentFile]) -> Vec<usize> {
    let real = || (0..files.len()).filter(|i| !files[*i].pad);
    let some: Vec<_> = real().filter(|i| !is_note(files, *i)).collect();
    if some.is_empty() {
        real().collect()
    } else {
        some
    }
}

/// A torrent file that was read and checked.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    pub(super) hash: String,
    pub(super) name: String,
    /// Just one file, without a folder around it.
    pub(super) single: bool,
    pub(super) files: Arc<Vec<TorrentFile>>,
    pub(super) piece: u64,
    pub(super) trackers: Vec<String>,
    /// For fetching pieces from web servers.
    pub(super) web: Arc<Source>,
}

impl Plan {
    pub(super) fn read(bytes: &[u8]) -> Result<Self> {
        let bad = |e: String| Error::BadTorrent(e);
        let t = torrent_from_bytes(bytes).map_err(|_| bad("the file is damaged".into()))?;
        let single = t.info.data.files.is_none();
        let trackers = t
            .iter_announce()
            .filter_map(|b| std::str::from_utf8(b.as_ref()).ok())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let id = t.info_hash.0;
        let hash = t.info_hash.as_string();
        let sums = t.info.data.pieces.as_ref().to_vec();
        let info = t.info.data.validate().map_err(|e| bad(e.to_string()))?;
        let name = info
            .name()
            .and_then(|n| filename::sanitize(&n))
            .unwrap_or_else(|| hash.clone());
        let mut seen = HashSet::new();
        let (mut files, mut web) = (vec![], vec![]);
        for f in info.iter_file_details() {
            let pad = f.attrs().padding;
            web.push(WebFile {
                path: f.filename.to_vec(),
                size: f.len,
                pad,
            });
            let mut path: Vec<String> = f
                .filename
                .iter_components()
                .map(|c| filename::sanitize(&c).unwrap_or_else(|| "_".into()))
                .collect();
            // Two names can become the same, also because Windows does not
            // tell A from a.
            let last = path.pop().unwrap_or_else(|| "_".into());
            let (stem, ext) = filename::split_ext(&last);
            let dir: String = path.iter().map(|p| format!("{p}/")).collect();
            let mut full = format!("{dir}{last}");
            let mut n = 0;
            while !pad && !seen.insert(full.to_lowercase()) {
                n += 1;
                full = format!("{dir}{stem} ({n}){ext}");
            }
            files.push(TorrentFile {
                path: full,
                size: f.len,
                pad,
            });
        }
        let piece = info.info().piece_length as u64;
        let web = Source {
            hash: id,
            name: info.name().map(|n| n.into_owned()).unwrap_or_default(),
            single,
            files: web,
            piece,
            sums,
            servers: url_list(bytes),
        };
        Ok(Plan {
            hash,
            name,
            single,
            files: Arc::new(files),
            piece,
            trackers,
            web: Arc::new(web),
        })
    }

    /// The chosen files; nothing chosen means the usual ones.
    pub(super) fn chosen(&self, only: &Option<Vec<usize>>) -> BTreeSet<usize> {
        let some: BTreeSet<usize> = only
            .iter()
            .flatten()
            .copied()
            .filter(|i| *i < self.files.len())
            .collect();
        if some.is_empty() {
            return usual(&self.files).into_iter().collect();
        }
        some
    }

    /// The name that says best what is inside.
    pub(super) fn biggest(&self) -> &str {
        let f = self.files.iter().filter(|f| !f.pad).max_by_key(|f| f.size);
        f.map_or(&self.name, |f| f.path.rsplit('/').next().unwrap_or(""))
    }
}

/// The web servers in a torrent file. `librqbit` does not read that part.
pub(super) fn url_list(b: &[u8]) -> Vec<String> {
    /// Where the value that begins at `i` ends.
    fn end(b: &[u8], i: usize, deep: usize) -> Option<usize> {
        match *b.get(i)? {
            b'i' => Some(i + b[i..].iter().position(|c| *c == b'e')? + 1),
            b'l' | b'd' if deep < 64 => {
                let mut i = i + 1;
                while *b.get(i)? != b'e' {
                    i = end(b, i, deep + 1)?;
                }
                Some(i + 1)
            }
            _ => Some(text(b, i)?.1),
        }
    }
    fn text(b: &[u8], i: usize) -> Option<(&[u8], usize)> {
        let colon = i + b.get(i..)?.iter().take(12).position(|c| *c == b':')?;
        let n: usize = std::str::from_utf8(&b[i..colon]).ok()?.parse().ok()?;
        let to = (colon + 1).checked_add(n)?;
        Some((b.get(colon + 1..to)?, to))
    }
    fn find(b: &[u8]) -> Option<Vec<&[u8]>> {
        let mut i = (*b.first()? == b'd').then_some(1)?;
        while *b.get(i)? != b'e' {
            let (key, at) = text(b, i)?;
            i = end(b, at, 0)?;
            if key == b"url-list" {
                if b[at] != b'l' {
                    return Some(vec![text(b, at)?.0]);
                }
                let (mut all, mut at) = (vec![], at + 1);
                while *b.get(at)? != b'e' {
                    let (one, next) = text(b, at)?;
                    all.push(one);
                    at = next;
                }
                return Some(all);
            }
        }
        None
    }
    let all = find(b).unwrap_or_default().into_iter();
    let all = all.filter_map(|u| std::str::from_utf8(u).ok());
    let web = all.filter(|u| u.starts_with("http://") || u.starts_with("https://"));
    web.take(8).map(str::to_string).collect()
}

/// Delete what a torrent has saved in `part`, its file or folder. Only files
/// of the torrent; then the folders that are empty.
pub fn wipe(part: &Path, files: &[TorrentFile]) {
    if part.is_file() {
        let _ = std::fs::remove_file(part);
        return;
    }
    let mut dirs = BTreeSet::new();
    for f in files {
        let Some(rel) = below(&f.path) else { continue };
        let _ = std::fs::remove_file(part.join(&rel));
        let mut up = rel.parent();
        while let Some(d) = up.filter(|d| !d.as_os_str().is_empty()) {
            dirs.insert(d.to_path_buf());
            up = d.parent();
        }
    }
    // A folder sorts before what is in it, so go backwards.
    for d in dirs.iter().rev() {
        let _ = std::fs::remove_dir(part.join(d)); // fails if not empty
    }
    let _ = std::fs::remove_dir(part);
}

/// What has to go when a finished torrent is deleted: its file or folder, or single
/// files if somebody put others into that folder.
pub fn belongings(at: &Path, files: &[TorrentFile]) -> Vec<PathBuf> {
    fn walk(dir: &Path, all: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path(), all),
                _ => all.push(e.path()),
            }
        }
    }
    if !at.is_dir() {
        return vec![at.into()];
    }
    let ours: BTreeSet<_> = files.iter().filter_map(|f| below(&f.path)).collect();
    let ours: BTreeSet<_> = ours.iter().map(|f| at.join(f)).collect();
    let mut here = vec![];
    walk(at, &mut here);
    if here.iter().all(|f| ours.contains(f)) {
        return vec![at.into()];
    }
    here.retain(|f| ours.contains(f));
    here
}

/// More files were wanted, and then not any more: the files in `had` were
/// finished before, so they get their old place back.
pub fn put_back(target: &Path, files: &[TorrentFile], had: &[usize]) {
    let part = storage::part_path(target);
    let new = files.iter().enumerate().filter(|(i, _)| !had.contains(i));
    wipe(&part, &new.map(|(_, f)| f.clone()).collect::<Vec<_>>());
    if part.is_dir() {
        let mut to = target.to_path_buf();
        if to.exists() {
            to = storage::free_name(target.parent().unwrap_or(target), &name_of(target));
        }
        let _ = std::fs::rename(part, to);
    }
}

pub(super) fn below(path: &str) -> Option<PathBuf> {
    let p = PathBuf::from(path);
    let safe = p.components().all(|c| matches!(c, Component::Normal(_)));
    (safe && !path.is_empty()).then_some(p)
}
