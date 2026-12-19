//! Snapshot-only Crash Log Scan Intake preparation.
//!
//! This private leaf module owns the pre-analysis readiness decisions that
//! combine an already-selected [`InstalledYamlDataSnapshot`], scan options,
//! typed scan facts, FormID database path resolution, and Unsolved Logs
//! Destination validation into a [`ScanReadyAnalysis`] payload for
//! [`super::executor::ScanRunExecutor`].
//!
//! Selection of Installed YAML Data is owned exclusively by
//! `classic_config_core::load_installed_yaml_data`; intake never opens or
//! parses YAML files itself.

use super::types::CrashLogScanFacts;
use crate::crashgen_registry::{CrashgenEntry, CrashgenRegistry};
use crate::error::{Result, ScanLogError};
use classic_config_core::{
    CoreModEntry, CrashgenEntryRaw, InstalledYamlDataSnapshot, ModConflictEntry, ModSolutionEntry,
    SuspectErrorRule, SuspectStackRule, YamlDataCore,
};
use classic_version_registry_core::{VersionInfo, VersionRegistry};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// User-selected scan options that affect analysis readiness.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CrashLogScanOptions {
    /// Whether FormID values should be looked up through the optional database pool.
    pub show_formid_values: bool,
    /// Whether FCX mode should include extra settings diagnostics.
    pub fcx_mode: bool,
    /// Whether simplify-log removal should be enabled during line preprocessing.
    pub simplify_logs: bool,
}

impl CrashLogScanOptions {
    /// Creates scan options from caller-facing flags.
    ///
    /// These flags map directly onto `AnalysisConfig` booleans; intake only adds
    /// the readiness data those flags imply.
    #[must_use]
    pub const fn new(show_formid_values: bool, fcx_mode: bool, simplify_logs: bool) -> Self {
        Self {
            show_formid_values,
            fcx_mode,
            simplify_logs,
        }
    }
}

/// Path roots derived from the installation root for non-YAML sidecar paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct CrashLogScanIntakePaths {
    /// Root directory containing the canonical backup and Simplified Logs layout.
    pub(super) yaml_dir_root: PathBuf,
    /// `CLASSIC Data` directory containing shippable FormID databases.
    pub(super) yaml_dir_data: PathBuf,
}

impl CrashLogScanIntakePaths {
    /// Creates intake path roots from the installation root and `CLASSIC Data` directory.
    #[must_use]
    pub(super) fn new(
        yaml_dir_root: impl Into<PathBuf>,
        yaml_dir_data: impl Into<PathBuf>,
    ) -> Self {
        Self {
            yaml_dir_root: yaml_dir_root.into(),
            yaml_dir_data: yaml_dir_data.into(),
        }
    }

    pub(super) fn canonical_unsolved_logs_destination(&self) -> PathBuf {
        self.yaml_dir_root
            .join("CLASSIC Backup")
            .join("Unsolved Logs")
    }
}

/// FormID database readiness selected during intake.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FormIdReadiness {
    /// Whether callers requested DB-backed FormID values.
    pub(super) enabled: bool,
    /// Ordered candidate database paths to initialize when `enabled` is true.
    pub(super) database_paths: Vec<PathBuf>,
}

impl FormIdReadiness {
    /// Returns whether DB-backed FormID lookup was requested for this scan.
    #[must_use]
    pub(super) const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Returns the selected FormID database paths in initialization order.
    #[must_use]
    pub(super) fn database_paths(&self) -> &[PathBuf] {
        &self.database_paths
    }
}

/// Prepared per-run analysis configuration derived from Installed YAML Data and Version Registry.
#[derive(Clone)]
pub(super) struct AnalysisConfig {
    /// Game name (e.g., "Fallout4")
    pub(super) game: String,

    /// Registry-backed selected version metadata, if available.
    pub(super) selected_version: Option<VersionInfo>,

    /// Immutable Version Registry snapshot owned by the enclosing scan's Installed YAML Data.
    pub(super) version_registry: Arc<VersionRegistry>,

    /// Crashgen name (e.g., "Buffout 4")
    pub(super) crashgen_name: String,

