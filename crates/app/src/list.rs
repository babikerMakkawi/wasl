//! The list of downloads and what may happen to each one. No drawing and no
//! networking here, so the rules can be tested on their own.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use thrust::{
    Error, Finished, Job, Phase, Progress, ShareJob, TorrentFile, TorrentJob, storage, torrent,
};
use tokio_util::sync::CancellationToken;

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
    /// It goes on somewhere else, see `wish`.
    Move,
    Restart,
    Delete,
}

/// How long a finished torrent is given to others.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub enum Share {
    #[default]
    Never,
    /// Until as much was given as was taken.
    Same,
    Always,
}

/// What a torrent needs beside the rest.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Swarm {
    /// Says which torrent it is, whatever the link looks like.
    pub hash: String,
    pub files: Vec<TorrentFile>,
    /// The chosen files. None: all.
    pub only: Option<Vec<usize>>,
    /// Bytes given to others.
    pub given: u64,
    /// It was finished with these files, and then more were chosen.
    pub had: Vec<usize>,
    /// What the person said about sharing this one. None: as in the settings.
    pub share: Option<bool>,
    /// How much of each file is here.
    #[serde(skip)]
    pub done: Arc<Vec<u64>>,
    /// `given` when this session began.
    #[serde(skip)]
    before: u64,
}

impl Swarm {
    pub fn wants(&self, file: usize) -> bool {
        self.only.as_ref().is_none_or(|o| o.contains(&file))
    }
    /// The files worth showing, with their numbers.
    pub fn shown(&self) -> impl Iterator<Item = (usize, &TorrentFile)> {
        self.files.iter().enumerate().filter(|(_, f)| !f.pad)
    }
    pub fn chosen(&self) -> Vec<usize> {
        let all = self.shown().map(|(i, _)| i);
        all.filter(|i| self.wants(*i)).collect()
    }
    fn size(&self) -> u64 {
        self.chosen().iter().map(|i| self.files[*i].size).sum()
    }
}

/// Whether a finished file is still where it was put. Nobody watches the disk for that: it is
/// looked at when the window comes forward.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Found {
    #[default]
    Here,
    /// Somebody has deleted, moved or renamed it.
    Gone,
    /// Its whole drive is not there, so nobody knows.
    Away,
}

/// Can take long, for a drive in the network: never ask on the thread of the window.
pub fn find(p: &Path) -> Found {
    match p.try_exists() {
        Ok(true) => Found::Here,
        _ if drive_of(p).is_some_and(|d| !d.exists()) => Found::Away,
        Ok(false) => Found::Gone,
        // It may not be looked at. That does not mean that it is gone.
        Err(_) => Found::Here,
    }
}

/// What has to be plugged in or connected: `E:\`, "/media/me/stick", "/Volumes/stick".
fn drive_of(p: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        return p.ancestors().last().map(Into::into);
    }
    let deep = [
        ("/run/media", 2),
        ("/media", 2),
        ("/Volumes", 1),
        ("/mnt", 1),
    ];
    let (base, n) = deep.into_iter().find(|(b, _)| p.starts_with(b))?;
    let parts = p.strip_prefix(base).ok()?.components().take(n);
    Some(parts.fold(base.into(), |d: PathBuf, c| d.join(c)))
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
    /// The fingerprint the person gave, to be compared with the file.
    #[serde(default)]
    pub sha256: Option<String>,
    /// Where watching stopped, in seconds, for each file.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub watched: std::collections::BTreeMap<usize, u32>,
    /// Cookies and such from the browser. In memory only, never saved.
    #[serde(skip)]
    pub session: thrust::web::net::Session,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent: Option<Swarm>,
    /// Finished, and given to others right now.
    #[serde(skip)]
    pub sharing: Option<Live>,
    /// The person wants it now: before the queue and outside its hours.
    #[serde(skip)]
    pub urgent: bool,
    /// Not before this time, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    /// KB per second, for this one alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// What the browser calls it. Links of films seldom say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What a page knew about a film without a link. `link` is then the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film: Option<thrust::film::parts::Given>,
    /// A streamed film: it comes in pieces, and can be seen when it is whole.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stream: bool,
    /// Streamed films: not higher than this. None: the best.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<u32>,
    /// The person chose this very folder: no sorting by kind.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact: bool,
    /// Where it should be instead of `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wish: Option<PathBuf>,
    /// On its way there. True: delete it afterwards.
    #[serde(skip)]
    pub moving: Option<bool>,
    /// It already loads, but the person has not said yes yet.
    #[serde(skip)]
    pub asking: bool,
    /// What it came together with, see `group.rs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u64>,
    #[serde(skip)]
    pub live: Option<Live>,
    /// Of a finished one, as it was when somebody last looked.
    #[serde(skip)]
    pub found: Found,
}

