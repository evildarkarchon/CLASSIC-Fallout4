//! Internal Script Extender (XSE) type metadata and PE version detection.
//!
//! Absorbed from the retired `classic-xse-core` crate. Only [`XseLogError`]
//! crosses the crate boundary publicly (for `classic-scan-launch`); all loader
//! metadata and binary version checks stay internal to Game Setup Intake and
//! XSE Folder resolution.

use classic_shared_core::GameId;
use classic_shared_core::version::pe_version::extract_pe_version;
use semver::Version;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use thiserror::Error;

/// Internal XSE binary detection errors.
#[derive(Error, Debug)]
pub(crate) enum XseError {
    /// XSE binary not found.
    #[error("XSE not found at: {0}")]
    NotFound(PathBuf),

    /// Invalid XSE type.
    #[error("Invalid XSE type: {0}")]
    InvalidType(String),

    /// Version detection failed.
    #[error("Failed to detect XSE version: {0}")]
    VersionDetectionFailed(String),
}

pub(crate) type XseResult<T> = Result<T, XseError>;

/// Operational failure while locating an XSE log.
///
/// Absence is never an error: a missing XSE Folder or log is reported as
/// `Ok(None)` by the XSE log resolvers. This error means the candidate log
/// could not be inspected at all (for example, access was denied or the path
/// is not a valid file name), so the caller cannot tell whether it exists.
#[derive(Error, Debug)]
pub enum XseLogError {
    /// Inspecting the candidate log failed for a reason other than absence.
    #[error("cannot inspect XSE log {}: {source}", path.display())]
    Inspect {
        /// The candidate log path that could not be inspected.
        path: PathBuf,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// Script Extender type enumeration for supported Bethesda games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum XseType {
    F4se,
    F4seVr,
    Skse,
    Skse64,
    SkseVr,
    Sfse,
}

impl XseType {
    #[must_use]
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::F4se => "F4SE",
            Self::F4seVr => "F4SEVR",
            Self::Skse => "SKSE",
            Self::Skse64 => "SKSE64",
            Self::SkseVr => "SKSEVR",
            Self::Sfse => "SFSE",
        }
    }

    #[must_use]
    pub(crate) fn from_game_id(game_id: GameId) -> Self {
        match game_id {
            GameId::Fallout4 => Self::F4se,
            GameId::Fallout4VR => Self::F4seVr,
            GameId::Skyrim => Self::Skse64,
            GameId::Starfield => Self::Sfse,
        }
    }

    #[must_use]
    pub(crate) fn loader_name(self) -> &'static str {
        match self {
            Self::F4se => "f4se_loader.exe",
            Self::F4seVr => "f4sevr_loader.exe",
            Self::Skse => "skse_loader.exe",
            Self::Skse64 => "skse64_loader.exe",
            Self::SkseVr => "sksevr_loader.exe",
            Self::Sfse => "sfse_loader.exe",
        }
    }

    #[must_use]
    pub(crate) fn dll_prefix(self) -> &'static str {
        match self {
            Self::F4se => "f4se_",
            Self::F4seVr => "f4sevr_",
            Self::Skse => "skse_",
            Self::Skse64 => "skse64_",
            Self::SkseVr => "sksevr_",
            Self::Sfse => "sfse_",
        }
    }

    #[must_use]
    pub(crate) fn runtime_dll_name(self, major: u32, minor: u32, patch: u32) -> String {
        format!("{}{major}_{minor}_{patch}.dll", self.dll_prefix())
    }
}

impl FromStr for XseType {
    type Err = XseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_uppercase().as_str() {
            "F4SE" => Ok(Self::F4se),
            "F4SEVR" => Ok(Self::F4seVr),
            "SKSE" => Ok(Self::Skse),
            "SKSE64" => Ok(Self::Skse64),
            "SKSEVR" => Ok(Self::SkseVr),
            "SFSE" => Ok(Self::Sfse),
            _ => Err(XseError::InvalidType(s.to_string())),
        }
    }
}

/// XSE installation information for a game directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct XseInfo {
    pub(crate) xse_type: XseType,
    pub(crate) path: PathBuf,
    pub(crate) version: Option<Version>,
    pub(crate) installed: bool,
}

impl XseInfo {
    #[must_use]
    pub(crate) fn new(xse_type: XseType, path: PathBuf) -> Self {
        Self {
            xse_type,
            path,
            version: None,
            installed: false,
        }
    }

    pub(crate) fn check_installed(&self) -> bool {
        let loader_path = self.loader_path();
        loader_path.exists() && loader_path.is_file()
    }

    #[must_use]
    pub(crate) fn loader_path(&self) -> PathBuf {
        self.path.join(self.xse_type.loader_name())
    }
}

/// Detect the XSE version from its loader executable's embedded PE version resource.
pub(crate) fn detect_xse_version(loader_path: &Path, xse_type: XseType) -> XseResult<Version> {
    read_xse_binary_version(loader_path, xse_type)
}

/// Detect the XSE version of a runtime DLL from its embedded PE version resource.
pub(crate) fn detect_xse_runtime_dll_version(
    dll_path: &Path,
    xse_type: XseType,
) -> XseResult<Version> {
    read_xse_binary_version(dll_path, xse_type)
}

fn read_xse_binary_version(path: &Path, xse_type: XseType) -> XseResult<Version> {
    if !path.exists() {
        return Err(XseError::NotFound(path.to_path_buf()));
    }

    extract_pe_version(path)
        .map(xse_version_from_file_version)
        .map_err(|error| {
            XseError::VersionDetectionFailed(format!(
                "Could not read {} version from {}: {error}",
                xse_type.as_str(),
                path.display()
            ))
        })
}

fn xse_version_from_file_version(file_version: (u16, u16, u16, u16)) -> Version {
    let (_placeholder, major, minor, beta) = file_version;
    Version::new(u64::from(major), u64::from(minor), u64::from(beta))
}

#[must_use]
pub(crate) fn is_xse_installed(game_path: &Path, xse_type: XseType) -> bool {
    let loader_path = game_path.join(xse_type.loader_name());
    loader_path.exists() && loader_path.is_file()
}

#[must_use]
pub(crate) fn get_xse_info(game_path: &Path, xse_type: XseType) -> XseInfo {
    let mut info = XseInfo::new(xse_type, game_path.to_path_buf());
    info.installed = info.check_installed();

    if info.installed
        && let Ok(version) = detect_xse_version(&info.loader_path(), xse_type)
    {
        info.version = Some(version);
    }

    info
}

/// Return the on-disk folder name a Script Extender uses, given its Version
/// Registry XSE acronym.
///
/// Fallout 4 VR's `F4SEVR` keeps its own loader identity but uses the shared
/// `F4SE` folder for both crash logs and `Data/F4SE/Plugins`.
#[must_use]
pub(crate) fn xse_folder_name(acronym: &str) -> &str {
    match acronym.trim() {
        "F4SEVR" => "F4SE",
        folder => folder,
    }
}

#[cfg(test)]
#[path = "xse_tests.rs"]
mod tests;
