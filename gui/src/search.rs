//! The search page: one question, several sources, one list.

use crate::i18n;
use crate::look::Template;
use crate::style::{self, Kind as Look, MEDIUM, SEMIBOLD, glyph, icon, line, start};
use crate::view::{El, Kit, act, muted, scroll, shorten, size, tip, wide};
use crate::{App, Msg, SEARCH_BOX};
use iced::widget::{Column, button, column, container, space, text, text_input};
use iced::{Center, Fill};
use serde::{Deserialize, Serialize};
use thrust::Error;
use thrust::search::{Hit, Kind, Own, Place};
use thrust::torrent::hash_of;

/// Where to search. Part of the settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sources {
    pub archive: bool,
    pub academic: bool,
    pub free: bool,
    pub own: Vec<Own>,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            archive: true,
            academic: true,
            free: true,
            own: vec![],
        }
    }
}

impl Sources {
    pub fn places(&self) -> Vec<Place> {
        let built_in = [
            (self.archive, Place::Archive),
            (self.academic, Place::Academic),
            (self.free, Place::Free),
        ];
        let built_in = built_in.into_iter().filter(|(on, _)| *on).map(|(_, p)| p);
        let own = self.own.iter().cloned().map(Place::Own);
        built_in.chain(own).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Order {
    #[default]
    Best,
    Size,
    People,
}

/// One result, with what says whether it is the same as another.
pub struct Found {
    place: usize,
    /// How good it is within its source; 0 is best.
    rank: usize,
    pub key: String,
    pub hit: Hit,
}

#[derive(Default)]
pub struct Search {
    pub text: String,
    /// Grows with every question, so that late answers to old ones are ignored.
    pub round: u64,
    /// None: still searching.
    places: Vec<(Place, Option<Result<usize, Error>>)>,
    pub found: Vec<Found>,
    pub kind: Option<Kind>,
    pub order: Order,
    /// A new source being typed, and checked.
    pub own: Own,
    pub checking: bool,
}

pub fn key_of(link: &str) -> String {
    hash_of(link).unwrap_or_else(|| link.to_string())
}

impl Search {
    /// A new question. Gives the sources to ask.
    pub fn begin(&mut self, sources: &Sources) -> Vec<(usize, Place)> {
        self.round += 1;
        self.found.clear();
        self.kind = None;
        let all = sources.places();
        self.places = all.iter().map(|p| (p.clone(), None)).collect();
        all.into_iter().enumerate().collect()
    }

    pub fn answer(&mut self, round: u64, place: usize, r: Result<Vec<Hit>, Error>) {
        let Some(p) = self.places.get_mut(place).filter(|_| round == self.round) else {
            return;
        };
        p.1 = Some(r.as_ref().map(|v| v.len()).map_err(Error::clone));
        for (rank, hit) in r.unwrap_or_default().into_iter().enumerate() {
            let key = key_of(&hit.link);
            // The same torrent from two sources is one result.
            if let Some(f) = self.found.iter_mut().find(|f| f.key == key) {
                f.hit.seeds = f.hit.seeds.max(hit.seeds);
                f.rank = f.rank.min(rank);
                continue;
            }
            self.found.push(Found {
                place,
                rank,
                key,
                hit,
            });
        }
    }

    fn waiting(&self) -> bool {
        self.places.iter().any(|p| p.1.is_none())
    }

    fn shown(&self) -> Vec<&Found> {
        let fits = |f: &&Found| self.kind.is_none_or(|k| f.hit.kind == k);
        let mut v: Vec<_> = self.found.iter().filter(fits).collect();
        match self.order {
            // The best of every source first, then the second best...
            Order::Best => v.sort_by_key(|f| (f.rank, f.place)),
            Order::Size => v.sort_by_key(|f| std::cmp::Reverse(f.hit.size)),
            Order::People => v.sort_by_key(|f| std::cmp::Reverse(f.hit.seeds)),
        }
        v
    }
}

/// A file name of this kind, for its icon and colour.
fn example(k: Kind) -> &'static str {
    match k {
        Kind::Video => "a.mp4",
        Kind::Music => "a.mp3",
        Kind::Book => "a.pdf",
        Kind::Program => "a.exe",
        Kind::Picture => "a.png",
        Kind::Data => "a.zip",
        Kind::Other => "a",
    }
}

fn kind_name(t: &'static i18n::T, k: Kind) -> &'static str {
    match k {
        Kind::Video => t.video,
        Kind::Music => t.music,
        Kind::Book => t.books,
        Kind::Program => t.programs,
        Kind::Picture => t.images,
        Kind::Data => t.data,
        Kind::Other => t.others,
    }
}

pub fn page<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let s = &app.look;
    let right = k.rtl && s.text.is_empty();
    let input = text_input(t.look_for, &s.text)
        .id(SEARCH_BOX)
        .on_input(Msg::LookFor)
        .on_submit(Msg::Look)
        .size(16)
        .padding([13, 16])
        .align_x(start(right))
        .style(style::input_style(k.p));
    let words = vec![
        glyph(icon::SEARCH, 16.0).into(),
        text(t.search).size(15).font(SEMIBOLD).into(),
    ];
    let go = button(line(k.rtl, words).spacing(9))
        .padding([13, 22])
        .style(style::button_style(k.p, Look::Main))
        .on_press(Msg::Look);
    let mut all = column![line(k.rtl, vec![input.into(), go.into()]).spacing(10)]
        .spacing(12)
        .height(Fill);
    if s.places.is_empty() {
        return all.push(welcome(k)).into();
    }
    let mut head = column![sources(k, s)].spacing(10);
    if s.found.len() > 1 {
        head = head.push(filters(k, s));
    }
    // Right on top of the galaxy, words need a ground of their own.
    all = all.push(if app.settings.looks.template == Template::DeepField {
        container(head)
            .padding([10, 14])
            .style(style::boxed(k.p.card, k.p.border, k.p.round))
    } else {
        container(head)
    });
    let shown = s.shown();
    if shown.is_empty() {
        let words = if s.waiting() {
            t.looking
        } else {
            t.nothing_found
        };
        let words = text(words).size(17).color(k.p.muted);
        return all.push(container(words).center(Fill)).into();
    }
    let rows = shown.into_iter().take(300).map(|f| row(app, k, f));
    all.push(scroll(k, Column::with_children(rows).spacing(8)))
        .into()
}

fn welcome<'a>(k: Kit) -> El<'a> {
    let t = k.t;
    let soft = |s: &'a str| text(s).size(14).color(k.p.muted);
    let words = column![
        glyph(icon::SEARCH, 34.0).color(k.p.accent),
        text(t.look_title).size(19).font(SEMIBOLD),
        soft(t.look_about),
        soft(t.look_own),
        space().height(2),
        text(t.look_fair).size(13).color(k.p.muted),
    ]
    .spacing(10)
    .align_x(Center);
    container(words).center(Fill).into()
}

/// What every source said.
fn sources<'a>(k: Kit, s: &'a Search) -> El<'a> {
    let one = |(p, r): &'a (Place, Option<Result<usize, Error>>)| -> El<'a> {
        let name = text(p.name()).size(13).color(k.p.muted).into();
        let state: El<'a> = match r {
            None => text("…").size(13).color(k.p.accent).into(),
            Some(Ok(n)) => text(*n).size(13).font(MEDIUM).into(),
            Some(Err(e)) => {
                let (why, _) = i18n::source_problem(k.l, e);
                let mark = glyph(icon::ALERT, 14.0).color(k.p.warn);
                tip(k, mark, why)
            }
        };
        line(k.rtl, vec![name, state]).spacing(6).into()
    };
    let all = s.places.iter().map(one).collect();
    wide_row(k, line(k.rtl, all).spacing(18).wrap())
}

