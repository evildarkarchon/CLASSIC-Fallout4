use super::{ParsedSemver, extract_classic_info_version};

fn yaml_with_version(version: &str) -> String {
    format!("CLASSIC_Info:\n  version: {version}\n")
}

#[test]
fn extract_classic_info_version_rejects_leading_zero_components() {
    for bad in [
        "v01.2.3", "v1.02.3", "v1.2.03", "01.2.3", "1.02.3", "1.2.03",
    ] {
        let err = extract_classic_info_version(&yaml_with_version(bad))
            .expect_err("leading-zero component must be rejected");
        assert!(
            err.contains("leading zero"),
            "reason must name the leading-zero rule for `{bad}`, got: {err}",
        );
    }
}

#[test]
fn extract_classic_info_version_rejects_components_outside_u32_range() {
    for bad in ["v4294967296.0.0", "v1.4294967296.0", "v1.0.4294967296"] {
        let err = extract_classic_info_version(&yaml_with_version(bad))
            .expect_err("out-of-range component must be rejected");
        assert!(
            err.contains("32-bit"),
            "reason must name the 32-bit range rule for `{bad}`, got: {err}",
        );
    }
}

#[test]
fn extract_classic_info_version_accepts_valid_quoted_and_prefixed_versions() {
    for (input, expected_str, expected_triple) in [
        (
            "v0.0.0",
            "0.0.0",
            ParsedSemver {
                major: 0,
                minor: 0,
                patch: 0,
            },
        ),
        (
            "v9.1.0",
            "9.1.0",
            ParsedSemver {
                major: 9,
                minor: 1,
                patch: 0,
            },
        ),
        (
            "\"V9.1.0\" # comment",
            "9.1.0",
            ParsedSemver {
                major: 9,
                minor: 1,
                patch: 0,
            },
        ),
        (
            "'9.2.3'",
            "9.2.3",
            ParsedSemver {
                major: 9,
                minor: 2,
                patch: 3,
            },
        ),
        (
            "v4294967295.0.0",
            "4294967295.0.0",
            ParsedSemver {
                major: u32::MAX,
                minor: 0,
                patch: 0,
            },
        ),
    ] {
        let (version, parsed) = extract_classic_info_version(&yaml_with_version(input))
            .unwrap_or_else(|err| panic!("valid version `{input}` should extract: {err}"));
        assert_eq!(version, expected_str);
        assert_eq!(parsed, expected_triple);
    }
}

#[test]
fn extract_classic_info_version_rejects_missing_section_or_prerelease() {
    let err = extract_classic_info_version("Other:\n  version: 9.1.0\n")
        .expect_err("missing CLASSIC_Info section must fail");
    assert!(err.contains("CLASSIC_Info.version"));

    let err = extract_classic_info_version(&yaml_with_version("9.1.0-rc1"))
        .expect_err("prerelease suffix must fail");
    assert!(err.contains("non-digit"));
}

#[test]
fn win32_version_u64_packs_major_minor_patch() {
    let parsed = ParsedSemver {
        major: 9,
        minor: 1,
        patch: 2,
    };
    assert_eq!(
        parsed.to_win32_version_u64(),
        (9u64 << 48) | (1u64 << 32) | (2u64 << 16)
    );
}
