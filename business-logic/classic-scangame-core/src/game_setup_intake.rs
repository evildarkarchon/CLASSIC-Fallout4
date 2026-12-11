//! Game Setup Intake.
//!
//! This module resolves saved or detected setup inputs into a typed, read-only
//! view of a supported game installation. It owns setup-time path, version,
//! registry, executable, documents, and XSE validation while leaving persistence
//! and broader game-file scans to callers.

use std::path::{Path, PathBuf};

use classic_file_io_core::FileHashScope;
use classic_path_core::{DocsPathFinder, GamePathFinder};
use classic_shared_core::GameId;
use classic_shared_core::version::{extract_pe_version, parse_version};
use classic_user_settings_core::GameSetupSettings;
use classic_version_registry_core::{
    GameVersion as RegistryGameVersion, MatchConfidence, VersionInfo, VersionRegistry,
    VersionRegistryScope,
};
use classic_vocabulary::Vocabulary;
use classic_xse_core::{
    XseError, XseType, detect_xse_runtime_dll_version, get_xse_info, xse_folder_name,
};
use semver::Version;

/// Top-level state for a Game Setup Intake run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSetupIntakeStatus {
    /// Enough setup facts were resolved to return diagnostics.
    Ready,
    /// A caller must ask the user for missing setup input before all checks can run.
    ActionRequired,
    /// A fatal internal error prevented even a diagnostic result from being formed.
    FatalError,
}

impl Vocabulary for GameSetupIntakeStatus {
    const VARIANTS: &'static [Self] = &[Self::Ready, Self::ActionRequired, Self::FatalError];

    /// These tokens are frozen and are the exact strings the inherent `as_str`
    /// this trait method replaced already published across Game Setup Intake
    /// and Crash Log Scan Run bridges.
    fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::ActionRequired => "action_required",
            Self::FatalError => "fatal_error",
        }
    }

    /// Human-facing Display Label for top-level Game Setup Intake status.
    fn label(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::ActionRequired => "action required",
            Self::FatalError => "fatal error",
        }
    }
}

/// State for one typed Game Setup Check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSetupCheckState {
    /// The expectation was checked and passed.
    Passed,
    /// The expectation was checked and failed.
    Failed,
    /// The expectation produced a non-blocking warning.
    Warning,
    /// The expectation could not be checked because prerequisite facts were absent.
    Skipped,
    /// CLASSIC does not currently have enough curated data for this expectation.
    Unsupported,
    /// The caller must collect user input before this expectation can be checked.
    ActionRequired,
}

impl Vocabulary for GameSetupCheckState {
    const VARIANTS: &'static [Self] = &[
        Self::Passed,
        Self::Failed,
        Self::Warning,
        Self::Skipped,
        Self::Unsupported,
        Self::ActionRequired,
    ];

    /// These tokens are frozen and are the exact strings the inherent `as_str`
    /// this trait method replaced already published in setup reports and DTOs.
    fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Warning => "warning",
            Self::Skipped => "skipped",
            Self::Unsupported => "unsupported",
            Self::ActionRequired => "action_required",
        }
    }

    /// Human-facing Display Label for one Game Setup Check state.
    fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Warning => "warning",
            Self::Skipped => "skipped",
            Self::Unsupported => "unsupported",
            Self::ActionRequired => "action required",
        }
    }
}

/// Kind of setup expectation checked during intake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSetupCheckKind {
    /// Game installation path resolution.
    GamePath,
    /// Documents folder path resolution.
    DocumentsPath,
    /// Version Registry metadata lookup.
    RegistryMetadata,
    /// Executable PE version detection.
    ExecutableVersion,
    /// Executable SHA-256 comparison.
    ExecutableHash,
    /// Installation location check.
    InstallationLocation,
    /// Documents folder readiness.
    DocumentsFolder,
    /// XSE loader installation state.
    XseLoader,
    /// XSE version compatibility, read from the runtime DLL the detected game
    /// runtime loads (for example `f4se_1_11_240.dll`).
    XseVersion,
    /// XSE loader version sanity: the loader must be the release meant for the
    /// detected game runtime, since each release's loader pairs with its own
    /// runtime DLLs.
    XseLoaderVersion,
    /// Address Library file state.
    AddressLibrary,
    /// XSE script file hashes.
    XseScriptHashes,
}

impl Vocabulary for GameSetupCheckKind {
    const VARIANTS: &'static [Self] = &[
        Self::GamePath,
        Self::DocumentsPath,
        Self::RegistryMetadata,
        Self::ExecutableVersion,
        Self::ExecutableHash,
        Self::InstallationLocation,
        Self::DocumentsFolder,
        Self::XseLoader,
        Self::XseVersion,
        Self::XseLoaderVersion,
        Self::AddressLibrary,
        Self::XseScriptHashes,
    ];

    /// These tokens are frozen and are the exact strings the inherent `as_str`
    /// this trait method replaced already published in setup reports and DTOs.
    fn as_str(self) -> &'static str {
        match self {
            Self::GamePath => "game_path",
            Self::DocumentsPath => "documents_path",
            Self::RegistryMetadata => "registry_metadata",
            Self::ExecutableVersion => "executable_version",
            Self::ExecutableHash => "executable_hash",
            Self::InstallationLocation => "installation_location",
            Self::DocumentsFolder => "documents_folder",
            Self::XseLoader => "xse_loader",
            Self::XseVersion => "xse_version",
            Self::XseLoaderVersion => "xse_loader_version",
            Self::AddressLibrary => "address_library",
            Self::XseScriptHashes => "xse_script_hashes",
        }
    }

    /// Glossary-capitalized Display Label for one Game Setup Check kind.
    ///
    /// `Version Registry`, `XSE`, and `Address Library` carry glossary domain
    /// capitalization that cannot be derived mechanically from the snake_case
    /// Vocabulary Tokens.
    fn label(self) -> &'static str {
        match self {
            Self::GamePath => "game path",
            Self::DocumentsPath => "documents path",
            Self::RegistryMetadata => "Version Registry metadata",
            Self::ExecutableVersion => "executable version",
            Self::ExecutableHash => "executable hash",
            Self::InstallationLocation => "installation location",
            Self::DocumentsFolder => "documents folder",
            Self::XseLoader => "XSE loader",
            Self::XseVersion => "XSE version",
            Self::XseLoaderVersion => "XSE loader version",
            Self::AddressLibrary => "Address Library",
            Self::XseScriptHashes => "XSE script hashes",
        }
    }
}

/// User action requested by a Game Setup Intake result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSetupRequiredAction {
    /// Ask the user for the game installation path.
    ChooseGamePath,
    /// Ask the user for the documents folder path.
    ChooseDocumentsPath,
    /// Ask the user to choose a concrete supported game version.
    ChooseGameVersion,
}

