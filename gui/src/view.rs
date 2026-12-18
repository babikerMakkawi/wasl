//! How the window looks.

use crate::i18n::{self, Lang, T};
use crate::list::{Item, Status};
use crate::store::{Look, Settings};
use crate::style::{self, Bar, Kind, MEDIUM, Palette, SEMIBOLD, glyph, icon, line, start};
use crate::system::{self, After};
use crate::{App, Filter, Msg, PASTE_BOX, SEARCH_BOX};
use iced::widget::{
    Column, button, column, container, image, keyed_column, mouse_area, opaque, row, scrollable,
    space, stack, text, text_input, toggler, tooltip,
};
use iced::{Center, Color, Element, Fill};
use wasl::Phase;

pub const CARDS: &str = "cards";
/// Lines longer than this are hard to follow, so a huge window keeps margins.
const WIDEST: f32 = 1180.0;
type El<'a> = Element<'a, Msg>;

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
struct Kit {
    p: Palette,
    t: &'static T,
    l: Lang,
    rtl: bool,
}

pub fn window(app: &App) -> El<'_> {
    let k = Kit {
        p: app.palette(),
        t: i18n::t(app.settings.lang),
        l: app.settings.lang,
        rtl: app.rtl(),
    };
    let mut page = column![header(app, k), paste_row(app, k)].spacing(14);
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
    if !app.list.items.is_empty() {
        page = page.push(tabs(app, k));
    }
    page = page.push(cards(app, k));
    let page = column![
        container(page)
            .padding(iced::Padding::from([18, 24]).bottom(0))
            .max_width(WIDEST)
            .height(Fill),
        footer(app, k)
    ]
    .align_x(Center);
    let mut layers = stack![page];
    if app.settings_open {
        layers = layers.push(settings(app, k));
    }
    layers.into()
}

// ------------------------------------------------------------- small parts

fn act<'a>(k: Kit, kind: Kind, icon: char, label: &'a str, msg: Msg) -> button::Button<'a, Msg> {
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

fn tip<'a>(k: Kit, what: impl Into<El<'a>>, words: &'a str) -> El<'a> {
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

fn muted<'a>(k: Kit, s: impl text::IntoFragment<'a>) -> El<'a> {
    text(s).size(13).color(k.p.muted).into()
}

/// A text that takes the whole width and starts on the right side in Arabic.
/// The box does the aligning: iced 0.14 misplaces Arabic text that is itself
/// aligned or centred in a wider space.
fn wide<'a>(k: Kit, t: text::Text<'a>) -> El<'a> {
    container(t).width(Fill).align_x(start(k.rtl)).into()
}

/// "a · b · c", each in its own box so numbers keep their order in Arabic.
fn facts<'a>(k: Kit, parts: Vec<El<'a>>) -> El<'a> {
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

fn header(app: &App, k: Kit) -> El<'_> {
    let icon_button = |c, tip_text, msg| {
        let b = button(glyph(c, 17.0))
            .padding(9)
            .style(style::button_style(k.p, Kind::Quiet))
            .on_press(msg);
        tip(k, b, tip_text)
    };
    let look = if k.p.dark { icon::SUN } else { icon::MOON };
    let name = if k.rtl { "وصل" } else { "Wasl" };
    line(
        k.rtl,
        vec![
            image(app.logo.clone()).width(28).height(28).into(),
            text(name).size(19).font(SEMIBOLD).into(),
            space::horizontal().into(),
            icon_button(look, k.t.theme_tip, Msg::SwitchLook),
            icon_button(icon::LANGUAGES, k.t.lang_tip, Msg::SwitchLang),
            icon_button(icon::SETTINGS, k.t.settings, Msg::ToggleSettings),
        ],
    )
    .spacing(8)
    .into()
}

fn paste_row(app: &App, k: Kit) -> El<'_> {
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
    let mut name = shorten(&crate::list::name_of(first), name_room(app, 420.0));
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
    .style(style::boxed(k.p.accent_soft, k.p.accent_soft, 10.0))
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
        .style(style::boxed(k.p.warn_soft, k.p.warn, 10.0))
        .into()
}

fn tabs(app: &App, k: Kit) -> El<'_> {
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
    if has(Item::finished) && app.width > 860.0 {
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
        .width(if app.width > 920.0 { 180 } else { 120 })
        .align_x(start(k.rtl))
        .style(style::input_style(k.p));
    v.push(search.into());
    line(k.rtl, v).spacing(4).into()
}

