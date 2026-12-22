//! Everything a person can change about the looks, and how a handful of chosen
//! colours becomes a complete theme that stays readable.

use crate::ui::style::Palette;
use iced::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Template {
    /// Sidebar, big speed, a glowing ring.
    #[default]
    Strand,
    /// Icons, a table, and a panel about the chosen download.
    Cockpit,
    /// Top bar and dot-matrix numbers on a screen of dots.
    Phosphor,
    /// Cards floating over a galaxy, menu at the bottom.
    DeepField,
}

impl Template {
    pub const ALL: [(Template, &'static str); 4] = [
        (Template::Strand, "Strand"),
        (Template::Cockpit, "Cockpit"),
        (Template::Phosphor, "Phosphor"),
        (Template::DeepField, "Deep field"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Mode {
    System,
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Motion {
    #[default]
    Full,
    Calm,
    Off,
}

/// What the dots form. `Auto`: the template and the downloads decide.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Shape {
    #[default]
    Auto,
    Ring,
    Ribbons,
    Blob,
    Galaxy,
    Dust,
    Arrow,
    Screen,
}

/// The colours that can be changed one by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Field {
    Main,
    Second,
    Problem,
    Back,
    Panel,
    Text,
}

impl Field {
    pub const ALL: [Field; 6] = [
        Field::Main,
        Field::Second,
        Field::Problem,
        Field::Back,
        Field::Panel,
        Field::Text,
    ];
}

pub struct Preset {
    pub name: &'static str,
    pub main: u32,
    pub second: u32,
    pub problem: u32,
}

const fn preset(name: &'static str, main: u32, second: u32, problem: u32) -> Preset {
    Preset {
        name,
        main,
        second,
        problem,
    }
}

pub const PRESETS: [Preset; 8] = [
    preset("Phosphor", 0x39FF88, 0x10C9A0, 0xFF8A4C),
    preset("Ice", 0x4DFFB8, 0x2FA8FF, 0xFF9A5C),
    preset("Lime", 0xC8FF3D, 0x2FE07A, 0xFF7A6B),
    preset("White phosphor", 0xC9FFDC, 0x39FF88, 0xFFB454),
    preset("Amber", 0xFFB53D, 0xFF7A3D, 0xFF5C6C),
    preset("Violet", 0xB08CFF, 0x5C8CFF, 0xFF8A4C),
    preset("Rose", 0xFF7AB0, 0xFF9E6B, 0xFFC04D),
    preset("Indigo", 0x7C86FF, 0x14B8A6, 0xFF8A4C),
];

/// Saved with the settings, and what "Copy my look" puts in the clipboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub template: Template,
    pub mode: Mode,
    /// Index into `PRESETS`.
    pub preset: usize,
    /// Own colours, as #RRGGBBAA. They win over the preset.
    pub own: Vec<(Field, String)>,
    pub motion: Motion,
    pub shape: Shape,
    /// The dots react to the mouse.
    pub follow: bool,
    /// How bright the dots are, in percent.
    pub glow: u8,
    /// Corner radius of a card, in pixels.
    pub round: u8,
    /// Size of everything, in percent.
    pub zoom: u8,
    /// How solid panels are, in percent. Dots shine through the rest.
    pub solid: u8,
    /// Progress as dots instead of a solid bar.
    pub dotted: bool,
    /// Less air between downloads.
    pub compact: bool,
}

impl Default for Looks {
    fn default() -> Self {
        Looks {
            template: Template::Strand,
            mode: Mode::Dark,
            preset: 0,
            own: vec![],
            motion: Motion::Full,
            shape: Shape::Auto,
            follow: true,
            glow: 100,
            round: 14,
            zoom: 100,
            solid: 85,
            dotted: true,
            compact: false,
        }
    }
}

impl Looks {
    /// Numbers from a pasted look or an edited file must not break the window.
    pub fn sane(mut self) -> Self {
        self.preset = self.preset.min(PRESETS.len() - 1);
        self.glow = self.glow.clamp(20, 150);
        self.round = self.round.min(24);
        self.zoom = self.zoom.clamp(80, 140);
        self.solid = self.solid.clamp(30, 100);
        self.own.retain(|(_, c)| parse(c).is_some());
        self.own.truncate(Field::ALL.len());
        self
    }

    pub fn own(&self, f: Field) -> Option<Color> {
        let (_, c) = self.own.iter().find(|(x, _)| *x == f)?;
        parse(c)
    }

    pub fn set_own(&mut self, f: Field, c: Option<Color>) {
        self.own.retain(|(x, _)| *x != f);
        if let Some(c) = c {
            self.own.push((f, hex(c)));
        }
    }

    /// The colour in use, chosen or not. What the picker starts from.
    pub fn color(&self, f: Field, system_dark: bool) -> Color {
        if let Some(c) = self.own(f) {
            return c;
        }
        let p = self.palette(system_dark);
        match f {
            Field::Main => p.fill,
            Field::Second => p.second,
            Field::Problem => num(PRESETS[self.preset].problem),
            Field::Back => p.back,
            Field::Panel => p.card,
            Field::Text => p.text,
        }
    }

    /// The whole theme. Text in a colour is made darker or lighter until it
    /// can be read, whatever somebody picks.
    pub fn palette(&self, system_dark: bool) -> Palette {
        let set = &PRESETS[self.preset];
        let wanted = match self.mode {
            Mode::System => system_dark,
            Mode::Light => false,
            Mode::Dark => true,
        };
        let base = if wanted { num(0x050807) } else { num(0xF1F6F3) };
        // A see-through background has only the plain one behind it.
        let back = self
            .own(Field::Back)
            .map_or(base, |c| over(Color { a: 1.0, ..base }, c));
        // An own background decides for itself whether text is light or dark.
        let dark = light_of(back) < 0.18;
        let far = if dark { Color::WHITE } else { Color::BLACK };
        let step = |t| mix(back, far, t);

        let solid = self.solid as f32 / 100.0;
        let card = self.own(Field::Panel).unwrap_or(Color {
            a: solid,
            ..if dark { step(0.035) } else { Color::WHITE }
        });
        let seen = over(back, card);
        let text = self
            .own(Field::Text)
            .map(|c| over(seen, c))
            .unwrap_or(if dark { num(0xE8F4EC) } else { num(0x0B140F) });
        let text = readable(text, seen, 4.5);

        let fill = over(back, self.own(Field::Main).unwrap_or(num(set.main)));
        let second = over(back, self.own(Field::Second).unwrap_or(num(set.second)));
        let problem = over(back, self.own(Field::Problem).unwrap_or(num(set.problem)));
        let accent = readable(fill, seen, 4.5);
        let bad = readable(problem, seen, 4.5);
        let warn = readable(num(0xF5B14C), seen, 4.5);
        let soft = |c| mix(seen, c, if dark { 0.14 } else { 0.10 });
        Palette {
            back,
            card,
            raised: if dark { step(0.07) } else { step(0.045) },
            border: if dark { step(0.12) } else { step(0.13) },
            text,
            muted: readable(mix(text, seen, 0.36), seen, 4.5),
            accent,
            accent_soft: soft(fill),
            fill,
            on_fill: readable(num(0x03140A), fill, 4.5),
            second,
            glow: self.own(Field::Main).map_or(1.0, |c| c.a) * self.glow as f32 / 100.0,
            good: accent,
            warn,
            warn_soft: soft(warn),
            bad,
            bad_soft: soft(problem),
            problem,
            dark,
            round: self.round as f32,
        }
    }
}

pub fn num(c: u32) -> Color {
    Color::from_rgb8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |a: f32, b: f32| a + (b - a) * t;
    Color::from_rgb(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

/// A colour with transparency, laid over a solid one.
pub fn over(under: Color, c: Color) -> Color {
    mix(under, c, c.a)
}

/// Relative luminance, as WCAG defines it.
fn light_of(c: Color) -> f32 {
    let f = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (light_of(a), light_of(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The same colour, moved towards black or white until it can be read.
fn readable(c: Color, on: Color, need: f32) -> Color {
    let c = Color { a: 1.0, ..c };
    let to = if contrast(Color::WHITE, on) > contrast(Color::BLACK, on) {
        Color::WHITE
    } else {
        Color::BLACK
    };
    (0..=20)
        .map(|i| mix(c, to, i as f32 / 20.0))
        .find(|c| contrast(*c, on) >= need)
        .unwrap_or(to)
}

// ------------------------------------------------------------ reading colours

pub fn hex(c: Color) -> String {
    let [r, g, b, a] = c.into_rgba8();
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// Any way people write colours: #39f, 39FF88, #39FF88CC, 0x39FF88,
/// rgb(57 255 136 / 80%), 57, 255, 136, hsl(), hsv(), hwb(), lab(), lch(),
/// oklab(), oklch(), cmyk(78%, 0, 47%, 0), or a name like "tomato".
pub fn parse(s: &str) -> Option<Color> {
    let s = s.trim().trim_end_matches(';').to_ascii_lowercase();
    if s.is_empty() || s.len() > 120 {
        return None;
    }
    if let Some(c) = cmyk(&s) {
        return Some(c);
    }
    // Plain numbers are red, green, blue and perhaps how solid it is.
    let plain = s.contains([',', ' '])
        && s.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ',' | ' ' | '.' | '%' | '/'));
    let s = match s.strip_prefix("0x") {
        Some(h) => format!("#{h}"),
        None if plain => format!("rgb({s})"),
        None => s.replace("hsb(", "hsv(").replace("hsba(", "hsva("),
    };
    let c = csscolorparser::parse(&s).ok()?;
    let v = [c.r, c.g, c.b, c.a];
    v.iter()
        .all(|v| v.is_finite())
        .then(|| Color::from(v.map(|v| v.clamp(0.0, 1.0))))
}

fn cmyk(s: &str) -> Option<Color> {
    let inside = s.strip_prefix("cmyk(")?.strip_suffix(')')?;
    let v: Vec<f32> = inside
        .split([',', ' ', '/'])
        .filter(|p| !p.is_empty())
        .map(|p| match p.strip_suffix('%') {
            Some(n) => n.parse::<f32>().ok().map(|n| n / 100.0),
            // "78" without a sign means percent too; "0.78" a share.
            None => {
                let n = p.parse::<f32>().ok()?;
                Some(if n > 1.0 { n / 100.0 } else { n })
            }
        })
        .collect::<Option<_>>()?;
    let [c, m, y, k] = *v.first_chunk::<4>()?;
    let a = *v.get(4).unwrap_or(&1.0);
    let ok = v.len() <= 5 && v.iter().all(|n| (0.0..=1.0).contains(n));
    let f = |x: f32| (1.0 - x) * (1.0 - k);
    ok.then(|| Color::from_rgba(f(c), f(m), f(y), a))
}

/// The same colour in other notations, for copying.
pub fn notations(c: Color) -> [String; 3] {
    let h = Hsva::from(c);
    let [r, g, b, _] = c.into_rgba8();
    let solid = (c.a * 100.0).round();
    // HSV to HSL.
    let l = h.v * (1.0 - h.s / 2.0);
    let s = if l <= 0.0 || l >= 1.0 {
        0.0
    } else {
        (h.v - l) / l.min(1.0 - l)
    };
    let k = 1.0 - c.r.max(c.g).max(c.b);
    let ink = |x: f32| {
        if k >= 1.0 {
            0.0
        } else {
            ((1.0 - x - k) / (1.0 - k) * 100.0).round()
        }
    };
    [
        format!("rgb({r} {g} {b} / {solid}%)"),
        format!(
            "hsl({:.0} {:.0}% {:.0}% / {solid}%)",
            h.h * 360.0,
            s * 100.0,
            l * 100.0
        ),
        format!(
            "cmyk({}%, {}%, {}%, {}%)",
            ink(c.r),
            ink(c.g),
            ink(c.b),
            (k * 100.0).round()
        ),
    ]
}

/// What the picker works with: hue, saturation, brightness, how solid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsva {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub a: f32,
}

impl From<Color> for Hsva {
    fn from(c: Color) -> Self {
        let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
        let d = max - min;
        let h = if d <= 0.0 {
            0.0
        } else if max == c.r {
            ((c.g - c.b) / d).rem_euclid(6.0)
        } else if max == c.g {
            (c.b - c.r) / d + 2.0
        } else {
            (c.r - c.g) / d + 4.0
        };
        Hsva {
            h: h / 6.0,
            s: if max <= 0.0 { 0.0 } else { d / max },
            v: max,
            a: c.a,
        }
    }
}

impl From<Hsva> for Color {
    fn from(c: Hsva) -> Self {
        let f = |n: f32| {
            let k = (n + c.h * 6.0).rem_euclid(6.0);
            c.v - c.v * c.s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Color::from_rgba(f(5.0), f(3.0), f(1.0), c.a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_way_to_write_a_colour() {
        for s in [
            "#39FF88",
            "39ff88",
            " #39FF88FF; ",
            "0x39FF88",
            "rgb(57, 255, 136)",
            "rgb(57 255 136 / 100%)",
            "57, 255, 136",
            "57 255 136",
            "hsl(144, 100%, 61.2%)",
            "hsv(144, 77.6%, 100%)",
            "hsb(144, 77.6%, 100%)",
            "cmyk(77.6%, 0%, 46.7%, 0%)",
            "cmyk(77.6 0 46.7 0)",
        ] {
            let c = parse(s).unwrap_or_else(|| panic!("{s}"));
            let [r, g, b, a] = c.into_rgba8();
            let near = |x: u8, y: u8| x.abs_diff(y) <= 1;
            assert!(
                near(r, 57) && near(g, 255) && near(b, 136) && a == 255,
                "{s}: {}",
                hex(c)
            );
        }
        assert_eq!(hex(parse("#3f8").unwrap()), "#33FF88");
        assert_eq!(hex(parse("#3f88").unwrap()), "#33FF8888");
        assert_eq!(hex(parse("rgba(255,0,0,.5)").unwrap()), "#FF000080");
        assert_eq!(hex(parse("tomato").unwrap()), "#FF6347");
        assert!(parse("oklch(0.88 0.22 152)").is_some() && parse("hwb(144 22% 0%)").is_some());
        for bad in ["", "#12", "#ggg", "hello", "rgb(", "cmyk(1,2)", "12"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        assert!(parse(&"9".repeat(5000)).is_none());
    }

    #[test]
    fn the_picker_keeps_the_colour() {
        for s in ["#39FF88", "#000000", "#FFFFFF", "#123456", "#FF000040"] {
            let c = parse(s).unwrap();
            assert_eq!(hex(Color::from(Hsva::from(c))), s);
        }
        let c = parse("#39FF8880").unwrap();
        for n in notations(c).iter().take(2) {
            let back = parse(n).unwrap().into_rgba8();
            let same = back
                .iter()
                .zip(c.into_rgba8())
                .all(|(a, b)| a.abs_diff(b) <= 3);
            assert!(same, "{n}: {back:?}");
        }
    }

    /// Whatever somebody picks, words stay readable.
    #[test]
    fn every_theme_can_be_read() {
        let odd = ["#000", "#fff", "#777", "#ff0", "#00f", "#39FF8810", "#f0f"];
        for mode in [Mode::Light, Mode::Dark] {
            for preset in 0..PRESETS.len() {
                for a in odd {
                    for f in Field::ALL {
                        let mut l = Looks {
                            mode,
                            preset,
                            ..Default::default()
                        };
                        l.set_own(f, parse(a));
                        let p = l.palette(true);
                        let on = over(p.back, p.card);
                        for c in [p.text, p.muted, p.accent, p.bad, p.warn] {
                            let k = contrast(c, on);
                            assert!(k >= 4.5, "{mode:?} {preset} {f:?}={a}: {k}");
                        }
                        assert!(contrast(p.on_fill, p.fill) >= 4.5);
                    }
                }
            }
        }
    }

    #[test]
    fn looks_survive_being_shared() {
        let mut l = Looks::default();
        l.set_own(Field::Main, parse("tomato"));
        l.set_own(Field::Main, parse("#12345678"));
        let text = serde_json::to_string(&l).unwrap();
        let back: Looks = serde_json::from_str(&text).unwrap();
        assert!(back == l && back.own.len() == 1);
        let strange = r#"{"preset":99,"zoom":250,"own":[["Back","nonsense"]],"new_thing":1}"#;
        let l = serde_json::from_str::<Looks>(strange).unwrap().sane();
        assert_eq!((l.zoom, l.own.len()), (140, 0));
        l.palette(false);
    }
}
