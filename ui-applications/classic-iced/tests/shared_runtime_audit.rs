//! Self-contained working-tree source audits for `classic-iced`.
//!
//! Enforces three contracts a compiler cannot see:
//! 1. **Single shared Tokio runtime (`AGENTS.md` rule 5):**
//!    - `get_runtime().block_on(` and `get_runtime().spawn(` are permitted **exclusively** inside
//!      `src/executor.rs`.
//!    - `Runtime::new`, `runtime::Builder`, `#[tokio::main]`, `tokio::spawn(`,
//!      `tokio::task::spawn(`, and `Handle::current(` are forbidden everywhere in `src/`.
//!    - `block_on(` is forbidden everywhere outside `src/executor.rs`.
//!    - `tokio::task::spawn_blocking(` and `std::process::Command::...spawn()` are explicitly
//!      permitted without false positives.
//!    - `ui-applications/classic-iced/Cargo.toml` must enable neither `iced/tokio` nor
//!      `iced/smol` and must declare no pass-through Cargo feature, and `src/main.rs` must attach
//!      `.executor::<SharedTokioExecutor>()` (overriding the `thread-pool` feature required by
//!      `iced 0.14.0`'s native `compile_error!` guard so it is never instantiated).
//! 2. **Core-owned phrases (`business-logic/classic-scan-presentation/core-owned-phrases.txt`):**
//!    - No production source string literal in `src/` may restate core-owned Crash Log Scan Run
//!      or FCX setup prose.
//! 3. **Vocabulary Display Labels (all 18 adopted enums, zero default `DEFERRED_ENUMS`):**
//!    - No production source in `src/` may turn any of the 18 audited `Vocabulary` enums into a
//!      frontend-local naming table or glob-import its variants.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The one production file allowed to bridge directly into `classic_shared_core::get_runtime()`.
const EXECUTOR_SOURCE: &str = "executor.rs";

/// Every non-test production source file under `ui-applications/classic-iced/src/`.
///
/// Maintained explicitly so diffs review every added module, guarded by
/// [`the_audit_covers_every_iced_source_file`].
const AUDITED_SOURCES: [&str; 37] = [
    "app.rs",
    "assets.rs",
    "executor.rs",
    "lib.rs",
    "main.rs",
    "message.rs",
    "shell/mod.rs",
    "shell/modals.rs",
    "shell/modals_view.rs",
    "shell/signal.rs",
    "shell/state.rs",
    "shell/view.rs",
    "single_instance.rs",
    "startup.rs",
    "theme.rs",
    "widgets/drop_zone.rs",
    "widgets/mod.rs",
    "widgets/modal.rs",
    "widgets/split_pane.rs",
    "workspaces/articles/mod.rs",
    "workspaces/articles/view.rs",
    "workspaces/backups/mod.rs",
    "workspaces/backups/view.rs",
    "workspaces/mod.rs",
    "workspaces/papyrus/mod.rs",
    "workspaces/papyrus/view.rs",
    "workspaces/results/mod.rs",
    "workspaces/results/view.rs",
    "workspaces/scan/mod.rs",
    "workspaces/scan/presentation.rs",
    "workspaces/scan/state.rs",
    "workspaces/scan/view.rs",
    "workspaces/settings/draft.rs",
    "workspaces/settings/mod.rs",
    "workspaces/settings/view.rs",
    "workspaces/updates/mod.rs",
    "workspaces/updates/view.rs",
];

/// Workflow modules audited alongside [`AUDITED_SOURCES`].
const WORKFLOW_SOURCES: [&str; 10] = [
    "shell/desktop.rs",
    "shell/workflow.rs",
    "workspaces/backups/workflow.rs",
    "workspaces/papyrus/workflow.rs",
    "workspaces/results/watcher.rs",
    "workspaces/results/workflow.rs",
    "workspaces/scan/game_files.rs",
    "workspaces/scan/workflow.rs",
    "workspaces/settings/workflow.rs",
    "workspaces/updates/workflow.rs",
];

