//! Structural guards for `classic-scan-presentation`'s dependency and unit-test boundaries
//! (ADR-0007, ADR-0033).
//!
//! - Normal `[dependencies]` stay strictly one-way over `classic-scanlog-core`,
//!   `classic-scan-launch`, and `classic-vocabulary`.
//! - Neither `[dependencies]`, `[dev-dependencies]`, nor `[build-dependencies]` may declare
//!   `classic-config-core` or `classic-user-settings-core`, because `classic-scanlog-core` and
//!   `classic-scan-launch` re-export the plain metadata value types this crate renders and
//!   constructs in unit tests (ADR-0033).
//! - `tempfile` and `temp-env` remain strictly in `[dev-dependencies]` for integration tests
//!   under `tests/`, while unit-test modules under `src/**/_tests.rs` execute purely in memory
//!   without touching either crate.
//!
//! A successful build cannot observe an unwanted Cargo edge, so these integration tests read the
//! crate manifest and unit-test sources directly.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Strips a trailing TOML `#` comment outside single- or double-quoted strings.
fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..idx],
                _ => {}
            }
        }
    }
    line
}

/// Parses a single- or double-quoted TOML string value.
fn parse_toml_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        Some(inner.to_string())
    } else {
        trimmed
            .strip_prefix('\'')
            .and_then(|rest| rest.strip_suffix('\''))
            .map(str::to_string)
    }
}

/// Returns the unquoted name for a bare or quoted TOML key segment.
fn unquote_toml_key(raw: &str) -> String {
    parse_toml_string(raw).unwrap_or_else(|| raw.trim().to_string())
}

/// Splits a dotted TOML header or key path outside quoted segments.
fn split_toml_path(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;

    for ch in input.chars() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            current.push(ch);
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
            current.push(ch);
        } else {
            match ch {
                '"' => {
                    in_double = true;
                    current.push(ch);
                }
                '\'' => {
                    in_single = true;
                    current.push(ch);
                }
                '.' => {
                    parts.push(unquote_toml_key(&current));
                    current.clear();
                }
                _ => current.push(ch),
            }
        }
    }
    if !current.trim().is_empty() {
        parts.push(unquote_toml_key(&current));
    }
    parts
}

/// Extracts the `package = "..."` value from an inline TOML table `{ ... }`, if present.
fn extract_inline_table_package(value: &str) -> Option<String> {
    let inner = value.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut start = 0usize;

    let check_entry = |entry: &str| -> Option<String> {
        let (key, val) = entry.split_once('=')?;
        if unquote_toml_key(key) == "package" {
            parse_toml_string(val)
        } else {
            None
        }
    };

    for (idx, ch) in inner.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '[' => bracket_depth += 1,
                ']' => bracket_depth = bracket_depth.saturating_sub(1),
                '{' => brace_depth += 1,
                '}' => brace_depth = brace_depth.saturating_sub(1),
                ',' if bracket_depth == 0 && brace_depth == 0 => {
                    if let Some(pkg) = check_entry(&inner[start..idx]) {
                        return Some(pkg);
                    }
                    start = idx + 1;
                }
                _ => {}
            }
        }
    }
    check_entry(&inner[start..])
}

/// Active manifest section while scanning dependency tables.
enum TableState {
    Other,
    /// `[<table_kind>]` or `[target.<cfg>.<table_kind>]`
    DirectTable {
        scope: Option<String>,
    },
    /// `[<table_kind>.<dep_key>]` or `[target.<cfg>.<table_kind>.<dep_key>]`
    DepSubtable {
        scope: Option<String>,
        dep_key: String,
    },
}

