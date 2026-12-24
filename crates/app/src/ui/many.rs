//! What can be done with downloads that are in the list, one or many at a time: the
//! tick boxes, the bar about the ticked ones, and the menu of a single one.

use crate::i18n;
use crate::list::{Item, List, Status};
use crate::pages::frame::Page;
use crate::system;
use crate::ui::field::field;
use crate::ui::small::Do as Small;
use crate::ui::style::{self, Kind, MEDIUM, glyph, icon, line, start};
use crate::ui::view::{self, Bunch, El, Kit, Row, act, muted, shorten, size, tip, wide};
use crate::{App, Msg};
use iced::keyboard::Modifiers;
use iced::widget::{button, column, container, scrollable, space, text, text_input};
use iced::{Color, Fill, Task};
use std::collections::BTreeSet;
use std::path::PathBuf;

pub const RENAME_BOX: &str = "rename";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Pause,
    Resume,
    /// Only those with a problem.
    Retry,
    /// Only those whose files are gone.
    Again,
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
    /// Tick or untick one, or a whole group. With Shift: everything up to it.
    Mark(u64),
    All,
    Nothing,
    Keys(Modifiers),
    /// One download or group. None: what is ticked.
    Act(Act, Option<u64>),
    To {
        copy: bool,
        ids: Vec<u64>,
        dir: Option<PathBuf>,
        /// They are all of this group, so its folder goes as a whole.
        group: Option<u64>,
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
    /// The files of a torrent, to choose from.
    Files(u64),
    /// Open or close a group in the list.
    Fold(u64),
    /// Show the folder of a group.
    Folder(u64),
    Ungroup(u64),
}

