//! The settings, as pages.

use crate::i18n::{self, Lang};
use crate::list::{self, Share};
use crate::pages::frame;
use crate::store::{AskFirst, OnClose, Settings};
use crate::system::{self, After, tray};
use crate::ui::look::{self, Field, Hsva, Mode, Motion, PRESETS, Shape, Template};
use crate::ui::picker::Picker;
use crate::ui::style::{self, Kind, MEDIUM, SEMIBOLD, glyph, icon, line, start};
use crate::ui::view::{El, Kit, act, muted, scroll, shorten, tip, wide};
use crate::{App, Msg};
use iced::widget::{Row, button, column, container, slider, space, text, text_input, toggler};
use iced::{Center, Color, Fill};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pref {
    General,
    Connection,
    Torrents,
    Schedule,
    Browsers,
    Looks,
}

pub const COLOR_BOX: &str = "color";

/// Text, what it means, and the thing to change, on one line.
fn set<'a>(k: Kit, name: &'a str, about: Option<&'a str>, what: impl Into<El<'a>>) -> El<'a> {
    let mut words = column![text(name).size(14)].align_x(start(k.rtl));
    if let Some(a) = about {
        words = words.push(text(a).size(12.5).color(k.p.muted));
    }
    let words = container(words.spacing(2))
        .width(Fill)
        .align_x(start(k.rtl));
    line(k.rtl, vec![words.into(), what.into()])
        .spacing(18)
        .into()
}

/// A name above something that needs the whole width.
fn block<'a>(k: Kit, name: &'a str, what: impl Into<El<'a>>) -> El<'a> {
    column![text(name).size(14), what.into()]
        .spacing(8)
        .align_x(start(k.rtl))
        .width(Fill)
        .into()
}

fn group<'a>(k: Kit, parts: Vec<El<'a>>) -> El<'a> {
    let mut c = column![].spacing(16).width(Fill);
    for p in parts {
        c = c.push(p);
    }
    container(c)
        .padding(18)
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.border, k.p.round))
        .into()
}

/// A few options side by side, one of them chosen.
pub fn pills<'a, V: PartialEq + Copy>(
    k: Kit,
    now: V,
    all: &[(V, &str)],
    msg: impl Fn(V) -> Msg,
) -> El<'a> {
    let v = all
        .iter()
        .map(|(v, name)| {
            let kind = if *v == now { Kind::Chosen } else { Kind::Quiet };
            button(text(name.to_string()).size(13).font(MEDIUM))
                .padding([6, 12])
                .style(style::button_style(k.p, kind))
                .on_press(msg(*v))
                .into()
        })
        .collect();
    container(line(k.rtl, v).spacing(3))
        .padding(3)
        .style(style::boxed(k.p.raised, k.p.border, k.p.round.min(12.0)))
        .into()
}

struct Change<'a>(&'a Settings);

impl Change<'_> {
    fn with(&self, f: impl Fn(&mut Settings)) -> Settings {
        let mut n = self.0.clone();
        f(&mut n);
        n
    }
}

fn switch<'a>(app: &App, on: bool, set: fn(&mut Settings, bool)) -> El<'a> {
    let n = app.settings.clone();
    toggler(on)
        .size(20)
        .on_toggle(move |v| {
            let mut n = n.clone();
            set(&mut n, v);
            Msg::Set(n)
        })
        .into()
}

/// Moves at once; written to disk when the mouse lets go.
fn sliding<'a>(
    app: &App,
    k: Kit,
    range: std::ops::RangeInclusive<u8>,
    now: u8,
    unit: &str,
    set: fn(&mut Settings, u8),
) -> El<'a> {
    let n = app.settings.clone();
    let bar = slider(range, now, move |v| {
        let mut n = n.clone();
        set(&mut n, v);
        Msg::Try(n)
    })
    .on_release(Msg::Save)
    .width(170);
    let value = container(text(format!("{now}{unit}")).size(13).color(k.p.muted)).width(48);
    line(k.rtl, vec![bar.into(), value.into()])
        .spacing(12)
        .into()
}

