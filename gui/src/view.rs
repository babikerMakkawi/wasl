//! The parts of the window that every template uses: the cards, the paste
//! box, strips, tabs and the footer.

use crate::i18n::{self, Lang, T};
use crate::list::{Item, Status};
use crate::look::{Motion, Template};
use crate::small::Do;
use crate::style::{self, Bar, Kind, MEDIUM, Palette, SEMIBOLD, glyph, icon, line, start};
use crate::system::After;
use crate::{App, Filter, Msg, PASTE_BOX, SEARCH_BOX};
use iced::widget::{
    Column, button, column, container, image, scrollable, space, text, text_input, tooltip,
};
use iced::{Center, Color, Element, Fill};
use thrust::Phase;

pub const CARDS: &str = "cards";
pub type El<'a> = Element<'a, Msg>;

/// Like Windows Explorer: 1 KB is 1024 bytes.
pub fn size(bytes: u64) -> String {
    let mut v = bytes as f64;
    let mut unit = "B";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1000.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    match v {
        v if unit == "B" || v >= 100.0 => format!("{v:.0} {unit}"),
        v if v >= 10.0 => format!("{v:.1} {unit}"),
        v => format!("{v:.2} {unit}"),
    }
}

/// Cut the middle, so the start and the file ending stay readable.
pub fn shorten(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max || max < 8 {
        return s.to_string();
    }
    let tail = (max / 3).min(14);
    let head: String = s.chars().take(max - tail - 1).collect();
    let tail: String = s.chars().skip(n - tail).collect();
    format!("{head}…{tail}")
}

/// What every part needs to know.
#[derive(Clone, Copy)]
pub struct Kit {
    pub p: Palette,
    pub t: &'static T,
    pub l: Lang,
    pub rtl: bool,
    /// Width of a card, to know how much of a name fits.
    pub room: f32,
    /// Buttons below each other instead of side by side.
    pub narrow: bool,
    pub dotted: bool,
    /// Space inside a card.
    pub air: u16,
}

impl Kit {
    /// Side by side, or below each other where it is narrow.
    fn flow<'a>(self, v: Vec<El<'a>>) -> El<'a> {
        if self.narrow {
            let mut c = column![].spacing(6).width(Fill).align_x(start(self.rtl));
            for e in v {
                c = c.push(e);
            }
            c.into()
        } else {
            line(self.rtl, v).spacing(6).into()
        }
    }
}

/// Everything that wants an answer, above the list.
pub fn strips<'a>(app: &'a App, k: Kit, page: Column<'a, Msg>) -> Column<'a, Msg> {
    let mut page = page;
    if app.ask_close {
        page = page.push(close_question(k));
    }
    if let Some(n) = app.countdown {
        let words = i18n::soon(k.l, app.after == After::Sleep, n);
        page = page.push(strip(
            k,
            words,
            vec![act(k, Kind::Plain, icon::X, k.t.cancel, Msg::StopCountdown).into()],
        ));
    }
    if !app.offer.is_empty() {
        page = page.push(offer(app, k));
    }
    page
}

/// The downloads to show: what runs now comes first, then the newest.
pub fn shown(app: &App) -> Vec<&Item> {
    let want = app.search.trim().to_lowercase();
    let (now, rest): (Vec<&Item>, Vec<&Item>) = app
        .list
        .items
        .iter()
        .rev()
        .filter(|i| app.filter.fits(&i.status))
        .filter(|i| {
            app.kind
                .is_none_or(|k| style::file_type(i.face(), true).0 == k)
        })
        .filter(|i| i.name.to_lowercase().contains(&want) || i.link.contains(&want))
        .partition(|i| i.live.is_some());
    now.into_iter().chain(rest).collect()
}

/// A page that scrolls. The bar is on the right in both languages.
pub fn scroll<'a>(k: Kit, e: impl Into<El<'a>>) -> El<'a> {
    let room = iced::Padding::ZERO.bottom(14).right(14);
    let bar = scrollable::Scrollbar::default().width(8).scroller_width(8);
    scrollable(container(e).padding(room))
        .id(CARDS)
        .height(Fill)
        .width(Fill)
        .direction(scrollable::Direction::Vertical(bar))
        .style(style::scroll_style(k.p))
        .into()
}

// ------------------------------------------------------------- small parts

