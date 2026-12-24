//! The player page: what plays, its controls and its subtitles. Picture and
//! sound come from `cinema.rs`, the bytes from `thrust::play`.

pub mod caption;
pub mod cinema;
#[cfg(windows)]
mod codec;
pub mod float;
#[cfg(windows)]
mod hard;
pub mod plain;
#[cfg(windows)]
mod soft;
pub mod tune;

use crate::list::{Item, Status};
use crate::system::card;
use crate::ui::field::field;
use crate::ui::style::{self, Kind, SEMIBOLD, glyph, icon, line, start};
use crate::ui::view::{El, Kit, act, muted, shorten, wide};
use crate::{App, Msg};
use caption::Captions;
use cinema::{Film, Look, Now, Screen};
use iced::widget::{Shader, column, container, mouse_area, slider, space, stack, text, text_input};
use iced::{Center, Color, Fill};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use thrust::play::From;

/// Endings of films and songs, as in `style::file_type`.
pub const MEDIA: [&str; 19] = [
    "mp4", "mkv", "avi", "mov", "webm", "wmv", "flv", "m4v", "mpg", "mpeg", "ts", "mp3", "flac",
    "wav", "ogg", "opus", "m4a", "aac", "wma",
];

/// A film or song worth a "Play" button.
pub fn is_media(name: &str) -> bool {
    matches!(style::file_type(name, true).0, icon::VIDEO | icon::MUSIC)
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// What can be played of a download: number in the torrent (0 for a plain
/// file), name and size.
pub fn media(i: &Item) -> Vec<(usize, String, u64)> {
    match &i.torrent {
        Some(s) => {
            let all = s.shown().filter(|(n, f)| s.wants(*n) && is_media(&f.path));
            let mut all: Vec<_> = all
                .map(|(n, f)| (n, last(&f.path).to_string(), f.size))
                .collect();
            all.sort_by_key(|m| natural(&m.1));
            all
        }
        None => match i.size {
            Some(size) if is_media(&i.name) => vec![(0, i.name.clone(), size)],
            _ => vec![],
        },
    }
}

/// "Part 2" comes before "Part 10".
fn natural(s: &str) -> Vec<(String, u64)> {
    let mut out = vec![];
    let mut rest = s;
    while !rest.is_empty() {
        let a = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len());
        let b = rest[a..].find(|c: char| !c.is_ascii_digit());
        let b = b.map_or(rest.len(), |b| a + b);
        let number = rest[a..b].parse().unwrap_or(0);
        out.push((rest[..a].to_lowercase(), number));
        rest = &rest[b..];
    }
    out
}

/// Can it be played now, or at least soon?
pub fn can_play(i: &Item) -> bool {
    let here = match &i.status {
        Status::Finished => !i.missing(),
        _ if i.stream => false,
        Status::Problem { .. } => false,
        _ => match &i.live {
            Some(l) => l.progress.view.is_some() || i.torrent.is_some(),
            None => i.received > 0,
        },
    };
    here && !media(i).is_empty()
}

/// Subtitles in the same torrent.
fn subtitles(i: &Item) -> Vec<(usize, String, u64)> {
    let Some(s) = &i.torrent else { return vec![] };
    let is = |p: &str| matches!(thrust::filename::extension(p).as_str(), "srt" | "vtt");
    let all = s.shown().filter(|(n, f)| s.wants(*n) && is(&f.path));
    all.map(|(n, f)| (n, last(&f.path).to_string(), f.size))
        .collect()
}

/// Where the bytes of a file are right now.
pub fn source(app: &App, i: &Item, file: usize) -> From {
    let Some(s) = &i.torrent else {
        return match (&i.status, &i.path, &i.live) {
            (Status::Finished, Some(p), _) => From::File(p.clone()),
            (_, _, Some(l)) => l.progress.view.clone().map_or(From::Nowhere, From::Web),
            _ => From::Nowhere,
        };
    };
    match (&i.status, &i.path) {
        (Status::Finished, Some(p)) => {
            let inside: PathBuf = s
                .files
                .get(file)
                .map(|f| p.join(&f.path))
                .unwrap_or_default();
            From::File(if inside.is_file() { inside } else { p.clone() })
        }
        _ if i.live.is_some() => From::Torrent(app.torrents.clone(), s.hash.clone(), file),
        _ => From::Nowhere,
    }
}

