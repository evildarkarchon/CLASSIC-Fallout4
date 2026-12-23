use super::*;
use crate::test_support::{
    SyntheticBa2Entry, build_ba2_dx10, build_ba2_non_texture, build_dds_header,
};
use std::io::Cursor;
use tempfile::TempDir;

#[test]
fn texture_dimensions_compliance_enforces_non_zero_multiple_of_four_without_requiring_square() {
    assert!(TextureDimensions::new(1024, 512).is_compliant());
    assert!(TextureDimensions::new(1024, 1024).is_compliant());
    assert!(TextureDimensions::new(4, 8).is_compliant());

    assert!(!TextureDimensions::new(1023, 511).is_compliant());
    assert!(!TextureDimensions::new(1023, 512).is_compliant());
    assert!(!TextureDimensions::new(1022, 512).is_compliant());
    assert!(!TextureDimensions::new(512, 1022).is_compliant());
    assert!(!TextureDimensions::new(0, 512).is_compliant());
    assert!(!TextureDimensions::new(512, 0).is_compliant());
    assert!(!TextureDimensions::new(0, 0).is_compliant());
}

#[test]
fn read_dds_dimensions_parses_standard_and_dx10_headers_including_width_height_order() {
    let rect = build_dds_header(1024, 512, false);
    assert_eq!(
        read_dds_dimensions_from_bytes(&rect).unwrap(),
        TextureDimensions::new(1024, 512)
    );

    let square_dx10 = build_dds_header(1024, 1024, true);
    assert_eq!(
        read_dds_dimensions_from_bytes(&square_dx10).unwrap(),
        TextureDimensions::new(1024, 1024)
    );

    let odd = build_dds_header(1023, 511, false);
    assert_eq!(
        read_dds_dimensions_from_bytes(&odd).unwrap(),
        TextureDimensions::new(1023, 511)
    );

    let mod2_not_4 = build_dds_header(1022, 512, false);
    assert_eq!(
        read_dds_dimensions_from_bytes(&mod2_not_4).unwrap(),
        TextureDimensions::new(1022, 512)
    );

    let zero = build_dds_header(0, 512, false);
    assert_eq!(
        read_dds_dimensions_from_bytes(&zero).unwrap(),
        TextureDimensions::new(0, 512)
    );
}

#[test]
fn read_dds_dimensions_rejects_corrupt_and_truncated_headers() {
    assert!(matches!(
        read_dds_dimensions_from_bytes(&[]),
        Err(TextureHeaderError::TruncatedDdsHeader {
            actual: 0,
            expected: 128
        })
    ));

    let mut bad_magic = build_dds_header(1024, 512, false);
    bad_magic[0..4].copy_from_slice(b"PNG ");
    assert!(matches!(
        read_dds_dimensions_from_bytes(&bad_magic),
        Err(TextureHeaderError::InvalidDdsMagic)
    ));

    let mut bad_size = build_dds_header(1024, 512, false);
    bad_size[4..8].copy_from_slice(&120u32.to_le_bytes());
    assert!(matches!(
        read_dds_dimensions_from_bytes(&bad_size),
        Err(TextureHeaderError::InvalidDdsHeaderSize { actual: 120 })
    ));

    let mut bad_pf_size = build_dds_header(1024, 512, false);
    bad_pf_size[76..80].copy_from_slice(&16u32.to_le_bytes());
    assert!(matches!(
        read_dds_dimensions_from_bytes(&bad_pf_size),
        Err(TextureHeaderError::InvalidDdsPixelFormatSize { actual: 16 })
    ));

    // DX10 FourCC requires the 20-byte DDS_HEADER_DXT10 extension (148 bytes total).
    let truncated_dx10 = &build_dds_header(1024, 512, true)[..128];
    assert!(matches!(
        read_dds_dimensions_from_bytes(truncated_dx10),
        Err(TextureHeaderError::TruncatedDdsHeader {
            actual: 128,
            expected: 148
        })
    ));
}

#[test]
fn read_dds_dimensions_reads_from_disk_with_trailing_payload_bytes() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("sample.dds");
    let mut file_bytes = build_dds_header(1024, 512, false);
    file_bytes.extend_from_slice(&[0xAA; 4096]);
    std::fs::write(&path, file_bytes).unwrap();

    assert_eq!(
        read_dds_dimensions(&path).unwrap(),
        TextureDimensions::new(1024, 512)
    );
}

