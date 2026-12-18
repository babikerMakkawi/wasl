//! The two small windows: the question before a download, and its progress.
//! There is never more than one of each, however many downloads come in.
//!
//! The download already runs while the question is open. So the size and the
//! name are the real ones, a link that works only once is not wasted, and the
//! browser gets its answer at once.

use crate::i18n;
use crate::list::{self, Item, Past, Status};
use crate::store::AskFirst;
use crate::style::{self, Kind, MEDIUM, SEMIBOLD, glyph, icon, line, start};
use crate::system::{self, After};
use crate::view::{self, El, Kit, act, muted, shorten, size, tip, wide};
use crate::{App, Msg, any_window, bar, frame, prefs};
use iced::widget::{Column, button, checkbox, column, container, scrollable, space, text};
use iced::{Fill, Size, Task, window};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thrust::hls::Quality;
use thrust::{Phase, storage};

pub const NAME_BOX: &str = "file-name";
const ASK_WIDTH: f32 = 560.0;
const MINI_WIDTH: f32 = 480.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum When {
    Line,
    At,
    Hand,
}

#[derive(Clone, Debug)]
pub enum Do {
    // The question
    Name(String),
    PickDir,
    Dir(Option<PathBuf>),
    Remember(bool),
    /// Another size of a streamed film. It is also the one for the next films.
    Quality(u32),
    /// Show or hide the choices for later.
    Later,
    When(When),
    /// Half an hour more or less.
    Clock(i16),
    Yes,
    YesToAll,
    No,
    // The progress
    Watch(u64),
    Step(i32),
    Details,
    Limit(u64, Option<u64>),
    Cancel(u64),
    /// The window's own button, or Escape.
    Shut,
}

/// What the person sees and changes before a download.
pub struct Question {
    pub id: u64,
    pub name: String,
    pub dir: PathBuf,
    pub remember: bool,
    pub later: bool,
    pub when: When,
    /// Minute of the day.
    pub clock: u16,
    free: Option<u64>,
    had: Option<Past>,
    /// Kept here: while it begins again in another size, nobody else knows.
    qualities: Arc<Vec<Quality>>,
    quality: u32,
}

impl Question {
    fn new(app: &App, i: &Item) -> Self {
        let path = i.path.clone().unwrap_or_default();
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let same = |p: &&Past| {
            p.path != path && (p.link == i.link || (Some(p.size) == i.size && p.name == i.name))
        };
        // Only a file that is really still there is worth a word.
        let had = app.history.iter().rev().filter(same);
        let had = had.take(20).find(|p| p.path.exists()).cloned();
        Question {
            id: i.id,
            name: i.name.clone(),
            free: storage::free_space(&dir),
            dir,
            remember: false,
            later: false,
            when: When::Line,
            clock: 2 * 60,
            had,
            qualities: Default::default(),
            quality: 0,
        }
    }

    /// Where it should go. The ending of the name stays: without it Windows
    /// would not know what to do with the file.
    pub fn target(&self, i: &Item) -> PathBuf {
        let name = thrust::filename::sanitize(&self.name).unwrap_or_else(|| i.name.clone());
        let ending = thrust::filename::split_ext(&i.name).1;
        let has = name.to_lowercase().ends_with(&ending.to_lowercase());
        let name = if has { name } else { name + ending };
        self.dir.join(name)
    }

    fn fits(&self, i: &Item) -> bool {
        let need = i.size.unwrap_or(0).saturating_sub(i.received);
        self.free.is_none_or(|f| f >= need)
    }

    fn height(&self, i: &Item) -> f32 {
        let mut h = 286.0;
        h += if self.later { 90.0 } else { 0.0 };
        h += if self.had.is_some() { 52.0 } else { 0.0 };
        h += if self.qualities.len() > 1 { 52.0 } else { 0.0 };
        h + if i.torrent.is_some() { -44.0 } else { 0.0 }
    }
}

/// One of the two windows, as far as the system knows it.
#[derive(Default)]
pub struct Frame {
    pub id: Option<window::Id>,
    size: Size,
}

