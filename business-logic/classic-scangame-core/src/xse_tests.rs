use super::*;

#[test]
fn test_xse_type_as_str_and_from_str() {
    assert_eq!(XseType::F4se.as_str(), "F4SE");
    assert_eq!(XseType::Skse64.as_str(), "SKSE64");
    assert_eq!(XseType::Sfse.as_str(), "SFSE");

    assert_eq!("f4se".parse::<XseType>().unwrap(), XseType::F4se);
    assert_eq!("F4SE".parse::<XseType>().unwrap(), XseType::F4se);
    assert_eq!("skse64".parse::<XseType>().unwrap(), XseType::Skse64);
    assert!("unknown".parse::<XseType>().is_err());
}

#[test]
fn test_xse_type_from_game_id_loader_and_dll_prefix() {
    assert_eq!(XseType::from_game_id(GameId::Fallout4), XseType::F4se);
    assert_eq!(XseType::from_game_id(GameId::Fallout4VR), XseType::F4seVr);
    assert_eq!(XseType::from_game_id(GameId::Skyrim), XseType::Skse64);
    assert_eq!(XseType::from_game_id(GameId::Starfield), XseType::Sfse);

    assert_eq!(XseType::F4se.loader_name(), "f4se_loader.exe");
    assert_eq!(XseType::Skse64.loader_name(), "skse64_loader.exe");
    assert_eq!(XseType::Sfse.loader_name(), "sfse_loader.exe");

    assert_eq!(XseType::F4se.dll_prefix(), "f4se_");
    assert_eq!(XseType::Skse64.dll_prefix(), "skse64_");
    assert_eq!(XseType::Sfse.dll_prefix(), "sfse_");
}

#[test]
fn xse_folder_name_maps_f4sevr_to_the_shared_f4se_folder() {
    assert_eq!(xse_folder_name("F4SEVR"), "F4SE");
    assert_eq!(xse_folder_name(" F4SEVR "), "F4SE");
    assert_eq!(xse_folder_name("F4SE"), "F4SE");
    assert_eq!(xse_folder_name("SKSE64"), "SKSE64");
    assert_eq!(xse_folder_name(" SFSE "), "SFSE");
    assert_eq!(xse_folder_name(""), "");
}

#[test]
fn xse_file_version_drops_the_placeholder_leading_component() {
    assert_eq!(
        xse_version_from_file_version((0, 0, 6, 23)),
        Version::new(0, 6, 23)
    );
    assert_eq!(
        xse_version_from_file_version((0, 2, 2, 6)),
        Version::new(2, 2, 6)
    );
}

#[test]
fn detect_xse_version_reads_the_loader_version_resource() {
    use classic_shared_core::version::pe_version::test_support::versioned_pe_bytes;

    let root = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        root.path().join("f4se_loader.exe"),
        versioned_pe_bytes((0, 0, 6, 23)),
    )
    .expect("write loader");
    std::fs::write(root.path().join("f4se_1_10_163.dll"), b"").expect("write dll");

    let version = detect_xse_version(&root.path().join("f4se_loader.exe"), XseType::F4se)
        .expect("version resource is readable");
    assert_eq!(version, Version::new(0, 6, 23));

    let info = get_xse_info(root.path(), XseType::F4se);
    assert!(info.installed);
    assert_eq!(info.version, Some(Version::new(0, 6, 23)));
}

#[test]
fn runtime_dll_name_and_version_detection() {
    use classic_shared_core::version::pe_version::test_support::versioned_pe_bytes;

    assert_eq!(
        XseType::F4se.runtime_dll_name(1, 10, 163),
        "f4se_1_10_163.dll"
    );
    assert_eq!(
        XseType::Skse64.runtime_dll_name(1, 6, 1170),
        "skse64_1_6_1170.dll"
    );

    let root = tempfile::tempdir().expect("tempdir");
    let dll = root.path().join(XseType::F4se.runtime_dll_name(1, 11, 240));
    std::fs::write(&dll, versioned_pe_bytes((0, 0, 7, 9))).expect("write dll");

    assert_eq!(
        detect_xse_runtime_dll_version(&dll, XseType::F4se).expect("readable"),
        Version::new(0, 7, 9)
    );

    let missing = root.path().join(XseType::F4se.runtime_dll_name(1, 11, 221));
    assert!(matches!(
        detect_xse_runtime_dll_version(&missing, XseType::F4se),
        Err(XseError::NotFound(_))
    ));
}

#[test]
fn detect_xse_version_ignores_runtime_dll_filenames_and_reports_missing_loader() {
    let root = tempfile::tempdir().expect("tempdir");
    assert!(matches!(
        detect_xse_version(&root.path().join("f4se_loader.exe"), XseType::F4se),
        Err(XseError::NotFound(_))
    ));

    std::fs::write(root.path().join("f4se_loader.exe"), b"").expect("write loader");
    std::fs::write(root.path().join("f4se_1_10_163.dll"), b"").expect("write dll");

    let result = detect_xse_version(&root.path().join("f4se_loader.exe"), XseType::F4se);
    assert!(matches!(result, Err(XseError::VersionDetectionFailed(_))));

    let info = get_xse_info(root.path(), XseType::F4se);
    assert!(info.installed);
    assert_eq!(info.version, None);
}
