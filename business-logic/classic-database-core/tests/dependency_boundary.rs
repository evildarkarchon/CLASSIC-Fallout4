//! Structural guard for `classic-database-core`'s slimmed dependency boundary (ADR-0032).
//!
//! `classic-database-core` owns only the strict `FormIdValueLookup` facade and its
//! crate-private run-scoped `SqliteEngine`, relying on `sqlx`, `futures`, `thiserror`,
//! and `log` at runtime while keeping `tokio` and `classic-shared-core` in
//! `[dev-dependencies]` only. A successful build cannot observe an absent Cargo edge
//! or a retired workspace dependency, so this integration test reads the manifests
//! directly.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Returns `(name, raw_value)` entries declared directly inside `section_header`
/// (for example `"[dependencies]"` or `"[workspace.dependencies]"`).
fn section_entries(manifest: &str, section_header: &str) -> Vec<(String, String)> {
    let mut in_section = false;
    let mut entries = Vec::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_section = trimmed == section_header;
            continue;
        }
        if !in_section || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((name, value)) = trimmed.split_once('=') {
            entries.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    entries
}

fn section_dependency_names(manifest: &str, section_header: &str) -> BTreeSet<String> {
    section_entries(manifest, section_header)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn read_manifest(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

#[test]
fn database_core_declares_only_minimal_runtime_dependencies() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = read_manifest(&manifest_path);
    let normal = section_dependency_names(&manifest, "[dependencies]");
    let build = section_dependency_names(&manifest, "[build-dependencies]");
    let dev = section_dependency_names(&manifest, "[dev-dependencies]");

    // Vacuity guard: prove the real `[dependencies]` and `[dev-dependencies]` tables were parsed.
    let required_normal: BTreeSet<&str> = ["sqlx", "futures", "thiserror", "log"]
        .into_iter()
        .collect();
    for dep in &required_normal {
        assert!(
            normal.contains(*dep),
            "expected required dependency `{dep}` in classic-database-core [dependencies]; found {normal:?}"
        );
    }

    for dep in ["classic-shared-core", "tokio"] {
        assert!(
            dev.contains(dep),
            "expected dev dependency `{dep}` in classic-database-core [dev-dependencies]; found {dev:?}"
        );
    }

    for retired in [
        "parking_lot",
        "anyhow",
        "num_cpus",
        "dashmap",
        "tokio",
        "classic-shared-core",
    ] {
        assert!(
            !normal.contains(retired),
            "classic-database-core [dependencies] must not declare `{retired}` (ADR-0032); found {normal:?}"
        );
        assert!(
            !build.contains(retired),
            "classic-database-core [build-dependencies] must not declare `{retired}` (ADR-0032); found {build:?}"
        );
    }

    for retired in ["parking_lot", "anyhow", "num_cpus", "dashmap"] {
        assert!(
            !dev.contains(retired),
            "classic-database-core [dev-dependencies] must not declare retired `{retired}` (ADR-0032); found {dev:?}"
        );
    }

    let unexpected: Vec<&str> = normal
        .iter()
        .map(String::as_str)
        .filter(|dep| !required_normal.contains(dep))
        .collect();
    assert!(
        unexpected.is_empty(),
        "classic-database-core [dependencies] must stay strictly {{ sqlx, futures, thiserror, log }} (ADR-0032); unexpected: {unexpected:?}"
    );
}

#[test]
fn workspace_dependencies_omit_retired_database_core_crates() {
    let manifest_path = workspace_root().join("Cargo.toml");
    let names =
        section_dependency_names(&read_manifest(&manifest_path), "[workspace.dependencies]");

    // Vacuity guard: prove the real `[workspace.dependencies]` table was parsed and
    // retained dependencies used by sibling crates (`num_cpus`, `anyhow`) remain present.
    for required in [
        "sqlx",
        "futures",
        "tokio",
        "thiserror",
        "num_cpus",
        "anyhow",
    ] {
        assert!(
            names.contains(required),
            "expected `{required}` in root [workspace.dependencies]; found {names:?}"
        );
    }

    for retired in ["parking_lot", "dashmap"] {
        assert!(
            !names.contains(retired),
            "root [workspace.dependencies] must omit retired crate `{retired}` (ADR-0032)"
        );
    }
}