impl Vocabulary for GameSetupRequiredAction {
    const VARIANTS: &'static [Self] = &[
        Self::ChooseGamePath,
        Self::ChooseDocumentsPath,
        Self::ChooseGameVersion,
    ];

    /// These tokens are frozen and are the exact strings the inherent `as_str`
    /// this trait method replaced already published in setup reports and DTOs.
    fn as_str(self) -> &'static str {
        match self {
            Self::ChooseGamePath => "choose_game_path",
            Self::ChooseDocumentsPath => "choose_documents_path",
            Self::ChooseGameVersion => "choose_game_version",
        }
    }

    /// Human-facing Display Label for a required Game Setup action.
    fn label(self) -> &'static str {
        match self {
            Self::ChooseGamePath => "choose game path",
            Self::ChooseDocumentsPath => "choose documents path",
            Self::ChooseGameVersion => "choose game version",
        }
    }
}

/// Kind of path value proposed by Game Setup Intake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSetupPathUpdateKind {
    /// Proposed game installation folder path.
    GameRoot,
    /// Proposed game documents folder path.
    DocsRoot,
}

impl Vocabulary for GameSetupPathUpdateKind {
    const VARIANTS: &'static [Self] = &[Self::GameRoot, Self::DocsRoot];

    /// These tokens are frozen and match the exact path update kind strings
    /// published on the `classic::scangame` C++ bridge and `game-setup-intake`
    /// conformance expectations.
    fn as_str(self) -> &'static str {
        match self {
            Self::GameRoot => "game_root",
            Self::DocsRoot => "docs_root",
        }
    }

    /// Human-facing Display Label for a proposed Game Setup Path Update kind.
    fn label(self) -> &'static str {
        match self {
            Self::GameRoot => "game folder",
            Self::DocsRoot => "documents folder",
        }
    }
}

/// Path value discovered by Game Setup Intake that a caller may persist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSetupPathUpdate {
    /// Kind of proposed path update.
    pub kind: GameSetupPathUpdateKind,
    /// The resolved path value.
    pub path: PathBuf,
}

impl GameSetupPathUpdate {
    /// Create a new proposed path update.
    #[must_use]
    pub const fn new(kind: GameSetupPathUpdateKind, path: PathBuf) -> Self {
        Self { kind, path }
    }
}

/// Resolved path facts produced by Game Setup Intake.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameSetupResolvedPaths {
    /// Resolved game installation root.
    pub game_root: Option<PathBuf>,
    /// Resolved documents root.
    pub docs_root: Option<PathBuf>,
    /// Resolved game executable path.
    pub game_exe_path: Option<PathBuf>,
    /// Resolved XSE plugins directory.
    pub plugins_path: Option<PathBuf>,
}

/// Version facts produced by Game Setup Intake.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameSetupVersionFacts {
    /// Raw selected version from settings or caller input.
    pub requested: String,
    /// Canonical selected version after alias normalization.
    pub selected: String,
    /// Detected executable version, when PE metadata could be read.
    pub detected_exe_version: Option<String>,
    /// Version Registry ID used for expectation lookup.
    pub registry_id: Option<String>,
    /// Version Registry display name used for expectation lookup.
    pub registry_display_name: Option<String>,
    /// Confidence reported by the Version Registry matcher.
    pub match_confidence: Option<String>,
}

/// One typed Game Setup Check result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSetupCheck {
    /// Check kind.
    pub kind: GameSetupCheckKind,
    /// Check state.
    pub state: GameSetupCheckState,
    /// Short human-readable summary.
    pub message: String,
    /// Optional detail lines for adapters that want more context.
    pub details: Vec<String>,
}

impl GameSetupCheck {
    /// Create a check result without detail lines.
    #[must_use]
    pub fn new(
        kind: GameSetupCheckKind,
        state: GameSetupCheckState,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            state,
            message: message.into(),
            details: Vec::new(),
        }
    }

    /// Create a check result with detail lines.
    #[must_use]
    pub fn with_details(
        kind: GameSetupCheckKind,
        state: GameSetupCheckState,
        message: impl Into<String>,
        details: Vec<String>,
    ) -> Self {
        Self {
            kind,
            state,
            message: message.into(),
            details,
        }
    }
}

/// Input for preparing and validating a game setup.
#[derive(Debug, Clone)]
pub struct GameSetupIntake {
    /// Supported game identifier.
    pub game_id: GameId,
    /// Selected game version, usually `auto` or a canonical Fallout 4 mode.
    pub selected_game_version: String,
    /// Saved or caller-provided game executable path.
    pub game_exe_path: Option<PathBuf>,
    /// Saved or caller-provided game root.
    pub game_root: Option<PathBuf>,
    /// Saved or caller-provided documents root.
    pub docs_root: Option<PathBuf>,
    /// Saved mods or staging root retained as a typed setup fact.
    pub mods_root: Option<PathBuf>,
    /// Saved custom Crash Log Scan input retained as a typed setup fact.
    pub custom_scan_input: Option<PathBuf>,
    /// Saved Papyrus log path retained as a typed setup fact.
    pub papyrus_log_path: Option<PathBuf>,
    /// Optional XSE log path used as a game-root detection hint.
    pub xse_log_path: Option<PathBuf>,
}

impl GameSetupIntake {
    /// Create a new Game Setup Intake request.
    ///
    /// The request is read-only: running it may discover replacement paths, but
    /// those are returned as proposed updates rather than persisted directly.
    #[must_use]
    pub fn new(game_id: GameId, selected_game_version: impl Into<String>) -> Self {
        Self {
            game_id,
            selected_game_version: selected_game_version.into(),
            game_exe_path: None,
            game_root: None,
            docs_root: None,
            mods_root: None,
            custom_scan_input: None,
            papyrus_log_path: None,
            xse_log_path: None,
        }
    }

    /// Prepares Game Setup Intake from an already-opened typed User Settings group.
    ///
    /// This adapter performs no settings discovery, mutation, or persistence. The typed
    /// documents root has already applied canonical-before-INI alias precedence.
    #[must_use]
    pub fn from_user_settings(settings: &GameSetupSettings) -> Self {
        let mut intake = Self::new(
            settings.managed_game(),
            settings.game_version_selection().as_str(),
        );
        if let Some(path) = settings.game_root() {
            intake = intake.with_game_root(path);
        }
        if let Some(path) = settings.game_executable() {
            intake = intake.with_game_exe_path(path);
        }
        if let Some(path) = settings.documents_root() {
            intake = intake.with_docs_root(path);
        }
        if let Some(path) = settings.mods_root() {
            intake = intake.with_mods_root(path);
        }
        if let Some(path) = settings.custom_scan_input() {
            intake = intake.with_custom_scan_input(path);
        }
        if let Some(path) = settings.papyrus_log() {
            intake = intake.with_papyrus_log_path(path);
        }
        intake
    }

    /// Set a saved or caller-provided game root.
    #[must_use]
    pub fn with_game_root(mut self, path: impl Into<PathBuf>) -> Self {
        self.game_root = non_empty_pathbuf(path.into());
        self
    }

