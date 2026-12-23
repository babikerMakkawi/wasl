//! Films that the browser keeps while they play, see `thrust::film::kept`. Their pieces do
//! not go through the window: the browser's messenger, this same program, writes
//! them into a folder of Thrust, and only the finished film is an offer.

use crate::system::bridge::Answer;
use base64::Engine as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use thrust::film::kept::{Kept, is_plain};
use thrust::storage::check_space;

/// The disk of somebody's computer is never filled up to the last byte.
const SPARE: u64 = 1 << 30;
/// What nobody came back for.
const OLD: Duration = Duration::from_secs(24 * 3600);

/// So long after the last piece it is not over yet.
const PAUSE: Duration = Duration::from_secs(180);

pub fn folder(home: &Path, id: &str) -> Option<PathBuf> {
    is_plain(id).then(|| home.join("kept").join(id))
}

/// One more piece, behind the others of this name.
pub fn put(home: &Path, id: &str, part: &str, data: &str) -> Answer {
    let Some(dir) = folder(home, id).filter(|_| is_plain(part)) else {
        return Answer::refused("unclear");
    };
    let Ok(b) = base64::engine::general_purpose::STANDARD.decode(data) else {
        return Answer::refused("unclear");
    };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let mut f = std::fs::OpenOptions::new();
        f.append(true)
            .create(true)
            .open(dir.join(part))?
            .write_all(&b)
    };
    if write().is_err() || check_space(&dir, SPARE).is_err() {
        return Answer::refused("disk_full");
    }
    Answer::ok()
}

/// Is the whole film here?
pub fn check(home: &Path, mut k: Kept, seconds: f64) -> Answer {
    let Some(dir) = folder(home, &k.id) else {
        return Answer::refused("unclear");
    };
    k.folder = dir;
    match thrust::film::kept::missing(&k, seconds) {
        Ok(None) => Answer::ok(),
        Ok(Some(at)) => Answer::Missing { at },
        Err(e) => Answer::refused(e.code()),
    }
}

pub fn forget(home: &Path, id: &str) -> Answer {
    if let Some(dir) = folder(home, id) {
        let _ = std::fs::remove_dir_all(dir);
    }
    Answer::ok()
}

/// Does a browser keep a film right now, or did it a moment ago? Between two videos of a
/// playlist there is a pause, with an advertisement perhaps.
pub fn busy(home: &Path) -> bool {
    let kept = home.join("kept");
    let young = |p: &Path| {
        let at = std::fs::metadata(p).and_then(|m| m.modified());
        // A time that is still to come: the clock was changed. Then it is young, too.
        at.is_ok_and(|t| t.elapsed().map_or(true, |d| d < PAUSE))
    };
    let inside = |p: &Path| {
        let all = std::fs::read_dir(p).into_iter().flatten().flatten();
        all.map(|e| e.path()).collect::<Vec<_>>()
    };
    young(&kept) || (inside(&kept).iter()).any(|d| young(d) || inside(d).iter().any(|f| young(f)))
}

/// At the start: what was left behind, and is not in the list.
pub fn tidy(home: &Path, used: &[&Path]) {
    let Ok(all) = std::fs::read_dir(home.join("kept")) else {
        return;
    };
    for e in all.flatten() {
        let old = e.metadata().and_then(|m| m.modified());
        let old = old.is_ok_and(|t| t.elapsed().is_ok_and(|d| d > OLD));
        let path = e.path();
        if old && !used.contains(&path.as_path()) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_go_into_their_folder_and_nowhere_else() {
        let d = tempfile::tempdir().unwrap();
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        assert_eq!(put(d.path(), "one", "v-1-0", &b64(b"ab")), Answer::ok());
        assert_eq!(put(d.path(), "one", "v-1-0", &b64(b"cd")), Answer::ok());
        let dir = folder(d.path(), "one").unwrap();
        assert_eq!(std::fs::read(dir.join("v-1-0")).unwrap(), b"abcd");
        for (id, part) in [("../x", "v"), ("one", "../v"), ("", "v"), ("one", "C:v")] {
            assert_eq!(put(d.path(), id, part, "AA=="), Answer::refused("unclear"));
        }
        assert_eq!(put(d.path(), "one", "v", "%%"), Answer::refused("unclear"));
        // Young ones stay, and so do those that the list needs.
        tidy(d.path(), &[]);
        assert!(dir.exists());
        forget(d.path(), "..");
        assert!(dir.exists());
        forget(d.path(), "one");
        assert!(!dir.exists());
    }

    #[test]
    fn it_knows_whether_a_browser_is_at_work() {
        let d = tempfile::tempdir().unwrap();
        assert!(!busy(d.path()));
        put(d.path(), "one", "v", "AAAA");
        assert!(busy(d.path()));
        let old = std::time::SystemTime::now() - PAUSE * 2;
        let dir = folder(d.path(), "one").unwrap();
        let age = |p: &Path| {
            use std::fs::{FileTimes, OpenOptions};
            let mut o = OpenOptions::new();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                o.write(true).custom_flags(0x0200_0000); // folders, too
            }
            let f = o.read(true).open(p).unwrap();
            f.set_times(FileTimes::new().set_modified(old)).unwrap();
        };
        for p in [&dir.join("v"), &dir, &d.path().join("kept")] {
            assert!(busy(d.path()));
            age(p);
        }
        assert!(!busy(d.path()));
        put(d.path(), "one", "v", "AAAA"); // more of the same piece
        assert!(busy(d.path()));
    }

    #[test]
    fn whole_or_not() {
        let d = tempfile::tempdir().unwrap();
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let picture = include_bytes!("../../../engine/tests/media/only-picture.mp4");
        let sound = include_bytes!("../../../engine/tests/media/only-sound.mp4");
        put(d.path(), "f", "v", &b64(&picture[..4000]));
        put(d.path(), "f", "a", &b64(sound));
        let k = Kept {
            id: "f".into(),
            picture: vec!["v".into()],
            sound: vec!["a".into()],
            ..Default::default()
        };
        let Answer::Missing { at } = check(d.path(), k.clone(), 3.3) else {
            panic!("a hole was not seen");
        };
        assert!((1.5..2.2).contains(&at), "{at}");
        put(d.path(), "f", "v", &b64(&picture[4000..]));
        assert_eq!(check(d.path(), k.clone(), 3.3), Answer::ok());
        let none = Kept {
            id: "g".into(),
            ..k
        };
        assert!(matches!(check(d.path(), none, 3.3), Answer::Refused { .. }));
    }
}
