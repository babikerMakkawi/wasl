//! The four templates: where everything sits. The parts themselves are in
//! `view.rs`, the settings pages in `prefs.rs`.

use crate::list::{Item, Past, Status};
use crate::pages::prefs;
use crate::ui::bar;
use crate::ui::dots::{Dots, Spot};
use crate::ui::field::field;
use crate::ui::look::{Motion, Shape, Template};
use crate::ui::many;
use crate::ui::picker::Matrix;
use crate::ui::style::{self, Kind, MEDIUM, SEMIBOLD, glyph, icon, line, start};
use crate::ui::view::{self, El, Kit, Row, act, muted, shorten, size, tip, wide};
use crate::{App, Msg, SEARCH_BOX, i18n};
use iced::widget::{
    Shader, button, column, container, row, scrollable, slider, space, stack, text, text_input,
};
use iced::{Center, Fill, FillPortion};
use thrust::Phase;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Downloads,
    Search,
    /// Only while something plays.
    Player,
    History,
    Settings,
}

const SIDE: f32 = 226.0;
const RAIL: f32 = 68.0;
const PANEL: f32 = 322.0;
/// The strip with the speed, in a small window. See `hero`.
const HERO: f32 = 236.0;

/// Kinds of files, for the sidebar. The icon is the key.
const KINDS: [char; 7] = [
    icon::VIDEO,
    icon::MUSIC,
    icon::ARCHIVE,
    icon::DOCUMENT,
    icon::IMAGE,
    icon::APP,
    icon::DISC,
];

pub fn kind_name(t: &'static i18n::T, c: char) -> &'static str {
    match c {
        icon::VIDEO => t.video,
        icon::MUSIC => t.music,
        icon::ARCHIVE => t.archives,
        icon::DOCUMENT => t.documents,
        icon::IMAGE => t.images,
        icon::APP => t.programs,
        _ => t.discs,
    }
}

pub fn window(app: &App) -> El<'_> {
    let template = app.settings.looks.template;
    let mut k = Kit {
        p: app.pal,
        t: i18n::t(app.settings.lang),
        l: app.settings.lang,
        rtl: app.rtl(),
        room: app.width - 48.0,
        narrow: false,
        dotted: app.settings.looks.dotted,
        air: if app.settings.looks.compact { 8 } else { 14 },
        inner: false,
    };
    // A film fills the window, or the screen; nothing moves beside it.
    let film = app.page == Page::Player;
    if film && app.player.as_ref().is_some_and(|p| p.full) {
        return crate::player::page(app, k);
    }
    let body = match template {
        Template::Strand => strand(app, &mut k),
        Template::Cockpit => cockpit(app, &mut k),
        Template::Phosphor => phosphor(app, &mut k),
        Template::DeepField => deep_field(app, &mut k),
    };
    let body = bar::under(app, k, bar::Of::Main, "", behind_bar(app, k), body);
    let picture = app.player.as_ref().is_some_and(|p| p.now.picture.is_some());
    let still = app.settings.looks.motion == Motion::Off || (film && picture);
    // Without a card nothing would be seen of them.
    let still = still || !crate::system::card::here();
    let page = if still {
        body
    } else {
        let dots = Shader::new(dots(app)).width(Fill).height(Fill);
        stack![dots, body].into()
    };
    let here = app.more.filter(|_| app.page == Page::Downloads);
    let menu = here.and_then(|id| many::menu(app, k, id));
    crate::ui::pop::layer(page, menu, app.menu_at, k.rtl, &app.pointer)
}

/// The top bar continues what is below it: a sidebar or a panel goes up to the
/// edge of the window.
fn behind_bar<'a>(app: &App, k: Kit) -> El<'a> {
    let strip = |w: iced::Length| -> El<'a> {
        container(space())
            .width(w)
            .height(Fill)
            .style(style::boxed(k.p.card, k.p.card, 0.0))
            .into()
    };
    let side = |w: f32| strip(w.into());
    match app.settings.looks.template {
        Template::Strand => line(
            k.rtl,
            vec![side(side_width(app)), space::horizontal().into()],
        ),
        Template::Cockpit => {
            let mut v = vec![side(RAIL), space::horizontal().into()];
            if has_panel(app) {
                v.push(hair(k));
                v.push(space().width(PANEL).into());
            }
            line(k.rtl, v)
        }
        Template::Phosphor => row![strip(Fill)],
        Template::DeepField => row![],
    }
    .height(Fill)
    .into()
}

/// A line of one pixel, from top to bottom.
fn hair<'a>(k: Kit) -> El<'a> {
    container(space())
        .width(1)
        .height(Fill)
        .style(style::boxed(k.p.border, k.p.border, 0.0))
        .into()
}

// ------------------------------------------------------------------- dots

