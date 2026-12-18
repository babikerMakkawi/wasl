//! The list of downloads and what may happen to each one. No drawing and no
//! networking here, so the rules can be tested on their own.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;
use wasl::{Error, Finished, Job, Progress, storage};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Status {
    Queued,
    Running,
    Paused,
    Finished,
    Problem { code: String, text: String },
}

/// What to do once a running download has really stopped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    Keep,
    Pause,
    Queue,
    Restart,
    Delete,
}

/// Only while the engine works on it.
#[derive(Debug)]
pub struct Live {
    pub stop: CancellationToken,
    pub progress: Progress,
    pub then: Then,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Item {
    pub id: u64,
    pub link: String,
    pub dir: PathBuf,
    /// Known as soon as the server has answered.
    pub path: Option<PathBuf>,
    pub name: String,
    pub size: Option<u64>,
    pub received: u64,
    /// Last known piece map, so a paused download keeps its picture.
    #[serde(default)]
    pub map: String,
    pub status: Status,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub finished_at: Option<u64>,
    /// "Save the page anyway"
    #[serde(default)]
    pub allow_html: bool,
    /// A fresh link the engine has not taken over yet.
    #[serde(default)]
    pub new_link: Option<String>,
    #[serde(skip)]
    pub live: Option<Live>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The engine can continue this file.
fn started(target: &Path) -> bool {
    storage::part_path(target).exists() && storage::journal_path(target).exists()
}

/// A name to show before the server has told the real one.
pub fn name_of(link: &str) -> String {
    let Ok(u) = url::Url::parse(link) else {
        return link.to_string();
    };
    wasl::filename::from_url(&u)
        .or_else(|| u.host_str().map(str::to_string))
        .unwrap_or_else(|| link.to_string())
}

impl Item {
    pub fn job(&self) -> Job {
        match &self.path {
            Some(p) if started(p) => Job::Resume {
                file: p.clone(),
                new_link: self.new_link.clone(),
            },
            _ => Job::Get(self.link.clone()),
        }
    }

    pub fn finished(&self) -> bool {
        self.status == Status::Finished
    }

    /// Stopping it now would throw away what it has.
    pub fn loses_everything(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| l.progress.path.is_some() && !l.progress.can_resume)
    }

    /// Remove the unfinished parts. Never touches a finished file.
    fn wipe(&self) {
        if self.finished() {
            return;
        }
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(storage::part_path(p));
            let _ = std::fs::remove_file(storage::journal_path(p));
        }
    }

    fn reset(&mut self) {
        self.path = None;
        self.size = None;
        self.received = 0;
        self.map.clear();
        self.verified = false;
        self.finished_at = None;
        self.new_link = None;
        self.status = Status::Queued;
    }

    /// Stop the engine; `ended` does the rest. False: it was not running.
    fn stop(&mut self, then: Then) -> bool {
        match &mut self.live {
            Some(l) => {
                l.then = then;
                l.stop.cancel();
                true
            }
            None => false,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Default)]
pub struct List {
    /// Oldest first.
    pub items: Vec<Item>,
    next_id: u64,
}

impl List {
    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// False if the link is already waiting or downloading here.
    pub fn add(&mut self, link: &str, dir: &Path) -> bool {
        if self.has(link) {
            return false;
        }
        self.next_id += 1;
        self.items.push(Item {
            id: self.next_id,
            link: link.to_string(),
            dir: dir.to_path_buf(),
            path: None,
            name: name_of(link),
            size: None,
            received: 0,
            map: String::new(),
            status: Status::Queued,
            verified: false,
            finished_at: None,
            allow_html: false,
            new_link: None,
            live: None,
        });
        true
    }

    /// A finished download does not count: people may want the file again.
    pub fn has(&self, link: &str) -> bool {
        self.items.iter().any(|i| i.link == link && !i.finished())
    }

    /// After a start: what was running runs again, or waits for the person.
    pub fn wake_up(&mut self, go_on: bool) {
        for i in &mut self.items {
            if matches!(i.status, Status::Running | Status::Queued) {
                i.status = if go_on {
                    Status::Queued
                } else {
                    Status::Paused
                };
            }
            self.next_id = self.next_id.max(i.id);
        }
    }

    pub fn running(&self) -> usize {
        self.items.iter().filter(|i| i.live.is_some()).count()
    }
    pub fn waiting(&self) -> usize {
        let w = |i: &&Item| i.status == Status::Queued && i.live.is_none();
        self.items.iter().filter(w).count()
    }

