//! Structural guard for `classic-update-core`'s dependency boundary (ADR-0024).
//!
//! `classic-update-core` consumes `classic-config-core::YamlInstallError` directly
//! and must not depend on `classic-file-io-core` in either `[dependencies]` or
//! `[dev-dependencies]`.

use std::path::Path;

fn dependency_names_in_section(manifest: &str, section_name: &str) -> Vec<String> {
    let mut in_section = false;
    let mut names = Vec::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = &trimmed[1..trimmed.len() - 1] == section_name;
            continue;
        }
        if !in_section || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((name, _)) = trimmed.split_once('=') {
            names.push(name.trim().to_string());
        }
    }
    names
}

#[test]
fn update_core_has_no_file_io_core_dependency() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("read update-core manifest");

    let normal = dependency_names_in_section(&manifest, "dependencies");
    assert!(
        normal.iter().any(|name| name == "classic-config-core"),
        "expected classic-config-core in {normal:?}"
    );
    assert!(
        !normal.iter().any(|name| name == "classic-file-io-core"),
        "classic-update-core must not depend on classic-file-io-core in [dependencies] (ADR-0024); got {normal:?}"
    );

    let dev = dependency_names_in_section(&manifest, "dev-dependencies");
    assert!(
        dev.iter().any(|name| name == "sha2"),
        "expected sha2 in {dev:?}"
    );
    assert!(
        !dev.iter().any(|name| name == "classic-file-io-core"),
        "classic-update-core must not depend on classic-file-io-core in [dev-dependencies] (ADR-0024); got {dev:?}"
    );
}