    /// Set a saved or caller-provided game executable path.
    #[must_use]
    pub fn with_game_exe_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.game_exe_path = non_empty_pathbuf(path.into());
        self
    }

    /// Set a saved or caller-provided documents root.
    #[must_use]
    pub fn with_docs_root(mut self, path: impl Into<PathBuf>) -> Self {
        self.docs_root = non_empty_pathbuf(path.into());
        self
    }

    /// Set a saved mods or staging root retained as typed setup context.
    #[must_use]
    pub fn with_mods_root(mut self, path: impl Into<PathBuf>) -> Self {
        self.mods_root = non_empty_pathbuf(path.into());
        self
    }

    /// Set a saved custom Crash Log Scan input retained as typed setup context.
    #[must_use]
    pub fn with_custom_scan_input(mut self, path: impl Into<PathBuf>) -> Self {
        self.custom_scan_input = non_empty_pathbuf(path.into());
        self
    }

    /// Set a saved Papyrus log path retained as typed setup context.
    #[must_use]
    pub fn with_papyrus_log_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.papyrus_log_path = non_empty_pathbuf(path.into());
        self
    }

    /// Set an XSE log path to use as a game-root detection hint.
    #[must_use]
    pub fn with_xse_log_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.xse_log_path = non_empty_pathbuf(path.into());
        self
    }

    /// Run Game Setup Intake and return typed diagnostics plus rendered text.
    ///
    /// Validation failures are represented as [`GameSetupCheck`] values. The
    /// top-level status becomes `ActionRequired` only when the caller needs to
    /// collect missing setup input before all relevant checks can run.
    ///
    /// Executable and XSE script hashes go through the process default
    /// [`FileHashScope`]; use [`GameSetupIntake::run_in_hash_scope`] to keep
    /// them in a caller-owned scope instead.
    #[must_use]
    pub fn run(&self) -> GameSetupIntakeResult {
        self.run_in_hash_scope(&FileHashScope::default_scope())
    }

    /// Run Game Setup Intake, hashing files only through `hash_scope`.
    ///
    /// Behaves exactly like [`GameSetupIntake::run`], except that executable and
    /// XSE script hashes are read from and cached in `hash_scope`, and its
    /// hit/miss statistics count them. No other hash-cache scope, including the
    /// process default, is read or changed. This lets a binding facade keep its
    /// hash cache and statistics independent of other callers in the same
    /// process.
    #[must_use]
    pub fn run_in_hash_scope(&self, hash_scope: &FileHashScope) -> GameSetupIntakeResult {
        self.run_in_scopes(hash_scope, &VersionRegistryScope::default_scope())
    }

    /// Run Game Setup Intake through caller-selected hash-cache and Version
    /// Registry scopes.
    ///
    /// Behaves exactly like [`GameSetupIntake::run_in_hash_scope`], and
    /// additionally reads every Version Registry fact (version detection,
    /// expectations, and known Address Library files) only from
    /// `version_registry`'s snapshot. No other hash-cache scope or registry
    /// snapshot, including the process defaults, is read or changed. This lets
    /// a binding facade keep both independent of other callers in the same
    /// process.
    #[must_use]
    pub fn run_in_scopes(
        &self,
        hash_scope: &FileHashScope,
        version_registry: &VersionRegistryScope,
    ) -> GameSetupIntakeResult {
        let registry = version_registry.registry();
        let mut checks = Vec::new();
        let mut actions = Vec::new();
        let mut path_updates = Vec::new();

        let selected = normalize_game_setup_version_selection(&self.selected_game_version);
        let game_root = resolve_game_root(self, &selected, &mut checks, &mut actions);
        let auto_detection_exe_path =
            configured_game_exe_for_root(self.game_exe_path.as_deref(), game_root.as_deref())
                .map(Path::to_path_buf)
                .or_else(|| {
                    game_root
                        .as_ref()
                        .map(|root| root.join(selected_version_exe_name(self.game_id, &selected)))
                });
        let version_context = resolve_version_context_with_registry(
            self,
            auto_detection_exe_path.as_deref(),
            registry,
            hash_scope,
        );
        let mut version_facts = version_context.facts;
        checks.extend(version_context.checks);
        let game_exe_path =
            resolve_game_exe_path(self, game_root.as_deref(), version_context.info.as_ref());

        let paths = resolve_version_dependent_paths(
            self,
            version_context.info.as_ref(),
            game_root,
            game_exe_path,
            &mut checks,
            &mut actions,
        );
        if let Some(game_root) = &paths.game_root
            && self.game_root.as_ref() != Some(game_root)
        {
            path_updates.push(GameSetupPathUpdate::new(
                GameSetupPathUpdateKind::GameRoot,
                game_root.clone(),
            ));
        }
        if let Some(docs_root) = &paths.docs_root
            && self.docs_root.as_ref() != Some(docs_root)
        {
            path_updates.push(GameSetupPathUpdate::new(
                GameSetupPathUpdateKind::DocsRoot,
                docs_root.clone(),
            ));
        }

        let detected_runtime = run_executable_checks(
            &paths,
            version_context.info.as_ref(),
            hash_scope,
            &mut checks,
        );
        run_documents_checks(
            documents_game_name(self.game_id, version_context.info.as_ref()),
            &paths,
            &mut checks,
        );
        run_xse_checks(
            self.game_id,
            &paths,
            version_context.info.as_ref(),
            detected_runtime.as_ref(),
            registry,
            hash_scope,
            &mut checks,
        );

        if version_facts.selected == "auto"
            && version_context.info.is_none()
            && paths.game_exe_path.is_some()
        {
            actions.push(GameSetupRequiredAction::ChooseGameVersion);
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::RegistryMetadata,
                GameSetupCheckState::ActionRequired,
                "Choose a concrete game version because auto detection did not match registry data.",
            ));
        }

        let status = if actions.is_empty() {
            GameSetupIntakeStatus::Ready
        } else {
            GameSetupIntakeStatus::ActionRequired
        };
        version_facts.registry_id = version_context.info.as_ref().map(|info| info.id.clone());
        version_facts.registry_display_name = version_context
            .info
            .as_ref()
            .map(|info| info.display_name.clone());

        let mut result = GameSetupIntakeResult {
            status,
            game_id: self.game_id,
            paths,
            path_updates,
            version: version_facts,
            checks,
            actions,
            fatal_errors: Vec::new(),
            rendered_report: String::new(),
        };
        result.rendered_report = result.render_report();
        result
    }
}

/// Result of a Game Setup Intake run.
#[derive(Debug, Clone)]
pub struct GameSetupIntakeResult {
    /// Top-level intake status.
    pub status: GameSetupIntakeStatus,
    /// Game identifier used by the run.
    pub game_id: GameId,
    /// Resolved setup paths.
    pub paths: GameSetupResolvedPaths,
    /// Proposed path updates that callers may persist.
    pub path_updates: Vec<GameSetupPathUpdate>,
    /// Version facts used by the run.
    pub version: GameSetupVersionFacts,
    /// Typed setup checks.
    pub checks: Vec<GameSetupCheck>,
    /// User actions required before all checks can run.
    pub actions: Vec<GameSetupRequiredAction>,
    /// Fatal errors that prevented normal diagnostics.
    pub fatal_errors: Vec<String>,
    /// Canonical Rust-rendered report text.
    pub rendered_report: String,
}