/// What the dots show, and where. They mean something: how fast it flows is
/// how fast it downloads, the warm patch is a download that needs somebody.
pub fn dots(app: &App) -> Dots {
    let looks = &app.settings.looks;
    // The places are in the page; the dots also fill the bar above it.
    let (w, full) = (app.width.max(1.0), app.height.max(1.0));
    let h = (full - bar::HEIGHT).max(1.0);
    let chosen = chosen(app);
    let busy = app.list.running() > 0;
    let list = app.page == Page::Downloads;
    let spot = |x, y, size, bright| Spot { x, y, size, bright };
    let (shape, mut at) = match looks.template {
        Template::Strand if list => {
            let side = side_width(app);
            let (room, hero) = (w - side, hero(app));
            if app.list.items.is_empty() {
                // The page is free: a galaxy from edge to edge, around the words.
                let size = (room * 0.3).min(h * 0.42);
                // Its middle is between the paste box and the words, or behind them.
                let words = if view::sky(app) { 290.0 } else { 30.0 };
                let y = (hero + h - words) * 0.5;
                let x = (side + room * 0.5) / w;
                (Shape::Galaxy, spot(x, y / h, size / h, 1.0))
            } else {
                let x = (side + room * 0.8) / w;
                let shape = if busy { Shape::Ring } else { Shape::Galaxy };
                // Small enough to stay above the tabs.
                let size = if busy { 0.33 } else { 0.28 };
                (shape, spot(x, hero * 0.5 / h, hero * size / h, 1.0))
            }
        }
        Template::Strand => (Shape::Ribbons, spot(0.6, 0.5, 0.21, 0.4)),
        Template::Cockpit if has_panel(app) => (
            Shape::Arrow,
            spot(1.0 - PANEL / 2.0 / w, 126.0 / h, 88.0 / h, 1.0),
        ),
        Template::Cockpit => (Shape::Dust, spot(0.5, 0.5, 0.5, 0.4)),
        Template::Phosphor => (Shape::Screen, spot(0.5, 0.5, 0.3, 1.0)),
        Template::DeepField => (Shape::Galaxy, spot(0.5, 0.5, 0.36, 0.9)),
    };
    if app.rtl() {
        at.x = 1.0 - at.x;
    }
    (at.y, at.size) = ((at.y * h + bar::HEIGHT) / full, at.size * h / full);
    let speed = app.list.total().1;
    let problem = |i: &Item| matches!(i.status, Status::Problem { .. });
    let here = chosen.map_or(1.0, |r| match r {
        Row::Many(b) if b.sum.empty() => 0.0,
        Row::Many(b) => b.sum.share,
        Row::One(i) => match i.size {
            _ if i.missing() => 0.0,
            Some(s) if s > 0 => i.received as f32 / s as f32,
            _ if i.finished() => 1.0,
            _ => 0.0,
        },
    });
    Dots {
        shape: match looks.shape {
            Shape::Auto => shape,
            s => s,
        },
        spot: at,
        motion: looks.motion,
        follow: looks.follow,
        still: crate::system::less_motion(),
        // They may finish coming together before they rest.
        awake: app.focused || !app.settled,
        // 100 KB/s is a trickle, 100 MB/s a flood; people feel the steps
        // between them evenly.
        energy: if busy {
            ((speed / 1e5).max(1.0).log10() / 3.0)
                .clamp(f64::from(crate::ui::dots::IDLE) * 1.5, 1.0) as f32
        } else {
            crate::ui::dots::IDLE
        },
        problem: app.list.items.iter().any(problem),
        here: if looks.template == Template::Cockpit {
            here
        } else {
            1.0
        },
        palette: app.pal,
    }
}

fn side_width(app: &App) -> f32 {
    if app.width < 900.0 { RAIL } else { SIDE }
}

/// The strip with the speed and the ring of dots grows with the window, but not when
/// there is nothing below it yet.
fn hero(app: &App) -> f32 {
    if app.list.items.is_empty() {
        return HERO;
    }
    let room = app.width - side_width(app);
    (app.height * 0.32).min(room * 0.34).clamp(HERO, 420.0)
}

fn has_panel(app: &App) -> bool {
    app.page == Page::Downloads && app.width >= 980.0 && !app.list.items.is_empty()
}

/// The download or group the side panel is about: only what can be seen in the table.
fn chosen(app: &App) -> Option<Row<'_>> {
    let mut rows = view::rows(app);
    let at = rows.iter().position(|r| Some(r.id()) == app.chosen);
    if at.is_none() {
        let open = rows.iter().filter_map(|r| match r {
            Row::Many(b) if b.open => Some(&b.fit),
            _ => None,
        });
        let inside = open.flatten().find(|i| Some(i.id) == app.chosen);
        if let Some(i) = inside {
            return Some(Row::One(i));
        }
    }
    (!rows.is_empty()).then(|| rows.swap_remove(at.unwrap_or(0)))
}

// -------------------------------------------------------------- templates

