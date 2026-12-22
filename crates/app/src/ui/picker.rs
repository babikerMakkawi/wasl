//! A colour picker: a field for saturation and brightness, a bar for the hue
//! and one for transparency. And small dotted drawings: numbers and columns.

use crate::ui::look::Hsva;
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer,
    widget::{Tree, tree},
};
use iced::border;
use iced::gradient::Linear;
use iced::{
    Background, Border, Color, Degrees, Element, Event, Fill, Length, Rectangle, Size, Theme,
};

type Renderer = iced::Renderer;

const FIELD: f32 = 150.0;
const BAR: f32 = 18.0;
const GAP: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Field,
    Hue,
    Solid,
}

pub struct Picker<'a, M> {
    color: Hsva,
    edge: Color,
    /// Not every colour can be see-through.
    solid_bar: bool,
    pick: Box<dyn Fn(Hsva) -> M + 'a>,
    done: M,
}

impl<'a, M> Picker<'a, M> {
    pub fn new(
        color: Hsva,
        edge: Color,
        solid_bar: bool,
        pick: impl Fn(Hsva) -> M + 'a,
        done: M,
    ) -> Self {
        Picker {
            color,
            edge,
            solid_bar,
            pick: Box::new(pick),
            done,
        }
    }

    fn parts(&self, b: Rectangle) -> [(Part, Rectangle); 3] {
        let bar = |y| Rectangle {
            y: b.y + y,
            height: BAR,
            ..b
        };
        [
            (Part::Field, Rectangle { height: FIELD, ..b }),
            (Part::Hue, bar(FIELD + GAP)),
            (Part::Solid, bar(FIELD + BAR + GAP * 2.0)),
        ]
    }

    fn at(&self, part: Part, area: Rectangle, p: iced::Point) -> Hsva {
        let x = ((p.x - area.x) / area.width).clamp(0.0, 1.0);
        let y = ((p.y - area.y) / area.height).clamp(0.0, 1.0);
        match part {
            Part::Field => Hsva {
                s: x,
                v: 1.0 - y,
                ..self.color
            },
            // A full turn would be red again and jump to the start.
            Part::Hue => Hsva {
                h: x * 0.999,
                ..self.color
            },
            Part::Solid => Hsva { a: x, ..self.color },
        }
    }
}

fn quad(r: &mut Renderer, bounds: Rectangle, radius: f32, fill: impl Into<Background>) {
    r.fill_quad(
        renderer::Quad {
            bounds,
            border: border::rounded(radius),
            ..Default::default()
        },
        fill,
    );
}

fn fade(angle: f32, stops: &[Color]) -> Background {
    let last = (stops.len() - 1).max(1) as f32;
    let line = Linear::new(Degrees(angle));
    let line = stops
        .iter()
        .enumerate()
        .fold(line, |l, (i, c)| l.add_stop(i as f32 / last, *c));
    Background::Gradient(line.into())
}