pub fn act<'a>(
    k: Kit,
    kind: Kind,
    icon: char,
    label: &'a str,
    msg: Msg,
) -> button::Button<'a, Msg> {
    let inner = line(
        k.rtl,
        vec![
            glyph(icon, 14.0).into(),
            text(label).size(13).font(MEDIUM).into(),
        ],
    )
    .spacing(7);
    button(inner)
        .padding([7, 12])
        .style(style::button_style(k.p, kind))
        .on_press(msg)
}

pub fn tip<'a>(k: Kit, what: impl Into<El<'a>>, words: &'a str) -> El<'a> {
    tooltip(
        what,
        container(text(words).size(12).color(k.p.text))
            .max_width(520)
            .padding([6, 10])
            .style(style::boxed(k.p.raised, k.p.border, 8.0)),
        tooltip::Position::Bottom,
    )
    .gap(6)
    .into()
}

pub fn muted<'a>(k: Kit, s: impl text::IntoFragment<'a>) -> El<'a> {
    text(s).size(13).color(k.p.muted).into()
}

/// A text that takes the whole width and starts on the right side in Arabic.
/// The box does the aligning: iced 0.14 misplaces Arabic text that is itself
/// aligned or centred in a wider space.
pub fn wide<'a>(k: Kit, t: text::Text<'a>) -> El<'a> {
    container(t).width(Fill).align_x(start(k.rtl)).into()
}

/// "a · b · c", each in its own box so numbers keep their order in Arabic.
pub fn facts<'a>(k: Kit, parts: Vec<El<'a>>) -> El<'a> {
    let mut v: Vec<El<'a>> = vec![];
    for p in parts {
        if !v.is_empty() {
            v.push(muted(k, "·"));
        }
        v.push(p);
    }
    line(k.rtl, v).spacing(7).into()
}

// -------------------------------------------------------------------- top

pub fn paste_row(app: &App, k: Kit) -> El<'_> {
    // A link itself always reads from the left.
    let right = k.rtl && app.paste.is_empty();
    let input = text_input(k.t.paste, &app.paste)
        .id(PASTE_BOX)
        .on_input(Msg::Typed)
        .on_paste(Msg::PastedInBox)
        .on_submit(Msg::Submit)
        .size(16)
        .padding([13, 16])
        .align_x(start(right))
        .style(style::input_style(k.p));
    let go = button(
        line(
            k.rtl,
            vec![
                glyph(icon::DOWNLOAD, 17.0).into(),
                text(k.t.download).size(15).font(SEMIBOLD).into(),
            ],
        )
        .spacing(9),
    )
    .padding([13, 22])
    .style(style::button_style(k.p, Kind::Main))
    .on_press(Msg::Submit);
    line(k.rtl, vec![input.into(), go.into()])
        .spacing(10)
        .into()
}

fn offer(app: &App, k: Kit) -> El<'_> {
    let first = app.offer.first().map_or("", |s| s);
    let mut name = shorten(&crate::list::name_of(first), name_room(k, 420.0));
    if app.offer.len() > 1 {
        name += &format!("  +{}", app.offer.len() - 1);
    }
    let close = button(glyph(icon::X, 14.0))
        .padding(8)
        .style(style::button_style(k.p, Kind::Quiet))
        .on_press(Msg::DropOffer);
    let label = text(k.t.copied_link)
        .size(13)
        .color(k.p.accent)
        .font(MEDIUM);
    container(
        line(
            k.rtl,
            vec![
                glyph(icon::LINK, 15.0).color(k.p.accent).into(),
                label.into(),
                tip(k, text(name).size(13), first),
                space::horizontal().into(),
                act(k, Kind::Main, icon::DOWNLOAD, k.t.download, Msg::TakeOffer).into(),
                close.into(),
            ],
        )
        .spacing(9),
    )
    .padding([7, 12])
    .style(style::boxed(
        k.p.accent_soft,
        k.p.accent_soft,
        k.p.round.min(14.0),
    ))
    .into()
}

fn close_question<'a>(k: Kit) -> El<'a> {
    let buttons = vec![
        act(k, Kind::Plain, icon::CHECK, k.t.keep_open, Msg::KeepOpen).into(),
        act(k, Kind::Danger, icon::X, k.t.close_anyway, Msg::CloseAnyway).into(),
    ];
    strip(k, k.t.ask_close.to_string(), buttons)
}

