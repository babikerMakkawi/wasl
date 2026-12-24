//! What Thrust remembers between two runs: the settings and the list.

use crate::i18n::Lang;
use crate::list::{List, Past};
use crate::ui::look::Looks;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

/// When to ask before a download.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum AskFirst {
    Never,
    /// Downloads that browsers and other programs hand over.
    #[default]
    Outside,
    Always,
}

/// What closing the main window means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum OnClose {
    /// Nobody has said it yet.
    #[default]
    Ask,
    /// Only our icon beside the clock is left, and downloads go on.
    Tray,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dir: PathBuf,
    /// Downloads at the same time.
    pub at_once: usize,
    /// Connections per download. None: the engine decides.
    pub connections: Option<usize>,
    /// MB per second for everything together.
    pub limit: Option<u64>,
    pub looks: Looks,
    pub lang: Lang,
    pub resume_on_start: bool,
    pub watch_clipboard: bool,
    /// Into folders by kind: Video, Music, Documents...
    pub sort: bool,
    pub keep_awake: bool,
    /// The queue runs only in these hours.
    pub hours: Option<crate::system::Hours>,
    /// What happens with a torrent after it is finished.
    pub share: crate::list::Share,
    /// KB per second for giving to others.
    pub upload: Option<u64>,
    /// Let others connect to us, through the router.
    pub open_port: bool,
    pub search: crate::pages::search::Sources,
    /// Of the player, 0 to 100.
    pub volume: u8,
    /// Where the film was in its own window.
    pub float: crate::player::float::Place,
    pub subs: crate::player::caption::Wishes,
    /// Where somebody stopped in films that are no downloads, the newest last.
    pub stopped: Vec<(PathBuf, u32)>,
    pub ask: AskFirst,
    pub on_close: OnClose,
    /// Streamed films: not higher than this many lines. None: the best.
    pub quality: Option<u32>,
    /// Show the small window for downloads from outside, and its lower half.
    pub small: bool,
    pub details: bool,
    /// Folders of their own for some kinds, by the names in `list::FOLDERS`.
    pub homes: std::collections::BTreeMap<String, PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        let arabic = sys_locale::get_locale().is_some_and(|l| l.starts_with("ar"));
        Settings {
            dir: dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| ".".into()),
            at_once: 3,
            connections: None,
            limit: None,
            looks: Looks::default(),
            lang: if arabic { Lang::Ar } else { Lang::En },
            resume_on_start: true,
            watch_clipboard: true,
            sort: false,
            keep_awake: true,
            hours: None,
            share: Default::default(),
            upload: None,
            open_port: false,
            search: Default::default(),
            volume: 80,
            float: Default::default(),
            subs: Default::default(),
            stopped: vec![],
            ask: AskFirst::default(),
            on_close: OnClose::default(),
            quality: None,
            small: true,
            details: true,
            homes: Default::default(),
        }
    }
}

/// 2: downloads that belong together are in groups.
const VERSION: u32 = 2;

#[derive(Serialize)]
struct Out<'a> {
    version: u32,
    settings: &'a Settings,
    list: &'a List,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct In {
    version: u32,
    settings: Settings,
    list: List,
}

/// `%APPDATA%\Thrust`. THRUST_HOME puts it somewhere else, for tests.
pub fn home() -> PathBuf {
    if let Some(h) = std::env::var_os("THRUST_HOME") {
        return h.into();
    }
    match dirs::config_dir() {
        Some(d) => from_old_name(&d),
        None => "Thrust".into(),
    }
}

/// Until December 2026 this program was called Wasl. Its folder comes along, once.
fn from_old_name(base: &Path) -> PathBuf {
    let (old, new) = (base.join("Wasl"), base.join("Thrust"));
    let wanted = !new.exists() && state(&old).exists();
    // It fails while the old program is open, and then the list stays where it is.
    if wanted && std::fs::rename(&old, &new).is_err() {
        return old;
    }
    new
}

fn state(home: &Path) -> PathBuf {
    home.join("state.json")
}

/// An unreadable file is kept aside, never overwritten.
pub fn load(home: &Path) -> (Settings, List) {
    let path = state(home);
    let Ok(text) = std::fs::read(&path) else {
        return Default::default();
    };
    match serde_json::from_slice::<In>(&text) {
        Ok(mut s) => {
            s.settings.looks = s.settings.looks.sane();
            if s.version < VERSION {
                s.list.find_old_groups();
            }
            (s.settings, s.list)
        }
        Err(_) => {
            let _ = std::fs::rename(&path, home.join("state.unreadable.json"));
            Default::default()
        }
    }
}

