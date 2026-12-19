//! Installed YAML Data selection and side-effect-limited inspection.

use crate::client_schemas;
use crate::explicit_yaml_data::{
    ExplicitYamlDataLoadError, GameDataRole, YamlDataContentIdentity, game_data_key,
    registered_game_data_role, validate_game, validate_ignore, validate_main,
};
use crate::yaml_cache::yaml_cache_dir_with_env;
use crate::yamldata::{YamlDataCore, parse_and_merge_yaml_content};
use classic_durable_publication as durable_publication;
use classic_shared_core::GameId;
use classic_shared_core::yaml::YamlOperations;
use classic_shared_core::yaml::{
    Compatibility, SchemaCompat, SchemaVersion, extract_schema_version, schema_compat_check,
};
use classic_version_registry_core::VersionRegistry;
use classic_vocabulary::Vocabulary;
#[cfg(unix)]
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use yaml_rust2::Yaml;

static LOCAL_IGNORE_BACKUP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// The update-eligible role being inspected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstalledYamlDataRole {
    /// Global Main YAML Data.
    Main,
    /// Selected-game YAML Data.
    Game,
}

impl Vocabulary for InstalledYamlDataRole {
    const VARIANTS: &'static [Self] = &[Self::Main, Self::Game];

    /// These tokens are frozen. They are the exact strings the Python and Node
    /// surfaces published (until ADR-0010 retired both) from two separate
    /// hand-written tables, so respelling one here would have broken every
    /// consumer of both at once. Note that they
    /// are *not* what this type's [`std::fmt::Display`] has ever rendered: that
    /// form is the Display Label below, and the two disagree on `Main`.
    fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Game => "game",
        }
    }

    /// The wording this type's [`std::fmt::Display`] already produced, preserved
    /// byte for byte because it is composed into user-facing prose — the
    /// `no usable Installed YAML Data source for {role}` load errors below, and
    /// the parse and empty-file labels in `parse_candidate`.
    ///
    /// The asymmetric capitalization is deliberate rather than an oversight, and
    /// is the clearest case in this crate for why a label cannot be derived from
    /// its token: `Main` names the global Main YAML Data, a glossary domain term,
    /// while `game` is the ordinary adjective in `selected-game YAML Data`.
    ///
    /// The Qt GUI writes `Game` from a ternary of its own in the same diagnostic
    /// position where the TUI prints this label, so the two frontends already
    /// disagree here. Adopting the contract does not fix that on its own — the
    /// GUI has no accessor to call yet — but it does give the fix somewhere to
    /// come from.
    fn label(self) -> &'static str {
        match self {
            Self::Main => "Main",
            Self::Game => "game",
        }
    }
}

impl std::fmt::Display for InstalledYamlDataRole {
    /// Renders the Display Label rather than the Vocabulary Token.
    ///
    /// The opposite of what `InfrastructureErrorStage` does in the Crash Log Scan
    /// Run contract, and for the opposite reason: every consumer of this `Display`
    /// splices it into a sentence a person reads, so rendering `main` here would
    /// put an identifier where prose belongs.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(Vocabulary::label(*self))
    }
}

/// The installed candidate that supplied a selected YAML Data file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstalledYamlDataProvenance {
    /// Canonical per-user updated candidate.
    Updated,
    /// Previous updated sibling used read-only because the canonical file was absent.
    Previous,
    /// Install-tree bundled candidate.
    Bundled,
}

impl Vocabulary for InstalledYamlDataProvenance {
    const VARIANTS: &'static [Self] = &[Self::Updated, Self::Previous, Self::Bundled];

    /// These tokens are frozen. They are the exact strings the Python surface
    /// already published from two separate hand-written tables — one in the
    /// config binding and one in the scan-run binding — so respelling one here
    /// breaks every consumer of both at once.
    fn as_str(self) -> &'static str {
        match self {
            Self::Updated => "updated",
            Self::Previous => "previous",
            Self::Bundled => "bundled",
        }
    }

    /// The one enum in this file whose wording never diverged: the CLI, the GUI,
    /// and the TUI all already render exactly these three words, so adopting
    /// them changes no shipped output. Each label equals its own token, which
    /// the contract permits — the forms are governed separately, not required
    /// to differ, and inventing prose here would make the labels worse.
    fn label(self) -> &'static str {
        match self {
            Self::Updated => "updated",
            Self::Previous => "previous",
            Self::Bundled => "bundled",
        }
    }
}

/// Stable category for an inspection diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstalledYamlDataDiagnosticKind {
    /// The per-user update cache could not be resolved.
    CacheUnavailable,
    /// A candidate was absent when it was required as the final fallback.
    Missing,
    /// A present candidate could not be read.
    Read,
    /// Candidate or Local Ignore bytes were not valid UTF-8.
    InvalidUtf8,
    /// Candidate or Local Ignore text was not valid YAML Data.
    Parse,
    /// A parsed candidate omitted or malformed its schema version.
    InvalidSchema,
    /// A candidate schema was outside the client-owned compatibility range.
    IncompatibleSchema,
    /// A candidate or Local Ignore document failed role-specific semantic validation.
    InvalidRoleData,
    /// Missing canonical Local Ignore YAML Data was created.
    ///
    /// Covers both provenances, distinguished by the diagnostic's message: newly
    /// generated from selected Main defaults, or adopted from a pre-`CLASSIC Data/`
    /// root-level `CLASSIC Ignore.yaml` left by an older install.
    LocalIgnoreGenerated,
    /// Malformed Local Ignore YAML Data was reset from retained selected-Main defaults.
    LocalIgnoreReset,
}

impl Vocabulary for InstalledYamlDataDiagnosticKind {
    const VARIANTS: &'static [Self] = &[
        Self::CacheUnavailable,
        Self::Missing,
        Self::Read,
        Self::InvalidUtf8,
        Self::Parse,
        Self::InvalidSchema,
        Self::IncompatibleSchema,
        Self::InvalidRoleData,
        Self::LocalIgnoreGenerated,
        Self::LocalIgnoreReset,
    ];

    /// These tokens are frozen. `invalid_utf8` in particular is the published
    /// spelling rather than the `invalid_utf_8` a mechanical snake_case of the
    /// variant name would produce, which is exactly why the core adopts the
    /// strings the bindings already shipped instead of deriving them.
    fn as_str(self) -> &'static str {
        match self {
            Self::CacheUnavailable => "cache_unavailable",
            Self::Missing => "missing",
            Self::Read => "read",
            Self::InvalidUtf8 => "invalid_utf8",
            Self::Parse => "parse",
            Self::InvalidSchema => "invalid_schema",
            Self::IncompatibleSchema => "incompatible_schema",
            Self::InvalidRoleData => "invalid_role_data",
            Self::LocalIgnoreGenerated => "local_ignore_generated",
            Self::LocalIgnoreReset => "local_ignore_reset",
        }
    }

    /// Four of these settle a divergence: the CLI and GUI rendered `cache
    /// unavailable`, `missing`, `read`, and `parse`, while the TUI rendered the
    /// descriptive forms below. The descriptive form is canonical because a
    /// frontend prints this label as a bare prefix before the diagnostic
    /// message, and `parse: <message>` does not tell a user that it describes a
    /// failure while `parse failure: <message>` does.
    ///
    /// The last two additionally apply glossary capitalization: `Local Ignore`
    /// is a domain term, and no mechanical transform of `local_ignore_reset`
    /// could know that — which is the reason labels are written out rather than
    /// derived from tokens.
    fn label(self) -> &'static str {
        match self {
            Self::CacheUnavailable => "update cache unavailable",
            Self::Missing => "missing candidate",
            Self::Read => "read failure",
            Self::InvalidUtf8 => "invalid UTF-8",
            Self::Parse => "parse failure",
            Self::InvalidSchema => "invalid schema",
            Self::IncompatibleSchema => "incompatible schema",
            Self::InvalidRoleData => "invalid role data",
            Self::LocalIgnoreGenerated => "Local Ignore generated",
            Self::LocalIgnoreReset => "Local Ignore reset",
        }
    }
}

/// Structured attribution for Installed YAML Data selection or local generation events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledYamlDataDiagnostic {
    role: Option<InstalledYamlDataRole>,
    candidate: Option<InstalledYamlDataProvenance>,
    path: Option<PathBuf>,
    kind: InstalledYamlDataDiagnosticKind,
    message: String,
}

impl InstalledYamlDataDiagnostic {
    /// Return the affected update-eligible role, or `None` for installation-wide and Local Ignore diagnostics.
    #[must_use]
    pub const fn role(&self) -> Option<InstalledYamlDataRole> {
        self.role
    }

    /// Return the rejected candidate kind, or `None` when the event is not candidate-specific.
    #[must_use]
    pub const fn candidate(&self) -> Option<InstalledYamlDataProvenance> {
        self.candidate
    }

    /// Return the affected path when the diagnostic is path-attributable.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Return the stable diagnostic category.
    #[must_use]
    pub const fn kind(&self) -> InstalledYamlDataDiagnosticKind {
        self.kind
    }

    /// Return an actionable human-readable explanation.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// One selected update-eligible YAML Data file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedYamlDataFile {
    role: InstalledYamlDataRole,
    provenance: InstalledYamlDataProvenance,
    schema_version: SchemaVersion,
    identity: YamlDataContentIdentity,
}

impl InspectedYamlDataFile {
    /// Return whether this is the Main or selected-game file.
    #[must_use]
    pub const fn role(&self) -> InstalledYamlDataRole {
        self.role
    }

    /// Return which installed candidate supplied the selected bytes.
    #[must_use]
    pub const fn provenance(&self) -> InstalledYamlDataProvenance {
        self.provenance
    }

    /// Return the compatible schema version parsed from the selected bytes.
    #[must_use]
    pub const fn schema_version(&self) -> SchemaVersion {
        self.schema_version
    }

    /// Return the SHA-256 and byte length derived from the selected bytes.
    #[must_use]
    pub const fn identity(&self) -> &YamlDataContentIdentity {
        &self.identity
    }
}

/// One installation root and typed game identity to inspect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledYamlDataInspectionRequest {
    /// CLASSIC installation root containing `CLASSIC Data/databases`.
    pub installation_root: PathBuf,
    /// Typed game identity used to select registered game YAML Data.
    pub game: GameId,
}

/// One installation root, typed game, and game-version mode to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledYamlDataLoadRequest {
    /// CLASSIC installation root containing `CLASSIC Data`.
    pub installation_root: PathBuf,
    /// Typed game identity used to select registered game YAML Data.
    pub game: GameId,
    /// Existing game-version mode used only for Version Registry metadata selection.
    pub selected_game_version: String,
}

/// How Local Ignore YAML Data entered an installed snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalIgnoreYamlDataState {
    /// A valid user-owned Local Ignore file already existed in the installation.
    Existing,
    /// Missing Local Ignore YAML Data was generated from selected Main defaults.
    Generated,
    /// Malformed Local Ignore bytes were retained but ignored for this operation only.
    ProceedWithoutIgnore,
    /// Malformed Local Ignore bytes were backed up and reset from retained defaults.
    ResetToDefault,
}