/// 1: sidebar, big speed, glowing ring.
fn strand<'a>(app: &'a App, k: &mut Kit) -> El<'a> {
    let side = side_width(app);
    k.room = app.width - side - 56.0;
    let k = *k;
    let mut main = column![].spacing(14);
    if app.page == Page::Downloads {
        // As wide as the ring of dots allows.
        let hero = hero(app);
        let free = (app.width - side) * 0.8 - hero * 0.53 - 44.0;
        let add = container(view::paste_row(app, k)).max_width(free.clamp(340.0, 760.0));
        let words = column![speed(app, k), status(app, k)]
            .spacing(6)
            .align_x(start(k.rtl));
        let top = column![words, space::vertical(), add]
            .align_x(start(k.rtl))
            .width(Fill)
            .height(hero - 22.0);
        main = main.push(top);
    }
    main = with_page(app, k, main);
    let content = column![
        container(main)
            .padding(iced::Padding::from([22, 28]).bottom(0))
            .height(Fill),
        view::footer(app, k)
    ]
    .width(Fill);
    let side: El<'a> = if side == RAIL {
        rail(app, k)
    } else {
        sidebar(app, k)
    };
    line(k.rtl, vec![side, content.into()])
        .align_y(iced::Top)
        .into()
}

/// 2: icons, a table, and a panel about one download.
fn cockpit<'a>(app: &'a App, k: &mut Kit) -> El<'a> {
    let panel = has_panel(app);
    k.room = app.width - RAIL - 36.0 - if panel { PANEL } else { 0.0 };
    let k = *k;
    let mut main = column![].spacing(12);
    if app.page != Page::Player {
        main = main.push(view::paste_row(app, k));
    }
    if app.page == Page::Downloads && !app.list.items.is_empty() {
        main = view::strips(app, k, main);
        main = main.push(view::tabs(app, k)).push(table(app, k));
    } else {
        main = with_page(app, k, main);
    }
    let main = container(main)
        .padding(iced::Padding::from([14, 18]).bottom(0))
        .width(Fill)
        .height(Fill);
    let mut parts = vec![rail(app, k), main.into()];
    match chosen(app).filter(|_| panel) {
        Some(Row::One(i)) => parts.push(inspector(app, k, i)),
        Some(Row::Many(b)) => parts.push(about_group(app, k, b)),
        None => {}
    }
    let middle = line(k.rtl, parts).align_y(iced::Top).height(Fill);
    column![middle, view::footer(app, k)].into()
}

/// 3: top bar and dot-matrix numbers, on a screen of dots.
fn phosphor<'a>(app: &'a App, k: &mut Kit) -> El<'a> {
    let two = app.width >= 1040.0;
    let room = app.width - 52.0;
    k.room = room;
    let k = *k;
    let bar = container(line(k.rtl, vec![logo(app, k), nav(app, k, true)]).spacing(22))
        .padding([11, 26])
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.card, 0.0));
    let mut main = column![].spacing(14);
    if app.page == Page::Downloads {
        let mega = app.list.total().1 / 1048576.0;
        let digits = format!("{mega:.1}");
        let number = line(
            false,
            vec![
                Matrix::number(&digits, 10.0, k.p.accent, k.p.border).into(),
                text("MB/s").size(17).font(MEDIUM).color(k.p.muted).into(),
            ],
        )
        .align_y(iced::Bottom)
        .spacing(4);
        let add = column![status(app, k), view::paste_row(app, k)]
            .spacing(10)
            .align_x(start(k.rtl));
        main = main.push(
            line(k.rtl, vec![number.into(), add.width(Fill).into()])
                .spacing(36)
                .align_y(iced::Bottom),
        );
    }
    if two && app.page == Page::Downloads && !app.list.items.is_empty() {
        main = view::strips(app, k, main).push(view::tabs(app, k));
        let half = Kit {
            room: (room - 24.0) / 2.0,
            ..k
        };
        let mut sides = [vec![], vec![]];
        for (n, r) in view::rows(app).into_iter().enumerate() {
            sides[n % 2].push(view::row(app, half, r));
        }
        if sides[0].is_empty() {
            main = main.push(view::cards(app, k)); // the "nothing here" page
        } else {
            let col = |v| {
                iced::widget::Column::with_children(v)
                    .spacing(10)
                    .width(Fill)
            };
            let [a, b] = sides;
            let both = line(k.rtl, vec![col(a).into(), col(b).into()])
                .align_y(iced::Top)
                .spacing(10);
            main = main.push(view::scroll(k, both));
        }
    } else {
        main = with_page(app, k, main);
    }
    column![
        bar,
        container(main)
            .padding(iced::Padding::from([20, 26]).bottom(0))
            .height(Fill),
        view::footer(app, k)
    ]
    .into()
}

/// 4: everything floats over a galaxy, the menu sits at the bottom.
fn deep_field<'a>(app: &'a App, k: &mut Kit) -> El<'a> {
    k.room = (app.width - 48.0).min(980.0);
    let k = *k;
    let mut main = column![].spacing(14).align_x(Center);
    if app.page == Page::Downloads {
        main = main
            .push(container(view::paste_row(app, k)).max_width(720))
            .push(
                container(status(app, k))
                    .padding([4, 12])
                    .style(style::boxed(k.p.back.scale_alpha(0.82), k.p.back, 12.0)),
            );
    }
    main = with_page(app, k, main);
    // There is no line at the bottom here, and every page may have something to say.
    let said = app.notice.as_ref().filter(|_| app.page != Page::Downloads);
    let said = said.map(|(_, s)| {
        container(text(s).size(13).font(MEDIUM))
            .padding([6, 14])
            .style(style::boxed(k.p.card, k.p.border, 12.0))
    });
    let dock = container(line(k.rtl, vec![logo(app, k), nav(app, k, false)]).spacing(14))
        .padding([7, 14])
        .style(style::boxed(k.p.card, k.p.border, k.p.round + 8.0));
    column![
        // 24 pixels are left free at the sides of a small window.
        container(main)
            .max_width(980.0 + 48.0)
            .padding(24)
            .height(Fill),
    ]
    .push(said)
    .push(container(dock).padding(iced::Padding::ZERO.bottom(14)))
    .spacing(8)
    .align_x(Center)
    .width(Fill)
    .into()
}