impl GameSetupIntakeResult {
    /// Return `true` when at least one check failed or a fatal error occurred.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.fatal_errors.is_empty()
            || self
                .checks
                .iter()
                .any(|check| check.state == GameSetupCheckState::Failed)
    }

    /// Return the number of typed checks produced by the run.
    #[must_use]
    pub fn total_checks(&self) -> usize {
        self.checks.len()
    }

    /// Return the number of failed typed checks.
    #[must_use]
    pub fn failed_checks(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.state == GameSetupCheckState::Failed)
            .count()
    }

    /// Render the result into CLASSIC's canonical setup report text.
    #[must_use]
    pub fn render_report(&self) -> String {
        let mut lines = Vec::new();
        lines.push(format!(
            "Game Setup Intake: {} ({})",
            self.game_id,
            self.status.as_str()
        ));

        if let Some(game_root) = &self.paths.game_root {
            lines.push(format!("Game Root: {}", game_root.display()));
        }
        if let Some(docs_root) = &self.paths.docs_root {
            lines.push(format!("Documents Root: {}", docs_root.display()));
        }
        if let Some(registry) = &self.version.registry_display_name {
            lines.push(format!("Version: {registry}"));
        } else {
            lines.push(format!("Version: {}", self.version.selected));
        }
        lines.push("-----".to_string());

        for check in &self.checks {
            lines.push(format!(
                "[{}] {}: {}",
                check.state.as_str(),
                check.kind.as_str(),
                check.message
            ));
            for detail in &check.details {
                lines.push(format!("  - {detail}"));
            }
            lines.push("-----".to_string());
        }

        if !self.actions.is_empty() {
            lines.push("Required Actions:".to_string());
            for action in &self.actions {
                lines.push(format!("  - {}", action.as_str()));
            }
            lines.push("-----".to_string());
        }

        lines.join("\n") + "\n"
    }
}

struct VersionContext {
    info: Option<VersionInfo>,
    facts: GameSetupVersionFacts,
    checks: Vec<GameSetupCheck>,
}

/// Resolve version registry metadata from `registry` using any game executable
/// path already discovered.
fn resolve_version_context_with_registry(
    intake: &GameSetupIntake,
    exe_path: Option<&Path>,
    registry: &VersionRegistry,
    hash_scope: &FileHashScope,
) -> VersionContext {
    let selected = normalize_game_setup_version_selection(&intake.selected_game_version);
    let mut facts = GameSetupVersionFacts {
        requested: intake.selected_game_version.clone(),
        selected: selected.clone(),
        ..GameSetupVersionFacts::default()
    };

    let candidates = registry_auto_candidates(registry, intake.game_id);
    if candidates.is_empty() {
        return VersionContext {
            info: None,
            facts,
            checks: vec![GameSetupCheck::new(
                GameSetupCheckKind::RegistryMetadata,
                GameSetupCheckState::Unsupported,
                format!(
                    "Version Registry setup metadata is not available for {}.",
                    intake.game_id
                ),
            )],
        };
    };

    let info = if selected == "auto" {
        match exe_path {
            Some(path) if path.exists() => {
                detect_registry_info_from_exe(path, &candidates, hash_scope, &mut facts)
            }
            _ => None,
        }
    } else {
        registry_id_for_selection(intake.game_id, &selected)
            .and_then(|id| registry.get_by_id(id).cloned())
    };

    let checks = match &info {
        Some(info) => vec![GameSetupCheck::new(
            GameSetupCheckKind::RegistryMetadata,
            GameSetupCheckState::Passed,
            format!("Using Version Registry metadata for {}.", info.display_name),
        )],
        None => vec![GameSetupCheck::new(
            GameSetupCheckKind::RegistryMetadata,
            if selected == "auto" {
                GameSetupCheckState::Skipped
            } else {
                GameSetupCheckState::Unsupported
            },
            format!("No Version Registry setup metadata matched {selected}."),
        )],
    };

    VersionContext {
        info,
        facts,
        checks,
    }
}

fn detect_registry_info_from_exe(
    exe_path: &Path,
    candidates: &[VersionInfo],
    hash_scope: &FileHashScope,
    facts: &mut GameSetupVersionFacts,
) -> Option<VersionInfo> {
    if let Ok((major, minor, patch, build)) = extract_pe_version(exe_path) {
        let detected = RegistryGameVersion::new(
            u32::from(major),
            u32::from(minor),
            u32::from(patch),
            u32::from(build),
        );
        facts.detected_exe_version = Some(detected.to_string());
        if let Some(info) = candidates.iter().find(|info| info.version == detected) {
            facts.match_confidence =
                Some(match_confidence_name(MatchConfidence::Exact).to_string());
            return Some(info.clone());
        }
        if let Some(info) = candidates
            .iter()
            .find(|info| info.is_compatible_with(&detected))
        {
            facts.match_confidence =
                Some(match_confidence_name(MatchConfidence::Range).to_string());
            return Some(info.clone());
        }
        facts.match_confidence = Some(match_confidence_name(MatchConfidence::Unknown).to_string());
    }

    let hash = hash_scope.hash_file(exe_path).ok()?;
    candidates
        .iter()
        .find(|info| {
            info.exe_hash
                .as_deref()
                .is_some_and(|expected| expected.eq_ignore_ascii_case(&hash))
        })
        .map(|info| {
            facts.match_confidence =
                Some(match_confidence_name(MatchConfidence::Exact).to_string());
            info.clone()
        })
}

/// Resolve paths whose exact shape depends on selected Version Registry metadata.
fn resolve_version_dependent_paths(
    intake: &GameSetupIntake,
    info: Option<&VersionInfo>,
    game_root: Option<PathBuf>,
    game_exe_path: Option<PathBuf>,
    checks: &mut Vec<GameSetupCheck>,
    actions: &mut Vec<GameSetupRequiredAction>,
) -> GameSetupResolvedPaths {
    let docs_root = resolve_docs_root(intake, info, checks, actions);
    let plugins_path = game_root
        .as_ref()
        .zip(info.and_then(|info| info.xse.as_ref()))
        .map(|(root, xse)| {
            root.join("Data")
                .join(xse_folder_name(&xse.acronym))
                .join("Plugins")
        });

    GameSetupResolvedPaths {
        game_root,
        docs_root,
        game_exe_path,
        plugins_path,
    }
}

/// Resolve the executable path that executable-version and hash checks should inspect.
fn resolve_game_exe_path(
    intake: &GameSetupIntake,
    game_root: Option<&Path>,
    info: Option<&VersionInfo>,
) -> Option<PathBuf> {
    configured_game_exe_for_root(intake.game_exe_path.as_deref(), game_root)
        .map(Path::to_path_buf)
        .or_else(|| game_root.map(|root| root.join(version_info_exe_name(intake.game_id, info))))
}