impl Vocabulary for LocalIgnoreYamlDataState {
    const VARIANTS: &'static [Self] = &[
        Self::Existing,
        Self::Generated,
        Self::ProceedWithoutIgnore,
        Self::ResetToDefault,
    ];

    /// These tokens are frozen. They are the exact strings the Python surface
    /// already published from the inlined `local_ignore_state` getter.
    fn as_str(self) -> &'static str {
        match self {
            Self::Existing => "existing",
            Self::Generated => "generated",
            Self::ProceedWithoutIgnore => "proceed_without_ignore",
            Self::ResetToDefault => "reset_to_default",
        }
    }

    /// `Generated` settles a divergence: the CLI and GUI rendered the bare
    /// `generated`, which says nothing about where the content came from, while
    /// the TUI rendered the descriptive form below. The descriptive form is
    /// canonical, and `Main` keeps its glossary capitalization as a domain term.
    ///
    /// `ProceedWithoutIgnore` also diverged (`proceed without Ignore` on the
    /// C++ frontends, `proceeded without ignore entries` on the TUI). Issue #163
    /// did not name it in its wording table, so the standing rule applies and
    /// the descriptive TUI form is adopted *verbatim*. Capitalizing `Ignore`
    /// into the domain term here would be a rewording rather than the glossary
    /// capitalization the contract allows, and this variant's wording is also
    /// the source the Crash Log Scan Run twin will delegate to — deciding it
    /// beyond what #163 settled would pre-empt that ticket.
    fn label(self) -> &'static str {
        match self {
            Self::Existing => "existing",
            Self::Generated => "generated from selected Main defaults",
            Self::ProceedWithoutIgnore => "proceeded without ignore entries",
            Self::ResetToDefault => "reset to default",
        }
    }
}

/// Selected update-eligible YAML Data facts from one inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledYamlDataInspection {
    requested_game: GameId,
    game_data_role: GameDataRole,
    main: InspectedYamlDataFile,
    game_file: InspectedYamlDataFile,
    diagnostics: Vec<InstalledYamlDataDiagnostic>,
}

#[derive(Debug, Clone)]
struct OwnedInstalledYamlDataFile {
    bytes: Box<[u8]>,
    yaml: Yaml,
    inspected: InspectedYamlDataFile,
    version_registry: Option<Arc<VersionRegistry>>,
}

#[derive(Debug, Clone)]
struct SelectedInstalledYamlData {
    requested_game: GameId,
    game_data_role: GameDataRole,
    main: OwnedInstalledYamlDataFile,
    game_file: OwnedInstalledYamlDataFile,
    diagnostics: Vec<InstalledYamlDataDiagnostic>,
}

#[derive(Debug, Clone)]
struct OwnedLocalIgnoreYamlData {
    bytes: Box<[u8]>,
    identity: YamlDataContentIdentity,
}

enum PreparedLocalIgnoreReset {
    Ready(Box<InstalledYamlDataSnapshot>),
    Unavailable { reason: String },
}

/// Which durable publication in the reset transaction failed.
///
/// Reset performs two publications with distinct published error codes, so a stage on its own
/// does not identify a failure. This is only needed where a failure is attributed, which is the
/// error mapping and the fault injection that drives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LocalIgnoreResetPublicationKind {
    Backup,
    Replacement,
}

/// Map a neutral publication failure onto this crate's published reset error codes.
///
/// `path` is the reset's own path for `kind`, not [`durable_publication::PublicationError::path`]:
/// a lock failure would otherwise report a lock file, and the published contract names the file
/// the user cares about. Lock variants are unreachable in practice because reset passes
/// [`durable_publication::LockPolicy::none`] and holds its own lock instead, but they are mapped
/// rather than panicked on so that a future policy change cannot turn into an abort.
fn project_publication_error(
    kind: LocalIgnoreResetPublicationKind,
    path: &Path,
    error: durable_publication::PublicationError,
) -> LocalIgnoreResetError {
    // Reread and byte-comparison failures are verification outcomes rather than publication
    // stages, and this crate publishes a separate code for them that carries no stage at all.
    let (stage, source) = match error {
        durable_publication::PublicationError::BackupUnreadable { source, .. } => {
            return LocalIgnoreResetError::BackupVerification {
                path: path.to_path_buf(),
                reason: source.to_string(),
            };
        }
        durable_publication::PublicationError::BackupMismatch { .. } => {
            return LocalIgnoreResetError::BackupVerification {
                path: path.to_path_buf(),
                reason: "published backup bytes differ from the retained malformed bytes"
                    .to_string(),
            };
        }
        durable_publication::PublicationError::Stage { stage, source, .. } => (stage, source),
        // A lock failure has no sequence stage of its own. `Publish` is the honest attribution:
        // nothing was staged, so the transaction failed at the point of making bytes visible.
        durable_publication::PublicationError::LockOpen { source, .. }
        | durable_publication::PublicationError::LockAcquire { source, .. } => {
            (LocalIgnoreResetPublicationStage::Publish, source)
        }
        // Install-only outcomes. Reset publishes only bytes it wrote itself and verifies no
        // digest against a manifest, so neither is reachable from this caller. They are mapped
        // rather than panicked on, for the same reason the lock variants are: a change to the
        // shared enum must not become an abort on a user-data path. `Write` is the honest
        // attribution — both say the staged bytes are not what they were meant to be.
        durable_publication::PublicationError::StagedUnreadable { source, .. } => {
            (LocalIgnoreResetPublicationStage::Write, source)
        }
        durable_publication::PublicationError::DigestMismatch { .. } => (
            LocalIgnoreResetPublicationStage::Write,
            std::io::Error::other("staged bytes did not match the expected digest"),
        ),
    };
    match kind {
        LocalIgnoreResetPublicationKind::Backup => LocalIgnoreResetError::BackupPublication {
            path: path.to_path_buf(),
            stage,
            source,
        },
        LocalIgnoreResetPublicationKind::Replacement => {
            LocalIgnoreResetError::ReplacementPublication {
                path: path.to_path_buf(),
                stage,
                source,
            }
        }
    }
}

#[rustfmt::skip]
#[cfg(test)] #[path = "installed_yaml_data_reset_fault.rs"] mod reset_fault;

/// Immutable parsed Installed YAML Data backed by the exact selected file bytes.
pub struct InstalledYamlDataSnapshot {
    yaml_data: YamlDataCore,
    version_registry: Arc<VersionRegistry>,
    simplify_remove_list: Vec<String>,
    requested_game: GameId,
    game_data_role: GameDataRole,
    main: OwnedInstalledYamlDataFile,
    game_file: OwnedInstalledYamlDataFile,
    local_ignore: OwnedLocalIgnoreYamlData,
    local_ignore_state: LocalIgnoreYamlDataState,
    diagnostics: Vec<InstalledYamlDataDiagnostic>,
}

/// Immutable recovery proposal for malformed existing Local Ignore YAML Data.
///
/// The plan owns the already selected Main and game snapshot, the exact malformed bytes,
/// and the selected-Main default state. Accepting a decision never reselects files.
pub struct LocalIgnoreRecoveryPlan {
    proceed_without_ignore_snapshot: InstalledYamlDataSnapshot,
    local_ignore_path: PathBuf,
    backup_directory: PathBuf,
    reset: PreparedLocalIgnoreReset,
    selected_game_version: String,
}

/// Typed result of attempting to reset malformed Local Ignore YAML Data.
#[derive(Debug)]
pub enum LocalIgnoreResetOutcome {
    /// The malformed bytes were durably backed up and retained defaults became authoritative.
    Reset(LocalIgnoreResetResult),
    /// The canonical file no longer matched the identity retained by the recovery plan.
    Conflict(LocalIgnoreResetConflict),
}

/// Identity mismatch that prevented a Local Ignore reset from overwriting newer state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalIgnoreResetConflict {
    expected_identity: YamlDataContentIdentity,
    actual_identity: Option<YamlDataContentIdentity>,
    backup_path: Option<PathBuf>,
}

impl LocalIgnoreResetConflict {
    /// Return the malformed-file identity against which the caller approved reset.
    #[must_use]
    pub const fn expected_identity(&self) -> &YamlDataContentIdentity {
        &self.expected_identity
    }

    /// Return the current canonical identity, or `None` when the file was removed.
    #[must_use]
    pub const fn actual_identity(&self) -> Option<&YamlDataContentIdentity> {
        self.actual_identity.as_ref()
    }

    /// Return the verified backup retained before a late conflict, when one was published.
    #[must_use]
    pub fn backup_path(&self) -> Option<&Path> {
        self.backup_path.as_deref()
    }
}

/// Successful durable Local Ignore reset and the retained operation snapshot it completed.
#[derive(Debug)]
pub struct LocalIgnoreResetResult {
    snapshot: Box<InstalledYamlDataSnapshot>,
    local_ignore_path: PathBuf,
    backup_path: PathBuf,
    malformed_local_ignore_identity: YamlDataContentIdentity,
    backup_identity: YamlDataContentIdentity,
    replacement_identity: YamlDataContentIdentity,
}

impl LocalIgnoreResetResult {
    /// Return the reset-ready snapshot built from the already selected Main and game bytes.
    #[must_use]
    pub const fn snapshot(&self) -> &InstalledYamlDataSnapshot {
        &self.snapshot
    }

    /// Consume the reset result and return its retained Installed YAML Data snapshot.
    #[must_use]
    pub fn into_snapshot(self) -> InstalledYamlDataSnapshot {
        *self.snapshot
    }

    /// Return the canonical Local Ignore path that was reset.
    #[must_use]
    pub fn local_ignore_path(&self) -> &Path {
        &self.local_ignore_path
    }

    /// Return the durable byte-exact backup path verified before replacement.
    #[must_use]
    pub fn backup_path(&self) -> &Path {
        &self.backup_path
    }

    /// Return the malformed identity observed when the recovery plan was created.
    #[must_use]
    pub const fn malformed_local_ignore_identity(&self) -> &YamlDataContentIdentity {
        &self.malformed_local_ignore_identity
    }

    /// Return the identity independently verified from the durable backup bytes.
    #[must_use]
    pub const fn backup_identity(&self) -> &YamlDataContentIdentity {
        &self.backup_identity
    }

    /// Return the identity of the retained defaults published as the replacement.
    #[must_use]
    pub const fn replacement_identity(&self) -> &YamlDataContentIdentity {
        &self.replacement_identity
    }

    /// Return selection, malformed-file, and successful-reset diagnostics.
    #[must_use]
    pub fn diagnostics(&self) -> &[InstalledYamlDataDiagnostic] {
        self.snapshot.diagnostics()
    }
}

/// Durable publication stage attributed by a Local Ignore reset failure.
///
/// This is the workspace's single stage vocabulary — [`durable_publication::PublicationStage`] —
/// under the name this crate publishes for it. The five variants were always spelled identically
/// to the shared ones, terminal `Publish` included, so nothing but the name was ever this crate's
/// own: `Create`, `Write`, `Flush`, `Sync`, and `Publish` reach the CXX bridge byte for byte as
/// before, and its frozen FFI enum (and the since-retired Node binding's mirror) stayed unchanged.
///
/// Contrast `classic-user-settings-core`, whose terminal stage is named `Replace` and whose
/// published `commit_replace_failed` code therefore cannot be an alias of the shared vocabulary.
/// The symmetry here is a fact about these two enums, not a rule about callers.
///
/// Aliasing also inherits the shared type's inherent API, of which one item is a hazard worth
/// naming: `Display` and `as_str` render the *lowercase* `"publish"`, while `Debug` renders
/// `Publish`. [`LocalIgnoreResetError`]'s messages interpolate `{stage:?}`, so a `{stage}` typo
/// would lowercase a published message instead of failing to compile. A test pins the `Debug`
/// spelling for exactly that reason.
pub type LocalIgnoreResetPublicationStage = durable_publication::PublicationStage;

