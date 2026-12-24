//! Colours, icons and small building blocks that every part of the window uses.

use iced::advanced::{Layout, Widget, layout, mouse, renderer, widget::Tree};
use iced::border::{self, Radius};
use iced::font::Weight;
use iced::widget::{Row, button, container, row, scrollable, text, text_input};
use iced::{
    Background, Border, Center, Color, Element, Fill, Font, Length, Rectangle, Size, Theme,
};

pub const FONT: Font = Font::with_name("IBM Plex Sans Arabic");
pub const MEDIUM: Font = Font {
    weight: Weight::Medium,
    ..FONT
};
pub const SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..FONT
};

/// The colours in use, worked out in `look.rs`.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub back: Color,
    /// Panels. May be see-through, so the dots shine through.
    pub card: Color,
    pub raised: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    /// The main colour as words and icons: always readable.
    pub accent: Color,
    pub accent_soft: Color,
    /// The main colour as it was chosen, for areas.
    pub fill: Color,
    /// Words on `fill`.
    pub on_fill: Color,
    pub second: Color,
    /// Brightness of the dots.
    pub glow: f32,
    pub good: Color,
    pub warn: Color,
    pub warn_soft: Color,
    pub bad: Color,
    pub bad_soft: Color,
    pub problem: Color,
    pub dark: bool,
    /// Corner radius of a card.
    pub round: f32,
}

impl Palette {
    pub fn theme(&self) -> Theme {
        Theme::custom(
            if self.dark {
                "Thrust dark"
            } else {
                "Thrust light"
            },
            iced::theme::Palette {
                background: self.back,
                text: self.text,
                primary: self.fill,
                success: self.good,
                warning: self.warn,
                danger: self.bad,
            },
        )
    }
}

/// Lucide glyphs, see crates/app/assets/LUCIDE-LICENSE.txt.
pub mod icon {
    pub const DOWNLOAD: char = '\u{E0B2}';
    pub const PAUSE: char = '\u{E12E}';
    pub const PLAY: char = '\u{E13C}';
    pub const FOLDER_OPEN: char = '\u{E247}';
    pub const FILE: char = '\u{E0C0}';
    pub const VIDEO: char = '\u{E321}';
    pub const MUSIC: char = '\u{E55E}';
    pub const ARCHIVE: char = '\u{E30D}';
    pub const IMAGE: char = '\u{E31C}';
    pub const DOCUMENT: char = '\u{E0CC}';
    pub const APP: char = '\u{E129}';
    pub const DISC: char = '\u{E0AF}';
    pub const CODE: char = '\u{E0C3}';
    pub const CLOCK: char = '\u{E087}';
    pub const CLIPBOARD: char = '\u{E085}';
    pub const X: char = '\u{E1B2}';
    pub const TRASH: char = '\u{E18E}';
    pub const SETTINGS: char = '\u{E154}';
    pub const SUN: char = '\u{E178}';
    pub const LINK: char = '\u{E102}';
    pub const RESTART: char = '\u{E149}';
    pub const CHECK: char = '\u{E226}';
    pub const ALERT: char = '\u{E193}';
    pub const MORE: char = '\u{E0B6}';
    pub const EXTERNAL: char = '\u{E0B9}';
    pub const COPY: char = '\u{E09E}';
    pub const OFFLINE: char = '\u{E1AF}';
    pub const SEARCH: char = '\u{E151}';
    pub const PLUS: char = '\u{E13D}';
    pub const SHIELD: char = '\u{E1FF}';
    pub const FOLDER: char = '\u{E0D7}';
    pub const WINDOW: char = '\u{E426}';
    pub const DOWN: char = '\u{E06D}';
    pub const LEFT: char = '\u{E06E}';
    pub const RIGHT: char = '\u{E06F}';
}

pub fn glyph<'a>(c: char, size: f32) -> text::Text<'a> {
    text(c)
        .font(Font::with_name("lucide"))
        .size(size)
        .line_height(1.0)
}

/// A row that runs from right to left in Arabic.
pub fn line<'a, M: 'a>(rtl: bool, mut items: Vec<Element<'a, M>>) -> Row<'a, M> {
    if rtl {
        items.reverse();
    }
    row(items).align_y(Center)
}

/// Where a text or a column starts.
pub fn start(rtl: bool) -> iced::Alignment {
    if rtl {
        iced::Alignment::End
    } else {
        iced::Alignment::Start
    }
}

pub fn boxed(back: Color, line: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(back.into()),
        border: border::rounded(radius).color(line).width(1),
        ..Default::default()
    }
}

