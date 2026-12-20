//! Structural guard for `classic-resource-core`'s dependency boundary (#250, ADR-0024, ADR-0026).
//!
//! Game-target backups live here with their own `BackupError` and carry zero
//! internal workspace crate dependencies and zero dead third-party crates
//! (`walkdir`, `regex`, `serde`). A successful call cannot observe a missing
//! Cargo edge, so this reads the manifests directly.

use std::path::Path;

/// Returns the package names declared in a manifest's normal `[dependencies]`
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

/// Reads a sibling business-logic crate's manifest by directory name.
fn read_manifest(crate_dir: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(crate_dir)
        .join("Cargo.toml");
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

#[test]
fn resource_core_owns_backup_policy_with_minimal_dependencies() {
    let names = normal_dependency_names(&read_manifest("classic-resource-core"));

    // Sanity check that the parser saw the real table, so an empty parse
    // cannot make the absence assertions pass vacuously.
    for required in ["tokio", "chrono", "thiserror"] {
        assert!(
            names.iter().any(|name| name == required),
            "expected {required} in {names:?}"
        );
    }

    for forbidden in [
        "classic-shared-core",
        "classic-file-io-core",
        "classic-durable-publication",
        "walkdir",
        "regex",
        "serde",
    ] {
        assert!(
            !names.iter().any(|name| name == forbidden),
            "classic-resource-core must not depend on {forbidden} (ADR-0024 / ADR-0026); got {names:?}"
        );
    }
}

#[test]
fn file_io_core_does_not_depend_on_resource_core() {
    let names = normal_dependency_names(&read_manifest("classic-file-io-core"));

    assert!(
        names.iter().any(|name| name == "tokio"),
        "expected tokio in {names:?}"
    );
    assert!(
        !names.iter().any(|name| name == "classic-resource-core"),
        "classic-file-io-core must not depend on classic-resource-core; the backup policy is owned by resource"
    );
}