/// Accept a configured executable only when it is a file directly under the resolved root.
fn configured_game_exe_for_root<'a>(
    game_exe_path: Option<&'a Path>,
    game_root: Option<&Path>,
) -> Option<&'a Path> {
    let exe_path = game_exe_path?;
    let game_root = game_root?;
    (exe_path.is_file()
        && exe_path
            .parent()
            .is_some_and(|parent| paths_refer_to_same_location(parent, game_root)))
    .then_some(exe_path)
}

fn resolve_game_root(
    intake: &GameSetupIntake,
    selected_version: &str,
    checks: &mut Vec<GameSetupCheck>,
    actions: &mut Vec<GameSetupRequiredAction>,
) -> Option<PathBuf> {
    if let Some(path) = resolve_game_root_from_configured_exe(
        intake.game_root.as_deref(),
        intake.game_exe_path.as_deref(),
    ) {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::GamePath,
            GameSetupCheckState::Passed,
            format!(
                "Resolved game root from configured executable at {}.",
                path.display()
            ),
        ));
        return Some(path);
    }

    let path_game_id = game_id_for_selected_version(intake.game_id, selected_version);
    let finder = GamePathFinder::new(
        path_game_id.exe_name(),
        None::<&str>,
        registry_product_name(path_game_id),
        // GamePathFinder needs the base registry product plus a VR suffix for VR installs.
        path_game_id.is_vr(),
    );
    match finder.find_game_path(intake.game_root.as_deref(), intake.xse_log_path.as_deref()) {
        Ok(path) => {
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::GamePath,
                GameSetupCheckState::Passed,
                format!("Resolved game root at {}.", path.display()),
            ));
            Some(path)
        }
        Err(error) => {
            actions.push(GameSetupRequiredAction::ChooseGamePath);
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::GamePath,
                GameSetupCheckState::ActionRequired,
                format!("Game root could not be resolved: {error}."),
            ));
            None
        }
    }
}

/// Resolve a root from a caller-provided executable without accepting unrelated paths.
fn resolve_game_root_from_configured_exe(
    game_root: Option<&Path>,
    game_exe_path: Option<&Path>,
) -> Option<PathBuf> {
    let exe_path = game_exe_path?;
    if !exe_path.is_file() {
        return None;
    }

    let exe_parent = exe_path.parent()?;
    match game_root {
        Some(root) if paths_refer_to_same_location(exe_parent, root) => Some(root.to_path_buf()),
        None => Some(exe_parent.to_path_buf()),
        _ => None,
    }
}

/// Return whether two paths identify the same existing location.
fn paths_refer_to_same_location(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }

    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn resolve_docs_root(
    intake: &GameSetupIntake,
    info: Option<&VersionInfo>,
    checks: &mut Vec<GameSetupCheck>,
    actions: &mut Vec<GameSetupRequiredAction>,
) -> Option<PathBuf> {
    let docs_name = info
        .map(|info| info.docs_name.as_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| intake.game_id.as_str());
    let mut finder = DocsPathFinder::new(docs_relative_path(docs_name));
    if let Some(info) = info
        && info.steam_id != 0
    {
        finder = finder.with_steam_app_id(info.steam_id);
    }

    let cached = intake
        .docs_root
        .as_ref()
        .map(|path| path.to_string_lossy().to_string());
    match finder.find_docs_path(cached.as_deref()) {
        Ok(path) => {
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::DocumentsPath,
                GameSetupCheckState::Passed,
                format!("Resolved documents root at {}.", path.display()),
            ));
            Some(path)
        }
        Err(error) => {
            actions.push(GameSetupRequiredAction::ChooseDocumentsPath);
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::DocumentsPath,
                GameSetupCheckState::ActionRequired,
                format!("Documents root could not be resolved: {error}."),
            ));
            None
        }
    }
}

fn docs_relative_path(docs_name: &str) -> String {
    // DocsPathFinder joins this string on Unix/Proton too, where backslash is a literal.
    format!("My Games/{docs_name}")
}

/// Run the game-executable checks (PE version, hash, install location).
///
/// Returns the executable's detected PE version, the installed game runtime, so
/// later checks can use it without re-reading the executable. `None` when the
/// executable is unresolved, missing, or its version resource is unreadable.
fn run_executable_checks(
    paths: &GameSetupResolvedPaths,
    info: Option<&VersionInfo>,
    hash_scope: &FileHashScope,
    checks: &mut Vec<GameSetupCheck>,
) -> Option<RegistryGameVersion> {
    let Some(exe_path) = &paths.game_exe_path else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::ExecutableVersion,
            GameSetupCheckState::Skipped,
            "Executable checks need a resolved game root.",
        ));
        return None;
    };

    if !exe_path.exists() {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::ExecutableVersion,
            GameSetupCheckState::Failed,
            format!("Game executable not found at {}.", exe_path.display()),
        ));
        return None;
    }

    let detected_runtime = extract_pe_version(exe_path).map(|(major, minor, patch, build)| {
        RegistryGameVersion::new(
            u32::from(major),
            u32::from(minor),
            u32::from(patch),
            u32::from(build),
        )
    });
    match (&detected_runtime, info) {
        (Ok(detected), Some(info)) => {
            let state = if info.is_compatible_with(detected) {
                GameSetupCheckState::Passed
            } else {
                GameSetupCheckState::Failed
            };
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::ExecutableVersion,
                state,
                format!("Detected executable version {detected}."),
            ));
        }
        (Ok(detected), None) => {
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::ExecutableVersion,
                GameSetupCheckState::Unsupported,
                format!(
                    "Detected executable version {detected}, but no registry expectation matched."
                ),
            ));
        }
        (Err(error), _) => checks.push(GameSetupCheck::new(
            GameSetupCheckKind::ExecutableVersion,
            GameSetupCheckState::Warning,
            format!("Executable PE version could not be read: {error}."),
        )),
    }

    match (
        hash_scope.hash_file(exe_path),
        info.and_then(|info| info.exe_hash.as_deref()),
    ) {
        (Ok(actual), Some(expected)) => {
            let state = if actual.eq_ignore_ascii_case(expected) {
                GameSetupCheckState::Passed
            } else {
                GameSetupCheckState::Failed
            };
            checks.push(GameSetupCheck::with_details(
                GameSetupCheckKind::ExecutableHash,
                state,
                "Compared executable hash against Version Registry expectation.",
                vec![format!("actual={actual}"), format!("expected={expected}")],
            ));
        }
        (Ok(_), None) => checks.push(GameSetupCheck::new(
            GameSetupCheckKind::ExecutableHash,
            GameSetupCheckState::Unsupported,
            "No executable hash expectation is available for this game version.",
        )),
        (Err(error), _) => checks.push(GameSetupCheck::new(
            GameSetupCheckKind::ExecutableHash,
            GameSetupCheckState::Failed,
            format!("Executable hash could not be calculated: {error}."),
        )),
    }

    let path_text = exe_path.to_string_lossy();
    let in_program_files = path_text.contains("Program Files");
    checks.push(GameSetupCheck::new(
        GameSetupCheckKind::InstallationLocation,
        if in_program_files {
            GameSetupCheckState::Warning
        } else {
            GameSetupCheckState::Passed
        },
        if in_program_files {
            "Game executable is under Program Files; permissions can interfere with modded setups."
                .to_string()
        } else {
            "Game executable is outside Program Files.".to_string()
        },
    ));

    detected_runtime.ok()
}