/// Something that needs an answer, as a strip in the window, not a pop-up.
fn strip<'a>(k: Kit, words: String, buttons: Vec<El<'a>>) -> El<'a> {
    let mut v = vec![
        glyph(icon::ALERT, 17.0).color(k.p.warn).into(),
        wide(k, text(words).size(14)),
    ];
    v.extend(buttons);
    container(line(k.rtl, v).spacing(10))
        .padding([10, 14])
        .style(style::boxed(k.p.warn_soft, k.p.warn, k.p.round.min(14.0)))
        .into()
}

pub fn tabs(app: &App, k: Kit) -> El<'_> {
    let tab = |f: Filter, name: &'static str| -> El<'_> {
        let n = app.list.items.iter().filter(|i| f.fits(&i.status)).count();
        let kind = if app.filter == f {
            Kind::Chosen
        } else {
            Kind::Quiet
        };
        button(
            line(
                k.rtl,
                vec![
                    text(name).size(13).font(MEDIUM).into(),
                    text(n).size(12).into(),
                ],
            )
            .spacing(7),
        )
        .padding([7, 12])
        .style(style::button_style(k.p, kind))
        .on_press(Msg::Show(f))
        .into()
    };
    let mut v = vec![
        tab(Filter::All, k.t.all),
        tab(Filter::Downloading, k.t.downloading),
        tab(Filter::Finished, k.t.finished),
        tab(Filter::Problems, k.t.problems),
        space::horizontal().into(),
    ];
    let has = |f: fn(&Item) -> bool| app.list.items.iter().any(f);
    if has(|i| matches!(i.status, Status::Running | Status::Queued)) {
        v.push(act(k, Kind::Quiet, icon::PAUSE, k.t.pause_all, Msg::PauseAll).into());
    }
    if has(|i| i.status == Status::Paused) {
        v.push(act(k, Kind::Quiet, icon::PLAY, k.t.resume_all, Msg::ResumeAll).into());
    }
    // As many as fit beside the five tabs and the search box.
    let others = (v.len() - 5) as f32;
    if has(Item::finished) && k.room > 600.0 + 110.0 * others {
        let b = act(
            k,
            Kind::Quiet,
            icon::CHECK,
            k.t.clear_finished,
            Msg::ClearFinished,
        );
        v.push(b.into());
    }
    let search = text_input(k.t.search, &app.search)
        .id(SEARCH_BOX)
        .on_input(Msg::Search)
        .size(13)
        .padding([7, 12])
        .width(if k.room > 860.0 { 180 } else { 110 })
        .align_x(start(k.rtl))
        .style(style::input_style(k.p));
    v.push(search.into());
    line(k.rtl, v).spacing(4).into()
}

// ------------------------------------------------------------------ cards

/// How many letters of a name fit, when `taken` pixels are used by others.
fn name_room(k: Kit, taken: f32) -> usize {
    ((k.room - taken) / 8.2).max(12.0) as usize
}

/// Is the window high enough to show the middle of the galaxy above the words?
pub fn sky(app: &App) -> bool {
    app.height >= 780.0
}

pub fn cards(app: &App, k: Kit) -> El<'_> {
    let empty = |title, body: Option<&'static str>, hint: Option<&'static str>| -> El<'_> {
        let logo = image(app.logo.clone()).width(64).height(64);
        let mut c: Column<'_, Msg> = column![]
            .push((app.height >= 640.0).then_some(logo))
            .push(text(title).size(19).font(SEMIBOLD))
            .spacing(12)
            .align_x(Center);
        if let Some(b) = body {
            c = c.push(text(b).size(14).color(k.p.muted));
        }
        if let Some(h) = hint {
            c = c.push(
                container(text(h).size(13).color(k.p.muted))
                    .padding([6, 12])
                    .style(style::boxed(k.p.raised, k.p.border, 8.0)),
            );
        }
        // In the middle of a galaxy, words need a ground of their own.
        let looks = &app.settings.looks;
        let over = matches!(looks.template, Template::Strand | Template::DeepField);
        if !over || looks.motion == Motion::Off || !app.list.items.is_empty() {
            return container(c).center(Fill).into();
        }
        let ground = style::boxed(k.p.back.scale_alpha(0.82), k.p.border, k.p.round + 8.0);
        let words = container(c).padding([18, 34]).style(ground);
        // The bright middle of the galaxy stays free, if there is room.
        match sky(app) {
            true => container(words)
                .center_x(Fill)
                .align_bottom(Fill)
                .padding(iced::Padding::ZERO.bottom(26))
                .into(),
            false => container(words).center(Fill).into(),
        }
    };
    if app.list.items.is_empty() {
        return empty(k.t.empty_title, Some(k.t.empty_body), Some(k.t.empty_hint));
    }
    let shown = shown(app);
    if shown.is_empty() {
        let title = if app.search.trim().is_empty() {
            k.t.nothing_here
        } else {
            k.t.nothing_found
        };
        return empty(title, None, None);
    }
    let all = iced::widget::keyed_column(shown.into_iter().map(|i| (i.id, card(app, k, i))));
    scroll(k, all.spacing(if k.air < 10 { 6 } else { 10 }))
}