/// Not a download: any film or song of this computer, and what lies beside it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    pub all: Vec<PathBuf>,
    pub at: usize,
}

impl Own {
    /// The others in its folder are its series: films beside a film, songs beside a song.
    pub fn new(path: &std::path::Path) -> Self {
        let kind = |p: &std::path::Path| style::file_type(&p.to_string_lossy(), true).0;
        let name = |p: &std::path::Path| {
            let n = p.file_name().unwrap_or_default();
            natural(&n.to_string_lossy())
        };
        let dir = path.parent().and_then(|d| std::fs::read_dir(d).ok());
        let all = dir.into_iter().flatten().flatten().take(20_000);
        let mut all: Vec<PathBuf> = all
            .map(|e| e.path())
            .filter(|p| kind(p) == kind(path) && p.is_file())
            .collect();
        all.sort_by_key(|p| name(p));
        let at = all.iter().position(|p| p == path).unwrap_or_else(|| {
            all = vec![path.to_path_buf()];
            0
        });
        Own { all, at }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.all[self.at]
    }

    /// Does the next one go on with the same story? In a folder full of films it does not.
    pub fn goes_on(&self) -> bool {
        let title = |p: &PathBuf| {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            thrust::subs::Title::read(&n)
        };
        let Some(next) = self.all.get(self.at + 1) else {
            return false;
        };
        let (a, b) = (title(&self.all[self.at]), title(next));
        a.episode.is_some() && b.episode.is_some() && a.words.eq_ignore_ascii_case(&b.words)
    }
}

/// No download has this number.
const NOBODY: u64 = u64::MAX;

/// Where the bytes are, of a download or of any other file.
pub fn bytes(app: &App, p: &Player, file: usize) -> From {
    match (&p.own, app.list.get(p.item)) {
        (Some(o), _) => From::File(o.path().to_path_buf()),
        (None, Some(i)) => source(app, i, file),
        _ => From::Nowhere,
    }
}

/// All parts of the series, and which of them is on.
pub fn series(app: &App, p: &Player) -> (Vec<usize>, Option<usize>) {
    let all: Vec<usize> = match &p.own {
        Some(o) => (0..o.all.len()).collect(),
        None => {
            let all = app.list.get(p.item).map(media).unwrap_or_default();
            all.into_iter().map(|m| m.0).collect()
        }
    };
    let here = all.iter().position(|n| *n == p.file);
    (all, here)
}

pub struct Player {
    /// The number of the download.
    pub item: u64,
    /// Or a file that is none.
    pub own: Option<Own>,
    pub file: usize,
    pub name: String,
    pub size: u64,
    pub url: String,
    pub screen: Option<Screen>,
    /// This computer has no engine for it.
    pub alone: bool,
    pub now: Now,
    pub full: bool,
    pub stirred: Instant,
    /// The person holds the slider here.
    pub held: Option<f64>,
    /// Go on from here as soon as it is ready.
    pub from: Option<f64>,
    pub tracks: Vec<(usize, String, u64)>,
    pub track: Option<usize>,
    pub lines: Vec<Line>,
    pub captions: Captions,
    pub look: Look,
    /// The panel for it is open.
    pub tune: bool,
    /// It plays in the small window, see `float.rs`.
    pub out: bool,
    /// Since when the computer is too slow for it.
    pub slow: Option<Instant>,
}

impl Player {
    pub fn new(i: &Item, file: usize, name: String, size: u64) -> Self {
        Player {
            item: i.id,
            own: None,
            file,
            name,
            size,
            url: String::new(),
            screen: None,
            alone: false,
            now: Now::default(),
            full: false,
            stirred: Instant::now(),
            held: None,
            from: i.watched.get(&file).map(|s| *s as f64),
            tracks: subtitles(i),
            track: None,
            lines: vec![],
            captions: Captions::default(),
            look: Look::default(),
            tune: false,
            out: false,
            slow: None,
        }
    }

    /// What the engine says now.
    pub fn hear(&mut self, now: Now) {
        self.now = now;
        if now.slow && self.slow.is_none() {
            self.slow = Some(Instant::now());
        }
    }