fn run_documents_checks(
    game_name: &str,
    paths: &GameSetupResolvedPaths,
    checks: &mut Vec<GameSetupCheck>,
) {
    let Some(docs_root) = &paths.docs_root else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::DocumentsFolder,
            GameSetupCheckState::Skipped,
            "Documents checks need a resolved documents root.",
        ));
        return;
    };

    let docs_checker = classic_path_core::DocumentsChecker::new(game_name);
    match docs_checker.run_all_check_results(docs_root) {
        Ok(results) => {
            let state = if results
                .iter()
                .any(|result| result.state == classic_path_core::DocumentsCheckState::Failed)
            {
                GameSetupCheckState::Failed
            } else if results
                .iter()
                .any(|result| result.state == classic_path_core::DocumentsCheckState::Warning)
            {
                GameSetupCheckState::Warning
            } else {
                GameSetupCheckState::Passed
            };
            let messages = results.into_iter().map(|result| result.message).collect();
            checks.push(GameSetupCheck::with_details(
                GameSetupCheckKind::DocumentsFolder,
                state,
                "Ran documents folder checks.",
                messages,
            ));
        }
        Err(error) => checks.push(GameSetupCheck::new(
            GameSetupCheckKind::DocumentsFolder,
            GameSetupCheckState::Failed,
            format!("Documents folder checks failed: {error}."),
        )),
    }
}

/// Run the XSE loader, version, Address Library and script-hash checks.
///
/// `detected_runtime` is the game executable's PE version. It selects which XSE
/// release the Version Registry expects, because script extenders ship one
/// release per game runtime.
fn run_xse_checks(
    game_id: GameId,
    paths: &GameSetupResolvedPaths,
    info: Option<&VersionInfo>,
    detected_runtime: Option<&RegistryGameVersion>,
    registry: &VersionRegistry,
    hash_scope: &FileHashScope,
    checks: &mut Vec<GameSetupCheck>,
) {
    let Some(game_root) = &paths.game_root else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseLoader,
            GameSetupCheckState::Skipped,
            "XSE checks need a resolved game root.",
        ));
        return;
    };

    let xse_type = xse_type_for_setup(game_id, info);
    let xse_info = get_xse_info(game_root, xse_type);
    checks.push(GameSetupCheck::new(
        GameSetupCheckKind::XseLoader,
        if xse_info.installed {
            GameSetupCheckState::Passed
        } else {
            GameSetupCheckState::Failed
        },
        if xse_info.installed {
            format!("{} loader is installed.", xse_type.as_str())
        } else {
            format!(
                "{} loader was not found at {}.",
                xse_type.as_str(),
                xse_info.loader_path().display()
            )
        },
    ));

    // The runtime DLL is named after the game runtime, so it is located from the
    // game executable's PE version. When that is unreadable, the selected
    // registry entry's own game version is the best available stand-in.
    let runtime = detected_runtime
        .copied()
        .or_else(|| info.map(|info| info.version));
    let expected = info.and_then(|info| info.xse.as_ref());
    let expected_release = expected
        .and_then(|xse| xse.expected_version_for(runtime.as_ref()))
        .and_then(|release| parse_version(release).ok());

    if xse_info.installed {
        let runtime_dll = run_xse_runtime_dll_check(
            game_root,
            xse_type,
            runtime.as_ref(),
            expected.is_some(),
            expected_release.as_ref(),
            checks,
        );
        run_xse_loader_version_check(
            xse_type,
            xse_info.version.as_ref(),
            runtime.as_ref(),
            expected_release.as_ref(),
            runtime_dll.as_ref(),
            checks,
        );
    } else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseVersion,
            GameSetupCheckState::Skipped,
            "XSE version check skipped because the loader is missing.",
        ));
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseLoaderVersion,
            GameSetupCheckState::Skipped,
            "XSE loader version check skipped because the loader is missing.",
        ));
    }

    run_address_library_check(paths, info, registry, checks);
    run_xse_script_hash_checks(paths, info, hash_scope, checks);
}

/// A runtime DLL found for the detected game runtime, with its XSE version.
struct XseRuntimeDll {
    name: String,
    version: Version,
}

/// Format a game runtime as the three components XSE releases name it by.
fn runtime_label(runtime: &RegistryGameVersion) -> String {
    format!("{}.{}.{}", runtime.major, runtime.minor, runtime.patch)
}

/// Check the XSE version of the runtime DLL the detected game runtime loads.
///
/// That DLL is the XSE build that actually runs in the game, so its version is
/// the one compared against the Version Registry release for the runtime.
/// `expected_release` is `None` when the registry records no release for the
/// runtime (or its string does not parse). Returns the DLL when its version was
/// read, for [`run_xse_loader_version_check`].
fn run_xse_runtime_dll_check(
    game_root: &Path,
    xse_type: XseType,
    runtime: Option<&RegistryGameVersion>,
    has_xse_expectation: bool,
    expected_release: Option<&Version>,
    checks: &mut Vec<GameSetupCheck>,
) -> Option<XseRuntimeDll> {
    let acronym = xse_type.as_str();
    let Some(runtime) = runtime else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseVersion,
            GameSetupCheckState::Skipped,
            "XSE version check needs the game runtime version to locate the runtime DLL.",
        ));
        return None;
    };
    let label = runtime_label(runtime);
    let name = xse_type.runtime_dll_name(runtime.major, runtime.minor, runtime.patch);

    let version = match detect_xse_runtime_dll_version(&game_root.join(&name), xse_type) {
        Ok(version) => version,
        Err(XseError::NotFound(_)) => {
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::XseVersion,
                GameSetupCheckState::Failed,
                format!(
                    "{acronym} runtime DLL {name} was not found; the installed {acronym} does not \
                     support game runtime {label}, or its installation is incomplete."
                ),
            ));
            return None;
        }
        Err(_) => {
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::XseVersion,
                GameSetupCheckState::Failed,
                format!(
                    "{acronym} runtime DLL {name} is installed, but its version could not be detected."
                ),
            ));
            return None;
        }
    };

    let (state, message) = match expected_release {
        Some(expected) => (
            if &version == expected {
                GameSetupCheckState::Passed
            } else {
                GameSetupCheckState::Failed
            },
            format!(
                "Detected {acronym} version {version} in {name}; expected {expected} for game \
                 runtime {label}."
            ),
        ),
        None if has_xse_expectation => (
            GameSetupCheckState::Unsupported,
            format!(
                "Detected {acronym} version {version} in {name}, but the Version Registry \
                 records no {acronym} release for game runtime {label}."
            ),
        ),
        None => (
            GameSetupCheckState::Unsupported,
            format!(
                "Detected {acronym} version {version} in {name}, but no Version Registry XSE \
                 expectation is available for this game version."
            ),
        ),
    };
    checks.push(GameSetupCheck::new(
        GameSetupCheckKind::XseVersion,
        state,
        message,
    ));
    Some(XseRuntimeDll { name, version })
}

