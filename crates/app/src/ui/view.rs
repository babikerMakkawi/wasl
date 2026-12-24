//! The parts of the window that every template uses: the cards, the paste
//! box, strips, tabs and the footer.

use crate::group::{Group, Sum, place};
use crate::i18n::{self, Lang, T};
use crate::list::{Item, Status};
use crate::store::OnClose;
use crate::system::After;
use crate::ui::field::field;
use crate::ui::look::{Motion, Template};
use crate::ui::many;
use crate::ui::style::{self, Bar, Kind, MEDIUM, Palette, SEMIBOLD, glyph, icon, line, start};
use crate::{App, Filter, Msg, PASTE_BOX, SEARCH_BOX};
use iced::widget::{
    Column, button, column, container, image, scrollable, space, text, text_input, tooltip,
};
use iced::{Center, Color, Element, Fill, Padding};
use std::collections::{HashMap, HashSet};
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
    /// A smaller card, inside of a group.
    pub inner: bool,
}

impl Kit {
    /// Side by side, or below each other where it is narrow.
    pub fn flow<'a>(self, v: Vec<El<'a>>) -> El<'a> {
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
    if app.ask_tray {
        page = page.push(tray_question(k));
    }
    page = page.push(many::question(app, k));
    if let Some(e) = leftovers(app, k) {
        page = page.push(e);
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

/// A group in the list.
pub struct Bunch<'a> {
    pub g: &'a Group,
    /// Its members that the tab, the kind and the search let through, in their own order.
    pub fit: Vec<&'a Item>,
    pub sum: Sum,
    pub open: bool,
}

pub enum Row<'a> {
    One(&'a Item),
    Many(Bunch<'a>),
}

impl Row<'_> {
    pub fn id(&self) -> u64 {
        match self {
            Row::One(i) => i.id,
            Row::Many(b) => b.g.id,
        }
    }
}

/// The downloads to show, one by one, whether their group is open or not.
pub fn shown(app: &App) -> Vec<&Item> {
    let mut all = vec![];
    for r in rows(app) {
        match r {
            Row::One(i) => all.push(i),
            Row::Many(b) => all.extend(b.fit),
        }
    }
    all
}

/// What the list shows: what runs now comes first, then the newest. A group stands where
/// its first one would.
pub fn rows(app: &App) -> Vec<Row<'_>> {
    let want = app.search.trim().to_lowercase();
    let mut groups: HashMap<u64, (&Group, Vec<&Item>)> = HashMap::new();
    if !app.list.groups.is_empty() {
        for g in &app.list.groups {
            groups.insert(g.id, (g, vec![]));
        }
        for i in &app.list.items {
            if let Some((_, all)) = i.group.and_then(|g| groups.get_mut(&g)) {
                all.push(i);
            }
        }
        // One alone needs no frame around it.
        groups.retain(|_, (_, all)| all.len() > 1);
    }
    let named = |g: &Group| g.name.to_lowercase().contains(&want);
    let of = |i: &Item| groups.get(&i.group?);
    let fits = |i: &Item| {
        app.filter.fits(&i.status)
            && app
                .kind
                .is_none_or(|k| style::file_type(i.face(), true).0 == k)
            && (i.name.to_lowercase().contains(&want)
                || i.link.contains(&want)
                || of(i).is_some_and(|(g, _)| named(g)))
    };
    let all = app.list.items.iter().rev().filter(|i| fits(i));
    let (now, rest): (Vec<&Item>, Vec<&Item>) = all.partition(|i| i.live.is_some());
    let mut seen = HashSet::new();
    let mut out = vec![];
    for i in now.into_iter().chain(rest) {
        let Some((g, all)) = of(i) else {
            out.push(Row::One(i));
            continue;
        };
        if !seen.insert(g.id) {
            continue;
        }
        let mut fit: Vec<&Item> = all.iter().copied().filter(|i| fits(i)).collect();
        fit.sort_by_cached_key(|i| place(i));
        out.push(Row::Many(Bunch {
            g,
            fit,
            sum: Sum::of(all.iter().copied()),
            // What somebody looks for should not hide in a closed group.
            open: g.open || !(want.is_empty() || named(g)),
        }));
    }
    out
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
pub fn wide<'a>(k: Kit, t: impl Into<El<'a>>) -> El<'a> {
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
    line(k.rtl, vec![field(k, &app.paste, input), go.into()])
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

