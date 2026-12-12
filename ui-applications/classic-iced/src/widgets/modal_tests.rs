use iced::widget::{button, column, container, text};
use iced::{Event, Length, Point, Size, mouse};
use iced_test::Simulator;

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
enum TestMsg {
    BackgroundClicked,
    ModalAction,
    BackdropDismiss,
}

fn build_modal_scene(tier: ModalTier) -> iced::Element<'static, TestMsg> {
    let base = container(button(text("Background Button")).on_press(TestMsg::BackgroundClicked))
        .width(Length::Fill)
        .height(Length::Fill);

    let card = container(
        column![
            text("Modal Heading"),
            button(text("Modal Button")).on_press(TestMsg::ModalAction),
        ]
        .spacing(8),
    )
    .width(Length::Fixed(300.0))
    .height(Length::Fixed(180.0))
    .padding(16);

    modal_overlay(base, card, tier, TestMsg::BackdropDismiss)
}

#[test]
fn informational_modal_traps_focus_scroll_and_dismisses_on_backdrop_click() {
    let mut sim = Simulator::with_size(
        iced::Settings::default(),
        Size::new(900.0, 600.0),
        build_modal_scene(ModalTier::Informational),
    );

    // Focus/selector trap: background widget must NOT be reachable through `operate`.
    assert!(
        sim.find("Background Button").is_err(),
        "background controls must be isolated from operate() while a modal is open"
    );
    assert!(
        sim.find("Modal Button").is_ok(),
        "modal controls must remain reachable"
    );

    // Wheel scroll over the backdrop must be captured and never leak through.
    sim.point_at(Point::new(20.0, 20.0));
    let wheel_statuses = sim.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: -3.0 },
    })]);
    assert_eq!(wheel_statuses, vec![iced::event::Status::Captured]);

    // Left click on backdrop (outside centered 300x180 card) must publish BackdropDismiss.
    let click_statuses = sim.simulate([
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    assert_eq!(click_statuses[0], iced::event::Status::Captured);

    let messages: Vec<TestMsg> = sim.into_messages().collect();
    assert_eq!(messages, vec![TestMsg::BackdropDismiss]);
}

#[test]
fn decision_modal_captures_backdrop_clicks_without_dismissing() {
    let mut sim = Simulator::with_size(
        iced::Settings::default(),
        Size::new(900.0, 600.0),
        build_modal_scene(ModalTier::Decision),
    );

    sim.point_at(Point::new(20.0, 20.0));
    let click_statuses = sim.simulate([
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    assert_eq!(click_statuses[0], iced::event::Status::Captured);

    let messages: Vec<TestMsg> = sim.into_messages().collect();
    assert!(
        messages.is_empty(),
        "Decision modals must NOT dismiss on backdrop click, got: {messages:?}"
    );
}
