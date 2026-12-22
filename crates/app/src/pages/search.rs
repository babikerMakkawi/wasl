//! The search page: shelves to look around on, one question to several sources, and
//! the addresses that people add themselves.

use crate::i18n;
use crate::ui::look::Template;
use crate::ui::style::{self, Kind as Look, MEDIUM, SEMIBOLD, glyph, icon, line, start};
use crate::ui::view::{El, Kit, act, muted, scroll, shorten, size, tip, wide};
use crate::{App, Msg, SEARCH_BOX};
use iced::widget::image::Handle;
use iced::widget::{Column, button, column, container, image, sensor, space, text, text_input};
use iced::{ContentFit, Fill};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use thrust::Error;
use thrust::search::{Hit, Kind, Own, Place, Shelf, Speaks};
use thrust::torrent::hash_of;

/// Where to search. Part of the settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sources {
    pub archive: bool,
    pub academic: bool,
    pub free: bool,
    /// The open films of the Blender Studio.
    pub films: bool,
    pub own: Vec<Own>,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            archive: true,
            academic: true,
            free: true,
            films: true,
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
            (self.films, Place::Films),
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

pub type Lying = Option<Result<Vec<Hit>, Error>>;

/// A picture of a result.
pub enum Pic {
    Asked,
    Here(Handle),
    None,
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
    /// What lies on the shelves. None: still asking.
    pub shelves: Vec<(Shelf, Lying)>,
    /// One shelf, all of it.
    pub open: Option<Shelf>,
    /// One result, looked at closely.
    pub peek: Option<Hit>,
    pub pictures: HashMap<String, Pic>,
    /// Links that were taken from here. Those of films change on the way.
    pub taken: HashSet<String>,
    /// The place for new addresses is open.
    pub adding: bool,
    /// A new source being typed, and how many are being looked at.
    pub own: Own,
    pub checking: usize,
    /// Addresses that did not work, and why.
    pub wrong: Vec<(String, &'static str)>,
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
        (self.open, self.peek) = (None, None);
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

    /// Shelves nobody has asked for yet, or that did not answer. Marks them as asked.
    pub fn missing(&mut self, sources: &Sources) -> Vec<Shelf> {
        let places = sources.places();
        let wanted = |s: &Shelf| places.contains(&s.place());
        self.shelves
            .retain(|(s, r)| wanted(s) && !matches!(r, Some(Err(_))));
        let there: Vec<_> = self.shelves.iter().map(|s| s.0).collect();
        let new = Shelf::ALL.into_iter().filter(wanted);
        let new: Vec<_> = new.filter(|s| !there.contains(s)).collect();
        self.shelves.extend(new.iter().map(|s| (*s, None)));
        self.shelves
            .sort_by_key(|(s, _)| Shelf::ALL.iter().position(|x| x == s));
        new
    }

    /// Back to where one came from.
    pub fn back(&mut self) {
        if self.peek.take().is_some() || self.open.take().is_some() {
            return;
        }
        self.round += 1; // late answers are for nobody
        (self.text, self.kind) = (String::new(), None);
        self.places.clear();
        self.found.clear();
    }

    fn waiting(&self) -> bool {
        self.places.iter().any(|p| p.1.is_none())
    }

    /// One entry for each title, with how many versions of it there are.
    fn titles(&self) -> Vec<(&Found, usize)> {
        let mut all: Vec<(&Found, usize)> = vec![];
        let mut at: HashMap<(Kind, String), usize> = HashMap::new();
        for f in self.shown() {
            let place = *at
                .entry((f.hit.kind, bare(&f.hit.title)))
                .or_insert(all.len());
            match all.get_mut(place) {
                Some(one) => one.1 += 1,
                None => all.push((f, 1)),
            }
        }
        all
    }

    fn versions(&self, h: &Hit) -> Vec<&Found> {
        let same = |f: &&Found| f.hit.kind == h.kind && bare(&f.hit.title) == bare(&h.title);
        self.shown().into_iter().filter(same).collect()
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

/// How good the picture is, if the title says so.
fn quality(title: &str) -> Option<&'static str> {
    let low = title.to_lowercase();
    let mut words = low.split(|c: char| !c.is_alphanumeric());
    words.find_map(|w| match w {
        "2160p" | "4k" | "uhd" => Some("4K"),
        "1080p" | "1080i" | "fhd" => Some("1080p"),
        "720p" => Some("720p"),
        "480p" | "dvdrip" => Some("480p"),
        _ => None,
    })
}

/// A title without what differs between versions of the same thing: everything from
/// the year, the quality or "version 2" on.
fn bare(title: &str) -> String {
    let low = title.to_lowercase();
    let words = low.split(|c: char| !c.is_alphanumeric());
    let year = |w: &str| {
        let fits = w.len() == 4 && (w.starts_with("19") || w.starts_with("20"));
        fits && w.parse::<u32>().is_ok()
    };
    let words = words.filter(|w| !w.is_empty()).enumerate();
    let ends = |w: &str| year(w) || quality(w).is_some() || w == "version";
    let words = words.take_while(|(i, w)| *i == 0 || !ends(w));
    let bare = words.map(|w| w.1).collect::<Vec<_>>().join(" ");
    if bare.is_empty() { low } else { bare }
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

fn shelf_name(t: &'static i18n::T, s: Shelf) -> &'static str {
    match s {
        Shelf::OpenFilms => t.open_films,
        Shelf::OldFilms => t.old_films,
        Shelf::Cartoons => t.cartoons,
        Shelf::Music => t.free_music,
        Shelf::AudioBooks => t.audio_books,
        Shelf::Books => t.books,
        Shelf::Programs => t.free_programs,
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
    let small = k.room < 640.0;
    let wordy = |i: char, word: &'a str, look: Look, m: Msg| {
        let mut words: Vec<El<'a>> = vec![glyph(i, 16.0).into()];
        if !small {
            words.push(text(word).size(15).font(SEMIBOLD).into());
        }
        button(line(k.rtl, words).spacing(9))
            .padding([13, if small { 15 } else { 20 }])
            .style(style::button_style(k.p, look))
            .on_press(m)
    };
    let go = wordy(icon::SEARCH, t.search, Look::Main, Msg::Look);
    let look = if s.adding { Look::Chosen } else { Look::Plain };
    let add = wordy(icon::PLUS, t.add_source, look, Msg::AddPlace);
    let mut all = column![
        line(
            k.rtl,
            vec![
                crate::ui::field::field(k, &s.text, input),
                go.into(),
                add.into()
            ]
        )
        .spacing(10)
    ]
    .spacing(12)
    .height(Fill);
    if s.adding {
        let form = Column::with_children(own_sources(app, k)).spacing(12);
        all = all.push(
            container(form)
                .padding(16)
                .width(Fill)
                .style(style::boxed(k.p.card, k.p.border, k.p.round)),
        );
    }
    if let Some(h) = &s.peek {
        return all.push(scroll(k, closely(app, k, h))).into();
    }
    if s.places.is_empty() {
        return all.push(browse(app, k)).into();
    }
    let mut head = column![line(k.rtl, vec![back(k), sources(k, s)]).spacing(12)].spacing(10);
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
    let shown = s.titles();
    if shown.is_empty() {
        let words = if s.waiting() {
            t.looking
        } else {
            t.nothing_found
        };
        let words = text(words).size(17).color(k.p.muted);
        return all.push(container(words).center(Fill)).into();
    }
    let rows = shown.into_iter().take(300).map(|(f, n)| {
        let place = s.places.get(f.place).map(|p| p.0.name());
        row(app, k, &f.hit, place, n)
    });
    all.push(scroll(k, Column::with_children(rows).spacing(8)))
        .into()
}

fn back<'a>(k: Kit) -> El<'a> {
    button(text(k.t.back).size(13).font(MEDIUM))
        .padding([6, 12])
        .style(style::button_style(k.p, Look::Plain))
        .on_press(Msg::LookBack)
        .into()
}

const CARD: f32 = 172.0;
const GAP: f32 = 12.0;

/// How many cards are beside each other, and how wide they are.
fn cards(k: Kit) -> (usize, f32) {
    let room = (k.room - 14.0).max(CARD);
    let n = ((room + GAP) / (CARD + GAP)).floor().max(1.0);
    (n as usize, ((room - GAP * (n - 1.0)) / n).floor())
}

fn browse<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let s = &app.look;
    let (n, width) = cards(k);
    let mut all = column![].spacing(24);
    // On top of moving dots, words need a ground of their own.
    let ground = |e: El<'a>| -> El<'a> {
        container(e)
            .padding([8, 12])
            .width(Fill)
            .style(style::boxed(
                k.p.back.scale_alpha(0.82),
                k.p.back.scale_alpha(0.0),
                k.p.round,
            ))
            .into()
    };
    if let Some(open) = s.open {
        let name = text(shelf_name(t, open)).size(19).font(SEMIBOLD);
        let head = line(k.rtl, vec![back(k), name.into()]).spacing(14);
        all = all.push(ground(head.into()));
        let mut lying = s.shelves.iter().filter(|x| x.0 == open);
        let hits = lying.find_map(|x| x.1.as_ref()?.as_ref().ok());
        let mut grid = column![].spacing(GAP);
        for some in hits.into_iter().flat_map(|h| h.chunks(n)) {
            grid = grid.push(shelf_row(app, k, some, width));
        }
        return scroll(k, all.push(grid));
    }
    let intro = column![
        wide(k, text(t.look_title).size(19).font(SEMIBOLD)),
        wide(k, text(t.look_fair).size(13).color(k.p.muted)),
    ]
    .spacing(4);
    all = all.push(ground(intro.into()));
    for (shelf, lying) in &s.shelves {
        let name = text(shelf_name(t, *shelf)).size(16).font(SEMIBOLD);
        let mut head: Vec<El<'a>> = vec![name.into(), space::horizontal().into()];
        let body: El<'a> = match lying {
            None => empty_row(k, n, width),
            Some(Ok(hits)) if hits.is_empty() => continue,
            Some(Ok(hits)) => {
                if hits.len() > n {
                    let more = button(text(t.see_all).size(13).font(MEDIUM))
                        .padding([5, 10])
                        .style(style::button_style(k.p, Look::Quiet))
                        .on_press(Msg::OpenShelf(*shelf));
                    head.push(more.into());
                }
                shelf_row(app, k, &hits[..hits.len().min(n)], width)
            }
            Some(Err(e)) => {
                let why = i18n::source_problem(k.l, e).0;
                wide(k, text(why).size(13).color(k.p.warn))
            }
        };
        let head = ground(line(k.rtl, head).into());
        all = all.push(column![head, body].spacing(8));
    }
    scroll(k, all)
}

/// While a shelf is on its way: its cards, still empty.
fn empty_row<'a>(k: Kit, n: usize, width: f32) -> El<'a> {
    let one = |_| -> El<'a> {
        container(space())
            .width(width)
            .height(width * 0.75 + 60.0)
            .style(style::boxed(k.p.card, k.p.border, k.p.round))
            .into()
    };
    line(k.rtl, (0..n).map(one).collect()).spacing(GAP).into()
}

fn shelf_row<'a>(app: &'a App, k: Kit, hits: &'a [Hit], width: f32) -> El<'a> {
    let one = |h: &'a Hit| -> El<'a> {
        let letters = ((width - 20.0) / 7.4) as usize;
        let mut facts = vec![];
        facts.extend(h.year.map(|y| muted(k, y.to_string())));
        facts.extend(h.size.map(|s| muted(k, size(s))));
        let words = column![
            text(shorten(&h.title, letters)).size(13.5).font(MEDIUM),
            line(k.rtl, facts).spacing(10),
        ]
        .spacing(3)
        .align_x(start(k.rtl));
        let words = container(words)
            .padding([9, 10])
            .width(Fill)
            .height(58)
            .align_x(start(k.rtl));
        let picture = picture(app, k, h, width - 2.0, width * 0.75);
        let card = button(column![picture, words])
            .padding(1)
            .width(width)
            .style(style::button_style(k.p, Look::Plain))
            .on_press(Msg::Peek(Box::new(h.clone())));
        tip(k, card, &h.title)
    };
    line(k.rtl, hits.iter().map(one).collect())
        .spacing(GAP)
        .align_y(iced::Top)
        .into()
}

/// Its picture, or the sign of its kind. A picture is fetched when it can be seen.
fn picture<'a>(app: &'a App, k: Kit, h: &'a Hit, width: f32, height: f32) -> El<'a> {
    let (c, tint) = style::file_type(example(h.kind), k.p.dark);
    let round = (k.p.round - 2.0).max(0.0);
    let sign = container(glyph(c, (height * 0.3).clamp(18.0, 40.0)).color(tint))
        .center_x(width)
        .center_y(height)
        .style(style::boxed(k.p.raised, k.p.raised, round));
    let Some(url) = &h.picture else {
        return sign.into();
    };
    match app.look.pictures.get(url) {
        Some(Pic::Here(p)) => image(p.clone())
            .width(width)
            .height(height)
            .content_fit(ContentFit::Cover)
            .border_radius(round)
            .into(),
        Some(Pic::None) => sign.into(),
        _ => sensor(sign)
            .key(url.clone())
            .on_show(|_| Msg::WantPicture(url.clone()))
            .anticipate(200)
            .into(),
    }
}

/// Everything about one result, and its versions.
fn closely<'a>(app: &'a App, k: Kit, h: &'a Hit) -> El<'a> {
    let t = k.t;
    let beside = k.room > 620.0;
    let w = if beside {
        280.0
    } else {
        (k.room - 50.0).min(280.0)
    };
    let mut words = column![
        text(&h.title).size(20).font(SEMIBOLD),
        line(k.rtl, facts(k, h, None)).spacing(7),
        line(k.rtl, buttons(app, k, h)).spacing(8).wrap(),
    ]
    .spacing(14)
    .align_x(start(k.rtl))
    .width(Fill);
    if let Some(p) = &h.page {
        let go = Msg::OpenPage(p.clone());
        words = words.push(act(k, Look::Quiet, icon::EXTERNAL, t.open_in_browser, go));
    }
    let picture = picture(app, k, h, w, w * 0.75);
    let top: El<'a> = if beside {
        line(k.rtl, vec![picture, words.into()])
            .spacing(22)
            .align_y(iced::Top)
            .into()
    } else {
        column![picture, words]
            .spacing(16)
            .align_x(start(k.rtl))
            .into()
    };
    let mut all = column![
        back(k),
        container(top)
            .padding(18)
            .width(Fill)
            .style(style::boxed(k.p.card, k.p.border, k.p.round)),
    ]
    .spacing(12)
    .align_x(start(k.rtl));
    let versions = app.look.versions(h);
    if versions.len() > 1 {
        let n = text(i18n::versions(k.l, versions.len()));
        all = all.push(wide(k, n.size(15).font(SEMIBOLD)));
        for f in versions {
            let place = app.look.places.get(f.place).map(|p| p.0.name());
            all = all.push(row(app, k, &f.hit, place, 1));
        }
    }
    all.into()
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

/// Size, how it comes, year and source.
fn facts<'a>(k: Kit, h: &'a Hit, place: Option<&'a str>) -> Vec<El<'a>> {
    let t = k.t;
    let mut facts: Vec<El<'a>> = vec![];
    let mut add = |e: El<'a>| {
        if !facts.is_empty() {
            facts.push(muted(k, "·"));
        }
        facts.push(e);
    };
    if let Some(q) = quality(&h.title) {
        add(text(q).size(13).font(SEMIBOLD).color(k.p.accent).into());
    }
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
    if let Some(p) = place {
        add(muted(k, p));
    }
    facts
}