#[derive(Default)]
pub struct Small {
    /// Downloads that wait for an answer, the oldest first.
    pub asks: Vec<u64>,
    pub question: Option<Question>,
    pub ask: Frame,
    /// The download the progress window is about.
    pub watch: Option<u64>,
    pub mini: Frame,
}

impl Frame {
    #[cfg(test)]
    pub fn size(&self) -> Size {
        self.size
    }

    /// Open, close or resize, whatever is missing.
    fn tend(&mut self, want: Option<Size>, front: bool) -> Task<Msg> {
        match (self.id, want) {
            (None, Some(size)) => {
                let (id, open) = window::open(window::Settings {
                    size,
                    resizable: false,
                    // Windows does not let us take the front from a browser, but
                    // a question nobody sees would be no question.
                    level: if front {
                        window::Level::AlwaysOnTop
                    } else {
                        window::Level::Normal
                    },
                    position: window::Position::Centered,
                    ..any_window()
                });
                (self.id, self.size) = (Some(id), size);
                open.discard()
            }
            (Some(id), None) => {
                self.id = None;
                window::close(id)
            }
            (Some(id), Some(size)) if size != self.size => {
                self.size = size;
                window::resize(id, size)
            }
            _ => Task::none(),
        }
    }
}

impl App {
    /// Should this download be asked about first?
    pub fn asks_for(&self, outside: bool) -> bool {
        match self.settings.ask {
            AskFirst::Never => false,
            AskFirst::Outside => outside,
            AskFirst::Always => true,
        }
    }

    /// After every message: the windows follow what is true.
    pub fn tend_small(&mut self) -> Task<Msg> {
        for i in self.list.items.iter_mut().filter(|i| i.asking) {
            // It failed before there was anything to ask.
            i.asking = i.path.is_some() || !matches!(i.status, Status::Problem { .. });
        }
        let list = &self.list;
        let s = &mut self.small;
        s.asks.retain(|id| list.get(*id).is_some_and(|i| i.asking));
        for i in list.items.iter().filter(|i| i.asking && i.path.is_some()) {
            if !s.asks.contains(&i.id) {
                s.asks.push(i.id);
            }
        }
        let first = s.asks.first().copied();
        if s.question.as_ref().map(|q| q.id) != first {
            let i = first.and_then(|id| self.list.get(id));
            self.small.question = i.map(|i| Question::new(self, i));
        }
        if self
            .small
            .watch
            .is_some_and(|id| self.list.get(id).is_none())
        {
            self.small.watch = None;
        }
        if let Some(q) = &mut self.small.question
            && let Some(l) = self.list.get(q.id).and_then(|i| i.live.as_ref())
            && l.then == list::Then::Keep
            && !l.progress.qualities.is_empty()
        {
            q.qualities = l.progress.qualities.clone();
            q.quality = l.progress.quality;
        }
        let zoom = self.settings.looks.zoom as f32 / 100.0;
        let item = |id| self.list.get(id);
        let ask = self.small.question.as_ref().filter(|_| !self.closing);
        let ask = ask
            .and_then(|q| Some(Size::new(ASK_WIDTH, q.height(item(q.id)?) + bar::HEIGHT) * zoom));
        let mini = self.small.watch.filter(|_| !self.closing).and_then(item);
        let mini = mini.map(|i| Size::new(MINI_WIDTH, mini_height(self, i) + bar::HEIGHT) * zoom);
        let s = &mut self.small;
        Task::batch([s.ask.tend(ask, true), s.mini.tend(mini, false)])
    }

    /// Show the progress window for a download that came from outside.
    pub fn watch_this(&mut self, id: u64) {
        if self.settings.small {
            self.small.watch = Some(id);
        }
    }

