use super::*;

#[test]
fn parses_two_and_three_part_and_prefixed_crashgen_versions() {
    assert_eq!(
        CrashgenVersion::parse("1.28.0"),
        Some(CrashgenVersion::new(1, 28, 0))
    );
    assert_eq!(
        CrashgenVersion::parse("v1.29.1"),
        Some(CrashgenVersion::new(1, 29, 1))
    );
    assert_eq!(
        CrashgenVersion::parse("V1.29.1"),
        Some(CrashgenVersion::new(1, 29, 1))
    );
    assert_eq!(
        CrashgenVersion::parse("Buffout 4 v1.30.2"),
        Some(CrashgenVersion::new(1, 30, 2))
    );
    assert_eq!(
        CrashgenVersion::parse("Addictol v1.3.1 Feb 16 2026 08:02:06"),
        Some(CrashgenVersion::new(1, 3, 1))
    );
    assert_eq!(
        CrashgenVersion::parse("1.28"),
        Some(CrashgenVersion::new(1, 28, 0))
    );
    assert_eq!(
        CrashgenVersion::parse("v1.28."),
        Some(CrashgenVersion::new(1, 28, 0))
    );
    assert_eq!(CrashgenVersion::parse("invalid"), None);
    assert_eq!(CrashgenVersion::parse(""), None);
    assert_eq!(CrashgenVersion::parse("Buffout 4"), None);
    assert_eq!(
        CrashgenVersion::parse("99999999999999999999999999.1.0"),
        None
    );
}

#[test]
fn parse_or_default_display_and_to_tuple_behave_consistently() {
    let parsed = CrashgenVersion::parse_or_default("Buffout 4 v1.28.6");
    assert_eq!(parsed, CrashgenVersion::new(1, 28, 6));
    assert_eq!(parsed.to_string(), "1.28.6");
    assert_eq!(parsed.to_tuple(), (1, 28, 6));

    let fallback = CrashgenVersion::parse_or_default("not a version");
    assert_eq!(fallback, CrashgenVersion::new(0, 0, 0));
    assert_eq!(fallback.to_tuple(), (0, 0, 0));
}

#[test]
fn checks_version_status_against_floors_and_exact_match_exceptions() {
    let floors = [CrashgenVersion::new(1, 38, 1)];
    let exceptions = [CrashgenVersion::new(1, 28, 6)];

    // Exact-match exception is valid even though it is below the floor.
    assert_eq!(
        CrashgenVersion::new(1, 28, 6).check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Valid
    );
    // Below exception is outdated.
    assert_eq!(
        CrashgenVersion::new(1, 28, 5).check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Outdated
    );
    // Between exception and floor is outdated.
    assert_eq!(
        CrashgenVersion::new(1, 37, 0).check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Outdated
    );
    // At or above floor is valid.
    assert_eq!(
        CrashgenVersion::new(1, 38, 1).check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        CrashgenVersion::new(1, 40, 0).check_version_status_with_exceptions(&floors, &exceptions),
        CrashgenVersionStatus::Valid
    );
    // Empty floors and exceptions means no supported version.
    assert_eq!(
        CrashgenVersion::new(1, 38, 1).check_version_status_with_exceptions(&[], &[]),
        CrashgenVersionStatus::NoSupportedVersion
    );
    // Exception-only list: exact match is valid, anything else is outdated.
    assert_eq!(
        CrashgenVersion::new(1, 28, 6).check_version_status_with_exceptions(&[], &exceptions),
        CrashgenVersionStatus::Valid
    );
    assert_eq!(
        CrashgenVersion::new(1, 38, 1).check_version_status_with_exceptions(&[], &exceptions),
        CrashgenVersionStatus::Outdated
    );
}
