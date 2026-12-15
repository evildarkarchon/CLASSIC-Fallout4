use super::*;

#[test]
fn markdown_settings_uses_explicit_inter_font_and_scales_with_zoom_clamping() {
    let default_settings = markdown_settings(100);
    assert_eq!(default_settings.style.font, theme::INTER);
    assert_eq!(default_settings.style.inline_code_font, theme::MONOSPACE);
    assert_eq!(default_settings.style.code_block_font, theme::MONOSPACE);
    assert_eq!(default_settings.style.link_color, palette::ACCENT_LINK);
    assert!((default_settings.text_size.0 - BASE_MARKDOWN_TEXT_PX).abs() < 0.01);
    assert!(default_settings.h1_size.0 > default_settings.h2_size.0);
    assert!(default_settings.h2_size.0 > default_settings.h3_size.0);
    assert!(default_settings.h3_size.0 > default_settings.text_size.0);

    // Clamps below 80% and above 200%
    let min_settings = markdown_settings(50);
    assert!((min_settings.text_size.0 - BASE_MARKDOWN_TEXT_PX * 0.8).abs() < 0.01);

    let max_settings = markdown_settings(300);
    assert!((max_settings.text_size.0 - BASE_MARKDOWN_TEXT_PX * 2.0).abs() < 0.01);
}