/// Something that lies above the page, like a menu. Never see-through.
pub fn floating(p: Palette) -> impl Fn(&Theme) -> container::Style {
    let back = Color { a: 1.0, ..p.raised };
    let base = boxed(back, p.border, p.round.min(12.0));
    move |t| container::Style {
        shadow: iced::Shadow {
            color: Color::BLACK.scale_alpha(if p.dark { 0.55 } else { 0.22 }),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 22.0,
        },
        ..base(t)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one main thing to do.
    Main,
    /// Everything else with a visible shape.
    Plain,
    /// Quiet, until the mouse is on it.
    Quiet,
    /// Quiet, but deletes something.
    Danger,
    /// A chosen tab or option.
    Chosen,
    /// A line of a menu.
    Menu,
}

pub fn button_style(p: Palette, kind: Kind) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let clear = Color::TRANSPARENT;
        let (mut back, text, edge) = match kind {
            Kind::Main => (p.fill, p.on_fill, p.fill),
            Kind::Plain => (p.card, p.text, p.border),
            Kind::Quiet => (clear, p.muted, clear),
            Kind::Danger => (clear, p.bad, clear),
            Kind::Chosen => (p.accent_soft, p.accent, p.accent_soft),
            Kind::Menu => (clear, p.text, clear),
        };
        let touched = matches!(status, button::Status::Hovered | button::Status::Pressed);
        if touched {
            back = match kind {
                Kind::Main => crate::ui::look::mix(p.fill, p.text, 0.18),
                Kind::Plain | Kind::Quiet => p.raised,
                Kind::Danger => p.bad_soft,
                Kind::Chosen | Kind::Menu => p.accent_soft,
            };
        }
        let fade = if status == button::Status::Disabled {
            0.45
        } else {
            1.0
        };
        button::Style {
            background: Some(back.scale_alpha(fade).into()),
            text_color: if touched && kind == Kind::Quiet {
                p.text
            } else {
                text.scale_alpha(fade)
            },
            border: border::rounded(p.round.min(10.0))
                .color(edge.scale_alpha(fade))
                .width(1),
            ..Default::default()
        }
    }
}

/// A tile that can be chosen: a template, a colour.
pub fn tile_style(p: Palette, on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let touched = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (back, edge) = match (on, touched) {
            (true, _) => (p.accent_soft, p.accent),
            (_, true) => (p.raised, p.muted),
            _ => (Color::TRANSPARENT, p.border),
        };
        button::Style {
            background: Some(back.into()),
            text_color: if on { p.accent } else { p.text },
            border: border::rounded(p.round.min(14.0)).color(edge).width(1),
            ..Default::default()
        }
    }
}

/// A row of the table.
pub fn row_style(p: Palette, on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let touched = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let back = match (on, touched) {
            (true, _) => p.accent_soft,
            (_, true) => p.raised,
            _ => p.card,
        };
        button::Style {
            background: Some(back.into()),
            text_color: p.text,
            border: border::rounded(p.round.min(8.0)),
            ..Default::default()
        }
    }
}

/// The side panel: open at the top, where the dots are, solid below.
pub fn edge_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let solid = Color { a: 1.0, ..p.back };
        let clear = Color { a: 0.0, ..solid };
        let down = iced::gradient::Linear::new(iced::Degrees(180.0))
            .add_stop(0.0, clear)
            .add_stop(0.28, clear)
            .add_stop(0.42, solid)
            .add_stop(1.0, solid);
        container::Style {
            background: Some(Background::Gradient(down.into())),
            ..Default::default()
        }
    }
}

pub fn input_style(p: Palette) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let edge = match status {
            text_input::Status::Focused { .. } => p.accent,
            text_input::Status::Hovered => p.muted,
            _ => p.border,
        };
        text_input::Style {
            background: p.card.into(),
            border: border::rounded(p.round.min(14.0)).color(edge).width(1),
            icon: p.muted,
            placeholder: p.muted,
            value: p.text,
            selection: p.accent.scale_alpha(0.35),
        }
    }
}

pub fn scroll_style(p: Palette) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |theme, status| {
        let busy = !matches!(status, scrollable::Status::Active { .. });
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                background: p.muted.scale_alpha(if busy { 0.55 } else { 0.3 }).into(),
                border: border::rounded(4),
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: rail,
            ..scrollable::default(theme, status)
        }
    }
}

