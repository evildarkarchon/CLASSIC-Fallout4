//! Internal encoding-aware INI file cache for FCX Mode configuration checks.
//!
//! Hidden behind [`crate::check_fcx_config_issues`] (ADR-0020):
//! - Validates `game_root` existence and readability up front.
//! - Walks `game_root` deterministically while staying resilient to unrelated
//!   unreadable subdirectories.
//! - Lazily reads and parses only targeted mod `.ini` files with `chardetng`
//!   encoding detection, propagating real read and parse errors instead of
//!   silently swallowing them.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use configparser::ini::Ini;
use walkdir::WalkDir;

use crate::ini::{ConfigIssue, IssueSeverity};
use crate::mod_ini::FcxConfigError;

/// Internal encoding-aware INI cache scoped to FCX Mode checks.
pub(crate) struct ConfigFileCache {
    /// Map of lowercase `.ini` filename -> first discovered file path.
    config_files: HashMap<String, PathBuf>,
    /// Cache of parsed INI documents (loaded lazily on first access).
    ini_cache: HashMap<String, Ini>,
}

impl ConfigFileCache {
    /// Scans `game_root` for `.ini` files after confirming the root exists and
    /// can be read.
    pub(crate) fn new(game_root: &Path) -> Result<Self, FcxConfigError> {
        if !game_root.exists() {
            return Err(FcxConfigError::GameRootNotFound(game_root.to_path_buf()));
        }

        fs::read_dir(game_root).map_err(|source| FcxConfigError::GameRootAccess {
            path: game_root.to_path_buf(),
            source,
        })?;

        let mut cache = Self {
            config_files: HashMap::new(),
            ini_cache: HashMap::new(),
        };
        cache.scan_directory(game_root);
        Ok(cache)
    }

    /// Walks `game_root` for `.ini` files, ignoring unrelated unreadable
    /// subdirectories or entries outside targeted mod INIs.
    fn scan_directory(&mut self, game_root: &Path) {
        for entry in WalkDir::new(game_root)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_file())
        {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let file_lower = file_name.to_lowercase();
            if !file_lower.ends_with(".ini") {
                continue;
            }
            self.config_files
                .entry(file_lower)
                .or_insert_with(|| path.to_path_buf());
        }
    }

    /// Loads and parses a discovered `.ini` file on first access, propagating
    /// any read or parse failure as [`FcxConfigError`].
    fn load_file(&mut self, file_name_lower: &str) -> Result<(), FcxConfigError> {
        if self.ini_cache.contains_key(file_name_lower) {
            return Ok(());
        }

        let Some(path) = self.config_files.get(file_name_lower).cloned() else {
            return Ok(());
        };

        let file_bytes = fs::read(&path).map_err(|source| FcxConfigError::ReadFile {
            path: path.clone(),
            source,
        })?;
        let text = decode_with_detection(&file_bytes);

        // Disable inline comment symbols so values like "; F10" are preserved
        // verbatim for ESPExplorer hotkey detection.
        let mut ini = Ini::new();
        ini.set_inline_comment_symbols(Some(&[]));
        ini.read(text).map_err(|message| FcxConfigError::ParseIni {
            path: path.clone(),
            message,
        })?;

        self.ini_cache.insert(file_name_lower.to_string(), ini);
        Ok(())
    }

    /// Returns whether a `.ini` file with this lowercase name was discovered.
    pub(crate) fn contains(&self, file_name_lower: &str) -> bool {
        self.config_files.contains_key(file_name_lower)
    }

    /// Reads a string setting from a discovered `.ini` file.
    ///
    /// Returns `Ok(None)` when the file or setting is absent, and returns `Err`
    /// if the discovered file cannot be read or parsed.
    pub(crate) fn get_str(
        &mut self,
        file_name_lower: &str,
        section: &str,
        setting: &str,
    ) -> Result<Option<String>, FcxConfigError> {
        if !self.config_files.contains_key(file_name_lower) {
            return Ok(None);
        }
        self.load_file(file_name_lower)?;
        Ok(self
            .ini_cache
            .get(file_name_lower)
            .and_then(|ini| ini.get(section, setting)))
    }

    /// Evaluates one mod-INI issue condition without modifying the file,
    /// propagating any read or parse failure on the targeted file.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn detect_issue<F>(
        &mut self,
        file_name_lower: &str,
        section: &str,
        setting: &str,
        recommended_value: &str,
        description: &str,
        condition_check: F,
        severity: IssueSeverity,
    ) -> Result<Option<ConfigIssue>, FcxConfigError>
    where
        F: FnOnce(&str) -> bool,
    {
        let Some(current_value) = self.get_str(file_name_lower, section, setting)? else {
            return Ok(None);
        };

        if !condition_check(&current_value) {
            return Ok(None);
        }

        let Some(file_path) = self.config_files.get(file_name_lower).cloned() else {
            return Ok(None);
        };

        Ok(Some(ConfigIssue {
            file_path,
            section: section.to_string(),
            setting: setting.to_string(),
            current_value,
            recommended_value: recommended_value.to_string(),
            description: description.to_string(),
            severity,
        }))
    }
}

/// Decodes raw bytes using `chardetng` encoding detection.
fn decode_with_detection(bytes: &[u8]) -> String {
    use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};

    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(bytes, true);

    let encoding = detector.guess(None, Utf8Detection::Allow);
    let (decoded, _, _) = encoding.decode(bytes);
    decoded.into_owned()
}

#[cfg(test)]
#[path = "config_cache_tests.rs"]
mod tests;