    /// Any file of this computer. `from`: where somebody stopped the last time.
    pub fn of_file(own: Own, size: u64, from: Option<f64>) -> Self {
        let name = own.path().file_name().unwrap_or_default();
        Player {
            item: NOBODY,
            file: own.at,
            name: name.to_string_lossy().into_owned(),
            size,
            url: String::new(),
            screen: None,
            alone: false,
            now: Now::default(),
            full: false,
            stirred: Instant::now(),
            held: None,
            from,
            tracks: vec![],
            track: None,
            lines: vec![],
            captions: Captions::default(),
            look: Look::default(),
            tune: false,
            out: false,
            slow: None,
            own: Some(own),
        }
    }

    pub fn key(&self) -> String {
        match &self.own {
            // The same number in another folder is another film.
            Some(o) => {
                use std::hash::{DefaultHasher, Hash, Hasher};
                let mut h = DefaultHasher::new();
                o.path().hash(&mut h);
                format!("own-{:x}", h.finish())
            }
            None => format!("{}-{}", self.item, self.file),
        }
    }

    /// In full screen the controls go away when the mouse rests.
    pub fn calm(&self) -> bool {
        self.full && self.now.playing && self.stirred.elapsed() > Duration::from_secs(3)
    }

    fn caption(&self) -> &str {
        let at = self.now.at - self.captions.delay;
        let n = self.lines.partition_point(|l| l.from <= at);
        let l = self.lines[..n].iter().rev().take(4).find(|l| at < l.to);
        l.map_or("", |l| &l.text)
    }
}

// -------------------------------------------------------------- subtitles

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub from: f64,
    pub to: f64,
    pub text: String,
}

/// Reads SRT and WebVTT. Old Arabic files are often not in UTF-8.
pub fn read_subtitles(bytes: &[u8]) -> Vec<Line> {
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        Err(_) => {
            let mut d = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
            d.feed(bytes, true);
            let e = d.guess(None, chardetng::Utf8Detection::Allow);
            e.decode(bytes).0.into_owned()
        }
    };
    let time = |s: &str| {
        let s = s.trim().split(' ').next()?.replace(',', ".");
        let mut all = 0.0;
        for p in s.split(':') {
            all = all * 60.0 + p.parse::<f64>().ok().filter(|p| *p >= 0.0)?;
        }
        Some(all)
    };
    let mut out: Vec<Line> = vec![];
    let mut open = false;
    for l in text.trim_start_matches('\u{feff}').lines() {
        let l = l.trim_end();
        let times = l.split_once("-->");
        let times = times.and_then(|(a, b)| Some((time(a)?, time(b)?)));
        if let Some((from, to)) = times {
            out.push(Line {
                from,
                to,
                text: String::new(),
            });
            open = true;
        } else if l.is_empty() {
            open = false;
        } else if open && let Some(o) = out.last_mut() {
            if !o.text.is_empty() {
                o.text.push('\n');
            }
            o.text += &without_marks(l);
        }
    }
    out.retain(|l| !l.text.trim().is_empty() && l.to > l.from);
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

/// Without `<i>` and `{\an8}`.
fn without_marks(s: &str) -> String {
    let mut out = String::new();
    let mut until = None;
    for c in s.chars() {
        match (until, c) {
            (Some(end), c) if c == end => until = None,
            (Some(_), _) => {}
            (None, '<') => until = Some('>'),
            (None, '{') => until = Some('}'),
            (None, c) => out.push(c),
        }
    }
    out
}

// ------------------------------------------------------------------- page

pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// Picture, subtitles, and what there is to say about them. `size`: of the subtitles,
/// `below`: the room under them.
pub fn stage<'a>(k: Kit, p: &'a Player, size: f32, below: f32, round: f32) -> El<'a> {
    let t = k.t;
    let words = |s: &'static str, about: Option<&'static str>| -> El<'a> {
        let mut c = column![text(s).size(18).font(SEMIBOLD)]
            .spacing(8)
            .align_x(Center);
        if let Some(a) = about {
            c = c.push(text(a).size(14).color(k.p.muted));
        }
        c.into()
    };
    let failed = p.alone || p.now.failed;
    let inside: El<'a> = if failed {
        let w = words(t.cannot_play, Some(t.cannot_about));
        column![w, other(k)].spacing(16).align_x(Center).into()
    } else if !p.now.ready || p.now.waiting {
        words(t.buffering, None)
    } else if p.now.picture.is_none() {
        let name = text(shorten(&p.name, 60)).size(22).font(SEMIBOLD);
        column![glyph(icon::MUSIC, 54.0).color(k.p.accent), name]
            .spacing(18)
            .align_x(Center)
            .into()
    } else {
        space().into()
    };
    let picture = p.now.picture.is_some();
    let black = p.full || picture;
    let back = if black { Color::BLACK } else { k.p.card };
    let mut stage = stack![
        container(space())
            .width(Fill)
            .height(Fill)
            .style(style::boxed(back, back, round))
    ];
    if let Some(s) = p.screen.as_ref().filter(|_| picture) {
        let film = Film {
            frames: s.frames.clone(),
            playing: p.now.playing,
            look: p.look,
            hand: !p.out,
            wheel: !p.out && (p.tune || p.look.zoom > 1.0),
        };
        stage = match card::here() {
            true => stage.push(Shader::new(film).width(Fill).height(Fill)),
            false => stage.push(plain::Screen(film)),
        };
    }
    stage = stage.push(container(inside).center(Fill));
    let caption = p.caption();
    if !caption.is_empty() {
        // Line by line: Arabic text must not be centred by itself.
        let one = |l: &'a str| -> El<'a> { text(l).size(size).color(Color::WHITE).into() };
        let words = iced::widget::Column::with_children(caption.lines().map(one)).align_x(Center);
        let dim = Color::from_rgba(0.0, 0.0, 0.0, 0.6);
        let words =
            container(words)
                .padding([4, 12])
                .style(style::boxed(dim, Color::TRANSPARENT, 8.0));
        stage = stage.push(
            container(words)
                .width(Fill)
                .height(Fill)
                .align_x(Center)
                .align_y(iced::Bottom)
                .padding(iced::Padding::ZERO.bottom(below)),
        );
    }
    // Once, and only for a while: it plays after all.
    let told = p.slow.is_some_and(|s| s.elapsed().as_secs() < 15);
    if told && !p.out && !failed {
        let note = column![
            text(t.too_slow).size(15).font(SEMIBOLD),
            text(t.too_slow_about).size(13).color(k.p.muted),
            other(k),
        ];
        let note = container(note.spacing(8).align_x(Center)).padding([12, 18]);
        let note = note.style(style::boxed(k.p.card, k.p.border, k.p.round));
        stage = stage.push(
            container(note)
                .width(Fill)
                .height(Fill)
                .align_x(Center)
                .padding(16),
        );
    }
    stage.into()
}

fn other<'a>(k: Kit) -> El<'a> {
    let (name, go) = (k.t.other_player, Msg::Elsewhere);
    act(k, Kind::Plain, icon::EXTERNAL, name, go).into()
}

pub fn page<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let Some(p) = &app.player else {
        return empty(app, k);
    };
    let film: El<'a> = if p.out {
        container(float::away(k))
            .center(Fill)
            .style(style::boxed(Color::BLACK, Color::BLACK, k.p.round))
            .into()
    } else {
        let below = if p.full && !p.calm() { 130.0 } else { 22.0 };
        let (size, round) = match p.full {
            true => (30.0, 0.0),
            false => (20.0, k.p.round),
        };
        let size = size * app.settings.subs.size as f32 / 100.0;
        stage(k, p, size, below, round)
    };
    // Its panel lies on the film, at the side where a line ends.
    let beside = |film: El<'a>| -> El<'a> {
        let panel = match (p.tune, p.captions.open) {
            _ if p.out => return film,
            (true, _) => tune::panel(k, p),
            (_, true) => caption::panel(app, k, p),
            _ => return film,
        };
        let side = if k.rtl { iced::Left } else { iced::Right };
        let panel = container(panel).padding(12);
        stack![film, container(panel).width(Fill).align_x(side)].into()
    };
    let mut area = mouse_area(film)
        .on_press(Msg::PlayPause)
        .on_double_click(Msg::FullScreen);
    if p.full {
        area = area.on_move(|_| Msg::Stir);
    }
    if p.full {
        let mut all = stack![beside(area.into())];
        if !p.calm() {
            let bar = container(controls(app, k, p))
                .padding([12, 18])
                .max_width(1100)
                .style(style::boxed(k.p.card, k.p.border, 16.0));
            all = all.push(
                container(bar)
                    .width(Fill)
                    .height(Fill)
                    .align_x(Center)
                    .align_y(iced::Bottom)
                    .padding(22),
            );
        }
        return all.into();
    }
    let name = shorten(&p.name, ((k.room - 400.0) / 8.4).max(16.0) as usize);
    let (sign, go) = (icon::FOLDER_OPEN, Msg::PickFilm);
    let stop = act(k, Kind::Quiet, icon::X, t.stop, Msg::StopPlaying);
    let head = vec![
        wide(k, text(name).size(17).font(SEMIBOLD)),
        act(k, Kind::Plain, sign, t.open_film, go).into(),
        other(k),
        stop.into(),
    ];
    let bar = container(controls(app, k, p))
        .padding([12, 16])
        .style(style::boxed(k.p.card, k.p.border, k.p.round));
    column![
        line(k.rtl, head).spacing(8),
        container(beside(area.into())).width(Fill).height(Fill),
        bar,
        space().height(4)
    ]
    .spacing(10)
    .height(Fill)
    .width(Fill)
    .into()
}