/// All 18 `Vocabulary` enums audited across `classic-iced` with zero default deferrals.
const AUDITED_ENUMS: [&str; 18] = [
    "InstalledYamlDataProvenance",
    "LocalIgnoreRunState",
    "InstalledYamlDataRunDiagnosticKind",
    "LocalIgnoreResetFailureStage",
    "LogDisposition",
    "LogFailureStage",
    "InfrastructureErrorStage",
    "ScanProgressPhase",
    "InstalledYamlDataRole",
    "CrashLogScanRunStatus",
    "LocalIgnoreRecoveryDecision",
    "GameSetupIntakeStatus",
    "GameSetupCheckState",
    "GameSetupCheckKind",
    "GameSetupRequiredAction",
    "GameSetupPathUpdateKind",
    "IssueSeverity",
    "Classification",
];

/// Deferred Vocabulary enums (must remain empty by default for `classic-iced`).
const DEFERRED_ENUMS: [&str; 0] = [];

fn all_audited_sources() -> Vec<&'static str> {
    AUDITED_SOURCES
        .into_iter()
        .chain(WORKFLOW_SOURCES)
        .collect()
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn source_root() -> PathBuf {
    manifest_dir().join("src")
}

fn read_source(relative_path: &str) -> String {
    let path = source_root().join(relative_path);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} should be readable: {error}", path.display()))
}

fn core_owned_phrases_file() -> PathBuf {
    manifest_dir().join("../../business-logic/classic-scan-presentation/core-owned-phrases.txt")
}

fn core_owned_phrases() -> Vec<String> {
    let path = core_owned_phrases_file();
    let contents = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} should be readable: {error}", path.display()));
    contents
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Strips `//` line comments and nested `/* ... */` block comments while preserving string and
/// char literals, so runtime-pattern checks never trip on doc comments.
fn strip_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // Char literal
        if bytes[i] == b'\'' {
            let escaped = bytes.get(i + 1) == Some(&b'\\');
            let close = i + if escaped { 3 } else { 2 };
            if bytes.get(close) == Some(&b'\'') {
                out.extend_from_slice(&bytes[i..=close]);
                i = close + 1;
                continue;
            }
        }
        // Raw string literal
        if bytes[i] == b'r' {
            let mut hashes = i + 1;
            while bytes.get(hashes) == Some(&b'#') {
                hashes += 1;
            }
            if bytes.get(hashes) == Some(&b'"') {
                let fence = hashes - (i + 1);
                let start = i;
                i = hashes + 1;
                while i < bytes.len() {
                    if bytes[i] == b'"'
                        && bytes[i + 1..]
                            .iter()
                            .take(fence)
                            .filter(|b| **b == b'#')
                            .count()
                            == fence
                    {
                        i += 1 + fence;
                        break;
                    }
                    i += 1;
                }
                out.extend_from_slice(&bytes[start..i]);
                continue;
            }
        }
        // Line comment
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out.push(b'\n');
                    }
                    i += 1;
                }
            }
            continue;
        }
        // Ordinary string literal
        if bytes[i] == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.extend_from_slice(&bytes[start..i]);
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Checks whether a non-executor source contains any forbidden direct Tokio runtime or task spawn
/// pattern, returning a list of violation descriptions.
///
/// Permits `tokio::task::spawn_blocking(` and `std::process::Command::...spawn()`.
fn find_runtime_violations(relative_path: &str, source: &str) -> Vec<String> {
    let code = strip_comments(source);
    let mut violations = Vec::new();

    for forbidden in [
        "Runtime::new",
        "runtime::Builder",
        "#[tokio::main]",
        "tokio::spawn(",
        "tokio::task::spawn(",
        "Handle::current(",
    ] {
        if code.contains(forbidden) {
            violations.push(format!("{relative_path} contains forbidden `{forbidden}`"));
        }
    }

    if relative_path != EXECUTOR_SOURCE {
        for forbidden in [
            "block_on(",
            "get_runtime().spawn(",
            "get_runtime().block_on(",
        ] {
            if code.contains(forbidden) {
                violations.push(format!(
                    "{relative_path} contains `{forbidden}` outside `{EXECUTOR_SOURCE}`"
                ));
            }
        }

        // Check for `.spawn(` calls outside `executor.rs` that are NOT `Command::...spawn()`.
        // Note `spawn_blocking(` does not match `.spawn(`.
        for (line_idx, line) in code.lines().enumerate() {
            if line.contains(".spawn(")
                && !line.contains("Command::new(")
                && !line.contains(".raw_arg(")
            {
                violations.push(format!(
                    "{relative_path}:{} contains non-Command `.spawn(` outside `{EXECUTOR_SOURCE}`: {}",
                    line_idx + 1,
                    line.trim()
                ));
            }
        }
    }

    violations
}

