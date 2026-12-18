//! The player page: what plays, its controls and its subtitles. Picture and
//! sound come from `cinema.rs`, the bytes from `thrust::play`.

use crate::cinema::{Film, Now, Screen};
use crate::list::{Item, Status};
use crate::style::{self, Kind, MEDIUM, SEMIBOLD, glyph, icon, line, start};
use crate::view::{El, Kit, act, muted, shorten, wide};
use crate::{App, Msg};
use iced::widget::{Shader, button, column, container, mouse_area, slider, space, stack, text};
use iced::{Center, Color, Fill};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use thrust::play::From;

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
        Status::Finished => true,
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

pub struct Player {
    pub item: u64,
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
}

impl Player {
    pub fn new(i: &Item, file: usize, name: String, size: u64) -> Self {
        Player {
            item: i.id,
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
        }
    }

    pub fn key(&self) -> String {
        format!("{}-{}", self.item, self.file)
    }

    /// In full screen the controls go away when the mouse rests.
    pub fn calm(&self) -> bool {
        self.full && self.now.playing && self.stirred.elapsed() > Duration::from_secs(3)
    }

    fn caption(&self) -> &str {
        let at = self.now.at;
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
            o.text += &plain(l);
        }
    }
    out.retain(|l| !l.text.trim().is_empty() && l.to > l.from);
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

/// Without `<i>` and `{\an8}`.
fn plain(s: &str) -> String {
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

pub fn page<'a>(app: &'a App, k: Kit) -> El<'a> {
    let t = k.t;
    let Some(p) = &app.player else {
        return space().into();
    };
    let words = |s: &'static str, about: Option<&'static str>| -> El<'a> {
        let mut c = column![text(s).size(18).font(SEMIBOLD)]
            .spacing(8)
            .align_x(Center);
        if let Some(a) = about {
            c = c.push(text(a).size(14).color(k.p.muted));
        }
        c.into()
    };
    let other = || {
        act(
            k,
            Kind::Plain,
            icon::EXTERNAL,
            t.other_player,
            Msg::Elsewhere,
        )
    };
    let failed = p.alone || p.now.failed;
    let inside: El<'a> = if failed {
        let w = words(t.cannot_play, Some(t.cannot_about));
        column![w, other()].spacing(16).align_x(Center).into()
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
    let round = if p.full { 0.0 } else { k.p.round };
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
        };
        stage = stage.push(Shader::new(film).width(Fill).height(Fill));
    }
    stage = stage.push(container(inside).center(Fill));
    let caption = p.caption();
    if !caption.is_empty() {
        // Line by line: Arabic text must not be centred by itself.
        let size = if p.full { 30 } else { 20 };
        let one = |l: &'a str| -> El<'a> { text(l).size(size).color(Color::WHITE).into() };
        let words = iced::widget::Column::with_children(caption.lines().map(one)).align_x(Center);
        let dim = Color::from_rgba(0.0, 0.0, 0.0, 0.6);
        let words =
            container(words)
                .padding([4, 12])
                .style(style::boxed(dim, Color::TRANSPARENT, 8.0));
        let below = if p.full && !p.calm() { 130.0 } else { 22.0 };
        stage = stage.push(
            container(words)
                .width(Fill)
                .height(Fill)
                .align_x(Center)
                .align_y(iced::Bottom)
                .padding(iced::Padding::ZERO.bottom(below)),
        );
    }
    let mut area = mouse_area(stage)
        .on_press(Msg::PlayPause)
        .on_double_click(Msg::FullScreen);
    if p.full {
        area = area.on_move(|_| Msg::Stir);
    }
    if p.full {
        let mut all = stack![area];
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
    let name = shorten(&p.name, ((k.room - 260.0) / 8.4).max(16.0) as usize);
    let stop = act(k, Kind::Quiet, icon::X, t.stop, Msg::StopPlaying);
    let head = vec![
        wide(k, text(name).size(17).font(SEMIBOLD)),
        other().into(),
        stop.into(),
    ];
    let bar = container(controls(app, k, p))
        .padding([12, 16])
        .style(style::boxed(k.p.card, k.p.border, k.p.round));
    column![
        line(k.rtl, head).spacing(8),
        container(area).width(Fill).height(Fill),
        bar,
        space().height(4)
    ]
    .spacing(10)
    .height(Fill)
    .width(Fill)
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
    let all = app.list.get(p.item).map(media).unwrap_or_default();
    let here = all.iter().position(|m| m.0 == p.file);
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
    if !p.tracks.is_empty() {
        left.push(muted(k, t.subtitles));
        let chip = |on: bool, name: String, m: Msg| -> El<'a> {
            let kind = if on { Kind::Chosen } else { Kind::Quiet };
            button(text(name).size(13).font(MEDIUM))
                .padding([6, 9])
                .style(style::button_style(k.p, kind))
                .on_press(m)
                .into()
        };
        left.push(chip(
            p.track.is_none(),
            t.subs_off.into(),
            Msg::Subtitle(None),
        ));
        for (n, name, _) in p.tracks.iter().take(if k.room > 900.0 { 10 } else { 4 }) {
            left.push(chip(
                p.track == Some(*n),
                language(name),
                Msg::Subtitle(Some(*n)),
            ));
        }
    }
    let volume = slider(0..=100u8, app.settings.volume, Msg::Volume)
        .on_release(Msg::Save)
        .width(90);
    left.push(muted(k, t.volume));
    left.push(volume.into());
    let (sign, name) = if p.full {
        (icon::X, t.window_again)
    } else {
        (icon::EXTERNAL, t.full_screen)
    };
    left.push(act(k, Kind::Quiet, sign, name, Msg::FullScreen).into());
    column![seek, line(k.rtl, left).spacing(8)]
        .spacing(10)
        .align_x(start(k.rtl))
        .into()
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
    fn names_and_times() {
        assert!(natural("Part 2.mkv") < natural("part 10.mkv"));
        assert_eq!(language("Sintel.ar.srt"), "ar");
        assert_eq!(
            (clock(65.0), clock(3725.4)),
            ("1:05".into(), "1:02:05".into())
        );
    }
}
