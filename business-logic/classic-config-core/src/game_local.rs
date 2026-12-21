//! Game Local facts: the per-game `CLASSIC Data/CLASSIC {game} Local.yaml`
//! document's optional read-only folder overrides.
//!
//! Config owns the Game Local document's location and keys. Consumers such as
//! `classic_scangame_core::xse_folder` receive a [`GameLocalFacts`] value
//! directly from [`read_game_local_facts`] instead of parsing the YAML.
//! CLASSIC reads Game Local Facts as optional overrides and never writes them
//! (ADR-0020); User Settings is the sole persisted path store.

use classic_shared_core::yaml::YamlOperations;
use std::path::{Path, PathBuf};
use yaml_rust2::Yaml;

/// `Game_Info` key recording the game installation folder.
const ROOT_FOLDER_GAME_KEY: &str = "Game_Info.Root_Folder_Game";
/// `Game_Info` key recording the game's documents folder.
const ROOT_FOLDER_DOCS_KEY: &str = "Game_Info.Root_Folder_Docs";
/// `Game_Info` key recording an explicit XSE Folder override.
const DOCS_FOLDER_XSE_KEY: &str = "Game_Info.Docs_Folder_XSE";

/// The folders a Game Local document records for one game.
///
/// Each field is `None` when the key is absent, not a string, or blank after
/// trimming; present values are trimmed. The value carries no YAML and no
/// policy, so a crate that must not depend on config can accept it (or its
/// fields) as plain input.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameLocalFacts {
    /// `Game_Info.Root_Folder_Game`: the game installation folder.
    pub root_folder_game: Option<PathBuf>,
    /// `Game_Info.Root_Folder_Docs`: the game's documents folder
    /// (for example `Documents/My Games/Fallout4`).
    pub root_folder_docs: Option<PathBuf>,
    /// `Game_Info.Docs_Folder_XSE`: an explicit XSE Folder that takes
    /// precedence over one derived from the documents folder.
    pub docs_folder_xse: Option<PathBuf>,
}

impl GameLocalFacts {
    /// Extracts the Game Local facts from an already-loaded Game Local
    /// document.
    #[must_use]
    pub fn from_yaml(yaml: &Yaml) -> Self {
        let yaml_ops = YamlOperations::new();
        let path_at = |key: &str| clean_path_value(&yaml_ops.get_string_value(yaml, key, ""));
        Self {
            root_folder_game: path_at(ROOT_FOLDER_GAME_KEY),
            root_folder_docs: path_at(ROOT_FOLDER_DOCS_KEY),
            docs_folder_xse: path_at(DOCS_FOLDER_XSE_KEY),
        }
    }
}

/// Returns the Game Local document path for `game` inside `yaml_dir_data`
/// (the `CLASSIC Data` directory): `<yaml_dir_data>/CLASSIC {game} Local.yaml`.
///
/// `game` is used verbatim: unlike the shared game database, Fallout 4 VR
/// keeps its own `CLASSIC Fallout4VR Local.yaml`.
#[must_use]
pub fn game_local_yaml_path(yaml_dir_data: &Path, game: &str) -> PathBuf {
    yaml_dir_data.join(format!("CLASSIC {game} Local.yaml"))
}

/// Reads the Game Local facts for `game` from `yaml_dir_data`.
///
/// Fail-soft: a missing, unreadable, or malformed document yields
/// [`GameLocalFacts::default`] rather than an error, because these facts only
/// refine path discovery and must never block a scan. Reads directly from disk
/// and parses with stateless [`YamlOperations::parse_yaml`], so in-place edits
/// on disk are observed immediately without cache invalidation.
#[must_use]
pub fn read_game_local_facts(yaml_dir_data: &Path, game: &str) -> GameLocalFacts {
    std::fs::read_to_string(game_local_yaml_path(yaml_dir_data, game))
        .ok()
        .and_then(|content| YamlOperations::new().parse_yaml(&content).ok())
        .map(|yaml| GameLocalFacts::from_yaml(&yaml))
        .unwrap_or_default()
}

fn clean_path_value(value: &str) -> Option<PathBuf> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

#[cfg(test)]
#[path = "game_local_tests.rs"]
mod tests;
