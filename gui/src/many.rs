//! What can be done with downloads that are in the list, one or many at a time: the
//! tick boxes, the bar about the ticked ones, and the actions of a single one.

use crate::field::field;
use crate::frame::Page;
use crate::i18n;
use crate::list::{Item, List, Status};
use crate::small::Do as Small;
use crate::style::{self, Kind, MEDIUM, glyph, icon, line, start};
use crate::system;
use crate::view::{self, El, Kit, act, muted, name_room, shorten, size, tip, wide};
use crate::{App, Msg};
use iced::keyboard::Modifiers;
use iced::widget::{button, column, container, space, text, text_input};
use iced::{Color, Fill, Task};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const RENAME_BOX: &str = "rename";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Pause,
    Resume,
    Move,
    Copy,
    /// The files themselves, to be pasted somewhere.
    CopyFiles,
    CopyLinks,
    OpenWith,
    Remove,
    Delete,
}

#[derive(Clone, Debug)]
pub enum Do {
    /// Tick or untick one. With Shift: everything up to it.
    Mark(u64),
    All,
    Nothing,
    Keys(Modifiers),
    /// None: what is ticked.
    Act(Act, Option<u64>),
    To {
        copy: bool,
        ids: Vec<u64>,
        dir: Option<PathBuf>,
    },
    Copied {
        done: usize,
        failed: usize,
    },
    Yes,
    No,
    Binned(Vec<(u64, bool)>),
    Rename(u64),
    Name(String),
    NameIt,
    /// The box for a fingerprint.
    Print(u64),
}

#[derive(Default)]
pub struct Many {
    picked: BTreeSet<u64>,
    last: Option<u64>,
    keys: Modifiers,
    /// They are deleted when the person says yes.
    pub doomed: Vec<u64>,
    pub renaming: Option<(u64, String)>,
}

impl App {
    /// The ticked ones, the oldest first. What a search or a tab hides is left out:
    /// nobody should delete what they cannot see.
    pub fn marked(&self) -> Vec<u64> {
        if self.many.picked.is_empty() {
            return vec![];
        }
        let all = view::shown(self).into_iter().map(|i| i.id);
        let mut all: Vec<u64> = all.filter(|id| self.many.picked.contains(id)).collect();
        all.sort_unstable();
        all
    }