/// Operational failure encountered while publishing a Local Ignore reset.
#[derive(Debug, Error)]
pub enum LocalIgnoreResetError {
    /// The selected Main defaults retained by the plan were unusable.
    #[error("retained selected Main defaults cannot reset Local Ignore YAML Data `{}`: {reason}", path.display()
    )]
    DefaultsUnavailable {
        /// Canonical Local Ignore path that would have been reset.
        path: PathBuf,
        /// Stable validation detail captured when the recovery plan was created.
        reason: String,
    },
    /// The canonical Local Ignore file could not be opened and locked for the critical section.
    #[error("failed to lock Local Ignore YAML Data `{}` for reset: {source}", path.display())]
    Lock {
        /// Canonical Local Ignore path.
        path: PathBuf,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// The authoritative Local Ignore bytes could not be read during conflict protection.
    #[error("failed to read Local Ignore YAML Data `{}` during reset: {source}", path.display())]
    Read {
        /// Canonical Local Ignore path.
        path: PathBuf,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// The config-owned Local Ignore backup directory could not be created.
    #[error("failed to create Local Ignore backup directory `{}`: {source}", path.display())]
    BackupDirectory {
        /// Backup directory that could not be prepared.
        path: PathBuf,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// The byte-exact backup could not be durably published.
    #[error("failed to publish Local Ignore backup `{}` at {stage:?}: {source}", path.display())]
    BackupPublication {
        /// Intended durable backup path.
        path: PathBuf,
        /// Publication boundary that failed.
        stage: LocalIgnoreResetPublicationStage,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// The published backup could not be reread or did not match the retained malformed bytes.
    #[error("failed to verify Local Ignore backup `{}`: {reason}", path.display())]
    BackupVerification {
        /// Published backup path.
        path: PathBuf,
        /// Stable verification detail.
        reason: String,
    },
    /// Retained defaults could not be published durably at the canonical path.
    ///
    #[error("failed to publish Local Ignore replacement `{}` at {stage:?}: {source}", path.display()
    )]
    ReplacementPublication {
        /// Canonical Local Ignore path.
        path: PathBuf,
        /// Publication boundary that failed.
        stage: LocalIgnoreResetPublicationStage,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// Replacement is visible and recoverable from its verified backup, but not proven durable.
    #[error(
        "Local Ignore replacement `{}` is visible but durability is unconfirmed; verified backup is `{}`: {source}",
        receipt.path.display(),
        receipt.backup_path.display()
    )]
    ReplacementDurabilityUnknown {
        /// Boxed recovery facts keep the operational error enum cheap to return.
        receipt: Box<LocalIgnoreResetDurabilityReceipt>,
        /// Parent-directory synchronization failure that prevented durability confirmation.
        #[source]
        source: std::io::Error,
    },
}

/// Recovery facts for a visible Local Ignore replacement whose durability is unconfirmed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalIgnoreResetDurabilityReceipt {
    /// Canonical Local Ignore path now containing the complete retained defaults.
    pub path: PathBuf,
    /// Durable byte-exact backup published before replacement.
    pub backup_path: PathBuf,
    /// Identity of the malformed bytes retained by the recovery plan.
    pub malformed_identity: YamlDataContentIdentity,
    /// Identity independently verified from the durable backup bytes.
    pub backup_identity: YamlDataContentIdentity,
    /// Identity of the complete retained defaults now visible at the canonical path.
    pub replacement_identity: YamlDataContentIdentity,
}

// A custom formatter prevents private retained bytes and parsed YAML documents from becoming
// observable through a derived `Debug` implementation.
impl std::fmt::Debug for InstalledYamlDataSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("InstalledYamlDataSnapshot")
            .field("requested_game", &self.requested_game)
            .field("game_data_role", &self.game_data_role)
            .field("main", &self.main.inspected)
            .field("game_file", &self.game_file.inspected)
            .field("local_ignore_identity", &self.local_ignore.identity)
            .field("local_ignore_state", &self.local_ignore_state)
            .field("diagnostics", &self.diagnostics)
            .finish_non_exhaustive()
    }
}

impl InstalledYamlDataSnapshot {
    /// Return parsed YAML Data derived only from the retained selected bytes.
    #[must_use]
    pub const fn yaml_data(&self) -> &YamlDataCore {
        &self.yaml_data
    }

    /// Return the immutable Version Registry derived from the retained selected Main bytes
    /// (or compile-time embedded defaults when the Main YAML omitted `Version_Registry`).
    #[must_use]
    pub const fn version_registry(&self) -> &Arc<VersionRegistry> {
        &self.version_registry
    }

    /// Return simplify-log removal entries parsed from the retained selected Main bytes.
    ///
    /// Keeping this data on the snapshot lets operation consumers preserve simplify behavior
    /// without reopening a mutable installed Main path after selection.
    #[must_use]
    pub fn simplify_remove_list(&self) -> &[String] {
        &self.simplify_remove_list
    }

    /// Return the typed game requested by the caller.
    #[must_use]
    pub const fn game(&self) -> GameId {
        self.requested_game
    }

    /// Return the registered data role used for the selected game file.
    #[must_use]
    pub const fn game_data_role(&self) -> GameDataRole {
        self.game_data_role
    }

    /// Return the independently selected Main file facts.
    #[must_use]
    pub const fn main(&self) -> &InspectedYamlDataFile {
        &self.main.inspected
    }

    /// Return the independently selected game file facts.
    #[must_use]
    pub const fn game_file(&self) -> &InspectedYamlDataFile {
        &self.game_file.inspected
    }

    /// Return how Local Ignore YAML Data entered this snapshot.
    #[must_use]
    pub const fn local_ignore_state(&self) -> LocalIgnoreYamlDataState {
        self.local_ignore_state
    }

    /// Return the identity derived from the exact retained Local Ignore bytes.
    ///
    /// For [`LocalIgnoreYamlDataState::ProceedWithoutIgnore`], this identifies the malformed
    /// installed bytes retained for recovery attribution; the current operation uses no entries.
    #[must_use]
    pub const fn local_ignore_identity(&self) -> &YamlDataContentIdentity {
        &self.local_ignore.identity
    }

    /// Return structured fallback, cache-resolution, and generation diagnostics.
    #[must_use]
    pub fn diagnostics(&self) -> &[InstalledYamlDataDiagnostic] {
        &self.diagnostics
    }
}

// A custom formatter keeps retained malformed/default bytes and parsed YAML documents private.
impl std::fmt::Debug for LocalIgnoreRecoveryPlan {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LocalIgnoreRecoveryPlan")
            .field("game", &self.proceed_without_ignore_snapshot.game())
            .field("main", &self.proceed_without_ignore_snapshot.main())
            .field(
                "game_file",
                &self.proceed_without_ignore_snapshot.game_file(),
            )
            .field("local_ignore_path", &self.local_ignore_path)
            .field(
                "malformed_local_ignore_identity",
                &self.proceed_without_ignore_snapshot.local_ignore_identity(),
            )
            .field(
                "default_local_ignore_identity",
                &self.default_local_ignore_identity(),
            )
            .field(
                "default_local_ignore_unavailable_reason",
                &match &self.reset {
                    PreparedLocalIgnoreReset::Ready(_) => None,
                    PreparedLocalIgnoreReset::Unavailable { reason } => Some(reason),
                },
            )
            .field("selected_game_version", &self.selected_game_version)
            .field(
                "diagnostics",
                &self.proceed_without_ignore_snapshot.diagnostics(),
            )
            .finish_non_exhaustive()
    }
}

impl LocalIgnoreRecoveryPlan {
    /// Borrows the retained Proceed Without Ignore snapshot for workspace-owned preparation.
    ///
    /// This hidden seam lets the Crash Log Scan coordinator prepare intake before presenting
    /// recovery without transferring, cloning, or serializing the retained snapshot. Callers
    /// still must consume this plan through [`Self::proceed_without_ignore`] before analysis.
    #[doc(hidden)]
    #[must_use]
    pub fn snapshot_for_scan_preparation(&self) -> &InstalledYamlDataSnapshot {
        &self.proceed_without_ignore_snapshot
    }

    /// Return the typed game retained by the already selected snapshot.
    #[must_use]
    pub const fn game(&self) -> GameId {
        self.proceed_without_ignore_snapshot.game()
    }

    /// Return the registered game-data role retained by the already selected snapshot.
    #[must_use]
    pub const fn game_data_role(&self) -> GameDataRole {
        self.proceed_without_ignore_snapshot.game_data_role()
    }

    /// Return the retained independently selected Main file facts.
    #[must_use]
    pub const fn main(&self) -> &InspectedYamlDataFile {
        self.proceed_without_ignore_snapshot.main()
    }

    /// Return the retained independently selected game file facts.
    #[must_use]
    pub const fn game_file(&self) -> &InspectedYamlDataFile {
        self.proceed_without_ignore_snapshot.game_file()
    }

    /// Return the canonical malformed Local Ignore path observed by this plan.
    #[must_use]
    pub fn local_ignore_path(&self) -> &Path {
        &self.local_ignore_path
    }

    /// Return the identity of the exact malformed Local Ignore bytes observed by this plan.
    #[must_use]
    pub const fn malformed_local_ignore_identity(&self) -> &YamlDataContentIdentity {
        self.proceed_without_ignore_snapshot.local_ignore_identity()
    }

    /// Return the identity of validated selected-Main defaults retained for recovery, if usable.
    ///
    /// Invalid or unavailable defaults do not prevent Proceed Without Ignore because that
    /// decision does not read or publish them.
    #[must_use]
    pub fn default_local_ignore_identity(&self) -> Option<&YamlDataContentIdentity> {
        match &self.reset {
            PreparedLocalIgnoreReset::Ready(snapshot) => Some(snapshot.local_ignore_identity()),
            PreparedLocalIgnoreReset::Unavailable { .. } => None,
        }
    }

    /// Return the retained Version Registry selection mode for the interrupted operation.
    #[must_use]
    pub fn selected_game_version(&self) -> &str {
        &self.selected_game_version
    }

    /// Return retained selection and malformed Local Ignore diagnostics.
    #[must_use]
    pub fn diagnostics(&self) -> &[InstalledYamlDataDiagnostic] {
        self.proceed_without_ignore_snapshot.diagnostics()
    }

    /// Complete the retained operation with no Local Ignore entries and no filesystem writes.
    ///
    /// The returned snapshot owns the same selected Main/game bytes and malformed-file identity
    /// captured when recovery became necessary. The empty ignore list applies only to this
    /// snapshot; a later installed load will encounter the malformed file again.
    #[must_use]
    pub fn proceed_without_ignore(self) -> InstalledYamlDataSnapshot {
        self.proceed_without_ignore_snapshot
    }