    pub fn small(&mut self, what: Do) -> Task<Msg> {
        match what {
            Do::Watch(id) => self.small.watch = Some(id),
            Do::Step(by) => {
                let all = moving(self);
                let at = all.iter().position(|id| Some(*id) == self.small.watch);
                let n = all.len() as i32;
                if n > 0 {
                    let to = at.map_or(0, |a| (a as i32 + by).rem_euclid(n));
                    self.small.watch = Some(all[to as usize]);
                }
            }
            Do::Details => {
                self.settings.details = !self.settings.details;
                return self.save();
            }
            Do::Shut => self.small.watch = None,
            Do::Cancel(id) => return self.handle(Msg::Remove(id)),
            Do::Limit(id, kb) => {
                if let Some(i) = self.list.get_mut(id) {
                    i.limit = kb;
                }
                if let Some(l) = self.own_limits.get(&id) {
                    l.set(kb.map(|kb| kb << 10));
                }
                return self.save();
            }
            Do::Dir(None) => {}
            Do::PickDir => {
                let Some(q) = &self.small.question else {
                    return Task::none();
                };
                let from = q.dir.clone();
                let pick = Task::future(async move {
                    let picked = rfd::AsyncFileDialog::new().set_directory(from);
                    let picked = picked.pick_folder().await;
                    Msg::Small(Do::Dir(picked.map(|f| f.path().to_path_buf())))
                });
                // The folder dialog must not end up behind this window.
                let down = |w| window::set_level(w, window::Level::Normal);
                let down = self.small.ask.id.map_or(Task::none(), down);
                return down.chain(pick);
            }
            Do::YesToAll => {
                let mut all = vec![self.answer()];
                for id in self.small.asks.clone() {
                    let path = self.list.get(id).and_then(|i| i.path.clone());
                    self.list.settle(id, &path.unwrap_or_default());
                    self.watch_this(id);
                }
                all.push(self.changed());
                return Task::batch(all);
            }
            Do::Yes => return self.answer(),
            Do::No => {
                let Some(id) = self.small.question.as_ref().map(|q| q.id) else {
                    return Task::none();
                };
                self.let_go(id);
                let path = self.list.get(id).and_then(|i| i.path.clone());
                self.list.never_mind(id);
                self.history.retain(|p| Some(&p.path) != path.as_ref());
                if let Some(i) = self.list.get_mut(id) {
                    i.asking = false; // it is still stopping
                }
                return self.changed();
            }
            Do::Quality(height) => {
                let Some(id) = self.small.question.as_ref().map(|q| q.id) else {
                    return Task::none();
                };
                let best = self
                    .qualities(id)
                    .first()
                    .is_none_or(|q| q.height <= height);
                // The best of this film is the best of the next one, too.
                self.settings.quality = (!best).then_some(height);
                self.list.choose_quality(id, Some(height));
                return self.changed();
            }
            // The rest is typing and choosing.
            what => {
                let Some(q) = &mut self.small.question else {
                    return Task::none();
                };
                match what {
                    Do::Name(s) => q.name = s,
                    Do::Dir(Some(d)) => {
                        q.free = storage::free_space(&d);
                        q.dir = d;
                    }
                    Do::Remember(on) => q.remember = on,
                    Do::Later => q.later = !q.later,
                    Do::When(w) => q.when = w,
                    Do::Clock(by) => q.clock = (q.clock as i16 + by).rem_euclid(1440) as u16,
                    _ => {}
                }
            }
        }
        Task::none()
    }

    /// The sizes of a streamed film, best first.
    fn qualities(&self, id: u64) -> Arc<Vec<Quality>> {
        let q = self.small.question.as_ref().filter(|q| q.id == id);
        q.map(|q| q.qualities.clone()).unwrap_or_default()
    }

    /// "Start", or "keep for later": the question is answered.
    fn answer(&mut self) -> Task<Msg> {
        let Some(q) = self.small.question.take() else {
            return Task::none();
        };
        let id = q.id;
        let Some(i) = self.list.get(id) else {
            return Task::none();
        };
        let target = q.target(i);
        if q.remember
            && let Some(kind) = list::folder_for(i.face())
        {
            self.settings.homes.insert(kind, q.dir.clone());
        }
        self.list.settle(id, &target);
        self.small.asks.retain(|a| *a != id);
        if q.later {
            let at = (q.when == When::At).then(|| system::next_time(q.clock));
            self.list.later(id, at, q.when == When::Hand);
        } else {
            self.watch_this(id);
        }
        let mut all = vec![self.changed()];
        let here = self.list.get(id).is_some_and(|i| i.finished());
        if here && self.list.running() + self.list.waiting() == 0 {
            all.push(self.all_done());
        }
        Task::batch(all)
    }
}