// ------------------------------------------------------------------ cards

/// How many letters of a name fit, when `taken` pixels are used by others.
fn name_room(app: &App, taken: f32) -> usize {
    ((app.width.min(WIDEST) - taken) / 8.2).max(12.0) as usize
}

fn cards(app: &App, k: Kit) -> El<'_> {
    let empty = |title, body: Option<&'static str>, hint: Option<&'static str>| -> El<'_> {
        let mut c: Column<'_, Msg> = column![image(app.logo.clone()).width(64).height(64)]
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
        container(c).center(Fill).into()
    };
    if app.list.items.is_empty() {
        return empty(k.t.empty_title, Some(k.t.empty_body), Some(k.t.empty_hint));
    }
    let want = app.search.trim().to_lowercase();
    // What runs now comes first, then the newest.
    let (now, rest): (Vec<&Item>, Vec<&Item>) = app
        .list
        .items
        .iter()
        .rev()
        .filter(|i| app.filter.fits(&i.status))
        .filter(|i| i.name.to_lowercase().contains(&want) || i.link.contains(&want))
        .partition(|i| i.live.is_some());
    let mut shown = now.into_iter().chain(rest).peekable();
    if shown.peek().is_none() {
        let title = if want.is_empty() {
            k.t.nothing_here
        } else {
            k.t.nothing_found
        };
        return empty(title, None, None);
    }
    let all = keyed_column(shown.map(|i| (i.id, card(app, k, i)))).spacing(10);
    // The scroll bar is on the right in both languages.
    let room = iced::Padding::ZERO.bottom(14).right(14);
    let bar = scrollable::Scrollbar::default().width(8).scroller_width(8);
    scrollable(container(all).padding(room))
        .id(CARDS)
        .height(Fill)
        .width(Fill)
        .direction(scrollable::Direction::Vertical(bar))
        .style(style::scroll_style(k.p))
        .into()
}

fn card<'a>(app: &'a App, k: Kit, i: &'a Item) -> El<'a> {
    let (symbol, tint) = style::file_type(&i.name, k.p.dark);
    let badge = container(glyph(symbol, 20.0).color(tint))
        .center(44)
        .style(style::boxed(
            tint.scale_alpha(0.13),
            Color::TRANSPARENT,
            10.0,
        ));
    let short = shorten(&i.name, name_room(app, 420.0));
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
    if app.more == Some(i.id) {
        all = all.push(more_row(app, k, i));
    }
    container(all)
        .padding(14)
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.border, 12.0))
        .into()
}

fn progress_bar<'a>(k: Kit, i: &Item) -> El<'a> {
    let waiting = i
        .live
        .as_ref()
        .is_some_and(|l| l.progress.phase == Phase::WaitingForInternet);
    let color = match i.status {
        Status::Running if waiting => k.p.warn,
        Status::Running => k.p.accent,
        Status::Problem { .. } => k.p.bad,
        _ => k.p.muted,
    };
    let share = i
        .size
        .filter(|s| *s > 0)
        .map(|s| i.received as f32 / s as f32);
    Bar::new(&i.map, share, color, k.p.raised, k.rtl).into()
}

/// "1.2 GB of 6.0 GB"
fn amount<'a>(k: Kit, i: &Item) -> El<'a> {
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

fn state_line<'a>(app: &App, k: Kit, i: &'a Item) -> El<'a> {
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
        Status::Queued => with_amount(match app.settings.hours {
            Some((from, _)) if !app.open_hours() => muted(k, i18n::waits_until(k.l, from)),
            _ => muted(k, t.queued),
        }),
        Status::Paused => with_amount(word(icon::PAUSE, t.paused, k.p.muted)),
        Status::Finished => {
            let mut v = vec![word(icon::CHECK, t.done, k.p.good)];
            if app.checking.contains(&i.id) {
                v.push(muted(k, t.comparing));
            } else if i.verified {
                v.push(word(icon::SHIELD, t.verified, k.p.good));
            }
            v.push(amount(k, i));
            if let Some(at) = i.finished_at {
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
                    v.push(muted(k, i18n::conns(k.l, p.connections)));
                    let f = facts(k, v);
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
            v.push(act(k, Kind::Plain, icon::EXTERNAL, t.open, Msg::Open(id)).into());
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
    line(k.rtl, v).spacing(6).into()
}

fn more_row<'a>(app: &'a App, k: Kit, i: &Item) -> El<'a> {
    let t = k.t;
    let id = i.id;
    let quiet = |c, s, m| -> El<'a> { act(k, Kind::Quiet, c, s, m).into() };
    let v = vec![
        quiet(icon::COPY, t.copy_link, Msg::CopyLink(id)),
        quiet(icon::EXTERNAL, t.open_in_browser, Msg::Browse(id)),
        quiet(icon::RESTART, t.start_over, Msg::Restart(id)),
        space::horizontal().into(),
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
    let mut rows = column![line(k.rtl, v).spacing(4)].spacing(4);
    if !i.verified && i.sha256.is_none() {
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
        rows = rows.push(line(k.rtl, vec![input.into(), check.into()]).spacing(6));
    }
    container(rows)
        .padding(4)
        .style(style::boxed(k.p.raised, k.p.raised, 10.0))
        .into()
}

