//! The menu behind the right mouse button. It floats above the whole page, opens where
//! the mouse is, and goes away with a click beside it, like in every other program.

use crate::Msg;
use crate::ui::view::El;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay, renderer};
use iced::{Event, Length, Point, Rectangle, Size, Theme, Vector, mouse, window};
use std::cell::Cell;

type R = iced::Renderer;

/// Where a menu of this size fits, if it should begin at `at`.
pub fn place(at: Point, size: Size, window: Size, rtl: bool) -> Point {
    let left = if rtl { size.width } else { 0.0 };
    let x = (at.x - left).min(window.width - size.width - 4.0);
    let y = at.y.min(window.height - size.height - 4.0);
    Point::new(x.max(4.0), y.max(4.0))
}

struct Layer<'a> {
    page: El<'a>,
    menu: Option<El<'a>>,
    at: Point,
    rtl: bool,
    /// Where the mouse was pressed last, for the menu that opens because of it.
    pointer: &'a Cell<Point>,
}

pub fn layer<'a>(
    page: El<'a>,
    menu: Option<El<'a>>,
    at: Point,
    rtl: bool,
    pointer: &'a Cell<Point>,
) -> El<'a> {
    El::new(Layer {
        page,
        menu,
        at,
        rtl,
        pointer,
    })
}

impl Widget<Msg, Theme, R> for Layer<'_> {
    /// Without a tag of its own it would be taken for the empty page before the first.
    fn tag(&self) -> tree::Tag {
        struct Mine;
        tree::Tag::of::<Mine>()
    }
    fn children(&self) -> Vec<Tree> {
        let menu = self.menu.as_ref().map_or(Tree::empty(), Tree::new);
        vec![Tree::new(&self.page), menu]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.children[0].diff(&self.page);
        match &self.menu {
            Some(m) => tree.children[1].diff(m),
            None => tree.children[1] = Tree::empty(),
        }
    }
    fn size(&self) -> Size<Length> {
        self.page.as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, r: &R, limits: &layout::Limits) -> layout::Node {
        let page = self.page.as_widget_mut();
        page.layout(&mut tree.children[0], r, limits)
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
        let page = self.page.as_widget();
        page.draw(&tree.children[0], r, theme, style, layout, cursor, viewport);
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, r: &R, o: &mut dyn Operation) {
        let page = self.page.as_widget_mut();
        page.operate(&mut tree.children[0], layout, r, o);
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        r: &R,
    ) -> mouse::Interaction {
        let page = self.page.as_widget();
        page.mouse_interaction(&tree.children[0], layout, cursor, viewport, r)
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
        if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && let Some(at) = cursor.position()
        {
            self.pointer.set(at);
        }
        let page = self.page.as_widget_mut();
        let inner = &mut tree.children[0];
        page.update(inner, event, layout, cursor, r, clipboard, shell, viewport);
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        r: &R,
        viewport: &Rectangle,
        move_by: Vector,
    ) -> Option<overlay::Element<'b, Msg, Theme, R>> {
        let [inner, drawn] = tree.children.as_mut_slice() else {
            return None;
        };
        let page = self.page.as_widget_mut();
        let under = page.overlay(inner, layout, r, viewport, move_by);
        let Some(menu) = &mut self.menu else {
            return under;
        };
        let menu = overlay::Element::new(Box::new(Floating {
            menu,
            drawn,
            at: self.at,
            rtl: self.rtl,
        }));
        let all = under.into_iter().chain([menu]).collect();
        Some(overlay::Group::with_children(all).overlay())
    }
}

struct Floating<'a, 'b> {
    menu: &'b mut El<'a>,
    drawn: &'b mut Tree,
    at: Point,
    rtl: bool,
}

impl overlay::Overlay<Msg, Theme, R> for Floating<'_, '_> {
    fn layout(&mut self, r: &R, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let node = self.menu.as_widget_mut().layout(self.drawn, r, &limits);
        let to = place(self.at, node.size(), bounds, self.rtl);
        node.move_to(to)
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
        let over = cursor.is_over(b);
        let beside = match event {
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }) => {
                !over
            }
            Event::Window(window::Event::Unfocused | window::Event::Resized(_)) => true,
            _ => false,
        };
        if beside {
            shell.publish(Msg::MenuOver);
            // The click only closes it. The right button opens the next one at once.
            if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(b)) if *b != mouse::Button::Right)
            {
                shell.capture_event();
            }
            return;
        }
        let menu = self.menu.as_widget_mut();
        menu.update(self.drawn, event, layout, cursor, r, clipboard, shell, &b);
        if over && matches!(event, Event::Mouse(_)) {
            shell.capture_event();
        }
    }
}
