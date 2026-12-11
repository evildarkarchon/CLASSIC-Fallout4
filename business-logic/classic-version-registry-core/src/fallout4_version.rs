use serde::{Deserialize, Serialize};

use crate::{GameVersion, VersionInfo, VersionRegistry, get_version_registry};

/// Fallout 4-specific version variants.
///
/// This enum represents the four main version variants of Fallout 4:
/// - Original (OG): Pre-Next-Gen update version (1.10.163)
/// - NextGen (NG): Next-Gen update version (1.10.984)
/// - AnniversaryEdition (AE): Anniversary Edition version (1.11.137+)
/// - Vr: Virtual Reality version (1.2.72)
///
/// Unlike `GameId` which treats VR as a separate game, this enum treats
/// VR as a version variant of Fallout 4, allowing unified handling of
/// game-specific logic with version-aware configuration.
///
/// **MANDATORY**: All version metadata is sourced from the [`crate::VersionRegistry`].
/// Methods like [`game_version()`](Self::game_version), [`xse_acronym()`](Self::xse_acronym),
/// and [`display_name()`](Self::display_name) delegate to the VersionRegistry for their data.
/// Look up the full [`VersionInfo`] directly with
/// `get_version_registry().get_by_id(version.registry_id())`.
///
/// # Examples
///
/// ```rust,no_run
/// use classic_version_registry_core::{Fallout4Version, get_version_registry};
///
/// let version = Fallout4Version::Vr;
/// assert!(version.is_vr());
///
/// // Get full VersionInfo from the registry
/// if let Some(info) = get_version_registry().get_by_id(version.registry_id()) {
///     println!("Display name: {}", info.display_name);
///     if let Some(addr_lib) = &info.address_library {
///         println!("Address Library: {}", addr_lib.filename);
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Fallout4Version {
    /// Original pre-Next-Gen version (1.10.163).
    #[default]
    Original,
    /// Next-Gen update version (1.10.984).
    NextGen,
    /// Anniversary Edition version (1.11.137+).
    AnniversaryEdition,
    /// Virtual Reality version (1.2.72).
    Vr,
}

