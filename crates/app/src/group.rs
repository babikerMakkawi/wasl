//! Things that came together and stay together in the list: a post, the pictures of a page,
//! a playlist, the parts of an archive. Like `list.rs`, this neither draws nor asks anybody.

use crate::list::{Item, List, Status, name_of};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use thrust::Phase;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Group {
    /// From the same counter as those of the downloads, so an id means only one thing.
    pub id: u64,
    pub name: String,
    /// A folder of its own. None: its files are sorted like all others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

/// All of a group in a few numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sum {
    pub all: usize,
    pub done: usize,
    pub problems: usize,
    pub paused: usize,
    /// Finished, but the file is no longer there.
    pub gone: usize,
    /// The same with those whose drive is not there now.
    pub missing: usize,
    /// Running, or waiting for their turn.
    pub going: usize,
    pub live: usize,
    /// All that run wait for the internet.
    pub offline: bool,
    pub received: u64,
    /// None while the size of one of them is unknown.
    pub size: Option<u64>,
    /// How much of it is here, 0.0 to 1.0.
    pub share: f32,
    pub speed: f64,
    pub seconds_left: Option<u64>,
    /// When the last one was finished.
    pub at: Option<u64>,
}

impl Sum {
    pub fn of<'a>(items: impl IntoIterator<Item = &'a Item>) -> Sum {
        let mut s = Sum::default();
        let (mut size, mut known, mut parts, mut waits) = (0, true, 0.0, 0);
        for i in items {
            s.all += 1;
            s.gone += i.is_gone() as usize;
            s.missing += i.missing() as usize;
            match &i.status {
                Status::Finished => s.done += 1,
                Status::Problem { .. } => s.problems += 1,
                Status::Paused => s.paused += 1,
                Status::Running | Status::Queued => s.going += 1,
            }
            if let Some(l) = &i.live {
                s.live += 1;
                s.speed += l.progress.speed;
                waits += (l.progress.phase == Phase::WaitingForInternet) as usize;
            }
            s.received += i.received;
            s.at = s.at.max(i.finished_at);
            match i.size {
                Some(n) => size += n,
                None => known = false,
            }
            parts += match i.size {
                _ if i.finished() => 1.0,
                Some(n) if n > 0 => (i.received as f32 / n as f32).min(1.0),
                _ => 0.0,
            };
        }
        s.offline = s.live > 0 && waits == s.live;
        s.size = known.then_some(size);
        s.share = match s.size {
            Some(n) if n > 0 => (s.received as f32 / n as f32).min(1.0),
            // By their number, until all sizes are known.
            _ => parts / s.all.max(1) as f32,
        };
        if let Some(n) = s.size.filter(|_| s.speed > 1000.0 && s.going > 0) {
            s.seconds_left = Some((n.saturating_sub(s.received) as f64 / s.speed) as u64);
        }
        s
    }

    pub fn finished(&self) -> bool {
        self.done == self.all
    }

    /// Nothing of it is there.
    pub fn empty(&self) -> bool {
        self.all > 0 && self.missing == self.all
    }
}

/// The number that "007 - The sea.jpg" begins with.
pub fn number_of(name: &str) -> Option<usize> {
    let (n, _) = name.split_once(" - ")?;
    (n.len() >= 3).then(|| n.parse().ok()).flatten()
}

/// Its place in the group: the number it got, else in the order they came.
pub fn place(i: &Item) -> (usize, u64) {
    let n = i.title.as_deref().and_then(number_of);
    (n.or_else(|| number_of(&i.name)).unwrap_or(usize::MAX), i.id)
}