fn wide_row<'a>(k: Kit, e: impl Into<El<'a>>) -> El<'a> {
    container(e).width(Fill).align_x(start(k.rtl)).into()
}

fn filters<'a>(k: Kit, s: &'a Search) -> El<'a> {
    let t = k.t;
    let chip = |on: bool, name: &'a str, m: Msg| -> El<'a> {
        let kind = if on { Look::Chosen } else { Look::Quiet };
        button(text(name).size(13).font(MEDIUM))
            .padding([6, 11])
            .style(style::button_style(k.p, kind))
            .on_press(m)
            .into()
    };
    let kinds = [
        Kind::Video,
        Kind::Music,
        Kind::Book,
        Kind::Program,
        Kind::Picture,
        Kind::Data,
        Kind::Other,
    ];
    let here = |kind: &Kind| s.found.iter().any(|f| f.hit.kind == *kind);
    let mut v = vec![chip(s.kind.is_none(), t.all, Msg::HitKind(None))];
    for kind in kinds.into_iter().filter(here) {
        let on = s.kind == Some(kind);
        v.push(chip(on, kind_name(t, kind), Msg::HitKind(Some(kind))));
    }
    v.push(container(muted(k, t.sort_by)).padding([0, 8]).into());
    for (o, name) in [
        (Order::Best, t.best),
        (Order::Size, t.size),
        (Order::People, t.people),
    ] {
        v.push(chip(s.order == o, name, Msg::Order(o)));
    }
    wide_row(k, line(k.rtl, v).spacing(3).wrap())
}