/// Downloads the small window can go through.
fn moving(app: &App) -> Vec<u64> {
    let busy = |i: &&Item| i.live.is_some() || Some(i.id) == app.small.watch;
    let all = app.list.items.iter().filter(busy);
    all.map(|i| i.id).collect()
}

fn kit(app: &App, width: f32) -> Kit {
    Kit {
        p: app.pal,
        t: i18n::t(app.settings.lang),
        l: app.settings.lang,
        rtl: app.rtl(),
        room: width - 40.0,
        narrow: false,
        dotted: app.settings.looks.dotted,
        air: 14,
    }
}

pub fn title(app: &App, id: window::Id) -> Option<String> {
    if app.small.ask.id == Some(id) {
        return Some(i18n::t(app.settings.lang).ask_title.into());
    }
    if app.small.mini.id == Some(id) {
        let i = app.small.watch.and_then(|w| app.list.get(w))?;
        return Some(match share(i) {
            Some(s) if !i.finished() => format!("{}% {}", (s * 100.0) as u32, i.name),
            _ => i.name.clone(),
        });
    }
    None
}

pub fn window(app: &App, id: window::Id) -> Option<El<'_>> {
    if app.small.ask.id == Some(id) {
        return Some(ask(app));
    }
    (app.small.mini.id == Some(id)).then(|| mini(app))
}

fn page<'a>(k: Kit, c: Column<'a, Msg>) -> El<'a> {
    let c = c.spacing(14).width(Fill).align_x(start(k.rtl));
    container(c)
        .padding(iced::Padding::new(20.0).top(if bar::OURS { 8.0 } else { 20.0 }))
        .width(Fill)
        .height(Fill)
        .into()
}

fn badge<'a>(k: Kit, i: &Item) -> El<'a> {
    let (symbol, tint) = style::file_type(i.face(), k.p.dark);
    let clear = iced::Color::TRANSPARENT;
    let look = style::boxed(tint.scale_alpha(0.13), clear, k.p.round.min(12.0));
    container(glyph(symbol, 20.0).color(tint))
        .center(44)
        .style(look)
        .into()
}

fn host(i: &Item) -> String {
    let u = url::Url::parse(&i.link).ok();
    let h = u.and_then(|u| u.host_str().map(str::to_string));
    h.unwrap_or_else(|| "Torrent".into())
}

fn share(i: &Item) -> Option<f64> {
    let s = i.size.filter(|s| *s > 0)?;
    Some(i.received as f64 / s as f64)
}

// ------------------------------------------------------------ the question

pub fn ask(app: &App) -> El<'_> {
    let k = kit(app, ASK_WIDTH);
    bar::under(
        app,
        k,
        bar::Of::Ask,
        k.t.ask_title,
        space().into(),
        question(app, k),
    )
}

