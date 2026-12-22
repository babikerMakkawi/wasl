//! How the film looks: light, colours, filters, zoom, turning. Nothing of it changes the
//! file. The graphics card works it out while it draws, see `film.wgsl`.

use crate::i18n::T;
use crate::player::Player;
use crate::player::cinema::{Look, Shape};
use crate::ui::style::{self, Kind, MEDIUM, SEMIBOLD, icon, line, start};
use crate::ui::view::{El, Kit, act, wide};
use crate::{App, Msg};
use iced::widget::{button, column, container, scrollable, slider, text};
use iced::{Fill, Task};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Show,
    Set(What, f32),
    Filter(usize),
    Turn,
    Mirror,
    Shape(Shape),
    /// Larger or smaller, from the mouse wheel.
    Zoom(f32),
    /// The film is pulled; parts of the way it can move.
    Pan(f32, f32),
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Brightness,
    Contrast,
    Saturation,
    Gamma,
    Warmth,
    Hue,
    Sharp,
    Zoom,
}

/// Every slider: from, to, what is nothing, and what it sets.
type Row_ = (What, f32, f32, f32);
const ALL: [Row_; 8] = [
    (What::Brightness, -1.0, 1.0, 0.0),
    (What::Contrast, 0.0, 2.0, 1.0),
    (What::Saturation, 0.0, 2.0, 1.0),
    (What::Gamma, 0.4, 2.5, 1.0),
    (What::Warmth, -1.0, 1.0, 0.0),
    (What::Hue, -0.5, 0.5, 0.0),
    (What::Sharp, 0.0, 1.0, 0.0),
    (What::Zoom, 1.0, 8.0, 1.0),
];

const SHAPES: [Shape; 5] = [
    Shape::Own,
    Shape::Of(16.0 / 9.0),
    Shape::Of(4.0 / 3.0),
    Shape::Of(21.0 / 9.0),
    Shape::Full,
];

impl What {
    fn of(self, l: &mut Look) -> &mut f32 {
        match self {
            What::Brightness => &mut l.brightness,
            What::Contrast => &mut l.contrast,
            What::Saturation => &mut l.saturation,
            What::Gamma => &mut l.gamma,
            What::Warmth => &mut l.warmth,
            What::Hue => &mut l.hue,
            What::Sharp => &mut l.sharp,
            What::Zoom => &mut l.zoom,
        }
    }
    fn name(self, t: &'static T) -> &'static str {
        match self {
            What::Brightness => t.brightness,
            What::Contrast => t.contrast,
            What::Saturation => t.saturation,
            What::Gamma => t.gamma,
            What::Warmth => t.warmth,
            What::Hue => t.hue,
            What::Sharp => t.sharpness,
            What::Zoom => t.enlarge,
        }
    }
}

/// The filters, in the order of their names in `T`. They change the colours only.
const FILTERS: usize = 7;
fn filter(n: usize, old: Look) -> Look {
    let d = Look::default();
    let l = match n {
        1 => Look {
            contrast: 1.12,
            saturation: 1.35,
            sharp: 0.25,
            ..d
        },
        2 => Look {
            warmth: 0.45,
            saturation: 1.05,
            ..d
        },
        3 => Look { warmth: -0.45, ..d },
        4 => Look {
            saturation: 0.0,
            contrast: 1.08,
            ..d
        },
        5 => Look {
            sepia: 0.85,
            contrast: 0.95,
            ..d
        },
        // Easier for the eyes in the dark, and dark scenes can still be seen.
        6 => Look {
            brightness: -0.12,
            gamma: 1.25,
            warmth: 0.6,
            ..d
        },
        _ => d,
    };
    Look {
        zoom: old.zoom,
        pan: old.pan,
        turn: old.turn,
        mirror: old.mirror,
        shape: old.shape,
        ..l
    }
}

pub fn change(l: &mut Look, what: Do) {
    match what {
        Do::Show => {}
        Do::Set(w, v) => {
            let (_, from, to, none) = ALL.into_iter().find(|r| r.0 == w).expect("all are there");
            // The middle is easy to hit.
            let near = (v - none).abs() < (to - from) * 0.015;
            *w.of(l) = if near { none } else { v.clamp(from, to) };
        }
        Do::Filter(n) => *l = filter(n, *l),
        Do::Turn => l.turn = (l.turn + 1) % 4,
        Do::Mirror => l.mirror = !l.mirror,
        Do::Shape(s) => l.shape = s,
        Do::Zoom(by) => l.zoom = (l.zoom * 1.15f32.powf(by)).clamp(1.0, 8.0),
        Do::Pan(x, y) => l.pan = (l.pan.0 + x, l.pan.1 + y),
        Do::Reset => *l = Look::default(),
    }
    if l.zoom < 1.01 && l.shape != Shape::Full {
        (l.zoom, l.pan) = (1.0, (0.0, 0.0));
    }
    l.pan = (l.pan.0.clamp(-1.0, 1.0), l.pan.1.clamp(-1.0, 1.0));
}

impl App {
    pub fn tune(&mut self, what: Do) -> Task<Msg> {
        if let Some(p) = &mut self.player {
            p.stirred = std::time::Instant::now();
            match what {
                Do::Show => {
                    p.tune = !p.tune;
                    p.captions.open = false;
                }
                _ => change(&mut p.look, what),
            }
        }
        Task::none()
    }
}

/// So many in a line. (A row that wraps by itself puts the first ones last in Arabic.)
pub fn rows<'a>(k: Kit, all: Vec<El<'a>>, each: usize) -> El<'a> {
    let mut c = column![].spacing(4).align_x(start(k.rtl));
    let mut all = all.into_iter().peekable();
    while all.peek().is_some() {
        c = c.push(line(k.rtl, all.by_ref().take(each).collect()).spacing(4));
    }
    wide(k, c)
}

