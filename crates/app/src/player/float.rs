//! The film in a small window of its own, which stays above all others. It can be
//! pulled anywhere by its picture and made larger at its edges. The same player goes on
//! in it: nothing is loaded again, and the page shows where the film has gone.

use crate::player::{self, Player};
use crate::ui::bar;
use crate::ui::small;
use crate::ui::style::{self, Kind, icon, line};
use crate::ui::view::{El, Kit, act};
use crate::{App, Msg, any_window, system};
use iced::widget::{column, container, mouse_area, slider, space, stack, text};
use iced::window::{self, Position};
use iced::{Color, Fill, Point, Size, Task};
use std::time::{Duration, Instant};

/// Smaller than this nobody can hit its buttons.
const LEAST: Size = Size::new(280.0, 158.0);
const FIRST: f32 = 480.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Out,
    /// To the page again.
    Back,
    /// Out or back, for the key.
    Swap,
    Drag,
    Over(bool),
}

#[derive(Default)]
pub struct Float {
    pub id: Option<window::Id>,
    pub size: Size,
    /// The mouse is over it.
    over: bool,
    /// The last change of its size, until it has the shape of the film again.
    pulled: Option<Instant>,
}

/// What is remembered for the next time: where it was, and how wide.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Place {
    pub at: Option<(f32, f32)>,
    pub width: f32,
}

/// Width by height, as the film is shown.
fn shape(p: &Player) -> f32 {
    let (w, h) = p.now.picture.unwrap_or((16, 9));
    let s = match p.look.shape {
        crate::player::cinema::Shape::Of(s) => s,
        _ => w as f32 / h.max(1) as f32,
    };
    let s = if p.look.turn % 2 == 1 { 1.0 / s } else { s };
    s.clamp(0.4, 3.0)
}

fn sized(width: f32, shape: f32) -> Size {
    let w = width.max(LEAST.width).max(LEAST.height * shape);
    Size::new(w.round(), (w / shape).round())
}

impl App {
    /// Somebody looks at the film, here or there.
    pub fn watching(&self) -> bool {
        self.page == crate::pages::frame::Page::Player
            || self.player.as_ref().is_some_and(|p| p.out)
    }

    /// After every message: the window follows what is true.
    pub fn tend_float(&mut self) -> Task<Msg> {
        let p = self.player.as_ref().filter(|p| p.out && !self.closing);
        match (p, self.float.id) {
            (Some(p), None) => {
                let old = self.settings.float;
                let width = if old.width > 0.0 { old.width } else { FIRST };
                let size = sized(width, shape(p));
                let seen = |(x, y): &(f32, f32)| system::on_screen(*x + 60.0, *y + 30.0);
                let position = match old.at.filter(seen) {
                    Some((x, y)) => Position::Specific(Point::new(x, y)),
                    // The lower right corner, above the taskbar.
                    None => Position::SpecificWith(|w, m| {
                        Point::new(m.width - w.width - 24.0, m.height - w.height - 72.0)
                    }),
                };
                let (id, open) = window::open(window::Settings {
                    size,
                    min_size: Some(LEAST),
                    position,
                    level: window::Level::AlwaysOnTop,
                    ..any_window()
                });
                self.float = Float {
                    id: Some(id),
                    size,
                    ..Default::default()
                };
                open.discard()
            }
            (None, Some(id)) => {
                self.float = Float::default();
                window::close(id)
            }
            _ => Task::none(),
        }
    }

    pub fn float(&mut self, what: Do) -> Task<Msg> {
        let Some(p) = &mut self.player else {
            return Task::none();
        };
        match what {
            Do::Swap if p.out => return self.float(Do::Back),
            Do::Swap if self.page == crate::pages::frame::Page::Player => {
                return self.float(Do::Out);
            }
            Do::Swap => {}
            Do::Out => {
                p.out = p.now.picture.is_some();
                (p.tune, p.captions.open) = (false, false);
                if p.full {
                    return self.full_screen(false);
                }
            }
            Do::Back => {
                p.out = false;
                self.page = crate::pages::frame::Page::Player;
                let front = self.window.map_or(Task::none(), |w| {
                    Task::batch([window::minimize(w, false), window::gain_focus(w)])
                });
                return Task::batch([front, self.save()]);
            }
            Do::Drag => return self.float.id.map_or(Task::none(), window::drag),
            Do::Over(on) => {
                p.stirred = Instant::now();
                self.float.over = on;
            }
        }
        Task::none()
    }