/// What links that were given at once are called together, if they belong together: the
/// parts of an archive, the episodes of a series, or a whole lot from one site. Two or
/// three that have nothing in common stay as they are.
pub fn name_for(links: &[String]) -> Option<String> {
    const A_LOT: usize = 5;
    let [first, rest @ ..] = links else {
        return None;
    };
    if rest.is_empty() {
        return None;
    }
    let name = name_of(first);
    let mut common = name.as_str();
    for l in rest {
        let other = name_of(l);
        let same = common.char_indices().zip(other.chars());
        let end = same.take_while(|((_, a), b)| a == b).last();
        common = &common[..end.map_or(0, |((n, c), _)| n + c.len_utf8())];
    }
    // "film.part0" is "film", "Show S01E0" is "Show S01".
    let digits = |s: &str| s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let marks = |s: &str| {
        s.trim_end_matches([' ', '.', '-', '_', '(', '[', '#'])
            .len()
    };
    let mut s = &common[..digits(common)];
    let lower = s.to_ascii_lowercase();
    for word in ["part", "cd", "disc", "vol", "ep", "episode"] {
        if lower.ends_with(word) && marks(&s[..s.len() - word.len()]) < s.len() - word.len() {
            s = &s[..s.len() - word.len()];
            break;
        }
    }
    if let Some(short) = s.strip_suffix(['E', 'e'])
        && short.ends_with(|c: char| c.is_ascii_digit())
    {
        s = short;
    }
    let s = &s[..marks(s)];
    if s.chars().count() >= 4 {
        return Some(s.into());
    }
    let host = |l: &String| Some(url::Url::parse(l).ok()?.host_str()?.to_string());
    let site = host(first)?;
    let one_site = rest.iter().all(|l| host(l).as_ref() == Some(&site));
    (links.len() >= A_LOT && one_site).then(|| site.trim_start_matches("www.").into())
}

impl List {
    pub fn group(&self, id: u64) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// All of it, in its own order.
    pub fn members(&self, id: u64) -> Vec<&Item> {
        let is = |i: &&Item| i.group == Some(id);
        let mut all: Vec<&Item> = self.items.iter().filter(is).collect();
        all.sort_by_key(|i| place(i));
        all
    }

    /// The group with this folder. Somebody may have moved it since, so its name counts.
    pub fn group_in(&self, folder: &str) -> Option<&Group> {
        let same = |g: &&Group| {
            let name = g.dir.as_deref().and_then(Path::file_name);
            name.is_some_and(|n| n.to_string_lossy() == folder)
        };
        self.groups.iter().rev().find(same)
    }

    /// The group with this name that has no folder, or a new one.
    pub fn group_named(&mut self, name: &str) -> u64 {
        let same = |g: &&Group| g.dir.is_none() && g.name == name;
        match self.groups.iter().rev().find(same) {
            Some(g) => g.id,
            None => self.new_group(name, None),
        }
    }

    pub fn new_group(&mut self, name: &str, dir: Option<&Path>) -> u64 {
        self.next_id += 1;
        self.groups.push(Group {
            id: self.next_id,
            name: name.into(),
            dir: dir.map(Into::into),
            open: false,
        });
        self.next_id
    }

    pub fn join(&mut self, id: u64, group: u64) {
        if let Some(i) = self.get_mut(id) {
            i.group = Some(group);
        }
    }

