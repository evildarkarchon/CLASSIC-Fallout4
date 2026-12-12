//! Universal two-tier blocking modal overlay widget.
//!
//! Iced's stock `opaque()` widget only absorbs `Mouse::ButtonPressed` and does **not** prevent
//! `Tab` / `Shift+Tab` focus traversal (`Stack::operate` traverses the base layer) or
//! `Mouse::WheelScrolled` from leaking into background scrollables.
//!
//! [`ModalLayer`] solves all three cleanly in one custom `Widget`:
//! - `operate()` traverses **only** the modal subtree (trapping focus traversal and selectors).
//! - `update()` routes events **only** to the modal subtree and unconditionally captures
//!   mouse button presses/releases, wheel scroll, and touch events so nothing reaches `base`.
//! - Clicking outside the modal card fires `on_backdrop_click` only for
//!   [`ModalTier::Informational`] modals and absorbs the click silently for
//!   [`ModalTier::Decision`] modals.
//! - `mouse_interaction()` inspects only the modal layer (never leaking background hover cursors).

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::mouse;
use iced::{Background, Border, Color, Element, Event, Length, Rectangle, Shadow, Size, Vector};

use crate::state::modals::ModalTier;
use crate::theme::palette;

/// Wraps `base` with a dimmed backdrop and centered `modal_content` card, enforcing the two-tier
/// modal interaction contract.
pub fn modal_overlay<'a, Message: Clone + 'a>(
    base: impl Into<Element<'a, Message>>,
    modal_content: impl Into<Element<'a, Message>>,
    tier: ModalTier,
    on_backdrop_click: Message,
) -> Element<'a, Message> {
    let backdrop_message = match tier {
        ModalTier::Informational => Some(on_backdrop_click),
        ModalTier::Decision => None,
    };

    ModalLayer {
        base: base.into(),
        modal: modal_content.into(),
        backdrop_color: palette::BG_MODAL_BACKDROP,
        on_backdrop_click: backdrop_message,
    }
    .into()
}

/// Custom 2-layer modal widget that isolates rendering, input, scrolling, and focus operations.
pub struct ModalLayer<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    base: Element<'a, Message, Theme, Renderer>,
    modal: Element<'a, Message, Theme, Renderer>,
    backdrop_color: Color,
    on_backdrop_click: Option<Message>,
}

impl<'a, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for ModalLayer<'a, Message, Theme, Renderer>
where
    Message: Clone,
    Renderer: iced::advanced::Renderer,
{
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.base), Tree::new(&self.modal)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.base, &self.modal]);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let base_node = self
            .base
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let container_size = limits.resolve(Length::Fill, Length::Fill, base_node.size());

        let modal_limits = layout::Limits::new(Size::ZERO, container_size);
        let mut modal_node =
            self.modal
                .as_widget_mut()
                .layout(&mut tree.children[1], renderer, &modal_limits);
        let modal_size = modal_node.size();
        let offset = Vector::new(
            ((container_size.width - modal_size.width) * 0.5).max(0.0),
            ((container_size.height - modal_size.height) * 0.5).max(0.0),
        );
        modal_node = modal_node.move_to(iced::Point::new(offset.x, offset.y));

        layout::Node::with_children(container_size, vec![base_node, modal_node])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        // Deliberately traverse ONLY the modal layer so Tab / Shift+Tab focus traversal
        // (and widget selectors) are trapped strictly inside the active modal.
        let mut children = layout.children();
        let _base_layout = children.next();
        if let Some(modal_layout) = children.next() {
            operation.container(None, modal_layout.bounds());
            operation.traverse(&mut |operation| {
                self.modal.as_widget_mut().operate(
                    &mut tree.children[1],
                    modal_layout,
                    renderer,
                    operation,
                );
            });
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let mut children = layout.children();
        let _base_layout = children.next();
        let Some(modal_layout) = children.next() else {
            return;
        };

        // Route events ONLY to the modal subtree — never to `base`.
        self.modal.as_widget_mut().update(
            &mut tree.children[1],
            event,
            modal_layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        if shell.is_event_captured() {
            return;
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let over_overlay = cursor.is_over(layout.bounds());
                let over_modal = cursor.is_over(modal_layout.bounds());
                if over_overlay && !over_modal {
                    if let Some(message) = self.on_backdrop_click.clone() {
                        shell.publish(message);
                    }
                    shell.capture_event();
                } else if over_overlay {
                    shell.capture_event();
                }
            }
            Event::Mouse(
                mouse::Event::ButtonPressed(_)
                | mouse::Event::ButtonReleased(_)
                | mouse::Event::WheelScrolled { .. },
            )
            | Event::Touch(_)
                if cursor.is_over(layout.bounds()) =>
            {
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let mut children = layout.children();
        let _base_layout = children.next();
        if let Some(modal_layout) = children.next() {
            return self.modal.as_widget().mouse_interaction(
                &tree.children[1],
                modal_layout,
                cursor,
                viewport,
                renderer,
            );
        }
        mouse::Interaction::None
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let mut children = layout.children();
        let Some(base_layout) = children.next() else {
            return;
        };
        let Some(modal_layout) = children.next() else {
            return;
        };

        // Draw background shell with unavailable cursor so underlying controls never show hover.
        self.base.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            base_layout,
            mouse::Cursor::Unavailable,
            viewport,
        );

        // Draw dimmed backdrop scrim and modal card in a fresh layer on top of `base`.
        renderer.with_layer(*viewport, |renderer| {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                Background::Color(self.backdrop_color),
            );

            self.modal.as_widget().draw(
                &tree.children[1],
                renderer,
                theme,
                style,
                modal_layout,
                cursor,
                viewport,
            );
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let mut children = layout.children();
        let _base_layout = children.next();
        let modal_layout = children.next()?;
        self.modal.as_widget_mut().overlay(
            &mut tree.children[1],
            modal_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<ModalLayer<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(layer: ModalLayer<'a, Message, Theme, Renderer>) -> Self {
        Element::new(layer)
    }
}

#[cfg(test)]
#[path = "modal_tests.rs"]
mod tests;