    /// What happens to that window.
    pub fn in_float(&mut self, m: Msg) -> Task<Msg> {
        match m {
            // Nothing is lost when it closes: the film waits on its page.
            Msg::AskClose => {
                if let Some(s) = self.player.as_ref().and_then(|p| p.screen.as_ref()) {
                    s.play(false);
                }
                if let Some(p) = &mut self.player {
                    p.out = false;
                }
                self.page = crate::pages::frame::Page::Player;
                self.save()
            }
            Msg::Escape | Msg::FullScreen => self.float(Do::Back),
            Msg::PlayPause | Msg::Skip(_) | Msg::Louder(_) | Msg::Float(_) | Msg::Dropped(_) => {
                self.handle(m)
            }
            Msg::Resized(s) => {
                if s != self.float.size {
                    self.float.size = s;
                    self.settings.float.width = s.width;
                    self.float.pulled = Some(Instant::now());
                }
                Task::none()
            }
            Msg::Placed(at) => {
                self.settings.float.at = Some((at.x, at.y));
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// No black bars: a moment after somebody has pulled at it, it fits the film again.
    pub fn fit_float(&mut self) -> Task<Msg> {
        let (Some(id), Some(p)) = (self.float.id, &self.player) else {
            return Task::none();
        };
        let want = sized(self.float.size.width, shape(p));
        let off = (want.height - self.float.size.height).abs() > 1.5;
        let pulled = self.float.pulled;
        if !off || pulled.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
            return Task::none();
        }
        self.float.pulled = None;
        self.float.size = want;
        window::resize(id, want)
    }
}

pub fn window(app: &App, id: window::Id) -> Option<El<'_>> {
    (app.float.id == Some(id)).then(|| page(app))
}

pub fn page(app: &App) -> El<'_> {
    let k = small::kit(app, app.float.size.width);
    let Some(p) = &app.player else {
        return space().into();
    };
    let size = (app.float.size.width / 34.0).clamp(13.0, 26.0);
    let size = size * app.settings.subs.size as f32 / 100.0;
    let rests = p.now.playing && p.stirred.elapsed() > Duration::from_secs(3);
    let shown = (app.float.over && !rests) || !p.now.playing;
    let below = if shown { 62.0 } else { 14.0 };
    let film = mouse_area(player::stage(k, p, size, below, 0.0))
        .on_press(Msg::Float(Do::Drag))
        .on_double_click(Msg::Float(Do::Back));
    let mut all = stack![film];
    if shown {
        all = all.push(above(k, p));
    }
    if bar::OURS {
        all = all.push(bar::edges(bar::Of::Float));
    }
    mouse_area(all)
        .on_enter(Msg::Float(Do::Over(true)))
        .on_exit(Msg::Float(Do::Over(false)))
        .on_move(|_| Msg::Stir)
        .into()
}

/// The buttons, only while the mouse is there.
fn above<'a>(k: Kit, p: &'a Player) -> El<'a> {
    let ground = |what: El<'a>| container(what).padding([6, 10]).style(style::floating(k.p));
    let back = act(
        k,
        Kind::Quiet,
        icon::WINDOW,
        k.t.pop_back,
        Msg::Float(Do::Back),
    );
    let shut = act(k, Kind::Quiet, icon::X, k.t.stop, Msg::StopPlaying);
    let top = ground(
        line(k.rtl, vec![back.into(), shut.into()])
            .spacing(4)
            .into(),
    );
    let (sign, name) = match p.now.playing {
        true => (icon::PAUSE, k.t.pause),
        false => (icon::PLAY, k.t.play),
    };
    let at = p.held.unwrap_or(p.now.at);
    let length = p.now.length.max(1.0);
    let time = |s: f64| text(player::clock(s)).size(12).color(k.p.muted);
    let low = line(
        false,
        vec![
            act(k, Kind::Main, sign, name, Msg::PlayPause).into(),
            time(at).into(),
            slider(0.0..=length, at.min(length), Msg::Hold)
                .step(0.5)
                .on_release(Msg::Let)
                .into(),
            time(p.now.length).into(),
        ],
    )
    .spacing(10);
    column![
        container(top).width(Fill).align_x(iced::Right),
        space().height(Fill),
        ground(low.into()).width(Fill),
    ]
    .padding(8)
    .width(Fill)
    .height(Fill)
    .into()
}

/// On the page, while the film is somewhere else.
pub fn away<'a>(k: Kit) -> El<'a> {
    let words = text(k.t.popped).size(17).color(Color::WHITE);
    let back = act(
        k,
        Kind::Main,
        icon::WINDOW,
        k.t.pop_back,
        Msg::Float(Do::Back),
    );
    column![words, back]
        .spacing(16)
        .align_x(iced::Center)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_the_shape_of_the_film() {
        assert_eq!(sized(480.0, 16.0 / 9.0), Size::new(480.0, 270.0));
        let tall = sized(100.0, 9.0 / 16.0);
        assert!(tall.width >= LEAST.width && tall.height > tall.width);
        assert!(sized(10.0, 3.0).height >= LEAST.height);
    }
}