/// Audits `Cargo.toml` text to guarantee `iced` never enables `tokio` or `thread-pool` and that
/// the crate declares no pass-through Cargo `[features]`.
fn find_cargo_manifest_violations(manifest: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let mut in_features_section = false;
    let mut in_iced_block = false;
    let mut iced_block = String::new();

    for line in manifest.lines() {
        let code = line.split_once('#').map(|(c, _)| c).unwrap_or(line).trim();
        if code.is_empty() {
            continue;
        }
        if code.starts_with('[') && code.ends_with(']') {
            in_features_section = code == "[features]";
            in_iced_block = false;
            continue;
        }
        if in_features_section {
            violations.push(format!(
                "Cargo.toml declares a pass-through Cargo feature under [features]: `{code}`"
            ));
        }
        if code.starts_with("iced ") || code.starts_with("iced=") {
            in_iced_block = true;
        }
        if in_iced_block {
            iced_block.push_str(code);
            iced_block.push('\n');
            if code.contains('}') {
                in_iced_block = false;
            }
        }
    }

    if iced_block.is_empty() {
        violations.push("Cargo.toml does not declare an `iced` dependency".to_string());
    } else {
        if !iced_block.contains("default-features = false")
            && !iced_block.contains("default-features=false")
        {
            violations.push(
                "Cargo.toml `iced` dependency must set `default-features = false`".to_string(),
            );
        }
        for forbidden_feature in ["\"tokio\"", "\"smol\"", "iced/tokio", "iced/smol"] {
            if iced_block.contains(forbidden_feature) {
                violations.push(format!(
                    "Cargo.toml `iced` dependency must not enable {forbidden_feature}"
                ));
            }
        }
    }

    violations
}

#[test]
fn all_18_vocabulary_enums_are_audited_with_zero_default_deferrals() {
    assert_eq!(
        AUDITED_ENUMS.len(),
        18,
        "classic-iced must audit all 18 Vocabulary enums"
    );
    assert!(
        DEFERRED_ENUMS.is_empty(),
        "classic-iced should carry zero deferred Vocabulary enums by default"
    );
    let unique: BTreeSet<&str> = AUDITED_ENUMS.into_iter().collect();
    assert_eq!(
        unique.len(),
        AUDITED_ENUMS.len(),
        "AUDITED_ENUMS contains duplicates"
    );
}

#[test]
fn the_audit_covers_every_iced_source_file() {
    let audited: BTreeSet<&str> = all_audited_sources().into_iter().collect();

    let root = source_root();
    let mut present = Vec::new();
    collect_rust_sources(&root, &root, &mut present);

    let mut unaudited: Vec<String> = present
        .iter()
        .filter(|path| !audited.contains(path.as_str()))
        .cloned()
        .collect();
    unaudited.sort();

    assert!(
        unaudited.is_empty(),
        "add these source files to AUDITED_SOURCES/WORKFLOW_SOURCES in tests/shared_runtime_audit.rs: {}",
        unaudited.join(", ")
    );

    // Also fail if a listed source was deleted or renamed.
    let present_set: BTreeSet<&str> = present.iter().map(String::as_str).collect();
    let stale: Vec<&str> = audited
        .into_iter()
        .filter(|path| !present_set.contains(path))
        .collect();
    assert!(
        stale.is_empty(),
        "remove deleted/renamed files from AUDITED_SOURCES/WORKFLOW_SOURCES: {}",
        stale.join(", ")
    );
}

