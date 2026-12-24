//! Beside the clock: what our icon says and offers there, and what each press does.

use super::*;
use crate::ui::style::{file_type, icon};
use tray::{Entry, Press, State};

/// MB per second. Another one that was chosen in the window joins them.
const LIMITS: [u64; 4] = [1, 2, 5, 10];

impl App {
    /// Our icon beside the clock is there for those who want it, and says how far everything is.
    pub fn tell_tray(&mut self) {
        if !tray::HERE {
            return;
        }
        let wanted = self.settings.on_close == OnClose::Tray && !self.closing;
        let now = wanted.then(|| State {
            tip: self.title(),
            menu: self.tray_menu(),
            rtl: self.rtl(),
        });
        if let (Some(now), Some((old, since))) = (&now, &self.tray) {
            // The speed changes all the time, and nobody reads that fast.
            let only_tip = now.menu == old.menu && now.rtl == old.rtl;
            if now == old || (only_tip && since.elapsed() < Duration::from_secs(2)) {
                return;
            }
        } else if now.is_none() && self.tray.is_none() {
            return;
        }
        self.tray = now.clone().map(|n| (n, std::time::Instant::now()));
        tray::show(now);
    }

    /// Only what can be done right now, and what is chosen has a tick.
    fn tray_menu(&self) -> Vec<Entry> {
        let t = i18n::t(self.settings.lang);
        let one = |p, words: &str| Entry::Do(p, words.into());
        let any = |s: &[Status]| self.list.items.iter().any(|i| s.contains(&i.status));
        let work = any(&[Status::Running, Status::Queued]);

        let mut menu = vec![one(Press::Open, t.open_thrust)];
        menu.push(Entry::Copied(t.take_copied, t.take_all_copied));
        menu.push(Entry::Line);
        if work {
            menu.push(one(Press::PauseAll, t.pause_all));
        }
        if any(&[Status::Paused]) {
            menu.push(one(Press::ResumeAll, t.resume_all));
        }
        let limit = self.settings.limit;
        let mut all: Vec<u64> = LIMITS.into_iter().chain(limit).collect();
        all.sort();
        all.dedup();
        let tick = |v: Option<u64>| {
            let words = v.map_or(t.off.into(), |mb| format!("{mb} MB/s"));
            Entry::Tick(Press::Limit(v), words, limit == v)
        };
        let all = std::iter::once(None).chain(all.into_iter().map(Some));
        menu.push(Entry::More(t.speed_limit.into(), all.map(tick).collect()));
        // Without work it would never come true, or at a time nobody thinks of.
        if work || self.after != After::Nothing {
            let all = [
                (After::Nothing, t.nothing),
                (After::Sleep, t.sleep),
                (After::ShutDown, t.shut_down),
            ];
            let tick =
                |(a, w): (After, &str)| Entry::Tick(Press::After(a), w.into(), self.after == a);
            menu.push(Entry::More(t.after.into(), all.map(tick).into()));
        }
        menu.push(Entry::Line);
        menu.push(one(Press::Folder, t.open_folder));
        // The files of a group would fill it alone: its folder stands for all of them.
        let mut last: Vec<Entry> = vec![];
        for p in self.history.iter().rev().take(500) {
            let is = |g: &&crate::group::Group| {
                g.dir.as_deref().is_some_and(|d| p.path.parent() == Some(d))
            };
            let (at, name) = match self.list.groups.iter().find(is) {
                Some(g) => (g.dir.as_ref().unwrap_or(&p.path), &g.name),
                None => (&p.path, &p.name),
            };
            let one = Entry::Do(Press::File(at.clone()), view::shorten(name, 48));
            if !last.contains(&one) {
                last.push(one);
            }
            if last.len() == 5 {
                break;
            }
        }
        if !last.is_empty() {
            menu.push(Entry::More(t.last_finished.into(), last));
        }
        menu.push(Entry::Line);
        menu.push(one(Press::Quit, t.quit));
        menu
    }

    pub fn on_tray(&mut self, press: Press) -> Task<Msg> {
        match press {
            Press::Open => self.come_forward(),
            Press::Take(links) => self.take_beside(&links),
            Press::PauseAll => self.handle(Msg::PauseAll),
            Press::ResumeAll => self.handle(Msg::ResumeAll),
            Press::Limit(mb) => {
                self.settings.limit = mb;
                self.apply_limit();
                self.save()
            }
            Press::After(a) => self.handle(Msg::SetAfter(a)),
            Press::Folder => {
                let _ = open::that_detached(&self.settings.dir);
                Task::none()
            }
            Press::File(p) => {
                // A program is only shown: it should not start by a slip of the mouse.
                let name = p.to_string_lossy();
                let kind = file_type(&name, true).0;
                let careful = matches!(kind, icon::APP | icon::CODE | icon::FILE) && !p.is_dir();
                let fine = p.exists()
                    && match careful {
                        true => downloads::reveal(&p),
                        false => open::that_detached(&p).is_ok(),
                    };
                if fine {
                    return Task::none();
                }
                self.page = Page::History;
                let told = self.say(i18n::t(self.settings.lang).file_missing);
                Task::batch([told, self.come_forward()])
            }
            Press::Quit => self.quit(),
        }
    }

    /// Links from the clipboard, without the main window: the small ones say what happens.
    fn take_beside(&mut self, links: &[String]) -> Task<Msg> {
        let before = self.list.items.len();
        let page = matches!(links, [one] if list::playlist_page(one).is_some());
        let next = self.add_from(links, true);
        let new = self.list.items.get(before);
        match new.map(|i| (i.id, i.asking)) {
            Some((_, true)) => next,
            Some((id, false)) => {
                self.watch_this(id);
                next
            }
            None if page => next, // the browser shows it
            None => Task::batch([next, self.come_forward()]),
        }
    }
}
