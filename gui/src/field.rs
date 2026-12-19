//! A text box with the menu people expect behind the right mouse button. The window
//! library has none. The menu only presses the keys that the box knows already, so
//! there is one way to paste, not two.

use crate::Msg;
use crate::style::{self, Kind};
use crate::view::{El, Kit};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{
    self, Clipboard, Layout, Shell, Widget, clipboard, layout, overlay, renderer,
};
use iced::keyboard::{self, Modifiers, key};
use iced::widget::{TextInput, button, column, container, text, text_input};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector, mouse, window};

type R = iced::Renderer;
type Box_ = text_input::State<<R as advanced::text::Renderer>::Paragraph>;

const WIDTH: f32 = 168.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Paste,
    Copy,
    Cut,
    All,
}

struct Field<'a> {
    k: Kit,
    input: El<'a>,
    value: String,
    /// Made once when it opens: its buttons remember where the mouse is.
    menu: Option<Element<'a, Pick>>,
}

/// What is true while the menu is open.
#[derive(Clone, Copy)]
struct Open {
    at: Point,
    marked: bool,
    clip: bool,
}

#[derive(Default)]
struct State {
    open: Option<Open>,
}

pub fn field<'a>(k: Kit, value: &str, input: TextInput<'a, Msg>) -> El<'a> {
    Element::new(Field {
        k,
        input: input.into(),
        value: value.into(),
        menu: None,
    })
}

fn menu<'a>(k: Kit, o: Open, empty: bool) -> Element<'a, Pick> {
    let one = |words: &'static str, p: Pick, on: bool| -> Element<'a, Pick> {
        let words = container(text(words).size(13)).width(iced::Fill);
        button(words.align_x(style::start(k.rtl)))
            .padding([7, 12])
            .width(iced::Fill)
            .style(style::button_style(k.p, Kind::Menu))
            .on_press_maybe(on.then_some(p))
            .into()
    };
    let all = column![
        one(k.t.paste_text, Pick::Paste, o.clip),
        one(k.t.copy, Pick::Copy, o.marked),
        one(k.t.cut, Pick::Cut, o.marked),
        one(k.t.select_all, Pick::All, !empty),
    ];
    let solid = iced::Color {
        a: 1.0,
        ..k.p.raised
    };
    container(all.spacing(1))
        .padding(5)
        .width(WIDTH)
        .style(style::boxed(solid, k.p.border, k.p.round.min(12.0)))
        .into()
}

/// Presses a key in the box itself, with Ctrl (Command on a Mac).
#[allow(clippy::too_many_arguments)]
fn press(
    input: &mut El<'_>,
    tree: &mut Tree,
    letter: &str,
    layout: Layout<'_>,
    renderer: &R,
    clipboard: &mut dyn Clipboard,
    shell: &mut Shell<'_, Msg>,
) {
    let k = keyboard::Key::Character(letter.into());
    let physical_key = key::Physical::Unidentified(key::NativeCode::Unidentified);
    let location = keyboard::Location::Standard;
    let modifiers = Modifiers::COMMAND;
    let all = [
        keyboard::Event::ModifiersChanged(modifiers),
        keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k.clone(),
            physical_key,
            location,
            modifiers,
            text: None,
            repeat: false,
        },
        keyboard::Event::KeyReleased {
            key: k.clone(),
            modified_key: k,
            physical_key,
            location,
            modifiers,
        },
        keyboard::Event::ModifiersChanged(Modifiers::empty()),
    ];
    for e in all {
        input.as_widget_mut().update(
            tree,
            &Event::Keyboard(e),
            layout,
            mouse::Cursor::Unavailable,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
    }
}