/// The panel beside the film, so that everybody sees at once what it does.
pub fn panel<'a>(k: Kit, p: &'a Player) -> El<'a> {
    let t = k.t;
    let chip = |on: bool, name: String, m: Do| -> El<'a> {
        let kind = if on { Kind::Chosen } else { Kind::Quiet };
        button(text(name).size(13).font(MEDIUM))
            .padding([6, 9])
            .style(style::button_style(k.p, kind))
            .on_press(Msg::Tune(m))
            .into()
    };
    let row = |v: Vec<El<'a>>| rows(k, v, 4);
    let title = |s: &'static str| text(s).size(13).font(SEMIBOLD).color(k.p.muted);
    let head = line(
        k.rtl,
        vec![
            wide(k, text(t.picture).size(16).font(SEMIBOLD)),
            act(k, Kind::Quiet, icon::X, t.shut, Msg::Tune(Do::Show)).into(),
        ],
    );
    let names = [
        t.f_none, t.f_vivid, t.f_warm, t.f_cool, t.f_grey, t.f_old, t.f_night,
    ];
    let filters = (0..FILTERS)
        .map(|n| chip(filter(n, p.look) == p.look, names[n].into(), Do::Filter(n)))
        .collect();
    let mut c = column![head, title(t.filters), row(filters)].spacing(10);
    let mut look = p.look;
    for (w, from, to, none) in ALL {
        let v = *w.of(&mut look);
        let shown = match w {
            What::Zoom => format!("{:.1}×", v),
            _ => match ((v - none) / (to - none) * 100.0).round() as i32 {
                0 => "0".to_string(),
                n => format!("{n:+}"),
            },
        };
        let words = line(
            k.rtl,
            vec![
                wide(k, text(w.name(t)).size(13)),
                text(shown).size(12).color(k.p.muted).into(),
            ],
        );
        let s = slider(from..=to, v, move |v| Msg::Tune(Do::Set(w, v)))
            .step((to - from) / 200.0)
            .default(none);
        c = c.push(column![words, s].spacing(4));
    }
    let sizes = [
        t.shape_own.to_string(),
        "16:9".into(),
        "4:3".into(),
        "21:9".into(),
        t.shape_full.to_string(),
    ];
    let sizes = SHAPES
        .into_iter()
        .zip(sizes)
        .map(|(s, n)| chip(p.look.shape == s, n, Do::Shape(s)))
        .collect();
    c = c.push(title(t.ratio)).push(row(sizes));
    c = c.push(row(vec![
        chip(p.look.turn > 0, t.turn.into(), Do::Turn),
        chip(p.look.mirror, t.mirror.into(), Do::Mirror),
    ]));
    if p.look != Look::default() {
        c = c.push(act(
            k,
            Kind::Plain,
            icon::RESTART,
            t.as_it_was,
            Msg::Tune(Do::Reset),
        ));
    }
    let c = c
        .width(Fill)
        .align_x(start(k.rtl))
        .padding(iced::Padding::new(16.0));
    container(scrollable(c).style(style::scroll_style(k.p)))
        .width(290)
        .max_height(620)
        .style(style::floating(k.p))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_leave_the_place_alone() {
        let mut l = Look::default();
        change(&mut l, Do::Zoom(8.0));
        change(&mut l, Do::Pan(0.5, -9.0));
        change(&mut l, Do::Turn);
        let (zoom, pan) = (l.zoom, l.pan);
        assert!(zoom > 2.0 && pan == (0.5, -1.0));
        change(&mut l, Do::Filter(4));
        assert!(l.saturation == 0.0 && l.zoom == zoom && l.pan == pan && l.turn == 1);
        change(&mut l, Do::Filter(0));
        assert!(l.saturation == 1.0 && l.zoom == zoom);
        // Back to its size it lies in the middle again.
        change(&mut l, Do::Zoom(-30.0));
        assert!(l.zoom == 1.0 && l.pan == (0.0, 0.0));
        change(&mut l, Do::Reset);
        assert_eq!(l, Look::default());
    }

    #[test]
    fn sliders_rest_where_nothing_changes() {
        let mut l = Look::default();
        for (w, from, to, none) in ALL {
            assert_eq!(*w.of(&mut l), none);
            change(&mut l, Do::Set(w, none + (to - from) * 0.01));
            assert_eq!(*w.of(&mut l), none, "{w:?}");
            change(&mut l, Do::Set(w, 99.0));
            assert_eq!(*w.of(&mut l), to);
            change(&mut l, Do::Set(w, none));
        }
    }
}