    pub fn fold(&mut self, id: u64) {
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == id) {
            g.open = !g.open;
        }
    }

    /// Every one for itself again.
    pub fn ungroup(&mut self, id: u64) {
        for i in self.items.iter_mut().filter(|i| i.group == Some(id)) {
            i.group = None;
        }
        self.groups.retain(|g| g.id != id);
    }

    /// The whole folder of it goes somewhere else; what still comes follows.
    pub fn group_moves(&mut self, id: u64, dir: &Path) {
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == id) {
            g.dir = Some(dir.into());
        }
    }

    /// Groups that nothing belongs to any more. Their folders go too, if they are empty.
    pub fn tidy_groups(&mut self) {
        let items = &self.items;
        self.groups.retain(|g| {
            let used = items.iter().any(|i| i.group == Some(g.id));
            if let Some(d) = g.dir.as_ref().filter(|_| !used) {
                let _ = std::fs::remove_dir(d); // refuses if there is anything in it
            }
            used
        });
    }

    /// Lists from before there were groups: what has numbers and lies in one folder that
    /// was made for it came together.
    pub fn find_old_groups(&mut self) {
        let mut found: HashMap<PathBuf, Vec<u64>> = HashMap::new();
        for i in self.items.iter().filter(|i| i.exact && i.group.is_none()) {
            if i.title.as_deref().and_then(number_of).is_some() {
                found.entry(i.dir.clone()).or_default().push(i.id);
            }
        }
        let mut found: Vec<_> = found.into_iter().filter(|(_, ids)| ids.len() > 1).collect();
        found.sort();
        self.next_id = self.items.iter().map(|i| i.id).fold(self.next_id, u64::max);
        for (dir, ids) in found {
            let Some(name) = dir.file_name() else {
                continue;
            };
            let g = self.new_group(&name.to_string_lossy(), Some(&dir));
            for id in ids {
                self.join(id, g);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(links: &[&str]) -> Option<String> {
        let all: Vec<String> = links.iter().map(|l| format!("https://a.com/{l}")).collect();
        name_for(&all)
    }

    #[test]
    fn what_belongs_together_has_a_name() {
        for (links, want) in [
            (&["film.part01.rar", "film.part02.rar"][..], Some("film")),
            (&["disk.7z.001", "disk.7z.002"], Some("disk.7z")),
            (&["Show.S01E01.mkv", "Show.S01E02.mkv"], Some("Show.S01")),
            (
                &["Counterpart1.zip", "Counterpart2.zip"],
                Some("Counterpart"),
            ),
            (
                &[
                    "%D9%83%D8%AA%D8%A7%D8%A8-1.pdf",
                    "%D9%83%D8%AA%D8%A7%D8%A8-2.pdf",
                ],
                Some("كتاب"),
            ),
            (&["a.zip", "b.zip"], None),
            (&["1.jpg", "2.jpg", "3.jpg"], None),
            (
                &["1.jpg", "2.jpg", "3.jpg", "4.jpg", "x.png"],
                Some("a.com"),
            ),
            (&["film.mkv"], None),
            (&[], None),
        ] {
            assert_eq!(named(links).as_deref(), want, "{links:?}");
        }
    }

    #[test]
    fn a_group_in_numbers() {
        let mut l = List::default();
        let d = Path::new("x");
        let ids: Vec<u64> = (1..=4)
            .filter_map(|n| l.add(&format!("https://a.com/{n}"), d))
            .collect();
        let set = |l: &mut List, n: usize, got, size, status| {
            let i = l.get_mut(ids[n]).unwrap();
            (i.received, i.size, i.status) = (got, size, status);
        };
        set(&mut l, 0, 100, Some(100), Status::Finished);
        set(&mut l, 1, 50, Some(100), Status::Paused);
        let bad = Status::Problem {
            code: "x".into(),
            text: String::new(),
        };
        set(&mut l, 2, 0, None, bad);
        let s = Sum::of(&l.items);
        assert_eq!(
            (s.all, s.done, s.problems, s.paused, s.going),
            (4, 1, 1, 1, 1)
        );
        // By their number while two sizes are unknown, then by what is here.
        assert!(s.size.is_none() && s.share == 1.5 / 4.0 && !s.finished());
        set(&mut l, 2, 0, Some(200), Status::Queued);
        set(&mut l, 3, 0, Some(200), Status::Queued);
        let s = Sum::of(&l.items);
        assert!(s.size == Some(600) && s.share == 0.25);
        assert!(Sum::of([]).share == 0.0);
    }

    #[test]
    fn old_lists_get_their_groups_once() {
        let mut l = List::default();
        let (a, b) = (Path::new("D:/x/Sea"), Path::new("D:/x"));
        let mut add = |link: &str, dir: &Path, title: &str| {
            let id = l.add(link, dir).unwrap();
            let i = l.get_mut(id).unwrap();
            (i.title, i.exact) = (Some(title.into()), true);
            id
        };
        let two = add("https://a.com/2", a, "002 - wave.jpg");
        let one = add("https://a.com/1", a, "001 - wave.jpg");
        add("https://a.com/3", b, "003 - alone.jpg");
        add("https://a.com/4", b, "no number.jpg");
        l.find_old_groups();
        l.find_old_groups();
        let [g] = l.groups.as_slice() else {
            panic!("{:?}", l.groups)
        };
        assert!(g.name == "Sea" && g.dir.as_deref() == Some(a) && g.id > 4);
        let ids: Vec<u64> = l.members(g.id).iter().map(|i| i.id).collect();
        assert_eq!(ids, [one, two], "in the order of their numbers");
    }
}