fn buttons<'a>(app: &'a App, k: Kit, h: &'a Hit) -> Vec<El<'a>> {
    let t = k.t;
    let key = key_of(&h.link);
    let mut mine = app.list.items.iter();
    let have = app.look.taken.contains(&h.link)
        || mine.any(|i| match &i.torrent {
            Some(s) => s.hash == key,
            None => i.link == key,
        });
    if have {
        let parts = vec![
            glyph(icon::CHECK, 14.0).color(k.p.good).into(),
            text(t.in_list).size(13).color(k.p.good).into(),
        ];
        let mark = container(line(k.rtl, parts).spacing(6)).padding([7, 10]);
        return vec![mark.into()];
    }
    let take = |watch| Msg::Take(Box::new(h.clone()), watch);
    let mut v = vec![];
    if matches!(h.kind, Kind::Video | Kind::Music) && h.seeds != Some(0) {
        v.push(act(k, Look::Quiet, icon::PLAY, t.play, take(true)).into());
    }
    v.push(act(k, Look::Plain, icon::DOWNLOAD, t.download, take(false)).into());
    v
}

fn row<'a>(app: &'a App, k: Kit, h: &'a Hit, place: Option<&'a str>, versions: usize) -> El<'a> {
    let letters = ((k.room - 360.0) / 7.4).max(14.0) as usize;
    let short = shorten(&h.title, letters);
    let cut = short != h.title;
    let name = text(short).size(14).font(MEDIUM);
    let name: El<'a> = if cut {
        tip(k, name, &h.title)
    } else {
        name.into()
    };
    let mut about = facts(k, h, place);
    if versions > 1 {
        about.push(muted(k, "·"));
        let n = text(i18n::versions(k.l, versions)).size(13).font(MEDIUM);
        about.push(n.color(k.p.accent).into());
    }
    let words = column![name, line(k.rtl, about).spacing(7)]
        .spacing(5)
        .align_x(start(k.rtl))
        .width(Fill);
    let more = line(k.rtl, vec![picture(app, k, h, 76.0, 56.0), words.into()]).spacing(13);
    let more = button(more)
        .padding(0)
        .width(Fill)
        .style(move |_, _| button::Style {
            text_color: k.p.text,
            ..Default::default()
        })
        .on_press(Msg::Peek(Box::new(h.clone())));
    let mut cells: Vec<El<'a>> = vec![more.into()];
    cells.extend(buttons(app, k, h));
    container(line(k.rtl, cells).spacing(6))
        .padding([8, 10])
        .width(Fill)
        .style(style::boxed(k.p.card, k.p.border, k.p.round))
        .into()
}

