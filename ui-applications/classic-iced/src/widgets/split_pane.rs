//! Resizable horizontal split pane widget for the `Results` workspace.
//!
//! Clamps the left pane width ratio to `20..=60%` (default `30%`), displays a horizontal resize
//! cursor over the divider handle, and emits `on_resize(percent)` only when the clamped integer
//! percentage changes while dragging (never writing to disk during drags).

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::Operation;
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::mouse;
use iced::{Background, Border, Element, Event, Length, Point, Rectangle, Shadow, Size, Vector};

use crate::theme::palette;

/// Minimum left-pane width percentage enforced by the split pane and `UI.iced`.
pub const MIN_SPLIT_WIDTH_PERCENT: u8 = 20;
/// Maximum left-pane width percentage enforced by the split pane and `UI.iced`.
pub const MAX_SPLIT_WIDTH_PERCENT: u8 = 60;
/// Default left-pane width percentage.
pub const DEFAULT_SPLIT_WIDTH_PERCENT: u8 = 30;
/// Interactive hit-target width of the vertical divider handle (logical pixels).
pub const DIVIDER_HANDLE_WIDTH: f32 = 8.0;
/// Visual hairline thickness rendered inside the divider handle (logical pixels).
const DIVIDER_LINE_WIDTH: f32 = 2.0;

/// Clamps a split width percentage to the valid `20..=60%` range.
#[must_use]
pub const fn clamp_split_percent(percent: u8) -> u8 {
    if percent < MIN_SPLIT_WIDTH_PERCENT {
        MIN_SPLIT_WIDTH_PERCENT
    } else if percent > MAX_SPLIT_WIDTH_PERCENT {
        MAX_SPLIT_WIDTH_PERCENT
    } else {
        percent
    }
}

/// Computes the clamped left-pane percentage (`20..=60%`) for a pointer position inside the split
/// pane's horizontal bounds.
#[must_use]
pub fn compute_split_percent(cursor_x: f32, bounds_x: f32, total_width: f32) -> u8 {
    let available = (total_width - DIVIDER_HANDLE_WIDTH).max(1.0);
    let relative = (cursor_x - bounds_x - DIVIDER_HANDLE_WIDTH * 0.5).clamp(0.0, available);
    let raw = ((relative / available) * 100.0).round();
    clamp_split_percent(raw.clamp(0.0, 100.0) as u8)
}

/// Computes the exact pixel widths `(left_width, divider_width, right_width)` for `total_width`
/// and `ratio_percent`.
#[must_use]
pub fn split_pane_widths(total_width: f32, ratio_percent: u8) -> (f32, f32, f32) {
    let divider = DIVIDER_HANDLE_WIDTH.min(total_width.max(0.0));
    let available = (total_width - divider).max(0.0);
    let clamped = clamp_split_percent(ratio_percent);
    let left = (available * (f32::from(clamped) / 100.0))
        .round()
        .clamp(0.0, available);
    let right = (available - left).max(0.0);
    (left, divider, right)
}

/// Constructs a resizable horizontal [`SplitPane`] widget.
pub fn split_pane<'a, Message: 'a>(
    left: impl Into<Element<'a, Message>>,
    right: impl Into<Element<'a, Message>>,
    ratio_percent: u8,
    on_resize: impl Fn(u8) -> Message + 'a,
) -> Element<'a, Message> {
    SplitPane {
        left: left.into(),
        right: right.into(),
        ratio_percent: clamp_split_percent(ratio_percent),
        on_resize: Box::new(on_resize),
    }
    .into()
}

#[derive(Debug, Default)]
struct SplitPaneState {
    is_dragging: bool,
}

/// Custom horizontal split pane widget with draggable divider handle.
pub struct SplitPane<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    left: Element<'a, Message, Theme, Renderer>,
    right: Element<'a, Message, Theme, Renderer>,
    ratio_percent: u8,
    on_resize: Box<dyn Fn(u8) -> Message + 'a>,
}

impl<'a, Message, Theme, Renderer> SplitPane<'a, Message, Theme, Renderer> {
    fn divider_bounds(&self, bounds: Rectangle) -> Rectangle {
        let (left_width, divider_width, _) = split_pane_widths(bounds.width, self.ratio_percent);
        Rectangle {
            x: bounds.x + left_width,
            y: bounds.y,
            width: divider_width,
            height: bounds.height,
        }
    }
}

