//! Deterministic loading of caller-selected YAML Data files.

use crate::client_schemas;
use crate::yamldata::{
    YamlDataCore, parse_and_merge_yaml_content, parse_game_yaml_strict, parse_ignore_yaml_strict,
    parse_main_yaml_strict,
};
use classic_shared_core::GameId;
use classic_shared_core::yaml::{
    Compatibility, SchemaCompat, extract_schema_version, schema_compat_check,
};
use classic_version_registry_core::VersionRegistry;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;
use yaml_rust2::Yaml;

/// The supported game-data role selected by a typed game identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameDataRole {
    /// The shared Fallout 4 YAML Data role used by flat-screen and VR editions.
    Fallout4,
}

/// The role of one file in an explicit YAML Data request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplicitYamlDataRole {
    /// Global Main YAML Data.
    Main,
    /// Game-specific YAML Data.
    Game,
    /// User-local Ignore YAML Data.
    LocalIgnore,
}

impl std::fmt::Display for ExplicitYamlDataRole {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Main => formatter.write_str("Main"),
            Self::Game => formatter.write_str("game"),
            Self::LocalIgnore => formatter.write_str("Local Ignore"),
        }
    }
}

/// Exact caller-selected files and typed game facts for deterministic loading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplicitYamlDataRequest {
    /// Exact Main YAML Data file to read.
    pub main_path: PathBuf,
    /// Exact game YAML Data file to read.
    pub game_path: PathBuf,
    /// Exact Local Ignore YAML Data file to read.
    pub ignore_path: PathBuf,
    /// Typed game identity that determines the registered game-data role.
    pub game: GameId,
    /// Existing game-version mode used only for Version Registry metadata selection.
    pub selected_game_version: String,
}

/// Content identity calculated from the exact bytes retained by a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlDataContentIdentity {
    sha256: [u8; 32],
    byte_len: u64,
}

impl YamlDataContentIdentity {
    /// Calculate the canonical identity for an exact byte sequence.
    ///
    /// This constructor is also used by contract adapters to preserve recovery receipts without
    /// reopening mutable filesystem paths.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self {
            sha256: Sha256::digest(bytes).into(),
            byte_len: bytes.len() as u64,
        }
    }

    /// Return the lowercase hexadecimal SHA-256 digest.
    #[must_use]
    pub fn sha256_hex(&self) -> String {
        let mut encoded = String::with_capacity(64);
        for byte in self.sha256 {
            use std::fmt::Write as _;
            write!(&mut encoded, "{byte:02x}").expect("writing to a String cannot fail");
        }
        encoded
    }

    /// Return the number of retained bytes represented by this identity.
    #[must_use]
    pub const fn byte_len(&self) -> u64 {
        self.byte_len
    }
}

#[derive(Debug)]
struct OwnedExplicitYamlFile {
    bytes: Box<[u8]>,
    identity: YamlDataContentIdentity,
}

impl OwnedExplicitYamlFile {
    fn new(bytes: Vec<u8>) -> Self {
        let identity = YamlDataContentIdentity::from_bytes(&bytes);
        Self {
            bytes: bytes.into_boxed_slice(),
            identity,
        }
    }

    fn utf8<'a>(
        &'a self,
        role: ExplicitYamlDataRole,
        path: &Path,
    ) -> Result<&'a str, ExplicitYamlDataLoadError> {
        std::str::from_utf8(&self.bytes).map_err(|source| ExplicitYamlDataLoadError::InvalidUtf8 {
            role,
            path: path.to_path_buf(),
            source,
        })
    }
}

/// Immutable parsed YAML Data plus identities backed by the exact retained file bytes.
#[derive(Debug)]
pub struct ExplicitYamlDataSnapshot {
    yaml_data: YamlDataCore,
    version_registry: Arc<VersionRegistry>,
    requested_game: GameId,
    game_data_role: GameDataRole,
    main: OwnedExplicitYamlFile,
    game_file: OwnedExplicitYamlFile,
    ignore: OwnedExplicitYamlFile,
}

impl ExplicitYamlDataSnapshot {
    /// Return the parsed YAML Data derived from the retained bytes.
    #[must_use]
    pub const fn yaml_data(&self) -> &YamlDataCore {
        &self.yaml_data
    }

    /// Return the immutable Version Registry derived from the retained Main bytes
    /// (or compile-time embedded defaults when the Main YAML omitted `Version_Registry`).
    #[must_use]
    pub const fn version_registry(&self) -> &Arc<VersionRegistry> {
        &self.version_registry
    }