pub fn page<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let pages = [
        (Pref::Looks, icon::SUN, t.appearance),
        (Pref::General, icon::FOLDER_OPEN, t.general),
        (Pref::Connection, icon::LINK, t.connection),
        (Pref::Torrents, icon::DOWNLOAD, t.torrents),
        (Pref::Schedule, icon::CLOCK, t.schedule),
        (Pref::Browsers, icon::EXTERNAL, t.browsers),
    ];
    let tabs = pages.into_iter().map(|(p, c, name)| {
        let kind = if app.pref == p {
            Kind::Chosen
        } else {
            Kind::Quiet
        };
        act(k, kind, c, name, Msg::Pref(p)).into()
    });
    let tabs = line(k.rtl, tabs.collect()).spacing(4).wrap();
    let body = match app.pref {
        Pref::General => general(app, k),
        Pref::Connection => connection(app, k),
        Pref::Torrents => torrents(app, k),
        Pref::Schedule => schedule(app, k),
        Pref::Browsers => browsers(app, k),
        Pref::Looks => looks(app, k),
    };
    column![
        container(tabs).width(Fill).align_x(start(k.rtl)),
        scroll(k, container(body).max_width(950))
    ]
    .spacing(14)
    .height(Fill)
    .into()
}

fn general<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let s = &app.settings;
    let change = Change(s);
    let folder = line(
        k.rtl,
        vec![
            muted(k, shorten(&s.dir.display().to_string(), 40)),
            act(k, Kind::Plain, icon::FOLDER_OPEN, t.change, Msg::PickFolder).into(),
        ],
    )
    .spacing(10);
    let on_close = match tray::HERE {
        true => set(
            k,
            t.on_close,
            Some(t.on_close_about),
            pills(
                k,
                s.on_close,
                &[
                    (OnClose::Ask, t.close_ask),
                    (OnClose::Tray, t.stay),
                    (OnClose::Quit, t.quit),
                ],
                |v| Msg::Set(change.with(|n| n.on_close = v)),
            ),
        ),
        false => space::horizontal().height(0).into(),
    };
    let first = group(
        k,
        vec![
            set(k, t.folder, None, folder),
            set(
                k,
                t.sort,
                Some(t.sort_about),
                switch(app, s.sort, |n, v| n.sort = v),
            ),
            set(
                k,
                t.resume_on_start,
                None,
                switch(app, s.resume_on_start, |n, v| n.resume_on_start = v),
            ),
            set(
                k,
                t.watch_clipboard,
                Some(t.watch_about),
                switch(app, s.watch_clipboard, |n, v| n.watch_clipboard = v),
            ),
            set(
                k,
                t.quality,
                Some(t.quality_about),
                pills(
                    k,
                    s.quality,
                    &[
                        (None, t.best_quality),
                        (Some(1080), "1080p"),
                        (Some(720), "720p"),
                        (Some(480), "480p"),
                    ],
                    |v| Msg::Set(change.with(|n| n.quality = v)),
                ),
            ),
            set(
                k,
                t.ask_first,
                Some(t.ask_about),
                pills(
                    k,
                    s.ask,
                    &[
                        (AskFirst::Never, t.ask_never),
                        (AskFirst::Outside, t.ask_outside),
                        (AskFirst::Always, t.ask_always),
                    ],
                    |v| Msg::Set(change.with(|n| n.ask = v)),
                ),
            ),
            set(
                k,
                t.small_show,
                Some(t.small_about),
                switch(app, s.small, |n, v| n.small = v),
            ),
            on_close,
            set(
                k,
                t.language,
                None,
                pills(
                    k,
                    s.lang,
                    &[(Lang::En, "English"), (Lang::Ar, "العربية")],
                    |v| Msg::Set(change.with(|n| n.lang = v)),
                ),
            ),
        ],
    );
    if s.homes.is_empty() {
        return first;
    }
    // Where some kinds always go, and the way to forget it.
    let mut own = vec![wide(k, text(t.own_folders).size(15).font(SEMIBOLD))];
    for (kind, dir) in &s.homes {
        let icon = list::FOLDERS.iter().find(|(_, n)| n == kind);
        let name = icon.map_or(t.discs, |(c, _)| frame::kind_name(t, *c));
        let drop = Msg::Set(change.with(|n| drop(n.homes.remove(kind))));
        let parts = vec![
            muted(k, shorten(&dir.display().to_string(), 44)),
            act(k, Kind::Quiet, icon::X, t.remove, drop).into(),
        ];
        own.push(set(k, name, None, line(k.rtl, parts).spacing(10)));
    }
    column![first, group(k, own)].spacing(14).into()
}

