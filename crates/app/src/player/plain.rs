//! Films on computers without a graphics card. The same film, places and colours as in
//! `film.wgsl`, only that the processor works them out, on the thread that gets the
//! pictures and not on the one of the window. Sharpness is left out there.

use crate::Msg;
use crate::player::cinema::{Film, Hold, Look};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{self, Clipboard, Layout, Shell, Widget, image, layout, renderer};
use iced::widget::shader::Program;
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, mouse};

/// Numbers with 12 bits behind the point.
const ONE: f32 = 4096.0;

/// How colours change: a table for each single one, then all three together.
pub struct Colours {
    table: [i32; 256],
    mix: [[i32; 3]; 3],
}

type Grid = [[f32; 3]; 3];

fn times(a: Grid, b: Grid) -> Grid {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

impl Colours {
    /// None: they stay as they are.
    pub fn of(l: &Look) -> Option<Self> {
        let plain = Look::default();
        let same = Look {
            sharp: 0.0,
            zoom: 1.0,
            pan: plain.pan,
            turn: 0,
            mirror: false,
            shape: plain.shape,
            ..*l
        };
        if same == plain {
            return None;
        }
        let table = std::array::from_fn(|v| {
            let c = (v as f32 / 255.0).powf(1.0 / l.gamma);
            let c = (c - 0.5) * l.contrast + 0.5 + l.brightness * 0.5;
            (c * 255.0 * 16.0).round() as i32
        });
        let one = |r: usize, c: usize| if r == c { 1.0 } else { 0.0 };
        // Turn the colours around the grey line.
        let (sin, cos) = (l.hue * std::f32::consts::TAU).sin_cos();
        let third = (1.0 - cos) / 3.0;
        let k = sin * 0.57735;
        let cross = [[0.0, -k, k], [k, 0.0, -k], [-k, k, 0.0]];
        let hue: Grid =
            std::array::from_fn(|r| std::array::from_fn(|c| one(r, c) * cos + cross[r][c] + third));
        let grey = [0.2126, 0.7152, 0.0722];
        let old = [1.15, 0.95, 0.7];
        let warm = [1.0 + l.warmth * 0.2, 1.0, 1.0 - l.warmth * 0.25];
        let rest: Grid = std::array::from_fn(|r| {
            std::array::from_fn(|c| {
                let full = one(r, c) * l.saturation + grey[c] * (1.0 - l.saturation);
                warm[r] * (full * (1.0 - l.sepia) + old[r] * grey[c] * l.sepia)
            })
        });
        let mix = times(rest, hue).map(|r| r.map(|v| (v * ONE).round() as i32));
        Some(Colours { table, mix })
    }

    fn apply(&self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        let c = [r, g, b].map(|v| self.table[v as usize]);
        self.mix.map(|m| {
            let v = m[0] * c[0] + m[1] * c[1] + m[2] * c[2];
            // 12 bits of the mix and 4 of the table.
            ((v + (1 << 15)) >> 16).clamp(0, 255) as u8
        })
    }
}

/// From the blue, green, red of the engine to what the window wants, turned and mirrored.
pub fn picture(raw: &[u8], (w, h): (u32, u32), look: &Look) -> image::Handle {
    let (w, h) = (w as usize, h as usize);
    let colours = Colours::of(look);
    let dot = |p: &[u8]| -> [u8; 4] {
        let c = [p[2], p[1], p[0]];
        let [r, g, b] = colours.as_ref().map_or(c, |k| k.apply(c));
        [r, g, b, 255]
    };
    let mut out = vec![0u8; w * h * 4];
    if look.turn == 0 && !look.mirror {
        for (o, p) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(raw.as_chunks::<4>().0)
        {
            *o = dot(p);
        }
        return image::Handle::from_rgba(w as u32, h as u32, out);
    }
    let lies = look.turn % 2 == 1;
    let (ow, oh) = if lies { (h, w) } else { (w, h) };
    for (n, o) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (n % ow, n / ow);
        let x = if look.mirror { ow - 1 - x } else { x };
        let (fx, fy) = match look.turn {
            1 => (y, h - 1 - x),
            2 => (w - 1 - x, h - 1 - y),
            3 => (w - 1 - y, x),
            _ => (x, y),
        };
        let at = (fy * w + fx) * 4;
        *o = dot(&raw[at..at + 4]);
    }
    image::Handle::from_rgba(ow as u32, oh as u32, out)
}