    /// The next one to start, if there is a free place. Marks it as running.
    pub fn start_next(&mut self, places: usize) -> Option<(u64, Job, CancellationToken)> {
        if self.running() >= places {
            return None;
        }
        let i = self
            .items
            .iter_mut()
            .find(|i| i.status == Status::Queued && i.live.is_none())?;
        let job = i.job();
        if matches!(job, Job::Get(_)) {
            i.wipe(); // parts nobody can continue
        }
        let stop = CancellationToken::new();
        i.status = Status::Running;
        i.live = Some(Live {
            stop: stop.clone(),
            progress: Progress::default(),
            then: Then::Keep,
        });
        Some((i.id, job, stop))
    }

    /// True when something changed that must be saved right away.
    pub fn progress(&mut self, id: u64, p: Progress) -> bool {
        let Some(i) = self.get_mut(id) else {
            return false;
        };
        let mut save = false;
        if p.path.is_some() {
            save = i.path != p.path;
            i.path = p.path.clone();
            i.name = p.name.clone();
            i.size = p.size;
            i.received = p.received;
            if !p.map.is_empty() {
                i.map = p.map.clone();
            }
            // Data flows, so the engine has written the new link down itself.
            if p.phase == wasl::Phase::Downloading && i.new_link.take().is_some() {
                save = true;
            }
        }
        if let Some(l) = &mut i.live {
            l.progress = p;
        }
        save
    }

    pub fn ended(&mut self, id: u64, r: Result<Finished, Error>) {
        let Some(at) = self.items.iter().position(|i| i.id == id) else {
            return;
        };
        let i = &mut self.items[at];
        let then = i.live.take().map_or(Then::Keep, |l| l.then);
        match (r, then) {
            (Ok(f), Then::Delete) => {
                // It finished in the same moment; the person said delete.
                let _ = std::fs::remove_file(&f.path);
                self.items.remove(at);
            }
            (Ok(f), _) => {
                i.name = f
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                i.path = Some(f.path);
                i.size = Some(f.size);
                i.received = f.size;
                i.verified = f.verified;
                i.finished_at = Some(now());
                i.new_link = None;
                i.status = Status::Finished;
            }
            (Err(_), Then::Delete) => {
                i.wipe();
                self.items.remove(at);
            }
            (Err(_), Then::Restart) => {
                i.wipe();
                i.reset();
            }
            (Err(_), Then::Queue) => i.status = Status::Queued,
            (Err(Error::Cancelled), Then::Pause) => i.status = Status::Paused,
            // Stopped because the window closes: continue next time.
            (Err(Error::Cancelled), _) => i.status = Status::Queued,
            (Err(e), _) => {
                i.status = Status::Problem {
                    code: e.code().into(),
                    text: e.to_string(),
                }
            }
        }
    }

    /// False if pausing would lose everything.
    pub fn pause(&mut self, id: u64) -> bool {
        let Some(i) = self.get_mut(id) else {
            return true;
        };
        if i.loses_everything() {
            return false;
        }
        if matches!(i.status, Status::Running | Status::Queued) {
            i.stop(Then::Pause);
            i.status = Status::Paused;
        }
        true
    }

    pub fn resume(&mut self, id: u64) {
        if let Some(i) = self.get_mut(id)
            && matches!(i.status, Status::Paused | Status::Problem { .. })
        {
            i.stop(Then::Queue);
            i.status = Status::Queued;
        }
    }

    pub fn resume_with(&mut self, id: u64, link: &str) {
        if let Some(i) = self.get_mut(id) {
            i.link = link.to_string();
            i.new_link = Some(link.to_string());
        }
        self.resume(id);
    }

    pub fn restart(&mut self, id: u64, allow_html: bool) {
        if let Some(i) = self.get_mut(id) {
            i.allow_html |= allow_html;
            if !i.stop(Then::Restart) {
                i.wipe();
                i.reset();
            }
        }
    }

    /// Forget a finished one (the file stays), or cancel and delete the parts.
    pub fn remove(&mut self, id: u64) {
        if let Some(i) = self.get_mut(id)
            && !i.stop(Then::Delete)
        {
            i.wipe();
            self.items.retain(|i| i.id != id);
        }
    }