pub fn print_box(id: u64) -> String {
    format!("print-{id}")
}

pub fn new_link_box(id: u64) -> String {
    format!("new-link-{id}")
}

/// The plain-words fix, and the button that does it.
fn problem<'a>(app: &'a App, k: Kit, i: &'a Item, code: &str, english: &str) -> El<'a> {
    let t = k.t;
    let id = i.id;
    let (title, fix) = i18n::problem(k.l, code, english);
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
        "got_web_page" => vec![browser(), plain(icon::CODE, t.save_page, Msg::SavePage(id))],
        "login_required" | "refused" => vec![browser(), again()],
        _ => vec![again()],
    };
    container(
        column![head, fix, line(k.rtl, buttons).spacing(8)]
            .spacing(9)
            .align_x(side),
    )
    .padding(12)
    .width(Fill)
    .style(style::boxed(k.p.bad_soft, k.p.bad_soft, 10.0))
    .into()
}

// ----------------------------------------------------------------- bottom

fn footer(app: &App, k: Kit) -> El<'_> {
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
            text(shorten(&dir, name_room(app, 620.0).min(48)))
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

// --------------------------------------------------------------- settings

fn choice<'a, V: PartialEq + Copy>(
    k: Kit,
    now: V,
    all: &[(V, &str)],
    set: impl Fn(V) -> Settings,
) -> El<'a> {
    pills(k, now, all, |v| Msg::Set(set(v)))
}

/// A few options side by side, one of them chosen.
fn pills<'a, V: PartialEq + Copy>(
    k: Kit,
    now: V,
    all: &[(V, &str)],
    msg: impl Fn(V) -> Msg,
) -> El<'a> {
    let v = all
        .iter()
        .map(|(v, name)| {
            let kind = if *v == now { Kind::Chosen } else { Kind::Quiet };
            button(container(text(name.to_string()).size(13).font(MEDIUM)).center_x(Fill))
                .padding([7, 4])
                .width(Fill)
                .style(style::button_style(k.p, kind))
                .on_press(msg(*v))
                .into()
        })
        .collect();
    container(line(k.rtl, v).spacing(3))
        .padding(3)
        .style(style::boxed(k.p.card, k.p.border, 10.0))
        .into()
}

/// Only for this session: nobody wants a computer that always shuts down.
fn after_choice<'a>(app: &App, k: Kit) -> El<'a> {
    let t = k.t;
    let all = [
        (After::Nothing, t.nothing),
        (After::Sleep, t.sleep),
        (After::ShutDown, t.shut_down),
    ];
    pills(k, app.after, &all, Msg::SetAfter)
}

fn browsers<'a>(app: &App, k: Kit) -> El<'a> {
    let t = k.t;
    let (words, button) = if app.connected {
        let b = act(
            k,
            Kind::Plain,
            icon::FOLDER_OPEN,
            t.show_folder,
            Msg::ShowExtension,
        );
        (t.connect_steps, b)
    } else {
        (
            t.connect_about,
            act(k, Kind::Plain, icon::LINK, t.connect, Msg::Connect),
        )
    };
    column![text(words).size(13), button]
        .spacing(8)
        .align_x(start(k.rtl))
        .into()
}