    pub fn many(&mut self, what: Do) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        match what {
            Do::Keys(k) => self.many.keys = k,
            Do::Mark(id) => self.mark(id),
            Do::All if self.page == Page::Downloads => {
                let all: BTreeSet<u64> = view::shown(self).into_iter().map(|i| i.id).collect();
                let every = self.marked().len() == all.len();
                self.many.picked = if every { BTreeSet::new() } else { all };
            }
            Do::All => {}
            Do::Nothing => self.many.picked.clear(),
            Do::Act(a, one) => {
                let ids = match one {
                    Some(id) => vec![id],
                    None if self.page == Page::Downloads => self.marked(),
                    None => vec![],
                };
                if !ids.is_empty() {
                    return self.act(a, ids);
                }
            }
            Do::To { dir: None, .. } => {}
            Do::To {
                copy: false,
                ids,
                dir: Some(dir),
            } => {
                let mut stay = 0;
                for id in ids {
                    let name = self.list.get(id).map(|i| i.name.clone());
                    let to = dir.join(name.unwrap_or_default());
                    stay += !self.list.send(id, &to) as usize;
                }
                self.many.picked.clear();
                let told = match stay {
                    0 => Task::none(),
                    _ => self.say(t.some_stay),
                };
                return Task::batch([told, self.changed()]);
            }
            Do::To {
                copy: true,
                ids,
                dir: Some(dir),
            } => {
                let all = self.files_of(&ids);
                self.many.picked.clear();
                // It stays until the last one is there.
                let n = self.notice.as_ref().map_or(0, |n| n.0) + 1;
                self.notice = Some((n, t.copying.into()));
                return Task::future(async move {
                    let many = all.len();
                    let go = move || {
                        let one = |p: &&PathBuf| thrust::storage::duplicate(p, &dir).is_ok();
                        all.iter().filter(one).count()
                    };
                    let done = tokio::task::spawn_blocking(go).await.unwrap_or(0);
                    let failed = many - done;
                    Msg::Many(Do::Copied { done, failed })
                });
            }
            Do::Copied { done, failed } => {
                return match failed {
                    0 => self.say(i18n::copied_files(self.settings.lang, done)),
                    _ => self.say(t.not_copied),
                };
            }
            Do::No => self.many.doomed.clear(),
            Do::Yes => return self.delete(),
            Do::Binned(all) => {
                let stay = all.iter().any(|(_, gone)| !gone);
                for (id, gone) in all {
                    self.list.binned(id, gone);
                }
                let told = match stay {
                    true => self.say(t.not_deleted),
                    false => Task::none(),
                };
                return Task::batch([told, self.changed()]);
            }
            Do::Rename(id) => {
                let name = self.list.get(id).map(|i| i.name.clone());
                self.many.renaming = name.map(|n| (id, n));
                return iced::widget::operation::focus(RENAME_BOX);
            }
            Do::Name(s) => {
                if let Some((_, name)) = &mut self.many.renaming {
                    *name = s;
                }
            }
            Do::NameIt => {
                let Some((id, typed)) = self.many.renaming.take() else {
                    return Task::none();
                };
                let Some(i) = self.list.get(id) else {
                    return Task::none();
                };
                let Some(path) = i.path.clone().filter(|_| !typed.trim().is_empty()) else {
                    return Task::none();
                };
                let to = path.with_file_name(List::named(&typed, &i.name));
                if !self.list.send(id, &to) {
                    return self.say(t.some_stay);
                }
                return self.changed();
            }
            Do::Print(id) => {
                if self.prints.remove(&id).is_none() {
                    self.prints.insert(id, String::new());
                    return iced::widget::operation::focus(view::print_box(id));
                }
            }
        }
        Task::none()
    }

    fn mark(&mut self, id: u64) {
        let on = !self.many.picked.contains(&id);
        let all: Vec<u64> = view::shown(self).into_iter().map(|i| i.id).collect();
        let at = |id: u64| all.iter().position(|x| *x == id);
        let from = self.many.last.filter(|_| self.many.keys.shift());
        let row = match (from.and_then(at), at(id)) {
            (Some(a), Some(b)) => all[a.min(b)..=a.max(b)].to_vec(),
            _ => vec![id],
        };
        for id in row {
            match on {
                true => self.many.picked.insert(id),
                false => self.many.picked.remove(&id),
            };
        }
        self.many.last = Some(id);
    }

    /// Finished files that are really still there.
    fn files_of(&self, ids: &[u64]) -> Vec<PathBuf> {
        let all = ids.iter().filter_map(|id| self.list.get(*id));
        let all = all.filter(|i| i.finished() && i.moving.is_none());
        let all = all.filter_map(|i| i.path.clone());
        all.filter(|p| p.exists()).collect()
    }

    fn act(&mut self, a: Act, mut ids: Vec<u64>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        match a {
            Act::Pause => {
                let mut fine = true;
                for id in ids {
                    fine &= self.list.pause(id);
                }
                let told = match fine {
                    true => Task::none(),
                    false => self.say(t.no_resume),
                };
                Task::batch([told, self.changed()])
            }
            Act::Resume => {
                for id in ids {
                    self.list.resume(id);
                }
                self.changed()
            }
            Act::Move | Act::Copy => {
                let copy = a == Act::Copy;
                if copy && self.files_of(&ids).is_empty() {
                    return self.say(t.file_missing);
                }
                let from = ids.first().and_then(|id| self.list.get(*id));
                let from = from.and_then(|i| Some(i.path.as_ref()?.parent()?.to_path_buf()));
                let from = from.unwrap_or_else(|| self.settings.dir.clone());
                Task::future(async move {
                    let picked = rfd::AsyncFileDialog::new().set_directory(from);
                    let picked = picked.pick_folder().await;
                    let dir = picked.map(|f| f.path().to_path_buf());
                    Msg::Many(Do::To { copy, ids, dir })
                })
            }
            Act::CopyFiles => {
                let all = self.files_of(&ids);
                let window = self.raw_window.unwrap_or(0);
                if all.is_empty() || !system::copy_files(window, &all) {
                    return self.say(t.file_missing);
                }
                self.say(t.files_copied)
            }
            Act::CopyLinks => {
                let all = ids.iter().filter_map(|id| self.list.get(*id));
                let all: Vec<&str> = all.map(|i| i.link.as_str()).collect();
                let links = all.join("\n");
                self.last_clip = links.clone(); // do not offer them back
                Task::batch([iced::clipboard::write(links), self.say(t.link_copied)])
            }
            Act::OpenWith => self.with_file(ids[0], system::open_with),
            Act::Remove => {
                // Only words in a list go; the files stay, and so do unfinished ones.
                ids.retain(|id| self.list.get(*id).is_some_and(Item::finished));
                for id in ids {
                    self.list.remove(id);
                }
                self.changed()
            }
            Act::Delete => {
                self.many.doomed = ids;
                Task::none()
            }
        }
    }

    fn delete(&mut self) -> Task<Msg> {
        let ids = std::mem::take(&mut self.many.doomed);
        if self.player.as_ref().is_some_and(|p| ids.contains(&p.item)) {
            self.stop_playing();
        }
        self.more = self.more.filter(|id| !ids.contains(id));
        let mut bins = vec![];
        for id in ids {
            self.many.picked.remove(&id);
            if self.list.get(id).is_some_and(Item::finished) {
                bins.extend(self.list.bin(id).map(|all| (id, all)));
            } else {
                self.list.remove(id);
            }
        }
        let go = Task::future(async move {
            let go = move || {
                let one = |(id, all): (u64, Vec<PathBuf>)| (id, system::to_bin(&all));
                bins.into_iter().map(one).collect()
            };
            let done = tokio::task::spawn_blocking(go).await;
            Msg::Many(Do::Binned(done.unwrap_or_default()))
        });
        Task::batch([go, self.changed()])
    }
}