#[test]
fn read_ba2_dx10_entries_parses_all_supported_versions_and_multi_chunk_entries() {
    let specs = [
        SyntheticBa2Entry {
            name: r"textures\armor\valid_rect.dds",
            width: 1024,
            height: 512,
            chunk_count: 3,
        },
        SyntheticBa2Entry {
            name: r"textures\armor\valid_square.dds",
            width: 1024,
            height: 1024,
            chunk_count: 1,
        },
        SyntheticBa2Entry {
            name: r"textures\weapons\bad_both.dds",
            width: 1023,
            height: 511,
            chunk_count: 2,
        },
        SyntheticBa2Entry {
            name: r"textures\weapons\bad_width.dds",
            width: 1023,
            height: 512,
            chunk_count: 1,
        },
        SyntheticBa2Entry {
            name: r"textures\props\bad_mod2.dds",
            width: 1022,
            height: 512,
            chunk_count: 0,
        },
        SyntheticBa2Entry {
            name: r"textures\props\zero_height.dds",
            width: 512,
            height: 0,
            chunk_count: 1,
        },
    ];

    for version in [1u32, 2, 3, 7, 8] {
        let bytes = build_ba2_dx10(version, &specs, true);
        let mut cursor = Cursor::new(bytes);
        let inspection = read_ba2_dx10_entries_from_reader(&mut cursor)
            .unwrap_or_else(|err| panic!("version {version} should parse: {err}"));
        assert_eq!(
            inspection,
            Ba2Inspection::Dx10Textures {
                version,
                entries: vec![
                    Ba2TextureEntry {
                        name: "textures/armor/valid_rect.dds".to_string(),
                        dimensions: TextureDimensions::new(1024, 512),
                    },
                    Ba2TextureEntry {
                        name: "textures/armor/valid_square.dds".to_string(),
                        dimensions: TextureDimensions::new(1024, 1024),
                    },
                    Ba2TextureEntry {
                        name: "textures/weapons/bad_both.dds".to_string(),
                        dimensions: TextureDimensions::new(1023, 511),
                    },
                    Ba2TextureEntry {
                        name: "textures/weapons/bad_width.dds".to_string(),
                        dimensions: TextureDimensions::new(1023, 512),
                    },
                    Ba2TextureEntry {
                        name: "textures/props/bad_mod2.dds".to_string(),
                        dimensions: TextureDimensions::new(1022, 512),
                    },
                    Ba2TextureEntry {
                        name: "textures/props/zero_height.dds".to_string(),
                        dimensions: TextureDimensions::new(512, 0),
                    },
                ],
            }
        );
    }
}

#[test]
fn read_ba2_dx10_entries_skips_non_texture_archives_and_supports_stringless_or_empty_dx10() {
    let gnrl = build_ba2_non_texture(1, b"GNRL");
    assert_eq!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(gnrl)).unwrap(),
        Ba2Inspection::NonTextureArchive { kind: "GNRL" }
    );

    let gnmf = build_ba2_non_texture(8, b"GNMF");
    assert_eq!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(gnmf)).unwrap(),
        Ba2Inspection::NonTextureArchive { kind: "GNMF" }
    );

    let empty = build_ba2_dx10(7, &[], true);
    assert_eq!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(empty)).unwrap(),
        Ba2Inspection::Dx10Textures {
            version: 7,
            entries: Vec::new(),
        }
    );

    let stringless = build_ba2_dx10(
        1,
        &[SyntheticBa2Entry {
            name: "ignored",
            width: 1022,
            height: 512,
            chunk_count: 1,
        }],
        false,
    );
    let Ba2Inspection::Dx10Textures { entries, .. } =
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(stringless)).unwrap()
    else {
        panic!("expected DX10 archive");
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].dimensions, TextureDimensions::new(1022, 512));
    assert!(entries[0].name.contains("#0"));
}