/// What kind of file a name promises: its icon and colour.
pub fn file_type(name: &str, dark: bool) -> (char, Color) {
    let ext = thrust::filename::extension(name);
    let (c, light, night) =
        match ext.as_str() {
            "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg"
            | "ts" => (icon::VIDEO, 0xB4378F, 0xF08BD0),
            "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "wma" => {
                (icon::MUSIC, 0x7B45C9, 0xB794F6)
            }
            "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "zst" | "tgz" | "cab" => {
                (icon::ARCHIVE, 0x9A6200, 0xF2BC5B)
            }
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "svg" | "bmp" | "tif" | "tiff" | "heic"
            | "avif" | "psd" => (icon::IMAGE, 0x0F7F8C, 0x5CD3DF),
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "txt" | "epub"
            | "rtf" | "csv" | "md" => (icon::DOCUMENT, 0x2766C8, 0x7DB2FF),
            "exe" | "msi" | "msix" | "appx" | "apk" | "deb" | "rpm" | "dmg" | "pkg"
            | "appimage" => (icon::APP, 0x237A45, 0x6BD69A),
            "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "bin" => (icon::DISC, 0xB24A1E, 0xFF9E73),
            "html" | "htm" | "js" | "json" | "xml" | "py" | "rs" | "c" | "cpp" | "java" | "sh"
            | "css" | "crate" => (icon::CODE, 0x4B5568, 0xB3BCCB),
            _ => (icon::FILE, 0x5F6675, 0xA3AAB8),
        };
    (c, crate::ui::look::num(if dark { night } else { light }))
}

// --------------------------------------------------------- the progress bar

/// The live piece map, drawn as one rounded bar.
pub struct Bar {
    /// Completeness of each part, 0.0 to 1.0, with its share of the width.
    parts: Vec<(f32, f32)>,
    fill: Color,
    track: Color,
    rtl: bool,
    dotted: bool,
}

const BAR: f32 = 8.0;

impl Bar {
    /// `map`: digits 0 to 9, as the engine reports them. Without a map (one
    /// plain stream) the bar simply fills up.
    pub fn new(
        map: &str,
        share: Option<f32>,
        fill: Color,
        track: Color,
        rtl: bool,
        dotted: bool,
    ) -> Self {
        let digits: Vec<u8> = map.bytes().map(|b| b.saturating_sub(b'0').min(9)).collect();
        let parts = if digits.is_empty() {
            let s = share.unwrap_or(0.0).clamp(0.0, 1.0);
            vec![(1.0, s), (0.0, 1.0 - s)]
        } else {
            let one = 1.0 / digits.len() as f32;
            digits
                .chunk_by(|a, b| a == b)
                .map(|c| (c[0] as f32 / 9.0, c.len() as f32 * one))
                .collect()
        };
        Bar {
            parts,
            fill,
            track,
            rtl,
            dotted,
        }
    }
}

impl Bar {
    /// One dot every eight pixels, lit as far as its part of the file is here.
    fn draw_dots<R: iced::advanced::Renderer>(&self, renderer: &mut R, b: Rectangle) {
        let n = (b.width / BAR) as usize;
        for i in 0..n {
            let at = (i as f32 + 0.5) / n as f32;
            let mut end = 0.0;
            let full = self
                .parts
                .iter()
                .find(|(_, share)| {
                    end += share;
                    at < end
                })
                .map_or(0.0, |p| p.0);
            let x = if self.rtl { 1.0 - at } else { at };
            let size = if full > 0.0 { 3.6 + 2.0 * full } else { 3.0 };
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: b.x + x * b.width - size / 2.0,
                        y: b.center_y() - size / 2.0,
                        width: size,
                        height: size,
                    },
                    border: border::rounded(size / 2.0),
                    snap: false,
                    ..Default::default()
                },
                if full > 0.0 {
                    self.fill.scale_alpha(0.35 + 0.65 * full)
                } else {
                    self.track
                },
            );
        }
    }
}

impl<M, R: iced::advanced::Renderer> Widget<M, Theme, R> for Bar {
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Length::Fixed(BAR))
    }

    fn layout(&mut self, _: &mut Tree, _: &R, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Fill, BAR)
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut R,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let b = layout.bounds();
        if self.dotted {
            return self.draw_dots(renderer, b);
        }
        let mut quad = |bounds: Rectangle, radius: Radius, color: Color| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: Border {
                        radius,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Background::Color(color),
            );
        };
        let round = BAR / 2.0;
        quad(b, round.into(), self.track);
        let mut at = 0.0;
        for (full, share) in &self.parts {
            let (from, to) = (at, (at + share).min(1.0));
            at = to;
            if *full <= 0.0 || to <= from {
                continue;
            }
            // Only the two ends of the whole bar are round.
            let first = if from <= 0.001 { round } else { 0.0 };
            let last = if to >= 0.999 { round } else { 0.0 };
            let (x, left, right) = if self.rtl {
                (1.0 - to, last, first)
            } else {
                (from, first, last)
            };
            quad(
                Rectangle {
                    x: b.x + x * b.width,
                    width: (to - from) * b.width,
                    ..b
                },
                Radius {
                    top_left: left,
                    bottom_left: left,
                    top_right: right,
                    bottom_right: right,
                },
                self.fill.scale_alpha(0.3 + 0.7 * full),
            );
        }
    }
}

impl<'a, M: 'a, R: iced::advanced::Renderer + 'a> From<Bar> for Element<'a, M, Theme, R> {
    fn from(b: Bar) -> Self {
        Element::new(b)
    }
}