#[test]
fn single_shared_tokio_runtime_is_isolated_to_executor_rs() {
    let mut violations = Vec::new();
    for name in all_audited_sources() {
        let source = read_source(name);
        violations.extend(find_runtime_violations(name, &source));
    }

    // Confirm executor.rs actually delegates to classic_shared_core::get_runtime().
    let executor_src = strip_comments(&read_source(EXECUTOR_SOURCE));
    assert!(
        executor_src.contains("classic_shared_core::get_runtime().spawn("),
        "executor.rs must delegate spawn to classic_shared_core::get_runtime()"
    );
    assert!(
        executor_src.contains("classic_shared_core::get_runtime().block_on("),
        "executor.rs must delegate block_on to classic_shared_core::get_runtime()"
    );
    assert!(
        executor_src.contains("classic_shared_core::get_runtime().enter("),
        "executor.rs must delegate enter to classic_shared_core::get_runtime()"
    );

    assert!(
        violations.is_empty(),
        "classic-iced single-runtime audit violations:\n  {}",
        violations.join("\n  ")
    );
}

#[test]
fn cargo_toml_forbids_iced_tokio_smol_and_pass_through_features_and_main_wires_shared_executor() {
    let manifest_path = manifest_dir().join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", manifest_path.display()));
    let violations = find_cargo_manifest_violations(&manifest);
    assert!(
        violations.is_empty(),
        "Cargo.toml Iced feature guard violations:\n  {}",
        violations.join("\n  ")
    );

    let main_src = strip_comments(&read_source("main.rs"));
    assert!(
        main_src.contains(".executor::<SharedTokioExecutor>()"),
        "src/main.rs must attach `.executor::<SharedTokioExecutor>()` to `iced::daemon` so \
         iced's compile-time `thread-pool` feature is never instantiated"
    );
}

