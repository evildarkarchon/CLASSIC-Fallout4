//! Structural guard for `classic-shared-core`'s stateless dependency boundary (ADR-0028).
//!
//! `classic-shared-core` owns only the shared Tokio runtime, `GameId`, minimal
//! stateless path primitives, and domain-neutral in-memory YAML helpers. A
//! successful build cannot observe an absent Cargo edge or a retired workspace
//! dependency, so this integration test reads the manifests directly.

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

/// Returns the package names declared in a manifest's `[dependencies]` table
/// (target-specific, dev, and build tables are excluded).
fn normal_dependency_names(manifest: &str) -> Vec<String> {
    section_entries(manifest, "[dependencies]")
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
fn shared_core_declares_only_minimal_stateless_dependencies() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let entries = section_entries(&read_manifest(&manifest_path), "[dependencies]");
    let names: BTreeSet<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();

    // Vacuity guard: prove the real `[dependencies]` table was parsed before
    // asserting absences or strict membership.
    let required: BTreeSet<&str> = ["tokio", "thiserror", "serde", "yaml-rust2"]
        .into_iter()
        .collect();
    for dep in &required {
        assert!(
            names.contains(dep),
            "expected required dependency `{dep}` in classic-shared-core [dependencies]; found {names:?}"
        );
    }

    for retired in [
        "dashmap",
        "rayon",
        "smartstring",
        "lasso",
        "log",
        "tracing",
        "quick_cache",
        "semver",
        "regex",
        "pelite",
    ] {
        assert!(
            !names.contains(retired),
            "classic-shared-core must not depend on retired crate `{retired}` (ADR-0028); found {names:?}"
        );
    }

    let allowed: BTreeSet<&str> = ["tokio", "thiserror", "serde", "yaml-rust2", "dhat"]
        .into_iter()
        .collect();
    let unexpected: Vec<&str> = names.difference(&allowed).copied().collect();
    assert!(
        unexpected.is_empty(),
        "classic-shared-core [dependencies] must stay strictly {{ tokio, thiserror, serde, yaml-rust2 }} plus optional `dhat` (ADR-0028); unexpected: {unexpected:?}"
    );

    if let Some((_, value)) = entries.iter().find(|(name, _)| name == "dhat") {
        assert!(
            value.contains("optional") && value.contains("true"),
            "`dhat` in classic-shared-core [dependencies] must remain optional (ADR-0028); got: {value}"
        );
    }
}

#[test]
fn database_core_has_no_normal_dependency_on_shared_core() {
    let manifest_path = workspace_root()
        .join("business-logic")
        .join("classic-database-core")
        .join("Cargo.toml");
    let names = normal_dependency_names(&read_manifest(&manifest_path));

    // Vacuity guard: prove the real `[dependencies]` table was parsed.
    for required in ["sqlx", "futures"] {
        assert!(
            names.iter().any(|name| name == required),
            "expected `{required}` in classic-database-core [dependencies]; found {names:?}"
        );
    }

    assert!(
        !names.iter().any(|name| name == "classic-shared-core"),
        "classic-database-core must keep classic-shared-core in [dev-dependencies] only (ADR-0028); found {names:?}"
    );
}

#[test]
fn workspace_dependencies_omit_retired_crates() {
    let manifest_path = workspace_root().join("Cargo.toml");
    let names: BTreeSet<String> =
        section_entries(&read_manifest(&manifest_path), "[workspace.dependencies]")
            .into_iter()
            .map(|(name, _)| name)
            .collect();

    // Vacuity guard: prove the real `[workspace.dependencies]` table was parsed.
    for required in ["tokio", "thiserror", "serde", "yaml-rust2"] {
        assert!(
            names.contains(required),
            "expected `{required}` in root [workspace.dependencies]; found {names:?}"
        );
    }

    for retired in ["rayon", "smartstring", "lasso", "quick_cache"] {
        assert!(
            !names.contains(retired),
            "root [workspace.dependencies] must omit retired crate `{retired}` (ADR-0028)"
        );
    }
}