#[test]
fn read_ba2_dx10_entries_rejects_corrupt_and_truncated_archives() {
    // Too short for base header
    assert!(matches!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(b"BTDX".to_vec())),
        Err(TextureHeaderError::CorruptBa2Archive(_))
    ));

    // Wrong magic
    let mut bad_magic = build_ba2_dx10(1, &[], false);
    bad_magic[0..4].copy_from_slice(b"BSA\0");
    assert!(matches!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(bad_magic)),
        Err(TextureHeaderError::InvalidBa2Magic)
    ));

    // Unsupported version
    let mut bad_version = build_ba2_dx10(1, &[], false);
    bad_version[4..8].copy_from_slice(&99u32.to_le_bytes());
    assert!(matches!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(bad_version)),
        Err(TextureHeaderError::UnsupportedBa2Version { version: 99 })
    ));

    // Invalid archive type
    let mut bad_type = build_ba2_dx10(1, &[], false);
    bad_type[8..12].copy_from_slice(b"XXXX");
    assert!(matches!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(bad_type)),
        Err(TextureHeaderError::InvalidBa2ArchiveType {
            kind: [b'X', b'X', b'X', b'X'],
        })
    ));

    // Absurd file_count exceeding file bounds (must error without OOM)
    let mut absurd_count = build_ba2_dx10(1, &[], false);
    absurd_count[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(absurd_count)),
        Err(TextureHeaderError::CorruptBa2Archive(_))
    ));

    // Invalid chunk_hdr_len
    let mut bad_chunk_hdr_len = build_ba2_dx10(
        1,
        &[SyntheticBa2Entry {
            name: "textures/a.dds",
            width: 512,
            height: 512,
            chunk_count: 1,
        }],
        true,
    );
    bad_chunk_hdr_len[24 + 14..24 + 16].copy_from_slice(&16u16.to_le_bytes());
    assert!(matches!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(bad_chunk_hdr_len)),
        Err(TextureHeaderError::CorruptBa2Archive(_))
    ));

    // Bad chunk sentinel (not 0xBAAD_F00D)
    let mut bad_sentinel = build_ba2_dx10(
        1,
        &[SyntheticBa2Entry {
            name: "textures/a.dds",
            width: 512,
            height: 512,
            chunk_count: 1,
        }],
        true,
    );
    let sentinel_offset = 24 + 24 + 20;
    bad_sentinel[sentinel_offset..sentinel_offset + 4]
        .copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    assert!(matches!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(bad_sentinel)),
        Err(TextureHeaderError::CorruptBa2Archive(_))
    ));

    // Truncated string table
    let mut truncated_strings = build_ba2_dx10(
        1,
        &[SyntheticBa2Entry {
            name: "textures/long_entry_name.dds",
            width: 512,
            height: 512,
            chunk_count: 1,
        }],
        true,
    );
    truncated_strings.truncate(truncated_strings.len() - 5);
    assert!(matches!(
        read_ba2_dx10_entries_from_reader(&mut Cursor::new(truncated_strings)),
        Err(TextureHeaderError::CorruptBa2Archive(_))
    ));
}