    /// Latest crashgen version (OG/non-VR)
    pub(super) crashgen_latest: String,

    /// Game version
    pub(super) game_version: String,

    /// Game version for VR variant (if applicable)
    pub(super) game_version_vr: String,

    /// Bare SemVer string sourced from `CLASSIC_Info.version` in `CLASSIC Main.yaml`
    /// (e.g., "v8.0.0"). Display-decorated forms like "CLASSIC v8.0.0" are constructed
    /// by private Autoscan Report Assembly at format time.
    pub(super) classic_version: String,

    /// Ignore lists (plugins, records, general)
    pub(super) ignore_plugins: Vec<String>,
    /// Records to ignore during analysis (e.g., FormIDs, record types)
    pub(super) ignore_records: Vec<String>,
    /// User-configured Local Ignore YAML Data entries (`CLASSIC Ignore.yaml`) applied
    /// to Plugin Evidence and Mod Guidance analysis (blank entries are dropped).
    pub(super) ignore_list: Vec<String>,

    /// Whether to show FormID values in reports (requires FormID lookup)
    pub(super) show_formid_values: bool,

    /// Whether FCX mode is enabled
    pub(super) fcx_mode: bool,

    /// Whether to simplify logs by removing specified strings
    pub(super) simplify_logs: bool,

    /// List of strings to remove from crash logs when simplify_logs is enabled
    pub(super) remove_list: Vec<String>,

    /// Authored notice rendered when a Crash Log's plugin list shows the `[FF]`
    /// plugin-limit index for a game version where that index means the limit was hit.
    /// Empty disables the notice.
    pub(super) plugin_limit_notice: String,

    /// Structured main-error suspect rules.
    pub(super) suspect_error_rules: Vec<SuspectErrorRule>,
    /// Structured stack suspect rules.
    pub(super) suspect_stack_rules: Vec<SuspectStackRule>,

    /// Structured core / important mod entries for recommended-mod checks
    pub(super) mods_core: Vec<CoreModEntry>,
    /// Structured frequently problematic mods database for crash analysis.
    pub(super) mods_freq: Vec<ModSolutionEntry>,
    /// Mod conflict entries for compatibility analysis
    pub(super) mods_conf: Vec<ModConflictEntry>,
    /// Structured mod solution entries for fixes and workarounds.
    pub(super) mods_solu: Vec<ModSolutionEntry>,
    /// Named records list for NamedRecordFindingAnalyzer
    pub(super) classic_records_list: Vec<String>,

    /// Per-crashgen settings registry loaded from YAML.
    ///
    /// Used by `ScanRunExecutor` to construct immutable `CrashgenSettingsAnalyzer` handles.
    pub(super) crashgen_registry: CrashgenRegistry,
}

/// Build an `AnalysisConfig` from a [`YamlDataCore`] instance, snapshot-scoped
/// [`VersionRegistry`], and runtime settings.
///
/// Static metadata is sourced from the snapshot's Version Registry (single source of truth),
/// with YAML used only as a compatibility fallback when registry data is absent.
pub(super) fn build_analysis_config_from_yaml(
    yaml: &YamlDataCore,
    version_registry: Arc<VersionRegistry>,
    game: &str,
    selected_game_version: &str,
    options: &CrashLogScanOptions,
    remove_list: Vec<String>,
) -> AnalysisConfig {
    let registry_game_id = match yaml.get_game_root_name().trim() {
        "" => game,
        root_name => root_name,
    };
    let selected_version = version_registry
        .resolve_version_info(registry_game_id, selected_game_version)
        .cloned();
    let game_version_vr = version_registry
        .resolve_version_info(registry_game_id, "VR")
        .map(|info| info.version.to_compact_string())
        .unwrap_or_default();
    let registry_crashgen = selected_version
        .as_ref()
        .and_then(|info| info.crashgen_versions.first());

    let crashgen_name = registry_crashgen
        .map(|c| c.name.as_str())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| yaml.get_crashgen_name())
        .to_string();
    let crashgen_latest = registry_crashgen
        .map(|c| c.version.as_str())
        .filter(|version| !version.is_empty())
        .unwrap_or(yaml.crashgen_latest_og.as_str())
        .to_string();
    let game_version = selected_version
        .as_ref()
        .map(|info| info.version.to_compact_string())
        .unwrap_or_else(|| yaml.game_version.clone());

    AnalysisConfig {
        game: game.to_string(),
        selected_version,
        version_registry,
        crashgen_name,
        crashgen_latest,
        game_version,
        game_version_vr,
        classic_version: yaml.classic_version.clone(),
        ignore_plugins: yaml.game_ignore_plugins.clone(),
        ignore_records: yaml.game_ignore_records.clone(),
        ignore_list: yaml.ignore_list.clone(),
        show_formid_values: options.show_formid_values,
        fcx_mode: options.fcx_mode,
        simplify_logs: options.simplify_logs,
        remove_list,
        plugin_limit_notice: yaml.mods_plugin_limit.clone(),
        suspect_error_rules: yaml.suspect_error_rules.clone(),
        suspect_stack_rules: yaml.suspect_stack_rules.clone(),
        mods_core: yaml.game_mods_core.clone(),
        mods_freq: yaml.game_mods_freq.clone(),
        mods_conf: yaml.game_mods_conf.clone(),
        mods_solu: yaml.game_mods_solu.clone(),
        classic_records_list: yaml.classic_records_list.clone(),
        crashgen_registry: build_crashgen_registry(&yaml.crashgen_registry),
    }
}

