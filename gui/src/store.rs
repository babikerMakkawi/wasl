//! What Wasl remembers between two runs: the settings and the list.

use crate::i18n::Lang;
use crate::list::List;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Look {
    #[default]
    System,
    Light,
    Dark,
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
    pub look: Look,
    pub lang: Lang,
    pub resume_on_start: bool,
    pub watch_clipboard: bool,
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
            look: Look::System,
            lang: if arabic { Lang::Ar } else { Lang::En },
            resume_on_start: true,
            watch_clipboard: true,
        }
    }
}

#[derive(Serialize)]
struct Out<'a> {
    version: u32,
    settings: &'a Settings,
    list: &'a List,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct In {
    settings: Settings,
    list: List,
}

/// `%APPDATA%\Wasl`. WASL_HOME puts it somewhere else, for tests.
pub fn home() -> PathBuf {
    std::env::var_os("WASL_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::config_dir().map(|d| d.join("Wasl")))
        .unwrap_or_else(|| "Wasl".into())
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
        Ok(s) => (s.settings, s.list),
        Err(_) => {
            let _ = std::fs::rename(&path, home.join("state.unreadable.json"));
            Default::default()
        }
    }
}

/// Complete or not at all: a crash here leaves the old file.
pub fn save(home: &Path, settings: &Settings, list: &List) -> std::io::Result<()> {
    std::fs::create_dir_all(home)?;
    let tmp = home.join("state.json.new");
    let mut f = File::create(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(&Out {
        version: 1,
        settings,
        list,
    })?)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(tmp, state(home))
}

fn wake_file(home: &Path) -> PathBuf {
    home.join("show")
}

/// Only one window may use the list. A second start asks the first one to come
/// forward and gets None. Keep the file: closing it ends the lock.
pub fn only_one(home: &Path) -> std::io::Result<Option<File>> {
    std::fs::create_dir_all(home)?;
    let f = File::create(home.join("lock"))?;
    match f.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => {
            let _ = File::create(wake_file(home));
            Ok(None)
        }
        _ => Ok(Some(f)),
    }
}

/// True once after another start asked for this window.
pub fn was_called(home: &Path) -> bool {
    std::fs::remove_file(wake_file(home)).is_ok()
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
    fn the_second_window_calls_the_first() {
        let d = tempfile::tempdir().unwrap();
        let first = only_one(d.path()).unwrap();
        assert!(first.is_some() && !was_called(d.path()));
        assert!(only_one(d.path()).unwrap().is_none());
        assert!(was_called(d.path()) && !was_called(d.path()));
        drop(first);
        assert!(only_one(d.path()).unwrap().is_some());
    }
}