    /// Durably back up malformed bytes and atomically publish retained selected-Main defaults.
    ///
    /// This synchronous call is the reset's explicit non-interruptible critical section. A scan
    /// coordinator checks cancellation immediately before entering; once called, reset never
    /// polls cancellation or yields until it has either preserved the original as authoritative
    /// or completed the verified backup and atomic replacement. The selected Main, game, and
    /// replacement bytes all come from this plan and are never reselected.
    ///
    /// # Errors
    ///
    /// Returns a stage-specific [`LocalIgnoreResetError`] before replacement becomes
    /// authoritative. [`LocalIgnoreResetError::ReplacementDurabilityUnknown`] is distinct: the
    /// complete replacement is visible and recoverable from its verified backup, but the namespace
    /// durability barrier failed. A typed [`LocalIgnoreResetOutcome::Conflict`] means the malformed
    /// file was changed or removed after this plan was created and was not overwritten.
    pub fn reset_to_default(self) -> Result<LocalIgnoreResetOutcome, LocalIgnoreResetError> {
        let Self {
            proceed_without_ignore_snapshot,
            local_ignore_path,
            backup_directory,
            reset,
            selected_game_version: _,
        } = self;
        let expected_bytes = proceed_without_ignore_snapshot.local_ignore.bytes;
        let expected_identity = proceed_without_ignore_snapshot.local_ignore.identity;
        let _reset_lock = match acquire_local_ignore_reset_lock(&local_ignore_path) {
            Ok(lock) => lock,
            Err(durable_publication::PublicationError::LockOpen { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                let current = read_reset_canonical(&local_ignore_path)?;
                return Ok(LocalIgnoreResetOutcome::Conflict(
                    LocalIgnoreResetConflict {
                        expected_identity,
                        actual_identity: current
                            .as_deref()
                            .map(YamlDataContentIdentity::from_bytes),
                        backup_path: None,
                    },
                ));
            }
            Err(error) => return Err(project_reset_lock_error(&local_ignore_path, error)),
        };
        let current = read_reset_canonical(&local_ignore_path)?;
        if current.as_deref() != Some(expected_bytes.as_ref()) {
            return Ok(LocalIgnoreResetOutcome::Conflict(
                LocalIgnoreResetConflict {
                    expected_identity,
                    actual_identity: current.as_deref().map(YamlDataContentIdentity::from_bytes),
                    backup_path: None,
                },
            ));
        }
        let PreparedLocalIgnoreReset::Ready(mut reset_snapshot) = reset else {
            let PreparedLocalIgnoreReset::Unavailable { reason } = reset else {
                unreachable!("Local Ignore reset preparation has only two states")
            };
            return Err(LocalIgnoreResetError::DefaultsUnavailable {
                path: local_ignore_path,
                reason,
            });
        };

        create_local_ignore_backup_directory(&backup_directory)?;
        let backup_path = unique_local_ignore_backup_path(&backup_directory, &expected_identity);

        // Durable Publication owns the backup half: a unique-path publication that refuses to
        // clobber, a reread from disk, and a byte-comparison that aborts before anything at the
        // canonical path is touched. Backup *location* stays here, which is why the module is
        // handed a finished path rather than a directory.
        //
        // The reset transaction already holds `.classic-local-ignore-reset.lock` two directories
        // above the canonical file through `LockPolicy::at`, spanning the conflict check, this
        // backup, the recheck below, and the replacement — wider than any single publication call
        // could lock. Taking no additional lock on the individual calls avoids adding a lock file
        // beside the user's editable data.
        let published_backup = durable_publication::publish_verified_backup(
            durable_publication::VerifiedBackup::unique(&backup_path, &expected_bytes),
        )
        .map_err(|error| {
            project_publication_error(LocalIgnoreResetPublicationKind::Backup, &backup_path, error)
        })?;
        // Require the backup to be *durable*, not merely readable, before replacing the canonical
        // file. The module's reread proves the right bytes are visible now; it says nothing about
        // whether the backup's directory entry survives a crash. Continuing on an unproven entry
        // would replace the only other copy of the user's malformed file while the thing meant to
        // protect it might not come back — the exact loss this whole sequence exists to prevent.
        //
        // Reported as a Backup-stage `Sync` publication failure rather than a new error kind: it
        // is a backup that did not reach the durability barrier, which is what that stage already
        // means, and reusing it keeps the frozen reset stage vocabulary and every binding's stable
        // codes unchanged. The canonical Local Ignore is untouched on this path.
        if let durable_publication::Durability::Unknown(source) = published_backup.into_durability()
        {
            return Err(project_publication_error(
                LocalIgnoreResetPublicationKind::Backup,
                &backup_path,
                durable_publication::PublicationError::Stage {
                    stage: durable_publication::PublicationStage::Sync,
                    path: backup_path.clone(),
                    source,
                },
            ));
        }
        // The module proved the bytes on disk equal `expected_bytes`, so hashing the retained
        // copy attests the backup exactly as rehashing the reread bytes did before.
        let backup_identity = YamlDataContentIdentity::from_bytes(&expected_bytes);

        let replacement_bytes = reset_snapshot.local_ignore.bytes.clone();
        let replacement_identity = reset_snapshot.local_ignore.identity.clone();

        #[cfg(test)]
        reset_fault::after_verified_backup();

        // Stage the replacement *before* rechecking, so that everything that can fail is already
        // behind us and only the final move separates the check from the replacement. That
        // ordering is the whole value of the check: this path holds no lock against a
        // non-CLASSIC writer such as the user's own editor, so the gap between reading the
        // canonical bytes and replacing them is the exposure, and staging first collapses that
        // gap to the move alone.
        let staged = durable_publication::stage(&local_ignore_path, &replacement_bytes).map_err(
            |error| {
                project_publication_error(
                    LocalIgnoreResetPublicationKind::Replacement,
                    &local_ignore_path,
                    error,
                )
            },
        )?;

        // Conflict policy stays here, deliberately adjacent to the replacement: a change that
        // landed while the backup was publishing must be preserved and reported with the backup
        // that now exists, never overwritten.
        //
        // Not `read_reset_canonical`, despite the identical read: a failure here is attributed to
        // the replacement rather than reported as `Read`, because by this point a verified backup
        // exists and the transaction the user is waiting on is the replacement.
        let current = match std::fs::read(&local_ignore_path) {
            Ok(bytes) => Some(bytes),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => None,
            Err(source) => {
                return Err(LocalIgnoreResetError::ReplacementPublication {
                    path: local_ignore_path,
                    stage: LocalIgnoreResetPublicationStage::Publish,
                    source,
                });
            }
        };
        if current.as_deref() != Some(expected_bytes.as_ref()) {
            return Ok(LocalIgnoreResetOutcome::Conflict(
                LocalIgnoreResetConflict {
                    expected_identity,
                    actual_identity: current.as_deref().map(YamlDataContentIdentity::from_bytes),
                    backup_path: Some(backup_path),
                },
            ));
        }

        let replacement = staged.publish().map_err(|error| {
            project_publication_error(
                LocalIgnoreResetPublicationKind::Replacement,
                &local_ignore_path,
                error,
            )
        })?;
        // This caller is the one that reports durability uncertainty rather than discarding it:
        // the replacement is visible and recoverable from its verified backup, but the namespace
        // entry is not proven to survive a crash, and the user is told which is which.
        #[cfg(test)]
        let durability = if reset_fault::replacement_durability_unknown() {
            durable_publication::Durability::Unknown(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected post-publish replacement directory sync failure",
            ))
        } else {
            replacement.into_durability()
        };
        #[cfg(not(test))]
        let durability = replacement.into_durability();
        if let durable_publication::Durability::Unknown(source) = durability {
            return Err(LocalIgnoreResetError::ReplacementDurabilityUnknown {
                receipt: Box::new(LocalIgnoreResetDurabilityReceipt {
                    path: local_ignore_path,
                    backup_path,
                    malformed_identity: expected_identity,
                    backup_identity,
                    replacement_identity,
                }),
                source,
            });
        }

        reset_snapshot.diagnostics.push(InstalledYamlDataDiagnostic {
            role: None,
            candidate: None,
            path: Some(local_ignore_path.clone()),
            kind: InstalledYamlDataDiagnosticKind::LocalIgnoreReset,
            message: format!(
                "reset malformed Local Ignore YAML Data from retained selected Main defaults; byte-exact backup verified at {}",
                backup_path.display()
            ),
        });
        Ok(LocalIgnoreResetOutcome::Reset(LocalIgnoreResetResult {
            snapshot: reset_snapshot,
            local_ignore_path,
            backup_path,
            malformed_local_ignore_identity: expected_identity,
            backup_identity,
            replacement_identity,
        }))
    }
}

/// Build a process-unique backup name while retaining the malformed content identity in its stem.
fn unique_local_ignore_backup_path(
    directory: &Path,
    identity: &YamlDataContentIdentity,
) -> PathBuf {
    let unix_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = LOCAL_IGNORE_BACKUP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    directory.join(format!(
        "CLASSIC Ignore.yaml.{}.{}-{}-{}.bak",
        identity.sha256_hex(),
        unix_nanos,
        std::process::id(),
        sequence
    ))
}

/// Acquire the config-owned installation lock held across conflict check, backup, and replacement.
fn acquire_local_ignore_reset_lock(
    path: &Path,
) -> Result<Option<durable_publication::PublicationLock>, durable_publication::PublicationError> {
    let lock_parent = path
        .parent()
        .and_then(Path::parent)
        .or_else(|| path.parent())
        .unwrap_or_else(|| Path::new("."));
    let lock_path = lock_parent.join(".classic-local-ignore-reset.lock");
    durable_publication::LockPolicy::at(lock_path).acquire(path)
}

/// Unwrap or wrap a neutral [`durable_publication::PublicationError`] as [`std::io::Error`].
fn publication_error_to_io_error(error: durable_publication::PublicationError) -> std::io::Error {
    match error {
        durable_publication::PublicationError::LockOpen { source, .. }
        | durable_publication::PublicationError::LockAcquire { source, .. }
        | durable_publication::PublicationError::Stage { source, .. }
        | durable_publication::PublicationError::BackupUnreadable { source, .. }
        | durable_publication::PublicationError::StagedUnreadable { source, .. } => source,
        other @ (durable_publication::PublicationError::DigestMismatch { .. }
        | durable_publication::PublicationError::BackupMismatch { .. }) => {
            std::io::Error::other(other)
        }
    }
}

/// Project a neutral publication lock failure onto [`LocalIgnoreResetError::Lock`].
fn project_reset_lock_error(
    local_ignore_path: &Path,
    error: durable_publication::PublicationError,
) -> LocalIgnoreResetError {
    LocalIgnoreResetError::Lock {
        path: local_ignore_path.to_path_buf(),
        source: publication_error_to_io_error(error),
    }
}

/// Create and durably record the config-owned backup directory hierarchy before publication.
fn create_local_ignore_backup_directory(path: &Path) -> Result<(), LocalIgnoreResetError> {
    std::fs::create_dir_all(path).map_err(|source| LocalIgnoreResetError::BackupDirectory {
        path: path.to_path_buf(),
        source,
    })?;
    sync_local_ignore_backup_directory_chain(path)
}