/// Build a `CrashgenRegistry` from raw `CrashgenEntryRaw` data loaded from YAML.
pub(super) fn build_crashgen_registry(raw: &HashMap<String, CrashgenEntryRaw>) -> CrashgenRegistry {
    let mut entries: HashMap<String, CrashgenEntry> = HashMap::new();
    let mut default_entry = CrashgenEntry::default_entry();

    for (name, raw_entry) in raw {
        let ignore_keys: HashSet<String> = raw_entry.ignore_keys.iter().cloned().collect();

        let entry = CrashgenEntry {
            display_section: raw_entry.display_section.clone(),
            ignore_keys,
            settings_rules: raw_entry.settings_rules.clone(),
        };

        if name == "default" {
            default_entry = entry;
        } else {
            entries.insert(name.clone(), entry);
        }
    }

    CrashgenRegistry::new(entries, default_entry)
}

/// Result of preparing a Crash Log scan for analysis.
#[derive(Clone)]
pub(super) struct ScanReadyAnalysis {
    /// Fully populated analysis payload for `ScanRunExecutor`.
    analysis_config: AnalysisConfig,
    /// FormID database readiness selected for this scan.
    formid_readiness: FormIdReadiness,
    /// Path roots derived from the installation root.
    paths: CrashLogScanIntakePaths,
    /// Persistent Unsolved Logs Destination, when configured.
    unsolved_logs_destination: Option<PathBuf>,
    /// Retained installed bytes whose parsed data backs this run's analysis configuration.
    _installed_yaml_data_snapshot: Option<Arc<InstalledYamlDataSnapshot>>,
}

impl ScanReadyAnalysis {
    /// Returns the prepared analysis configuration.
    #[must_use]
    pub(super) fn analysis_config(&self) -> &AnalysisConfig {
        &self.analysis_config
    }

    /// Returns FormID database readiness selected during intake.
    #[must_use]
    pub(super) fn formid_readiness(&self) -> &FormIdReadiness {
        &self.formid_readiness
    }

    /// Returns the installation path roots for this prepared scan.
    #[must_use]
    pub(super) fn paths(&self) -> &CrashLogScanIntakePaths {
        &self.paths
    }

    /// Returns the configured Unsolved Logs Destination, when present.
    #[must_use]
    pub(super) fn unsolved_logs_destination(&self) -> Option<&Path> {
        self.unsolved_logs_destination.as_deref()
    }

    /// Returns whether this prepared scan should initialize FormID databases.
    #[must_use]
    pub(super) fn should_initialize_formid_database(&self) -> bool {
        self.formid_readiness.is_enabled() && !self.formid_readiness.database_paths().is_empty()
    }