#[derive(Default)]
pub struct Many {
    picked: BTreeSet<u64>,
    last: Option<u64>,
    keys: Modifiers,
    /// They are deleted when the person says yes.
    pub doomed: Vec<u64>,
    pub renaming: Option<(u64, String)>,
    /// The torrent whose files are shown in its card.
    pub files: Option<u64>,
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
                    Some(id) => self.these(id),
                    None if self.page == Page::Downloads => self.marked(),
                    None => vec![],
                };
                if !ids.is_empty() {
                    let group = one.and_then(|id| self.list.group(id)).map(|g| g.id);
                    return self.act(a, ids, group);
                }
            }
            Do::To { dir: None, .. } => {}
            Do::To {
                copy: false,
                ids,
                dir: Some(dir),
                group,
            } => {
                let dir = self.inside(dir, group);
                if let Some(g) = group.filter(|g| self.has_folder(*g)) {
                    self.list.group_moves(g, &dir);
                }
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
                group,
            } => {
                let dir = self.inside(dir, group);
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
            Do::Files(id) => {
                self.many.files = (self.many.files != Some(id)).then_some(id);
            }
            Do::Fold(id) => {
                self.list.fold(id);
                self.chosen = Some(id);
                return self.save();
            }
            Do::Folder(id) => {
                let own = self.list.group(id).and_then(|g| g.dir.clone());
                if let Some(d) = own.filter(|d| d.is_dir()) {
                    let _ = open::that_detached(d);
                    return Task::none();
                }
                // They lie in several folders: the one of the first that is there.
                let first = self.files_of(&self.these(id)).into_iter().next();
                if !first.is_some_and(|p| crate::app::reveal(&p)) {
                    return self.say(t.file_missing);
                }
            }
            Do::Ungroup(id) => {
                self.list.ungroup(id);
                return self.save();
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

    /// The downloads behind an id: itself, or what can be seen of a group.
    pub fn these(&self, id: u64) -> Vec<u64> {
        if self.list.group(id).is_none() {
            return vec![id];
        }
        let mut rows = view::rows(self).into_iter();
        let all = rows.find_map(|r| match r {
            Row::Many(b) if b.g.id == id => Some(b.fit.iter().map(|i| i.id).collect()),
            _ => None,
        });
        all.unwrap_or_default()
    }

    fn has_folder(&self, group: u64) -> bool {
        self.list.group(group).is_some_and(|g| g.dir.is_some())
    }

    /// Where a group goes in that folder: its own folder comes along.
    fn inside(&self, dir: PathBuf, group: Option<u64>) -> PathBuf {
        let own = group.and_then(|g| self.list.group(g)?.dir.as_ref()?.file_name());
        own.map_or(dir.clone(), |n| dir.join(n))
    }

    fn mark(&mut self, id: u64) {
        let these = self.these(id);
        let on = !these.iter().all(|id| self.many.picked.contains(id));
        let all: Vec<u64> = view::shown(self).into_iter().map(|i| i.id).collect();
        let at = |id: &u64| all.iter().position(|x| x == id);
        let from = self.many.last.filter(|_| self.many.keys.shift());
        let from: Vec<usize> =
            from.map_or(vec![], |id| self.these(id).iter().filter_map(at).collect());
        let to = these.iter().filter_map(at);
        let row = match from.is_empty() {
            true => these,
            false => {
                let ends = from.into_iter().chain(to);
                let (a, b) = ends.fold((usize::MAX, 0), |(a, b), n| (a.min(n), b.max(n)));
                all[a..=b].to_vec()
            }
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

    fn act(&mut self, a: Act, mut ids: Vec<u64>, group: Option<u64>) -> Task<Msg> {
        let t = i18n::t(self.settings.lang);
        // With a filter or a search it may be only some of it: then its folder stays.
        let group = group.filter(|g| self.list.members(*g).len() == ids.len());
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
            Act::Resume | Act::Retry => {
                let bad = |i: &Item| matches!(i.status, Status::Problem { .. });
                if a == Act::Retry {
                    ids.retain(|id| self.list.get(*id).is_some_and(bad));
                }
                for id in ids {
                    self.list.resume(id);
                }
                self.changed()
            }
            Act::Again => {
                ids.retain(|id| self.list.get(*id).is_some_and(Item::is_gone));
                self.again(ids)
            }
            Act::Move | Act::Copy => {
                let copy = a == Act::Copy;
                if copy && self.files_of(&ids).is_empty() {
                    return self.say(t.file_missing);
                }
                let from = ids.first().and_then(|id| self.list.get(*id));
                let from = from.and_then(|i| Some(i.path.as_ref()?.parent()?.to_path_buf()));
                // Beside the folder of the group, not inside of it.
                let own = group.and_then(|g| self.list.group(g)?.dir.as_ref()?.parent());
                let from = own.map(Into::into).or(from);
                let from = from.unwrap_or_else(|| self.settings.dir.clone());
                Task::future(async move {
                    let picked = rfd::AsyncFileDialog::new().set_directory(from);
                    let picked = picked.pick_folder().await;
                    let dir = picked.map(|f| f.path().to_path_buf());
                    Msg::Many(Do::To {
                        copy,
                        ids,
                        dir,
                        group,
                    })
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
    square(k, mark(k, app.many.picked.contains(&id)), Do::Mark(id))
}

/// For a whole group. A dash: only some of it.
pub fn tick_all<'a>(app: &App, k: Kit, b: &Bunch) -> El<'a> {
    let n = b.fit.iter().filter(|i| app.many.picked.contains(&i.id));
    let sign = match n.count() {
        n if n > 0 && n < b.fit.len() => {
            let dash = container(space()).width(9).height(2);
            container(dash.style(style::boxed(k.p.on_fill, k.p.on_fill, 1.0)))
                .center(17)
                .style(style::boxed(k.p.fill, k.p.fill, 5.0))
                .into()
        }
        n => mark(k, n > 0),
    };
    square(k, sign, Do::Mark(b.g.id))
}

fn square<'a>(k: Kit, sign: El<'a>, what: Do) -> El<'a> {
    // Bigger than it looks, so that it is easy to hit.
    button(sign)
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
        tip(k, square(k, mark(k, every), Do::All), t.select_all),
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

// ---------------------------------------------------------- the menu of a download

/// One line of the menu.
fn entry<'a>(k: Kit, c: char, words: &'static str, kind: Kind, m: Msg) -> El<'a> {
    let sign = match kind {
        Kind::Danger => glyph(c, 14.0),
        _ => glyph(c, 14.0).color(k.p.muted),
    };
    let v = vec![sign.into(), text(words).size(13).into()];
    let words = container(line(k.rtl, v).spacing(11)).width(Fill);
    button(words.align_x(start(k.rtl)))
        .padding([6, 11])
        .width(Fill)
        .style(style::button_style(k.p, kind))
        .on_press(Msg::Picked(Box::new(m)))
        .into()
}

/// What can be done with it, in groups. If it is one of several ticked ones: what can be
/// done with all of them, as people know it from folders. `id` may also be a group.
pub fn menu<'a>(app: &App, k: Kit, id: u64) -> Option<El<'a>> {
    let marked = app.marked();
    let these = app.these(id);
    let group = app.list.group(id);
    // A group that is ticked alone is still that group.
    let more = marked.len() > these.len().max(1);
    let many = more && !these.is_empty() && these.iter().all(|id| marked.contains(id));
    let (groups, head) = match (group, app.list.get(id)) {
        _ if many => (
            for_many(app, k, &marked, None),
            Some(i18n::marked(k.l, marked.len())),
        ),
        (Some(g), _) => {
            let mut all = for_many(app, k, &these, Some(id));
            let e = |c, words, what| entry(k, c, words, Kind::Menu, Msg::Many(what));
            let fold = match g.open {
                true => (icon::DOWN, k.t.hide_files),
                false => (if k.rtl { icon::LEFT } else { icon::RIGHT }, k.t.show_files),
            };
            let mut first = vec![e(fold.0, fold.1, Do::Fold(id))];
            let missing = |id: &u64| app.list.get(*id).is_none_or(|i| i.missing());
            if !these.iter().all(missing) {
                first.push(e(icon::FOLDER_OPEN, k.t.open_this_folder, Do::Folder(id)));
            }
            all.insert(0, first);
            if let Some(links) = all.get_mut(3) {
                links.push(e(icon::FILE, k.t.ungroup, Do::Ungroup(id)));
            }
            (all, Some(shorten(&g.name, 28)))
        }
        (None, Some(i)) => (for_one(k, i), None),
        (None, None) => return None,
    };
    let mut c = column![].width(Fill);
    if let Some(head) = head {
        let head = text(head).size(12);
        c = c.push(container(wide(k, head.color(k.p.muted))).padding([5, 11]));
    }
    for (n, g) in groups.into_iter().filter(|g| !g.is_empty()).enumerate() {
        if n > 0 {
            let hair = container(space()).width(Fill).height(1);
            let hair = hair.style(style::boxed(k.p.border, k.p.border, 0.0));
            c = c.push(container(hair).padding([4, 8]));
        }
        for e in g {
            c = c.push(e);
        }
    }
    // In a very low window it scrolls.
    let c = scrollable(c).style(style::scroll_style(k.p));
    let c = container(c)
        .padding(5)
        .width(232)
        .max_height((app.height - 12.0).max(120.0))
        .style(style::floating(k.p));
    Some(c.into())
}

/// `who`: the group they are, or None for what is ticked.
fn for_many<'a>(app: &App, k: Kit, ids: &[u64], who: Option<u64>) -> Vec<Vec<El<'a>>> {
    let t = k.t;
    let all: Vec<&Item> = ids.iter().filter_map(|id| app.list.get(*id)).collect();
    let has = |f: fn(&Item) -> bool| all.iter().any(|i| f(i));
    let e = |c, words, a| entry(k, c, words, Kind::Menu, Msg::Many(Do::Act(a, who)));
    let done = has(|i| i.finished() && !i.missing());
    let (mut run, mut file, mut last) = (vec![], vec![], vec![]);
    if has(|i| matches!(i.status, Status::Running | Status::Queued)) {
        run.push(e(icon::PAUSE, t.pause, Act::Pause));
    }
    if has(|i| matches!(i.status, Status::Paused | Status::Problem { .. })) {
        run.push(e(icon::PLAY, t.resume, Act::Resume));
    }
    if has(Item::is_gone) {
        run.push(e(icon::RESTART, t.again, Act::Again));
    }
    if has(|i| !i.missing()) {
        file.push(e(icon::FOLDER, t.move_to, Act::Move));
    }
    if done {
        file.push(e(icon::COPY, t.copy_to, Act::Copy));
        if system::COPIES_FILES {
            file.push(e(icon::CLIPBOARD, t.copy_files, Act::CopyFiles));
        }
    }
    if has(Item::finished) {
        last.push(e(icon::X, t.remove, Act::Remove));
    }
    let link = vec![e(icon::LINK, t.copy_links, Act::CopyLinks)];
    if has(|i| !i.missing()) {
        let delete = Msg::Many(Do::Act(Act::Delete, who));
        last.push(entry(k, icon::TRASH, t.delete, Kind::Danger, delete));
    }
    vec![run, file, link, last]
}

fn for_one<'a>(k: Kit, i: &Item) -> Vec<Vec<El<'a>>> {
    let t = k.t;
    let id = i.id;
    let done = i.finished();
    let e = |c, words, m| entry(k, c, words, Kind::Menu, m);
    if i.missing() {
        let mut link = vec![e(icon::LINK, t.copy_link, Msg::CopyLink(id))];
        if i.torrent.is_none() {
            link.push(e(icon::EXTERNAL, t.open_in_browser, Msg::Browse(id)));
        }
        return vec![
            vec![e(icon::RESTART, t.again, Msg::Restart(id))],
            link,
            vec![e(icon::X, t.remove, Msg::Remove(id))],
        ];
    }
    let this = |c, words, a| entry(k, c, words, Kind::Menu, Msg::Many(Do::Act(a, Some(id))));
    let danger = |words, m| entry(k, icon::TRASH, words, Kind::Danger, m);

    let mut first = vec![];
    if crate::player::can_play(i) {
        first.push(e(icon::PLAY, t.play, Msg::Play(id, None)));
    }
    match &i.status {
        Status::Finished => {
            first.push(e(icon::EXTERNAL, t.open, Msg::Open(id)));
            if system::ASKS_PROGRAM && i.torrent.is_none() {
                first.push(this(icon::WINDOW, t.open_with, Act::OpenWith));
            }
            first.push(e(icon::FOLDER_OPEN, t.show_in_folder, Msg::Reveal(id)));
        }
        Status::Queued if i.live.is_none() => {
            first.push(e(icon::DOWNLOAD, t.start_now, Msg::StartNow(id)));
            first.push(e(icon::PAUSE, t.pause, Msg::Pause(id)));
        }
        Status::Running | Status::Queued if !i.loses_everything() => {
            first.push(e(icon::PAUSE, t.pause, Msg::Pause(id)));
        }
        Status::Paused => first.push(e(icon::DOWNLOAD, t.resume, Msg::Resume(id))),
        _ => {}
    }
    if !done {
        let watch = Msg::Small(Small::Watch(id));
        first.push(e(icon::WINDOW, t.small_window, watch));
    }

    let mut file = vec![];
    // A torrent names its files itself.
    if i.path.is_some() && i.torrent.is_none() {
        file.push(e(icon::DOCUMENT, t.rename, Msg::Many(Do::Rename(id))));
    }
    if done || i.torrent.is_none() {
        file.push(this(icon::FOLDER, t.move_to, Act::Move));
    }
    if done {
        file.push(this(icon::COPY, t.copy_to, Act::Copy));
        if system::COPIES_FILES {
            file.push(this(icon::CLIPBOARD, t.copy_file, Act::CopyFiles));
        }
    }
    if i.torrent.as_ref().is_some_and(|s| s.shown().count() > 1) {
        file.push(e(icon::CHECK, t.choose_files, Msg::Many(Do::Files(id))));
    }

    let mut link = vec![e(icon::LINK, t.copy_link, Msg::CopyLink(id))];
    match &i.torrent {
        // A browser could only give a magnet link back to us.
        None => link.push(e(icon::EXTERNAL, t.open_in_browser, Msg::Browse(id))),
        Some(_) if i.sharing.is_some() => {
            link.push(e(icon::X, t.stop_sharing, Msg::Share(id, false)))
        }
        Some(_) if done => link.push(e(icon::LINK, t.share, Msg::Share(id, true))),
        Some(_) => {}
    }
    let again = if done { t.again } else { t.start_over };
    link.push(e(icon::RESTART, again, Msg::Restart(id)));
    if wants_print(i) {
        link.push(e(icon::SHIELD, t.compare, Msg::Many(Do::Print(id))));
    }

    let last = match done {
        true => vec![
            e(icon::X, t.remove, Msg::Remove(id)),
            danger(t.delete_file, Msg::Many(Do::Act(Act::Delete, Some(id)))),
        ],
        false => vec![danger(t.cancel_delete, Msg::Remove(id))],
    };
    vec![first, file, link, last]
}

fn wants_print(i: &Item) -> bool {
    !i.verified && i.sha256.is_none() && i.torrent.is_none()
}

/// What opens inside of the card: a new name, a fingerprint, the files of a torrent.
pub fn boxes<'a>(app: &'a App, k: Kit, i: &'a Item) -> Vec<El<'a>> {
    let t = k.t;
    let id = i.id;
    let mut all = vec![];
    if let Some((_, name)) = app.many.renaming.as_ref().filter(|r| r.0 == id) {
        let save = Msg::Many(Do::NameIt);
        let input = text_input(t.file_name, name)
            .id(RENAME_BOX)
            .on_input(|s| Msg::Many(Do::Name(s)))
            .on_submit(save.clone())
            .size(14)
            .padding([7, 12])
            .style(style::input_style(k.p));
        let ok = act(k, Kind::Main, icon::CHECK, t.rename, save);
        all.push(k.flow(vec![field(k, name, input), ok.into()]));
    }
    if let Some(typed) = app.prints.get(&id).filter(|_| wants_print(i)) {
        let input = text_input(t.fingerprint, typed)
            .id(view::print_box(id))
            .on_input(move |s| Msg::Print(id, s))
            .on_submit(Msg::CheckPrint(id))
            .size(13)
            .padding([7, 12])
            .align_x(start(k.rtl && typed.is_empty()))
            .style(style::input_style(k.p));
        let check = act(k, Kind::Plain, icon::SHIELD, t.check, Msg::CheckPrint(id));
        all.push(k.flow(vec![field(k, typed, input), check.into()]));
    }
    // The side panel has room for them all the time.
    let open = k.narrow || app.many.files == Some(id);
    if let Some(s) = &i.torrent
        && open
        && s.shown().count() > 1
    {
        let files = view::files(k, id, s, i.finished(), crate::player::can_play(i));
        let look = style::boxed(k.p.raised, k.p.raised, k.p.round.min(12.0));
        all.push(container(files).padding(4).style(look).into());
    }
    all
}