/// Synchronize each installation-owned directory entry used by the backup path on Unix.
#[cfg(unix)]
fn sync_local_ignore_backup_directory_chain(path: &Path) -> Result<(), LocalIgnoreResetError> {
    // The backup path is `<installation>/CLASSIC Backup/YAML Data/Local Ignore`; syncing from
    // the installation root downward makes every newly created directory entry durable before
    // the byte-exact backup itself is published.
    let mut directories = path.ancestors().take(4).collect::<Vec<_>>();
    directories.reverse();
    for directory in directories {
        let handle =
            File::open(directory).map_err(|source| LocalIgnoreResetError::BackupDirectory {
                path: directory.to_path_buf(),
                source,
            })?;
        handle
            .sync_all()
            .map_err(|source| LocalIgnoreResetError::BackupDirectory {
                path: directory.to_path_buf(),
                source,
            })?;
    }
    Ok(())
}

/// Windows journals directory creation metadata; std exposes no directory fsync handle.
#[cfg(not(unix))]
fn sync_local_ignore_backup_directory_chain(_path: &Path) -> Result<(), LocalIgnoreResetError> {
    Ok(())
}

/// Read the canonical reset path while preserving removal as conflict data.
fn read_reset_canonical(path: &Path) -> Result<Option<Vec<u8>>, LocalIgnoreResetError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(LocalIgnoreResetError::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Expected outcomes from loading Installed YAML Data.
#[derive(Debug)]
pub enum InstalledYamlDataLoadOutcome {
    /// Main, game, and valid Local Ignore data were loaded into one immutable snapshot.
    Ready(InstalledYamlDataSnapshot),
    /// Existing Local Ignore data is malformed and requires an explicit caller decision.
    LocalIgnoreRecoveryRequired(LocalIgnoreRecoveryPlan),
}

impl InstalledYamlDataInspection {
    /// Return the typed game requested by the caller.
    #[must_use]
    pub const fn game(&self) -> GameId {
        self.requested_game
    }

    /// Return the registered data role used for the selected game file.
    #[must_use]
    pub const fn game_data_role(&self) -> GameDataRole {
        self.game_data_role
    }

    /// Return the independently selected Main file facts.
    #[must_use]
    pub const fn main(&self) -> &InspectedYamlDataFile {
        &self.main
    }

    /// Return the independently selected game file facts.
    #[must_use]
    pub const fn game_file(&self) -> &InspectedYamlDataFile {
        &self.game_file
    }

    /// Return structured fallback and cache-resolution diagnostics.
    #[must_use]
    pub fn diagnostics(&self) -> &[InstalledYamlDataDiagnostic] {
        &self.diagnostics
    }
}

/// Selected `CLASSIC_Interface.help_popup_main` prose plus provenance and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledHelpPopupMain {
    text: String,
    provenance: InstalledYamlDataProvenance,
    diagnostics: Vec<InstalledYamlDataDiagnostic>,
}

impl InstalledHelpPopupMain {
    /// Return the trimmed non-empty `CLASSIC_Interface.help_popup_main` prose.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Return which installed candidate supplied the selected help prose.
    #[must_use]
    pub const fn provenance(&self) -> InstalledYamlDataProvenance {
        self.provenance
    }

    /// Return structured fallback and cache-resolution diagnostics observed during selection.
    #[must_use]
    pub fn diagnostics(&self) -> &[InstalledYamlDataDiagnostic] {
        &self.diagnostics
    }
}

/// Failures that prevent loading usable `CLASSIC_Interface.help_popup_main` prose.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum InstalledHelpPopupMainError {
    /// Neither updated nor bundled Main YAML Data supplied usable `CLASSIC_Interface.help_popup_main` text.
    #[error("{}", format_no_usable_main_source("Main help text", diagnostics))]
    NoUsableSource {
        /// Every actionable diagnostic observed before selection failed.
        diagnostics: Vec<InstalledYamlDataDiagnostic>,
    },
}

/// Selected `Version_Registry` snapshot plus provenance and diagnostics.
#[derive(Debug, Clone)]
pub struct InstalledVersionRegistry {
    registry: Arc<VersionRegistry>,
    provenance: InstalledYamlDataProvenance,
    diagnostics: Vec<InstalledYamlDataDiagnostic>,
}

impl InstalledVersionRegistry {
    /// Return the selected immutable Version Registry snapshot.
    #[must_use]
    pub const fn registry(&self) -> &Arc<VersionRegistry> {
        &self.registry
    }

    /// Consume this result and return the selected Version Registry `Arc`.
    #[must_use]
    pub fn into_registry(self) -> Arc<VersionRegistry> {
        self.registry
    }

    /// Return which installed candidate supplied the selected Version Registry.
    #[must_use]
    pub const fn provenance(&self) -> InstalledYamlDataProvenance {
        self.provenance
    }

    /// Return structured fallback and cache-resolution diagnostics observed during selection.
    #[must_use]
    pub fn diagnostics(&self) -> &[InstalledYamlDataDiagnostic] {
        &self.diagnostics
    }
}

/// Failures that prevent loading a usable `Version_Registry` section from Installed YAML Data.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum InstalledVersionRegistryError {
    /// Neither updated nor bundled Main YAML Data supplied a usable `Version_Registry` section.
    #[error("{}", format_no_usable_main_source("Version Registry", diagnostics))]
    NoUsableSource {
        /// Every actionable diagnostic observed before selection failed.
        diagnostics: Vec<InstalledYamlDataDiagnostic>,
    },
}

fn format_no_usable_main_source(
    target: &str,
    diagnostics: &[InstalledYamlDataDiagnostic],
) -> String {
    if diagnostics.is_empty() {
        return format!("no usable Installed YAML Data source for {target}");
    }
    let details = diagnostics
        .iter()
        .map(format_installed_yaml_data_diagnostic_summary)
        .collect::<Vec<_>>()
        .join("; ");
    format!("no usable Installed YAML Data source for {target}: {details}")
}

fn format_installed_yaml_data_diagnostic_summary(
    diagnostic: &InstalledYamlDataDiagnostic,
) -> String {
    let kind = diagnostic.kind().label();
    let message = diagnostic.message();
    match (diagnostic.candidate(), diagnostic.path()) {
        (Some(candidate), Some(path)) => {
            format!(
                "{} ({}): {kind}: {message}",
                candidate.label(),
                path.display()
            )
        }
        (Some(candidate), None) => format!("{}: {kind}: {message}", candidate.label()),
        (None, Some(path)) => format!("{} ({kind}): {message}", path.display()),
        (None, None) => format!("{kind}: {message}"),
    }
}

/// Failures that prevent inspection from selecting both required files.
#[derive(Debug, Error)]
pub enum InstalledYamlDataInspectionError {
    /// The typed game has no registered YAML Data role in this client.
    #[error("unsupported game for Installed YAML Data inspection: {game}")]
    UnsupportedGame {
        /// Unsupported typed game identity.
        game: GameId,
    },
    /// Neither updated nor bundled data was usable for one required role.
    #[error("no usable Installed YAML Data source for {role}")]
    NoUsableSource {
        /// Required role that could not be selected.
        role: InstalledYamlDataRole,
        /// Every actionable diagnostic observed before selection failed.
        diagnostics: Vec<InstalledYamlDataDiagnostic>,
    },
}

/// Fatal failures that prevent Installed YAML Data from becoming ready.
#[derive(Debug, Error)]
pub enum InstalledYamlDataLoadError {
    /// The typed game has no registered YAML Data role in this client.
    #[error("unsupported game for Installed YAML Data loading: {game}")]
    UnsupportedGame {
        /// Unsupported typed game identity.
        game: GameId,
    },
    /// Neither updated nor bundled data was usable for one required role.
    #[error("no usable Installed YAML Data source for {role}")]
    NoUsableSource {
        /// Required role that could not be selected.
        role: InstalledYamlDataRole,
        /// Every actionable diagnostic observed before selection failed.
        diagnostics: Vec<InstalledYamlDataDiagnostic>,
    },
    /// Existing Local Ignore YAML Data could not be read.
    #[error("failed to read Local Ignore YAML Data `{}`: {source}", path.display())]
    LocalIgnoreRead {
        /// Expected Local Ignore path.
        path: PathBuf,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// Selected Main defaults could not safely initialize missing Local Ignore YAML Data.
    #[error("selected Main default for Local Ignore YAML Data `{}` is invalid: {reason}", path.display()
    )]
    LocalIgnoreDefaultInvalid {
        /// Expected Local Ignore path.
        path: PathBuf,
        /// Stable validation details.
        reason: String,
    },
    /// Missing Local Ignore YAML Data could not be atomically created.
    #[error("failed to create Local Ignore YAML Data `{}`: {source}", path.display())]
    LocalIgnoreCreate {
        /// Expected Local Ignore path.
        path: PathBuf,
        /// Underlying staging or publication failure.
        #[source]
        source: std::io::Error,
    },
    /// Selected documents could not be projected into parsed YAML Data.
    #[error("selected Installed YAML Data is invalid: {message}")]
    InvalidSelectedData {
        /// Projection failure details.
        message: String,
    },
}

/// Load trimmed `CLASSIC_Interface.help_popup_main` prose from Installed YAML Data.
///
/// Selects `CLASSIC Main.yaml` using the same `Updated -> absent-only read-only Previous ->
/// Bundled` precedence and full Main semantic validation as scans and update inspection, plus
/// requiring `CLASSIC_Interface.help_popup_main` to be a non-empty string. Rejected candidates
/// are never mutated or deleted, and `.prev` is never promoted.
///
/// There is no current-working-directory fallback: callers must provide an explicit
/// Installation Root.
pub fn load_installed_help_popup_main(
    installation_root: &Path,
) -> Result<InstalledHelpPopupMain, InstalledHelpPopupMainError> {
    load_installed_help_popup_main_with_env(installation_root, system_env)
}

/// Select one Main-only payload through the canonical `Updated -> absent-only read-only
/// Previous -> Bundled` selector with no current-working-directory fallback.
fn select_installed_main_with_env<T, F, E>(
    installation_root: &Path,
    env: F,
    extract: E,
) -> Result<
    (
        T,
        InstalledYamlDataProvenance,
        Vec<InstalledYamlDataDiagnostic>,
    ),
    Vec<InstalledYamlDataDiagnostic>,
>
where
    F: Fn(&str) -> Option<String>,
    E: Fn(OwnedInstalledYamlDataFile) -> Result<T, String>,
{
    if installation_root.as_os_str().is_empty() {
        return Err(vec![InstalledYamlDataDiagnostic {
            role: Some(InstalledYamlDataRole::Main),
            candidate: None,
            path: None,
            kind: InstalledYamlDataDiagnosticKind::Missing,
            message: "Installation Root is empty; no Installed YAML Data can be selected"
                .to_string(),
        }]);
    }

    let bundled_dir = installation_root.join("CLASSIC Data").join("databases");
    let mut diagnostics = Vec::new();
    let cache_dir = resolve_cache_dir_with_diagnostics(env, &mut diagnostics);

    let (provenance, value) = select_file_with(
        InstalledYamlDataRole::Main,
        "CLASSIC Main.yaml",
        client_schemas::MAIN_YAML,
        cache_dir.as_deref(),
        &bundled_dir,
        &mut diagnostics,
        |owned| {
            let provenance = owned.inspected.provenance();
            let value = extract(owned)?;
            Ok((provenance, value))
        },
    )
    .map_err(|()| diagnostics.clone())?;

    Ok((value, provenance, diagnostics))
}