// ---------------------------------------------------------------- tick boxes

/// The little square itself.
pub fn mark<'a>(k: Kit, on: bool) -> El<'a> {
    let inside: El<'a> = match on {
        true => glyph(icon::CHECK, 12.0).color(k.p.on_fill).into(),
        false => space().into(),
    };
    let (fill, edge) = match on {
        true => (k.p.fill, k.p.fill),
        false => (Color::TRANSPARENT, k.p.muted),
    };
    container(inside)
        .center(17)
        .style(style::boxed(fill, edge, 5.0))
        .into()
}

pub fn tick<'a>(app: &App, k: Kit, id: u64) -> El<'a> {
    square(k, app.many.picked.contains(&id), Do::Mark(id))
}

fn square<'a>(k: Kit, on: bool, what: Do) -> El<'a> {
    // Bigger than it looks, so that it is easy to hit.
    button(mark(k, on))
        .padding(6)
        .style(style::button_style(k.p, Kind::Quiet))
        .on_press(Msg::Many(what))
        .into()
}

/// In place of the tabs while something is ticked.
pub fn bar<'a>(app: &'a App, k: Kit, ids: &[u64]) -> El<'a> {
    let t = k.t;
    let all: Vec<&Item> = ids.iter().filter_map(|id| app.list.get(*id)).collect();
    let bytes = all.iter().map(|i| i.size.unwrap_or(i.received)).sum();
    let every = all.len() == view::shown(app).len();
    let has = |f: fn(&Item) -> bool| all.iter().any(|i| f(i));
    let press = |a| Msg::Many(Do::Act(a, None));
    let small = |c: char, words: &'static str, a: Act| -> El<'a> {
        let b = button(glyph(c, 15.0)).padding([8, 10]);
        let b = b.style(style::button_style(k.p, Kind::Quiet));
        tip(k, b.on_press(press(a)), words)
    };
    let roomy = k.room > 700.0;
    let big = |c: char, words: &'static str, kind: Kind, a: Act| -> El<'a> {
        match roomy {
            true => act(k, kind, c, words, press(a)).into(),
            false => small(c, words, a),
        }
    };
    let mut v = vec![
        tip(k, square(k, every, Do::All), t.select_all),
        text(i18n::marked(k.l, all.len()))
            .size(13)
            .font(MEDIUM)
            .into(),
        muted(k, size(bytes)),
        space::horizontal().into(),
    ];
    let done = has(Item::finished);
    if has(|i| matches!(i.status, Status::Running | Status::Queued)) {
        v.push(small(icon::PAUSE, t.pause, Act::Pause));
    }
    if has(|i| matches!(i.status, Status::Paused | Status::Problem { .. })) {
        v.push(small(icon::PLAY, t.resume, Act::Resume));
    }
    if done && system::COPIES_FILES {
        v.push(small(icon::CLIPBOARD, t.copy_file, Act::CopyFiles));
    }
    v.push(small(icon::LINK, t.copy_links, Act::CopyLinks));
    if done {
        v.push(small(icon::X, t.remove, Act::Remove));
        v.push(big(icon::COPY, t.copy_to, Kind::Quiet, Act::Copy));
    }
    v.push(big(icon::FOLDER, t.move_to, Kind::Quiet, Act::Move));
    v.push(big(icon::TRASH, t.delete, Kind::Danger, Act::Delete));
    let close = act(k, Kind::Plain, icon::CHECK, t.ready, Msg::Many(Do::Nothing));
    v.push(close.into());
    container(line(k.rtl, v).spacing(4))
        .padding(3)
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.accent, k.p.round.min(10.0)))
        .into()
}