fn row<'a>(app: &'a App, k: Kit, f: &'a Found) -> El<'a> {
    let t = k.t;
    let h = &f.hit;
    let (c, tint) = style::file_type(example(h.kind), k.p.dark);
    let letters = ((k.room - 250.0) / 7.4).max(14.0) as usize;
    let short = shorten(&h.title, letters);
    let cut = short != h.title;
    let name = text(short).size(14).font(MEDIUM);
    let name: El<'a> = if cut {
        tip(k, name, &h.title)
    } else {
        name.into()
    };
    let mut facts: Vec<El<'a>> = vec![];
    let mut add = |e: El<'a>| {
        if !facts.is_empty() {
            facts.push(muted(k, "·"));
        }
        facts.push(e);
    };
    if let Some(s) = h.size {
        add(muted(k, size(s)));
    }
    match h.seeds {
        Some(0) => add(text(t.nobody).size(13).color(k.p.warn).into()),
        Some(n) => {
            let words = text(i18n::sharing_now(k.l, n as usize)).size(13);
            add(words.color(k.p.good).into());
        }
        None if h.web => add(text(t.on_web).size(13).color(k.p.good).into()),
        None => {}
    }
    if let Some(y) = h.year {
        add(muted(k, y.to_string()));
    }
    if let Some((p, _)) = app.look.places.get(f.place) {
        add(muted(k, p.name()));
    }
    let words = column![name, line(k.rtl, facts).spacing(7)]
        .spacing(4)
        .align_x(start(k.rtl))
        .width(Fill);
    let mut cells = vec![glyph(c, 18.0).color(tint).into(), words.into()];
    if let Some(p) = &h.page {
        let open = button(glyph(icon::EXTERNAL, 15.0))
            .padding(8)
            .style(style::button_style(k.p, Look::Quiet))
            .on_press(Msg::OpenPage(p.clone()));
        cells.push(tip(k, open, t.open_in_browser));
    }
    let mut mine = app.list.items.iter();
    let have = mine.any(|i| match &i.torrent {
        Some(s) => s.hash == f.key,
        None => i.link == f.key,
    });
    cells.push(if have {
        let parts = vec![
            glyph(icon::CHECK, 14.0).color(k.p.good).into(),
            text(t.in_list).size(13).color(k.p.good).into(),
        ];
        container(line(k.rtl, parts).spacing(6))
            .padding([7, 10])
            .into()
    } else {
        let go = Msg::Take(h.link.clone());
        act(k, Look::Plain, icon::DOWNLOAD, t.download, go).into()
    });
    container(line(k.rtl, cells).spacing(13))
        .padding([k.air.min(10), 14])
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.border, k.p.round))
        .into()
}

/// The sources somebody added, and a place to add another.
pub fn own_sources<'a>(app: &'a App, k: Kit) -> Vec<El<'a>> {
    let t = k.t;
    let mut all: Vec<El<'a>> = vec![];
    for (i, o) in app.settings.search.own.iter().enumerate() {
        let words = column![
            text(&o.name).size(14),
            text(shorten(&o.url, 60)).size(12.5).color(k.p.muted),
        ]
        .spacing(2)
        .align_x(start(k.rtl))
        .width(Fill);
        let gone = act(k, Look::Danger, icon::TRASH, t.remove, Msg::DropOwn(i));
        all.push(line(k.rtl, vec![words.into(), gone.into()]).into());
    }
    let field =
        |id: &'static str, hint: &'a str, value: &'a str, secret, msg: fn(String) -> Msg| {
            text_input(hint, value)
                .id(id)
                .on_input(msg)
                .on_submit(Msg::AddOwn)
                .secure(secret)
                .size(14)
                .padding([9, 12])
                .align_x(start(k.rtl && value.is_empty()))
                .style(style::input_style(k.p))
        };
    let own = &app.look.own;
    let name = field(OWN_NAME, t.own_name, &own.name, false, Msg::OwnName).width(150);
    let url = field(OWN_URL, t.own_url, &own.url, false, Msg::OwnUrl);
    let key = field(OWN_KEY, t.own_key, &own.key, true, Msg::OwnKey).width(130);
    let add: El<'a> = if app.look.checking {
        muted(k, t.checking)
    } else {
        act(k, Look::Plain, icon::PLUS, t.add, Msg::AddOwn).into()
    };
    let form = line(k.rtl, vec![name.into(), url.into(), key.into(), add]).spacing(8);
    all.push(
        column![
            wide(k, text(t.own_title).size(14)),
            wide(k, text(t.own_about).size(12.5).color(k.p.muted)),
            form,
        ]
        .spacing(7)
        .into(),
    );
    all
}

pub const OWN_NAME: &str = "own-name";
pub const OWN_URL: &str = "own-url";
pub const OWN_KEY: &str = "own-key";