/// Several files were deleted outside of Thrust: all of them can leave the list at once. One
/// alone says it on its own card.
fn leftovers<'a>(app: &App, k: Kit) -> Option<El<'a>> {
    let n = app.list.gone_ones();
    if n < 2 || n <= app.gone_seen {
        return None;
    }
    let close = button(glyph(icon::X, 14.0))
        .padding(8)
        .style(style::button_style(k.p, Kind::Quiet))
        .on_press(Msg::LeaveGone);
    let clear = act(k, Kind::Plain, icon::TRASH, k.t.clear_gone, Msg::ClearGone);
    let v = vec![
        glyph(icon::ALERT, 16.0).color(k.p.muted).into(),
        wide(k, text(i18n::gone_files(k.l, n)).size(14)),
        tip(k, clear, k.t.remove),
        close.into(),
    ];
    let e = container(line(k.rtl, v).spacing(10)).padding([7, 14]);
    let round = k.p.round.min(14.0);
    Some(e.style(style::boxed(k.p.card, k.p.border, round)).into())
}

/// The first time somebody closes the window. The answer is remembered.
fn tray_question<'a>(k: Kit) -> El<'a> {
    let say = |v| Msg::OnClose(v);
    let buttons = vec![
        act(k, Kind::Main, icon::CHECK, k.t.stay, say(OnClose::Tray)).into(),
        act(k, Kind::Plain, icon::X, k.t.quit, say(OnClose::Quit)).into(),
    ];
    strip(k, k.t.ask_tray.to_string(), buttons)
}

/// Something that needs an answer, as a strip in the window, not a pop-up.
pub fn strip<'a>(k: Kit, words: String, buttons: Vec<El<'a>>) -> El<'a> {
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
    let ids = app.marked();
    if !ids.is_empty() {
        return many::bar(app, k, &ids);
    }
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
    let runs = has(|i| matches!(i.status, Status::Running | Status::Queued));
    let rests = has(|i| i.status == Status::Paused);
    // Both with their words take the room of the tabs in a narrow window.
    let signs = runs && rests && k.room < 700.0;
    let all = |c, name, msg| match signs {
        true => {
            let b = button(glyph(c, 15.0)).padding([7, 10]).on_press(msg);
            tip(k, b.style(style::button_style(k.p, Kind::Quiet)), name)
        }
        false => act(k, Kind::Quiet, c, name, msg).into(),
    };
    if runs {
        v.push(all(icon::PAUSE, k.t.pause_all, Msg::PauseAll));
    }
    if rests {
        v.push(all(icon::PLAY, k.t.resume_all, Msg::ResumeAll));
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
    v.push(field(k, &app.search, search));
    line(k.rtl, v).spacing(4).into()
}

// ------------------------------------------------------------------ cards

/// How many letters of a name fit, when `taken` pixels are used by others.
pub fn name_room(k: Kit, taken: f32) -> usize {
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
    let rows = rows(app);
    if rows.is_empty() {
        let title = if app.search.trim().is_empty() {
            k.t.nothing_here
        } else {
            k.t.nothing_found
        };
        return empty(title, None, None);
    }
    let all = iced::widget::keyed_column(rows.into_iter().map(|r| (r.id(), row(app, k, r))));
    scroll(k, all.spacing(if k.air < 10 { 6 } else { 10 }))
}

pub fn row<'a>(app: &'a App, k: Kit, r: Row<'a>) -> El<'a> {
    match r {
        Row::One(i) => card(app, k, i),
        Row::Many(b) => bunch(app, k, b),
    }
}

/// Space between the parts of a card: less in a narrow one, so its words stay in one line.
fn between(k: Kit) -> f32 {
    if k.room < 650.0 { 8.0 } else { 14.0 }
}

/// Is there room for "Download again" and "Remove from list" beside a name?
fn two_long(k: Kit) -> bool {
    k.narrow || k.room > 850.0
}