fn connection<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let s = &app.settings;
    let change = Change(s);
    group(
        k,
        vec![
            set(
                k,
                t.at_once,
                None,
                pills(
                    k,
                    s.at_once,
                    &[(1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5"), (10, "10")],
                    |v| Msg::Set(change.with(|n| n.at_once = v)),
                ),
            ),
            set(
                k,
                t.connections,
                Some(t.connections_about),
                pills(
                    k,
                    s.connections,
                    &[
                        (None, t.auto),
                        (Some(4), "4"),
                        (Some(8), "8"),
                        (Some(16), "16"),
                    ],
                    |v| Msg::Set(change.with(|n| n.connections = v)),
                ),
            ),
            set(
                k,
                t.speed_limit,
                Some(t.limit_about),
                pills(
                    k,
                    s.limit,
                    &[
                        (None, t.off),
                        (Some(1), "1 MB/s"),
                        (Some(5), "5 MB/s"),
                        (Some(10), "10 MB/s"),
                    ],
                    |v| Msg::Set(change.with(|n| n.limit = v)),
                ),
            ),
            frame::limit(app, k),
        ],
    )
}

fn torrents<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let s = &app.settings;
    let change = Change(s);
    let pick = act(
        k,
        Kind::Plain,
        icon::FOLDER_OPEN,
        t.pick_torrent,
        Msg::PickTorrent,
    );
    let mut all = vec![
        set(k, t.pick_torrent, Some(t.pick_about), pick),
        set(
            k,
            t.share_after,
            Some(t.share_about),
            pills(
                k,
                s.share,
                &[
                    (Share::Never, t.no),
                    (Share::Same, t.as_much),
                    (Share::Always, t.always),
                ],
                |v| Msg::Set(change.with(|n| n.share = v)),
            ),
        ),
        set(
            k,
            t.upload_limit,
            None,
            pills(
                k,
                s.upload,
                &[
                    (None, t.off),
                    (Some(256), "256 KB/s"),
                    (Some(1024), "1 MB/s"),
                    (Some(5120), "5 MB/s"),
                ],
                |v| Msg::Set(change.with(|n| n.upload = v)),
            ),
        ),
        set(
            k,
            t.open_port,
            Some(t.open_port_about),
            switch(app, s.open_port, |n, v| n.open_port = v),
        ),
    ];
    if cfg!(windows) {
        let state: El<'a> = if app.magnets {
            glyph(icon::CHECK, 18.0).color(k.p.good).into()
        } else {
            act(k, Kind::Plain, icon::LINK, t.set_up, Msg::TakeMagnets).into()
        };
        all.insert(1, set(k, t.magnets, Some(t.magnets_about), state));
    }
    let places = [
        (
            "Internet Archive",
            t.archive_about,
            switch(app, s.search.archive, |n, v| n.search.archive = v),
        ),
        (
            "Academic Torrents",
            t.academic_about,
            switch(app, s.search.academic, |n, v| n.search.academic = v),
        ),
        (
            "FOSS Torrents",
            t.free_about,
            switch(app, s.search.free, |n, v| n.search.free = v),
        ),
        (
            "Blender Studio",
            t.films_about,
            switch(app, s.search.films, |n, v| n.search.films = v),
        ),
    ];
    let mut from = vec![wide(k, text(t.sources).size(15).font(SEMIBOLD))];
    from.extend(places.map(|(name, about, on)| set(k, name, Some(about), on)));
    from.extend(crate::pages::search::own_sources(app, k));
    column![group(k, all), group(k, from)].spacing(14).into()
}

fn schedule<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let s = &app.settings;
    let change = Change(s);
    let after = [
        (After::Nothing, t.nothing),
        (After::Sleep, t.sleep),
        (After::ShutDown, t.shut_down),
    ];
    group(
        k,
        vec![
            set(
                k,
                t.hours,
                Some(t.hours_about),
                pills(
                    k,
                    s.hours,
                    &[
                        (None, t.any_time),
                        (Some((0, 6)), "00 - 06"),
                        (Some((22, 7)), "22 - 07"),
                        (Some((17, 8)), "17 - 08"),
                    ],
                    |v: Option<system::Hours>| Msg::Set(change.with(|n| n.hours = v)),
                ),
            ),
            set(
                k,
                t.after,
                Some(t.after_about),
                pills(k, app.after, &after, Msg::SetAfter),
            ),
            set(
                k,
                t.keep_awake,
                None,
                switch(app, s.keep_awake, |n, v| n.keep_awake = v),
            ),
        ],
    )
}