/// A download that was finished at some time. Stays when the list is cleared.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Past {
    pub name: String,
    pub size: u64,
    pub link: String,
    pub path: PathBuf,
    pub at: u64,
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
    if let Ok(m) = torrent::Magnet::parse(link) {
        return m.name.unwrap_or(m.hash);
    }
    thrust::filename::from_url(&u)
        .or_else(|| u.host_str().map(str::to_string))
        .unwrap_or_else(|| link.to_string())
}

impl Item {
    pub fn job(&self) -> Job {
        if let Some(s) = &self.torrent {
            return Job::Torrent(TorrentJob {
                link: self.link.clone(),
                target: self.path.clone(),
                only: s.only.clone(),
                more: !s.had.is_empty(),
            });
        }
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

    /// Finished, but its file is not there, or not now.
    pub fn missing(&self) -> bool {
        self.finished() && self.moving.is_none() && self.found != Found::Here
    }

    /// A film without a link of its own, see `parts::Given`. What its page knew was only
    /// good for the first time.
    pub fn only_from_its_page(&self) -> bool {
        self.finished() && self.film.is_none() && self.link.contains("#film-")
    }

    pub fn is_gone(&self) -> bool {
        self.missing() && self.found == Found::Gone
    }

    /// The name that tells what kind of file it is: for a torrent with a
    /// folder, its biggest file.
    pub fn face(&self) -> &str {
        let files = self.torrent.iter().flat_map(|s| {
            let all = s.shown().filter(|(i, _)| s.wants(*i));
            all.map(|(_, f)| f)
        });
        let best = files.max_by_key(|f| f.size);
        best.map_or(&self.name, |f| &f.path)
    }

    /// Should it be shared now, and how much more should be given?
    fn to_share(&self, how: Share) -> Option<Option<u64>> {
        let s = self.torrent.as_ref().filter(|_| self.finished())?;
        match (s.share, how) {
            (Some(false), _) | (None, Share::Never) => None,
            (Some(true), _) | (None, Share::Always) => Some(None),
            (None, Share::Same) => {
                let left = self.received.saturating_sub(s.given);
                (left > 0).then_some(Some(left))
            }
        }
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
        if let (Some(p), Some(s)) = (&self.path, &self.torrent) {
            if s.had.is_empty() {
                torrent::wipe(&storage::part_path(p), &s.files);
            } else {
                torrent::put_back(p, &s.files, &s.had);
            }
        } else if let Some(p) = &self.path {
            storage::wipe_part(p);
        }
    }

    fn reset(&mut self) {
        self.found = Found::Here;
        self.path = None;
        self.size = None;
        self.received = 0;
        self.map.clear();
        self.verified = false;
        self.finished_at = None;
        self.new_link = None;
        self.wish = None;
        if let Some(s) = &mut self.torrent {
            s.had.clear();
            s.done = Arc::default();
        }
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
    #[serde(default)]
    pub groups: Vec<crate::group::Group>,
    pub(crate) next_id: u64,
    /// Finished just now, waiting to go into the history.
    #[serde(skip)]
    pub fresh: Vec<Past>,
    /// Torrents that are gone; the engine should forget them too.
    #[serde(skip)]
    pub gone: Vec<String>,
}

impl List {
    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// None if the link is already waiting or downloading here.
    pub fn add(&mut self, link: &str, dir: &Path) -> Option<u64> {
        if self.has(link) {
            return None;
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
            sha256: None,
            watched: Default::default(),
            session: Default::default(),
            torrent: torrent::hash_of(link).map(|hash| Swarm {
                hash,
                ..Default::default()
            }),
            sharing: None,
            urgent: false,
            at: None,
            limit: None,
            title: None,
            film: None,
            stream: false,
            quality: None,
            exact: false,
            wish: None,
            moving: None,
            asking: false,
            group: None,
            found: Found::Here,
            live: None,
        });
        Some(self.next_id)
    }

    /// The unfinished download of this link.
    pub fn with_link(&self, link: &str) -> Option<&Item> {
        let hash = torrent::hash_of(link);
        let same = |i: &Item| match (&i.torrent, &hash) {
            (Some(s), Some(h)) => s.hash == *h,
            _ => i.link == link,
        };
        self.items.iter().find(|i| same(i) && !i.finished())
    }

    /// A finished download does not count: people may want the file again.
    pub fn has(&self, link: &str) -> bool {
        self.with_link(link).is_some()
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
        let groups = self.groups.iter().map(|g| g.id);
        self.next_id = groups.fold(self.next_id, u64::max);
    }

    pub fn running(&self) -> usize {
        self.items.iter().filter(|i| i.live.is_some()).count()
    }
    pub fn waiting(&self) -> usize {
        let w = |i: &&Item| i.status == Status::Queued && i.live.is_none();
        self.items.iter().filter(w).count()
    }

    /// The next one to start, if there is a free place. Marks it as running.
    /// An urgent one needs no place and does not care about the hours.
    pub fn start_next(
        &mut self,
        places: usize,
        open: bool,
    ) -> Option<(u64, Job, CancellationToken)> {
        // A torrent nobody has right now must not keep the others waiting.
        let alone = |l: &Live| l.progress.phase == Phase::Searching;
        let busy = self.items.iter().filter_map(|i| i.live.as_ref());
        let free = open && busy.filter(|l| !alone(l)).count() < places;
        let free_now = |i: &Item| i.live.is_none() && i.sharing.is_none();
        // Nothing of it here yet: it moves when it has begun.
        let settled = |i: &Item| (i.wish.is_none() || i.path.is_none()) && i.moving.is_none();
        let time = now();
        let due = |i: &Item| i.urgent || i.at.is_none_or(|at| at <= time);
        let waits = |i: &Item| i.status == Status::Queued && free_now(i) && settled(i) && due(i);
        let at = self
            .items
            .iter()
            .position(|i| waits(i) && i.urgent)
            .or_else(|| self.items.iter().position(waits).filter(|_| free))?;
        let i = &mut self.items[at];
        let job = i.job();
        if matches!(job, Job::Get(_)) {
            i.wipe(); // parts nobody can continue
        }
        if let Some(s) = &mut i.torrent {
            s.before = s.given;
        }
        let stop = CancellationToken::new();
        i.at = None;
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
            i.stream = p.stream;
            if !p.map.is_empty() {
                i.map = p.map.clone();
            }
            if let Some(s) = &mut i.torrent {
                if s.files.is_empty() && !p.files.is_empty() {
                    s.files = p.files.to_vec();
                    save = true;
                    // The engine leaves out notes nobody needs; show it.
                    let usual = torrent::usual(&s.files);
                    if s.only.is_none() && usual.len() < s.shown().count() {
                        s.only = Some(usual);
                    }
                }
                s.done = p.files_done.clone();
                s.given = s.before + p.uploaded;
            }
            // Data flows, so the engine has written the new link down itself.
            if p.phase == thrust::Phase::Downloading && i.new_link.take().is_some() {
                save = true;
            }
        }
        if let Some(l) = &mut i.live {
            l.progress = p;
        }
        // Its place was chosen before it had one.
        if i.path.is_some() && i.wish.is_some() {
            let goes_on = |l: &Live| l.then == Then::Keep && l.progress.can_resume;
            if i.path == i.wish {
                i.wish = None;
            } else if i.live.as_ref().is_some_and(goes_on) {
                i.stop(Then::Move);
            }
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
                match &i.torrent {
                    Some(s) => torrent::wipe(&f.path, &s.files),
                    None => drop(std::fs::remove_file(&f.path)),
                }
                self.drop_item(at);
            }
            (Ok(f), _) => {
                if let Some(s) = &mut i.torrent {
                    s.had.clear();
                }
                i.name = f
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.fresh.push(Past {
                    name: i.name.clone(),
                    size: f.size,
                    link: i.link.clone(),
                    path: f.path.clone(),
                    at: now(),
                });
                i.path = Some(f.path);
                i.size = Some(f.size);
                i.received = f.size;
                i.verified = f.verified;
                i.finished_at = Some(now());
                i.new_link = None;
                i.film = None;
                i.found = Found::Here;
                i.status = Status::Finished;
            }
            (Err(_), Then::Delete) => {
                i.wipe();
                self.drop_item(at);
            }
            (Err(_), Then::Restart) => {
                let rests = i.status == Status::Paused;
                let wish = i.wish.take().filter(|_| i.torrent.is_none());
                i.wipe();
                i.reset();
                i.wish = wish;
                if rests {
                    i.status = Status::Paused;
                }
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

    fn drop_item(&mut self, at: usize) {
        let i = self.items.remove(at);
        if let Some(l) = &i.sharing {
            l.stop.cancel();
        }
        if let Some(k) = i.film.and_then(|f| f.kept)
            && k.folder.ends_with(&k.id)
            && thrust::film::kept::is_plain(&k.id)
        {
            let _ = std::fs::remove_dir_all(&k.folder);
        }
        self.gone.extend(i.torrent.map(|s| s.hash));
    }

    /// The small `.torrent` file has arrived: now get what it stands for.
    pub fn becomes_torrent(&mut self, id: u64, link: &str) {
        let twice = self.has(link);
        let Some(at) = self.items.iter().position(|i| i.id == id) else {
            return;
        };
        let i = &mut self.items[at];
        let then = i.live.take().map_or(Then::Keep, |l| l.then);
        if twice || then == Then::Delete {
            self.items.remove(at);
            return;
        }
        i.link = link.into();
        i.name = name_of(link);
        i.reset();
        i.sha256 = None; // that was about the small file
        i.torrent = torrent::hash_of(link).map(|hash| Swarm {
            hash,
            ..Default::default()
        });
        if then == Then::Pause {
            i.status = Status::Paused;
        }
    }

    /// Tick or untick a file of a torrent. False: it has to stay.
    pub fn tick(&mut self, id: u64, file: Option<usize>) -> bool {
        let Some(i) = self.get_mut(id) else {
            return false;
        };
        let finished = i.finished();
        let Some(s) = &mut i.torrent else {
            return false;
        };
        let before = s.chosen();
        let now: Vec<usize> = s
            .shown()
            .map(|(n, _)| n)
            .filter(|n| file.is_none_or(|f| before.contains(n) != (*n == f)))
            .collect();
        // Finished files are deleted in the folder, not here.
        if now.is_empty() || now == before || (finished && now.len() < before.len()) {
            return false;
        }
        let usual = torrent::usual(&s.files) == now;
        let all = now.len() == s.shown().count();
        s.only = (!(all && usual)).then_some(now);
        i.size = Some(s.size());
        if finished {
            s.had = before;
            i.status = Status::Queued;
            i.finished_at = None;
            if let Some(l) = &i.sharing {
                l.stop.cancel();
            }
        }
        true
    }

    /// Go on without files that cannot be completed any more. False: nothing
    /// would be left.
    pub fn leave_out(&mut self, id: u64) -> bool {
        let Some(i) = self.get_mut(id) else {
            return false;
        };
        let lost = i.live.as_ref().map(|l| l.progress.lost.clone());
        let (Some(lost), Some(s)) = (lost, &mut i.torrent) else {
            return false;
        };
        let mut now = s.chosen();
        now.retain(|n| !lost.contains(n));
        if now.is_empty() {
            return false;
        }
        s.only = Some(now);
        i.size = Some(s.size());
        true
    }

    /// The next finished torrent to give to others. Stops those that should
    /// not be shared any more.
    pub fn share_next(&mut self, how: Share) -> Option<(u64, ShareJob, CancellationToken)> {
        for i in &mut self.items {
            // Nobody may read it while it moves; it goes on over there.
            let stays = i.wish.is_none() && i.moving.is_none();
            let want = i.to_share(how).filter(|_| stays);
            match (&i.sharing, want) {
                (Some(l), None) => l.stop.cancel(),
                (None, Some(until)) => {
                    let path = i.path.clone()?;
                    let s = i.torrent.as_mut()?;
                    s.before = s.given;
                    let job = ShareJob {
                        link: i.link.clone(),
                        path,
                        only: s.only.clone(),
                        until,
                    };
                    let stop = CancellationToken::new();
                    i.sharing = Some(Live {
                        stop: stop.clone(),
                        progress: Progress::default(),
                        then: Then::Keep,
                    });
                    return Some((i.id, job, stop));
                }
                _ => {}
            }
        }
        None
    }

    pub fn shared(&mut self, id: u64, p: Progress) {
        if let Some(i) = self.get_mut(id)
            && let (Some(l), Some(s)) = (&mut i.sharing, &mut i.torrent)
        {
            s.given = s.before + p.uploaded;
            l.progress = p;
        }
    }

    /// False: the files are not what they were, so sharing ended by itself.
    pub fn share_ended(&mut self, id: u64, r: &Result<Finished, Error>) -> bool {
        let fine = matches!(r, Ok(_) | Err(Error::Cancelled));
        if let Some(i) = self.get_mut(id) {
            i.sharing = None;
            if let Some(s) = i.torrent.as_mut().filter(|_| !fine) {
                s.share = Some(false);
            }
        }
        fine
    }

    /// "Start now"
    pub fn start_now(&mut self, id: u64) {
        self.resume(id);
        if let Some(i) = self.get_mut(id) {
            i.urgent = true;
            i.at = None;
        }
    }

    /// The person has seen the question and said where the file goes.
    pub fn settle(&mut self, id: u64, target: &Path) {
        let Some(i) = self.get_mut(id) else { return };
        i.asking = false;
        if i.path.as_deref() == Some(target) {
            return;
        }
        i.dir = target.parent().unwrap_or(Path::new(".")).into();
        i.exact = true;
        i.wish = Some(target.into());
        if i.path.is_none() {
            return;
        }
        if i.torrent.is_some() && !i.finished() {
            // It has only just begun, and begins again over there.
            if !i.stop(Then::Restart) {
                i.wipe();
                i.reset();
            }
        } else if !i.loses_everything() {
            i.stop(Then::Move);
        }
    }

    /// Another folder or name. False: not now, it would have to begin again.
    pub fn send(&mut self, id: u64, to: &Path) -> bool {
        let Some(i) = self.get_mut(id) else {
            return false;
        };
        let begins_again = i.loses_everything() || (i.torrent.is_some() && !i.finished());
        if i.moving.is_some() || i.asking || begins_again || i.missing() {
            return false;
        }
        if i.path.as_deref() == Some(to) {
            return true;
        }
        // It has no name yet, so there is only a folder to remember.
        if i.path.is_none() && i.live.is_some() {
            return false;
        }
        i.dir = to.parent().unwrap_or(Path::new(".")).into();
        i.exact = true;
        if i.path.is_none() {
            return true;
        }
        i.wish = Some(to.into());
        if i.live.as_ref().is_some_and(|l| l.then == Then::Keep) {
            i.stop(Then::Move);
        }
        true
    }

    /// Nobody else touches it while its files are on their way to the recycle bin.
    /// Gives what has to go there.
    pub fn bin(&mut self, id: u64) -> Option<Vec<PathBuf>> {
        let i = self.get_mut(id).filter(|i| i.finished())?;
        if i.moving.is_some() {
            return None;
        }
        let path = i.path.clone()?;
        i.moving = Some(false);
        i.asking = false;
        if let Some(l) = &i.sharing {
            l.stop.cancel();
        }
        Some(match &i.torrent {
            Some(s) => torrent::belongings(&path, &s.files),
            None => vec![path],
        })
    }

    /// They are gone, or (false) still there.
    pub fn binned(&mut self, id: u64, gone: bool) {
        let Some(at) = self.items.iter().position(|i| i.id == id) else {
            return;
        };
        if gone || self.items[at].moving == Some(true) {
            self.drop_item(at);
        } else {
            self.items[at].moving = None;
        }
    }

    /// Another size of a streamed film: from the beginning.
    pub fn choose_quality(&mut self, id: u64, height: Option<u32>) {
        if let Some(i) = self.get_mut(id).filter(|i| i.quality != height) {
            i.quality = height;
            if !i.stop(Then::Restart) {
                i.wipe();
                i.reset();
            }
        }
    }

    /// Not now: at a time, or when the person says so (`rest`).
    pub fn later(&mut self, id: u64, at: Option<u64>, rest: bool) {
        let Some(i) = self.get_mut(id).filter(|i| !i.finished()) else {
            return;
        };
        i.urgent = false;
        i.at = at.filter(|_| !rest);
        let (then, status) = match rest {
            true => (Then::Pause, Status::Paused),
            false => (Then::Queue, Status::Queued),
        };
        i.status = status;
        // One that begins again somewhere else must still do that.
        if !i.live.as_ref().is_some_and(|l| l.then == Then::Restart) {
            i.stop(then);
        }
    }

    /// The person does not want it after all: nothing stays on the disk.
    pub fn never_mind(&mut self, id: u64) {
        let Some(at) = self.items.iter().position(|i| i.id == id) else {
            return;
        };
        let i = &self.items[at];
        if !i.finished() || i.moving.is_some() {
            return self.remove(id);
        }
        if let Some(p) = &i.path {
            match &i.torrent {
                Some(s) => torrent::wipe(p, &s.files),
                None => drop(std::fs::remove_file(p)),
            }
        }
        self.drop_item(at);
    }

    /// The next one that belongs somewhere else: from where, to where.
    pub fn move_next(&mut self) -> Option<(u64, PathBuf, PathBuf)> {
        for i in &mut self.items {
            if i.live.is_some() || i.sharing.is_some() || i.moving.is_some() {
                continue;
            }
            let Some(to) = i.wish.clone() else { continue };
            match &i.path {
                Some(from) if i.finished() || started(from) => {
                    i.moving = Some(false);
                    return Some((i.id, from.clone(), to));
                }
                // Nothing here yet: it moves when it has begun.
                _ => i.path = None,
            }
        }
        None
    }

    /// It has arrived, or (None) stays where it was.
    pub fn moved(&mut self, id: u64, to: Option<PathBuf>) {
        let Some(i) = self.get_mut(id) else { return };
        i.wish = None;
        if let Some(p) = to {
            let name = p.file_name().unwrap_or_default();
            i.name = name.to_string_lossy().into_owned();
            i.path = Some(p);
        }
        if i.moving.take() == Some(true) {
            self.remove(id);
        }
    }

    /// The hours are over: what the person did not ask for by hand waits.
    pub fn hours_over(&mut self) {
        for i in &mut self.items {
            if i.status == Status::Running && !i.urgent && !i.loses_everything() {
                i.stop(Then::Queue);
                i.status = Status::Queued;
            }
        }
    }

    /// The result of comparing a finished file with its fingerprint.
    pub fn checked(&mut self, id: u64, same: bool) {
        let Some(i) = self.get_mut(id).filter(|i| i.finished()) else {
            return;
        };
        i.verified = same;
        if !same {
            let e = Error::HashMismatch {
                expected: String::new(),
                actual: String::new(),
            };
            i.status = Status::Problem {
                code: e.code().into(),
                text: e.to_string(),
            };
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
            i.urgent = false;
            i.at = None;
        }
        true
    }

    /// What a person typed as a new name. The ending of the old one stays: without it
    /// Windows would not know what to do with the file.
    pub fn named(typed: &str, old: &str) -> String {
        let name = thrust::filename::sanitize(typed).unwrap_or_else(|| old.into());
        let ending = thrust::filename::split_ext(old).1;
        match name.to_lowercase().ends_with(&ending.to_lowercase()) {
            true => name,
            false => name + ending,
        }
    }

    pub fn resume(&mut self, id: u64) {
        if let Some(i) = self.get_mut(id)
            && matches!(i.status, Status::Paused | Status::Problem { .. })
        {
            i.stop(Then::Queue);
            i.at = None;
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
            if i.moving.is_some() {
                return;
            }
            i.allow_html |= allow_html;
            i.status = Status::Queued;
            if !i.stop(Then::Restart) {
                i.wipe();
                i.reset();
            }
        }
    }

    /// Forget a finished one (the file stays), or cancel and delete the parts.
    pub fn remove(&mut self, id: u64) {
        if let Some(i) = self.get_mut(id)
            && i.moving.is_some()
        {
            // A finished one stays on the disk, the parts go.
            i.moving = Some(!i.finished());
            i.asking = false;
            return;
        }
        if let Some(i) = self.get_mut(id)
            && !i.stop(Then::Delete)
        {
            i.wipe();
            if let Some(at) = self.items.iter().position(|i| i.id == id) {
                self.drop_item(at);
            }
        }
    }

    pub fn clear_finished(&mut self) {
        while let Some(at) = self.items.iter().position(Item::finished) {
            self.drop_item(at);
        }
    }
    /// Finished files, to look whether they are still there.
    pub fn to_find(&self) -> Vec<(u64, PathBuf)> {
        let all = self.items.iter();
        let all = all.filter(|i| i.finished() && i.moving.is_none());
        all.filter_map(|i| Some((i.id, i.path.clone()?))).collect()
    }

    /// What was seen. Meanwhile one may have been moved or started again: then it says nothing.
    pub fn found(&mut self, all: Vec<(u64, PathBuf, Found)>) {
        for (id, path, found) in all {
            if let Some(i) = self.get_mut(id)
                && i.finished()
                && i.path.as_ref() == Some(&path)
            {
                i.found = found;
            }
        }
    }

    /// How many are only words in the list, as their files are gone.
    pub fn gone_ones(&self) -> usize {
        self.items.iter().filter(|i| i.is_gone()).count()
    }

    /// What lies on a drive that is not there now stays.
    pub fn clear_gone(&mut self) {
        while let Some(at) = self.items.iter().position(Item::is_gone) {
            self.drop_item(at);
        }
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
            for l in i.live.iter().chain(&i.sharing) {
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

/// Every web link in a text, for example one per line. A part such as
/// `[01-20]` stands for a row of files.
pub fn links_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in text.split_whitespace().take(5000) {
        if as_link(w).is_none() {
            continue;
        }
        for l in row_of(w).unwrap_or_else(|| vec![torrent::from_outside(w)]) {
            if !out.contains(&l) {
                out.push(l);
            }
        }
    }
    out
}

/// "a[08-10].zip" -> a08.zip, a09.zip, a10.zip. At most 1000 at a time.
fn row_of(w: &str) -> Option<Vec<String>> {
    if torrent::is_magnet(w) {
        return None;
    }
    // Not before the path: [1-2] could be part of a strange address.
    let path = w
        .find("://")
        .and_then(|i| w[i + 3..].find('/').map(|j| i + 3 + j))?;
    let open = path + w[path..].find('[')?;
    let close = open + w[open..].find(']')?;
    let (a, b) = w[open + 1..close].split_once('-')?;
    let number = |s: &str| {
        let ok = (1..=9).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        ok.then(|| s.parse::<u32>().ok()).flatten()
    };
    let (from, to) = (number(a)?, number(b)?);
    if from > to || to - from >= 1000 {
        return None;
    }
    let wide = if a.starts_with('0') { a.len() } else { 1 };
    let name = |n| format!("{}{n:0wide$}{}", &w[..open], &w[close + 1..]);
    Some((from..=to).map(name).collect())
}

/// A SHA-256 in whatever a site shows: "SHA256: ABC...", "abc... *file.iso".
pub fn fingerprint_in(text: &str) -> Option<String> {
    let mut all = text
        .split(|c: char| !c.is_ascii_hexdigit())
        .filter(|w| w.len() == 64);
    let one = all.next()?.to_ascii_lowercase();
    all.next().is_none().then_some(one) // two would be ambiguous
}

/// A text that is nothing but links, like one copied from an address bar.
pub fn only_links(text: &str) -> Vec<String> {
    let all: Option<Vec<String>> = text.split_whitespace().take(5000).map(as_link).collect();
    let mut all = all.unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    all.retain(|l| seen.insert(l.clone()));
    all
}

fn as_link(w: &str) -> Option<String> {
    if torrent::hash_of(w).is_some() {
        return Some(w.to_string());
    }
    let u = url::Url::parse(w).ok()?;
    (matches!(u.scheme(), "http" | "https") && u.host_str().is_some()).then(|| w.to_string())
}

/// The page of a playlist whose videos have no files, with the word for our extension to
/// show it. Mixes ("RD..") are made up while they play and have no such page.
pub fn playlist_page(link: &str) -> Option<String> {
    let u = url::Url::parse(link).ok()?;
    let host = u.host_str()?;
    let known = ["youtube.com", "youtu.be"];
    if !known.iter().any(|k| {
        host.strip_suffix(k)
            .is_some_and(|r| r.is_empty() || r.ends_with('.'))
    }) {
        return None;
    }
    let (_, id) = u.query_pairs().find(|(k, _)| k == "list")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (id.len() >= 2 && id.len() < 100 && id.chars().all(plain) && !id.starts_with("RD"))
        .then(|| format!("https://www.youtube.com/playlist?list={id}#thrust-list"))
}

/// What somebody typed in the box; "example.com/a.zip" is fine too.
pub fn typed_links(text: &str) -> Vec<String> {
    let l = links_in(text);
    let t = text.trim();
    let word = !t.contains(char::is_whitespace) && t.contains('.') && !t.contains(':');
    if !l.is_empty() || !word {
        return l;
    }
    links_in(&format!("https://{t}"))
}

/// The folder for a kind of file, if the person wants them sorted.
pub fn folder_for(name: &str) -> Option<String> {
    let kind = crate::ui::style::file_type(name, false).0;
    let folder = FOLDERS.iter().find(|(c, _)| *c == kind)?.1;
    Some(folder.into())
}

/// The kinds of files with a folder, by their icon.
pub const FOLDERS: [(char, &str); 7] = {
    use crate::ui::style::icon;
    [
        (icon::VIDEO, "Video"),
        (icon::MUSIC, "Music"),
        (icon::ARCHIVE, "Archives"),
        (icon::DOCUMENT, "Documents"),
        (icon::IMAGE, "Images"),
        (icon::APP, "Programs"),
        (icon::DISC, "Disc images"),
    ]
};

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
            phase: thrust::Phase::Downloading,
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
    fn gone_is_not_the_same_as_unplugged() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        assert_eq!(find(&p), Found::Gone);
        assert_eq!(find(&d.path().join("no folder/a.txt")), Found::Gone);
        std::fs::write(&p, "x").unwrap();
        assert_eq!(find(&p), Found::Here);
        let drive = match cfg!(windows) {
            true => ('A'..='Z')
                .map(|c| format!("{c}:/"))
                .find(|d| !Path::new(d).exists()),
            false => Some("/mnt/no such drive".into()),
        };
        if let Some(d) = drive {
            assert_eq!(find(&Path::new(&d).join("films/a.mp4")), Found::Away);
        }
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
            links_in("https://a.com/p[08-10].zip?x=1"),
            ["08", "09", "10"].map(|n| format!("https://a.com/p{n}.zip?x=1"))
        );
        assert_eq!(typed_links("a.com/[1-12].jpg").len(), 12);
        for one in [
            "https://a.com/[x-y].zip",
            "https://a.com/[5-1]",
            "https://a.com/[0-99999]",
        ] {
            assert_eq!(links_in(one), [one]);
        }
        assert_eq!(only_links("https://a.com/[1-3]").len(), 1);
        assert_eq!(
            name_of("https://a.com/d/%D9%85%D9%84%D9%81.zip?k=1"),
            "ملف.zip"
        );
        assert_eq!(name_of("https://a.com/"), "a.com");
    }

    #[test]
    fn links_to_playlists() {
        let page = "https://www.youtube.com/playlist?list=PL2a_Z-9#thrust-list";
        for l in [
            "https://www.youtube.com/playlist?list=PL2a_Z-9",
            "https://m.youtube.com/watch?v=abc&list=PL2a_Z-9&index=4",
            "https://youtu.be/abc?si=1&list=PL2a_Z-9",
        ] {
            assert_eq!(playlist_page(l).as_deref(), Some(page), "{l}");
        }
        for l in [
            "https://www.youtube.com/watch?v=abc",
            "https://www.youtube.com/watch?v=abc&list=RDabc",
            "https://notyoutube.com/playlist?list=PL2a",
            "https://youtube.com.evil.example/playlist?list=PL2a",
            "https://www.youtube.com/playlist?list=PL%22%3E%26x",
            "https://example.com/a.zip?list=PL2a",
        ] {
            assert_eq!(playlist_page(l), None, "{l}");
        }
    }

    #[test]
    fn places_are_respected_and_refilled() {
        let d = tempfile::tempdir().unwrap();
        let mut l = List::default();
        for i in 0..4 {
            assert!(l.add(&format!("https://a.com/{i}"), d.path()).is_some());
        }
        assert!(l.add("https://a.com/0", d.path()).is_none());
        let (a, ..) = l.start_next(2, true).unwrap();
        let (b, ..) = l.start_next(2, true).unwrap();
        assert!(l.start_next(2, true).is_none());
        assert_eq!((l.running(), l.waiting()), (2, 2));
        l.ended(a, done(&d.path().join("0")));
        assert!(l.get(a).unwrap().finished());
        assert!(l.start_next(2, true).is_some());
        l.ended(b, Err(Error::NotFound));
        let s = &l.get(b).unwrap().status;
        assert!(matches!(s, Status::Problem { code, .. } if code == "not_found"));
        // A finished link may be added again.
        assert!(l.add("https://a.com/0", d.path()).is_some());
    }

    #[test]
    fn fingerprints_are_found_in_any_dress() {
        let h = "ab".repeat(32);
        for t in [
            h.clone(),
            format!("SHA256: {}", h.to_uppercase()),
            format!("{h} *file.iso"),
            format!("sha256:{h}"),
        ] {
            assert_eq!(fingerprint_in(&t).as_deref(), Some(h.as_str()), "{t}");
        }
        assert_eq!(fingerprint_in(&"a".repeat(40)), None);
        assert_eq!(fingerprint_in(&format!("{h} {h}")), None);
    }

    #[test]
    fn urgent_ones_do_not_wait_for_places_or_hours() {
        let d = tempfile::tempdir().unwrap();
        let mut l = List::default();
        let ids: Vec<u64> = (0..4)
            .map(|i| l.add(&format!("https://a.com/{i}"), d.path()).unwrap())
            .collect();
        assert!(l.start_next(1, false).is_none(), "outside the hours");
        assert_eq!(l.start_next(1, true).unwrap().0, ids[0]);
        l.start_now(ids[3]);
        assert_eq!(l.start_next(1, false).unwrap().0, ids[3]);
        assert!(l.start_next(1, true).is_none());
        l.hours_over();
        assert_eq!(l.get(ids[0]).unwrap().status, Status::Queued);
        assert_eq!(l.get(ids[3]).unwrap().status, Status::Running);
        l.ended(ids[0], Err(Error::Cancelled));
        assert!(l.start_next(5, false).is_none());
        // Cookies and haste are not written down.
        l.get_mut(ids[3]).unwrap().session.headers = vec![("Cookie".into(), "secret=1".into())];
        let text = serde_json::to_string(&l).unwrap();
        assert!(!text.contains("secret") && !text.contains("urgent"));
    }

    #[test]
    fn a_wrong_fingerprint_is_a_problem() {
        let d = tempfile::tempdir().unwrap();
        let mut l = List::default();
        let id = l.add("https://a.com/a", d.path()).unwrap();
        l.checked(id, true);
        assert!(!l.get(id).unwrap().verified, "only finished files count");
        l.start_next(1, true).unwrap();
        l.ended(id, done(&d.path().join("a")));
        l.checked(id, true);
        assert!(l.get(id).unwrap().verified);
        l.checked(id, false);
        let i = l.get(id).unwrap();
        assert!(
            !i.verified
                && matches!(&i.status, Status::Problem { code, .. } if code == "hash_mismatch")
        );
    }

    #[test]
    fn pause_then_resume_before_it_has_stopped() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.zip");
        let mut l = List::default();
        l.add("https://a.com/a.zip", d.path());
        let (id, _, stop) = l.start_next(1, true).unwrap();
        assert!(l.progress(id, moving(&p, true)), "a new path is saved");
        assert!(!l.progress(id, moving(&p, true)));
        parts(&p);
        assert!(l.pause(id) && stop.is_cancelled());
        l.resume(id);
        assert!(l.start_next(9, true).is_none(), "still stopping");
        l.ended(id, Err(Error::Cancelled));
        let (_, job, _) = l.start_next(1, true).unwrap();
        assert!(matches!(job, Job::Resume { file, new_link: None } if file == p));
    }

