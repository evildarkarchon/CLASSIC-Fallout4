use futures::StreamExt as _;
use tempfile::TempDir;

use super::*;

#[test]
fn build_papyrus_stream_emits_initial_event_from_shared_papyrus_monitor() {
    let temp = TempDir::new().expect("temp dir");
    let missing_path = temp.path().join("Papyrus.0.log");
    let key = PapyrusPollKey(missing_path);

    let first_event = classic_shared_core::get_runtime().block_on(async move {
        let mut stream = std::pin::pin!(build_papyrus_stream(&key));
        tokio::time::timeout(Duration::from_secs(2), stream.next())
            .await
            .expect("first poll tick should emit immediately")
    });

    assert_eq!(first_event, Some(PapyrusPollEvent::Waiting));
}

#[test]
fn build_papyrus_window_settings_clamps_to_minimum_dimensions() {
    let settings = build_papyrus_window_settings(PapyrusWindowSize {
        width: 120,
        height: 100,
    });
    assert_eq!(settings.size.width, MIN_PAPYRUS_WINDOW_WIDTH as f32);
    assert_eq!(settings.size.height, MIN_PAPYRUS_WINDOW_HEIGHT as f32);
    assert_eq!(
        settings.min_size,
        Some(Size::new(
            MIN_PAPYRUS_WINDOW_WIDTH as f32,
            MIN_PAPYRUS_WINDOW_HEIGHT as f32,
        ))
    );
    assert!(!settings.exit_on_close_request);
    assert!(settings.resizable);
}