impl Fallout4Version {
    /// Return the canonical registry key for this Fallout 4 version variant.
    #[must_use]
    pub const fn registry_id(&self) -> &'static str {
        match self {
            Self::Original => "FO4_OG",
            Self::NextGen => "FO4_NG",
            Self::AnniversaryEdition => "FO4_AE",
            Self::Vr => "FO4_VR",
        }
    }

    /// Get the full [`VersionInfo`] from a caller-selected registry snapshot,
    /// such as [`VersionRegistryScope::registry`](crate::VersionRegistryScope::registry).
    ///
    /// The result borrows from `registry`, so a scoped caller never reaches
    /// the default snapshot.
    #[must_use]
    pub fn version_info_in<'r>(&self, registry: &'r VersionRegistry) -> Option<&'r VersionInfo> {
        registry.get_by_id(self.registry_id())
    }

    /// Report whether this variant represents Fallout 4 VR.
    #[must_use]
    pub const fn is_vr(&self) -> bool {
        matches!(self, Self::Vr)
    }

    /// Report whether this variant is a non-VR Fallout 4 build.
    #[must_use]
    pub const fn is_standard(&self) -> bool {
        !self.is_vr()
    }

    /// Return the default executable name for this version family.
    #[must_use]
    pub const fn exe_name(&self) -> &'static str {
        if self.is_vr() {
            "Fallout4VR.exe"
        } else {
            "Fallout4.exe"
        }
    }

    /// Return the My Games documents folder name for this version family.
    #[must_use]
    pub const fn docs_folder_name(&self) -> &'static str {
        if self.is_vr() {
            "Fallout4VR"
        } else {
            "Fallout4"
        }
    }

    /// Return the Steam app ID associated with this version family.
    #[must_use]
    pub const fn steam_app_id(&self) -> u32 {
        if self.is_vr() { 611660 } else { 377160 }
    }

    /// Get the game version from the default version registry snapshot.
    #[must_use]
    pub fn game_version(&self) -> GameVersion {
        self.game_version_in(get_version_registry())
    }

    /// Get the game version from a caller-selected registry snapshot,
    /// or `0.0.0.0` when the snapshot has no entry for this variant.
    #[must_use]
    pub fn game_version_in(&self, registry: &VersionRegistry) -> GameVersion {
        self.version_info_in(registry)
            .map(|info| info.version)
            .unwrap_or_else(|| GameVersion::new(0, 0, 0, 0))
    }

    /// Return the canonical script extender acronym for this variant,
    /// read from the default version registry snapshot.
    #[must_use]
    pub fn xse_acronym(&self) -> &'static str {
        self.xse_acronym_in(get_version_registry())
    }

    /// Return the canonical script extender acronym for this variant, read
    /// from a caller-selected registry snapshot. Without registry XSE data
    /// the VR variant reports `F4SEVR` and every other variant `F4SE`.
    #[must_use]
    pub fn xse_acronym_in(&self, registry: &VersionRegistry) -> &'static str {
        self.version_info_in(registry)
            .and_then(|info| info.xse.as_ref())
            .map(|xse| match xse.acronym.as_str() {
                "F4SEVR" => "F4SEVR",
                _ => "F4SE",
            })
            .unwrap_or(if self.is_vr() { "F4SEVR" } else { "F4SE" })
    }

    /// Return a human-readable display name for this version variant,
    /// classified from the default version registry snapshot.
    #[must_use]
    pub fn display_name(&self) -> &'static str {
        self.display_name_in(get_version_registry())
    }

    /// Return a human-readable display name for this version variant,
    /// classified from a caller-selected registry snapshot's short name;
    /// `"Unknown"` when the snapshot has no recognizable entry.
    #[must_use]
    pub fn display_name_in(&self, registry: &VersionRegistry) -> &'static str {
        self.version_info_in(registry)
            .map(|info| match info.short_name.as_str() {
                "OG" => "Fallout 4 Original",
                "NG" => "Fallout 4 Next-Gen",
                "AE" => "Fallout 4 Anniversary Edition",
                "VR" => "Fallout 4 VR",
                _ => "Unknown",
            })
            .unwrap_or("Unknown")
    }

    /// Return the short registry-style code for this version variant.
    #[must_use]
    pub fn short_name(&self) -> &'static str {
        match self {
            Self::Original => "OG",
            Self::NextGen => "NG",
            Self::AnniversaryEdition => "AE",
            Self::Vr => "VR",
        }
    }

    /// Return the stable enum identifier for serialization and CLI usage.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::NextGen => "NextGen",
            Self::AnniversaryEdition => "AnniversaryEdition",
            Self::Vr => "VR",
        }
    }

    /// Return all supported Fallout 4 version variants in a stable order.
    #[must_use]
    pub const fn all() -> [Self; 4] {
        [
            Self::Original,
            Self::NextGen,
            Self::AnniversaryEdition,
            Self::Vr,
        ]
    }
}

impl std::fmt::Display for Fallout4Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

impl std::str::FromStr for Fallout4Version {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.to_lowercase();
        match lower.as_str() {
            "original" | "og" | "1.10.163" => Ok(Self::Original),
            "nextgen" | "next-gen" | "ng" | "1.10.984" => Ok(Self::NextGen),
            "anniversaryedition" | "anniversary-edition" | "anniversary" | "ae" => {
                Ok(Self::AnniversaryEdition)
            }
            "vr" | "1.2.72" => Ok(Self::Vr),
            "auto" => Ok(Self::default()),
            _ if lower.starts_with("1.11.") => Ok(Self::AnniversaryEdition),
            _ => Err(format!("Unknown Fallout 4 version: {s}")),
        }
    }
}

#[cfg(test)]
#[path = "fallout4_version_tests.rs"]
mod tests;