/// Strips and the page itself, below whatever the template put on top.
fn with_page<'a>(
    app: &'a App,
    k: Kit,
    main: iced::widget::Column<'a, Msg>,
) -> iced::widget::Column<'a, Msg> {
    let mut main = view::strips(app, k, main);
    match app.page {
        Page::Downloads => {
            if !app.list.items.is_empty() {
                let tabs = view::tabs(app, k);
                // Right on top of the galaxy, words need a ground of their own.
                main = main.push(if app.settings.looks.template == Template::DeepField {
                    container(tabs)
                        .padding([6, 8])
                        .style(style::boxed(k.p.card, k.p.border, k.p.round))
                        .into()
                } else {
                    tabs
                });
            }
            main.push(view::cards(app, k))
        }
        Page::Player => main.push(crate::player::page(app, k)),
        Page::Search => main.push(crate::pages::search::page(app, k)),
        Page::History => main.push(history(app, k)),
        Page::Settings => main.push(prefs::page(app, k)),
    }
}

// ------------------------------------------------------------------ parts

fn logo(app: &App, k: Kit) -> El<'_> {
    // The word hides what the program is made of. The same in both languages.
    let name = iced::widget::row![
        text("Th").size(18),
        text("rust").size(18).font(SEMIBOLD).color(k.p.accent)
    ];
    let mark = iced::widget::image(app.logo.clone()).width(26).height(26);
    line(k.rtl, vec![mark.into(), name.into()])
        .spacing(10)
        .into()
}

fn pages(app: &App, k: Kit) -> Vec<(Page, char, &'static str)> {
    let mut all = vec![
        (Page::Downloads, icon::DOWNLOAD, k.t.downloads),
        (Page::Search, icon::SEARCH, k.t.search),
        (Page::History, icon::CLOCK, k.t.history),
        (Page::Settings, icon::SETTINGS, k.t.settings),
    ];
    let name = match app.player {
        Some(_) => k.t.now_playing,
        None => k.t.player,
    };
    all.insert(1, (Page::Player, icon::PLAY, name));
    all
}

/// The main menu, side by side. `stretch`: push the last entry to the end.
fn nav(app: &App, k: Kit, stretch: bool) -> El<'_> {
    let mut v: Vec<El<'_>> = pages(app, k)
        .into_iter()
        .map(|(p, c, name)| entry(app, k, p, c, name, false).into())
        .collect();
    if stretch {
        v.push(space::horizontal().into());
    }
    let mut n = line(k.rtl, v).spacing(4);
    if stretch {
        n = n.width(Fill);
    }
    n.into()
}

fn entry<'a>(
    app: &App,
    k: Kit,
    p: Page,
    c: char,
    name: &'static str,
    fill: bool,
) -> button::Button<'a, Msg> {
    let kind = if app.page == p {
        Kind::Chosen
    } else {
        Kind::Quiet
    };
    let words = line(
        k.rtl,
        vec![
            glyph(c, 16.0).into(),
            text(name).size(14).font(MEDIUM).into(),
        ],
    )
    .spacing(11);
    let words: El<'a> = if fill {
        wide_box(k, words)
    } else {
        words.into()
    };
    button(words)
        .padding([8, 12])
        .style(style::button_style(k.p, kind))
        .on_press(Msg::Go(p))
}

fn rail<'a>(app: &'a App, k: Kit) -> El<'a> {
    let mut c = column![
        container(iced::widget::image(app.logo.clone()).width(26).height(26)).padding([4, 0])
    ]
    .spacing(6)
    .align_x(Center)
    .width(Fill);
    for (p, g, name) in pages(app, k) {
        let kind = if app.page == p {
            Kind::Chosen
        } else {
            Kind::Quiet
        };
        let b = button(container(glyph(g, 18.0)).center_x(Fill))
            .padding([12, 0])
            .width(Fill)
            .style(style::button_style(k.p, kind))
            .on_press(Msg::Go(p));
        c = c.push(tip(k, b, name));
    }
    container(c)
        .padding([14, 10])
        .width(RAIL)
        .height(Fill)
        .style(style::boxed(k.p.card, k.p.card, 0.0))
        .into()
}

