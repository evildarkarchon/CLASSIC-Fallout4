use super::*;

#[test]
fn test_parse_4_component() {
    let v = GameVersion::parse("1.10.163.0").unwrap();
    assert_eq!(v.major, 1);
    assert_eq!(v.minor, 10);
    assert_eq!(v.patch, 163);
    assert_eq!(v.build, 0);
}

#[test]
fn test_parse_3_component() {
    let v = GameVersion::parse("1.10.163").unwrap();
    assert_eq!(v.major, 1);
    assert_eq!(v.minor, 10);
    assert_eq!(v.patch, 163);
    assert_eq!(v.build, 0);
}

#[test]
fn test_parse_invalid() {
    assert!(GameVersion::parse("1.10").is_err());
    assert!(GameVersion::parse("1.10.163.0.1").is_err());
    assert!(GameVersion::parse("abc.def.ghi").is_err());
    assert!(GameVersion::parse("").is_err());
}

#[test]
fn test_display() {
    let v = GameVersion::new(1, 10, 163, 0);
    assert_eq!(v.to_string(), "1.10.163.0");
}

#[test]
fn test_comparison() {
    let v1 = GameVersion::parse("1.10.163.0").unwrap();
    let v2 = GameVersion::parse("1.10.984.0").unwrap();
    let v3 = GameVersion::parse("1.2.72.0").unwrap();

    assert!(v1 < v2);
    assert!(v3 < v1);
    assert!(v1 == v1);
}

#[test]
fn test_semantic_distance() {
    let v1 = GameVersion::parse("1.10.163.0").unwrap();
    let v2 = GameVersion::parse("1.10.500.0").unwrap();
    let v3 = GameVersion::parse("1.10.984.0").unwrap();

    // Patch difference only
    assert_eq!(v1.semantic_distance(&v2), 337);
    assert_eq!(v1.semantic_distance(&v3), 821);

    // Same version = 0 distance
    assert_eq!(v1.semantic_distance(&v1), 0);
}

#[test]
fn test_same_major() {
    let v1 = GameVersion::parse("1.10.163.0").unwrap();
    let v2 = GameVersion::parse("1.10.984.0").unwrap();
    let v3 = GameVersion::parse("2.0.0.0").unwrap();

    assert!(v1.same_major(&v2));
    assert!(!v1.same_major(&v3));
}

#[test]
fn to_compact_string_omits_zero_build_and_preserves_nonzero_build() {
    assert_eq!(
        GameVersion::new(1, 10, 163, 0).to_compact_string(),
        "1.10.163"
    );
    assert_eq!(GameVersion::new(1, 2, 72, 0).to_compact_string(), "1.2.72");
    assert_eq!(
        GameVersion::new(1, 10, 163, 1).to_compact_string(),
        "1.10.163.1"
    );
    assert_eq!(
        GameVersion::new(1, 11, 221, 42).to_compact_string(),
        "1.11.221.42"
    );
}

#[test]
fn parse_from_text_extracts_3_and_4_part_versions_from_headers() {
    assert_eq!(
        GameVersion::parse_from_text("Fallout 4 v1.10.163"),
        Some(GameVersion::new(1, 10, 163, 0))
    );
    assert_eq!(
        GameVersion::parse_from_text("Fallout 4 v1.10.163.0"),
        Some(GameVersion::new(1, 10, 163, 0))
    );
    assert_eq!(
        GameVersion::parse_from_text("Fallout 4 v1.10.163.1"),
        Some(GameVersion::new(1, 10, 163, 1))
    );
    assert_eq!(
        GameVersion::parse_from_text("Fallout 4 VR V1.2.72.5 (Steam)"),
        Some(GameVersion::new(1, 2, 72, 5))
    );
    assert_eq!(
        GameVersion::parse_from_text("1.11.191.0"),
        Some(GameVersion::new(1, 11, 191, 0))
    );
    assert_eq!(
        GameVersion::parse_from_text("Log 2.0 Fallout 4 v1.10.984."),
        Some(GameVersion::new(1, 10, 984, 0))
    );
}

#[test]
fn parse_from_text_rejects_missing_short_five_part_or_all_zero_versions() {
    assert_eq!(GameVersion::parse_from_text(""), None);
    assert_eq!(GameVersion::parse_from_text("Fallout 4"), None);
    assert_eq!(GameVersion::parse_from_text("Fallout 4 v1.10"), None);
    assert_eq!(GameVersion::parse_from_text("Fallout 4 v0.0.0"), None);
    assert_eq!(GameVersion::parse_from_text("0.0.0.0"), None);
    assert_eq!(GameVersion::parse_from_text("1.2.3.4.5"), None);
    assert_eq!(GameVersion::parse_from_text("v99999999999999999.1.2"), None);
}
