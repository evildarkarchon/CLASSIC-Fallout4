//! Structural guards for `classic-scanlog-core`'s dependency boundaries (ADR-0009, ADR-0031).
//!
//! - `serde` and `serde_json` are used solely by unit and integration tests (deserializing
//!   contract/golden manifests), so they must remain in `[dev-dependencies]` and stay absent
//!   from normal `[dependencies]` and `[build-dependencies]` (ADR-0031).
//! - **Crash Log Scan Launch** (`classic-scan-launch`) owns reading **User Settings** for a
//!   scan, so `classic-scanlog-core` must never gain a normal dependency on
//!   `classic-user-settings-core` (ADR-0009).
//!
//! A successful build cannot observe an unwanted Cargo edge, so these tests read the crate
//! manifest directly.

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
fn scanlog_core_keeps_serde_and_serde_json_out_of_normal_dependencies() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("read scanlog-core manifest");
    let normal = normal_dependency_names(&manifest);
    let dev = dependency_names_in_table(&manifest, "dev-dependencies");
    let build = dependency_names_in_table(&manifest, "build-dependencies");

    // Vacuity guards: prove both real tables were parsed before asserting absences.
    assert!(
        normal.iter().any(|name| name == "classic-shared-core"),
        "expected classic-shared-core in normal dependencies: {normal:?}"
    );
    assert!(
        dev.iter().any(|name| name == "tempfile"),
        "expected tempfile in dev-dependencies: {dev:?}"
    );

    for forbidden in ["serde", "serde_json"] {
        assert!(
            !normal.iter().any(|name| name == forbidden),
            "classic-scanlog-core must keep `{forbidden}` in [dev-dependencies] only (ADR-0031)"
        );
        assert!(
            !build.iter().any(|name| name == forbidden),
            "classic-scanlog-core must not declare `{forbidden}` in [build-dependencies] (ADR-0031)"
        );
    }
}

#[test]
fn scanlog_core_does_not_depend_on_user_settings() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("read scanlog-core manifest");
    let normal = normal_dependency_names(&manifest);

    // Vacuity guard: prove the real table was parsed before asserting an absence.
    assert!(
        normal.iter().any(|name| name == "classic-shared-core"),
        "expected classic-shared-core in normal dependencies: {normal:?}"
    );
    assert!(
        !normal
            .iter()
            .any(|name| name == "classic-user-settings-core"),
        "classic-scanlog-core must not depend on classic-user-settings-core (ADR-0009); \
         Crash Log Scan Launch owns reading User Settings for a scan"
    );
}