fn sidebar<'a>(app: &'a App, k: Kit) -> El<'a> {
    let mut c = column![container(logo(app, k)).padding([2, 8])]
        .spacing(3)
        .align_x(start(k.rtl))
        .width(Fill);
    c = c.push(space().height(8));
    for (p, g, name) in pages(app, k) {
        c = c.push(entry(app, k, p, g, name, true).width(Fill));
    }
    c = c.push(space().height(12));
    // Kinds of files that are in the list, with how many.
    let count = |g: char| {
        let is = |i: &&Item| style::file_type(i.face(), true).0 == g;
        app.list.items.iter().filter(is).count()
    };
    for g in KINDS {
        let n = count(g);
        if n == 0 && app.kind != Some(g) {
            continue;
        }
        let on = app.kind == Some(g) && app.page == Page::Downloads;
        let words = line(
            k.rtl,
            vec![
                glyph(g, 14.0).into(),
                text(kind_name(k.t, g)).size(13).into(),
                space::horizontal().into(),
                text(n).size(12).into(),
            ],
        )
        .spacing(11)
        .width(Fill);
        let b = button(words)
            .padding([6, 13])
            .width(Fill)
            .style(style::button_style(
                k.p,
                if on { Kind::Chosen } else { Kind::Quiet },
            ))
            .on_press(Msg::Kind(g));
        c = c.push(b);
    }
    let quick = container(limit(app, k))
        .padding(12)
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.border, k.p.round));
    let mut all = column![scrollable(c).height(Fill).style(style::scroll_style(k.p))];
    if app.height > 560.0 + bar::HEIGHT {
        all = all.push(quick);
    }
    container(all.spacing(10))
        .padding([16, 12])
        .width(SIDE)
        .height(Fill)
        .style(style::boxed(k.p.card, k.p.card, 0.0))
        .into()
}

/// Takes the whole width and starts on the right side in Arabic.
fn wide_box<'a>(k: Kit, e: impl Into<El<'a>>) -> El<'a> {
    container(e).width(Fill).align_x(start(k.rtl)).into()
}

/// The speed limit, one move away.
pub fn limit<'a>(app: &'a App, k: Kit) -> El<'a> {
    const OFF: u16 = 101;
    let now = app.settings.limit.map_or(OFF, |l| (l as u16).clamp(1, 100));
    let words = match app.settings.limit {
        Some(l) => format!("{l} MB/s"),
        None => k.t.off.to_string(),
    };
    let head = line(
        k.rtl,
        vec![
            muted(k, k.t.speed_limit),
            space::horizontal().into(),
            text(words).size(13).font(MEDIUM).into(),
        ],
    );
    let s = app.settings.clone();
    let bar = slider(1..=OFF, now, move |v| {
        let mut s = s.clone();
        s.limit = (v < OFF).then_some(v as u64);
        Msg::Try(s)
    })
    .on_release(Msg::Save);
    column![head, bar].spacing(8).into()
}

fn speed<'a>(app: &App, k: Kit) -> El<'a> {
    let s = size(app.list.total().1 as u64);
    let (n, unit) = s.split_once(' ').unwrap_or((&s, "B"));
    // A speed always reads from the left: 48.2 MB/s.
    row![
        text(n.to_string()).size(52).font(SEMIBOLD).line_height(1.0),
        text(format!("{unit}/s"))
            .size(20)
            .font(MEDIUM)
            .color(k.p.muted),
    ]
    .spacing(8)
    .align_y(iced::Bottom)
    .into()
}

/// One calm sentence about how things are.
fn status<'a>(app: &App, k: Kit) -> El<'a> {
    let t = k.t;
    if let Some((_, s)) = &app.notice
        && app.settings.looks.template == Template::DeepField
    {
        return text(s.clone()).size(14).font(MEDIUM).into();
    }
    let bad = |i: &&Item| matches!(i.status, Status::Problem { .. });
    let offline = |i: &&Item| {
        i.live
            .as_ref()
            .is_some_and(|l| l.progress.phase == Phase::WaitingForInternet)
    };
    let n = app.list.items.iter().filter(bad).count();
    if app.closing {
        muted(k, t.closing)
    } else if app.list.items.iter().any(|i| offline(&i)) {
        text(t.offline).size(14).color(k.p.warn).into()
    } else if n > 0 {
        text(i18n::need_you(k.l, n)).size(14).color(k.p.bad).into()
    } else if app.list.running() + app.list.waiting() > 0 {
        let s = i18n::active_line(k.l, app.list.running(), app.list.waiting());
        text(s).size(14).color(k.p.muted).into()
    } else {
        text(t.quiet).size(14).color(k.p.muted).into()
    }
}

// ---------------------------------------------------------- 2: the table