pub fn card<'a>(app: &'a App, k: Kit, i: &'a Item) -> El<'a> {
    let (symbol, tint) = style::file_type(i.face(), k.p.dark);
    let badge = container(glyph(symbol, 20.0).color(tint))
        .center(44)
        .style(style::boxed(
            tint.scale_alpha(0.13),
            Color::TRANSPARENT,
            k.p.round.min(12.0),
        ));
    let short = shorten(&i.name, name_room(k, 420.0));
    let cut = short != i.name;
    let name = text(short).size(15).font(MEDIUM);
    let name: El<'_> = if cut {
        tip(k, name, &i.name)
    } else {
        name.into()
    };

    let mut middle = column![name].spacing(8).align_x(start(k.rtl)).width(Fill);
    if !i.finished() && !(matches!(i.status, Status::Problem { .. }) && i.received == 0) {
        middle = middle.push(progress_bar(k, i));
    }
    if !matches!(i.status, Status::Problem { .. }) {
        middle = middle.push(state_line(app, k, i));
    } else if i.received > 0 {
        middle = middle.push(facts(k, vec![amount(k, i)]));
    }

    let top = line(
        k.rtl,
        vec![badge.into(), middle.into(), main_buttons(app, k, i)],
    )
    .spacing(14);
    let mut all = column![top].spacing(12);
    if let Status::Problem { code, text } = &i.status {
        all = all.push(problem(app, k, i, code, text));
    }
    if let Some(e) = lost(k, i) {
        all = all.push(e);
    }
    if app.more == Some(i.id) {
        all = all.push(more_row(app, k, i));
    }
    container(all)
        .padding([k.air, 14])
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.border, k.p.round))
        .into()
}

pub fn progress_bar<'a>(k: Kit, i: &Item) -> El<'a> {
    let waiting = i
        .live
        .as_ref()
        .is_some_and(|l| l.progress.phase == Phase::WaitingForInternet);
    let color = match i.status {
        Status::Running if waiting => k.p.warn,
        Status::Running => k.p.accent,
        Status::Problem { .. } => k.p.bad,
        Status::Finished => k.p.good,
        _ => k.p.muted,
    };
    let share = i
        .size
        .filter(|s| *s > 0)
        .map(|s| i.received as f32 / s as f32);
    let track = if k.dotted { k.p.border } else { k.p.raised };
    Bar::new(&i.map, share, color, track, k.rtl, k.dotted).into()
}

/// "1.2 GB of 6.0 GB"
pub fn amount<'a>(k: Kit, i: &Item) -> El<'a> {
    match i.size {
        Some(s) if !i.finished() => line(
            k.rtl,
            vec![
                muted(k, size(i.received)),
                muted(k, i18n::of(k.l)),
                muted(k, size(s)),
            ],
        )
        .spacing(4)
        .into(),
        _ => muted(k, size(i.received)),
    }
}