fn question(app: &App, k: Kit) -> El<'_> {
    let t = k.t;
    let Some((q, i)) = app
        .small
        .question
        .as_ref()
        .and_then(|q| Some((q, app.list.get(q.id)?)))
    else {
        return page(k, column![]);
    };
    let say = |d: Do| Msg::Small(d);

    // What it is, and from where.
    let mut facts = vec![muted(k, i.size.map_or("…".into(), size))];
    let kind = list::folder_for(i.face());
    let (symbol, _) = style::file_type(i.face(), k.p.dark);
    if kind.is_some() {
        facts.push(muted(k, frame::kind_name(t, symbol)));
    }
    facts.push(tip(
        k,
        text(shorten(&host(i), 34)).size(13).color(k.p.muted),
        &i.link,
    ));
    let resumes = i.live.as_ref().is_none_or(|l| l.progress.can_resume);
    let note = match (i.finished(), resumes) {
        (true, _) => text(t.is_here).color(k.p.good),
        (_, false) => text(t.cannot_pause).color(k.p.warn),
        _ => text(t.head_start).color(k.p.muted),
    };
    let name: El<'_> = if i.torrent.is_some() {
        wide(k, text(shorten(&i.name, 52)).size(15).font(MEDIUM))
    } else {
        // A name may be Arabic or not; it starts where it is easy to read.
        iced::widget::text_input(t.file_name, &q.name)
            .id(NAME_BOX)
            .on_input(|s| Msg::Small(Do::Name(s)))
            .on_submit(Msg::Small(Do::Yes))
            .size(15)
            .padding([9, 12])
            .style(style::input_style(k.p))
            .into()
    };
    let words = column![name, view::facts(k, facts), note.size(13)]
        .spacing(7)
        .width(Fill)
        .align_x(start(k.rtl));
    let head = line(k.rtl, vec![badge(k, i), words.into()])
        .spacing(14)
        .align_y(iced::Top);
    let mut c = column![head];

    if let Some(p) = &q.had {
        let parts = vec![
            glyph(icon::CHECK, 15.0).color(k.p.accent).into(),
            wide(k, text(t.had_before).size(13)),
            act(
                k,
                Kind::Plain,
                icon::EXTERNAL,
                t.open,
                Msg::OpenPast(p.path.clone()),
            )
            .into(),
        ];
        let look = style::boxed(k.p.accent_soft, k.p.accent_soft, k.p.round.min(12.0));
        c = c.push(
            container(line(k.rtl, parts).spacing(9))
                .padding([4, 12])
                .width(Fill)
                .style(look),
        );
    }

    if q.qualities.len() > 1 {
        let names = q.qualities.iter().take(6);
        let all: Vec<(u32, String)> = names
            .map(|q| (q.height, format!("{}p", q.height)))
            .collect();
        let all: Vec<(u32, &str)> = all.iter().map(|(h, n)| (*h, n.as_str())).collect();
        let pills = prefs::pills(k, q.quality, &all, |h| Msg::Small(Do::Quality(h)));
        let parts = vec![muted(k, t.quality), pills];
        c = c.push(line(k.rtl, parts).spacing(12));
    }

    // Where it goes.
    let dir = q.dir.display().to_string();
    let free = match q.free {
        Some(_) if !q.fits(i) => text(t.no_room).size(13).color(k.p.bad).into(),
        Some(f) => muted(k, i18n::free(k.l, &size(f))),
        None => space().into(),
    };
    let place = vec![
        glyph(icon::FOLDER_OPEN, 16.0).color(k.p.accent).into(),
        tip_owned(k, text(shorten(&dir, 44)).size(14), dir),
        space::horizontal().into(),
        act(
            k,
            Kind::Plain,
            icon::FOLDER_OPEN,
            t.change,
            say(Do::PickDir),
        )
        .into(),
    ];
    let mut save = column![
        line(
            k.rtl,
            vec![muted(k, t.save_in), space::horizontal().into(), free]
        ),
        container(line(k.rtl, place).spacing(10))
            .padding([8, 12])
            .width(Fill)
            .style(style::boxed(k.p.raised, k.p.border, k.p.round.min(12.0))),
    ]
    .spacing(7)
    .align_x(start(k.rtl));
    if kind.is_some() {
        let words = i18n::always_here(k.l, frame::kind_name(t, symbol));
        save = save.push(tick(k, q.remember, words, |on| {
            Msg::Small(Do::Remember(on))
        }));
    }
    c = c.push(save);

    if q.later {
        let all = [
            (When::Line, t.in_line),
            (When::At, t.at_time),
            (When::Hand, t.by_hand),
        ];
        let pills = prefs::pills(k, q.when, &all, |w| Msg::Small(Do::When(w)));
        let below: El<'_> = if q.when == When::At {
            let step = |s: &'static str, by| -> El<'_> {
                button(text(s).size(15).font(SEMIBOLD))
                    .padding([3, 11])
                    .style(style::button_style(k.p, Kind::Plain))
                    .on_press(Msg::Small(Do::Clock(by)))
                    .into()
            };
            let time = format!("{:02}:{:02}", q.clock / 60, q.clock % 60);
            let clock = line(
                false,
                vec![
                    step("−", -30),
                    text(time).size(16).font(SEMIBOLD).into(),
                    step("+", 30),
                ],
            );
            line(k.rtl, vec![clock.spacing(10).into(), muted(k, t.pc_on)])
                .spacing(14)
                .into()
        } else {
            space().height(30).into()
        };
        c = c.push(column![pills, below].spacing(10).align_x(start(k.rtl)));
    }

    // The answers. The one most people want is the strong one.
    let more = app.small.asks.len().saturating_sub(1);
    let yes = if q.later {
        act(k, Kind::Main, icon::CLOCK, t.keep, say(Do::Yes))
    } else {
        act(k, Kind::Main, icon::DOWNLOAD, t.start, say(Do::Yes))
    };
    let mut v = vec![yes.into()];
    if q.later {
        v.push(act(k, Kind::Plain, icon::PLAY, t.now_instead, say(Do::Later)).into());
    } else {
        if more > 0 {
            v.push(act(k, Kind::Plain, icon::CHECK, t.start_all, say(Do::YesToAll)).into());
        }
        if !i.finished() {
            v.push(act(k, Kind::Plain, icon::CLOCK, t.later, say(Do::Later)).into());
        }
    }
    v.push(space::horizontal().into());
    if more > 0 {
        v.push(muted(k, i18n::more_waiting(k.l, more)));
    }
    v.push(act(k, Kind::Quiet, icon::X, t.cancel, say(Do::No)).into());
    c = c.push(space::vertical()).push(line(k.rtl, v).spacing(8));
    page(k, c)
}