fn table<'a>(app: &'a App, k: Kit) -> El<'a> {
    let shown = view::rows(app);
    if shown.is_empty() {
        return view::cards(app, k);
    }
    let t = k.t;
    let roomy = k.room > 690.0;
    let cell = |e: El<'a>, w: f32| -> El<'a> { container(e).width(w).align_x(start(k.rtl)).into() };
    let head = |s: &'static str| -> El<'a> { text(s).size(12).color(k.p.muted).into() };
    let mut titles = vec![
        space().width(29).into(),
        container(head(t.name))
            .width(FillPortion(5))
            .align_x(start(k.rtl))
            .into(),
        container(head(t.progress))
            .width(FillPortion(4))
            .align_x(start(k.rtl))
            .into(),
        cell(head(t.speed), 92.0),
        cell(head(t.size), 76.0),
    ];
    if roomy {
        titles.push(cell(head(t.time_left), 110.0));
    }
    // The rows leave room for the scroll bar on the right.
    let pad = iced::Padding::from([0, 12]).right(26);
    let titles = container(line(k.rtl, titles).spacing(12)).padding(pad);
    let now = chosen(app).map(|r| r.id());
    // What the other columns and the gaps take.
    let taken = if roomy { 417.0 } else { 295.0 };
    let letters = (((k.room - taken) * 5.0 / 9.0 - 26.0) / 7.6).max(10.0) as usize;
    let air = if k.air < 10 { 6 } else { 10 };
    let row = |id: u64, tick: El<'a>, name: Vec<El<'a>>, cells: [El<'a>; 3], left, press| {
        let [bar, state, bytes] = cells;
        let mut all = vec![
            tick,
            container(line(k.rtl, name).spacing(10))
                .width(FillPortion(5))
                .align_x(start(k.rtl))
                .into(),
            container(bar).width(FillPortion(4)).into(),
            cell(state, 92.0),
            cell(bytes, 76.0),
        ];
        if roomy {
            let left: Option<u64> = left;
            let left = left.map_or(String::new(), |s| i18n::left(k.l, s));
            all.push(cell(muted(k, left), 110.0));
        }
        let row = button(line(k.rtl, all).spacing(12))
            .padding([air, 12])
            .width(Fill)
            .style(style::row_style(k.p, now == Some(id)))
            .on_press(press);
        let row = iced::widget::mouse_area(row).on_right_press(Msg::More(id));
        El::from(row)
    };
    let fast = |speed: f64| -> El<'a> { text(format!("{}/s", size(speed as u64))).size(13).into() };
    let one = |i: &'a Item, inside: bool| {
        let (c, tint) = style::file_type(i.face(), k.p.dark);
        let (tint, words) = match i.missing() {
            true => (k.p.muted, k.p.muted),
            false => (tint, k.p.text),
        };
        let letters = if inside {
            letters.saturating_sub(4)
        } else {
            letters
        };
        let mut name = vec![
            glyph(c, 16.0).color(tint).into(),
            text(shorten(&i.name, letters)).size(14).color(words).into(),
        ];
        if inside {
            name.insert(0, space().width(14).into());
        }
        let live = i.live.as_ref().map(|l| &l.progress);
        let runs = live.filter(|p| p.phase == Phase::Downloading);
        let state: El<'a> = match (&i.status, runs) {
            (_, Some(p)) => fast(p.speed),
            (Status::Problem { .. }, _) => text(t.problem_one).size(13).color(k.p.bad).into(),
            (Status::Finished, _) if i.missing() => muted(k, t.gone_short),
            (Status::Finished, _) => text(t.done).size(13).color(k.p.good).into(),
            (Status::Paused, _) => muted(k, t.paused_short),
            (Status::Queued, _) => muted(k, t.waits),
            _ => muted(k, "…"),
        };
        let bytes = i.size.map_or("…".to_string(), size);
        let cells = [view::progress_bar(k, i), state, muted(k, bytes)];
        let left = runs.and_then(|p| p.seconds_left);
        let tick = many::tick(app, k, i.id);
        row(i.id, tick, name, cells, left, Msg::Choose(i.id))
    };
    let mut rows = vec![];
    for r in shown {
        let b = match r {
            Row::One(i) => {
                rows.push(one(i, false));
                continue;
            }
            Row::Many(b) => b,
        };
        let (id, s) = (b.g.id, &b.sum);
        let name = vec![
            glyph(view::arrow(k, b.open), 12.0).color(k.p.muted).into(),
            glyph(icon::FOLDER, 16.0).color(k.p.accent).into(),
            text(shorten(&b.g.name, letters.saturating_sub(8)))
                .size(14)
                .font(MEDIUM)
                .into(),
            muted(k, s.all.to_string()),
        ];
        let state: El<'a> = match s {
            s if s.speed > 0.0 => fast(s.speed),
            s if s.problems > 0 => text(t.problem_one).size(13).color(k.p.bad).into(),
            s if s.empty() => muted(k, t.gone_short),
            s if s.finished() => text(t.done).size(13).color(k.p.good).into(),
            s if s.going > 0 => muted(k, t.waits),
            _ => muted(k, t.paused_short),
        };
        let bytes = s.size.map_or("…".to_string(), size);
        let cells = [view::sum_bar(k, s), state, muted(k, bytes)];
        let fold = Msg::Many(many::Do::Fold(id));
        let tick = many::tick_all(app, k, &b);
        rows.push(row(id, tick, name, cells, s.seconds_left, fold));
        if b.open {
            rows.extend(b.fit.into_iter().map(|i| one(i, true)));
        }
    }
    let list = iced::widget::Column::with_children(rows).spacing(2);
    let mut all = column![titles, view::scroll(k, list)].spacing(8);
    if !has_panel(app)
        && let Some(r) = chosen(app)
    {
        let r = match r {
            Row::Many(b) => Row::Many(view::Bunch { open: false, ..b }), // the table has them
            r => r,
        };
        // Too narrow for the panel: the chosen one opens below the table. Its actions
        // must not push the table out of a low window.
        let card = scrollable(view::row(app, k, r)).style(style::scroll_style(k.p));
        all = all.push(container(card).max_height(app.height * 0.45));
    }
    all.into()
}