pub fn state_line<'a>(app: &App, k: Kit, i: &'a Item) -> El<'a> {
    let t = k.t;
    let word = |icon: char, s: &'a str, c: Color| -> El<'a> {
        line(
            k.rtl,
            vec![
                glyph(icon, 14.0).color(c).into(),
                text(s).size(13).color(c).font(MEDIUM).into(),
            ],
        )
        .spacing(6)
        .into()
    };
    let has = i.received > 0 || i.size.is_some();
    let with_amount = |first: El<'a>| {
        let mut v = vec![first];
        if has {
            v.push(amount(k, i));
        }
        facts(k, v)
    };
    match &i.status {
        _ if i.moving.is_some() => with_amount(muted(k, t.moving)),
        Status::Queued => with_amount(match app.settings.hours {
            _ if i.at.is_some() => muted(k, i18n::starts_at(k.l, i.at.unwrap_or(0))),
            Some((from, _)) if !app.open_hours() => muted(k, i18n::waits_until(k.l, from)),
            _ => muted(k, t.queued),
        }),
        Status::Paused => with_amount(word(icon::PAUSE, t.paused, k.p.muted)),
        Status::Finished => {
            let mut v = vec![word(icon::CHECK, t.done, k.p.good)];
            if app.checking.contains(&i.id) {
                v.push(muted(k, t.comparing));
            } else if i.verified {
                // In a narrow card the shield has to say it alone.
                let alone = i.sharing.is_none();
                v.push(if alone && (k.room > 640.0 || k.narrow) {
                    word(icon::SHIELD, t.verified, k.p.good)
                } else {
                    tip(k, glyph(icon::SHIELD, 14.0).color(k.p.good), t.verified)
                });
            }
            v.push(amount(k, i));
            if let Some(l) = i.sharing.as_ref() {
                let p = &l.progress;
                let first = if p.phase == Phase::Sharing {
                    t.sharing
                } else {
                    t.checking
                };
                v.push(word(icon::LINK, first, k.p.accent));
                let given = i.torrent.as_ref().map_or(0, |s| s.given);
                v.push(muted(k, i18n::gave(k.l, &size(given))));
                return facts(k, v);
            }
            // Beside the fingerprint and two buttons it needs a wide card.
            if let Some(at) = i.finished_at.filter(|_| k.room > 800.0) {
                let secs = crate::list::now().saturating_sub(at);
                v.push(muted(k, i18n::ago(k.l, secs)));
            }
            facts(k, v)
        }
        Status::Running | Status::Problem { .. } => {
            let Some(p) = i.live.as_ref().map(|l| &l.progress) else {
                return muted(k, t.connecting);
            };
            match p.phase {
                Phase::Connecting => with_amount(muted(k, t.connecting)),
                Phase::Searching => with_amount(muted(k, t.searching)),
                Phase::Sharing => muted(k, t.sharing),
                Phase::Checking => with_amount(muted(k, t.checking)),
                Phase::Done => muted(k, t.checking),
                Phase::WaitingForInternet => {
                    let s = if i.received > 0 {
                        i18n::waiting_net(k.l, &size(i.received))
                    } else {
                        t.offline.to_string()
                    };
                    line(
                        k.rtl,
                        vec![
                            glyph(icon::OFFLINE, 14.0).color(k.p.warn).into(),
                            text(s).size(13).color(k.p.warn).font(MEDIUM).into(),
                        ],
                    )
                    .spacing(6)
                    .into()
                }
                Phase::Downloading => {
                    let speed = text(format!("{}/s", size(p.speed as u64)))
                        .size(13)
                        .font(MEDIUM);
                    let mut v = vec![amount(k, i), speed.into()];
                    if let Some(s) = p.seconds_left {
                        v.push(muted(k, i18n::left(k.l, s)));
                    }
                    let mut more = vec![];
                    if k.room > 640.0 {
                        let n = p.connections;
                        more.push(muted(
                            k,
                            match &i.torrent {
                                Some(_) if p.web && n == 0 => t.from_web.to_string(),
                                Some(_) => i18n::people(k.l, n),
                                None => i18n::conns(k.l, n),
                            },
                        ));
                        if let Some(s) = &i.torrent
                            && s.shown().count() > 1
                        {
                            let n = i18n::files_of(k.l, s.chosen().len(), s.shown().count());
                            more.push(muted(k, n));
                        }
                    }
                    // "Play" takes some of the room.
                    let tight = k.room < 760.0 && crate::player::can_play(i);
                    let f = if tight && i.torrent.is_some() && !more.is_empty() {
                        column![facts(k, v), facts(k, more)]
                            .spacing(4)
                            .align_x(start(k.rtl))
                            .into()
                    } else {
                        if !tight {
                            v.append(&mut more);
                        }
                        facts(k, v)
                    };
                    if p.can_resume {
                        return f;
                    }
                    let note = text(t.no_resume).size(13).color(k.p.warn);
                    column![f, note].spacing(4).align_x(start(k.rtl)).into()
                }
            }
        }
    }
}