/// Testable form of [`load_installed_help_popup_main`] with injected cache environment lookup.
///
/// The environment callback controls only per-user cache resolution. Bundled candidates are
/// always resolved from the explicit Installation Root, with no current-working-directory
/// fallback.
pub fn load_installed_help_popup_main_with_env<F>(
    installation_root: &Path,
    env: F,
) -> Result<InstalledHelpPopupMain, InstalledHelpPopupMainError>
where
    F: Fn(&str) -> Option<String>,
{
    let (text, provenance, diagnostics) =
        select_installed_main_with_env(installation_root, env, |owned| {
            extract_help_popup_main(&owned.yaml)
        })
        .map_err(|diagnostics| InstalledHelpPopupMainError::NoUsableSource { diagnostics })?;

    Ok(InstalledHelpPopupMain {
        text,
        provenance,
        diagnostics,
    })
}

/// Load the immutable `Version_Registry` snapshot from Installed YAML Data.
///
/// Selects `CLASSIC Main.yaml` using the same `Updated -> absent-only read-only Previous ->
/// Bundled` precedence and full Main semantic validation as scans and update inspection, plus
/// requiring a present `Version_Registry` section on the selected candidate. Rejected candidates
/// are never mutated or deleted, and `.prev` is never promoted.
///
/// There is no current-working-directory fallback: callers must provide an explicit
/// Installation Root.
pub fn load_installed_version_registry(
    installation_root: &Path,
) -> Result<InstalledVersionRegistry, InstalledVersionRegistryError> {
    load_installed_version_registry_with_env(installation_root, system_env)
}

/// Testable form of [`load_installed_version_registry`] with injected cache environment lookup.
///
/// The environment callback controls only per-user cache resolution. Bundled candidates are
/// always resolved from the explicit Installation Root, with no current-working-directory
/// fallback.
pub fn load_installed_version_registry_with_env<F>(
    installation_root: &Path,
    env: F,
) -> Result<InstalledVersionRegistry, InstalledVersionRegistryError>
where
    F: Fn(&str) -> Option<String>,
{
    let (registry, provenance, diagnostics) =
        select_installed_main_with_env(installation_root, env, |owned| {
            owned
                .version_registry
                .ok_or_else(|| "required `Version_Registry` section is missing".to_string())
        })
        .map_err(|diagnostics| InstalledVersionRegistryError::NoUsableSource { diagnostics })?;

    Ok(InstalledVersionRegistry {
        registry,
        provenance,
        diagnostics,
    })
}

/// Load the installation's `VersionRegistry` from Installed YAML Data, falling back fail-soft
/// to [`VersionRegistry::embedded_arc`] (and logging a warning) when no usable Main YAML Data
/// with a `Version_Registry` section is available.
#[must_use]
pub fn load_installed_version_registry_or_embedded(
    installation_root: &Path,
) -> Arc<VersionRegistry> {
    load_installed_version_registry_with_env_or_embedded(installation_root, system_env)
}

/// Testable form of [`load_installed_version_registry_or_embedded`] with injected cache
/// environment lookup.
#[must_use]
pub fn load_installed_version_registry_with_env_or_embedded<F>(
    installation_root: &Path,
    env: F,
) -> Arc<VersionRegistry>
where
    F: Fn(&str) -> Option<String>,
{
    match load_installed_version_registry_with_env(installation_root, env) {
        Ok(loaded) => loaded.into_registry(),
        Err(error) => {
            log::warn!(
                "Falling back to embedded Version Registry defaults for installation root {}: {error}",
                installation_root.display()
            );
            VersionRegistry::embedded_arc()
        }
    }
}

/// Inspect installed Main and game YAML Data without reading or modifying Local Ignore.
///
/// Candidate files are read at most once. Parsing, semantic validation, schema extraction,
/// and content identity all borrow the exact owned bytes from that read. Inspection never
/// creates the cache or promotes, deletes, rewrites, or repairs any candidate.
pub fn inspect_installed_yaml_data(
    request: InstalledYamlDataInspectionRequest,
) -> Result<InstalledYamlDataInspection, InstalledYamlDataInspectionError> {
    inspect_installed_yaml_data_with_env(request, |name| match std::env::var(name) {
        Ok(value) if !value.is_empty() => Some(value),
        _ => None,
    })
}

/// Testable form of [`inspect_installed_yaml_data`] with injected cache environment lookup.
///
/// The environment callback controls only per-user cache resolution. Bundled candidates are
/// always resolved from the request's explicit installation root.
pub fn inspect_installed_yaml_data_with_env<F>(
    request: InstalledYamlDataInspectionRequest,
    env: F,
) -> Result<InstalledYamlDataInspection, InstalledYamlDataInspectionError>
where
    F: Fn(&str) -> Option<String>,
{
    let selected = select_installed_yaml_data(&request.installation_root, request.game, env)?;
    Ok(InstalledYamlDataInspection {
        requested_game: selected.requested_game,
        game_data_role: selected.game_data_role,
        main: selected.main.inspected,
        game_file: selected.game_file.inspected,
        diagnostics: selected.diagnostics,
    })
}

/// Load one immutable Installed YAML Data snapshot, generating missing Local Ignore when needed.
///
/// Main and game candidates use the same config-owned selector as inspection. Every selected
/// file is read once, and parsing, validation, identity, and the returned `YamlDataCore` all
/// derive from the exact retained bytes. Existing Local Ignore is never rewritten.
pub fn load_installed_yaml_data(
    request: InstalledYamlDataLoadRequest,
) -> Result<InstalledYamlDataLoadOutcome, InstalledYamlDataLoadError> {
    load_installed_yaml_data_with_env(request, system_env)
}

/// Production cache-environment lookup: unset and empty variables are absent.
fn system_env(name: &str) -> Option<String> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => Some(value),
        _ => None,
    }
}

/// Testable form of [`load_installed_yaml_data`] with injected cache environment lookup.
///
/// The environment callback controls only per-user cache resolution. The installation root
/// remains the sole authority for bundled and Local Ignore paths.
pub fn load_installed_yaml_data_with_env<F>(
    request: InstalledYamlDataLoadRequest,
    env: F,
) -> Result<InstalledYamlDataLoadOutcome, InstalledYamlDataLoadError>
where
    F: Fn(&str) -> Option<String>,
{
    let mut selected = select_installed_yaml_data(&request.installation_root, request.game, env)
        .map_err(InstalledYamlDataLoadError::from)?;
    let ignore_path = request
        .installation_root
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    // Installs that predate the `CLASSIC Data/` layout keep their user-owned Local Ignore at the
    // installation root, which is where the retired path-backed intake read it and where the old
    // GUI created it. Adopting it here is not a nicety: without this probe an upgrading user's
    // custom exclusions silently stop affecting scans while the file they wrote sits intact one
    // directory up, and the only visible symptom is that results changed.
    let legacy_ignore_path = request.installation_root.join("CLASSIC Ignore.yaml");
    let (ignore_bytes, local_ignore_state) = match std::fs::read(&ignore_path) {
        Ok(bytes) => (bytes, LocalIgnoreYamlDataState::Existing),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            // Prefer the legacy file's bytes over freshly generated defaults, and copy rather than
            // move: the canonical path becomes authoritative from here on, but leaving the original
            // in place keeps a downgrade to an older CLASSIC working and never destroys user data
            // as a side effect of a read. Everything downstream — reset, backup-directory
            // derivation, recovery — keeps operating on the canonical path, so no other code has to
            // learn that two layouts exist.
            let adopted_legacy = match std::fs::read(&legacy_ignore_path) {
                Ok(bytes) => Some(bytes),
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => None,
                Err(source) => {
                    return Err(InstalledYamlDataLoadError::LocalIgnoreRead {
                        path: legacy_ignore_path,
                        source,
                    });
                }
            };
            let (seed_bytes, seeded_from_legacy) = match adopted_legacy {
                Some(bytes) => (bytes, true),
                None => {
                    let defaults = validated_local_ignore_defaults(&selected, &ignore_path)?;
                    (defaults.content.as_bytes().to_vec(), false)
                }
            };
            let generated = publish_local_ignore_if_absent(&ignore_path, &seed_bytes)?;
            #[cfg(test)]
            reset_fault::after_local_ignore_publish();
            let bytes = std::fs::read(&ignore_path).map_err(|source| {
                InstalledYamlDataLoadError::LocalIgnoreRead {
                    path: ignore_path.clone(),
                    source,
                }
            })?;
            if generated {
                selected.diagnostics.push(InstalledYamlDataDiagnostic {
                    role: None,
                    candidate: None,
                    path: Some(ignore_path.clone()),
                    kind: InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated,
                    // Same diagnostic kind for both provenances, distinguished by message. The kind
                    // vocabulary is mirrored by the CXX FFI enum, so a new variant would be a
                    // bridge contract change to report a difference no frontend branches on. The message carries the fact a
                    // reader actually needs: which file the canonical copy came from.
                    message: if seeded_from_legacy {
                        format!(
                            "adopted existing Local Ignore YAML Data from the legacy root-level {} into {}",
                            legacy_ignore_path.display(),
                            ignore_path.display()
                        )
                    } else {
                        format!(
                            "generated missing Local Ignore YAML Data from selected Main defaults at {}",
                            ignore_path.display()
                        )
                    },
                });
                // Adopted user content is not "generated": it is the user's own existing Local
                // Ignore, and reporting it as generated would tell frontends the scan is running
                // on defaults when it is running on the user's exclusions.
                if seeded_from_legacy {
                    (bytes, LocalIgnoreYamlDataState::Existing)
                } else {
                    (bytes, LocalIgnoreYamlDataState::Generated)
                }
            } else {
                (bytes, LocalIgnoreYamlDataState::Existing)
            }
        }
        Err(source) => {
            return Err(InstalledYamlDataLoadError::LocalIgnoreRead {
                path: ignore_path,
                source,
            });
        }
    };
    let local_ignore = OwnedLocalIgnoreYamlData {
        identity: YamlDataContentIdentity::from_bytes(&ignore_bytes),
        bytes: ignore_bytes.into_boxed_slice(),
    };
    let ignore_content = match std::str::from_utf8(&local_ignore.bytes) {
        Ok(content) => content,
        Err(source) => {
            return local_ignore_recovery_required(
                selected,
                local_ignore,
                ignore_path,
                request.selected_game_version,
                InstalledYamlDataDiagnosticKind::InvalidUtf8,
                format!("existing Local Ignore YAML Data is not UTF-8: {source}"),
            );
        }
    };
    let ignore_yaml = match parse_and_merge_yaml_content(
        "Local Ignore YAML",
        "Local Ignore YAML",
        ignore_content,
    ) {
        Ok(yaml) => yaml,
        Err(source) => {
            return local_ignore_recovery_required(
                selected,
                local_ignore,
                ignore_path,
                request.selected_game_version,
                InstalledYamlDataDiagnosticKind::Parse,
                format!("existing Local Ignore YAML Data could not be parsed: {source}"),
            );
        }
    };
    if let Err(source) = validate_ignore(&ignore_yaml, selected.game_data_role, &ignore_path) {
        return local_ignore_recovery_required(
            selected,
            local_ignore,
            ignore_path,
            request.selected_game_version,
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
            format!(
                "existing Local Ignore YAML Data is invalid: {}",
                explicit_validation_reason(source)
            ),
        );
    }
    let snapshot = build_installed_yaml_data_snapshot(
        selected,
        local_ignore,
        local_ignore_state,
        &ignore_yaml,
        &request.selected_game_version,
    )?;

    Ok(InstalledYamlDataLoadOutcome::Ready(snapshot))
}