impl<M: Clone> Widget<M, Theme, Renderer> for Picker<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<Part>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(None::<Part>)
    }
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Length::Shrink)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        let bars = if self.solid_bar { 2.0 } else { 1.0 };
        layout::atomic(limits, Fill, FIELD + (BAR + GAP) * bars)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        let held = tree.state.downcast_mut::<Option<Part>>();
        let parts = self.parts(layout.bounds());
        let count = if self.solid_bar { 3 } else { 2 };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(p) = cursor.position() else { return };
                let hit = parts[..count].iter().find(|(_, a)| a.contains(p));
                if let Some((part, area)) = hit {
                    *held = Some(*part);
                    shell.publish((self.pick)(self.at(*part, *area, p)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(part) = *held {
                    let area = parts.iter().find(|(x, _)| *x == part).unwrap().1;
                    shell.publish((self.pick)(self.at(part, area, *position)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if held.take().is_some() {
                    shell.publish(self.done.clone());
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        let held = tree.state.downcast_ref::<Option<Part>>();
        if held.is_some() || cursor.is_over(layout.bounds()) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        _: &Tree,
        r: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let [(_, field), (_, hue), (_, solid)] = self.parts(layout.bounds());
        let full = |h: f32| {
            Color::from(Hsva {
                h,
                s: 1.0,
                v: 1.0,
                a: 1.0,
            })
        };
        let black = Color::BLACK;
        let c = self.color;
        // White to the colour, then transparent to black on top.
        quad(r, field, 8.0, fade(90.0, &[Color::WHITE, full(c.h)]));
        let night = Color { a: 0.0, ..black };
        quad(r, field, 8.0, fade(180.0, &[night, black]));
        let rainbow: Vec<Color> = (0..7).map(|i| full(i as f32 / 6.0 * 0.999)).collect();
        quad(r, hue, BAR / 2.0, fade(90.0, &rainbow));
        let now = Color::from(Hsva { a: 1.0, ..c });
        if self.solid_bar {
            quad(r, solid, BAR / 2.0, Color::from_rgb(0.62, 0.62, 0.62));
            // The usual squares that mean "you can look through here".
            let side = BAR / 3.0;
            let n = (solid.width / side) as usize;
            for i in 2..n.saturating_sub(2) {
                for j in 0..3 {
                    if (i + j) % 2 == 0 {
                        let one = Rectangle {
                            x: solid.x + i as f32 * side,
                            y: solid.y + j as f32 * side,
                            width: side,
                            height: side,
                        };
                        quad(r, one, 0.0, Color::from_rgb(0.85, 0.85, 0.85));
                    }
                }
            }
            let clear = Color { a: 0.0, ..now };
            quad(r, solid, BAR / 2.0, fade(90.0, &[clear, now]));
        }
        let mut knob = |x: f32, y: f32, size: f32, fill: Color| {
            let bounds = Rectangle {
                x: x - size / 2.0,
                y: y - size / 2.0,
                width: size,
                height: size,
            };
            for (grow, color) in [(2.0, black), (0.0, Color::WHITE), (-5.0, fill)] {
                let b = bounds.expand(grow / 2.0);
                quad(r, b, b.width / 2.0, color);
            }
        };
        knob(
            field.x + c.s * field.width,
            field.y + (1.0 - c.v) * field.height,
            18.0,
            now,
        );
        let along = |a: Rectangle, t: f32| a.x + BAR / 2.0 + t * (a.width - BAR);
        knob(along(hue, c.h), hue.center_y(), BAR + 2.0, full(c.h));
        if self.solid_bar {
            knob(along(solid, c.a), solid.center_y(), BAR + 2.0, now);
        }
        r.fill_quad(
            renderer::Quad {
                bounds: field,
                border: border::rounded(8).color(self.edge).width(1),
                ..Default::default()
            },
            Color::TRANSPARENT,
        );
    }
}

impl<'a, M: Clone + 'a> From<Picker<'a, M>> for Element<'a, M> {
    fn from(p: Picker<'a, M>) -> Self {
        Element::new(p)
    }
}

// ------------------------------------------------------- dotted drawings

/// Rows of dots, each with its own strength: a dot-matrix display.
pub struct Matrix {
    rows: Vec<Vec<f32>>,
    pitch: f32,
    on: Color,
    off: Color,
}

impl Matrix {
    /// A number in big dots, like "48.2".
    pub fn number(s: &str, pitch: f32, on: Color, off: Color) -> Self {
        let mut rows = vec![vec![]; 7];
        for c in s.chars() {
            let (wide, lines) = letter(c);
            for (row, bits) in rows.iter_mut().zip(lines) {
                for i in (0..wide).rev() {
                    row.push(f32::from(bits >> i & 1));
                }
                row.push(-1.0); // the gap between two letters has no dots
            }
        }
        Matrix {
            rows,
            pitch,
            on,
            off,
        }
    }

    /// Columns for values from 0 to 1, for example one per day.
    pub fn columns(values: &[f32], high: usize, on: Color, off: Color) -> Self {
        let rows = (0..high)
            .map(|y| {
                let line = (high - y) as f32 / high as f32;
                values
                    .iter()
                    .flat_map(|v| {
                        let lit = f32::from(u8::from(*v > 0.0 && (*v >= line || y == high - 1)));
                        [lit, lit, -1.0]
                    })
                    .collect()
            })
            .collect();
        Matrix {
            rows,
            pitch: 7.0,
            on,
            off,
        }
    }
}

/// Five dots wide, seven high, as on old displays.
fn letter(c: char) -> (usize, [u8; 7]) {
    let wide = |l| (5, l);
    match c {
        '0' => wide([14, 17, 19, 21, 25, 17, 14]),
        '1' => wide([4, 12, 4, 4, 4, 4, 14]),
        '2' => wide([14, 17, 1, 2, 4, 8, 31]),
        '3' => wide([31, 2, 4, 2, 1, 17, 14]),
        '4' => wide([2, 6, 10, 18, 31, 2, 2]),
        '5' => wide([31, 16, 30, 1, 1, 17, 14]),
        '6' => wide([6, 8, 16, 30, 17, 17, 14]),
        '7' => wide([31, 1, 2, 4, 8, 8, 8]),
        '8' => wide([14, 17, 17, 14, 17, 17, 14]),
        '9' => wide([14, 17, 17, 15, 1, 2, 12]),
        '.' => (2, [0, 0, 0, 0, 0, 3, 3]),
        _ => (2, [0; 7]),
    }
}

impl<M> Widget<M, Theme, Renderer> for Matrix {
    fn size(&self) -> Size<Length> {
        let wide = self.rows.first().map_or(0, |r| r.len());
        Size::new(
            Length::Fixed(wide as f32 * self.pitch),
            Length::Fixed(self.rows.len() as f32 * self.pitch),
        )
    }
    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        let s = Widget::<M, Theme, Renderer>::size(self);
        layout::atomic(limits, s.width, s.height)
    }
    fn draw(
        &self,
        _: &Tree,
        r: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let b = layout.bounds();
        for (y, row) in self.rows.iter().enumerate() {
            for (x, v) in row.iter().enumerate() {
                if *v < 0.0 {
                    continue;
                }
                let size = self.pitch * if *v > 0.5 { 0.86 } else { 0.42 };
                let bounds = Rectangle {
                    x: b.x + (x as f32 + 0.5) * self.pitch - size / 2.0,
                    y: b.y + (y as f32 + 0.5) * self.pitch - size / 2.0,
                    width: size,
                    height: size,
                };
                if bounds.x + size > b.x + b.width + 1.0 {
                    break;
                }
                r.fill_quad(
                    renderer::Quad {
                        bounds,
                        border: Border {
                            radius: (size / 2.0).into(),
                            ..Default::default()
                        },
                        snap: false,
                        ..Default::default()
                    },
                    if *v > 0.5 { self.on } else { self.off },
                );
            }
        }
    }
}

impl<'a, M: 'a> From<Matrix> for Element<'a, M> {
    fn from(m: Matrix) -> Self {
        Element::new(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_dots() {
        let m = Matrix::number("48.2", 6.0, Color::BLACK, Color::WHITE);
        assert_eq!((m.rows.len(), m.rows[0].len()), (7, 6 * 3 + 3));
        let lit: usize = m.rows.iter().flatten().filter(|v| **v > 0.5).count();
        assert!(lit > 30);
        let c = Matrix::columns(&[0.0, 0.5, 1.0], 4, Color::BLACK, Color::WHITE);
        let high = |x: usize| c.rows.iter().filter(|r| r[x * 3] > 0.5).count();
        assert_eq!((high(0), high(1), high(2)), (0, 2, 4));
    }
}