/// A box to tick, with its words on the right side of it in both languages.
fn tick<'a>(k: Kit, on: bool, words: String, msg: fn(bool) -> Msg) -> El<'a> {
    let words = button(text(words).size(13).color(k.p.muted))
        .padding([2, 0])
        .style(|_, _| button::Style::default())
        .on_press(msg(!on));
    line(
        k.rtl,
        vec![checkbox(on).on_toggle(msg).size(17).into(), words.into()],
    )
    .spacing(8)
    .into()
}

/// Like `tip`, for words that were just made.
fn tip_owned<'a>(k: Kit, what: impl Into<El<'a>>, words: String) -> El<'a> {
    let words = container(text(words).size(12).color(k.p.text))
        .max_width(480)
        .padding([6, 10])
        .style(style::boxed(k.p.raised, k.p.border, 8.0));
    iced::widget::tooltip(what, words, iced::widget::tooltip::Position::Bottom)
        .gap(6)
        .into()
}

// ------------------------------------------------------------ the progress

fn has_lanes(i: &Item) -> bool {
    i.live
        .as_ref()
        .is_some_and(|l| !l.progress.lanes.is_empty())
}

fn mini_height(app: &App, i: &Item) -> f32 {
    match &i.status {
        Status::Problem { .. } => 278.0,
        Status::Finished => 166.0,
        _ if !app.settings.details => 286.0,
        _ if i.torrent.is_some() => 338.0,
        _ => 558.0,
    }
}

pub fn mini(app: &App) -> El<'_> {
    let k = kit(app, MINI_WIDTH);
    bar::under(
        app,
        k,
        bar::Of::Mini,
        k.t.app,
        space().into(),
        progress(app, k),
    )
}