/// Build the immutable operation snapshot from already retained selected data.
///
/// Callers supply the operation's Local Ignore document explicitly, which lets recovery use an
/// in-memory empty document without reopening or changing any installation path.
fn build_installed_yaml_data_snapshot(
    selected: SelectedInstalledYamlData,
    local_ignore: OwnedLocalIgnoreYamlData,
    local_ignore_state: LocalIgnoreYamlDataState,
    ignore_yaml: &Yaml,
    selected_game_version: &str,
) -> Result<InstalledYamlDataSnapshot, InstalledYamlDataLoadError> {
    // Keep the retained byte buffers tied to the public identities even after parsing.
    debug_assert_eq!(
        selected.main.bytes.len() as u64,
        selected.main.inspected.identity().byte_len()
    );
    debug_assert_eq!(
        selected.game_file.bytes.len() as u64,
        selected.game_file.inspected.identity().byte_len()
    );
    debug_assert_eq!(
        local_ignore.bytes.len() as u64,
        local_ignore.identity.byte_len()
    );
    let mut simplify_remove_list =
        YamlOperations::new().get_vec_value(&selected.main.yaml, "exclude_log_records");
    // Removal tests `line.contains(entry)`. An empty entry is contained in every line and a
    // whitespace entry in nearly every line, so one would strip the whole Crash Log when
    // Simplify Logs is on (audit S7).
    simplify_remove_list.retain(|entry| !entry.trim().is_empty());
    let version_registry = selected
        .main
        .version_registry
        .clone()
        .unwrap_or_else(VersionRegistry::embedded_arc);
    let yaml_data = YamlDataCore::build_from_yaml_documents(
        &selected.main.yaml,
        &selected.game_file.yaml,
        ignore_yaml,
        game_data_key(selected.game_data_role),
        selected_game_version,
        &version_registry,
    )
    .map_err(|source| InstalledYamlDataLoadError::InvalidSelectedData {
        message: source.to_string(),
    })?;

    Ok(InstalledYamlDataSnapshot {
        yaml_data,
        version_registry,
        simplify_remove_list,
        requested_game: selected.requested_game,
        game_data_role: selected.game_data_role,
        main: selected.main,
        game_file: selected.game_file,
        local_ignore,
        local_ignore_state,
        diagnostics: selected.diagnostics,
    })
}

/// Return an immutable recovery plan without re-reading or rewriting malformed Local Ignore data.
fn local_ignore_recovery_required(
    mut selected: SelectedInstalledYamlData,
    malformed_local_ignore: OwnedLocalIgnoreYamlData,
    local_ignore_path: PathBuf,
    selected_game_version: String,
    kind: InstalledYamlDataDiagnosticKind,
    message: String,
) -> Result<InstalledYamlDataLoadOutcome, InstalledYamlDataLoadError> {
    // Proceed Without Ignore never reads or publishes defaults. Preserve their validity state for
    // a later reset decision without turning this non-mutating recovery choice into a fatal load.
    let validated_defaults =
        validate_local_ignore_defaults(&selected, &local_ignore_path).map(|defaults| {
            (
                defaults.content.as_bytes().to_vec().into_boxed_slice(),
                defaults.yaml,
            )
        });
    selected.diagnostics.push(InstalledYamlDataDiagnostic {
        role: None,
        candidate: None,
        path: Some(local_ignore_path.clone()),
        kind,
        message,
    });
    let reset = match validated_defaults {
        Ok((bytes, yaml)) => {
            let local_ignore = OwnedLocalIgnoreYamlData {
                identity: YamlDataContentIdentity::from_bytes(&bytes),
                bytes,
            };
            PreparedLocalIgnoreReset::Ready(Box::new(build_installed_yaml_data_snapshot(
                selected.clone(),
                local_ignore,
                LocalIgnoreYamlDataState::ResetToDefault,
                &yaml,
                &selected_game_version,
            )?))
        }
        Err(reason) => PreparedLocalIgnoreReset::Unavailable { reason },
    };
    let mut empty_ignore_mapping = yaml_rust2::yaml::Hash::new();
    empty_ignore_mapping.insert(
        Yaml::String(format!(
            "CLASSIC_Ignore_{}",
            game_data_key(selected.game_data_role)
        )),
        Yaml::Array(Vec::new()),
    );
    let proceed_without_ignore_snapshot = build_installed_yaml_data_snapshot(
        selected,
        malformed_local_ignore,
        LocalIgnoreYamlDataState::ProceedWithoutIgnore,
        &Yaml::Hash(empty_ignore_mapping),
        &selected_game_version,
    )?;
    let backup_directory = local_ignore_path
        .ancestors()
        .nth(2)
        .unwrap_or_else(|| local_ignore_path.parent().unwrap_or_else(|| Path::new(".")))
        .join("CLASSIC Backup")
        .join("YAML Data")
        .join("Local Ignore");

    Ok(InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(
        LocalIgnoreRecoveryPlan {
            proceed_without_ignore_snapshot,
            local_ignore_path,
            backup_directory,
            reset,
            selected_game_version,
        },
    ))
}

/// Extract and strictly validate the Local Ignore template retained in selected Main YAML Data.
///
/// Validation completes before any staging file is created, so malformed defaults cannot leave
/// filesystem artifacts or become visible to a concurrent loader.
fn validated_local_ignore_defaults<'a>(
    selected: &'a SelectedInstalledYamlData,
    ignore_path: &Path,
) -> Result<ValidatedLocalIgnoreDefaults<'a>, InstalledYamlDataLoadError> {
    validate_local_ignore_defaults(selected, ignore_path).map_err(|reason| {
        InstalledYamlDataLoadError::LocalIgnoreDefaultInvalid {
            path: ignore_path.to_path_buf(),
            reason,
        }
    })
}

/// Validate selected-Main Local Ignore defaults without deciding how a caller classifies failure.
struct ValidatedLocalIgnoreDefaults<'a> {
    content: &'a str,
    yaml: Yaml,
}

/// Validate selected-Main defaults and retain both their exact text and parsed document.
fn validate_local_ignore_defaults<'a>(
    selected: &'a SelectedInstalledYamlData,
    ignore_path: &Path,
) -> Result<ValidatedLocalIgnoreDefaults<'a>, String> {
    let defaults = selected
        .main
        .yaml
        .as_hash()
        .and_then(|main| {
            main.iter().find_map(|(key, value)| {
                (key.as_str() == Some("CLASSIC_Info"))
                    .then_some(value)
                    .and_then(Yaml::as_hash)
            })
        })
        .and_then(|info| {
            info.iter().find_map(|(key, value)| {
                (key.as_str() == Some("default_ignorefile"))
                    .then_some(value)
                    .and_then(Yaml::as_str)
            })
        })
        .filter(|defaults| !defaults.trim().is_empty())
        .ok_or_else(|| {
            "required `CLASSIC_Info.default_ignorefile` non-empty string is missing or malformed"
                .to_string()
        })?;
    let yaml = parse_and_merge_yaml_content(
        "selected Main Local Ignore default",
        "Selected Main Local Ignore Default",
        defaults,
    )
    .map_err(|source| source.to_string())?;
    validate_ignore(&yaml, selected.game_data_role, ignore_path)
        .map_err(explicit_validation_reason)?;
    Ok(ValidatedLocalIgnoreDefaults {
        content: defaults,
        yaml,
    })
}

/// Durably publish complete bytes into an absent Local Ignore path through Durable Publication.
///
/// `Ok(true)` means this call won creation; `Ok(false)` means a concurrent creator won and its
/// file was preserved untouched. In both cases callers reread `path` and treat the winner on disk
/// as authoritative.
fn publish_local_ignore_if_absent(
    path: &Path,
    content: &[u8],
) -> Result<bool, InstalledYamlDataLoadError> {
    #[cfg(test)]
    reset_fault::before_local_ignore_publish();

    match durable_publication::publish_if_absent(
        path,
        content,
        &durable_publication::LockPolicy::none(),
    ) {
        Ok(durable_publication::PublishIfAbsent::Published(publication)) => {
            #[cfg(test)]
            let durability = if reset_fault::local_ignore_create_durability_unknown() {
                durable_publication::Durability::Unknown(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "injected Local Ignore creation directory sync failure",
                ))
            } else {
                publication.into_durability()
            };
            #[cfg(not(test))]
            let durability = publication.into_durability();

            if let durable_publication::Durability::Unknown(source) = durability {
                log::warn!(
                    "published missing Local Ignore YAML Data at `{}`, but parent-directory durability is unconfirmed: {source}",
                    path.display()
                );
            }
            Ok(true)
        }
        Ok(durable_publication::PublishIfAbsent::AlreadyExists) => Ok(false),
        Err(error) => Err(project_local_ignore_create_error(path, error)),
    }
}

/// Project a neutral Durable Publication failure onto [`InstalledYamlDataLoadError::LocalIgnoreCreate`].
fn project_local_ignore_create_error(
    path: &Path,
    error: durable_publication::PublicationError,
) -> InstalledYamlDataLoadError {
    InstalledYamlDataLoadError::LocalIgnoreCreate {
        path: path.to_path_buf(),
        source: publication_error_to_io_error(error),
    }
}

impl From<InstalledYamlDataInspectionError> for InstalledYamlDataLoadError {
    fn from(source: InstalledYamlDataInspectionError) -> Self {
        match source {
            InstalledYamlDataInspectionError::UnsupportedGame { game } => {
                Self::UnsupportedGame { game }
            }
            InstalledYamlDataInspectionError::NoUsableSource { role, diagnostics } => {
                Self::NoUsableSource { role, diagnostics }
            }
        }
    }
}

/// Selects Main and game YAML Data independently from updated and bundled candidates.
///
/// The environment callback is used only to resolve the shared cache directory. Cache
/// failures and rejected candidates become diagnostics while bundled candidates remain
/// eligible; this selector does not read or validate the installation's Local Ignore file.
fn select_installed_yaml_data<F>(
    installation_root: &Path,
    game: GameId,
    env: F,
) -> Result<SelectedInstalledYamlData, InstalledYamlDataInspectionError>
where
    F: Fn(&str) -> Option<String>,
{
    let game_data_role = registered_game_data_role(game)
        .ok_or(InstalledYamlDataInspectionError::UnsupportedGame { game })?;
    let bundled_dir = installation_root.join("CLASSIC Data").join("databases");
    let mut diagnostics = Vec::new();
    let cache_dir = resolve_cache_dir_with_diagnostics(env, &mut diagnostics);

    let main = select_file(
        InstalledYamlDataRole::Main,
        "CLASSIC Main.yaml",
        client_schemas::MAIN_YAML,
        cache_dir.as_deref(),
        &bundled_dir,
        &mut diagnostics,
    )?;
    let game_file = select_file(
        InstalledYamlDataRole::Game,
        game_file_name(game_data_role),
        client_schemas::GAME_FALLOUT4_YAML,
        cache_dir.as_deref(),
        &bundled_dir,
        &mut diagnostics,
    )?;

    Ok(SelectedInstalledYamlData {
        requested_game: game,
        game_data_role,
        main,
        game_file,
        diagnostics,
    })
}