/// The panel is narrow, whatever the window is.
fn for_panel(k: Kit) -> Kit {
    Kit {
        room: PANEL - 36.0,
        narrow: true,
        ..k
    }
}

fn fact<'a>(k: Kit, name: &'static str, value: String) -> El<'a> {
    let v = text(value).size(13).into();
    line(k.rtl, vec![muted(k, name), space::horizontal().into(), v]).into()
}

fn about_group<'a>(app: &'a App, k: Kit, b: view::Bunch<'a>) -> El<'a> {
    let k = for_panel(k);
    let (t, s) = (k.t, &b.sum);
    let c = column![
        space().height(234),
        wide(k, text(&b.g.name).size(15).font(MEDIUM)),
        view::sum_line(k, s),
        space().height(2),
        fact(k, t.progress, format!("{:.1}%", s.share * 100.0)),
        fact(k, t.size, s.size.map_or("…".into(), size)),
        view::sum_buttons(app, k, &b),
    ];
    panel(k, c)
}

fn panel<'a>(k: Kit, c: iced::widget::Column<'a, Msg>) -> El<'a> {
    let c = c.spacing(8).align_x(start(k.rtl)).width(Fill);
    let c = scrollable(container(c).padding([0, 18])).style(style::scroll_style(k.p));
    let c = container(c)
        .padding(iced::Padding::ZERO.bottom(12))
        .width(PANEL)
        .height(Fill)
        .style(style::edge_style(k.p));
    line(k.rtl, vec![hair(k), c.into()]).into()
}

fn inspector<'a>(app: &'a App, k: Kit, i: &'a Item) -> El<'a> {
    let k = for_panel(k);
    let t = k.t;
    let fact = |name, value| fact(k, name, value);
    let live = i.live.as_ref().map(|l| &l.progress);
    let share = match i.size {
        Some(s) if s > 0 => format!("{:.1}%", i.received as f64 / s as f64 * 100.0),
        _ => "…".into(),
    };
    let host = url::Url::parse(&i.link)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| "Torrent".into());
    let mut c = column![
        space().height(234),
        wide(k, text(&i.name).size(15).font(MEDIUM)),
        view::state_line(app, k, i),
        space().height(2),
        fact(t.progress, share),
        fact(t.size, i.size.map_or("…".into(), size)),
        fact(t.source, shorten(&host, 26)),
    ];
    if let Some(p) = live {
        c = c.push(fact(t.connections_short, p.connections.to_string()));
    }
    if let Some(s) = i.torrent.as_ref().filter(|s| s.given > 0) {
        c = c.push(fact(t.given, size(s.given)));
    }
    if let Status::Problem { code, text } = &i.status {
        c = c.push(view::problem(app, k, i, code, text));
    }
    if let Some(e) = view::lost(k, i) {
        c = c.push(e);
    }
    panel(k, c.push(view::buttons_of(app, k, i)))
}

// ---------------------------------------------------------------- history

fn history<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    if app.history.is_empty() {
        let words = column![
            glyph(icon::CLOCK, 34.0).color(k.p.accent),
            text(t.history_empty).size(16).font(MEDIUM)
        ]
        .spacing(14)
        .align_x(Center);
        return container(words).center(Fill).into();
    }
    let now = crate::list::now();
    let today = day(now);
    // The last 30 days, oldest first.
    let mut days = [0u64; 30];
    let mut files = 0;
    for p in &app.history {
        let ago = today - day(p.at);
        if (0..30).contains(&ago) {
            days[29 - ago as usize] += p.size;
            files += 1;
        }
    }
    let most = *days.iter().max().unwrap_or(&1) as f32;
    let shares: Vec<f32> = days.iter().map(|d| *d as f32 / most.max(1.0)).collect();
    let search = text_input(t.search_history, &app.history_search)
        .id(SEARCH_BOX)
        .on_input(Msg::HistorySearch)
        .size(13)
        .padding([8, 12])
        .width(220)
        .align_x(start(k.rtl))
        .style(style::input_style(k.p));
    let sum = column![
        text(size(days.iter().sum())).size(26).font(SEMIBOLD),
        muted(k, i18n::in_a_month(k.l, files)),
    ]
    .align_x(start(k.rtl));
    let top = line(
        k.rtl,
        vec![
            sum.into(),
            space::horizontal().into(),
            field(k, &app.history_search, search),
        ],
    );
    let chart = Matrix::columns(&shares, 10, k.p.accent, k.p.border);
    let chart = container(chart).center_x(Fill).clip(true);
    let head = container(column![top, chart].spacing(14))
        .padding(16)
        .style(style::boxed(k.p.card, k.p.border, k.p.round));

    let want = app.history_search.trim().to_lowercase();
    let fits = |p: &&Past| {
        want.is_empty() || p.name.to_lowercase().contains(&want) || p.link.contains(&want)
    };
    let mut all = column![head].spacing(8);
    let mut last = None;
    // Enough for a long look back; the search reaches the rest.
    for p in app.history.iter().rev().filter(fits).take(200) {
        let d = day(p.at);
        if last != Some(d) {
            last = Some(d);
            let name = i18n::day(k.l, today - d, p.at);
            all = all.push(
                container(wide(k, text(name).size(14).font(SEMIBOLD)))
                    .padding(iced::Padding::ZERO.top(10)),
            );
        }
        all = all.push(past(k, p));
    }
    if last.is_none() {
        all = all.push(container(muted(k, t.nothing_found)).padding(20));
    }
    let clear = act(
        k,
        Kind::Danger,
        icon::TRASH,
        t.clear_history,
        Msg::ClearHistory,
    );
    all = all.push(line(k.rtl, vec![muted(k, t.files_stay), clear.into()]).spacing(10));
    view::scroll(k, all)
}