impl Widget<Msg, Theme, R> for Field<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.input), Tree::empty()]
    }
    fn diff(&self, tree: &mut Tree) {
        // The menu is only made while it is open, see `overlay`.
        tree.children[0].diff(&self.input);
    }
    fn size(&self) -> Size<Length> {
        self.input.as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, r: &R, limits: &layout::Limits) -> layout::Node {
        let input = self.input.as_widget_mut();
        input.layout(&mut tree.children[0], r, limits)
    }
    fn draw(
        &self,
        tree: &Tree,
        r: &mut R,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let input = self.input.as_widget();
        input.draw(&tree.children[0], r, theme, style, layout, cursor, viewport);
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, r: &R, o: &mut dyn Operation) {
        let input = self.input.as_widget_mut();
        input.operate(&mut tree.children[0], layout, r, o);
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        r: &R,
    ) -> mouse::Interaction {
        let input = self.input.as_widget();
        input.mouse_interaction(&tree.children[0], layout, cursor, viewport, r)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        r: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        viewport: &Rectangle,
    ) {
        let right = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
        let inner = &mut tree.children[0];
        if *event != right {
            let input = self.input.as_widget_mut();
            return input.update(inner, event, layout, cursor, r, clipboard, shell, viewport);
        }
        let Some(at) = cursor.position_over(layout.bounds()) else {
            // Only one box can be typed into.
            inner.state.downcast_mut::<Box_>().unfocus();
            return;
        };
        let value = text_input::Value::new(&self.value);
        let marked = |t: &Tree| {
            let s = t.state.downcast_ref::<Box_>();
            s.is_focused() && s.cursor().selection(&value).is_some_and(|(a, b)| a < b)
        };
        if !marked(inner) {
            // Like a click: what comes next happens at this place.
            for e in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                let input = self.input.as_widget_mut();
                let e = Event::Mouse(e);
                input.update(inner, &e, layout, cursor, r, clipboard, shell, viewport);
            }
        }
        let open = Open {
            at,
            marked: marked(inner),
            // Tests have no clipboard to look into.
            clip: cfg!(test) || clipboard.read(clipboard::Kind::Standard).is_some(),
        };
        tree.state.downcast_mut::<State>().open = Some(open);
        self.menu = None;
        shell.capture_event();
        shell.request_redraw();
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _: &R,
        _: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Msg, Theme, R>> {
        let state = tree.state.downcast_mut::<State>();
        let open = state.open?;
        let [inner, drawn] = tree.children.as_mut_slice() else {
            return None;
        };
        let (k, empty) = (self.k, self.value.is_empty());
        let menu = self.menu.get_or_insert_with(|| {
            let m = menu(k, open, empty);
            drawn.diff(&m);
            m
        });
        Some(overlay::Element::new(Box::new(Menu {
            at: open.at + translation,
            rtl: self.k.rtl,
            state,
            menu,
            drawn,
            input: &mut self.input,
            inner,
            place: layout,
        })))
    }
}

struct Menu<'a, 'b> {
    at: Point,
    rtl: bool,
    state: &'b mut State,
    menu: &'b mut Element<'a, Pick>,
    drawn: &'b mut Tree,
    input: &'b mut El<'a>,
    inner: &'b mut Tree,
    place: Layout<'b>,
}

impl overlay::Overlay<Msg, Theme, R> for Menu<'_, '_> {
    fn layout(&mut self, r: &R, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let node = self.menu.as_widget_mut().layout(self.drawn, r, &limits);
        let size = node.size();
        // It opens to the side where there is room, and never leaves the window.
        let left = if self.rtl { size.width } else { 0.0 };
        let x = (self.at.x - left).min(bounds.width - size.width - 4.0);
        let y = self.at.y.min(bounds.height - size.height - 4.0);
        node.move_to(Point::new(x.max(4.0), y.max(4.0)))
    }

    fn draw(
        &self,
        r: &mut R,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let b = layout.bounds();
        let menu = self.menu.as_widget();
        menu.draw(self.drawn, r, theme, style, layout, cursor, &b);
    }

    fn operate(&mut self, layout: Layout<'_>, r: &R, o: &mut dyn Operation) {
        self.menu.as_widget_mut().operate(self.drawn, layout, r, o);
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        r: &R,
    ) -> mouse::Interaction {
        let b = layout.bounds();
        let menu = self.menu.as_widget();
        menu.mouse_interaction(self.drawn, layout, cursor, &b, r)
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        r: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
    ) {
        let b = layout.bounds();
        let escape = matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { key, .. })
            if *key == keyboard::Key::Named(key::Named::Escape));
        let pressed = matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_)));
        let away = matches!(
            event,
            Event::Window(window::Event::Unfocused | window::Event::Resized(_))
        ) || matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }));
        if escape || away || (pressed && !cursor.is_over(b)) {
            self.state.open = None;
            shell.request_redraw();
            if escape {
                shell.capture_event();
            }
            return;
        }
        let mut picks = vec![];
        let mut own = Shell::new(&mut picks);
        let menu = self.menu.as_widget_mut();
        menu.update(
            self.drawn, event, layout, cursor, r, clipboard, &mut own, &b,
        );
        if own.is_event_captured() || cursor.is_over(b) && matches!(event, Event::Mouse(_)) {
            shell.capture_event();
        }
        shell.request_redraw_at(own.redraw_request());
        let Some(p) = picks.pop() else { return };
        let letter = match p {
            Pick::Paste => "v",
            Pick::Copy => "c",
            Pick::Cut => "x",
            Pick::All => "a",
        };
        press(
            self.input, self.inner, letter, self.place, r, clipboard, shell,
        );
        self.state.open = None;
        shell.request_redraw();
    }
}