/// "Delete 3 downloads?", above the list.
pub fn question<'a>(app: &App, k: Kit) -> Option<El<'a>> {
    let all = app.many.doomed.iter().filter_map(|id| app.list.get(*id));
    let all: Vec<&Item> = all.collect();
    let first = all.first()?;
    let name = shorten(&first.name, 40);
    let done = all.iter().filter(|i| i.finished()).count();
    let words = i18n::delete_question(k.l, all.len(), &name, done);
    let yes = act(k, Kind::Danger, icon::TRASH, k.t.delete, Msg::Many(Do::Yes));
    let no = act(k, Kind::Plain, icon::X, k.t.keep_it, Msg::Many(Do::No));
    Some(view::strip(k, words, vec![yes.into(), no.into()]))
}

// --------------------------------------------------- the actions of one download

pub fn actions<'a>(app: &'a App, k: Kit, i: &'a Item) -> El<'a> {
    let t = k.t;
    let id = i.id;
    let done = i.finished();
    let one = |c: char, words: &'static str, m: Msg| -> El<'a> {
        act(k, Kind::Quiet, c, words, m).into()
    };
    let this =
        |c: char, words: &'static str, a: Act| one(c, words, Msg::Many(Do::Act(a, Some(id))));
    let danger = |words: &'static str, m: Msg| -> El<'a> {
        act(k, Kind::Danger, icon::TRASH, words, m).into()
    };

    let mut file = vec![];
    // The first row says "Play" then.
    if done && crate::player::can_play(i) {
        file.push(one(icon::EXTERNAL, t.open, Msg::Open(id)));
    }
    if done && system::ASKS_PROGRAM && i.torrent.is_none() {
        file.push(this(icon::WINDOW, t.open_with, Act::OpenWith));
    }
    // A torrent names its files itself.
    if i.path.is_some() && i.torrent.is_none() {
        file.push(one(icon::DOCUMENT, t.rename, Msg::Many(Do::Rename(id))));
    }
    if done || i.torrent.is_none() {
        file.push(this(icon::FOLDER, t.move_to, Act::Move));
    }
    if done {
        file.push(this(icon::COPY, t.copy_to, Act::Copy));
        if system::COPIES_FILES {
            file.push(this(icon::CLIPBOARD, t.copy_file, Act::CopyFiles));
        }
    } else {
        let watch = Msg::Small(Small::Watch(id));
        file.push(one(icon::WINDOW, t.small_window, watch));
    }

    let mut link = vec![one(icon::LINK, t.copy_link, Msg::CopyLink(id))];
    match &i.torrent {
        // A browser could only give a magnet link back to us.
        None => link.push(one(icon::EXTERNAL, t.open_in_browser, Msg::Browse(id))),
        Some(_) if i.sharing.is_some() => {
            link.push(one(icon::X, t.stop_sharing, Msg::Share(id, false)))
        }
        Some(_) if done => link.push(one(icon::LINK, t.share, Msg::Share(id, true))),
        Some(_) => {}
    }
    let again = if done { t.again } else { t.start_over };
    link.push(one(icon::RESTART, again, Msg::Restart(id)));
    let prints = !i.verified && i.sha256.is_none() && i.torrent.is_none();
    if prints {
        link.push(one(icon::SHIELD, t.compare, Msg::Many(Do::Print(id))));
    }

    let last = match done {
        true => vec![
            one(icon::X, t.remove, Msg::Remove(id)),
            danger(t.delete_file, Msg::Many(Do::Act(Act::Delete, Some(id)))),
        ],
        false => vec![danger(t.cancel_delete, Msg::Remove(id))],
    };

    let group = |name: &'static str, all: Vec<El<'a>>| -> El<'a> {
        let head = container(text(name).size(12).color(k.p.muted)).padding([2, 12]);
        let mut c = column![head].spacing(1).align_x(start(k.rtl));
        for e in all {
            c = c.push(e);
        }
        c.width(Fill).into()
    };
    let groups = vec![
        group(t.file, file),
        group(t.link, link),
        group(t.in_the_list, last),
    ];
    let mut rows = column![].spacing(10).width(Fill);
    if let Some(p) = &i.path {
        rows = rows.push(place(k, p));
    }
    if let Some((_, name)) = app.many.renaming.as_ref().filter(|r| r.0 == id) {
        let save = Msg::Many(Do::NameIt);
        let input = text_input(t.file_name, name)
            .id(RENAME_BOX)
            .on_input(|s| Msg::Many(Do::Name(s)))
            .on_submit(save.clone())
            .size(14)
            .padding([7, 12])
            .style(style::input_style(k.p));
        let ok = act(k, Kind::Main, icon::CHECK, t.ready, save);
        rows = rows.push(k.flow(vec![field(k, name, input), ok.into()]));
    }
    rows = rows.push(match k.narrow || k.room < 480.0 {
        true => {
            let mut c = column![].spacing(8).width(Fill);
            for g in groups {
                c = c.push(g);
            }
            El::from(c)
        }
        false => line(k.rtl, groups).align_y(iced::Top).spacing(6).into(),
    });
    if let Some(s) = i.torrent.as_ref().filter(|s| s.shown().count() > 1) {
        rows = rows.push(view::files(k, id, s, done, crate::player::can_play(i)));
    }
    if let Some(typed) = app.prints.get(&id).filter(|_| prints) {
        let input = text_input(t.fingerprint, typed)
            .id(view::print_box(id))
            .on_input(move |s| Msg::Print(id, s))
            .on_submit(Msg::CheckPrint(id))
            .size(13)
            .padding([7, 12])
            .align_x(start(k.rtl && typed.is_empty()))
            .style(style::input_style(k.p));
        let check = act(k, Kind::Plain, icon::SHIELD, t.check, Msg::CheckPrint(id));
        rows = rows.push(k.flow(vec![field(k, typed, input), check.into()]));
    }
    container(rows)
        .padding(8)
        .style(style::boxed(k.p.raised, k.p.raised, k.p.round.min(12.0)))
        .into()
}

/// Where it lies on the disk. A path always reads from the left.
fn place<'a>(k: Kit, p: &Path) -> El<'a> {
    let dir = p.parent().unwrap_or(p).to_string_lossy().into_owned();
    let words = muted(k, shorten(&dir, name_room(k, 120.0).min(90)));
    let v = vec![glyph(icon::FOLDER, 14.0).color(k.p.muted).into(), words];
    container(wide(k, line(k.rtl, v).spacing(8)))
        .padding(iced::Padding::from([4, 12]).bottom(0))
        .into()
}