/// Check that the XSE loader is the release meant for the detected game runtime.
///
/// Each release's loader pairs with its own runtime DLLs. A loader from another
/// release, left by a partial update or by a different game version's install,
/// is a setup error even when the runtime DLL itself is right. The loader is
/// compared against the registry release for the runtime. When the registry
/// records none, it is compared against the runtime DLL, so the two at least
/// come from one release.
fn run_xse_loader_version_check(
    xse_type: XseType,
    loader_version: Option<&Version>,
    runtime: Option<&RegistryGameVersion>,
    expected_release: Option<&Version>,
    runtime_dll: Option<&XseRuntimeDll>,
    checks: &mut Vec<GameSetupCheck>,
) {
    /// What the loader version is compared against, in order of preference.
    enum Reference<'a> {
        Release(&'a Version),
        RuntimeDll(&'a XseRuntimeDll),
    }

    let acronym = xse_type.as_str();
    let reference = match (expected_release, runtime_dll) {
        (Some(expected), _) => Reference::Release(expected),
        (None, Some(dll)) => Reference::RuntimeDll(dll),
        (None, None) => {
            // With nothing to compare against there is no expectation to fail,
            // even when the loader's version is unreadable; this matches how an
            // unresolved game version is reported.
            checks.push(GameSetupCheck::new(
                GameSetupCheckKind::XseLoaderVersion,
                GameSetupCheckState::Unsupported,
                format!(
                    "No Version Registry release or runtime DLL is available to check the \
                     {acronym} loader version against."
                ),
            ));
            return;
        }
    };
    let Some(loader_version) = loader_version else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseLoaderVersion,
            GameSetupCheckState::Failed,
            format!("{acronym} loader is installed, but its version could not be detected."),
        ));
        return;
    };
    let for_runtime = runtime
        .map(|runtime| format!(" for game runtime {}", runtime_label(runtime)))
        .unwrap_or_default();

    let (state, message) = match reference {
        Reference::Release(expected) => {
            if loader_version == expected {
                (
                    GameSetupCheckState::Passed,
                    format!(
                        "{acronym} loader version {loader_version} is the release{for_runtime}."
                    ),
                )
            } else {
                (
                    GameSetupCheckState::Failed,
                    format!(
                        "{acronym} loader version {loader_version} is not {expected}, the \
                     release{for_runtime}; reinstall {acronym} {expected} so the loader and \
                     runtime DLL come from the same release."
                    ),
                )
            }
        }
        Reference::RuntimeDll(dll) => {
            if loader_version == &dll.version {
                (
                    GameSetupCheckState::Passed,
                    format!(
                        "{acronym} loader version {loader_version} matches {}.",
                        dll.name
                    ),
                )
            } else {
                (
                    GameSetupCheckState::Failed,
                    format!(
                        "{acronym} loader version {loader_version} does not match {} version {}; \
                     reinstall {acronym} so the loader and runtime DLL come from the same release.",
                        dll.name, dll.version
                    ),
                )
            }
        }
    };
    checks.push(GameSetupCheck::new(
        GameSetupCheckKind::XseLoaderVersion,
        state,
        message,
    ));
}

fn run_address_library_check(
    paths: &GameSetupResolvedPaths,
    info: Option<&VersionInfo>,
    registry: &VersionRegistry,
    checks: &mut Vec<GameSetupCheck>,
) {
    let Some(expected) = info.and_then(|info| info.address_library.as_ref()) else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::AddressLibrary,
            GameSetupCheckState::Unsupported,
            "No Address Library expectation is available for this game version.",
        ));
        return;
    };
    let Some(plugins_path) = &paths.plugins_path else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::AddressLibrary,
            GameSetupCheckState::Skipped,
            "Address Library check needs a resolved plugins folder.",
        ));
        return;
    };

    if !plugins_path.exists() {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::AddressLibrary,
            GameSetupCheckState::Failed,
            format!("Plugins folder not found at {}.", plugins_path.display()),
        ));
        return;
    }

    let expected_path = plugins_path.join(&expected.filename);
    if expected_path.exists() {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::AddressLibrary,
            GameSetupCheckState::Passed,
            format!("Address Library file {} is installed.", expected.filename),
        ));
        return;
    }

    let known_wrong = known_address_library_files(registry, info.map(|info| info.game.as_str()))
        .into_iter()
        .filter(|filename| filename != &expected.filename && plugins_path.join(filename).exists())
        .collect::<Vec<_>>();
    let details = if known_wrong.is_empty() {
        vec![format!("expected={}", expected.filename)]
    } else {
        known_wrong
            .into_iter()
            .map(|filename| format!("found known different file: {filename}"))
            .collect()
    };
    checks.push(GameSetupCheck::with_details(
        GameSetupCheckKind::AddressLibrary,
        GameSetupCheckState::Failed,
        "Expected Address Library file is not installed.",
        details,
    ));
}

fn run_xse_script_hash_checks(
    paths: &GameSetupResolvedPaths,
    info: Option<&VersionInfo>,
    hash_scope: &FileHashScope,
    checks: &mut Vec<GameSetupCheck>,
) {
    let Some(xse) = info.and_then(|info| info.xse.as_ref()) else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseScriptHashes,
            GameSetupCheckState::Unsupported,
            "No XSE script hash expectations are available for this game version.",
        ));
        return;
    };
    if xse.script_hashes.is_empty() {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseScriptHashes,
            GameSetupCheckState::Unsupported,
            format!("{} has no curated script hash expectations.", xse.acronym),
        ));
        return;
    }
    let Some(game_root) = &paths.game_root else {
        checks.push(GameSetupCheck::new(
            GameSetupCheckKind::XseScriptHashes,
            GameSetupCheckState::Skipped,
            "XSE script hash checks need a resolved game root.",
        ));
        return;
    };

    let scripts_root = game_root.join("Data").join("Scripts");
    let mut missing = 0usize;
    let mut mismatched = 0usize;
    let mut details = Vec::new();
    for (script, expected_hash) in &xse.script_hashes {
        let script_path = scripts_root.join(script);
        if !script_path.exists() {
            missing += 1;
            if details.len() < 10 {
                details.push(format!("missing {script}"));
            }
            continue;
        }
        match hash_scope.hash_file(&script_path) {
            Ok(actual) if actual.eq_ignore_ascii_case(expected_hash) => {}
            Ok(actual) => {
                mismatched += 1;
                if details.len() < 10 {
                    details.push(format!("{script} hash mismatch: actual={actual}"));
                }
            }
            Err(error) => {
                mismatched += 1;
                if details.len() < 10 {
                    details.push(format!("{script} hash failed: {error}"));
                }
            }
        }
    }

    let state = if missing == 0 && mismatched == 0 {
        GameSetupCheckState::Passed
    } else {
        GameSetupCheckState::Failed
    };
    checks.push(GameSetupCheck::with_details(
        GameSetupCheckKind::XseScriptHashes,
        state,
        format!(
            "Checked {} {} script file hashes; missing={}, mismatched={}.",
            xse.script_hashes.len(),
            xse.acronym,
            missing,
            mismatched
        ),
        details,
    ));
}

