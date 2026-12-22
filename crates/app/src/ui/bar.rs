//! The top bar of our windows, instead of the grey one of the system. It moves
//! the window, has its buttons, and shows how far everything is.
//!
//! Only on Windows: there the system keeps snapping, shadows and animations
//! for a window without its bar. Elsewhere the system's own bar stays.

use crate::ui::small::Do;
use crate::ui::style::{self, MEDIUM, glyph, icon, line};
use crate::ui::view::{El, Kit, muted};
use crate::{App, Msg};
use iced::mouse::Interaction;
use iced::widget::{button, column, container, image, mouse_area, row, space, stack, text};
use iced::window::{self, Direction};
use iced::{Background, Border, Center, Color, Fill, Task, Theme, border};

pub const OURS: bool = cfg!(windows);
pub const HEIGHT: f32 = if OURS { 38.0 } else { 0.0 };
/// How close to the edge the mouse takes hold of it.
const EDGE: f32 = 5.0;

/// Which of our windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Of {
    Main,
    Ask,
    Mini,
    /// The film, see `float.rs`.
    Float,
}

#[derive(Clone, Copy, Debug)]
pub enum Press {
    Drag,
    Menu,
    Min,
    Max,
    Close,
    Edge(Direction),
}

impl App {
    pub fn pressed(&mut self, of: Of, what: Press) -> Task<Msg> {
        if let Press::Close = what {
            return match of {
                Of::Main => self.handle(Msg::AskClose),
                Of::Ask => self.small(Do::No),
                Of::Mini => self.small(Do::Shut),
                Of::Float => self.in_float(Msg::AskClose),
            };
        }
        let id = match of {
            Of::Main => self.window,
            Of::Ask => self.small.ask.id,
            Of::Mini => self.small.mini.id,
            Of::Float => self.float.id,
        };
        let Some(id) = id else { return Task::none() };
        match what {
            Press::Drag => window::drag(id),
            Press::Menu => window::show_system_menu(id),
            Press::Min => window::minimize(id, true),
            Press::Max if of == Of::Main => window::toggle_maximize(id),
            Press::Edge(d) if of == Of::Main && !self.maximized => window::drag_resize(id, d),
            Press::Edge(d) if of == Of::Float => window::drag_resize(id, d),
            _ => Task::none(),
        }
    }
}

/// The bar with a page below it, and `back` behind it.
pub fn under<'a>(
    app: &'a App,
    k: Kit,
    of: Of,
    title: &'a str,
    back: El<'a>,
    page: El<'a>,
) -> El<'a> {
    if !OURS {
        return page;
    }
    // A stack is as wide as its first layer.
    let back = container(back).width(Fill).height(HEIGHT);
    let top = stack![back, bar(app, k, of, title)];
    let all = column![top, container(page).height(Fill)];
    if of != Of::Main || app.maximized {
        return all.into();
    }
    stack![all, edges(of)].into()
}

fn bar<'a>(app: &'a App, k: Kit, of: Of, title: &'a str) -> El<'a> {
    let name: El<'a> = if title.is_empty() {
        space().into()
    } else {
        let logo = image(app.logo.clone()).width(17).height(17);
        let words = text(title).size(13).font(MEDIUM).color(k.p.muted);
        line(k.rtl, vec![logo.into(), words.into()])
            .spacing(9)
            .into()
    };
    // Time runs like the language does, but the buttons stay where they are in
    // every other window on this computer.
    let side = |e: El<'a>, at| container(e).width(Fill).align_x(at).into();
    let mut v: Vec<El<'a>> = vec![side(name, iced::Left)];
    if let Some(all) = total(app, k).filter(|_| of == Of::Main) {
        v.push(all);
    }
    v.push(side(buttons(app, k, of), iced::Right));
    let inside = row(v).align_y(Center).height(Fill);
    let inside = container(inside).padding(iced::Padding::from([0, 6]).left(16));
    mouse_area(inside.width(Fill).height(HEIGHT))
        .on_press(Msg::Bar(of, Press::Drag))
        .on_double_click(Msg::Bar(of, Press::Max))
        .on_right_press(Msg::Bar(of, Press::Menu))
        .into()
}

