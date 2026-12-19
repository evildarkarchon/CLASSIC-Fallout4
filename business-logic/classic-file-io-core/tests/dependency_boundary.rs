//! Structural guard for `classic-file-io-core`'s minimal dependency boundary (ADR-0024).
//!
//! `classic-file-io-core` is a lean, zero-internal-dependency leaf crate owning
//! stateless text I/O, encoding detection, and SHA-256 hashing. Higher-level
//! policies and caches belong elsewhere, so retired internal and third-party
//! dependencies must not creep back in.

use std::path::Path;

/// Returns the dependency names declared in a manifest's normal `[dependencies]`
/// table (target-specific and dev tables are excluded).
fn normal_dependency_names(manifest: &str) -> Vec<String> {
    let mut in_dependencies = false;
    let mut names = Vec::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_dependencies = trimmed == "[dependencies]";
            continue;
        }
        if !in_dependencies || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((name, _)) = trimmed.split_once('=') {
            names.push(name.trim().to_string());
        }
    }
    names
}

fn read_sibling_manifest(crate_dir: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(crate_dir)
        .join("Cargo.toml");
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

#[test]
fn file_io_core_has_no_internal_workspace_dependencies() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("read file I/O manifest");
    let names = normal_dependency_names(&manifest);

    // Sanity check that the parser saw the real table.
    assert!(
        names.iter().any(|name| name == "tokio"),
        "expected tokio in {names:?}"
    );

    let internal: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with("classic-"))
        .collect();
    assert!(
        internal.is_empty(),
        "classic-file-io-core must remain a zero-internal-dependency leaf crate; found {internal:?}"
    );
}

#[test]
fn file_io_core_excludes_retired_cache_traversal_and_batch_dependencies() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("read file I/O manifest");
    let names = normal_dependency_names(&manifest);

    assert!(
        names.iter().any(|name| name == "encoding_rs"),
        "expected encoding_rs in {names:?}"
    );

    for forbidden in [
        "dashmap",
        "quick_cache",
        "walkdir",
        "futures",
        "regex",
        "parking_lot",
        "anyhow",
        "log",
        "tracing",
    ] {
        assert!(
            !names.iter().any(|name| name == forbidden),
            "classic-file-io-core must not depend on retired crate `{forbidden}` (ADR-0024); got {names:?}"
        );
    }
}

#[test]
fn config_update_and_resource_crates_do_not_depend_on_file_io_core() {
    for crate_dir in [
        "classic-config-core",
        "classic-update-core",
        "classic-resource-core",
    ] {
        let names = normal_dependency_names(&read_sibling_manifest(crate_dir));
        assert!(
            !names.is_empty(),
            "expected non-empty [dependencies] in {crate_dir}"
        );
        assert!(
            !names.iter().any(|name| name == "classic-file-io-core"),
            "{crate_dir} must not depend on classic-file-io-core (ADR-0024); got {names:?}"
        );
    }
}
