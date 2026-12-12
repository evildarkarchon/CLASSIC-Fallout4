use super::*;

#[test]
fn bundled_fonts_are_non_empty_ttf_payloads() {
    let fonts = bundled_fonts();
    assert_eq!(fonts.len(), 4);
    for font in fonts {
        assert!(
            font.len() > 10_000,
            "bundled Inter font should be non-trivial"
        );
        // TrueType SFNT header (`00 01 00 00`) or OpenType (`OTTO`).
        assert!(
            font.starts_with(&[0x00, 0x01, 0x00, 0x00]) || font.starts_with(b"OTTO"),
            "bundled Inter font should carry a valid SFNT/OpenType signature"
        );
    }
}

#[test]
fn classic_ico_decodes_valid_rgba_for_window_and_logo() {
    let small = decode_classic_icon(32).expect("32px icon entry should decode");
    assert!(small.width > 0 && small.height > 0);
    assert_eq!(small.rgba.len(), (small.width * small.height * 4) as usize);

    let logo = decode_classic_icon(64).expect("logo icon entry should decode");
    assert!(logo.width >= 32 && logo.height >= 32);
    assert_eq!(logo.rgba.len(), (logo.width * logo.height * 4) as usize);

    assert!(window_icon().is_some(), "window_icon should succeed");
    assert!(
        logo_image_handle().is_some(),
        "logo_image_handle should succeed"
    );
}