#[test]
fn scan_game_textures_reports_all_non_compliant_unpacked_dds_and_ba2_dx10_entries() {
    let dir = TempDir::new().unwrap();
    let game_root = dir.path();
    let data_dir = game_root.join("Data");
    let textures_armor = data_dir.join("Textures").join("armor");
    let textures_weapons = data_dir.join("Textures").join("weapons");
    std::fs::create_dir_all(&textures_armor).unwrap();
    std::fs::create_dir_all(&textures_weapons).unwrap();

    // Compliant unpacked textures (must NOT be flagged).
    std::fs::write(
        textures_armor.join("valid_rect.dds"),
        build_dds_header(1024, 512, false),
    )
    .unwrap();
    std::fs::write(
        textures_armor.join("valid_square.DDS"),
        build_dds_header(1024, 1024, true),
    )
    .unwrap();
    // Non-DDS file under Textures must be ignored.
    std::fs::write(textures_armor.join("notes.txt"), b"ignore me").unwrap();

    // Non-compliant + zero + corrupt unpacked textures (ALL must be flagged).
    std::fs::write(
        textures_armor.join("bad_both.dds"),
        build_dds_header(1023, 511, false),
    )
    .unwrap();
    std::fs::write(
        textures_weapons.join("bad_width.dds"),
        build_dds_header(1023, 512, false),
    )
    .unwrap();
    std::fs::write(
        textures_weapons.join("bad_mod2.dds"),
        build_dds_header(1022, 512, false),
    )
    .unwrap();
    std::fs::write(
        textures_weapons.join("zero_dim.dds"),
        build_dds_header(0, 512, false),
    )
    .unwrap();
    std::fs::write(textures_weapons.join("corrupt.dds"), b"not a dds").unwrap();

    // Non-texture GNRL BA2 archive must be skipped without error.
    std::fs::write(
        data_dir.join("TestMod - Main.ba2"),
        build_ba2_non_texture(1, b"GNRL"),
    )
    .unwrap();

    // Next-Gen (v7) DX10 BA2 with valid, non-compliant, mod2, and zero entries.
    let dx10_ba2 = build_ba2_dx10(
        7,
        &[
            SyntheticBa2Entry {
                name: r"textures\mod\ok_rect.dds",
                width: 1024,
                height: 512,
                chunk_count: 2,
            },
            SyntheticBa2Entry {
                name: r"textures\mod\ok_square.dds",
                width: 1024,
                height: 1024,
                chunk_count: 1,
            },
            SyntheticBa2Entry {
                name: r"textures\mod\bad_both.dds",
                width: 1023,
                height: 511,
                chunk_count: 1,
            },
            SyntheticBa2Entry {
                name: r"textures\mod\bad_width.dds",
                width: 1023,
                height: 512,
                chunk_count: 1,
            },
            SyntheticBa2Entry {
                name: r"textures\mod\bad_mod2.dds",
                width: 1022,
                height: 512,
                chunk_count: 1,
            },
            SyntheticBa2Entry {
                name: r"textures\mod\zero_width.dds",
                width: 0,
                height: 512,
                chunk_count: 1,
            },
        ],
        true,
    );
    std::fs::write(data_dir.join("TestMod - Textures.ba2"), dx10_ba2).unwrap();

    // Corrupt BA2 archive under Data must be reported as a finding rather than crashing the scan.
    std::fs::write(data_dir.join("Broken - Textures.ba2"), b"corrupt ba2 bytes").unwrap();

    let report = scan_game_textures(game_root);

    assert_eq!(report.unpacked_scanned, 7);
    assert_eq!(report.ba2_non_texture_skipped, 1);
    assert_eq!(report.ba2_archives_scanned, 2);
    assert_eq!(report.ba2_entries_scanned, 6);
    assert!(report.has_findings());
    assert_eq!(report.unpacked_finding_count(), 5);
    assert_eq!(report.ba2_finding_count(), 5);
    assert_eq!(report.findings.len(), 10);

    let formatted: Vec<String> = report
        .findings
        .iter()
        .map(TextureComplianceFinding::format_report_line)
        .collect();
    let joined = formatted.join("\n");

    // Compliant textures must NOT appear.
    assert!(
        !joined.contains("valid_rect.dds"),
        "unexpected valid texture in:\n{joined}"
    );
    assert!(
        !joined.contains("valid_square.DDS"),
        "unexpected valid texture in:\n{joined}"
    );
    assert!(
        !joined.contains("ok_rect.dds"),
        "unexpected valid BA2 entry in:\n{joined}"
    );
    assert!(
        !joined.contains("ok_square.dds"),
        "unexpected valid BA2 entry in:\n{joined}"
    );
    assert!(
        !joined.contains("TestMod - Main.ba2"),
        "GNRL archive should be skipped:\n{joined}"
    );

    // Every non-compliant unpacked texture and BA2 entry must appear with path and WxH.
    assert!(joined.contains("Data/Textures/armor/bad_both.dds") && joined.contains("1023x511"));
    assert!(joined.contains("Data/Textures/weapons/bad_width.dds") && joined.contains("1023x512"));
    assert!(joined.contains("Data/Textures/weapons/bad_mod2.dds") && joined.contains("1022x512"));
    assert!(joined.contains("Data/Textures/weapons/zero_dim.dds") && joined.contains("0x512"));
    assert!(joined.contains("Data/Textures/weapons/corrupt.dds"));
    assert!(
        joined.contains("Data/TestMod - Textures.ba2")
            && joined.contains("textures/mod/bad_both.dds")
    );
    assert!(joined.contains("textures/mod/bad_width.dds"));
    assert!(joined.contains("textures/mod/bad_mod2.dds"));
    assert!(joined.contains("textures/mod/zero_width.dds"));
    assert!(joined.contains("Data/Broken - Textures.ba2"));
}