fn browsers<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let (words, button) = if app.connected {
        (
            t.connect_steps,
            act(
                k,
                Kind::Plain,
                icon::FOLDER_OPEN,
                t.show_folder,
                Msg::ShowExtension,
            ),
        )
    } else {
        (
            t.connect_about,
            act(k, Kind::Main, icon::LINK, t.connect, Msg::Connect),
        )
    };
    group(k, vec![wide(k, text(words).size(14)), button.into()])
}

// ------------------------------------------------------------------ looks

fn looks<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let l = &app.settings.looks;
    let change = Change(&app.settings);

    let tiles = Template::ALL.map(|(v, name)| {
        let on = l.template == v;
        let words = text(name).size(13).font(MEDIUM);
        let tile = column![frame::sketch(k, v), words]
            .spacing(7)
            .align_x(Center);
        button(tile)
            .padding(8)
            .width(Fill)
            .style(style::tile_style(k.p, on))
            .on_press(Msg::Set(change.with(|n| n.looks.template = v)))
            .into()
    });
    let modes = pills(
        k,
        l.mode,
        &[
            (Mode::System, t.system),
            (Mode::Light, t.light),
            (Mode::Dark, t.dark),
        ],
        |v| Msg::Set(change.with(|n| n.looks.mode = v)),
    );
    let first = group(
        k,
        vec![
            block(k, t.template, line(k.rtl, tiles.into()).spacing(8)),
            set(k, t.mode, None, modes),
        ],
    );

    // Ready-made pairs, then every colour on its own.
    let pairs = PRESETS.iter().enumerate().map(|(i, p)| {
        let on = l.preset == i && l.own.is_empty();
        let b = button(two_colors(look::num(p.main), look::num(p.second)))
            .padding(4)
            .style(style::tile_style(k.p, on))
            .on_press(Msg::Set(change.with(|n| {
                n.looks.preset = i;
                n.looks.own.clear();
            })));
        tip(k, b, p.name)
    });
    let fields = Field::ALL.map(|f| field(app, k, f));
    let mut colors = vec![
        block(k, t.colors, line(k.rtl, pairs.collect()).spacing(6)),
        block(k, t.own_colors, wrap(k, fields.into())),
    ];
    if let Some((f, c)) = app.editing {
        colors.push(editor(app, k, f, c));
    }
    let second = group(k, colors);

    let motion = pills(
        k,
        l.motion,
        &[
            (Motion::Full, t.full),
            (Motion::Calm, t.calm),
            (Motion::Off, t.off_dots),
        ],
        |v| Msg::Set(change.with(|n| n.looks.motion = v)),
    );
    let shapes = [
        (Shape::Auto, t.auto),
        (Shape::Ring, t.ring),
        (Shape::Ribbons, t.ribbons),
        (Shape::Blob, t.blob),
        (Shape::Galaxy, t.galaxy),
        (Shape::Dust, t.dust),
        (Shape::Arrow, t.arrow),
        (Shape::Screen, t.screen),
    ];
    let shapes = pills(k, l.shape, &shapes, |v| {
        Msg::Set(change.with(|n| n.looks.shape = v))
    });
    let third = group(
        k,
        vec![
            set(k, t.dots, Some(t.dots_about), motion),
            block(k, t.shape, shapes),
            set(
                k,
                t.follow,
                None,
                switch(app, l.follow, |n, v| n.looks.follow = v),
            ),
            set(
                k,
                t.glow,
                None,
                sliding(app, k, 20..=150, l.glow, "%", |n, v| n.looks.glow = v),
            ),
        ],
    );

    let fourth = group(
        k,
        vec![
            set(
                k,
                t.zoom,
                None,
                sliding(app, k, 80..=140, l.zoom, "%", |n, v| n.looks.zoom = v),
            ),
            set(
                k,
                t.round,
                None,
                sliding(app, k, 0..=24, l.round, "", |n, v| n.looks.round = v),
            ),
            set(
                k,
                t.solid,
                Some(t.solid_about),
                sliding(app, k, 30..=100, l.solid, "%", |n, v| n.looks.solid = v),
            ),
            set(
                k,
                t.dotted,
                None,
                switch(app, l.dotted, |n, v| n.looks.dotted = v),
            ),
            set(
                k,
                t.compact,
                None,
                switch(app, l.compact, |n, v| n.looks.compact = v),
            ),
        ],
    );
    let share = line(
        k.rtl,
        vec![
            act(k, Kind::Plain, icon::COPY, t.copy_look, Msg::CopyLook).into(),
            act(
                k,
                Kind::Plain,
                icon::CLIPBOARD,
                t.paste_look,
                Msg::PasteLook,
            )
            .into(),
            act(k, Kind::Quiet, icon::RESTART, t.reset_look, Msg::ResetLook).into(),
        ],
    )
    .spacing(8);
    column![first, second, third, fourth, share]
        .spacing(12)
        .align_x(start(k.rtl))
        .into()
}