/// The sources somebody added, and a place to add another.
pub fn own_sources<'a>(app: &'a App, k: Kit) -> Vec<El<'a>> {
    let t = k.t;
    let s = &app.look;
    let about = column![
        wide(k, text(t.own_title).size(15).font(SEMIBOLD)),
        // Each in a line of its own: long Arabic texts that wrap end up in the wrong place.
        wide(k, text(t.own_about).size(12.5).color(k.p.muted)),
        wide(k, text(t.own_kinds).size(12.5).color(k.p.muted)),
        wide(k, text(t.own_words).size(12.5).color(k.p.muted)),
    ];
    let mut all: Vec<El<'a>> = vec![about.spacing(5).into()];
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
    let url = field(OWN_URL, t.own_url, &s.own.url, false, Msg::OwnUrl);
    let key = field(OWN_KEY, t.own_key, &s.own.key, true, Msg::OwnKey).width(150);
    let mut form: Vec<El<'a>> = vec![
        crate::ui::field::field(k, &s.own.url, url),
        // A key is never copied out of here.
        crate::ui::field::field(k, "", key),
    ];
    if s.checking > 0 {
        form.push(muted(k, t.own_checking));
    } else {
        form.push(act(k, Look::Main, icon::PLUS, t.add, Msg::AddOwn).into());
        let many = act(k, Look::Plain, icon::CLIPBOARD, t.own_paste, Msg::PasteOwn);
        form.push(tip(k, many, t.own_paste_about));
    }
    all.push(line(k.rtl, form).spacing(8).into());
    for (url, why) in &s.wrong {
        let words = vec![
            glyph(icon::ALERT, 14.0).color(k.p.warn).into(),
            text(shorten(url, 50)).size(13).into(),
            text(*why).size(13).color(k.p.warn).into(),
        ];
        all.push(wide_row(k, line(k.rtl, words).spacing(8)));
    }
    for (i, o) in app.settings.search.own.iter().enumerate() {
        let what = match o.speaks {
            Speaks::Torznab => "Torznab",
            Speaks::Feed => t.a_feed,
            Speaks::Peertube => "PeerTube",
        };
        let name = vec![
            text(shorten(&o.name, 40)).size(14).font(MEDIUM).into(),
            text(what).size(12.5).color(k.p.accent).into(),
        ];
        let words = column![
            line(k.rtl, name).spacing(9),
            text(shorten(&o.url, 60)).size(12.5).color(k.p.muted),
        ]
        .spacing(2)
        .align_x(start(k.rtl))
        .width(Fill);
        let gone = act(k, Look::Danger, icon::TRASH, t.remove, Msg::DropOwn(i));
        all.push(line(k.rtl, vec![words.into(), gone.into()]).into());
    }
    all
}