#[test]
fn scan_game_textures_succeeds_cleanly_for_compliant_or_empty_installations() {
    let empty_dir = TempDir::new().unwrap();
    let empty_report = scan_game_textures(empty_dir.path());
    assert!(!empty_report.has_findings());
    assert_eq!(empty_report.unpacked_scanned, 0);
    assert_eq!(empty_report.ba2_archives_scanned, 0);

    let clean_dir = TempDir::new().unwrap();
    let textures = clean_dir.path().join("Data").join("Textures");
    std::fs::create_dir_all(&textures).unwrap();
    std::fs::write(textures.join("ok.dds"), build_dds_header(1024, 512, false)).unwrap();
    std::fs::write(
        clean_dir.path().join("Data").join("Clean - Textures.ba2"),
        build_ba2_dx10(
            8,
            &[SyntheticBa2Entry {
                name: r"textures\clean.dds",
                width: 1024,
                height: 1024,
                chunk_count: 1,
            }],
            true,
        ),
    )
    .unwrap();

    let clean_report = scan_game_textures(clean_dir.path());
    assert!(!clean_report.has_findings());
    assert_eq!(clean_report.unpacked_scanned, 1);
    assert_eq!(clean_report.ba2_archives_scanned, 1);
    assert_eq!(clean_report.ba2_entries_scanned, 1);
}

#[test]
fn scan_game_textures_reports_read_error_when_game_root_is_unreadable_or_missing() {
    let dir = TempDir::new().unwrap();
    let missing_root = dir.path().join("does-not-exist");

    let report = scan_game_textures(&missing_root);
    assert!(report.has_findings());
    assert!(matches!(
        report.findings.first(),
        Some(TextureComplianceFinding {
            source: TextureSource::Directory { .. },
            kind: TextureComplianceIssueKind::ReadError { .. },
        })
    ));

    let check = report.to_game_setup_check();
    assert_eq!(check.state, GameSetupCheckState::Failed);
    assert!(
        check
            .details
            .iter()
            .any(|line| line.contains("Directory:") && line.contains("read error:"))
    );
}

#[test]
fn scan_game_textures_follows_symlinked_dds_files_when_supported() {
    let dir = TempDir::new().unwrap();
    let target_dir = dir.path().join("mod_staging");
    let game_root = dir.path().join("Game");
    let textures_dir = game_root.join("Data").join("Textures").join("linked");
    std::fs::create_dir_all(&target_dir).unwrap();
    std::fs::create_dir_all(&textures_dir).unwrap();

    let real_dds = target_dir.join("deployed_bad.dds");
    std::fs::write(&real_dds, build_dds_header(1022, 512, false)).unwrap();

    let link_path = textures_dir.join("deployed_bad.dds");
    #[cfg(unix)]
    let link_result = std::os::unix::fs::symlink(&real_dds, &link_path);
    #[cfg(windows)]
    let link_result = std::os::windows::fs::symlink_file(&real_dds, &link_path);

    if let Err(err) = link_result {
        // Windows hosts without Developer Mode or symlink privilege return error 1314.
        if err.kind() == std::io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(1314) {
            return;
        }
        panic!("unexpected symlink creation failure: {err}");
    }

    let report = scan_game_textures(&game_root);
    assert_eq!(report.unpacked_scanned, 1);
    assert_eq!(report.findings.len(), 1);
    assert!(
        report.findings[0]
            .format_report_line()
            .contains("Data/Textures/linked/deployed_bad.dds (1022x512")
    );
}

fn checked_in_fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("texture_compliance")
}

#[test]
fn checked_in_dds_fixtures_cover_valid_invalid_zero_and_corrupt_headers() {
    let tex_dir = checked_in_fixture_root().join("Data").join("Textures");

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
    let data_dir = checked_in_fixture_root().join("Data");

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
    let report = scan_game_textures(&checked_in_fixture_root());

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
