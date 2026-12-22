//! Structural guards for `classic-config-core`'s dependency boundaries (#414, ADR-0030).
//!
//! - Missing Local Ignore creation and reset locking moved behind `classic-durable-publication`
//!   (ADR-0019), so `classic-config-core` must not carry parallel file-staging dependencies
//!   (`atomicwrites` or non-dev `tempfile`) in `[dependencies]`.
//! - YAML Data loading and Crashgen Expectation parsing are synchronous and `&Yaml`-native
//!   (ADR-0030), so `classic-config-core` must have zero dependency on `tokio`, `anyhow`, or
//!   `serde_json` in any dependency table.
//!
//! A successful call cannot observe a missing Cargo edge, so these tests read the manifest
//! directly.

use std::path::Path;

/// Returns package names declared in dependency tables matching `table_kind` (for example,
/// `"dependencies"`, `"dev-dependencies"`, or `"build-dependencies"`), including target-specific
/// and dotted subtables.
fn dependency_names_in_table(manifest: &str, table_kind: &str) -> Vec<String> {
    let dotted_prefix = format!("{table_kind}.");
    let target_suffix = format!(".{table_kind}");
    let target_dotted = format!(".{table_kind}.");
    let mut in_table = false;
    let mut names = Vec::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = &trimmed[1..trimmed.len() - 1];
            if let Some(subtable) = section.strip_prefix(&dotted_prefix) {
                if let Some(name) = subtable.split('.').next()
                    && !name.is_empty()
                {
                    names.push(name.trim().to_string());
                }
                in_table = false;
            } else if section.starts_with("target.")
                && let Some((_, tail)) = section.rsplit_once(&target_dotted)
            {
                if let Some(name) = tail.split('.').next()
                    && !name.is_empty()
                {
                    names.push(name.trim().to_string());
                }
                in_table = false;
            } else {
                in_table = section == table_kind
                    || (section.starts_with("target.") && section.ends_with(&target_suffix));
            }
            continue;
        }
        if !in_table || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((name, _)) = trimmed.split_once('=') {
            names.push(name.trim().to_string());
        }
    }
    names
}

/// Returns the package names declared in normal `[dependencies]` tables.
fn normal_dependency_names(manifest: &str) -> Vec<String> {
    dependency_names_in_table(manifest, "dependencies")
}

#[test]
fn config_core_has_no_atomicwrites_or_non_dev_tempfile_dependency() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("read config-core manifest");
    let names = normal_dependency_names(&manifest);

    // Sanity check that the parser saw the real table, so an empty parse
    // cannot make the absence assertions pass vacuously.
    assert!(
        names
            .iter()
            .any(|name| name == "classic-durable-publication"),
        "expected classic-durable-publication in {names:?}"
    );
    assert!(
        !names.iter().any(|name| name == "atomicwrites"),
        "classic-config-core must not depend on atomicwrites; file publication is owned by classic-durable-publication"
    );
    assert!(
        !names.iter().any(|name| name == "tempfile"),
        "classic-config-core must keep tempfile in [dev-dependencies] only; staging is owned by classic-durable-publication"
    );
    assert!(
        !names.iter().any(|name| name == "classic-file-io-core"),
        "classic-config-core must not depend on classic-file-io-core (ADR-0024); atomic_install uses YamlInstallError"
    );
}

#[test]
fn config_core_has_no_tokio_anyhow_or_serde_json_dependency() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("read config-core manifest");
    let normal = normal_dependency_names(&manifest);
    let dev = dependency_names_in_table(&manifest, "dev-dependencies");
    let build = dependency_names_in_table(&manifest, "build-dependencies");

    assert!(
        normal.iter().any(|name| name == "yaml-rust2"),
        "expected yaml-rust2 in normal dependencies: {normal:?}"
    );
    assert!(
        dev.iter().any(|name| name == "tempfile"),
        "expected tempfile in dev-dependencies: {dev:?}"
    );

    for forbidden in ["tokio", "anyhow", "serde_json"] {
        assert!(
            !normal.iter().any(|name| name == forbidden),
            "classic-config-core must not declare `{forbidden}` in [dependencies] (ADR-0030)"
        );
        assert!(
            !dev.iter().any(|name| name == forbidden),
            "classic-config-core must not declare `{forbidden}` in [dev-dependencies] (ADR-0030)"
        );
        assert!(
            !build.iter().any(|name| name == forbidden),
            "classic-config-core must not declare `{forbidden}` in [build-dependencies] (ADR-0030)"
        );
    }
}