/// How far everything is that runs now.
fn total<'a>(app: &App, k: Kit) -> Option<El<'a>> {
    if app.list.running() == 0 {
        return None;
    }
    let share = app.list.total().0?;
    let track = if k.dotted { k.p.border } else { k.p.raised };
    let bar = style::Bar::new("", Some(share as f32), k.p.accent, track, k.rtl, k.dotted);
    let words = muted(k, format!("{}%", (share * 100.0) as u32));
    let parts = vec![container(bar).width(150).into(), words];
    Some(calm(k, line(k.rtl, parts).spacing(10), [5, 12]))
}

fn buttons<'a>(app: &App, k: Kit, of: Of) -> El<'a> {
    let ink = k.p.muted;
    // Drawn with boxes: thin and sharp at every size.
    let frame = |size: f32| {
        container(space())
            .width(size)
            .height(size)
            .style(move |_: &Theme| container::Style {
                border: border::rounded(2.5).color(ink).width(1.4),
                ..Default::default()
            })
    };
    let dash = container(space().width(11).height(1.6)).style(style::boxed(ink, ink, 1.0));
    let one = |what: El<'a>, press: Press| -> El<'a> {
        let (p, close) = (k.p, matches!(press, Press::Close));
        button(container(what).center(Fill))
            .width(38)
            .height(28)
            .padding(0)
            .style(move |_, s| {
                let on = matches!(s, button::Status::Hovered | button::Status::Pressed);
                let back = match (on, close) {
                    (false, _) => Color::TRANSPARENT,
                    (true, true) => p.bad.scale_alpha(0.22),
                    (true, false) => p.muted.scale_alpha(0.18),
                };
                button::Style {
                    background: Some(Background::Color(back)),
                    text_color: if on && close { p.bad } else { p.muted },
                    border: Border::default().rounded(8),
                    ..Default::default()
                }
            })
            .on_press(Msg::Bar(of, press))
            .into()
    };
    let mut v = vec![];
    if of != Of::Ask {
        v.push(one(dash.into(), Press::Min));
    }
    if of == Of::Main {
        let size = if app.maximized { 8.0 } else { 11.0 };
        v.push(one(frame(size).into(), Press::Max));
    }
    v.push(one(glyph(icon::X, 15.0).into(), Press::Close));
    calm(k, row(v).spacing(2), [0, 0])
}

/// Quiet ground, so that bright dots never drown what stands on it.
fn calm<'a>(k: Kit, what: impl Into<El<'a>>, air: [u16; 2]) -> El<'a> {
    let ground = k.p.back.scale_alpha(0.78);
    container(what)
        .padding(air)
        .style(style::boxed(ground, Color::TRANSPARENT, 9.0))
        .into()
}

/// Thin invisible handles around the window.
pub fn edges<'a>(of: Of) -> El<'a> {
    let hold = |w: iced::Length, h: iced::Length, d: Direction| -> El<'a> {
        let hand = match d {
            Direction::North | Direction::South => Interaction::ResizingVertically,
            Direction::East | Direction::West => Interaction::ResizingHorizontally,
            Direction::NorthEast | Direction::SouthWest => Interaction::ResizingDiagonallyUp,
            Direction::NorthWest | Direction::SouthEast => Interaction::ResizingDiagonallyDown,
        };
        mouse_area(space().width(w).height(h))
            .interaction(hand)
            .on_press(Msg::Bar(of, Press::Edge(d)))
            .into()
    };
    let e = iced::Length::Fixed(EDGE);
    column![
        row![
            hold(e, e, Direction::NorthWest),
            hold(Fill, e, Direction::North),
            hold(e, e, Direction::NorthEast),
        ],
        row![
            hold(e, Fill, Direction::West),
            space().width(Fill),
            hold(e, Fill, Direction::East),
        ]
        .height(Fill),
        row![
            hold(e, e, Direction::SouthWest),
            hold(Fill, e, Direction::South),
            hold(e, e, Direction::SouthEast),
        ],
    ]
    .into()
}