    /// Return the caller's typed game identity.
    #[must_use]
    pub const fn game(&self) -> GameId {
        self.requested_game
    }

    /// Return the registered game-data role used for parsing and validation.
    #[must_use]
    pub const fn game_data_role(&self) -> GameDataRole {
        self.game_data_role
    }

    /// Return the identity of the retained Main bytes.
    #[must_use]
    pub const fn main_identity(&self) -> &YamlDataContentIdentity {
        &self.main.identity
    }

    /// Return the identity of the retained game bytes.
    #[must_use]
    pub const fn game_identity(&self) -> &YamlDataContentIdentity {
        &self.game_file.identity
    }

    /// Return the identity of the retained Local Ignore bytes.
    #[must_use]
    pub const fn ignore_identity(&self) -> &YamlDataContentIdentity {
        &self.ignore.identity
    }
}

/// Failures from deterministic explicit YAML Data loading.
#[derive(Debug, Error)]
pub enum ExplicitYamlDataLoadError {
    /// The typed game has no registered YAML Data role in this client.
    #[error("unsupported game for explicit YAML Data loading: {game}")]
    UnsupportedGame {
        /// Unsupported typed game identity.
        game: GameId,
    },
    /// One explicitly identified file could not be read.
    #[error("failed to read explicit {role} YAML Data `{}`: {source}", path.display())]
    Read {
        /// Role whose file failed.
        role: ExplicitYamlDataRole,
        /// Exact caller-selected path.
        path: PathBuf,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// One explicitly identified file was not valid UTF-8.
    #[error("explicit {role} YAML Data `{}` is not UTF-8: {source}", path.display())]
    InvalidUtf8 {
        /// Role whose bytes failed UTF-8 decoding.
        role: ExplicitYamlDataRole,
        /// Exact caller-selected path.
        path: PathBuf,
        /// Underlying UTF-8 failure.
        #[source]
        source: std::str::Utf8Error,
    },
    /// One explicitly identified file could not be parsed as a YAML document.
    #[error("failed to parse explicit {role} YAML Data `{}`: {message}", path.display())]
    Parse {
        /// Role whose file failed parsing.
        role: ExplicitYamlDataRole,
        /// Exact caller-selected path.
        path: PathBuf,
        /// Parser failure details.
        message: String,
    },
    /// A file parsed as YAML but did not satisfy its role contract.
    #[error("explicit {role} YAML Data `{}` is invalid: {reason}", path.display())]
    InvalidRoleData {
        /// Role whose contract failed.
        role: ExplicitYamlDataRole,
        /// Exact caller-selected path.
        path: PathBuf,
        /// Stable human-readable validation reason.
        reason: String,
    },
}

/// Read, validate, identify, and retain exactly the three caller-selected YAML Data files.
///
/// This operation never resolves installation paths or cache state and never generates,
/// repairs, resets, backs up, or falls back from any selected file.
pub async fn load_explicit_yaml_data(
    request: ExplicitYamlDataRequest,
) -> Result<ExplicitYamlDataSnapshot, ExplicitYamlDataLoadError> {
    let game_data_role = game_data_role(request.game)?;

    // Each path is read exactly once; every later operation borrows these owned bytes.
    let (main_bytes, game_bytes, ignore_bytes) = tokio::join!(
        read_role_file(ExplicitYamlDataRole::Main, &request.main_path),
        read_role_file(ExplicitYamlDataRole::Game, &request.game_path),
        read_role_file(ExplicitYamlDataRole::LocalIgnore, &request.ignore_path),
    );
    let main = OwnedExplicitYamlFile::new(main_bytes?);
    let game_file = OwnedExplicitYamlFile::new(game_bytes?);
    let ignore = OwnedExplicitYamlFile::new(ignore_bytes?);

    let main_content = main.utf8(ExplicitYamlDataRole::Main, &request.main_path)?;
    let game_content = game_file.utf8(ExplicitYamlDataRole::Game, &request.game_path)?;
    let ignore_content = ignore.utf8(ExplicitYamlDataRole::LocalIgnore, &request.ignore_path)?;
    let main_yaml = parse_role_content(
        ExplicitYamlDataRole::Main,
        &request.main_path,
        "main YAML",
        "Main YAML",
        main_content,
    )?;
    let game_yaml = parse_role_content(
        ExplicitYamlDataRole::Game,
        &request.game_path,
        "game YAML",
        "Game YAML",
        game_content,
    )?;
    let ignore_yaml = parse_role_content(
        ExplicitYamlDataRole::LocalIgnore,
        &request.ignore_path,
        "ignore YAML",
        "Ignore YAML",
        ignore_content,
    )?;

    validate_shippable_role(
        &main_yaml,
        client_schemas::MAIN_YAML,
        ExplicitYamlDataRole::Main,
        &request.main_path,
    )?;
    validate_shippable_role(
        &game_yaml,
        client_schemas::GAME_FALLOUT4_YAML,
        ExplicitYamlDataRole::Game,
        &request.game_path,
    )?;
    let parsed_main = parse_main_yaml_strict(&main_yaml).map_err(|reason| {
        ExplicitYamlDataLoadError::InvalidRoleData {
            role: ExplicitYamlDataRole::Main,
            path: request.main_path.clone(),
            reason,
        }
    })?;
    let parsed_game = parse_game_yaml_strict(&game_yaml).map_err(|reason| {
        ExplicitYamlDataLoadError::InvalidRoleData {
            role: ExplicitYamlDataRole::Game,
            path: request.game_path.clone(),
            reason,
        }
    })?;
    let parsed_ignore = parse_ignore_yaml_strict(&ignore_yaml, game_data_key(game_data_role))
        .map_err(|reason| ExplicitYamlDataLoadError::InvalidRoleData {
            role: ExplicitYamlDataRole::LocalIgnore,
            path: request.ignore_path.clone(),
            reason,
        })?;

    let version_registry = parsed_main
        .version_registry
        .clone()
        .unwrap_or_else(VersionRegistry::embedded_arc);
    let yaml_data = YamlDataCore::from_parsed(
        &parsed_main,
        &parsed_game,
        &parsed_ignore,
        game_data_key(game_data_role),
        &request.selected_game_version,
        &version_registry,
    );

    Ok(ExplicitYamlDataSnapshot {
        yaml_data,
        version_registry,
        requested_game: request.game,
        game_data_role,
        main,
        game_file,
        ignore,
    })
}

fn parse_role_content(
    role: ExplicitYamlDataRole,
    path: &Path,
    parse_label: &str,
    empty_label: &str,
    content: &str,
) -> Result<Yaml, ExplicitYamlDataLoadError> {
    parse_and_merge_yaml_content(parse_label, empty_label, content).map_err(|source| {
        ExplicitYamlDataLoadError::Parse {
            role,
            path: path.to_path_buf(),
            message: source.to_string(),
        }
    })
}

async fn read_role_file(
    role: ExplicitYamlDataRole,
    path: &Path,
) -> Result<Vec<u8>, ExplicitYamlDataLoadError> {
    tokio::fs::read(path)
        .await
        .map_err(|source| ExplicitYamlDataLoadError::Read {
            role,
            path: path.to_path_buf(),
            source,
        })
}

pub(crate) const fn registered_game_data_role(game: GameId) -> Option<GameDataRole> {
    match game {
        GameId::Fallout4 | GameId::Fallout4VR => Some(GameDataRole::Fallout4),
        GameId::Skyrim | GameId::Starfield => None,
    }
}

fn game_data_role(game: GameId) -> Result<GameDataRole, ExplicitYamlDataLoadError> {
    registered_game_data_role(game).ok_or(ExplicitYamlDataLoadError::UnsupportedGame { game })
}

pub(crate) const fn game_data_key(role: GameDataRole) -> &'static str {
    match role {
        GameDataRole::Fallout4 => "Fallout4",
    }
}

fn validate_shippable_role(
    yaml: &Yaml,
    accepted: SchemaCompat,
    role: ExplicitYamlDataRole,
    path: &Path,
) -> Result<(), ExplicitYamlDataLoadError> {
    let version = extract_schema_version(yaml).map_err(|source| {
        ExplicitYamlDataLoadError::InvalidRoleData {
            role,
            path: path.to_path_buf(),
            reason: source.to_string(),
        }
    })?;
    match schema_compat_check(&version, &accepted) {
        Compatibility::Compatible => Ok(()),
        incompatible => Err(ExplicitYamlDataLoadError::InvalidRoleData {
            role,
            path: path.to_path_buf(),
            reason: format!("incompatible schema version {version}: {incompatible:?}"),
        }),
    }
}

#[rustfmt::skip]
#[cfg(test)] #[path = "explicit_yaml_data_tests.rs"] mod tests;