fn progress(app: &App, k: Kit) -> El<'_> {
    let t = k.t;
    let Some(i) = app.small.watch.and_then(|id| app.list.get(id)) else {
        return page(k, column![]);
    };
    let say = |d: Do| Msg::Small(d);
    let id = i.id;

    let mut head = vec![
        badge(k, i),
        column![
            tip(k, text(shorten(&i.name, 36)).size(15).font(MEDIUM), &i.name),
            tip(
                k,
                text(shorten(&host(i), 40)).size(13).color(k.p.muted),
                &i.link
            ),
        ]
        .spacing(4)
        .width(Fill)
        .align_x(start(k.rtl))
        .into(),
    ];
    if let Some(s) = share(i).filter(|_| !i.finished()) {
        let n = text(format!("{}%", (s * 100.0) as u32));
        head.push(n.size(24).font(SEMIBOLD).color(k.p.accent).into());
    }
    let mut c = column![line(k.rtl, head).spacing(14)];
    let plain = |c, s, m| -> El<'_> { act(k, Kind::Plain, c, s, m).into() };
    let shut = || -> El<'_> { act(k, Kind::Quiet, icon::X, t.close, Msg::Small(Do::Shut)).into() };

    if i.finished() {
        let buttons = vec![
            act(k, Kind::Main, icon::EXTERNAL, t.open, Msg::Open(id)).into(),
            plain(icon::FOLDER_OPEN, t.show_in_folder, Msg::Reveal(id)),
            space::horizontal().into(),
            shut(),
        ];
        c = c
            .push(view::state_line(app, k, i))
            .push(space::vertical())
            .push(line(k.rtl, buttons).spacing(8));
        return page(k, c);
    }
    if let Status::Problem { code, text } = &i.status {
        c = c
            .push(view::progress_bar(k, i))
            .push(view::problem(app, k, i, code, text))
            .push(space::vertical())
            .push(line(k.rtl, vec![space::horizontal().into(), shut()]));
        return page(k, c);
    }

    c = c.push(view::progress_bar(k, i));
    let live = i.live.as_ref().map(|l| &l.progress);
    let fast = live.filter(|p| p.phase == Phase::Downloading);
    let dash = || muted(k, "…");
    let state: El<'_> = match fast {
        Some(_) if i.status == Status::Running => {
            text(t.downloading).size(13).color(k.p.accent).into()
        }
        _ => view::state_line(app, k, i),
    };
    let resumes = match live {
        Some(p) if p.path.is_some() && !p.can_resume => text(t.no).size(13).color(k.p.warn),
        _ => text(t.yes).size(13).color(k.p.good),
    };
    let speed = |p: &thrust::Progress| text(format!("{}/s", size(p.speed as u64))).size(13);
    let rows = [
        (t.status, state),
        (t.got, view::amount(k, i)),
        (t.speed, fast.map_or_else(dash, |p| speed(p).into())),
        (
            t.time_left,
            fast.and_then(|p| p.seconds_left)
                .map_or_else(dash, |s| muted(k, i18n::left(k.l, s))),
        ),
        (t.pausable, resumes.into()),
    ];
    let rows = rows.map(|(name, value)| -> El<'_> {
        let name = container(muted(k, name)).width(150).align_x(start(k.rtl));
        line(k.rtl, vec![name.into(), value]).into()
    });
    c = c.push(
        Column::with_children(rows)
            .spacing(7)
            .align_x(start(k.rtl))
            .width(Fill),
    );

    let mut buttons = vec![];
    match i.status {
        Status::Paused => {
            let b = act(k, Kind::Main, icon::PLAY, t.resume, Msg::Resume(id));
            buttons.push(b.into());
        }
        Status::Queued if i.live.is_none() && i.moving.is_none() => {
            buttons.push(plain(icon::PLAY, t.start_now, Msg::StartNow(id)));
        }
        _ if !i.loses_everything() => {
            buttons.push(plain(icon::PAUSE, t.pause, Msg::Pause(id)));
        }
        _ => {}
    }
    let cancel = act(k, Kind::Danger, icon::X, t.cancel, say(Do::Cancel(id)));
    buttons.push(cancel.into());
    if crate::player::can_play(i) {
        buttons.push(plain(icon::PLAY, t.play, Msg::Play(id, None)));
    }
    buttons.push(space::horizontal().into());
    let n = moving(app).len();
    if n > 1 {
        let at = moving(app).iter().position(|m| *m == id).unwrap_or(0) + 1;
        let arrow = |s: &'static str, by| -> El<'_> {
            button(text(s).size(15))
                .padding([4, 9])
                .style(style::button_style(k.p, Kind::Quiet))
                .on_press(Msg::Small(Do::Step(by)))
                .into()
        };
        let parts = vec![
            arrow("‹", -1),
            muted(k, format!("{at} / {n}")),
            arrow("›", 1),
        ];
        buttons.push(line(false, parts).into());
    }
    let (sign, words) = if app.settings.details {
        (icon::MORE, t.fewer_details)
    } else {
        (icon::MORE, t.more_details)
    };
    buttons.push(act(k, Kind::Quiet, sign, words, say(Do::Details)).into());
    c = c.push(line(k.rtl, buttons).spacing(6));
    if app.settings.details {
        c = c.push(details(app, k, i));
    }
    page(k, c)
}