fn settings(app: &App, k: Kit) -> El<'_> {
    let t = k.t;
    let s = &app.settings;
    let with = |f: &dyn Fn(&mut Settings)| {
        let mut n = s.clone();
        f(&mut n);
        n
    };
    let block = |name: &'static str, what: El<'static>| -> El<'static> {
        column![text(name).size(13).font(MEDIUM).color(k.p.muted), what]
            .spacing(7)
            .align_x(start(k.rtl))
            .width(Fill)
            .into()
    };
    let switch = |name: &'static str, on: bool, set: fn(&mut Settings, bool)| -> El<'static> {
        let n = s.clone();
        let knob = toggler(on).size(20).on_toggle(move |v| {
            let mut n = n.clone();
            set(&mut n, v);
            Msg::Set(n)
        });
        line(k.rtl, vec![wide(k, text(name).size(14)), knob.into()])
            .spacing(12)
            .into()
    };
    let close = button(glyph(icon::X, 16.0))
        .padding(8)
        .style(style::button_style(k.p, Kind::Quiet))
        .on_press(Msg::ToggleSettings);
    let title = line(
        k.rtl,
        vec![
            text(t.settings).size(18).font(SEMIBOLD).into(),
            space::horizontal().into(),
            close.into(),
        ],
    );
    let folder = line(
        k.rtl,
        vec![
            container(text(shorten(&s.dir.display().to_string(), 34)).size(13))
                .width(Fill)
                .align_x(start(k.rtl))
                .into(),
            act(k, Kind::Plain, icon::FOLDER_OPEN, t.change, Msg::PickFolder).into(),
        ],
    )
    .spacing(8);
    let body = column![
        block(t.folder, folder.into()),
        block(
            t.at_once,
            choice(
                k,
                s.at_once,
                &[(1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5")],
                |v| with(&|n| n.at_once = v),
            ),
        ),
        block(
            t.connections,
            choice(
                k,
                s.connections,
                &[
                    (None, t.auto),
                    (Some(4), "4"),
                    (Some(8), "8"),
                    (Some(16), "16"),
                ],
                |v| with(&|n| n.connections = v),
            ),
        ),
        block(
            t.speed_limit,
            choice(
                k,
                s.limit,
                &[
                    (None, t.off),
                    (Some(1), "1 MB/s"),
                    (Some(5), "5 MB/s"),
                    (Some(10), "10 MB/s"),
                ],
                |v| with(&|n| n.limit = v),
            ),
        ),
        block(
            t.appearance,
            choice(
                k,
                s.look,
                &[
                    (Look::System, t.system),
                    (Look::Light, t.light),
                    (Look::Dark, t.dark),
                ],
                |v| with(&|n| n.look = v),
            ),
        ),
        block(
            t.language,
            choice(
                k,
                s.lang,
                &[(Lang::En, "English"), (Lang::Ar, "العربية")],
                |v| with(&|n| n.lang = v),
            ),
        ),
        block(
            t.hours,
            choice(
                k,
                s.hours,
                &[
                    (None, t.any_time),
                    (Some((0, 6)), "00 - 06"),
                    (Some((22, 7)), "22 - 07"),
                    (Some((17, 8)), "17 - 08"),
                ],
                |v: Option<system::Hours>| with(&|n| n.hours = v),
            ),
        ),
        block(t.after, after_choice(app, k)),
        block(t.browsers, browsers(app, k)),
        switch(t.sort, s.sort, |n, v| n.sort = v),
        switch(t.keep_awake, s.keep_awake, |n, v| n.keep_awake = v),
        switch(t.resume_on_start, s.resume_on_start, |n, v| n
            .resume_on_start =
            v),
        switch(t.watch_clipboard, s.watch_clipboard, |n, v| n
            .watch_clipboard =
            v),
    ]
    .spacing(18);
    let scroll_room = iced::Padding::from([0, 22]).bottom(22);
    let panel = container(column![
        container(title).padding([16, 22]),
        scrollable(container(body).padding(scroll_room)).style(style::scroll_style(k.p)),
    ])
    .width(390)
    .height(Fill)
    .style(style::boxed(k.p.back, k.p.border, 0.0));
    // A click beside the panel closes it.
    let shade = mouse_area(
        container(space().width(Fill).height(Fill))
            .style(|_| container::background(Color::BLACK.scale_alpha(0.35))),
    )
    .on_press(Msg::ToggleSettings);
    opaque(row(if k.rtl {
        vec![opaque(panel), shade.into()]
    } else {
        vec![shade.into(), opaque(panel)]
    }))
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
