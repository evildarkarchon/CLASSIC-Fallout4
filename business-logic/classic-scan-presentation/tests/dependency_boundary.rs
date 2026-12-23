//! Structural guards for `classic-scan-presentation`'s dependency and unit-test boundaries
//! (ADR-0007, ADR-0033).
//!
//! - Normal `[dependencies]` stay strictly one-way over `classic-scanlog-core`,
//!   `classic-scan-launch`, and `classic-vocabulary`.
//! - Neither `[dependencies]`, `[dev-dependencies]`, nor `[build-dependencies]` may declare
//!   `classic-config-core` or `classic-user-settings-core`, because `classic-scanlog-core` and
//!   `classic-scan-launch` re-export the plain metadata value types this crate renders and
//!   constructs in unit tests (ADR-0033).
//! - `tempfile` and `temp-env` remain strictly in `[dev-dependencies]` for
//!   `tests/pending_recovery.rs` (real paused Crash Log Scan Run continuations), while unit-test
//!   modules under `src/*_tests.rs` execute purely in memory without touching either crate.
//!
//! A successful build cannot observe an unwanted Cargo edge, so these integration tests read the
//! crate manifest and unit-test sources directly.

use std::collections::BTreeSet;
use std::path::Path;

/// Returns package names declared in dependency tables matching `table_kind` (for example,
/// `"dependencies"`, `"dev-dependencies"`, or `"build-dependencies"`), including target-specific
/// and dotted subtables.
fn dependency_names_in_table(manifest: &str, table_kind: &str) -> BTreeSet<String> {
    let dotted_prefix = format!("{table_kind}.");
    let target_suffix = format!(".{table_kind}");
    let target_dotted = format!(".{table_kind}.");
    let mut in_table = false;
    let mut names = BTreeSet::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = &trimmed[1..trimmed.len() - 1];
            if let Some(subtable) = section.strip_prefix(&dotted_prefix) {
                if let Some(name) = subtable.split('.').next()
                    && !name.is_empty()
                {
                    names.insert(name.trim().to_string());
                }
                in_table = false;
            } else if section.starts_with("target.")
                && let Some((_, tail)) = section.rsplit_once(&target_dotted)
            {
                if let Some(name) = tail.split('.').next()
                    && !name.is_empty()
                {
                    names.insert(name.trim().to_string());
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
            names.insert(name.trim().to_string());
        }
    }
    names
}

fn read_presentation_manifest() -> String {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    std::fs::read_to_string(&manifest_path)
        .unwrap_or_else(|error| panic!("read {}: {error}", manifest_path.display()))
}

#[test]
fn presentation_declares_only_one_way_dependencies_and_excludes_config_and_user_settings() {
    let manifest = read_presentation_manifest();
    let normal = dependency_names_in_table(&manifest, "dependencies");
    let dev = dependency_names_in_table(&manifest, "dev-dependencies");
    let build = dependency_names_in_table(&manifest, "build-dependencies");

    // Vacuity guards: prove both real tables were parsed before asserting absences.
    let expected_normal: BTreeSet<&str> = [
        "classic-scanlog-core",
        "classic-scan-launch",
        "classic-vocabulary",
    ]
    .into_iter()
    .collect();
    for required in &expected_normal {
        assert!(
            normal.contains(*required),
            "expected required dependency `{required}` in classic-scan-presentation [dependencies]; found {normal:?}"
        );
    }

    for required_dev in ["classic-shared-core", "tempfile", "temp-env"] {
        assert!(
            dev.contains(required_dev),
            "expected dev dependency `{required_dev}` in classic-scan-presentation [dev-dependencies]; found {dev:?}"
        );
    }

    for forbidden in ["classic-config-core", "classic-user-settings-core"] {
        assert!(
            !normal.contains(forbidden),
            "classic-scan-presentation [dependencies] must not declare `{forbidden}` (ADR-0033); found {normal:?}"
        );
        assert!(
            !dev.contains(forbidden),
            "classic-scan-presentation [dev-dependencies] must not declare `{forbidden}` (ADR-0033); found {dev:?}"
        );
        assert!(
            !build.contains(forbidden),
            "classic-scan-presentation [build-dependencies] must not declare `{forbidden}` (ADR-0033); found {build:?}"
        );
    }

    for dev_only in ["tempfile", "temp-env"] {
        assert!(
            !normal.contains(dev_only),
            "classic-scan-presentation must keep `{dev_only}` in [dev-dependencies] only (ADR-0033); found {normal:?}"
        );
        assert!(
            !build.contains(dev_only),
            "classic-scan-presentation must not declare `{dev_only}` in [build-dependencies] (ADR-0033); found {build:?}"
        );
    }

    let unexpected: Vec<&str> = normal
        .iter()
        .map(String::as_str)
        .filter(|dep| !expected_normal.contains(dep))
        .collect();
    assert!(
        unexpected.is_empty(),
        "classic-scan-presentation [dependencies] must stay strictly {{ classic-scanlog-core, classic-scan-launch, classic-vocabulary }} (ADR-0033); unexpected: {unexpected:?}"
    );
}

#[test]
fn presentation_unit_test_modules_never_use_tempfile_or_temp_env() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut unit_test_files = Vec::new();
    for entry in std::fs::read_dir(&src_dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", src_dir.display()))
    {
        let entry = entry.expect("read src directory entry");
        let path = entry.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with("_tests.rs"))
        {
            unit_test_files.push(path);
        }
    }

    // Vacuity guard: prove sibling unit-test modules were inspected.
    let file_names: BTreeSet<String> = unit_test_files
        .iter()
        .filter_map(|path| path.file_name()?.to_str().map(str::to_string))
        .collect();
    for expected in ["lib_tests.rs", "recovery_tests.rs"] {
        assert!(
            file_names.contains(expected),
            "expected unit-test module `{expected}` under {}; found {file_names:?}",
            src_dir.display()
        );
    }

    for path in unit_test_files {
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        for (index, line) in source.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            for forbidden in ["tempfile", "temp_env"] {
                assert!(
                    !trimmed.contains(forbidden),
                    "{}:{} must not use `{forbidden}` in unit tests (ADR-0033); keep filesystem fixtures in tests/pending_recovery.rs only",
                    path.display(),
                    index + 1,
                );
            }
        }
    }
}

#[test]
fn manifest_parser_catches_dotted_and_target_specific_dependency_tables() {
    let synthetic = r#"
[dependencies]
classic-scanlog-core = { path = "../classic-scanlog-core" }

[dependencies.classic-config-core]
path = "../classic-config-core"

[target.'cfg(windows)'.dev-dependencies]
classic-user-settings-core = { path = "../classic-user-settings-core" }

[target.'cfg(unix)'.build-dependencies.tempfile]
version = "3"
"#;

    let normal = dependency_names_in_table(synthetic, "dependencies");
    let dev = dependency_names_in_table(synthetic, "dev-dependencies");
    let build = dependency_names_in_table(synthetic, "build-dependencies");

    assert!(normal.contains("classic-scanlog-core"));
    assert!(normal.contains("classic-config-core"));
    assert!(dev.contains("classic-user-settings-core"));
    assert!(build.contains("tempfile"));
}