/// Nothing plays: what can be opened here.
fn empty<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let link = text_input(t.film_link, &app.film_link)
        .on_input(Msg::FilmLink)
        .on_submit(Msg::PlayLink)
        .padding([10, 14])
        .size(14)
        .style(style::input_style(k.p));
    let go = act(k, Kind::Plain, icon::PLAY, t.play, Msg::PlayLink);
    let link = line(
        k.rtl,
        vec![
            container(field(k, &app.film_link, link)).width(Fill).into(),
            go.into(),
        ],
    );
    // Each line by itself, as Arabic text must not be centred together.
    let muted = |s: &'static str| text(s).size(14).color(k.p.muted);
    let all = column![
        glyph(icon::VIDEO, 46.0).color(k.p.accent),
        text(t.film_title).size(22).font(SEMIBOLD),
        muted(t.film_about),
        act(k, Kind::Main, icon::FOLDER_OPEN, t.open_film, Msg::PickFilm),
        space().height(10),
        container(link.spacing(8)).max_width(520),
        muted(t.film_link_about),
    ];
    container(all.spacing(14).align_x(Center))
        .center(Fill)
        .padding(24)
        .into()
}

fn controls<'a>(app: &'a App, k: Kit, p: &'a Player) -> El<'a> {
    let t = k.t;
    let at = p.held.unwrap_or(p.now.at);
    let length = p.now.length.max(1.0);
    let time = |s: f64| text(clock(s)).size(13).color(k.p.muted);
    // Time runs from left to right, in every language.
    let seek = line(
        false,
        vec![
            time(at).into(),
            slider(0.0..=length, at.min(length), Msg::Hold)
                .step(0.5)
                .on_release(Msg::Let)
                .into(),
            time(p.now.length).into(),
        ],
    )
    .spacing(12);
    let playing = p.now.playing;
    let mut left: Vec<El<'a>> = vec![];
    let (all, here) = series(app, p);
    if here.is_some_and(|h| h > 0) {
        left.push(act(k, Kind::Quiet, icon::PLAY, t.previous, Msg::Other(-1)).into());
    }
    let (sign, name) = if playing {
        (icon::PAUSE, t.pause)
    } else {
        (icon::PLAY, t.play)
    };
    left.push(act(k, Kind::Main, sign, name, Msg::PlayPause).into());
    if here.is_some_and(|h| h + 1 < all.len()) {
        left.push(act(k, Kind::Quiet, icon::PLAY, t.next, Msg::Other(1)).into());
    }
    if !p.now.sound && p.now.ready {
        left.push(muted(k, t.no_sound));
    }
    left.push(space::horizontal().into());
    // In a narrow window the rest goes into a line of its own.
    let mut more: Vec<El<'a>> = vec![];
    let wide_enough = k.room > 900.0;
    if p.now.picture.is_some() || !p.tracks.is_empty() {
        let on = match p.captions.open || !p.lines.is_empty() {
            true => Kind::Chosen,
            false => Kind::Quiet,
        };
        let go = Msg::Captions(caption::Do::Show);
        more.push(act(k, on, icon::DOCUMENT, t.subtitles, go).into());
    }
    let volume = slider(0..=100u8, app.settings.volume, Msg::Volume)
        .on_release(Msg::Save)
        .width(90);
    left.push(muted(k, t.volume));
    left.push(volume.into());
    let picture = p.now.picture.is_some();
    if picture && !p.out {
        let on = if p.tune || p.look != Look::default() {
            Kind::Chosen
        } else {
            Kind::Quiet
        };
        more.push(act(k, on, icon::SUN, t.picture, Msg::Tune(tune::Do::Show)).into());
    }
    if picture {
        let (name, go) = match p.out {
            true => (t.pop_back, float::Do::Back),
            false => (t.pop_out, float::Do::Out),
        };
        more.push(act(k, Kind::Quiet, icon::WINDOW, name, Msg::Float(go)).into());
    }
    if !p.out {
        let (sign, name) = match p.full {
            true => (icon::X, t.window_again),
            false => (icon::EXTERNAL, t.full_screen),
        };
        more.push(act(k, Kind::Quiet, sign, name, Msg::FullScreen).into());
    }
    let mut all = column![seek].spacing(10).align_x(start(k.rtl));
    if wide_enough {
        left.append(&mut more);
    }
    all = all.push(line(k.rtl, left).spacing(8));
    if !more.is_empty() {
        all = all.push(line(k.rtl, more).spacing(4));
    }
    all.into()
}