    pub fn clear_finished(&mut self) {
        self.items.retain(|i| !i.finished());
    }
    pub fn pause_all(&mut self) {
        let ids: Vec<_> = self.items.iter().map(|i| i.id).collect();
        for id in ids {
            self.pause(id);
        }
    }
    pub fn resume_all(&mut self) {
        for i in &mut self.items {
            if i.status == Status::Paused {
                i.stop(Then::Queue);
                i.status = Status::Queued;
            }
        }
    }
    /// The window closes. Everything running stops safely.
    pub fn stop_all(&mut self) {
        for i in &mut self.items {
            if let Some(l) = &i.live {
                l.stop.cancel();
            }
        }
    }

    /// Share done and speed of everything that runs. None: sizes not known.
    pub fn total(&self) -> (Option<f64>, f64) {
        let (mut got, mut size, mut speed, mut known) = (0, 0, 0.0, true);
        for i in self.items.iter().filter(|i| i.live.is_some()) {
            speed += i.live.as_ref().map_or(0.0, |l| l.progress.speed);
            got += i.received;
            match i.size {
                Some(s) => size += s,
                None => known = false,
            }
        }
        let share = (known && size > 0).then(|| got as f64 / size as f64);
        (share, speed)
    }
}

/// Every web link in a text, for example one per line.
pub fn links_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in text.split_whitespace().take(5000) {
        if let Some(l) = as_link(w)
            && !out.contains(&l)
        {
            out.push(l);
        }
    }
    out
}

/// A text that is nothing but links, like one copied from an address bar.
pub fn only_links(text: &str) -> Vec<String> {
    let l = links_in(text);
    if l.len() == text.split_whitespace().count() {
        l
    } else {
        vec![]
    }
}

fn as_link(w: &str) -> Option<String> {
    let u = url::Url::parse(w).ok()?;
    (matches!(u.scheme(), "http" | "https") && u.host_str().is_some()).then(|| w.to_string())
}