fn wrap<'a>(k: Kit, mut v: Vec<El<'a>>) -> El<'a> {
    if k.rtl {
        v.reverse();
    }
    Row::with_children(v).spacing(8).wrap().into()
}

fn dot<'a>(c: Color, edge: Color, d: f32) -> El<'a> {
    container(space().width(d).height(d))
        .style(style::boxed(c, edge, d / 2.0))
        .into()
}

fn two_colors<'a>(a: Color, b: Color) -> El<'a> {
    let half = |c| dot(c, Color::TRANSPARENT, 22.0);
    Row::with_children([half(a), half(b)]).spacing(-7.0).into()
}

fn field_name(t: &'static i18n::T, f: Field) -> &'static str {
    match f {
        Field::Main => t.c_main,
        Field::Second => t.c_second,
        Field::Problem => t.c_problem,
        Field::Back => t.c_back,
        Field::Panel => t.c_panel,
        Field::Text => t.c_text,
    }
}

fn field<'a>(app: &'a App, k: Kit, f: Field) -> El<'a> {
    let l = &app.settings.looks;
    let on = app.editing.is_some_and(|(x, _)| x == f);
    let c = l.color(f, app.system_dark);
    let name = text(field_name(k.t, f)).size(13).font(MEDIUM);
    let code = text(look::hex(c)).size(12).color(k.p.muted);
    let words = column![name, code].align_x(start(k.rtl));
    let inner = line(k.rtl, vec![dot(c, k.p.border, 26.0), words.into()]).spacing(10);
    button(inner)
        .padding([7, 12])
        .style(style::tile_style(k.p, on))
        .on_press(Msg::EditColor((!on).then_some(f)))
        .into()
}

fn editor<'a>(app: &'a App, k: Kit, f: Field, c: Hsva) -> El<'a> {
    let t = k.t;
    let now = Color::from(c);
    let picker = Picker::new(c, k.p.border, f != Field::Back, Msg::PickedColor, Msg::Save);
    let wrong = !app.typed_color.is_empty() && look::parse(&app.typed_color).is_none();
    // Codes read from the left in every language.
    let input = text_input("#39FF88", &app.typed_color)
        .id(COLOR_BOX)
        .on_input(Msg::TypedColor)
        .on_submit(Msg::Save)
        .size(14)
        .padding([9, 12])
        .style(style::input_style(k.p));
    let about = if wrong {
        text(t.color_wrong).color(k.p.bad)
    } else {
        text(t.color_about).color(k.p.muted)
    };
    let mut c = column![
        text(field_name(t, f)).size(14).font(SEMIBOLD),
        crate::ui::field::field(k, &app.typed_color, input),
        wide(k, about.size(12.5)),
    ]
    .spacing(9)
    .width(Fill);
    for n in look::notations(now) {
        let b = button(
            line(
                false,
                vec![
                    glyph(icon::COPY, 12.0).into(),
                    text(n.clone()).size(12.5).into(),
                ],
            )
            .spacing(8),
        )
        .padding([5, 8])
        .style(style::button_style(k.p, Kind::Quiet))
        .on_press(Msg::CopyText(n));
        c = c.push(b);
    }
    let back = act(
        k,
        Kind::Quiet,
        icon::RESTART,
        t.color_reset,
        Msg::ResetColor(f),
    );
    c = c.push(back);
    let both = line(
        k.rtl,
        vec![
            container(picker).width(Fill).into(),
            c.align_x(start(k.rtl)).into(),
        ],
    )
    .spacing(22)
    .align_y(iced::Top);
    container(both)
        .padding(16)
        .style(style::boxed(k.p.raised, k.p.border, k.p.round))
        .into()
}