/// "Film.ar.srt" -> "ar": what tells subtitles apart.
pub fn language(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |x| x.0);
    let tail = stem.rsplit(['.', '_', '-', ' ']).next().unwrap_or(stem);
    shorten(tail, 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitles_in_many_forms() {
        let srt = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\n<i>Hello</i>\r\n{\\an8}there\r\n\r\n2\r\n00:01:00,000 --> 00:01:02,000\r\nمرحبا\r\n";
        let l = read_subtitles(srt.as_bytes());
        assert_eq!(l.len(), 2);
        assert_eq!(
            (l[0].from, l[0].to, l[0].text.as_str()),
            (1.5, 3.0, "Hello\nthere")
        );
        assert_eq!((l[1].from, l[1].text.as_str()), (60.0, "مرحبا"));
        let vtt = "WEBVTT\n\nNOTE x\n\nintro\n00:02.000 --> 00:04.000 align:start\nHi\n";
        let l = read_subtitles(vtt.as_bytes());
        assert_eq!((l[0].from, l[0].to, l[0].text.as_str()), (2.0, 4.0, "Hi"));
        // Windows-1256, as in many old Arabic files.
        let mut old = b"1\n00:00:01,000 --> 00:00:02,000\n".to_vec();
        for _ in 0..6 {
            old.extend([0xE3, 0xD1, 0xCD, 0xC8, 0xC7, 0x20]); // مرحبا
        }
        assert!(read_subtitles(&old)[0].text.starts_with("مرحبا"));
        for bad in [
            "",
            "hello",
            "1 --> 2 --> 3",
            "--> \nx",
            "00:00:05,0 --> 00:00:01,0\nx",
        ] {
            assert!(read_subtitles(bad.as_bytes()).is_empty(), "{bad}");
        }
    }

    #[test]
    fn every_ending_is_known() {
        assert!(MEDIA.iter().all(|e| is_media(&format!("a.{e}"))));
    }

    #[test]
    fn what_lies_beside_a_film() {
        let d = tempfile::tempdir().unwrap();
        let all = [
            "Show s01e10.mkv",
            "Show s01e2.mkv",
            "Show s01e1.mkv",
            "song.mp3",
            "a.txt",
        ];
        for n in all {
            std::fs::write(d.path().join(n), "x").unwrap();
        }
        let o = Own::new(&d.path().join("Show s01e2.mkv"));
        let names: Vec<_> = o.all.iter().map(|p| p.file_name().unwrap()).collect();
        assert_eq!(
            names,
            ["Show s01e1.mkv", "Show s01e2.mkv", "Show s01e10.mkv"]
        );
        assert!(o.at == 1 && o.goes_on());
        assert!(
            !Own::new(&d.path().join("Show s01e10.mkv")).goes_on(),
            "the last one"
        );
        assert_eq!(Own::new(&d.path().join("song.mp3")).all.len(), 1);
        // Two films that only share a folder do not follow each other.
        std::fs::write(d.path().join("Zebra.mkv"), "x").unwrap();
        assert!(!Own::new(&d.path().join("Show s01e10.mkv")).goes_on());
        let gone = d.path().join("gone.mkv");
        assert_eq!(Own::new(&gone).path(), gone);
    }

    #[test]
    fn names_and_times() {
        assert!(natural("Part 2.mkv") < natural("part 10.mkv"));
        assert_eq!(language("Sintel.ar.srt"), "ar");
        assert_eq!(
            (clock(65.0), clock(3725.4)),
            ("1:05".into(), "1:02:05".into())
        );
    }
}
