use super::*;

#[test]
fn test_parse_version() {
    assert_eq!(parse_version("1.10.163").unwrap(), Version::new(1, 10, 163));
    assert_eq!(
        parse_version("1.10.163.0").unwrap(),
        Version::new(1, 10, 163)
    );
    assert_eq!(
        parse_version("v1.10.163").unwrap(),
        Version::new(1, 10, 163)
    );
    assert_eq!(parse_version("0.6.23").unwrap(), Version::new(0, 6, 23));
}

#[test]
fn test_parse_version_errors() {
    assert!(parse_version("").is_err());
    assert!(parse_version("invalid").is_err());
    assert!(parse_version("1").is_err());
}

#[test]
fn test_parse_version_typed_errors_and_messages() {
    let empty = parse_version("").unwrap_err();
    assert!(matches!(empty, VersionError::EmptyVersion));
    assert_eq!(empty.to_string(), "Version string is empty");

    let short = parse_version("1").unwrap_err();
    assert!(matches!(short, VersionError::InvalidFormat(_)));
    assert_eq!(
        short.to_string(),
        "Invalid version format: Version must have at least major.minor: 1"
    );

    let bad_major = parse_version("x.1").unwrap_err();
    assert!(matches!(bad_major, VersionError::ParseError(_)));
    assert_eq!(
        bad_major.to_string(),
        "Invalid version string: Invalid major version: x"
    );

    let bad_minor = parse_version("1.y").unwrap_err();
    assert!(matches!(bad_minor, VersionError::ParseError(_)));
    assert_eq!(
        bad_minor.to_string(),
        "Invalid version string: Invalid minor version: y"
    );

    let bad_patch = parse_version("1.2.z").unwrap_err();
    assert!(matches!(bad_patch, VersionError::ParseError(_)));
    assert_eq!(
        bad_patch.to_string(),
        "Invalid version string: Invalid patch version: z"
    );
}

#[test]
fn test_parse_version_loose_normalization() {
    assert_eq!(parse_version("  V1.2  ").unwrap(), Version::new(1, 2, 0));
    assert_eq!(
        parse_version("1.10.163.99").unwrap(),
        Version::new(1, 10, 163)
    );
}