#[test]
fn no_iced_source_turns_an_audited_enum_into_a_string_literal() {
    let mut offenders = Vec::new();
    for name in all_audited_sources() {
        let source = read_source(name);
        for enum_name in AUDITED_ENUMS {
            let tables = count_naming_tables(&source, enum_name);
            if tables > 0 {
                offenders.push(format!(
                    "{name} turns {enum_name} into {tables} string literal(s)"
                ));
            }
            if source.contains(&format!("{enum_name}::*")) {
                offenders.push(format!(
                    "{name} glob-imports {enum_name}'s variants, which this audit cannot see through"
                ));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "the core crate that owns a domain enum owns its Display Label too; call \
         classic_vocabulary::Vocabulary::label() instead:\n  {}",
        offenders.join("\n  ")
    );
}

#[test]
fn no_iced_source_writes_a_sentence_the_presentation_crate_owns() {
    let phrases = core_owned_phrases();
    let mut offenders = Vec::new();
    for name in all_audited_sources() {
        let code = string_literals(&read_source(name));
        for phrase in &phrases {
            if contains(&code, phrase.as_bytes()) {
                offenders.push(format!("{name} writes {phrase:?}"));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "classic-scan-presentation owns these phrases; render its Display Content instead:\n  {}",
        offenders.join("\n  ")
    );
}

#[test]
fn the_shared_deny_list_is_readable_and_not_empty() {
    let phrases = core_owned_phrases();
    assert!(
        phrases.len() >= 10,
        "the shared deny-list at {} looks truncated: {} phrase(s)",
        core_owned_phrases_file().display(),
        phrases.len()
    );
    assert!(phrases.contains(&"Crash Log Scan Run failed during".to_string()));
    assert!(phrases.contains(&"FCX setup:".to_string()));
    for retired_game_setup in [
        "Game files scan completed:",
        "Game Files scan finished (",
        "Game Files scan complete (",
    ] {
        assert!(
            phrases.contains(&retired_game_setup.to_string()),
            "the shared deny-list no longer carries retired Game Setup completion phrase {retired_game_setup:?}"
        );
    }
}

#[test]
fn runtime_and_manifest_detectors_catch_synthetic_violations_and_allow_sanctioned_patterns() {
    assert!(!find_runtime_violations("app.rs", "let rt = Runtime::new();").is_empty());
    assert!(!find_runtime_violations("app.rs", "tokio::spawn(async {});").is_empty());
    assert!(!find_runtime_violations("app.rs", "get_runtime().block_on(async {});").is_empty());
    assert!(!find_runtime_violations("app.rs", "Handle::current().spawn(async {});").is_empty());
    assert!(
        find_runtime_violations("app.rs", "tokio::task::spawn_blocking(|| 42);").is_empty(),
        "tokio::task::spawn_blocking must be permitted"
    );
    assert!(
        find_runtime_violations(
            "shell/desktop.rs",
            "Command::new(\"explorer.exe\").raw_arg(arg).spawn();"
        )
        .is_empty(),
        "Command::spawn in desktop.rs must be permitted"
    );

    let bad_manifest = r#"
[dependencies]
iced = { version = "0.14.0", default-features = false, features = ["wgpu", "tokio"] }

[features]
extra = ["iced/thread-pool"]
"#;
    let manifest_violations = find_cargo_manifest_violations(bad_manifest);
    assert!(manifest_violations.len() >= 2);
}

#[test]
fn naming_table_and_phrase_detectors_catch_synthetic_drift() {
    let arm_table = r#"
fn label_width(stage: LogFailureStage) -> usize {
    match stage {
        LogFailureStage::Analysis => "analysis".len(),
        LogFailureStage::ReportWrite => "report write".len(),
    }
}
"#;
    assert_eq!(
        count_literal_returning_arms(arm_table, "LogFailureStage"),
        2
    );

    let container_table = r#"
const LABELS: [(LogDisposition, &str); 1] = [(LogDisposition::Failed, "failed")];
"#;
    assert_eq!(
        count_variant_lines_with_literals(container_table, "LogDisposition"),
        1
    );

    let index_table = r#"
fn label(decision: LocalIgnoreRecoveryDecision) -> Element<'static, Message> {
    let table = ["proceed", "reset"];
    text(table[decision as usize]).into()
}
"#;
    assert!(
        count_literals_in_label_shaped_functions(index_table, "LocalIgnoreRecoveryDecision") > 0
    );

    let non_table = r#"
fn is_terminal(disposition: LogDisposition) -> bool {
    !matches!(disposition, LogDisposition::CancelledBeforeStart)
}
"#;
    for enum_name in AUDITED_ENUMS {
        assert_eq!(count_naming_tables(non_table, enum_name), 0);
    }

    let phrase_drift = string_literals("let msg = \"Crash Log Scan Run failed during setup\";\n");
    assert!(contains(&phrase_drift, b"Crash Log Scan Run failed during"));

    let game_setup_drift = string_literals(
        "let a = \"Game files scan completed: 2 checks\";\n\
         let b = \"Game Files scan finished (2 checks)\";\n\
         let c = \"Game Files scan complete (2 checks)\";\n",
    );
    assert!(contains(&game_setup_drift, b"Game files scan completed:"));
    assert!(contains(&game_setup_drift, b"Game Files scan finished ("));
    assert!(contains(&game_setup_drift, b"Game Files scan complete ("));

    let commented = string_literals("// Crash Log Scan Run failed during\nlet x = 1;\n");
    assert!(!contains(&commented, b"Crash Log Scan Run failed during"));
}

fn collect_rust_sources(root: &Path, directory: &Path, found: &mut Vec<String>) {
    let entries = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("{} should be readable: {error}", directory.display()));
    for entry in entries {
        let path = entry.expect("a directory entry should be readable").path();
        if path.is_dir() {
            collect_rust_sources(root, &path, found);
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if file_name.ends_with("_tests.rs") {
            continue;
        }
        found.push(relative_slash_path(root, &path));
    }
}

fn relative_slash_path(root: &Path, path: &Path) -> String {
    let relative: PathBuf = path
        .strip_prefix(root)
        .expect("collected paths live under the source root")
        .to_path_buf();
    relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn string_literals(source: &str) -> Vec<u8> {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\'' {
            let escaped = bytes.get(index + 1) == Some(&b'\\');
            let close = index + if escaped { 3 } else { 2 };
            if bytes.get(close) == Some(&b'\'') {
                index = close + 1;
                continue;
            }
        }
        if bytes[index] == b'r' {
            let mut hashes = index + 1;
            while bytes.get(hashes) == Some(&b'#') {
                hashes += 1;
            }
            if bytes.get(hashes) == Some(&b'"') {
                let fence = hashes - (index + 1);
                index = hashes + 1;
                while index < bytes.len() {
                    if bytes[index] == b'"'
                        && bytes[index + 1..]
                            .iter()
                            .take(fence)
                            .filter(|byte| **byte == b'#')
                            .count()
                            == fence
                    {
                        index += 1 + fence;
                        break;
                    }
                    out.push(bytes[index]);
                    index += 1;
                }
                out.push(b'\n');
                continue;
            }
        }
        if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'/') {
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            let mut depth = 1usize;
            while index < bytes.len() && depth > 0 {
                if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'*') {
                    depth += 1;
                    index += 2;
                } else if bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/') {
                    depth -= 1;
                    index += 2;
                } else {
                    index += 1;
                }
            }
            continue;
        }
        if bytes[index] == b'"' {
            index += 1;
            while index < bytes.len() {
                if bytes[index] == b'\\' {
                    index += 2;
                    continue;
                }
                if bytes[index] == b'"' {
                    index += 1;
                    break;
                }
                out.push(bytes[index]);
                index += 1;
            }
            out.push(b'\n');
            continue;
        }
        index += 1;
    }
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack.len() >= needle.len()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn count_naming_tables(source: &str, enum_name: &str) -> usize {
    names_for(source, enum_name)
        .iter()
        .map(|name| {
            count_literal_returning_arms(source, name)
                + count_variant_lines_with_literals(source, name)
                + count_literals_in_label_shaped_functions(source, name)
        })
        .sum()
}

fn names_for(source: &str, enum_name: &str) -> Vec<String> {
    let renamed = format!("{enum_name} as ");
    let mut names = vec![enum_name.to_string()];
    for line in source.lines() {
        let Some((_, tail)) = line.split_once(&renamed) else {
            continue;
        };
        let alias: String = tail
            .chars()
            .take_while(|character| character.is_alphanumeric() || *character == '_')
            .collect();
        if !alias.is_empty() {
            names.push(alias);
        }
    }
    names
}

fn count_literal_returning_arms(source: &str, enum_name: &str) -> usize {
    let qualified = format!("{enum_name}::");
    let mut count = 0;
    let mut at = 0;
    while let Some(offset) = source[at..].find(&qualified) {
        let variant_start = at + offset;
        let scan_from = variant_start + qualified.len();
        let arm = &source[variant_start..arm_body_end(source, &qualified, scan_from)];
        if let Some(arrow) = arm.find("=>")
            && arm[arrow..].contains('"')
        {
            count += 1;
        }
        at = scan_from;
    }
    count
}

fn arm_body_end(source: &str, qualified: &str, from: usize) -> usize {
    let next_variant = source[from..].find(qualified).map(|at| from + at);
    let item_end = source[from..].find("\n}").map(|at| from + at);
    next_variant
        .into_iter()
        .chain(item_end)
        .min()
        .unwrap_or(source.len())
}

fn count_variant_lines_with_literals(source: &str, enum_name: &str) -> usize {
    let qualified = format!("{enum_name}::");
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .filter(|line| {
            line.find(&qualified)
                .is_some_and(|at| line[at..].contains('"'))
        })
        .count()
}

fn count_literals_in_label_shaped_functions(source: &str, enum_name: &str) -> usize {
    let mut count = 0;
    let mut at = 0;
    while let Some(offset) = source[at..].find("fn ") {
        let signature_start = at + offset;
        at = signature_start + "fn ".len();

        let Some(body_start) = find_body_start(source, signature_start) else {
            continue;
        };
        let signature = &source[signature_start..body_start];
        if !signature.contains(enum_name) || !returns_a_string(signature) {
            continue;
        }

        let body = &source[body_start..find_body_end(source, body_start)];
        count += body.matches('"').count() / 2;
    }
    count
}

fn find_body_start(source: &str, from: usize) -> Option<usize> {
    source[from..]
        .find(['{', ';'])
        .map(|offset| from + offset)
        .filter(|at| source.as_bytes()[*at] == b'{')
}

fn find_body_end(source: &str, body_start: usize) -> usize {
    let mut depth = 0usize;
    for (offset, character) in source[body_start..].char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return body_start + offset + 1;
                }
            }
            _ => {}
        }
    }
    source.len()
}

fn returns_a_string(signature: &str) -> bool {
    const TEXT_RETURNS: [&str; 5] = ["str", "String", "Text", "Span", "Element"];
    signature.split_once("->").is_some_and(|(_, returns)| {
        TEXT_RETURNS
            .iter()
            .any(|text_type| returns.contains(text_type))
    })
}
