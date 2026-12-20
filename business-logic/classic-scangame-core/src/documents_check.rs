//! Internal read-only documents-folder INI & OneDrive checks for Game Setup Intake.
//!
//! Replaces the 871-LOC `DocumentsChecker` + `IniFile` pair from the retired
//! `classic-path-core` crate, unified onto the workspace `configparser` version.

use configparser::ini::Ini;
use std::fs;
use std::path::Path;

/// Structured state for one documents-folder check message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocumentsCheckState {
    Passed,
    Warning,
    Failed,
}

/// Rendered documents-folder check message paired with structured state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DocumentsCheckResult {
    pub(crate) state: DocumentsCheckState,
    pub(crate) message: String,
}

impl DocumentsCheckResult {
    fn new(state: DocumentsCheckState, message: impl Into<String>) -> Self {
        Self {
            state,
            message: message.into(),
        }
    }
}

/// Runs read-only documents-folder checks (OneDrive warning plus main, Custom,
/// and Prefs INI parsing and `[Archive]` verification) for `game_name`.
pub(crate) fn check_documents_folder(
    game_name: &str,
    docs_path: &Path,
) -> Vec<DocumentsCheckResult> {
    let mut results = Vec::new();

    if let Some(onedrive) = check_onedrive_in_path(docs_path) {
        results.push(onedrive);
    }

    for ini_name in [
        format!("{game_name}.ini"),
        format!("{game_name}Custom.ini"),
        format!("{game_name}Prefs.ini"),
    ] {
        results.push(check_ini_file(game_name, docs_path, &ini_name));
    }

    results
}

fn check_onedrive_in_path(docs_path: &Path) -> Option<DocumentsCheckResult> {
    let path_str = docs_path.to_string_lossy().to_lowercase();
    path_str.contains("onedrive").then(|| {
        DocumentsCheckResult::new(
            DocumentsCheckState::Warning,
            format!(
                "⚠️ WARNING: OneDrive detected in documents path.\n\
                 OneDrive sync may interfere with game files and cause issues.\n\
                 Path: {}\n\
                 -----",
                docs_path.display()
            ),
        )
    })
}

fn check_ini_file(game_name: &str, docs_path: &Path, ini_name: &str) -> DocumentsCheckResult {
    let ini_path = docs_path.join(ini_name);
    if !ini_path.exists() {
        return missing_ini_result(game_name, ini_name);
    }

    match parse_ini_file(&ini_path) {
        Ok(ini) => check_existing_ini(game_name, &ini, ini_name),
        Err(reason) => DocumentsCheckResult::new(
            DocumentsCheckState::Failed,
            format!(
                "❌ CAUTION: {ini_name} file appears to be corrupted.\n\
                 Error: {reason}\n\
                 Consider deleting and regenerating this file.\n\
                 -----"
            ),
        ),
    }
}

fn parse_ini_file(path: &Path) -> Result<Ini, String> {
    let content = fs::read_to_string(path)
        .map_err(|err| format!("Failed to read INI file '{}': {err}", path.display()))?;
    let mut ini = Ini::new();
    ini.read(content).map_err(|err| {
        format!(
            "Failed to parse INI file '{}': Failed to parse INI: {err}",
            path.display()
        )
    })?;
    Ok(ini)
}

fn check_existing_ini(game_name: &str, ini: &Ini, ini_name: &str) -> DocumentsCheckResult {
    if ini_name.eq_ignore_ascii_case(&format!("{game_name}Custom.ini")) {
        let has_archive = ini.sections().iter().any(|section| section == "archive");
        if !has_archive {
            return DocumentsCheckResult::new(
                DocumentsCheckState::Failed,
                format!(
                    "❌ WARNING: Archive Invalidation / Loose Files setting is not enabled.\n\
                     The [Archive] section is missing in {game_name}Custom.ini.\n\
                     This setting is required for mods to work properly.\n\
                     -----"
                ),
            );
        }

        return DocumentsCheckResult::new(
            DocumentsCheckState::Passed,
            "✔️ Archive Invalidation / Loose Files setting is enabled!\n\
             -----",
        );
    }

    DocumentsCheckResult::new(
        DocumentsCheckState::Passed,
        format!(
            "✔️ No obvious corruption detected in {ini_name}, file seems OK!\n\
             -----"
        ),
    )
}

fn missing_ini_result(game_name: &str, ini_name: &str) -> DocumentsCheckResult {
    if ini_name.eq_ignore_ascii_case(&format!("{game_name}.ini")) {
        DocumentsCheckResult::new(
            DocumentsCheckState::Failed,
            format!(
                "❌ CAUTION: {ini_name} file is missing from your documents folder!\n\
                 You need to run the game at least once with {game_name}Launcher.exe.\n\
                 This will create files and INI settings required for the game to run.\n\
                 -----"
            ),
        )
    } else if ini_name.eq_ignore_ascii_case(&format!("{game_name}Custom.ini")) {
        DocumentsCheckResult::new(
            DocumentsCheckState::Failed,
            format!(
                "❌ WARNING: {game_name}Custom.ini is missing.\n\
                 Archive Invalidation / Loose Files setting is not enabled.\n\
                 This setting is required for mods to work properly.\n\
                 -----"
            ),
        )
    } else {
        DocumentsCheckResult::new(
            DocumentsCheckState::Failed,
            format!(
                "❌ CAUTION: {ini_name} file is missing from your documents folder!\n\
                 -----"
            ),
        )
    }
}

#[cfg(test)]
#[path = "documents_check_tests.rs"]
mod tests;
