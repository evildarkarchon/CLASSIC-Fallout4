use crate::error::ScanLogError;
use classic_database_core::FormIdValueLookup;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

/// Request-scoped deterministic fault controls used by final-contract behavior tests.
///
/// Keeping these controls on one request avoids process-global test state while allowing
/// real discovery, intake, analysis orchestration, report persistence, and movement to run.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScanRunTestHooks {
    analysis_delays: HashMap<usize, Duration>,
    analysis_failures: HashMap<usize, String>,
    infrastructure_failure: Option<InjectedInfrastructureFailure>,
    movement_failure: Option<InjectedMovementFailure>,
    yaml_cache_root: Option<PathBuf>,
    local_ignore_reset_gate: Option<LocalIgnoreResetGate>,
    captured_formid_lookup: Option<Arc<Mutex<Option<FormIdValueLookup>>>>,
}

/// Deterministic two-party gate at the scan coordinator's reset critical-section boundary.
#[derive(Clone, Debug)]
pub(crate) struct LocalIgnoreResetGate {
    entered: Arc<Barrier>,
    release: Arc<Barrier>,
}

impl LocalIgnoreResetGate {
    /// Creates a gate whose test observer and reset coordinator each participate once.
    pub(crate) fn new() -> Self {
        Self {
            entered: Arc::new(Barrier::new(2)),
            release: Arc::new(Barrier::new(2)),
        }
    }

    /// Waits until reset has crossed the non-interruptible coordinator boundary.
    pub(crate) fn wait_until_entered(&self) {
        self.entered.wait();
    }

    /// Releases reset after the test has requested the racing cancellation.
    pub(crate) fn release(&self) {
        self.release.wait();
    }

    /// Signals critical-section entry and waits for the test to release durable reset work.
    fn enter_and_wait(&self) {
        self.entered.wait();
        self.release.wait();
    }
}

impl ScanRunTestHooks {
    /// Delays one admitted log before analysis so completion order can be forced reliably.
    #[must_use]
    pub(crate) fn with_analysis_delay(mut self, discovery_index: usize, delay: Duration) -> Self {
        self.analysis_delays.insert(discovery_index, delay);
        self
    }

    /// Replaces one admitted log's analysis with the supplied stable failure message.
    #[must_use]
    pub(crate) fn with_analysis_failure(
        mut self,
        discovery_index: usize,
        message: impl Into<String>,
    ) -> Self {
        self.analysis_failures
            .insert(discovery_index, message.into());
        self
    }

    /// Injects one lower-layer failure at its named lifecycle boundary.
    #[must_use]
    pub(crate) fn with_infrastructure_failure(
        mut self,
        fault: InfrastructureFault,
        message: impl Into<String>,
    ) -> Self {
        self.infrastructure_failure = Some(InjectedInfrastructureFailure {
            fault,
            message: message.into(),
        });
        self
    }

    /// Injects a movement failure after the requested number of artifacts moved successfully.
    #[must_use]
    pub(crate) fn with_movement_failure_after(
        mut self,
        successful_moves: usize,
        message: impl Into<String>,
    ) -> Self {
        self.movement_failure = Some(InjectedMovementFailure {
            successful_moves,
            observed_moves: Arc::new(AtomicUsize::new(0)),
            message: message.into(),
        });
        self
    }

    /// Uses one isolated cache root for Installed YAML Data selection in this run.
    #[must_use]
    pub(crate) fn with_yaml_cache_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.yaml_cache_root = Some(root.into());
        self
    }

    /// Installs a deterministic gate at Local Ignore reset critical-section entry.
    #[must_use]
    pub(crate) fn with_local_ignore_reset_gate(mut self, gate: LocalIgnoreResetGate) -> Self {
        self.local_ignore_reset_gate = Some(gate);
        self
    }

    /// Captures the run-scoped FormID Value Lookup handle constructed for this run.
    #[must_use]
    pub(crate) fn with_formid_lookup_capture(
        mut self,
        slot: Arc<Mutex<Option<FormIdValueLookup>>>,
    ) -> Self {
        self.captured_formid_lookup = Some(slot);
        self
    }

    /// Returns the deterministic pre-analysis delay for one Crash Log.
    pub(crate) fn analysis_delay(&self, discovery_index: usize) -> Option<Duration> {
        self.analysis_delays.get(&discovery_index).copied()
    }

    /// Returns the deterministic analysis failure for one Crash Log.
    pub(crate) fn analysis_failure(&self, discovery_index: usize) -> Option<&str> {
        self.analysis_failures
            .get(&discovery_index)
            .map(String::as_str)
    }

    /// Constructs the raw lower-layer error when execution reaches the requested seam.
    pub(crate) fn infrastructure_failure(
        &self,
        fault: InfrastructureFault,
    ) -> Option<ScanLogError> {
        self.infrastructure_failure
            .as_ref()
            .filter(|failure| failure.fault == fault)
            .map(InjectedInfrastructureFailure::raw_error)
    }

    /// Returns a movement error once the configured successful-move boundary is reached.
    pub(crate) fn movement_failure(&self) -> Option<String> {
        self.movement_failure.as_ref().and_then(|failure| {
            (failure.observed_moves.load(Ordering::Acquire) >= failure.successful_moves)
                .then(|| failure.message.clone())
        })
    }

    /// Records one successfully moved artifact for movement fault sequencing.
    pub(crate) fn record_movement_success(&self) {
        if let Some(failure) = &self.movement_failure {
            failure.observed_moves.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Returns the isolated cache root configured for this run, when present.
    pub(crate) fn yaml_cache_root(&self) -> Option<&Path> {
        self.yaml_cache_root.as_deref()
    }

    /// Enters the configured Local Ignore reset gate, when a race test requested one.
    pub(crate) fn enter_local_ignore_reset_critical_section(&self) {
        if let Some(gate) = &self.local_ignore_reset_gate {
            gate.enter_and_wait();
        }
    }

    /// Records the run-scoped FormID Value Lookup handle when a test requested capture.
    pub(crate) fn record_formid_lookup(&self, lookup: FormIdValueLookup) {
        if let Some(slot) = &self.captured_formid_lookup {
            *slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(lookup);
        }
    }
}

/// Internal lifecycle seams available to request-scoped infrastructure fault tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InfrastructureFault {
    RequestValidation,
    Discovery,
    Intake,
    FormIdDatabaseAccess,
    Initialization,
    InternalInvariant,
}