/// The film as a part of the page. Everything but the drawing is the same as with a card.
pub struct Screen(pub Film);

impl<R> Widget<Msg, Theme, R> for Screen
where
    R: advanced::Renderer + image::Renderer<Handle = image::Handle>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Hold>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Hold::default())
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, _: &mut Tree, _: &R, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &R,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        _: &Rectangle,
    ) {
        let hold = tree.state.downcast_mut::<Hold>();
        let Some(a) = self.0.update(hold, event, layout.bounds(), cursor) else {
            return;
        };
        let (say, redraw, status) = a.into_inner();
        shell.request_redraw_at(redraw);
        if let Some(m) = say {
            shell.publish(m);
        }
        if status == iced::event::Status::Captured {
            shell.capture_event();
        }
    }

    fn draw(
        &self,
        _: &Tree,
        r: &mut R,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let place = layout.bounds();
        let (frames, look) = (&self.0.frames, &self.0.look);
        let scale = crate::player::cinema::scale();
        let Some(fit) = frames.seen(look, (place.width, place.height), scale) else {
            return;
        };
        let Some(handle) = frames.image() else { return };
        let mut size = Size::new(place.width * fit.0, place.height * fit.1);
        let mut film = image::Image::new(handle);
        film.snap = true;
        // The painter has made it in the size it is seen. Dot for dot it is put down five
        // times as fast as with the smallest difference.
        if let image::Handle::Rgba { width, height, .. } = &film.handle {
            let own = Size::new(*width as f32 / scale, *height as f32 / scale);
            if (own.width - size.width).abs() * scale < 2.0
                && (own.height - size.height).abs() * scale < 2.0
            {
                size = own;
                film.filter_method = image::FilterMethod::Nearest;
            }
        }
        let middle = place.center();
        let pull = |pan: f32, fit: f32, room: f32| pan * (fit - 1.0).max(0.0) * room / 2.0;
        let at = Point::new(
            middle.x - size.width / 2.0 + pull(look.pan.0, fit.0, place.width),
            middle.y - size.height / 2.0 + pull(look.pan.1, fit.1, place.height),
        );
        let whole = |v: f32| (v * scale).round() / scale;
        let at = Point::new(whole(at.x), whole(at.y));
        r.draw_image(film, Rectangle::new(at, size), place);
    }
}

impl<'a> From<Screen> for Element<'a, Msg> {
    fn from(s: Screen) -> Self {
        Element::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(h: &image::Handle) -> (u32, u32, Vec<u8>) {
        let image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = h
        else {
            panic!("not made of dots");
        };
        (*width, *height, pixels.to_vec())
    }

    #[test]
    fn turned_and_mirrored() {
        // 2 wide, 1 high: a red dot, then a blue one, as the engine writes them.
        let raw = [0, 0, 255, 0, 255, 0, 0, 0];
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        let see = |turn, mirror| {
            let l = Look {
                turn,
                mirror,
                ..Default::default()
            };
            let (w, h, all) = bytes(&picture(&raw, (2, 1), &l));
            (w, h, all == [red, blue].concat())
        };
        assert_eq!(see(0, false), (2, 1, true));
        assert_eq!(see(0, true), (2, 1, false));
        // To the right: what was left is on top.
        assert_eq!(see(1, false), (1, 2, true));
        assert_eq!(see(2, false), (2, 1, false));
        assert_eq!(see(3, false), (1, 2, false));
        assert_eq!(see(1, true), (1, 2, true));
    }

    #[test]
    fn colours_without_a_card() {
        let l = Look::default();
        assert!(
            Colours::of(&Look {
                zoom: 3.0,
                turn: 1,
                ..l
            })
            .is_none()
        );
        let grey = Colours::of(&Look {
            saturation: 0.0,
            ..l
        })
        .unwrap();
        let [r, g, b] = grey.apply([200, 40, 90]);
        assert!(r == g && g == b);
        let light = Colours::of(&Look {
            brightness: 1.0,
            ..l
        })
        .unwrap();
        assert!(light.apply([10, 10, 10])[0] > 120 && light.apply([250; 3]) == [255; 3]);
    }
}