impl<'a, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for SplitPane<'a, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SplitPaneState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SplitPaneState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.left), Tree::new(&self.right)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.left, &self.right]);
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
        let max_size = limits.max();
        let total_size = Size::new(max_size.width.max(0.0), max_size.height.max(0.0));
        let (left_width, divider_width, right_width) =
            split_pane_widths(total_size.width, self.ratio_percent);

        let left_limits = layout::Limits::new(
            Size::new(left_width, total_size.height),
            Size::new(left_width, total_size.height),
        );
        let left_node =
            self.left
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &left_limits);

        let right_limits = layout::Limits::new(
            Size::new(right_width, total_size.height),
            Size::new(right_width, total_size.height),
        );
        let right_node = self
            .right
            .as_widget_mut()
            .layout(&mut tree.children[1], renderer, &right_limits)
            .move_to(Point::new(left_width + divider_width, 0.0));

        layout::Node::with_children(total_size, vec![left_node, right_node])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            let mut children = layout.children();
            if let Some(left_layout) = children.next() {
                self.left.as_widget_mut().operate(
                    &mut tree.children[0],
                    left_layout,
                    renderer,
                    operation,
                );
            }
            if let Some(right_layout) = children.next() {
                self.right.as_widget_mut().operate(
                    &mut tree.children[1],
                    right_layout,
                    renderer,
                    operation,
                );
            }
        });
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
        let state = tree.state.downcast_mut::<SplitPaneState>();
        let bounds = layout.bounds();
        let divider = self.divider_bounds(bounds);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cursor.is_over(divider) =>
            {
                state.is_dragging = true;
                shell.capture_event();
                return;
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.is_dragging => {
                let next_percent = compute_split_percent(position.x, bounds.x, bounds.width);
                if next_percent != self.ratio_percent {
                    shell.publish((self.on_resize)(next_percent));
                }
                shell.capture_event();
                return;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.is_dragging =>
            {
                state.is_dragging = false;
                shell.capture_event();
                return;
            }
            _ => {}
        }

        let mut children = layout.children();
        if let Some(left_layout) = children.next() {
            self.left.as_widget_mut().update(
                &mut tree.children[0],
                event,
                left_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        if let Some(right_layout) = children.next() {
            self.right.as_widget_mut().update(
                &mut tree.children[1],
                event,
                right_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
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
        let state = tree.state.downcast_ref::<SplitPaneState>();
        let divider = self.divider_bounds(layout.bounds());
        if state.is_dragging || cursor.is_over(divider) {
            return mouse::Interaction::ResizingHorizontally;
        }

        let mut children = layout.children();
        if let Some(left_layout) = children.next()
            && cursor.is_over(left_layout.bounds())
        {
            return self.left.as_widget().mouse_interaction(
                &tree.children[0],
                left_layout,
                cursor,
                viewport,
                renderer,
            );
        }
        if let Some(right_layout) = children.next()
            && cursor.is_over(right_layout.bounds())
        {
            return self.right.as_widget().mouse_interaction(
                &tree.children[1],
                right_layout,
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
        let state = tree.state.downcast_ref::<SplitPaneState>();
        let mut children = layout.children();
        if let Some(left_layout) = children.next() {
            self.left.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                left_layout,
                cursor,
                viewport,
            );
        }
        if let Some(right_layout) = children.next() {
            self.right.as_widget().draw(
                &tree.children[1],
                renderer,
                theme,
                style,
                right_layout,
                cursor,
                viewport,
            );
        }

        let divider = self.divider_bounds(layout.bounds());
        let highlighted = state.is_dragging || cursor.is_over(divider);
        let line_width = if highlighted { DIVIDER_LINE_WIDTH } else { 1.0 };
        let line_color = if state.is_dragging {
            palette::ACCENT_PRIMARY
        } else if highlighted {
            palette::BORDER_STRONG
        } else {
            palette::BORDER_SUBTLE
        };

        let line_bounds = Rectangle {
            x: divider.x + ((divider.width - line_width) * 0.5).floor(),
            y: divider.y,
            width: line_width,
            height: divider.height,
        };

        renderer.fill_quad(
            Quad {
                bounds: line_bounds,
                border: Border::default(),
                shadow: Shadow::default(),
                snap: true,
            },
            Background::Color(line_color),
        );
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
        let left_layout = children.next()?;
        let right_layout = children.next()?;

        let (left_tree, rest) = tree.children.split_at_mut(1);
        let right_tree = &mut rest[0];

        if let Some(overlay) = self.left.as_widget_mut().overlay(
            &mut left_tree[0],
            left_layout,
            renderer,
            viewport,
            translation,
        ) {
            return Some(overlay);
        }

        self.right.as_widget_mut().overlay(
            right_tree,
            right_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<SplitPane<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(pane: SplitPane<'a, Message, Theme, Renderer>) -> Self {
        Element::new(pane)
    }
}

#[cfg(test)]
#[path = "split_pane_tests.rs"]
mod tests;
