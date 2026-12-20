//! Documents path detection (cached path, Windows registry, or Linux Proton / `.local/share`).

use super::{DocsPathError, DocsPathResult};
use std::path::{Path, PathBuf};

/// Documents path finder with multi-strategy detection.
#[derive(Debug, Clone)]
pub(crate) struct DocsPathFinder {
    relative_path: String,
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    steam_app_id: Option<u32>,
}

impl DocsPathFinder {
    pub(crate) fn new(relative_path: impl Into<String>) -> Self {
        Self {
            relative_path: relative_path.into(),
            steam_app_id: None,
        }
    }

    #[must_use]
    pub(crate) fn with_steam_app_id(mut self, app_id: u32) -> Self {
        self.steam_app_id = Some(app_id);
        self
    }

    pub(crate) fn find_docs_path(&self, cached_path: Option<&str>) -> DocsPathResult<PathBuf> {
        if let Some(cached) = cached_path {
            let cached_path = PathBuf::from(cached);
            if self.validate_docs_path(&cached_path).is_ok() {
                return Ok(cached_path);
            }
        }

        #[cfg(target_os = "windows")]
        {
            if let Ok(docs_path) = self.find_docs_path_windows() {
                return Ok(docs_path);
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            if let Ok(docs_path) = self.find_docs_path_linux() {
                return Ok(docs_path);
            }
        }

        Err(DocsPathError::NotFound)
    }

    #[cfg(target_os = "windows")]
    fn find_docs_path_windows(&self) -> DocsPathResult<PathBuf> {
        let docs_base = super::windows::get_documents_path()
            .map_err(|e| DocsPathError::RegistryError(e.to_string()))?;

        let docs_path = docs_base.join(&self.relative_path);
        self.validate_docs_path(&docs_path)?;
        Ok(docs_path)
    }

    #[cfg(not(target_os = "windows"))]
    fn find_docs_path_linux(&self) -> DocsPathResult<PathBuf> {
        let home = super::linux::get_home_directory()?;

        let steam_library = match self.steam_app_id {
            Some(app_id) => super::linux::parse_steam_library_vdf(app_id),
            None => Err(DocsPathError::NotFound),
        };

        self.find_docs_path_linux_with(&home, steam_library)
    }

    #[cfg_attr(target_os = "windows", allow(dead_code))]
    pub(crate) fn find_docs_path_linux_with(
        &self,
        home: &Path,
        steam_library: DocsPathResult<PathBuf>,
    ) -> DocsPathResult<PathBuf> {
        if let Some(app_id) = self.steam_app_id
            && let Ok(steam_library) = steam_library
        {
            let proton_docs_path = super::linux::construct_proton_docs_path(
                &steam_library,
                app_id,
                &self.relative_path,
            );

            if self.validate_docs_path(&proton_docs_path).is_ok() {
                return Ok(proton_docs_path);
            }
        }

        let local_share_path = home.join(".local/share").join(&self.relative_path);
        self.validate_docs_path(&local_share_path)?;
        Ok(local_share_path)
    }

    pub(crate) fn validate_docs_path(&self, path: &Path) -> DocsPathResult<()> {
        if !path.exists() {
            return Err(DocsPathError::PathError(
                classic_shared_core::path_core::PathError::NotFound(path.to_path_buf()),
            ));
        }

        if !path.is_dir() {
            return Err(DocsPathError::PathError(
                classic_shared_core::path_core::PathError::NotADirectory(path.to_path_buf()),
            ));
        }

        Ok(())
    }
}

#[cfg(test)]
#[path = "docs_path_tests.rs"]
mod tests;
