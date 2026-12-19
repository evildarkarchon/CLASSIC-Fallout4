//! Integration tests verifying `classic-scangame-core`'s pure-Rust DDS and
//! BA2 `DX10` texture dimension compliance scanner against checked-in binary
//! fixture files under `tests/fixtures/texture_compliance/`.

use classic_scangame_core::{
    Ba2Inspection, GameSetupCheckKind, GameSetupCheckState, TextureComplianceFinding,
    TextureDimensions, TextureHeaderError, read_ba2_dx10_entries, read_dds_dimensions,
    scan_game_textures,
};
use std::path::PathBuf;

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("texture_compliance")
}

#[test]
fn checked_in_dds_fixtures_cover_valid_invalid_zero_and_corrupt_headers() {
    let tex_dir = fixture_root().join("Data").join("Textures");

    let valid_rect = read_dds_dimensions(&tex_dir.join("valid_1024x512.dds")).unwrap();
    assert_eq!(valid_rect, TextureDimensions::new(1024, 512));
    assert!(valid_rect.is_compliant());

    let valid_square = read_dds_dimensions(&tex_dir.join("valid_1024x1024_dx10.dds")).unwrap();
    assert_eq!(valid_square, TextureDimensions::new(1024, 1024));
    assert!(valid_square.is_compliant());

    let invalid_odd = read_dds_dimensions(&tex_dir.join("invalid_1023x511.dds")).unwrap();
    assert_eq!(invalid_odd, TextureDimensions::new(1023, 511));
    assert!(!invalid_odd.is_compliant());

    let invalid_width = read_dds_dimensions(&tex_dir.join("invalid_1023x512.dds")).unwrap();
    assert_eq!(invalid_width, TextureDimensions::new(1023, 512));
    assert!(!invalid_width.is_compliant());

    let invalid_mod2 = read_dds_dimensions(&tex_dir.join("invalid_1022x512.dds")).unwrap();
    assert_eq!(invalid_mod2, TextureDimensions::new(1022, 512));
    assert!(!invalid_mod2.is_compliant());

    let invalid_zero = read_dds_dimensions(&tex_dir.join("invalid_0x512.dds")).unwrap();
    assert_eq!(invalid_zero, TextureDimensions::new(0, 512));
    assert!(!invalid_zero.is_compliant());

    assert!(matches!(
        read_dds_dimensions(&tex_dir.join("corrupt_header.dds")),
        Err(TextureHeaderError::TruncatedDdsHeader { .. })
    ));
}

#[test]
fn checked_in_ba2_fixtures_cover_dx10_gnrl_and_corrupt_archives() {
    let data_dir = fixture_root().join("Data");

    assert_eq!(
        read_ba2_dx10_entries(&data_dir.join("FixtureMod - Main.ba2")).unwrap(),
        Ba2Inspection::NonTextureArchive { kind: "GNRL" }
    );

    let Ba2Inspection::Dx10Textures { version, entries } =
        read_ba2_dx10_entries(&data_dir.join("FixtureMod - Textures.ba2")).unwrap()
    else {
        panic!("expected DX10 texture archive");
    };
    assert_eq!(version, 7);
    assert_eq!(entries.len(), 6);
    assert_eq!(entries[0].dimensions, TextureDimensions::new(1024, 512));
    assert_eq!(entries[1].dimensions, TextureDimensions::new(1024, 1024));
    assert_eq!(entries[2].dimensions, TextureDimensions::new(1023, 511));
    assert_eq!(entries[3].dimensions, TextureDimensions::new(1023, 512));
    assert_eq!(entries[4].dimensions, TextureDimensions::new(1022, 512));
    assert_eq!(entries[5].dimensions, TextureDimensions::new(0, 512));

    assert!(matches!(
        read_ba2_dx10_entries(&data_dir.join("Corrupt - Textures.ba2")),
        Err(TextureHeaderError::CorruptBa2Archive(_))
    ));
}

#[test]
fn checked_in_fixture_tree_scan_lists_every_non_compliant_texture_and_skips_valid_ones() {
    let report = scan_game_textures(&fixture_root());

    assert_eq!(report.unpacked_scanned, 7);
    assert_eq!(report.ba2_non_texture_skipped, 1);
    assert_eq!(report.ba2_archives_scanned, 2);
    assert_eq!(report.ba2_entries_scanned, 6);
    assert_eq!(report.unpacked_finding_count(), 5);
    assert_eq!(report.ba2_finding_count(), 5);
    assert_eq!(report.findings.len(), 10);

    let check = report.to_game_setup_check();
    assert_eq!(check.kind, GameSetupCheckKind::TextureDimensions);
    assert_eq!(check.state, GameSetupCheckState::Failed);
    assert_eq!(check.details.len(), 10);

    let lines = report
        .findings
        .iter()
        .map(TextureComplianceFinding::format_report_line)
        .collect::<Vec<_>>()
        .join("\n");

    for expected in [
        "Data/Textures/invalid_1023x511.dds (1023x511",
        "Data/Textures/invalid_1023x512.dds (1023x512",
        "Data/Textures/invalid_1022x512.dds (1022x512",
        "Data/Textures/invalid_0x512.dds (0x512",
        "Data/Textures/corrupt_header.dds (corrupt header:",
        "Data/FixtureMod - Textures.ba2 :: textures/fixture/invalid_1023x511.dds (1023x511",
        "Data/FixtureMod - Textures.ba2 :: textures/fixture/invalid_1023x512.dds (1023x512",
        "Data/FixtureMod - Textures.ba2 :: textures/fixture/invalid_1022x512.dds (1022x512",
        "Data/FixtureMod - Textures.ba2 :: textures/fixture/invalid_0x512.dds (0x512",
        "Data/Corrupt - Textures.ba2 (corrupt header:",
    ] {
        assert!(
            lines.contains(expected),
            "expected line containing {expected:?} in:\n{lines}"
        );
    }

    for omitted in [
        "valid_1024x512.dds",
        "valid_1024x1024_dx10.dds",
        "valid_1024x1024.dds",
        "FixtureMod - Main.ba2",
    ] {
        assert!(
            !lines.contains(omitted),
            "compliant or GNRL file {omitted:?} must not be reported:\n{lines}"
        );
    }
}