/// What somebody typed in the box; "example.com/a.zip" is fine too.
pub fn typed_links(text: &str) -> Vec<String> {
    let l = links_in(text);
    let t = text.trim();
    let word = !t.contains(char::is_whitespace) && t.contains('.') && !t.contains(':');
    if !l.is_empty() || !word {
        return l;
    }
    as_link(&format!("https://{t}")).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(p: &Path) -> Result<Finished, Error> {
        Ok(Finished {
            path: p.into(),
            size: 5,
            fetched: 5,
            verified: true,
        })
    }
    fn moving(p: &Path, can_resume: bool) -> Progress {
        Progress {
            phase: wasl::Phase::Downloading,
            name: "a.zip".into(),
            path: Some(p.into()),
            size: Some(10),
            received: 5,
            can_resume,
            speed: 2.0,
            ..Default::default()
        }
    }
    fn parts(p: &Path) {
        std::fs::write(storage::part_path(p), "x").unwrap();
        std::fs::write(storage::journal_path(p), "x").unwrap();
    }

    #[test]
    fn finds_links() {
        let t = "https://a.com/1.zip\r\nhttp://b.com/2?x=http://c.com ftp://no https://a.com/1.zip word";
        assert_eq!(
            links_in(t),
            ["https://a.com/1.zip", "http://b.com/2?x=http://c.com"]
        );
        assert!(only_links(t).is_empty());
        assert_eq!(only_links(" https://a.com/1 \n").len(), 1);
        assert_eq!(typed_links("a.com/x.zip"), ["https://a.com/x.zip"]);
        for bad in ["hello", "hello world.", "", "file:///c:/x.y", "c:\\x.zip"] {
            assert!(typed_links(bad).is_empty(), "{bad}");
        }
        assert_eq!(
            name_of("https://a.com/d/%D9%85%D9%84%D9%81.zip?k=1"),
            "ملف.zip"
        );
        assert_eq!(name_of("https://a.com/"), "a.com");
    }

    #[test]
    fn places_are_respected_and_refilled() {
        let d = tempfile::tempdir().unwrap();
        let mut l = List::default();
        for i in 0..4 {
            assert!(l.add(&format!("https://a.com/{i}"), d.path()));
        }
        assert!(!l.add("https://a.com/0", d.path()));
        let (a, ..) = l.start_next(2).unwrap();
        let (b, ..) = l.start_next(2).unwrap();
        assert!(l.start_next(2).is_none());
        assert_eq!((l.running(), l.waiting()), (2, 2));
        l.ended(a, done(&d.path().join("0")));
        assert!(l.get(a).unwrap().finished());
        assert!(l.start_next(2).is_some());
        l.ended(b, Err(Error::NotFound));
        let s = &l.get(b).unwrap().status;
        assert!(matches!(s, Status::Problem { code, .. } if code == "not_found"));
        // A finished link may be added again.
        assert!(l.add("https://a.com/0", d.path()));
    }

    #[test]
    fn pause_then_resume_before_it_has_stopped() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.zip");
        let mut l = List::default();
        l.add("https://a.com/a.zip", d.path());
        let (id, _, stop) = l.start_next(1).unwrap();
        assert!(l.progress(id, moving(&p, true)), "a new path is saved");
        assert!(!l.progress(id, moving(&p, true)));
        parts(&p);
        assert!(l.pause(id) && stop.is_cancelled());
        l.resume(id);
        assert!(l.start_next(9).is_none(), "still stopping");
        l.ended(id, Err(Error::Cancelled));
        let (_, job, _) = l.start_next(1).unwrap();
        assert!(matches!(job, Job::Resume { file, new_link: None } if file == p));
    }

    #[test]
    fn a_new_link_is_used_until_data_flows() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.zip");
        let mut l = List::default();
        l.add("https://a.com/a.zip", d.path());
        let (id, ..) = l.start_next(1).unwrap();
        l.progress(id, moving(&p, true));
        parts(&p);
        l.ended(id, Err(Error::LinkExpired));
        let new = "https://b.com/new";
        l.resume_with(id, new);
        for _ in 0..2 {
            let (_, job, _) = l.start_next(1).unwrap();
            assert!(matches!(job, Job::Resume { new_link: Some(n), .. } if n == new));
            l.ended(id, Err(Error::Unreachable("x".into())));
            l.resume(id);
        }
        l.start_next(1).unwrap();
        l.progress(id, moving(&p, true));
        assert_eq!(l.get(id).unwrap().new_link, None);
    }

    #[test]
    fn delete_and_restart_remove_only_the_parts() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.zip");
        let mut l = List::default();
        l.add("https://a.com/a.zip", d.path());
        let (id, ..) = l.start_next(1).unwrap();
        l.progress(id, moving(&p, true));
        parts(&p);
        l.restart(id, false);
        assert!(storage::part_path(&p).exists(), "the engine still writes");
        l.ended(id, Err(Error::Cancelled));
        assert!(!storage::part_path(&p).exists() && !storage::journal_path(&p).exists());
        assert_eq!(l.get(id).unwrap().path, None);

        l.start_next(1).unwrap();
        l.progress(id, moving(&p, true));
        parts(&p);
        l.remove(id);
        l.ended(id, Err(Error::Cancelled));
        assert!(l.items.is_empty());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);

        // A finished file stays, and so do the parts of another download
        // that uses the same name.
        l.add("https://a.com/a.zip", d.path());
        let (id, ..) = l.start_next(1).unwrap();
        std::fs::write(&p, "12345").unwrap();
        l.ended(id, done(&p));
        parts(&p);
        l.remove(id);
        assert!(l.items.is_empty() && p.exists() && storage::part_path(&p).exists());
    }

    #[test]
    fn a_download_that_cannot_resume_is_not_paused_by_accident() {
        let d = tempfile::tempdir().unwrap();
        let mut l = List::default();
        l.add("https://a.com/a.zip", d.path());
        let (id, _, stop) = l.start_next(1).unwrap();
        l.progress(id, moving(&d.path().join("a.zip"), false));
        assert!(!l.pause(id));
        l.pause_all();
        assert!(!stop.is_cancelled());
        assert_eq!(l.get(id).unwrap().status, Status::Running);
    }

    #[test]
    fn closing_and_opening_again() {
        let d = tempfile::tempdir().unwrap();
        let mut l = List::default();
        l.add("https://a.com/a", d.path());
        l.add("https://a.com/b", d.path());
        let (id, ..) = l.start_next(1).unwrap();
        l.stop_all();
        l.ended(id, Err(Error::Cancelled));
        let text = serde_json::to_string(&l).unwrap();
        let mut l: List = serde_json::from_str(&text).unwrap();
        l.wake_up(true);
        assert_eq!(l.waiting(), 2);
        l.wake_up(false);
        assert_eq!(l.waiting(), 0);
        assert_eq!(l.items[0].status, Status::Paused);
        l.add("https://a.com/c", d.path());
        assert_eq!(l.items[2].id, 3);
    }
}
