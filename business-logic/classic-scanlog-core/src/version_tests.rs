use super::*;

#[test]
fn test_is_fake_bot_compatible_buffout_version_detects_low_fake_version() {
    assert!(is_fake_bot_compatible_buffout_version("Buffout 4 v1.1.0"));
    assert!(is_fake_bot_compatible_buffout_version("Buffout 4 v1.19.9"));
    assert!(!is_fake_bot_compatible_buffout_version("Buffout 4 v1.28.6"));
    assert!(!is_fake_bot_compatible_buffout_version(
        "Addictol v1.1.0 Feb 16 2026 08:02:06"
    ));
}