/// Decoded, and small: a list of hundreds of them has to fit into memory.
pub fn small_picture(bytes: &[u8]) -> Option<Handle> {
    const SIDE: u32 = 420;
    let mut r = ::image::ImageReader::new(std::io::Cursor::new(bytes));
    let mut most = ::image::Limits::default();
    (most.max_image_width, most.max_image_height) = (Some(8000), Some(8000));
    most.max_alloc = Some(256 << 20);
    r.limits(most);
    let p = r.with_guessed_format().ok()?.decode().ok()?;
    let p = if p.width() > SIDE || p.height() > SIDE {
        p.thumbnail(SIDE, SIDE)
    } else {
        p
    };
    let p = p.into_rgba8();
    Some(Handle::from_rgba(p.width(), p.height(), p.into_raw()))
}

pub const OWN_URL: &str = "own-url";
pub const OWN_KEY: &str = "own-key";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_of_one_title() {
        for same in [
            "Old.Film.1968.1080p.mkv",
            "old film (1968) [720p]",
            "Old Film 4K",
            "Old Film (Version 2)",
            "Old Film",
        ] {
            assert_eq!(bare(same), "old film", "{same}");
        }
        assert_eq!(bare("1984 (1956)"), "1984");
        assert_ne!(bare("Old Film 2"), "old film");
        assert_eq!(bare("ليلة الموتى 1968"), "ليلة الموتى");
        assert_eq!(quality("x 2160p"), Some("4K"));
        assert_eq!(quality("X.1080p.y"), Some("1080p"));
        assert_eq!(quality("720 pages"), None);
    }

    #[test]
    fn pictures_are_decoded_and_made_small() {
        let mut png = std::io::Cursor::new(vec![]);
        let big = ::image::RgbImage::from_pixel(900, 300, ::image::Rgb([9, 200, 90]));
        big.write_to(&mut png, ::image::ImageFormat::Png).unwrap();
        let Some(Handle::Rgba { width, height, .. }) = small_picture(png.get_ref()) else {
            panic!("no picture");
        };
        assert_eq!((width, height), (420, 140));
        assert!(small_picture(b"<html>").is_none());
        assert!(small_picture(&png.get_ref()[..90]).is_none());
    }
}