/// Two cards side by side: only the shortest words fit beside the buttons.
fn tight(k: Kit) -> bool {
    k.room < 560.0 && !k.narrow
}

fn badge<'a>(k: Kit, symbol: char, tint: Color) -> El<'a> {
    let (sign, side) = if k.inner { (15.0, 32) } else { (20.0, 44) };
    container(glyph(symbol, sign).color(tint))
        .center(side)
        .style(style::boxed(
            tint.scale_alpha(0.13),
            Color::TRANSPARENT,
            k.p.round.min(12.0),
        ))
        .into()
}

fn title<'a>(k: Kit, whole: &'a str, taken: f32, there: bool) -> El<'a> {
    let short = shorten(whole, name_room(k, taken));
    let cut = short != whole;
    let size = if k.inner { 14 } else { 15 };
    let color = if there { k.p.text } else { k.p.muted };
    let name = text(short).size(size).font(MEDIUM).color(color);
    match cut {
        true => tip(k, name, whole),
        false => name.into(),
    }
}

// ----------------------------------------------------------------- groups

/// A sign and a word in one colour.
fn word<'a>(k: Kit, icon: char, s: impl text::IntoFragment<'a>, c: Color) -> El<'a> {
    let v = vec![
        glyph(icon, 14.0).color(c).into(),
        text(s).size(13).color(c).font(MEDIUM).into(),
    ];
    line(k.rtl, v).spacing(6).into()
}

/// Points down when it is open, and to where the text runs when it is not.
pub fn arrow(k: Kit, open: bool) -> char {
    match open {
        true => icon::DOWN,
        false if k.rtl => icon::LEFT,
        false => icon::RIGHT,
    }
}

pub fn sum_bar<'a>(k: Kit, s: &Sum) -> El<'a> {
    let color = match s {
        s if s.empty() => k.p.muted,
        s if s.finished() => k.p.good,
        s if s.offline => k.p.warn,
        s if s.going > 0 => k.p.accent,
        s if s.problems > 0 => k.p.bad,
        _ => k.p.muted,
    };
    let track = if k.dotted { k.p.border } else { k.p.raised };
    Bar::new("", Some(s.share), color, track, k.rtl, k.dotted).into()
}

/// How all of it is, in one line.
pub fn sum_line<'a>(k: Kit, s: &Sum) -> El<'a> {
    let t = k.t;
    let mut v = vec![];
    // What a narrow card has no room for is left out: words never break into two lines.
    let wide = k.room > 850.0;
    let tight = tight(k);
    if s.problems > 0 {
        let words = i18n::some_need_you(k.l, s.problems);
        v.push(word(k, icon::ALERT, words, k.p.bad));
    }
    if s.empty() {
        let words = match s.gone {
            0 => t.drive_away,
            _ if tight => t.gone_short,
            _ => t.files_missing,
        };
        return word(k, icon::ALERT, words, k.p.muted);
    }
    if s.finished() && s.missing > 0 && tight {
        // How many are not there says it: the others are finished.
    } else if s.finished() {
        v.push(word(k, icon::CHECK, t.done, k.p.good));
    } else if s.offline {
        v.push(word(
            k,
            icon::OFFLINE,
            i18n::done_of(k.l, s.done, s.all),
            k.p.warn,
        ));
    } else if s.going == 0 && s.paused > 0 {
        v.push(word(k, icon::PAUSE, t.paused, k.p.muted));
        v.push(muted(k, i18n::done_of(k.l, s.done, s.all)));
    } else if !(tight && s.problems > 0) {
        v.push(muted(k, i18n::done_of(k.l, s.done, s.all)));
    }
    if s.missing > 0 && !(tight && s.problems > 0) {
        v.push(muted(k, i18n::some_gone(k.l, s.missing)));
    }
    if s.speed > 0.0 && !tight && (s.problems == 0 || wide || k.narrow) {
        let speed = text(format!("{}/s", size(s.speed as u64))).size(13);
        v.push(speed.font(MEDIUM).into());
    }
    let roomy = wide || k.room > 700.0 && s.problems == 0;
    if let Some(n) = s.seconds_left.filter(|_| roomy) {
        v.push(muted(k, i18n::left(k.l, n)));
    }
    if s.received > 0 && (roomy && s.missing == 0 || wide || s.finished() && s.missing == 0) {
        v.push(sum_amount(k, s));
    }
    if let Some(at) = s.at.filter(|_| s.finished() && wide) {
        let secs = crate::list::now().saturating_sub(at);
        v.push(muted(k, i18n::ago(k.l, secs)));
    }
    facts(k, v)
}

