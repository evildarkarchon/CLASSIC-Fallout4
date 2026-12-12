//! `CLASSIC Main.yaml` help popup text extraction on top of the shippable loader.

use super::loader::{
    LoadSource, LoadedShippable, ShippableFile, YamlLoadError, load_shippable_yaml,
    load_shippable_yaml_with_env,
};
use super::main_version::{load_main_yaml_from_bundled_only, main_yaml_file_with_bundled_dir};
use crate::client_schemas;
use std::path::{Path, PathBuf};
use thiserror::Error;
use yaml_rust2::Yaml;

/// Errors from [`load_help_popup_main`] / [`load_help_popup_main_with_bundled_dir`].
///
/// `Load` wraps the generic shippable-loader error for missing files, parse
/// failures, and schema-compatibility rejections. The `Help*` variants cover
/// post-schema-gate structural problems on `CLASSIC_Interface.help_popup_main`.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum MainYamlHelpError {
    /// Underlying shippable loader failure (missing, parse, or schema gate).
    #[error(transparent)]
    Load(#[from] YamlLoadError),

    /// `CLASSIC_Interface.help_popup_main` is absent, explicitly `null`, or
    /// the `CLASSIC_Interface` section itself is missing.
    #[error(
        "CLASSIC_Interface.help_popup_main is missing from `{}`",
        source_path.display()
    )]
    HelpKeyMissing {
        /// Path of the loaded candidate (cache or bundled).
        source_path: PathBuf,
    },

    /// `CLASSIC_Interface.help_popup_main` is present but empty or whitespace-only.
    #[error(
        "CLASSIC_Interface.help_popup_main is empty in `{}`",
        source_path.display()
    )]
    HelpEmpty {
        /// Path of the loaded candidate (cache or bundled).
        source_path: PathBuf,
    },

    /// `CLASSIC_Interface` is not a mapping or `help_popup_main` is not a YAML
    /// scalar string.
    #[error(
        "CLASSIC_Interface.help_popup_main has a non-string value in `{}`",
        source_path.display()
    )]
    HelpNotString {
        /// Path of the loaded candidate (cache or bundled).
        source_path: PathBuf,
    },
}

/// Load `CLASSIC Main.yaml` with [`client_schemas::MAIN_YAML`] schema gating
/// and return the trimmed `CLASSIC_Interface.help_popup_main` text.
///
/// Honors Installed YAML Data precedence (updated cache → bundled), matching
/// [`crate::load_main_yaml_version`].
pub async fn load_help_popup_main() -> Result<String, MainYamlHelpError> {
    load_help_popup_main_with_bundled_dir(None).await
}

/// Variant of [`load_help_popup_main`] that accepts an explicit install-tree
/// directory containing `CLASSIC Main.yaml` (e.g. `<install>/CLASSIC Data/databases`).
///
/// Passing `None` keeps the default relative bundled path resolved against the
/// process working directory. When a schema-compatible cache copy is missing or
/// structurally invalid for `CLASSIC_Interface.help_popup_main`, this retries
/// the bundled copy without deleting the rejected cache file.
pub async fn load_help_popup_main_with_bundled_dir(
    bundled_dir: Option<&Path>,
) -> Result<String, MainYamlHelpError> {
    let file = main_yaml_file_with_bundled_dir(bundled_dir);
    let loaded = load_shippable_yaml(file.clone(), &client_schemas::MAIN_YAML).await?;
    resolve_help_popup_main_with_bundled_fallback(loaded, &file).await
}

/// Env-injectable variant used by tests and tooling to redirect cache-dir
/// resolution without mutating process environment variables.
pub async fn load_help_popup_main_with_env<F>(
    bundled_dir: Option<&Path>,
    env: F,
) -> Result<String, MainYamlHelpError>
where
    F: Fn(&str) -> Option<String>,
{
    let file = main_yaml_file_with_bundled_dir(bundled_dir);
    let loaded =
        load_shippable_yaml_with_env(file.clone(), &client_schemas::MAIN_YAML, env).await?;
    resolve_help_popup_main_with_bundled_fallback(loaded, &file).await
}

async fn resolve_help_popup_main_with_bundled_fallback(
    loaded: LoadedShippable,
    file: &ShippableFile,
) -> Result<String, MainYamlHelpError> {
    let cache_sourced = matches!(loaded.source, LoadSource::Cache(_));
    match extract_help_popup_main(&loaded) {
        Ok(help_text) => Ok(help_text),
        Err(err) if cache_sourced && is_structural_help_error(&err) => {
            let cache_path = match &loaded.source {
                LoadSource::Cache(path) => path.display().to_string(),
                LoadSource::Bundled(_) => {
                    unreachable!("cache_sourced guard guarantees LoadSource::Cache on this branch")
                }
            };
            log::warn!(
                "cache copy `{}` is schema-compatible but structurally unusable \
                 for `CLASSIC_Interface.help_popup_main`: {}; retrying bundled candidate",
                cache_path,
                err,
            );
            let bundled_only = load_main_yaml_from_bundled_only(file).await?;
            extract_help_popup_main(&bundled_only)
        }
        Err(err) => Err(err),
    }
}

fn is_structural_help_error(err: &MainYamlHelpError) -> bool {
    matches!(
        err,
        MainYamlHelpError::HelpKeyMissing { .. }
            | MainYamlHelpError::HelpEmpty { .. }
            | MainYamlHelpError::HelpNotString { .. }
    )
}

fn extract_help_popup_main(loaded: &LoadedShippable) -> Result<String, MainYamlHelpError> {
    let source_path: PathBuf = match &loaded.source {
        LoadSource::Cache(path) | LoadSource::Bundled(path) => path.clone(),
    };

    let Some(root) = loaded.yaml.as_hash() else {
        return Err(MainYamlHelpError::HelpKeyMissing { source_path });
    };

    let Some(classic_interface) = root
        .iter()
        .find_map(|(k, v)| (k.as_str() == Some("CLASSIC_Interface")).then_some(v))
    else {
        return Err(MainYamlHelpError::HelpKeyMissing { source_path });
    };

    let Yaml::Hash(classic_interface_map) = classic_interface else {
        return Err(MainYamlHelpError::HelpNotString { source_path });
    };

    let Some(help_node) = classic_interface_map
        .iter()
        .find_map(|(k, v)| (k.as_str() == Some("help_popup_main")).then_some(v))
    else {
        return Err(MainYamlHelpError::HelpKeyMissing { source_path });
    };

    let raw = match help_node {
        Yaml::String(text) => text.as_str(),
        Yaml::Null | Yaml::BadValue => {
            return Err(MainYamlHelpError::HelpKeyMissing { source_path });
        }
        _ => {
            return Err(MainYamlHelpError::HelpNotString { source_path });
        }
    };

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MainYamlHelpError::HelpEmpty { source_path });
    }

    Ok(trimmed.to_string())
}

#[cfg(test)]
#[path = "main_help_tests.rs"]
mod tests;
