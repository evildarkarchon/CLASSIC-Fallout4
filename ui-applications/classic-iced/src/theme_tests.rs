use super::*;

fn assert_rgb_hex(color: Color, expected_hex: u32) {
    let expected = palette::rgb_hex(expected_hex);
    assert!((color.r - expected.r).abs() < 1e-5);
    assert!((color.g - expected.g).abs() < 1e-5);
    assert!((color.b - expected.b).abs() < 1e-5);
}

#[test]
fn workbench_theme_uses_locked_variant_a_palette_tokens() {
    let theme = workbench_theme();
    let pal = theme.palette();

    assert_rgb_hex(pal.background, 0x12151B);
    assert_rgb_hex(pal.text, 0xE6ECF3);
    assert_rgb_hex(pal.primary, 0x4ADE62);
    assert_rgb_hex(pal.warning, 0xE8B339);
    assert_rgb_hex(pal.danger, 0xFF6B6B);

    assert_rgb_hex(palette::BG_RAIL, 0x0E1116);
    assert_rgb_hex(palette::BG_SURFACE, 0x181D25);
    assert_rgb_hex(palette::BG_SURFACE_ELEVATED, 0x202733);
    assert_rgb_hex(palette::BG_INPUT, 0x0F1319);
    assert_rgb_hex(palette::BORDER_SUBTLE, 0x252D3A);
    assert_rgb_hex(palette::BORDER_STRONG, 0x354154);
    assert_rgb_hex(palette::ACCENT_LINK, 0x58A6FF);
}

#[test]
fn layout_and_radii_match_variant_a_spec() {
    assert_eq!(layout::RAIL_WIDTH, 196.0);
    assert_eq!(layout::RAIL_ACTIVE_BAR_WIDTH, 3.0);
    assert_eq!(radius::SM, 4.0);
    assert_eq!(radius::MD, 6.0);
    assert_eq!(radius::LG, 8.0);
}
