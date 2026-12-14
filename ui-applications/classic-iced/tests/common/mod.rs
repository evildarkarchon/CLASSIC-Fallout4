//! Shared headless `iced_test::Simulator` harness helpers for `classic-iced` UI integration tests.

use std::borrow::Cow;

use classic_iced::app::{App, Effect};
use classic_iced::assets;
use classic_iced::message::Message;
use classic_iced::theme;
use iced::{Settings, Size, window};
use iced_test::Simulator;

/// Default logical viewport size used across headless Simulator tests (`1120×740`).
pub const DEFAULT_TEST_SIZE: Size = Size::new(1120.0, 740.0);

/// Builds `iced::Settings` pre-populated with all 4 bundled Inter fonts and `theme::INTER` as the
/// default font, matching production startup.
pub fn simulator_settings() -> Settings {
    let mut settings = Settings {
        default_font: theme::INTER,
        ..Settings::default()
    };
    for font_bytes in assets::bundled_fonts() {
        settings.fonts.push(Cow::Borrowed(font_bytes));
    }
    settings
}

/// Builds a headless `iced_test::Simulator` over `app.view(main_window_id)` at `DEFAULT_TEST_SIZE`.
pub fn build_simulator(app: &App) -> Simulator<'_, Message> {
    let main_id = app
        .main_window_id()
        .expect("test App must have a main_window_id");
    Simulator::with_size(simulator_settings(), DEFAULT_TEST_SIZE, app.view(main_id))
}

/// Builds a headless `iced_test::Simulator` over a specific daemon `window_id` at `size`.
#[allow(dead_code)]
pub fn build_simulator_for_window(
    app: &App,
    window_id: window::Id,
    size: Size,
) -> Simulator<'_, Message> {
    Simulator::with_size(simulator_settings(), size, app.view(window_id))
}

/// Runs `interact` on a headless `Simulator` over `app.view(main_window_id)` and drains any
/// emitted messages through `App::reduce`, returning all emitted `Effect`s.
pub fn interact_and_reduce(
    app: &mut App,
    interact: impl FnOnce(&mut Simulator<'_, Message>),
) -> Vec<Effect> {
    let main_id = app
        .main_window_id()
        .expect("test App must have a main_window_id");
    interact_and_reduce_for_window(app, main_id, DEFAULT_TEST_SIZE, interact)
}

/// Runs `interact` on a headless `Simulator` over a specific daemon `window_id` and drains any
/// emitted messages through `App::reduce`, returning all emitted `Effect`s.
#[allow(dead_code)]
pub fn interact_and_reduce_for_window(
    app: &mut App,
    window_id: window::Id,
    size: Size,
    interact: impl FnOnce(&mut Simulator<'_, Message>),
) -> Vec<Effect> {
    let messages: Vec<Message> = {
        let mut sim = build_simulator_for_window(app, window_id, size);
        interact(&mut sim);
        sim.into_messages().collect()
    };
    let mut effects = Vec::new();
    for msg in messages {
        effects.extend(app.reduce(msg));
    }
    effects
}