fn sum_amount<'a>(k: Kit, s: &Sum) -> El<'a> {
    match s.size {
        Some(n) if !s.finished() => {
            let v = vec![
                muted(k, size(s.received)),
                muted(k, i18n::of(k.l)),
                muted(k, size(n)),
            ];
            line(k.rtl, v).spacing(4).into()
        }
        _ => muted(k, size(s.received)),
    }
}

pub fn sum_buttons<'a>(app: &App, k: Kit, b: &Bunch) -> El<'a> {
    let (t, id, s) = (k.t, b.g.id, &b.sum);
    let all = |a| Msg::Many(many::Do::Act(a, Some(id)));
    let mut v: Vec<El<'a>> = vec![];
    if s.problems > 0 {
        let go = all(many::Act::Retry);
        v.push(act(k, Kind::Plain, icon::RESTART, t.retry, go).into());
    }
    if s.going > 0 {
        let go = all(many::Act::Pause);
        v.push(act(k, Kind::Plain, icon::PAUSE, t.pause, go).into());
    } else if s.paused > 0 {
        let go = all(many::Act::Resume);
        v.push(act(k, Kind::Plain, icon::PLAY, t.resume, go).into());
    }
    // Beside a name with its number, two narrow cards have no room for so long a button.
    if s.gone > 0 && !tight(k) {
        let go = all(many::Act::Again);
        v.push(act(k, Kind::Plain, icon::RESTART, t.again, go).into());
    }
    if s.empty() && s.gone == s.all && two_long(k) {
        let go = all(many::Act::Remove);
        v.push(act(k, Kind::Plain, icon::X, t.remove, go).into());
    }
    // Never more than there is room for. The rest is in the menu.
    let most = if k.narrow || k.room > 700.0 { 2 } else { 1 };
    v.truncate(most);
    if s.done > s.missing && v.len() < most {
        let go = Msg::Many(many::Do::Folder(id));
        v.push(act(k, Kind::Plain, icon::FOLDER_OPEN, t.open_this_folder, go).into());
    }
    let kind = if app.more == Some(id) {
        Kind::Chosen
    } else {
        Kind::Quiet
    };
    v.push(act(k, kind, icon::MORE, t.more, Msg::More(id)).into());
    k.flow(v)
}

/// The card of a group: all of it in one, and what is in it below, if it is open.
pub fn bunch<'a>(app: &'a App, k: Kit, b: Bunch<'a>) -> El<'a> {
    let fold = Msg::Many(many::Do::Fold(b.g.id));
    let count = vec![
        text(b.sum.all).size(12).font(MEDIUM).into(),
        glyph(arrow(k, b.open), 11.0).into(),
    ];
    let count = button(line(k.rtl, count).spacing(6))
        .padding([2, 8])
        .style(style::button_style(k.p, Kind::Plain))
        .on_press(fold.clone());
    let taken = if k.room > 700.0 { 530.0 } else { 400.0 };
    let taken = taken + if b.sum.gone > 0 { 40.0 } else { 0.0 };
    let name = vec![title(k, &b.g.name, taken, !b.sum.empty()), count.into()];
    let mut middle = column![line(k.rtl, name).spacing(9)]
        .spacing(8)
        .align_x(start(k.rtl))
        .width(Fill);
    if !b.sum.finished() {
        middle = middle.push(sum_bar(k, &b.sum));
    }
    middle = middle.push(sum_line(k, &b.sum));
    let folder = if b.sum.empty() { k.p.muted } else { k.p.accent };
    let top = vec![
        many::tick_all(app, k, &b),
        badge(k, icon::FOLDER, folder),
        middle.into(),
        sum_buttons(app, k, &b),
    ];
    let head = container(line(k.rtl, top).spacing(between(k)))
        .padding([k.air, 14])
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.border, k.p.round));
    let head = iced::widget::mouse_area(head)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(fold)
        .on_right_press(Msg::More(b.g.id));
    if !b.open {
        return head.into();
    }
    const IN: f32 = 28.0;
    let inner = Kit {
        room: k.room - IN,
        air: k.air.min(9),
        inner: true,
        ..k
    };
    let all = b.fit.into_iter().map(|i| (i.id, card(app, inner, i)));
    let all = iced::widget::keyed_column(all).spacing(6);
    let side = match k.rtl {
        true => Padding::ZERO.right(IN),
        false => Padding::ZERO.left(IN),
    };
    column![head, container(all).padding(side)]
        .spacing(6)
        .into()
}

