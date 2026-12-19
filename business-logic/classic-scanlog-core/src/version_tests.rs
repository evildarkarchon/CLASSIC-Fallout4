use super::*;

#[test]
fn test_parse_simple_version() {
    let v = CrashgenVersion::parse("1.28.0").unwrap();
    assert_eq!(v.major, 1);
    assert_eq!(v.minor, 28);
    assert_eq!(v.patch, 0);
}

#[test]
fn test_parse_version_with_v_prefix() {
    let v = CrashgenVersion::parse("v1.29.1").unwrap();
    assert_eq!(v.major, 1);
    assert_eq!(v.minor, 29);
    assert_eq!(v.patch, 1);
}

#[test]
fn test_parse_version_from_crashgen_string() {
    let v = CrashgenVersion::parse("Buffout 4 v1.30.2").unwrap();
    assert_eq!(v.major, 1);
    assert_eq!(v.minor, 30);
    assert_eq!(v.patch, 2);
}

#[test]
fn test_parse_version_without_patch() {
    let v = CrashgenVersion::parse("1.28").unwrap();
    assert_eq!(v.major, 1);
    assert_eq!(v.minor, 28);
    assert_eq!(v.patch, 0);
}

#[test]
fn test_version_comparison() {
    let v1 = CrashgenVersion::new(1, 26, 0);
    let v2 = CrashgenVersion::new(1, 28, 0);
    let v3 = CrashgenVersion::new(1, 28, 1);

    assert!(v1 < v2);
    assert!(v2 < v3);
    assert!(v1 < v3);
}

#[test]
fn test_check_version_status_non_vr_outdated_scenario() {
    // Version 1.26.0 is outdated against valid floor [1.28.0]
    let current = CrashgenVersion::new(1, 26, 0);
    let valid = vec![CrashgenVersion::new(1, 28, 0)];
    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Outdated);
}

#[test]
fn test_check_version_status_vr_outdated_scenario() {
    // Version 1.26.0 is outdated against VR valid floor [1.27.0]
    let current = CrashgenVersion::new(1, 26, 0);
    let valid = vec![CrashgenVersion::new(1, 27, 0)];
    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Outdated);
}