/// Normalize a raw game-version setup selection.
#[must_use]
pub fn normalize_game_setup_version_selection(value: &str) -> String {
    let normalized: String = value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect();
    match normalized.as_str() {
        "" | "auto" => "auto",
        "original" | "og" => "Original",
        "nextgen" | "ng" => "NextGen",
        "anniversaryedition" | "anniversary" | "ae" => "AnniversaryEdition",
        "vr" => "VR",
        _ => "auto",
    }
    .to_string()
}

/// Return whether saved paths are missing and Game Setup Intake should resolve them.
#[must_use]
pub fn game_setup_needs_path_detection(
    game_path: Option<&str>,
    docs_path: Option<&str>,
) -> (bool, bool) {
    let needs_game = game_path.is_none_or(|path| path.trim().is_empty());
    let needs_docs = docs_path.is_none_or(|path| path.trim().is_empty());
    (needs_game, needs_docs)
}

/// Return the game identity implied by an explicit Fallout 4 version selection.
fn game_id_for_selected_version(game_id: GameId, selected_version: &str) -> GameId {
    match (game_id, selected_version) {
        (GameId::Fallout4 | GameId::Fallout4VR, "VR") => GameId::Fallout4VR,
        (GameId::Fallout4 | GameId::Fallout4VR, "Original" | "NextGen" | "AnniversaryEdition") => {
            GameId::Fallout4
        }
        _ => game_id,
    }
}

/// Return the executable name to use before registry metadata has been resolved.
fn selected_version_exe_name(game_id: GameId, selected_version: &str) -> &'static str {
    game_id_for_selected_version(game_id, selected_version).exe_name()
}

/// Return the game identity implied by resolved Version Registry metadata.
fn game_id_for_version_info(game_id: GameId, info: Option<&VersionInfo>) -> GameId {
    let Some(info) = info else {
        return game_id;
    };

    // The Fallout 4 VR registry row keeps `game: Fallout4` for shared data,
    // while `is_vr`/`docs_name` identify the executable and documents shape.
    if matches!(info.game.as_str(), "Fallout4" | "Fallout4VR")
        && (info.is_vr || info.docs_name == "Fallout4VR" || info.id == "FO4_VR")
    {
        return GameId::Fallout4VR;
    }

    info.game.parse::<GameId>().unwrap_or(game_id)
}

/// Return the executable name to validate for resolved setup metadata.
fn version_info_exe_name(game_id: GameId, info: Option<&VersionInfo>) -> &'static str {
    game_id_for_version_info(game_id, info).exe_name()
}

/// Return the Windows registry product hint expected by `GamePathFinder`.
fn registry_product_name(game_id: GameId) -> &'static str {
    match game_id {
        GameId::Fallout4VR => "Fallout4",
        _ => game_id.as_str(),
    }
}

/// Return the documents INI basename for resolved setup metadata.
fn documents_game_name(game_id: GameId, info: Option<&VersionInfo>) -> &str {
    info.map(|info| info.docs_name.as_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| game_id.as_str())
}

/// Return the script extender type implied by registry XSE metadata.
fn xse_type_for_setup(game_id: GameId, info: Option<&VersionInfo>) -> XseType {
    info.and_then(|info| info.xse.as_ref())
        .and_then(|xse| xse.acronym.parse::<XseType>().ok())
        .unwrap_or_else(|| XseType::from_game_id(game_id_for_version_info(game_id, info)))
}

fn non_empty_pathbuf(path: PathBuf) -> Option<PathBuf> {
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

fn registry_auto_candidates(registry: &VersionRegistry, game_id: GameId) -> Vec<VersionInfo> {
    let default_id = registry
        .unknown_version_handling()
        .get_default(game_id.as_str());
    let mut candidates = Vec::new();
    for game_name in registry_game_names(game_id) {
        for info in registry.get_all_for_game(game_name, None) {
            if registry_info_matches_game_id(info, game_id, default_id)
                && !candidates
                    .iter()
                    .any(|candidate: &VersionInfo| candidate.id == info.id)
            {
                candidates.push(info.clone());
            }
        }
    }
    candidates
}

fn registry_game_names(game_id: GameId) -> &'static [&'static str] {
    match game_id {
        GameId::Fallout4 => &["Fallout4"],
        GameId::Fallout4VR => &["Fallout4VR", "Fallout4"],
        GameId::Skyrim | GameId::Starfield => &[],
    }
}

fn registry_info_matches_game_id(
    info: &VersionInfo,
    game_id: GameId,
    default_id: Option<&str>,
) -> bool {
    if default_id == Some(info.id.as_str()) {
        return true;
    }

    match game_id {
        GameId::Fallout4 => info.game == "Fallout4" && info.docs_name == "Fallout4",
        GameId::Fallout4VR => info.game == "Fallout4VR" || info.docs_name == "Fallout4VR",
        GameId::Skyrim | GameId::Starfield => info.game == game_id.as_str(),
    }
}

fn registry_id_for_selection(game_id: GameId, selected: &str) -> Option<&'static str> {
    match (game_id, selected) {
        (GameId::Fallout4 | GameId::Fallout4VR, "Original") => Some("FO4_OG"),
        (GameId::Fallout4 | GameId::Fallout4VR, "NextGen") => Some("FO4_NG"),
        (GameId::Fallout4 | GameId::Fallout4VR, "AnniversaryEdition") => Some("FO4_AE"),
        (GameId::Fallout4 | GameId::Fallout4VR, "VR") => Some("FO4_VR"),
        _ => None,
    }
}

fn match_confidence_name(confidence: MatchConfidence) -> &'static str {
    match confidence {
        MatchConfidence::Exact => "exact",
        MatchConfidence::Range => "range",
        MatchConfidence::Nearest => "nearest",
        MatchConfidence::Default => "default",
        MatchConfidence::Unknown => "unknown",
    }
}

fn known_address_library_files(registry: &VersionRegistry, game: Option<&str>) -> Vec<String> {
    let Some(game) = game else {
        return Vec::new();
    };
    registry
        .get_all_for_game(game, None)
        .into_iter()
        .filter_map(|info| info.address_library.as_ref())
        .map(|address_library| address_library.filename.clone())
        .collect()
}

#[cfg(test)]
#[path = "game_setup_intake_tests.rs"]
mod tests;
