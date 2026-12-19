//! Structural guard for `classic-config-core`'s Durable Publication dependency boundary (#414).
//!
//! Missing Local Ignore creation and reset locking moved behind `classic-durable-publication`
//! (ADR-0019), so `classic-config-core` must not carry parallel file-staging dependencies
//! (`atomicwrites` or non-dev `tempfile`) in `[dependencies]`. A successful call cannot observe a
//! missing Cargo edge, so this reads the manifest directly.

use std::path::Path;

/// Returns the package names declared in normal `[dependencies]` tables (including target-specific
/// normal dependencies and dotted `[dependencies.<name>]` tables, while excluding
/// `[dev-dependencies]` and `[build-dependencies]`).
fn normal_dependency_names(manifest: &str) -> Vec<String> {
    let mut in_dependencies = false;
    let mut names = Vec::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = &trimmed[1..trimmed.len() - 1];
            if let Some(subtable) = section.strip_prefix("dependencies.") {
                if let Some(name) = subtable.split('.').next()
                    && !name.is_empty()
                {
                    names.push(name.trim().to_string());
                }
                in_dependencies = false;
            } else if section.starts_with("target.")
                && let Some((_, tail)) = section.rsplit_once(".dependencies.")
            {
                if let Some(name) = tail.split('.').next()
                    && !name.is_empty()
                {
                    names.push(name.trim().to_string());
                }
                in_dependencies = false;
            } else {
                in_dependencies = section == "dependencies"
                    || (section.starts_with("target.") && section.ends_with(".dependencies"));
            }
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