/// Complete or not at all: a crash here leaves the old file.
pub fn save(home: &Path, settings: &Settings, list: &List) -> std::io::Result<()> {
    let out = Out {
        version: VERSION,
        settings,
        list,
    };
    write(home, "state.json", &serde_json::to_vec_pretty(&out)?)
}

fn write(home: &Path, name: &str, data: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(home)?;
    let tmp = home.join(format!("{name}.new"));
    let mut f = File::create(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(tmp, home.join(name))
}

/// The history has a file of its own: it grows, and changes rarely.
const LONGEST_HISTORY: usize = 5000;

pub fn load_history(home: &Path) -> Vec<Past> {
    std::fs::read(home.join("history.json"))
        .ok()
        .and_then(|t| serde_json::from_slice(&t).ok())
        .unwrap_or_default()
}

/// Oldest first; the oldest go when it gets too long.
pub fn save_history(home: &Path, all: &mut Vec<Past>) -> std::io::Result<()> {
    let extra = all.len().saturating_sub(LONGEST_HISTORY);
    all.drain(..extra);
    write(home, "history.json", &serde_json::to_vec(all)?)
}

/// Only one window may use the list. A second start gets None and should ask
/// the first one to come forward. Keep the file: closing it ends the lock.
pub fn only_one(home: &Path) -> std::io::Result<Option<File>> {
    std::fs::create_dir_all(home)?;
    let f = File::create(home.join("lock"))?;
    match f.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        _ => Ok(Some(f)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads() {
        let d = tempfile::tempdir().unwrap();
        let (mut s, mut l) = load(d.path());
        assert_eq!(s.at_once, 3);
        s.limit = Some(5);
        l.add("https://a.com/ملف.zip", d.path());
        save(d.path(), &s, &l).unwrap();
        save(d.path(), &s, &l).unwrap();
        let (s2, l2) = load(d.path());
        assert!(s2 == s && l2.items[0].link == l.items[0].link);
    }

    #[test]
    fn the_history_has_its_own_file_and_an_end() {
        let d = tempfile::tempdir().unwrap();
        assert!(load_history(d.path()).is_empty());
        let one = |at| Past {
            name: "a".into(),
            size: 1,
            link: "https://a.com/a".into(),
            path: "a".into(),
            at,
        };
        let mut all: Vec<Past> = (0..LONGEST_HISTORY as u64 + 3).map(one).collect();
        save_history(d.path(), &mut all).unwrap();
        let back = load_history(d.path());
        assert_eq!((back.len(), back[0].at), (LONGEST_HISTORY, 3));
    }

    #[test]
    fn a_damaged_file_is_kept_and_old_files_still_work() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(state(d.path()), "{ half").unwrap();
        assert!(load(d.path()).1.items.is_empty());
        assert!(d.path().join("state.unreadable.json").exists());
        std::fs::write(state(d.path()), r#"{"settings":{"at_once":5}}"#).unwrap();
        let s = load(d.path()).0;
        assert!(s.at_once == 5 && s.resume_on_start);
    }

    #[test]
    fn the_folder_of_the_old_name_comes_along_once() {
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (d.path().join("Wasl"), d.path().join("Thrust"));
        assert_eq!(from_old_name(d.path()), new);
        assert!(!new.exists());
        std::fs::create_dir(&old).unwrap();
        std::fs::write(state(&old), "{}").unwrap();
        assert_eq!(from_old_name(d.path()), new);
        assert!(state(&new).exists() && !old.exists());
        // A second one never replaces what is there.
        std::fs::create_dir(&old).unwrap();
        std::fs::write(state(&old), "other").unwrap();
        assert_eq!(from_old_name(d.path()), new);
        assert_eq!(std::fs::read(state(&new)).unwrap(), b"{}");
    }

    #[test]
    fn only_one_window_at_a_time() {
        let d = tempfile::tempdir().unwrap();
        let first = only_one(d.path()).unwrap();
        assert!(first.is_some());
        assert!(only_one(d.path()).unwrap().is_none());
        drop(first);
        assert!(only_one(d.path()).unwrap().is_some());
    }
}