// -------------------------------------------------------------- one download

pub fn card<'a>(app: &'a App, k: Kit, i: &'a Item) -> El<'a> {
    let (symbol, tint) = style::file_type(i.face(), k.p.dark);
    let tint = if i.missing() { k.p.muted } else { tint };
    let taken = if k.inner { 440.0 } else { 462.0 };
    let taken = taken
        + if i.is_gone() && two_long(k) {
            90.0
        } else {
            0.0
        };
    let name = title(k, &i.name, taken, !i.missing());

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
        vec![
            many::tick(app, k, i.id),
            badge(k, symbol, tint),
            middle.into(),
            main_buttons(app, k, i),
        ],
    )
    .spacing(between(k));
    let mut all = column![top].spacing(12);
    if let Status::Problem { code, text } = &i.status {
        all = all.push(problem(app, k, i, code, text));
    }
    if let Some(e) = lost(k, i) {
        all = all.push(e);
    }
    for e in many::boxes(app, k, i) {
        all = all.push(e);
    }
    let card = container(all)
        .padding([k.air, 14])
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.border, k.p.round));
    // The right button opens what can be done with it.
    iced::widget::mouse_area(card)
        .on_right_press(Msg::More(i.id))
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
        Status::Finished if !i.missing() => k.p.good,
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
    let word = |icon: char, s: &'a str, c: Color| word(k, icon, s, c);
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
        Status::Finished if i.is_gone() => {
            let words = if tight(k) {
                t.gone_short
            } else {
                t.file_missing
            };
            word(icon::ALERT, words, k.p.muted)
        }
        Status::Finished if i.missing() => word(icon::ALERT, t.drive_away, k.p.muted),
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
                if alone && (k.room > 770.0 || k.narrow) {
                    v.push(word(icon::SHIELD, t.verified, k.p.good));
                } else if !alone || k.room > 610.0 {
                    let shield = glyph(icon::SHIELD, 14.0).color(k.p.good);
                    v.push(tip(k, shield, t.verified));
                }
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
            if let Some(at) = i.finished_at.filter(|_| k.room > 850.0) {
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
                    let room = !k.inner || k.narrow || k.room > 600.0;
                    if let Some(s) = p.seconds_left.filter(|_| room) {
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
        Status::Finished if i.missing() => {
            if i.is_gone() {
                let go = Msg::Restart(id);
                v.push(act(k, Kind::Plain, icon::RESTART, t.again, go).into());
            }
            if i.is_gone() && two_long(k) {
                v.push(act(k, Kind::Plain, icon::X, t.remove, Msg::Remove(id)).into());
            }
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
    v.push(act(k, kind, icon::MORE, t.more, Msg::More(id)).into());
    k.flow(v)
}

/// Every button of one download, for the side panel.
pub fn buttons_of<'a>(app: &'a App, k: Kit, i: &'a Item) -> El<'a> {
    let mut c = column![main_buttons(app, k, i)].spacing(8);
    for e in many::boxes(app, k, i) {
        c = c.push(e);
    }
    c.align_x(start(k.rtl)).into()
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
pub fn files<'a>(k: Kit, id: u64, s: &crate::list::Swarm, finished: bool, media: bool) -> El<'a> {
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
        let mark = many::mark(k, on);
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
            mark,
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
            vec![browser(), field(k, typed, input), go.into()]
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