/// Raw run-wide failure injected before production classification captures its context.
#[derive(Clone, Debug)]
struct InjectedInfrastructureFailure {
    fault: InfrastructureFault,
    message: String,
}

impl InjectedInfrastructureFailure {
    /// Builds the same error variant a lower layer can return at the selected seam.
    fn raw_error(&self) -> ScanLogError {
        match self.fault {
            InfrastructureFault::RequestValidation => {
                ScanLogError::ValidationError(self.message.clone())
            }
            InfrastructureFault::Discovery => {
                ScanLogError::IoError(std::io::Error::other(self.message.clone()))
            }
            InfrastructureFault::Intake => ScanLogError::ConfigError(self.message.clone()),
            InfrastructureFault::FormIdDatabaseAccess => {
                ScanLogError::DatabaseError(self.message.clone())
            }
            InfrastructureFault::Initialization => {
                ScanLogError::AnalysisError(self.message.clone())
            }
            InfrastructureFault::InternalInvariant => ScanLogError::Internal(self.message.clone()),
        }
    }
}

#[derive(Clone, Debug)]
struct InjectedMovementFailure {
    successful_moves: usize,
    observed_moves: Arc<AtomicUsize>,
    message: String,
}

/// Builds an isolated per-user YAML cache environment lookup for deterministic tests.
pub(crate) fn yaml_cache_env(cache_root: &Path) -> impl Fn(&str) -> Option<String> + use<> {
    let cache_root = cache_root.to_string_lossy().into_owned();
    move |name| match name {
        #[cfg(target_os = "windows")]
        "LOCALAPPDATA" => Some(cache_root.clone()),
        #[cfg(not(target_os = "windows"))]
        "XDG_CACHE_HOME" => Some(cache_root.clone()),
        _ => None,
    }
}

/// Shared valid Crash Log used by the cross-interface parity corpus.
pub(crate) const FIXTURE_LOG_SMALL: &str =
    include_str!("../../../tests/fixtures/crash_log_scan_run/valid-crash.log");

pub(crate) fn write_fixture_log(temp: &tempfile::TempDir, filename: &str) -> PathBuf {
    let log_path = temp.path().join(filename);
    std::fs::write(&log_path, FIXTURE_LOG_SMALL).expect("fixture log should be written");
    log_path
}

/// Writes the small Crash Log fixture into an explicitly selected discovery directory.
pub(crate) fn write_fixture_log_at(directory: &Path, filename: &str) -> PathBuf {
    std::fs::create_dir_all(directory).expect("fixture directory should be created");
    let log_path = directory.join(filename);
    std::fs::write(&log_path, FIXTURE_LOG_SMALL).expect("fixture log should be written");
    log_path
}

pub(crate) fn write_minimal_yaml_tree(_root: &Path, data: &Path) {
    std::fs::create_dir_all(data.join("databases")).expect("database dir should be created");
    std::fs::write(
        data.join("databases").join("CLASSIC Main.yaml"),
        concat!(
            "schema_version: \"2.0\"\n",
            "CLASSIC_Info:\n",
            "  version: \"v9.1.0\"\n",
            "  version_date: \"2026-06-30\"\n",
            "  default_ignorefile: |\n",
            "    CLASSIC_Ignore_Fallout4:\n",
            "      - IgnoreThis.dll\n",
            "CLASSIC_Interface:\n",
            "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
            "catch_log_records:\n",
            "  - TESObjectREFR\n",
            "exclude_log_records:\n",
            "  - '(void*)'\n",
        ),
    )
    .expect("main YAML should be written");
    std::fs::write(
        data.join("databases").join("CLASSIC Fallout4.yaml"),
        concat!(
            "schema_version: \"1.0\"\n",
            "Game_Info:\n",
            "  XSE_Acronym: \"F4SE\"\n",
            "  GameVersion: \"1.10.163\"\n",
            "  CRASHGEN_LatestVer: \"1.28.6\"\n",
            "  CRASHGEN_LogName: \"Buffout 4\"\n",
            "  Main_Root_Name: \"Fallout4\"\n",
            "Crashlog_Plugins_Exclude: []\n",
            "Crashlog_Records_Exclude: []\n",
            "Crashgen_Registry:\n",
            "  default:\n",
            "    display_section: \"\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
        ),
    )
    .expect("game YAML should be written");
    std::fs::write(
        data.join("CLASSIC Ignore.yaml"),
        "CLASSIC_Ignore_Fallout4:\n  - IgnoreThis.dll\n",
    )
    .expect("ignore YAML should be written");
}