const fn game_file_name(role: GameDataRole) -> &'static str {
    match role {
        GameDataRole::Fallout4 => "CLASSIC Fallout4.yaml",
    }
}

fn resolve_cache_dir_with_diagnostics<F>(
    env: F,
    diagnostics: &mut Vec<InstalledYamlDataDiagnostic>,
) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<String>,
{
    match yaml_cache_dir_with_env(env) {
        Ok(path) => Some(path),
        Err(source) => {
            diagnostics.push(InstalledYamlDataDiagnostic {
                role: None,
                candidate: None,
                path: None,
                kind: InstalledYamlDataDiagnosticKind::CacheUnavailable,
                message: format!(
                    "updated YAML Data cache is unavailable: {source}; bundled candidates remain eligible"
                ),
            });
            None
        }
    }
}

/// Select one installed role using canonical, absent-only previous, then bundled precedence.
///
/// Rejected candidates are appended to `diagnostics`; the function never mutates a candidate.
fn select_file(
    role: InstalledYamlDataRole,
    file_name: &str,
    accepted: SchemaCompat,
    cache_dir: Option<&Path>,
    bundled_dir: &Path,
    diagnostics: &mut Vec<InstalledYamlDataDiagnostic>,
) -> Result<OwnedInstalledYamlDataFile, InstalledYamlDataInspectionError> {
    select_file_with(
        role,
        file_name,
        accepted,
        cache_dir,
        bundled_dir,
        diagnostics,
        Ok,
    )
    .map_err(|()| InstalledYamlDataInspectionError::NoUsableSource {
        role,
        diagnostics: diagnostics.clone(),
    })
}

/// Select one installed role with an optional post-validation extraction check per candidate.
///
/// Rejected candidates are appended to `diagnostics`; the function never mutates or deletes a
/// candidate and never promotes `.prev`.
fn select_file_with<T, F>(
    role: InstalledYamlDataRole,
    file_name: &str,
    accepted: SchemaCompat,
    cache_dir: Option<&Path>,
    bundled_dir: &Path,
    diagnostics: &mut Vec<InstalledYamlDataDiagnostic>,
    extra_validate: F,
) -> Result<T, ()>
where
    F: Fn(OwnedInstalledYamlDataFile) -> Result<T, String>,
{
    if let Some(cache_dir) = cache_dir {
        let canonical = cache_dir.join(file_name);
        match inspect_candidate_with(
            role,
            InstalledYamlDataProvenance::Updated,
            &canonical,
            accepted,
            &extra_validate,
        ) {
            CandidateAttempt::Selected(selected) => return Ok(selected),
            CandidateAttempt::Missing => {
                let previous = durable_publication::rollback_generation_path(&canonical);
                match inspect_candidate_with(
                    role,
                    InstalledYamlDataProvenance::Previous,
                    &previous,
                    accepted,
                    &extra_validate,
                ) {
                    CandidateAttempt::Selected(selected) => return Ok(selected),
                    CandidateAttempt::Rejected(diagnostic) => diagnostics.push(diagnostic),
                    CandidateAttempt::Missing => {}
                }
            }
            CandidateAttempt::Rejected(diagnostic) => diagnostics.push(diagnostic),
        }
    }

    let bundled = bundled_dir.join(file_name);
    match inspect_candidate_with(
        role,
        InstalledYamlDataProvenance::Bundled,
        &bundled,
        accepted,
        &extra_validate,
    ) {
        CandidateAttempt::Selected(selected) => Ok(selected),
        CandidateAttempt::Rejected(diagnostic) => {
            diagnostics.push(diagnostic);
            Err(())
        }
        CandidateAttempt::Missing => {
            diagnostics.push(candidate_diagnostic(
                role,
                InstalledYamlDataProvenance::Bundled,
                &bundled,
                InstalledYamlDataDiagnosticKind::Missing,
                "bundled YAML Data candidate is missing",
            ));
            Err(())
        }
    }
}

enum CandidateAttempt<T> {
    Selected(T),
    Missing,
    Rejected(InstalledYamlDataDiagnostic),
}

/// Read, parse, schema-gate, semantically validate, and identify one exact candidate.
///
/// `Missing` is reserved for `NotFound`; every other failure retains structured attribution.
fn inspect_candidate_with<T, F>(
    role: InstalledYamlDataRole,
    provenance: InstalledYamlDataProvenance,
    path: &Path,
    accepted: SchemaCompat,
    extra_validate: &F,
) -> CandidateAttempt<T>
where
    F: Fn(OwnedInstalledYamlDataFile) -> Result<T, String>,
{
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            return CandidateAttempt::Missing;
        }
        Err(source) => {
            return CandidateAttempt::Rejected(candidate_diagnostic(
                role,
                provenance,
                path,
                InstalledYamlDataDiagnosticKind::Read,
                format!("failed to read candidate: {source}"),
            ));
        }
    };
    let content = match std::str::from_utf8(&bytes) {
        Ok(content) => content,
        Err(source) => {
            return CandidateAttempt::Rejected(candidate_diagnostic(
                role,
                provenance,
                path,
                InstalledYamlDataDiagnosticKind::InvalidUtf8,
                format!("candidate is not UTF-8: {source}"),
            ));
        }
    };
    let yaml = match parse_candidate(role, provenance, path, content) {
        Ok(yaml) => yaml,
        Err(diagnostic) => return CandidateAttempt::Rejected(diagnostic),
    };
    let schema_version = match extract_schema_version(&yaml) {
        Ok(version) => version,
        Err(source) => {
            return CandidateAttempt::Rejected(candidate_diagnostic(
                role,
                provenance,
                path,
                InstalledYamlDataDiagnosticKind::InvalidSchema,
                format!("candidate schema version is invalid: {source}"),
            ));
        }
    };
    if let incompatible @ (Compatibility::IncompatibleMajor { .. }
    | Compatibility::IncompatibleMinor { .. }) = schema_compat_check(&schema_version, &accepted)
    {
        return CandidateAttempt::Rejected(candidate_diagnostic(
            role,
            provenance,
            path,
            InstalledYamlDataDiagnosticKind::IncompatibleSchema,
            format!("candidate schema version {schema_version} is incompatible: {incompatible:?}"),
        ));
    }
    let version_registry = match validate_candidate_role(role, &yaml, path) {
        Ok(registry) => registry,
        Err(source) => {
            return CandidateAttempt::Rejected(candidate_diagnostic(
                role,
                provenance,
                path,
                InstalledYamlDataDiagnosticKind::InvalidRoleData,
                source,
            ));
        }
    };

    let owned = OwnedInstalledYamlDataFile {
        inspected: InspectedYamlDataFile {
            role,
            provenance,
            schema_version,
            identity: YamlDataContentIdentity::from_bytes(&bytes),
        },
        bytes: bytes.into_boxed_slice(),
        yaml,
        version_registry,
    };

    match extra_validate(owned) {
        Ok(value) => CandidateAttempt::Selected(value),
        Err(reason) => CandidateAttempt::Rejected(candidate_diagnostic(
            role,
            provenance,
            path,
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
            reason,
        )),
    }
}

/// Extract trimmed non-empty `CLASSIC_Interface.help_popup_main` prose from a validated Main YAML document.
fn extract_help_popup_main(yaml: &Yaml) -> Result<String, String> {
    let Some(root) = yaml.as_hash() else {
        return Err("required `CLASSIC_Interface.help_popup_main` string is missing".to_string());
    };
    let Some(interface_node) = root
        .iter()
        .find_map(|(k, v)| (k.as_str() == Some("CLASSIC_Interface")).then_some(v))
    else {
        return Err("required `CLASSIC_Interface.help_popup_main` string is missing".to_string());
    };
    let Some(interface) = interface_node.as_hash() else {
        return Err("`CLASSIC_Interface` must be a mapping".to_string());
    };
    let Some(help_node) = interface
        .iter()
        .find_map(|(k, v)| (k.as_str() == Some("help_popup_main")).then_some(v))
    else {
        return Err("required `CLASSIC_Interface.help_popup_main` string is missing".to_string());
    };
    match help_node {
        Yaml::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Err("required `CLASSIC_Interface.help_popup_main` string is blank".to_string())
            } else {
                Ok(trimmed.to_string())
            }
        }
        Yaml::Null | Yaml::BadValue => Err(
            "required `CLASSIC_Interface.help_popup_main` string is missing or null".to_string(),
        ),
        _ => Err("required `CLASSIC_Interface.help_popup_main` must be a string".to_string()),
    }
}

/// Parse one candidate as the mergeable YAML stream required by its installed role.
fn parse_candidate(
    role: InstalledYamlDataRole,
    provenance: InstalledYamlDataProvenance,
    path: &Path,
    content: &str,
) -> Result<Yaml, InstalledYamlDataDiagnostic> {
    let (parse_label, empty_label) = match role {
        InstalledYamlDataRole::Main => ("installed Main YAML", "Installed Main YAML"),
        InstalledYamlDataRole::Game => ("installed game YAML", "Installed game YAML"),
    };
    parse_and_merge_yaml_content(parse_label, empty_label, content).map_err(|source| {
        candidate_diagnostic(
            role,
            provenance,
            path,
            InstalledYamlDataDiagnosticKind::Parse,
            format!("failed to parse candidate: {source}"),
        )
    })
}

/// Apply the strict explicit-loader semantic validator for an installed role.
fn validate_candidate_role(
    role: InstalledYamlDataRole,
    yaml: &Yaml,
    path: &Path,
) -> Result<Option<Arc<VersionRegistry>>, String> {
    match role {
        InstalledYamlDataRole::Main => validate_main(yaml, path)
            .map(|registry| registry.map(Arc::new))
            .map_err(explicit_validation_reason),
        InstalledYamlDataRole::Game => validate_game(yaml, path)
            .map(|()| None)
            .map_err(explicit_validation_reason),
    }
}

fn explicit_validation_reason(source: ExplicitYamlDataLoadError) -> String {
    match source {
        ExplicitYamlDataLoadError::InvalidRoleData { reason, .. } => reason,
        other => other.to_string(),
    }
}

/// Build one path-attributed rejection diagnostic without changing the rejected file.
fn candidate_diagnostic(
    role: InstalledYamlDataRole,
    candidate: InstalledYamlDataProvenance,
    path: &Path,
    kind: InstalledYamlDataDiagnosticKind,
    message: impl Into<String>,
) -> InstalledYamlDataDiagnostic {
    InstalledYamlDataDiagnostic {
        role: Some(role),
        candidate: Some(candidate),
        path: Some(path.to_path_buf()),
        kind,
        message: message.into(),
    }
}

#[rustfmt::skip]
#[cfg(test)] #[path = "installed_yaml_data_tests.rs"] mod tests;
