use super::*;

#[test]
fn test_is_valid_executable_path_nonexistent() {
    assert!(!is_valid_executable_path(Path::new("nonexistent_file.exe")));
}

#[test]
fn test_is_valid_executable_path_wrong_extension() {
    let temp = tempfile::NamedTempFile::with_suffix(".txt").unwrap();
    assert!(!is_valid_executable_path(temp.path()));
}

#[test]
fn test_is_valid_executable_path_exe() {
    let temp = tempfile::NamedTempFile::with_suffix(".exe").unwrap();
    assert!(is_valid_executable_path(temp.path()));
}

#[test]
fn test_is_valid_executable_path_dll() {
    let temp = tempfile::NamedTempFile::with_suffix(".dll").unwrap();
    assert!(is_valid_executable_path(temp.path()));
}

#[test]
fn test_is_valid_executable_path_case_insensitive() {
    let temp = tempfile::NamedTempFile::with_suffix(".EXE").unwrap();
    assert!(is_valid_executable_path(temp.path()));
}

#[test]
fn test_extract_pe_version_invalid_path() {
    let result = extract_pe_version(Path::new("nonexistent.exe"));
    assert!(matches!(result, Err(PeVersionError::InvalidPath(_))));
}

#[test]
fn test_extract_pe_version_not_a_pe() {
    let temp = tempfile::NamedTempFile::with_suffix(".exe").unwrap();
    std::fs::write(temp.path(), b"not a real PE file").unwrap();
    let result = extract_pe_version(temp.path());
    assert!(matches!(result, Err(PeVersionError::InvalidPe(_))));
}

#[test]
fn test_extract_pe_version_wrong_extension() {
    let temp = tempfile::NamedTempFile::with_suffix(".txt").unwrap();
    let result = extract_pe_version(temp.path());
    assert!(matches!(result, Err(PeVersionError::InvalidPath(_))));
}

/// Integration test: extract version from a real system DLL if available.
#[test]
#[cfg(target_os = "windows")]
fn test_extract_pe_version_real_dll() {
    let kernel32 = Path::new("C:\\Windows\\System32\\kernel32.dll");
    if kernel32.exists() {
        let result = extract_pe_version(kernel32);
        assert!(
            result.is_ok(),
            "Failed to extract version from kernel32.dll: {:?}",
            result.err()
        );
        let (major, minor, _patch, _build) = result.unwrap();
        assert!(major > 0, "Expected non-zero major version, got {major}");
        assert!(
            major >= 6,
            "Expected major >= 6 for modern Windows, got {major}.{minor}"
        );
    }
}

/// Typed PE errors keep their messages after relocating into `classic-scangame-core`.
#[test]
fn test_extract_pe_version_error_messages() {
    let missing = extract_pe_version(Path::new("nonexistent.exe")).unwrap_err();
    assert_eq!(
        missing.to_string(),
        "Invalid executable path: nonexistent.exe"
    );

    let temp = tempfile::NamedTempFile::with_suffix(".exe").unwrap();
    std::fs::write(temp.path(), b"not a real PE file").unwrap();
    let invalid = extract_pe_version(temp.path()).unwrap_err();
    assert!(
        invalid.to_string().starts_with("Not a valid PE file: "),
        "unexpected message: {invalid}"
    );
}

/// The test-support builder yields a PE whose version resource round-trips.
#[test]
fn test_extract_pe_version_reads_a_synthesized_version_resource() {
    for version in [(0, 0, 6, 23), (1, 10, 163, 0), (0xFFFF, 1, 0xFFFF, 2)] {
        let temp = tempfile::NamedTempFile::with_suffix(".exe").unwrap();
        std::fs::write(temp.path(), test_support::versioned_pe_bytes(version)).unwrap();
        assert_eq!(extract_pe_version(temp.path()).unwrap(), version);
    }
}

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