    #[test]
    fn a_new_link_is_used_until_data_flows() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.zip");
        let mut l = List::default();
        l.add("https://a.com/a.zip", d.path());
        let (id, ..) = l.start_next(1, true).unwrap();
        l.progress(id, moving(&p, true));
        parts(&p);
        l.ended(id, Err(Error::LinkExpired));
        let new = "https://b.com/new";
        l.resume_with(id, new);
        for _ in 0..2 {
            let (_, job, _) = l.start_next(1, true).unwrap();
            assert!(matches!(job, Job::Resume { new_link: Some(n), .. } if n == new));
            l.ended(id, Err(Error::Unreachable("x".into())));
            l.resume(id);
        }
        l.start_next(1, true).unwrap();
        l.progress(id, moving(&p, true));
        assert_eq!(l.get(id).unwrap().new_link, None);
    }

    #[test]
    fn delete_and_restart_remove_only_the_parts() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.zip");
        let mut l = List::default();
        l.add("https://a.com/a.zip", d.path());
        let (id, ..) = l.start_next(1, true).unwrap();
        l.progress(id, moving(&p, true));
        parts(&p);
        l.restart(id, false);
        assert!(storage::part_path(&p).exists(), "the engine still writes");
        l.ended(id, Err(Error::Cancelled));
        assert!(!storage::part_path(&p).exists() && !storage::journal_path(&p).exists());
        assert_eq!(l.get(id).unwrap().path, None);

        l.start_next(1, true).unwrap();
        l.progress(id, moving(&p, true));
        parts(&p);
        l.remove(id);
        l.ended(id, Err(Error::Cancelled));
        assert!(l.items.is_empty());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);

        // A finished file stays, and so do the parts of another download
        // that uses the same name.
        l.add("https://a.com/a.zip", d.path());
        let (id, ..) = l.start_next(1, true).unwrap();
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
        let (id, _, stop) = l.start_next(1, true).unwrap();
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
        let (id, ..) = l.start_next(1, true).unwrap();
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