#[test]
fn test_check_version_status_vr_matches_valid() {
    // Version 1.28.0 matches a VR valid entry
    let current = CrashgenVersion::new(1, 28, 0);
    let valid = vec![
        CrashgenVersion::new(1, 27, 0),
        CrashgenVersion::new(1, 28, 0),
    ];
    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_check_version_status_vr_newer_than_floor_is_valid() {
    // VR version 1.30.0 is newer than the data-file floor [1.27.0, 1.28.0]
    let current = CrashgenVersion::new(1, 30, 0);
    let valid = vec![
        CrashgenVersion::new(1, 27, 0),
        CrashgenVersion::new(1, 28, 0),
    ];
    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_check_version_status_vr_empty_valid_list() {
    // Any version checked against empty VR valid list returns NoSupportedVersion
    let current = CrashgenVersion::new(1, 27, 0);
    let valid: Vec<CrashgenVersion> = vec![];
    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::NoSupportedVersion);
}

#[test]
fn test_check_version_status_vr_single_valid() {
    // VR version exactly matching the single valid entry returns Valid
    let current = CrashgenVersion::new(1, 27, 0);
    let valid = vec![CrashgenVersion::new(1, 27, 0)];
    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_check_version_status_vr_between_entries() {
    // VR version 1.27.5 between entries [1.27.0, 1.28.0] is above the configured floor.
    let current = CrashgenVersion::new(1, 27, 5);
    let valid = vec![
        CrashgenVersion::new(1, 27, 0),
        CrashgenVersion::new(1, 28, 0),
    ];
    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_crashgen_version_gen() {
    let v = crashgen_version_gen("v1.28.0");
    assert_eq!(v.major, 1);
    assert_eq!(v.minor, 28);

    // Invalid version defaults to 0.0.0
    let v_invalid = crashgen_version_gen("invalid");
    assert_eq!(v_invalid.major, 0);
}

// ========== List-based version checking tests ==========

#[test]
fn test_check_version_status_valid() {
    let current = CrashgenVersion::new(1, 28, 6);
    let valid = vec![
        CrashgenVersion::new(1, 28, 6),
        CrashgenVersion::new(1, 37, 0),
    ];

    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_check_version_status_valid_second_option() {
    let current = CrashgenVersion::new(1, 37, 0);
    let valid = vec![
        CrashgenVersion::new(1, 28, 6),
        CrashgenVersion::new(1, 37, 0),
    ];

    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_check_version_status_outdated() {
    let current = CrashgenVersion::new(1, 26, 0);
    let valid = vec![
        CrashgenVersion::new(1, 28, 6),
        CrashgenVersion::new(1, 37, 0),
    ];

    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Outdated);
}

#[test]
fn test_check_version_status_newer_than_floor_is_valid() {
    let current = CrashgenVersion::new(1, 40, 0);
    let valid = vec![
        CrashgenVersion::new(1, 28, 6),
        CrashgenVersion::new(1, 37, 0),
    ];

    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_check_version_status_addictol_patch_above_floor_is_valid() {
    let current = CrashgenVersion::parse("Addictol v1.3.1 Feb 16 2026 08:02:06").unwrap();
    let valid = vec![CrashgenVersion::parse("1.3.0").unwrap()];

    let status = current.check_version_status_with_exceptions(&valid, &[]);

    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_check_version_status_no_supported_version() {
    let current = CrashgenVersion::new(1, 28, 6);
    let valid: Vec<CrashgenVersion> = vec![];

    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::NoSupportedVersion);
}

#[test]
fn test_check_crashgen_version_status_convenience() {
    // Valid version
    let status =
        check_crashgen_version_status_with_exceptions("1.28.6", &["1.28.6", "1.37.0"], &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);

    // Outdated version
    let status =
        check_crashgen_version_status_with_exceptions("1.26.0", &["1.28.6", "1.37.0"], &[]);
    assert_eq!(status, CrashgenVersionStatus::Outdated);

    // Newer than the data-file floor
    let status =
        check_crashgen_version_status_with_exceptions("1.40.0", &["1.28.6", "1.37.0"], &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);

    // No supported version
    let status = check_crashgen_version_status_with_exceptions("1.28.6", &[], &[]);
    assert_eq!(status, CrashgenVersionStatus::NoSupportedVersion);
}

#[test]
fn test_check_version_status_between_valid_versions() {
    // Version 1.30.0 is between 1.28.6 and 1.37.0 but still above the floor
    let current = CrashgenVersion::new(1, 30, 0);
    let valid = vec![
        CrashgenVersion::new(1, 28, 6),
        CrashgenVersion::new(1, 37, 0),
    ];

    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_version_equality_ignores_prefix_formatting() {
    // Parse from different string formats that yield the same version
    let v1 = CrashgenVersion::parse("Buffout 4 v1.28.6").unwrap();
    let v2 = CrashgenVersion::parse("1.28.6").unwrap();
    let v3 = CrashgenVersion::parse("v1.28.6").unwrap();

    // They should be equal because major/minor/patch are the same
    assert_eq!(v1, v2);
    assert_eq!(v1, v3);
    assert_eq!(v2, v3);
}

#[test]
fn test_check_version_status_with_different_prefix_formatting() {
    // This is the real-world scenario: crash log contains "Buffout 4 v1.28.6"
    // but valid versions list contains "1.28.6"
    let current = CrashgenVersion::parse("Buffout 4 v1.28.6").unwrap();
    let valid = vec![
        CrashgenVersion::parse("1.28.6").unwrap(),
        CrashgenVersion::parse("1.37.0").unwrap(),
    ];

    let status = current.check_version_status_with_exceptions(&valid, &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);
}

#[test]
fn test_check_version_status_with_exceptions_og_buffout_rule() {
    let floor = CrashgenVersion::parse("1.38.1").unwrap();
    let exception = CrashgenVersion::parse("1.28.6").unwrap();
    let floors = [floor];
    let exceptions = [exception];

    let legacy = CrashgenVersion::parse("Buffout 4 v1.28.6").unwrap();
    assert_eq!(
        legacy.check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Valid
    );

    let between = CrashgenVersion::parse("Buffout 4 v1.30.0").unwrap();
    assert_eq!(
        between.check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Outdated
    );

    let outdated_ng = CrashgenVersion::parse("Buffout 4 v1.37.0").unwrap();
    assert_eq!(
        outdated_ng.check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Outdated
    );

    let current = CrashgenVersion::parse("Buffout 4 v1.38.1").unwrap();
    assert_eq!(
        current.check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Valid
    );

    let below_exception = CrashgenVersion::parse("Buffout 4 v1.28.5").unwrap();
    assert_eq!(
        below_exception.check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Outdated
    );
}

#[test]
fn test_check_crashgen_version_status_with_exceptions_convenience() {
    let status = check_crashgen_version_status_with_exceptions(
        "Buffout 4 v1.28.6",
        &["1.38.1"],
        &["1.28.6"],
    );
    assert_eq!(status, CrashgenVersionStatus::Valid);

    let status = check_crashgen_version_status_with_exceptions(
        "Buffout 4 v1.37.0",
        &["1.38.1"],
        &["1.28.6"],
    );
    assert_eq!(status, CrashgenVersionStatus::Outdated);

    let status =
        check_crashgen_version_status_with_exceptions("Buffout 4 v1.40.0", &["1.38.1"], &[]);
    assert_eq!(status, CrashgenVersionStatus::Valid);

    let status = check_crashgen_version_status_with_exceptions("Buffout 4 v1.30.0", &[], &[]);
    assert_eq!(status, CrashgenVersionStatus::NoSupportedVersion);
}

#[test]
fn test_check_crashgen_version_status_with_crashgen_prefix() {
    // Test the convenience function with real-world inputs
    let status = check_crashgen_version_status_with_exceptions(
        "Buffout 4 v1.28.6",
        &["1.28.6", "1.37.0"],
        &[],
    );
    assert_eq!(status, CrashgenVersionStatus::Valid);

    let status = check_crashgen_version_status_with_exceptions(
        "Buffout 4 v1.37.0",
        &["1.28.6", "1.37.0"],
        &[],
    );
    assert_eq!(status, CrashgenVersionStatus::Valid);

    let status = check_crashgen_version_status_with_exceptions(
        "Buffout 4 v1.30.0",
        &["1.28.6", "1.37.0"],
        &[],
    );
    assert_eq!(status, CrashgenVersionStatus::Valid);

    let status = check_crashgen_version_status_with_exceptions(
        "Buffout 4 v1.26.0",
        &["1.28.6", "1.37.0"],
        &[],
    );
    assert_eq!(status, CrashgenVersionStatus::Outdated);
}

#[test]
fn test_is_fake_bot_compatible_buffout_version_detects_low_fake_version() {
    assert!(is_fake_bot_compatible_buffout_version("Buffout 4 v1.1.0"));
    assert!(is_fake_bot_compatible_buffout_version("Buffout 4 v1.19.9"));
    assert!(!is_fake_bot_compatible_buffout_version("Buffout 4 v1.28.6"));
    assert!(!is_fake_bot_compatible_buffout_version(
        "Addictol v1.1.0 Feb 16 2026 08:02:06"
    ));
}