fn past<'a>(k: Kit, p: &'a Past) -> El<'a> {
    let (c, tint) = style::file_type(&p.name, k.p.dark);
    let letters = ((k.room - 480.0) / 7.8).max(12.0) as usize;
    let cells = vec![
        glyph(c, 17.0).color(tint).into(),
        text(shorten(&p.name, letters)).size(14).into(),
        space::horizontal().into(),
        muted(k, size(p.size)),
        muted(k, i18n::clock(p.at)),
        act(
            k,
            Kind::Plain,
            icon::EXTERNAL,
            k.t.open,
            Msg::OpenPast(p.path.clone()),
        )
        .into(),
        act(
            k,
            Kind::Quiet,
            icon::DOWNLOAD,
            k.t.again,
            Msg::Again(p.link.clone()),
        )
        .into(),
    ];
    container(line(k.rtl, cells).spacing(14))
        .padding([7, 14])
        .style(style::boxed(k.p.card, k.p.border, k.p.round))
        .into()
}

/// Days since 1970, on the calendar on the wall.
fn day(at: u64) -> i64 {
    use chrono::{Datelike, Local, TimeZone};
    Local
        .timestamp_opt(at as i64, 0)
        .single()
        .map_or(0, |d| d.date_naive().num_days_from_ce() as i64)
}

/// A small drawing of a template, for choosing one.
pub fn sketch<'a>(k: Kit, t: Template) -> El<'a> {
    let p = k.p;
    let block = move |w: iced::Length, h: iced::Length, c| -> El<'a> {
        container(space().width(w).height(h))
            .style(style::boxed(c, c, 3.0))
            .into()
    };
    let fix = |n: f32| iced::Length::Fixed(n);
    let lines = |n: usize, h: f32| -> El<'a> {
        let v = (0..n).map(|_| block(Fill, fix(h), p.border));
        iced::widget::Column::with_children(v)
            .spacing(4)
            .width(Fill)
            .into()
    };
    let ring = |d: f32| -> El<'a> {
        container(space().width(d).height(d))
            .style(move |_| container::Style {
                border: iced::border::rounded(d).color(p.accent).width(d * 0.2),
                ..Default::default()
            })
            .into()
    };
    let inner: El<'a> = match t {
        Template::Strand => line(
            k.rtl,
            vec![
                block(fix(16.0), Fill, p.border),
                column![
                    line(
                        k.rtl,
                        vec![
                            block(fix(26.0), fix(9.0), p.text),
                            space::horizontal().into(),
                            ring(20.0)
                        ]
                    ),
                    lines(3, 7.0)
                ]
                .spacing(5)
                .into(),
            ],
        )
        .spacing(6)
        .into(),
        Template::Cockpit => line(
            k.rtl,
            vec![
                block(fix(7.0), Fill, p.border),
                lines(6, 5.0),
                column![ring(18.0), lines(2, 4.0)]
                    .spacing(5)
                    .width(28)
                    .align_x(Center)
                    .into(),
            ],
        )
        .spacing(6)
        .into(),
        Template::Phosphor => {
            let two = || line(false, vec![lines(1, 13.0), lines(1, 13.0)]).spacing(4);
            column![
                block(Fill, fix(6.0), p.border),
                Matrix::number("48", 2.0, p.accent, p.border),
                two(),
                two()
            ]
            .spacing(5)
            .into()
        }
        Template::DeepField => column![
            block(fix(60.0), fix(7.0), p.accent),
            container(lines(3, 8.0)).width(84),
            block(fix(44.0), fix(6.0), p.border)
        ]
        .spacing(6)
        .align_x(Center)
        .width(Fill)
        .into(),
    };
    container(inner)
        .padding(8)
        .width(Fill)
        .height(78)
        .clip(true)
        .style(style::boxed(p.back, p.border, 8.0))
        .into()
}