/// Returns resolved Cargo package names declared in dependency tables matching `table_kind` (for
/// example, `"dependencies"`, `"dev-dependencies"`, or `"build-dependencies"`), including
/// target-specific tables, dotted subtables, dotted keys, and renamed `package = "..."` entries.
fn dependency_names_in_table(manifest: &str, table_kind: &str) -> BTreeSet<String> {
    let mut state = TableState::Other;
    let mut deps: BTreeMap<(Option<String>, String), String> = BTreeMap::new();

    for raw_line in manifest.lines() {
        let trimmed = strip_toml_comment(raw_line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if trimmed.starts_with("[[") && trimmed.ends_with("]]") {
                state = TableState::Other;
                continue;
            }
            let section = &trimmed[1..trimmed.len() - 1];
            let parts = split_toml_path(section);
            state = match parts.as_slice() {
                [kind] if kind == table_kind => TableState::DirectTable { scope: None },
                [kind, dep_key, ..] if kind == table_kind && !dep_key.is_empty() => {
                    deps.entry((None, dep_key.clone()))
                        .or_insert_with(|| dep_key.clone());
                    if parts.len() == 2 {
                        TableState::DepSubtable {
                            scope: None,
                            dep_key: dep_key.clone(),
                        }
                    } else {
                        TableState::Other
                    }
                }
                [target, cfg, kind] if target == "target" && kind == table_kind => {
                    TableState::DirectTable {
                        scope: Some(cfg.clone()),
                    }
                }
                [target, cfg, kind, dep_key, ..]
                    if target == "target" && kind == table_kind && !dep_key.is_empty() =>
                {
                    let scope = Some(cfg.clone());
                    deps.entry((scope.clone(), dep_key.clone()))
                        .or_insert_with(|| dep_key.clone());
                    if parts.len() == 4 {
                        TableState::DepSubtable {
                            scope,
                            dep_key: dep_key.clone(),
                        }
                    } else {
                        TableState::Other
                    }
                }
                _ => TableState::Other,
            };
            continue;
        }

        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        match &state {
            TableState::Other => {}
            TableState::DirectTable { scope } => {
                let key_parts = split_toml_path(lhs);
                match key_parts.as_slice() {
                    [dep_key] if !dep_key.is_empty() => {
                        let resolved =
                            extract_inline_table_package(rhs).unwrap_or_else(|| dep_key.clone());
                        deps.insert((scope.clone(), dep_key.clone()), resolved);
                    }
                    [dep_key, field] if !dep_key.is_empty() => {
                        let key = (scope.clone(), dep_key.clone());
                        if field == "package" {
                            if let Some(pkg) = parse_toml_string(rhs) {
                                deps.insert(key, pkg);
                            } else {
                                deps.entry(key).or_insert_with(|| dep_key.clone());
                            }
                        } else {
                            deps.entry(key).or_insert_with(|| dep_key.clone());
                        }
                    }
                    _ => {}
                }
            }
            TableState::DepSubtable { scope, dep_key } => {
                if unquote_toml_key(lhs) == "package"
                    && let Some(pkg) = parse_toml_string(rhs)
                {
                    deps.insert((scope.clone(), dep_key.clone()), pkg);
                }
            }
        }
    }

    deps.into_values().collect()
}

/// Recursively collects all `*_tests.rs` unit-test modules beneath `dir`.
fn collect_unit_test_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in
        std::fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
    {
        let entry = entry.expect("read src directory entry");
        let path = entry.path();
        if path.is_dir() {
            collect_unit_test_files(&path, out);
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with("_tests.rs"))
        {
            out.push(path);
        }
    }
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
    collect_unit_test_files(&src_dir, &mut unit_test_files);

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
fn unit_test_file_collector_walks_nested_subdirectories() {
    let temp = tempfile::tempdir().expect("create temp dir");
    let nested = temp.path().join("nested").join("deeper");
    std::fs::create_dir_all(&nested).expect("create nested dirs");
    let top_test = temp.path().join("top_tests.rs");
    let nested_test = nested.join("deep_tests.rs");
    let non_test = nested.join("helper.rs");
    std::fs::write(&top_test, "").expect("write top_tests.rs");
    std::fs::write(&nested_test, "").expect("write deep_tests.rs");
    std::fs::write(&non_test, "").expect("write helper.rs");

    let mut collected = Vec::new();
    collect_unit_test_files(temp.path(), &mut collected);
    let collected_set: BTreeSet<PathBuf> = collected.into_iter().collect();

    assert!(collected_set.contains(&top_test));
    assert!(collected_set.contains(&nested_test));
    assert!(!collected_set.contains(&non_test));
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

#[test]
fn manifest_parser_resolves_renamed_package_dependencies() {
    let synthetic = r#"
[dependencies]
classic-scanlog-core = { path = "../classic-scanlog-core" }
cfg_alias = { package = "classic-config-core", path = "../classic-config-core" } # renamed inline
dotted_alias.path = "../classic-vocabulary"
dotted_alias.package = "classic-vocabulary"

[dependencies.settings_subtable]
path = "../classic-user-settings-core"
package = "classic-user-settings-core"

[target.'cfg(windows)'.dev-dependencies]
tmp_alias = { version = "3", package = 'tempfile' }

[target.'cfg(unix)'.build-dependencies.env_alias]
package = "temp-env"
version = "0.3.6"
"#;

    let normal = dependency_names_in_table(synthetic, "dependencies");
    let dev = dependency_names_in_table(synthetic, "dev-dependencies");
    let build = dependency_names_in_table(synthetic, "build-dependencies");

    assert!(normal.contains("classic-scanlog-core"));
    assert!(normal.contains("classic-config-core"));
    assert!(normal.contains("classic-vocabulary"));
    assert!(normal.contains("classic-user-settings-core"));
    assert!(!normal.contains("cfg_alias"));
    assert!(!normal.contains("dotted_alias"));
    assert!(!normal.contains("settings_subtable"));

    assert!(dev.contains("tempfile"));
    assert!(!dev.contains("tmp_alias"));

    assert!(build.contains("temp-env"));
    assert!(!build.contains("env_alias"));

    // A forbidden package aliased to an allowed crate name resolves to the forbidden package,
    // not the allowed alias.
    let masquerade = r#"
[dependencies]
classic-scanlog-core = { package = "classic-config-core", path = "../classic-config-core" }

[dependencies.classic-vocabulary]
package = "classic-user-settings-core"
path = "../classic-user-settings-core"
"#;
    let masked = dependency_names_in_table(masquerade, "dependencies");
    assert!(masked.contains("classic-config-core"));
    assert!(masked.contains("classic-user-settings-core"));
    assert!(!masked.contains("classic-scanlog-core"));
    assert!(!masked.contains("classic-vocabulary"));
}