fn main_buttons<'a>(app: &App, k: Kit, i: &'a Item) -> El<'a> {
    let t = k.t;
    let id = i.id;
    let mut v: Vec<El<'a>> = vec![];
    let plays = crate::player::can_play(i);
    if plays {
        v.push(act(k, Kind::Plain, icon::PLAY, t.play, Msg::Play(id, None)).into());
    }
    match &i.status {
        Status::Queued if i.live.is_none() => {
            v.push(act(k, Kind::Plain, icon::PLAY, t.start_now, Msg::StartNow(id)).into());
            v.push(act(k, Kind::Quiet, icon::PAUSE, t.pause, Msg::Pause(id)).into());
        }
        Status::Running | Status::Queued if !i.loses_everything() => {
            v.push(act(k, Kind::Plain, icon::PAUSE, t.pause, Msg::Pause(id)).into());
        }
        Status::Paused => {
            v.push(act(k, Kind::Plain, icon::PLAY, t.resume, Msg::Resume(id)).into());
        }
        Status::Finished => {
            if !plays {
                v.push(act(k, Kind::Plain, icon::EXTERNAL, t.open, Msg::Open(id)).into());
            }
            let b = act(
                k,
                Kind::Plain,
                icon::FOLDER_OPEN,
                t.show_in_folder,
                Msg::Reveal(id),
            );
            v.push(b.into());
        }
        _ => {}
    }
    let kind = if app.more == Some(id) {
        Kind::Chosen
    } else {
        Kind::Quiet
    };
    if !k.narrow {
        v.push(act(k, kind, icon::MORE, t.more, Msg::More(id)).into());
    }
    k.flow(v)
}

/// Every button of one download, for the side panel.
pub fn buttons_of<'a>(app: &'a App, k: Kit, i: &'a Item) -> El<'a> {
    column![main_buttons(app, k, i), more_row(app, k, i)]
        .spacing(8)
        .align_x(start(k.rtl))
        .into()
}

fn more_row<'a>(app: &'a App, k: Kit, i: &Item) -> El<'a> {
    let t = k.t;
    let id = i.id;
    let quiet = |c, s, m| -> El<'a> { act(k, Kind::Quiet, c, s, m).into() };
    let gap: El<'a> = if k.narrow {
        space().into()
    } else {
        space::horizontal().into()
    };
    // A browser could only give a magnet link back to us.
    let second = match &i.torrent {
        None => quiet(icon::EXTERNAL, t.open_in_browser, Msg::Browse(id)),
        Some(_) if i.sharing.is_some() => quiet(icon::X, t.stop_sharing, Msg::Share(id, false)),
        Some(_) if i.finished() => quiet(icon::LINK, t.share, Msg::Share(id, true)),
        Some(_) => space().into(),
    };
    // The first row says "Play" then.
    let open: El<'a> = if i.finished() && crate::player::can_play(i) {
        quiet(icon::EXTERNAL, t.open, Msg::Open(id))
    } else {
        space().into()
    };
    let v = vec![
        open,
        quiet(icon::COPY, t.copy_link, Msg::CopyLink(id)),
        second,
        quiet(icon::RESTART, t.start_over, Msg::Restart(id)),
        if i.finished() {
            space().into()
        } else {
            quiet(icon::EXTERNAL, t.small_window, Msg::Small(Do::Watch(id)))
        },
        gap,
        if i.finished() {
            quiet(icon::X, t.remove, Msg::Remove(id))
        } else {
            act(
                k,
                Kind::Danger,
                icon::TRASH,
                t.cancel_delete,
                Msg::Remove(id),
            )
            .into()
        },
    ];
    let mut rows = column![k.flow(v)].spacing(4);
    if let Some(s) = i.torrent.as_ref().filter(|s| s.shown().count() > 1) {
        rows = rows.push(files(k, id, s, i.finished(), crate::player::can_play(i)));
    }
    if !i.verified && i.sha256.is_none() && i.torrent.is_none() {
        let typed = app.prints.get(&id).map_or("", |s| s);
        let input = text_input(t.fingerprint, typed)
            .id(print_box(id))
            .on_input(move |s| Msg::Print(id, s))
            .on_submit(Msg::CheckPrint(id))
            .size(13)
            .padding([7, 12])
            .align_x(start(k.rtl && typed.is_empty()))
            .style(style::input_style(k.p));
        let check = act(k, Kind::Plain, icon::SHIELD, t.check, Msg::CheckPrint(id));
        rows = rows.push(k.flow(vec![input.into(), check.into()]));
    }
    container(rows)
        .padding(4)
        .style(style::boxed(k.p.raised, k.p.raised, k.p.round.min(12.0)))
        .into()
}