/// The lower half: connections, a limit for this one, what comes afterwards.
fn details<'a>(app: &'a App, k: Kit, i: &'a Item) -> El<'a> {
    let t = k.t;
    let mut c = column![].spacing(12).width(Fill).align_x(start(k.rtl));
    if i.torrent.is_none() {
        let lanes = i.live.iter().flat_map(|l| &l.progress.lanes);
        let rows = lanes.enumerate().map(|(n, l)| lane(k, n, l));
        let rows = Column::with_children(rows)
            .spacing(6)
            .padding(iced::Padding::ZERO.right(12));
        let inside: El<'a> = if has_lanes(i) {
            scrollable(rows).style(style::scroll_style(k.p)).into()
        } else {
            muted(k, t.connecting)
        };
        c = c.push(
            container(inside)
                .padding([10, 12])
                .height(142)
                .width(Fill)
                .style(style::boxed(k.p.card, k.p.border, k.p.round.min(12.0))),
        );
        let id = i.id;
        let all = [
            (None, t.off),
            (Some(512), "512 KB/s"),
            (Some(1024), "1 MB/s"),
            (Some(5120), "5 MB/s"),
        ];
        let limit = prefs::pills(k, i.limit, &all, |v| Msg::Small(Do::Limit(id, v)));
        c = c.push(
            column![muted(k, t.this_limit), limit]
                .spacing(5)
                .align_x(start(k.rtl)),
        );
    }
    let after = [
        (After::Nothing, t.nothing),
        (After::Sleep, t.sleep),
        (After::ShutDown, t.shut_down),
    ];
    let after = prefs::pills(k, app.after, &after, Msg::SetAfter);
    c.push(
        column![muted(k, t.after_all), after]
            .spacing(5)
            .align_x(start(k.rtl)),
    )
    .into()
}

/// One connection: its number, how far it is in its own part, and its speed.
fn lane<'a>(k: Kit, n: usize, l: &thrust::Lane) -> El<'a> {
    let part = (l.to - l.from).max(1) as f32;
    let share = (l.at - l.from) as f32 / part;
    let track = if k.dotted { k.p.border } else { k.p.raised };
    let color = if l.stalled { k.p.warn } else { k.p.accent };
    let bar = style::Bar::new("", Some(share), color, track, k.rtl, k.dotted);
    let cell = |s: String, w: f32| -> El<'a> {
        container(text(s).size(12).color(k.p.muted))
            .width(w)
            .align_x(start(k.rtl))
            .into()
    };
    let state = match &l.host {
        None => k.t.knocking.to_string(),
        Some(_) if l.stalled => k.t.stuck.to_string(),
        Some(_) => format!("{}/s", size(l.speed as u64)),
    };
    line(
        k.rtl,
        vec![
            cell((n + 1).to_string(), 18.0),
            container(bar).width(Fill).into(),
            cell(size(l.at - l.from), 66.0),
            cell(state, 78.0),
        ],
    )
    .spacing(10)
    .into()
}