    /// Applies and retains the owned Installed YAML Data snapshot selected by recovery.
    ///
    /// Recovery preparation uses the plan's operation-scoped empty Ignore snapshot. Reset To
    /// Default changes only that retained Ignore payload, so refresh the already prepared
    /// analysis configuration from the accepted snapshot without reopening any selected path.
    pub(super) fn apply_recovered_installed_yaml_data_snapshot(
        &mut self,
        snapshot: Arc<InstalledYamlDataSnapshot>,
    ) {
        self.analysis_config.version_registry = Arc::clone(snapshot.version_registry());
        self.analysis_config.ignore_list = snapshot.yaml_data().ignore_list.clone();
        self._installed_yaml_data_snapshot = Some(snapshot);
    }
}

/// Snapshot source accepted by Crash Log Scan Intake.
enum SnapshotSource<'a> {
    Owned(Arc<InstalledYamlDataSnapshot>),
    Borrowed(&'a InstalledYamlDataSnapshot),
}

impl SnapshotSource<'_> {
    fn snapshot(&self) -> &InstalledYamlDataSnapshot {
        match self {
            Self::Owned(snapshot) => snapshot.as_ref(),
            Self::Borrowed(snapshot) => snapshot,
        }
    }
}

/// Prepares an existing Crash Log scan for analysis from an Installed YAML Data Snapshot.
pub(super) struct CrashLogScanIntake<'a> {
    game: String,
    selected_game_version: String,
    options: CrashLogScanOptions,
    paths: CrashLogScanIntakePaths,
    scan_facts: CrashLogScanFacts,
    source: SnapshotSource<'a>,
}

impl<'a> CrashLogScanIntake<'a> {
    /// Creates intake from one owned Installed YAML Data Snapshot.
    ///
    /// The snapshot remains owned by the prepared run so selected bytes cannot be replaced by
    /// concurrent installation changes. Only non-YAML sidecar paths are derived from the one
    /// installation root.
    #[must_use]
    pub(super) fn from_installed_yaml_data(
        snapshot: Arc<InstalledYamlDataSnapshot>,
        installation_root: impl Into<PathBuf>,
        selected_game_version: impl Into<String>,
        options: CrashLogScanOptions,
    ) -> Self {
        let installation_root = installation_root.into();
        let game = snapshot.game().as_str().to_string();
        Self {
            game,
            selected_game_version: selected_game_version.into(),
            options,
            paths: CrashLogScanIntakePaths::new(
                installation_root.clone(),
                installation_root.join("CLASSIC Data"),
            ),
            scan_facts: CrashLogScanFacts::default(),
            source: SnapshotSource::Owned(snapshot),
        }
    }

    /// Creates intake by borrowing a recovery plan's retained snapshot.
    ///
    /// The prepared result does not outlive the borrow through parsed references. The scan-run
    /// continuation attaches the owned snapshot after its one-shot recovery decision is consumed.
    #[must_use]
    pub(super) fn from_recovery_snapshot(
        snapshot: &'a InstalledYamlDataSnapshot,
        installation_root: impl Into<PathBuf>,
        selected_game_version: impl Into<String>,
        options: CrashLogScanOptions,
    ) -> Self {
        let installation_root = installation_root.into();
        let game = snapshot.game().as_str().to_string();
        Self {
            game,
            selected_game_version: selected_game_version.into(),
            options,
            paths: CrashLogScanIntakePaths::new(
                installation_root.clone(),
                installation_root.join("CLASSIC Data"),
            ),
            scan_facts: CrashLogScanFacts::default(),
            source: SnapshotSource::Borrowed(snapshot),
        }
    }

    /// Supplies typed scan facts already projected by the caller's User Settings adapter.
    ///
    /// These values replace all scan-intake interpretation of User Settings files.
    #[must_use]
    pub(super) fn with_scan_facts(mut self, scan_facts: CrashLogScanFacts) -> Self {
        self.scan_facts = scan_facts;
        self
    }