/// Files that can never be complete, and the way out.
pub fn lost<'a>(k: Kit, i: &Item) -> Option<El<'a>> {
    let n = i.live.as_ref().map_or(0, |l| l.progress.lost.len());
    if n == 0 {
        return None;
    }
    let parts = vec![
        glyph(icon::ALERT, 15.0).color(k.p.warn).into(),
        wide(k, text(i18n::lost(k.l, n)).size(13)),
    ];
    let go = act(
        k,
        Kind::Plain,
        icon::CHECK,
        k.t.leave_out,
        Msg::LeaveOut(i.id),
    );
    let row = k.flow(vec![line(k.rtl, parts).spacing(9).into(), go.into()]);
    let look = style::boxed(k.p.warn_soft, k.p.warn_soft, k.p.round.min(12.0));
    Some(
        container(row)
            .padding([8, 12])
            .width(Fill)
            .style(look)
            .into(),
    )
}

/// What is inside a torrent, to choose from.
fn files<'a>(k: Kit, id: u64, s: &crate::list::Swarm, finished: bool, media: bool) -> El<'a> {
    /// More than anybody reads; the choice of the others stays as it is.
    const MOST: usize = 400;
    let (all, chosen) = (s.shown().count(), s.chosen().len());
    let mut head = vec![
        text(i18n::files_of(k.l, chosen, all))
            .size(13)
            .font(MEDIUM)
            .into(),
        space::horizontal().into(),
    ];
    if chosen < all {
        let b = act(
            k,
            Kind::Quiet,
            icon::CHECK,
            k.t.all_files,
            Msg::File(id, None),
        );
        head.push(b.into());
    }
    let room = name_room(k, if k.narrow { 110.0 } else { 220.0 });
    let rows = s.shown().take(MOST).map(|(n, f)| {
        let on = s.wants(n);
        let mark: El<'a> = if on {
            glyph(icon::CHECK, 12.0).color(k.p.on_fill).into()
        } else {
            space().into()
        };
        let (fill, edge) = if on {
            (k.p.fill, k.p.fill)
        } else {
            (Color::TRANSPARENT, k.p.muted)
        };
        let mark = container(mark)
            .center(17)
            .style(style::boxed(fill, edge, 5.0));
        let got = s.done.get(n).copied().unwrap_or(0);
        let state = match got {
            g if on && !finished && g > 0 && g < f.size => {
                format!("{}%  ·  {}", g * 100 / f.size.max(1), size(f.size))
            }
            _ => size(f.size),
        };
        let name = text(shorten(&f.path, room)).size(13);
        let name = name.color(if on { k.p.text } else { k.p.muted });
        let parts = vec![
            mark.into(),
            name.into(),
            space::horizontal().into(),
            text(state).size(12).color(k.p.muted).into(),
        ];
        let tick = button(line(k.rtl, parts).spacing(10))
            .padding([5, 10])
            .width(Fill)
            .style(style::button_style(k.p, Kind::Quiet))
            .on_press(Msg::File(id, Some(n)));
        if !(on && media && crate::player::is_media(&f.path)) {
            return tick.into();
        }
        let go = button(glyph(icon::PLAY, 12.0).color(k.p.accent))
            .padding([6, 9])
            .style(style::button_style(k.p, Kind::Quiet))
            .on_press(Msg::Play(id, Some(n)));
        line(k.rtl, vec![tick.into(), go.into()]).into()
    });
    let rows = Column::with_children(rows).padding(iced::Padding::ZERO.right(12));
    let list = container(scrollable(rows).style(style::scroll_style(k.p))).max_height(230);
    column![container(line(k.rtl, head)).padding([4, 10]), list]
        .spacing(2)
        .into()
}

pub fn print_box(id: u64) -> String {
    format!("print-{id}")
}

pub fn new_link_box(id: u64) -> String {
    format!("new-link-{id}")
}