    /// Builds a scan-ready payload without starting analysis.
    ///
    /// # Errors
    ///
    /// Returns [`ScanLogError::InvalidInput`] when the typed Unsolved Logs
    /// Destination is relative.
    pub(super) fn prepare(&self) -> Result<ScanReadyAnalysis> {
        let snapshot = self.source.snapshot();
        let unsolved_logs_destination =
            validate_unsolved_logs_destination(self.scan_facts.unsolved_logs_destination.clone())?;
        let formid_database_paths = resolve_formid_database_paths(
            &self.paths.yaml_dir_data,
            &self.game,
            &self.scan_facts.formid_database_paths,
        );

        let analysis_config = build_analysis_config_from_yaml(
            snapshot.yaml_data(),
            Arc::clone(snapshot.version_registry()),
            &self.game,
            &self.selected_game_version,
            &self.options,
            snapshot.simplify_remove_list().to_vec(),
        );
        let show_formid_values = analysis_config.show_formid_values;

        Ok(ScanReadyAnalysis {
            analysis_config,
            formid_readiness: FormIdReadiness {
                enabled: show_formid_values,
                database_paths: formid_database_paths,
            },
            paths: self.paths.clone(),
            unsolved_logs_destination,
            _installed_yaml_data_snapshot: match &self.source {
                SnapshotSource::Owned(snapshot) => Some(Arc::clone(snapshot)),
                SnapshotSource::Borrowed(_) => None,
            },
        })
    }
}

/// Validates and normalizes an optional typed Unsolved Logs Destination.
///
/// Empty input remains absent. Absolute paths are normalized without touching the
/// filesystem; relative paths return [`ScanLogError::InvalidInput`].
fn validate_unsolved_logs_destination(destination: Option<PathBuf>) -> Result<Option<PathBuf>> {
    let Some(destination) = destination else {
        return Ok(None);
    };
    if !destination.is_absolute() {
        return Err(ScanLogError::InvalidInput(format!(
            "Unsolved Logs Destination must be an absolute path: {}",
            destination.display()
        )));
    }

    Ok(Some(normalize_path(destination)))
}

/// Resolve all FormID database paths needed for a scan.
///
/// The order preserves existing behavior: main game database, hardcoded
/// compatibility databases, then caller-provided configured databases. Relative
/// configured paths are resolved under `yaml_dir_data` before deduplication.
#[must_use]
pub(super) fn resolve_formid_database_paths(
    yaml_dir_data: impl AsRef<Path>,
    game: &str,
    configured_paths: &[PathBuf],
) -> Vec<PathBuf> {
    let data_dir = yaml_dir_data.as_ref();
    let main_database_game = main_formid_database_game(game);
    let main_db = data_dir
        .join("databases")
        .join(format!("{main_database_game} FormIDs Main.db"));

    let hardcoded = hardcoded_formid_database_relpaths(game)
        .iter()
        .map(|rel| data_dir.join(rel))
        .collect::<Vec<_>>();

    let configured_paths = configured_paths.iter().cloned().map(|path| {
        if path.is_absolute() {
            normalize_path(path)
        } else {
            normalize_path(data_dir.join(path))
        }
    });

    let mut all_paths = Vec::with_capacity(1 + hardcoded.len() + configured_paths.len());
    all_paths.push(main_db);
    all_paths.extend(hardcoded);
    all_paths.extend(configured_paths);
    dedupe_paths(all_paths)
}

/// Returns the shared game identity used by the built-in main FormID database.
///
/// Fallout 4 VR retains its own runtime identity but reads Fallout 4's shared
/// analysis data, matching the `CLASSIC Fallout4.yaml` ownership contract.
fn main_formid_database_game(game: &str) -> &str {
    match game {
        "Fallout4VR" => "Fallout4",
        _ => game,
    }
}

fn hardcoded_formid_database_relpaths(game: &str) -> &'static [&'static str] {
    match game {
        "Fallout4" | "Fallout4VR" => &["databases/FOLON FormIDs.db"],
        _ => &[],
    }
}

fn normalize_path(path: PathBuf) -> PathBuf {
    path.components().collect()
}

fn dedupe_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut deduped = Vec::with_capacity(paths.len());
    for path in paths {
        let normalized = normalize_path(path);
        if seen.insert(normalized.clone()) {
            deduped.push(normalized);
        }
    }
    deduped
}

#[cfg(test)]
#[path = "intake_tests.rs"]
mod tests;