/// The plain-words fix, and the button that does it.
pub fn problem<'a>(app: &'a App, k: Kit, i: &'a Item, code: &str, english: &str) -> El<'a> {
    let t = k.t;
    let id = i.id;
    let (title, mut fix) = i18n::problem(k.l, code, english);
    // Only its page can give new addresses.
    let page = code == "link_expired" && i.film.is_some();
    if page {
        fix = t.page_again.into();
    }
    let side = start(k.rtl);
    let head = line(
        k.rtl,
        vec![
            glyph(icon::ALERT, 16.0).color(k.p.bad).into(),
            wide(k, text(title).size(14).font(SEMIBOLD).color(k.p.bad)),
        ],
    )
    .spacing(8);
    let fix = wide(k, text(fix).size(13));
    let plain = |c, s, m| -> El<'a> { act(k, Kind::Plain, c, s, m).into() };
    let again = || plain(icon::RESTART, t.retry, Msg::Resume(id));
    let browser = || plain(icon::EXTERNAL, t.open_in_browser, Msg::Browse(id));
    let over = || plain(icon::RESTART, t.start_over, Msg::Restart(id));
    let buttons: Vec<El<'a>> = match code {
        "link_expired" if page => vec![browser()],
        "link_expired" => {
            let typed = app.new_links.get(&id).map_or("", |s| s);
            let input = text_input(t.new_link, typed)
                .id(new_link_box(id))
                .on_input(move |s| Msg::NewLink(id, s))
                .on_submit(Msg::UseNewLink(id))
                .size(14)
                .padding([8, 12])
                .align_x(start(k.rtl && typed.is_empty()))
                .style(style::input_style(k.p));
            let go = act(k, Kind::Main, icon::PLAY, t.continue_, Msg::UseNewLink(id));
            vec![browser(), input.into(), go.into()]
        }
        "file_changed" | "hash_mismatch" | "nothing_to_resume" => vec![over()],
        "protected" => vec![plain(icon::X, t.remove, Msg::Remove(id))],
        "got_web_page" => vec![browser(), plain(icon::CODE, t.save_page, Msg::SavePage(id))],
        "login_required" | "refused" => vec![browser(), again()],
        _ => vec![again()],
    };
    container(column![head, fix, k.flow(buttons)].spacing(9).align_x(side))
        .padding(12)
        .width(Fill)
        .style(style::boxed(
            k.p.bad_soft,
            k.p.bad_soft,
            k.p.round.min(12.0),
        ))
        .into()
}

// ----------------------------------------------------------------- bottom

pub fn footer(app: &App, k: Kit) -> El<'_> {
    let (run, wait) = (app.list.running(), app.list.waiting());
    let first: El<'_> = if app.closing {
        muted(k, k.t.closing)
    } else if let Some((_, s)) = &app.notice {
        text(s).size(13).font(MEDIUM).into()
    } else if run + wait > 0 {
        let speed = text(format!("{}/s", size(app.list.total().1 as u64)))
            .size(13)
            .font(SEMIBOLD);
        facts(
            k,
            vec![speed.into(), muted(k, i18n::active_line(k.l, run, wait))],
        )
    } else {
        space().into()
    };
    let dir = app.settings.dir.display().to_string();
    let change = button(text(k.t.change).size(13).font(MEDIUM))
        .padding([4, 8])
        .style(style::button_style(k.p, Kind::Quiet))
        .on_press(Msg::PickFolder);
    let bar = line(
        k.rtl,
        vec![
            first,
            space::horizontal().into(),
            muted(k, k.t.saving_to),
            text(shorten(&dir, name_room(k, 620.0).min(48)))
                .size(13)
                .into(),
            change.into(),
        ],
    )
    .spacing(6);
    let edge = container(space().width(Fill).height(1)).style(style::boxed(
        k.p.border,
        Color::TRANSPARENT,
        0.0,
    ));
    let back = k.p.card;
    column![
        edge,
        container(bar)
            .padding([7, 24])
            .width(Fill)
            .style(style::boxed(back, back, 0.0))
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        for (n, s) in [
            (0, "0 B"),
            (999, "999 B"),
            (1 << 20, "1.00 MB"),
            (1288490189, "1.20 GB"),
            (24 * 1048576 + 600_000, "24.6 MB"),
            (150 << 20, "150 MB"),
        ] {
            assert_eq!(size(n), s);
        }
    }

    #[test]
    fn long_names_keep_their_ending() {
        let s = shorten("a-very-long-file-name-that-does-not-fit-here.tar.gz", 30);
        assert!(s.chars().count() == 30 && s.ends_with(".tar.gz"), "{s}");
        assert_eq!(shorten("short.zip", 30), "short.zip");
        assert!(shorten(&"م".repeat(50), 20).chars().count() == 20);
    }
}
