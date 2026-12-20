//! Deep session-scoped **Autoscan Report Catalog**, filename timestamp parsing, canonical
//! Display Content formatting, and encoding-aware reading for `*-AUTOSCAN.md` **Autoscan Reports**.
//!
//! This module is the single Rust core owner for discovering generated **Autoscan Reports** across
//! an **Installation Root**'s `Crash Logs` directory, optional custom scan folders, and session
//! extra directories (such as Targeted Crash Log Scan Run output folders). It strictly excludes
//! **Game Setup Reports** (both new files outside `-AUTOSCAN.md` and legacy
//! `GameFiles-*-AUTOSCAN.md` files), tracks per-directory baselines, read/unread `NEW` state,
//! whole-snapshot changes, and selected-report overwrite/removal detection.
//!
//! # Seam discipline
//!
//! - Takes plain [`Path`] / [`PathBuf`] inputs via [`CatalogDirectories`] and never depends on
//!   `classic-user-settings-core` (ADR-0009).
//! - All in-memory methods on [`AutoscanReportCatalog`] perform zero filesystem syscalls and hold
//!   no locks; filesystem traversal, `is_dir()` watchability checks, and `canonicalize()` alias
//!   resolution happen exclusively inside [`CatalogRefreshPlan::execute`] (or synchronously via
//!   [`AutoscanReportCatalog::refresh`]).

use classic_file_io_core::{FileIOError, read_text_file, read_text_file_sync};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Filename suffix matched case-insensitively on discovered **Autoscan Reports**.
pub const AUTOSCAN_REPORT_SUFFIX: &str = "-AUTOSCAN.md";

/// Filename prefix identifying legacy **Game Setup Reports**, which are strictly excluded from the
/// **Autoscan Report Catalog** (ASCII case-insensitive).
pub const GAME_SETUP_REPORT_PREFIX: &str = "GameFiles-";

/// Structured timestamp parsed from an **Autoscan Report** filename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReportFilenameTimestamp {
    /// Four-digit year (`1900..=2100`).
    pub year: u16,
    /// Calendar month (`1..=12`).
    pub month: u8,
    /// Calendar day of month (`1..=31`, bounded by the month's length).
    pub day: u8,
    /// Optional `(hour, minute, second)` time-of-day component when present in the filename.
    pub time: Option<(u8, u8, u8)>,
}

impl fmt::Display for ReportFilenameTimestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.time {
            Some((hour, minute, second)) => write!(
                f,
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                self.year, self.month, self.day, hour, minute, second
            ),
            None => write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day),
        }
    }
}

/// One canonically ordered and formatted **Autoscan Report** in the **Autoscan Report Catalog**.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    /// Full path to the discovered **Autoscan Report** file.
    pub path: PathBuf,
    /// Report filename without directory components.
    pub filename: String,
    /// Structured timestamp parsed from `filename`, when present.
    pub filename_timestamp: Option<ReportFilenameTimestamp>,
    /// Canonical Display Content timestamp: filename timestamp, else UTC `modified` time
    /// (`YYYY-MM-DD HH:MM:SS UTC`), else `None` (frontends render their own placeholder as
    /// Display Layout).
    pub display_timestamp: Option<String>,
    /// File size in bytes.
    pub size_bytes: u64,
    /// Canonical Display Content size (`B` / `{:.1} KB` / `{:.2} MB`).
    pub display_size: String,
    /// Last-modified timestamp from filesystem metadata, when available.
    pub modified: Option<SystemTime>,
    /// Session-scoped unread `NEW` flag, cleared by [`AutoscanReportCatalog::mark_read`].
    pub is_new: bool,
}

/// Plain-path directory inputs for an [`AutoscanReportCatalog`] (never takes `UserSettings`,
/// preserving ADR-0009's dependency boundary).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogDirectories {
    primary: Vec<PathBuf>,
    custom: Vec<PathBuf>,
}

impl CatalogDirectories {
    /// Builds the standard directory layout anchored to an **Installation Root**:
    /// `<installation_root>/Crash Logs` as the primary directory plus any non-empty absolute
    /// custom scan directories.
    #[must_use]
    pub fn for_installation_root<I, P>(installation_root: &Path, custom_dirs: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        let mut primary = Vec::new();
        if !installation_root.as_os_str().is_empty() {
            primary.push(installation_root.join("Crash Logs"));
        }

        let mut custom = Vec::new();
        for dir in custom_dirs {
            let trimmed = trim_path(dir.as_ref());
            if !trimmed.as_os_str().is_empty() && trimmed.is_absolute() {
                custom.push(trimmed);
            }
        }

        Self { primary, custom }
    }

    /// Builds a directory configuration from an explicit list of directories (non-empty paths are
    /// retained in order).
    #[must_use]
    pub fn from_paths<I, P>(dirs: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        let primary = dirs
            .into_iter()
            .map(|dir| trim_path(dir.as_ref()))
            .filter(|dir| !dir.as_os_str().is_empty())
            .collect();
        Self {
            primary,
            custom: Vec::new(),
        }
    }

    /// Primary directories configured for discovery.
    #[must_use]
    pub fn primary(&self) -> &[PathBuf] {
        &self.primary
    }

    /// Custom scan directories configured for discovery.
    #[must_use]
    pub fn custom(&self) -> &[PathBuf] {
        &self.custom
    }

    fn all_deduped(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for dir in self.primary.iter().chain(self.custom.iter()) {
            let key = lexical_path_key(dir);
            if seen.insert(key) {
                out.push(dir.clone());
            }
        }
        out
    }
}

/// Change status of the caller's currently selected **Autoscan Report** across one refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedReportStatus {
    /// Caller passed `None` for the selected report path.
    NoneSelected,
    /// Selected report remains present with unchanged `(size_bytes, modified)`.
    Unchanged,
    /// Selected report remains present, but its `(size_bytes, modified)` changed on disk.
    Overwritten,
    /// Selected report is no longer present in the refreshed catalog.
    Disappeared,
}

/// Zero-allocation summary returned from one committed catalog refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshSummary {
    /// `true` iff the ordered catalog entries or any entry's `(size_bytes, modified, is_new)`
    /// changed since the previous snapshot.
    pub inventory_changed: bool,
    /// `true` iff [`AutoscanReportCatalog::watchable_directories`] changed since the previous
    /// applied refresh.
    pub watchable_dirs_changed: bool,
    /// Change status for the caller's currently selected report path.
    pub selected: SelectedReportStatus,
}

/// Result of applying an off-thread [`CatalogRefreshBatch`] to an [`AutoscanReportCatalog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// Batch matched the latest issued generation and updated catalog state.
    Applied(RefreshSummary),
    /// Batch belonged to a superseded or already-applied generation; state was left untouched.
    Stale,
}

/// Result of immediately pruning a locally deleted **Autoscan Report** from the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveOutcome {
    /// `true` if the path was present in the catalog and removed.
    pub removed: bool,
    /// Adjacent entry path for selection fallback (next entry at the same index, or previous
    /// entry if the last item was removed).
    pub adjacent: Option<PathBuf>,
}

/// Opaque, `Send + 'static` off-thread discovery plan produced by
/// [`AutoscanReportCatalog::prepare_refresh`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRefreshPlan {
    generation: u64,
    directories: Vec<PathBuf>,
}

impl CatalogRefreshPlan {
    /// Deduplicated directories scheduled for non-recursive discovery.
    #[must_use]
    pub fn directories(&self) -> &[PathBuf] {
        &self.directories
    }

    /// Runs synchronous non-recursive filesystem discovery across [`Self::directories`] on the
    /// calling thread (inline or inside `tokio::task::spawn_blocking`).
    #[must_use]
    pub fn execute(self) -> CatalogRefreshBatch {
        let mut scanned_dirs = Vec::with_capacity(self.directories.len());
        let mut watchable_directories = Vec::new();
        let mut watchable_keys = HashSet::new();
        let mut seen_report_keys = HashSet::new();
        let mut entries = Vec::new();

        for dir in self.directories {
            let lexical_dir_key = lexical_path_key(&dir);
            let canonical_dir_key = canonical_path_key(&dir);
            let exists = dir.is_dir();

            if exists && watchable_keys.insert(canonical_dir_key.clone()) {
                watchable_directories.push(dir.clone());
            }

            scanned_dirs.push(ScannedDirectory {
                lexical_key: lexical_dir_key,
                canonical_key: canonical_dir_key,
                exists,
            });

            let Ok(read_dir) = std::fs::read_dir(&dir) else {
                continue;
            };

            for entry in read_dir.flatten() {
                let filename = entry.file_name().to_string_lossy().into_owned();
                if !is_autoscan_report_filename(&filename) {
                    continue;
                }

                let path = entry.path();
                let Ok(metadata) = std::fs::metadata(&path) else {
                    continue;
                };
                if !metadata.is_file() {
                    continue;
                }

                let lexical_key = lexical_path_key(&path);
                let canonical_key = canonical_path_key(&path);
                if !seen_report_keys.insert(canonical_key.clone()) {
                    continue;
                }

                let parent_lexical_key = path.parent().map(lexical_path_key);
                let parent_canonical_key = path.parent().map(canonical_path_key);
                let filename_timestamp = parse_report_filename_timestamp(&filename);
                let size_bytes = metadata.len();
                let modified = metadata.modified().ok();
                let display_timestamp = format_report_timestamp(filename_timestamp, modified);
                let display_size = format_report_size(size_bytes);

                entries.push(ScannedReport {
                    lexical_key,
                    canonical_key,
                    parent_lexical_key,
                    parent_canonical_key,
                    entry: CatalogEntry {
                        path,
                        filename,
                        filename_timestamp,
                        display_timestamp,
                        size_bytes,
                        display_size,
                        modified,
                        is_new: false,
                    },
                });
            }
        }

        entries.sort_by(|left, right| {
            right
                .entry
                .modified
                .cmp(&left.entry.modified)
                .then_with(|| right.entry.filename.cmp(&left.entry.filename))
        });

        CatalogRefreshBatch {
            generation: self.generation,
            scanned_dirs,
            watchable_directories,
            entries,
        }
    }
}

/// Opaque, `Send + 'static` output of [`CatalogRefreshPlan::execute`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRefreshBatch {
    generation: u64,
    scanned_dirs: Vec<ScannedDirectory>,
    watchable_directories: Vec<PathBuf>,
    entries: Vec<ScannedReport>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScannedDirectory {
    lexical_key: String,
    canonical_key: String,
    exists: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScannedReport {
    lexical_key: String,
    canonical_key: String,
    parent_lexical_key: Option<String>,
    parent_canonical_key: Option<String>,
    entry: CatalogEntry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileFingerprint {
    size_bytes: u64,
    modified: Option<SystemTime>,
}

impl FileFingerprint {
    const fn from_entry(entry: &CatalogEntry) -> Self {
        Self {
            size_bytes: entry.size_bytes,
            modified: entry.modified,
        }
    }
}

/// Session-scoped **Autoscan Report Catalog**.
///
/// All in-memory methods perform zero filesystem syscalls and hold no locks. Use
/// [`Self::refresh`] for synchronous callers (`classic-tui`, `CxxReportCatalog`) or
/// [`Self::prepare_refresh`] -> [`CatalogRefreshPlan::execute`] -> [`Self::apply_refresh`] for
/// async Elm/MVU callers (`classic-iced`).
#[derive(Debug, Default)]
pub struct AutoscanReportCatalog {
    configured_dirs: Vec<PathBuf>,
    extra_dirs: Vec<PathBuf>,
    watchable_dirs: Vec<PathBuf>,
    watchable_dir_keys: Vec<String>,
    entries: Vec<CatalogEntry>,
    entry_keys: Vec<String>,
    entry_fingerprints: HashMap<String, FileFingerprint>,
    seeded_directories: HashSet<String>,
    seen_keys: HashSet<String>,
    unread_keys: HashSet<String>,
    lexical_to_canonical: HashMap<String, String>,
    issued_generation: u64,
    applied_generation: u64,
}

impl AutoscanReportCatalog {
    /// Creates an empty **Autoscan Report Catalog** with no configured directories.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an **Autoscan Report Catalog** preconfigured with `directories`.
    #[must_use]
    pub fn with_directories(directories: CatalogDirectories) -> Self {
        let mut catalog = Self::new();
        catalog.set_directories(directories);
        catalog
    }

    /// Replaces the configured scan directories while preserving session extra directories and
    /// previously seeded baselines.
    ///
    /// Returns `true` (and advances the internal scan generation) only when the normalized
    /// configured directory list actually changes.
    pub fn set_directories(&mut self, directories: CatalogDirectories) -> bool {
        let next = directories.all_deduped();
        let next_keys: Vec<String> = next.iter().map(|d| self.resolve_key(d)).collect();
        let prev_keys: Vec<String> = self
            .configured_dirs
            .iter()
            .map(|d| self.resolve_key(d))
            .collect();

        if next_keys == prev_keys {
            return false;
        }

        self.configured_dirs = next;
        self.advance_generation();
        true
    }

    /// Adds an extra session scan directory (for example, a Targeted Crash Log Scan Run folder).
    ///
    /// Returns `true` (and advances the internal scan generation) only if the directory was not
    /// already present.
    pub fn add_extra_directory(&mut self, dir: PathBuf) -> bool {
        let trimmed = trim_path(&dir);
        if trimmed.as_os_str().is_empty() {
            return false;
        }
        let key = self.resolve_key(&trimmed);
        if self
            .extra_dirs
            .iter()
            .any(|existing| self.resolve_key(existing) == key)
        {
            return false;
        }
        self.extra_dirs.push(trimmed);
        self.advance_generation();
        true
    }

    /// Explicitly registers **Autoscan Report** paths produced during the current session:
    /// marks each valid report as `NEW` (`seen` + `unread`) and adds its parent directory to
    /// tracked extra directories.
    ///
    /// Silently ignores paths whose filename does not satisfy [`is_autoscan_report_filename`]
    /// (including **Game Setup Reports**). Advances the internal generation whenever any valid
    /// report is registered so an older in-flight scan cannot prune newly created reports.
    pub fn register_generated<I, P>(&mut self, report_paths: I)
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        let mut any_registered = false;
        for raw_path in report_paths {
            let path = raw_path.as_ref();
            let Some(filename) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !is_autoscan_report_filename(filename) {
                continue;
            }

            let key = self.resolve_key(path);
            self.seen_keys.insert(key.clone());
            self.unread_keys.insert(key.clone());
            any_registered = true;

            if let Some(pos) = self.entry_keys.iter().position(|existing| existing == &key) {
                self.entries[pos].is_new = true;
            }

            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                let parent_key = self.resolve_key(parent);
                if !self
                    .extra_dirs
                    .iter()
                    .any(|existing| self.resolve_key(existing) == parent_key)
                {
                    self.extra_dirs.push(parent.to_path_buf());
                }
            }
        }

        if any_registered {
            self.advance_generation();
        }
    }

    /// Default infallible synchronous refresh: scans all configured and session-extra directories
    /// on the calling thread, reconciles baselines and unread state, and returns the resulting
    /// [`RefreshSummary`].
    pub fn refresh(&mut self, selected: Option<&Path>) -> RefreshSummary {
        let batch = self.prepare_refresh().execute();
        match self.apply_refresh(batch, selected) {
            RefreshOutcome::Applied(summary) => summary,
            RefreshOutcome::Stale => {
                unreachable!("synchronous refresh always applies its own latest generation")
            }
        }
    }

    /// Phase 1 of async refresh: advances the monotonic generation token and snapshots all
    /// deduplicated scan directories into an opaque `Send + 'static` [`CatalogRefreshPlan`].
    #[must_use]
    pub fn prepare_refresh(&mut self) -> CatalogRefreshPlan {
        let generation = self.advance_generation();
        CatalogRefreshPlan {
            generation,
            directories: self.directories(),
        }
    }

    /// Phase 2 of async refresh: reconciles `batch` if its generation matches the latest issued
    /// generation and has not already been applied; otherwise returns [`RefreshOutcome::Stale`]
    /// without mutating catalog state.
    pub fn apply_refresh(
        &mut self,
        batch: CatalogRefreshBatch,
        selected: Option<&Path>,
    ) -> RefreshOutcome {
        if batch.generation != self.issued_generation || batch.generation <= self.applied_generation
        {
            return RefreshOutcome::Stale;
        }
        self.applied_generation = batch.generation;

        // 1. Update canonical path aliases from this batch and migrate pre-scan lexical keys.
        for dir in &batch.scanned_dirs {
            self.record_alias(&dir.lexical_key, &dir.canonical_key);
        }
        for report in &batch.entries {
            self.record_alias(&report.lexical_key, &report.canonical_key);
            if let (Some(plex), Some(pcanon)) = (
                report.parent_lexical_key.as_deref(),
                report.parent_canonical_key.as_deref(),
            ) {
                self.record_alias(plex, pcanon);
            }
        }

        // 2. Capture directories that were unseeded before this batch (only existing directories
        //    become seeded so a not-yet-created folder seeds cleanly once created).
        let mut newly_seeded_dirs = HashSet::new();
        for dir in &batch.scanned_dirs {
            if dir.exists && !self.seeded_directories.contains(&dir.canonical_key) {
                newly_seeded_dirs.insert(dir.canonical_key.clone());
            }
        }

        let prev_fingerprints = std::mem::take(&mut self.entry_fingerprints);
        let prev_state: Vec<(String, FileFingerprint, bool)> = self
            .entry_keys
            .iter()
            .zip(self.entries.iter())
            .map(|(k, e)| (k.clone(), FileFingerprint::from_entry(e), e.is_new))
            .collect();

        let mut current_keys = HashSet::with_capacity(batch.entries.len());
        let mut new_entries = Vec::with_capacity(batch.entries.len());
        let mut new_entry_keys = Vec::with_capacity(batch.entries.len());
        let mut new_fingerprints = HashMap::with_capacity(batch.entries.len());

        // 3. Reconcile per-directory baseline seeding and `NEW` flags.
        for scanned in batch.entries {
            let key = scanned.canonical_key;
            let parent_already_seeded = scanned
                .parent_canonical_key
                .as_ref()
                .is_some_and(|pk| self.seeded_directories.contains(pk));

            if parent_already_seeded {
                if self.seen_keys.insert(key.clone()) {
                    // Newly appeared in an already-seeded directory -> mark NEW.
                    self.unread_keys.insert(key.clone());
                }
            } else {
                // First time seeing this directory: seed baseline without marking pre-existing
                // files NEW (while preserving any explicitly registered session NEW reports).
                self.seen_keys.insert(key.clone());
                if let Some(pk) = scanned.parent_canonical_key {
                    newly_seeded_dirs.insert(pk);
                }
            }

            let is_new = self.unread_keys.contains(&key);
            let mut entry = scanned.entry;
            entry.is_new = is_new;

            let fp = FileFingerprint::from_entry(&entry);
            new_fingerprints.insert(key.clone(), fp);
            current_keys.insert(key.clone());
            new_entry_keys.push(key);
            new_entries.push(entry);
        }

        self.seeded_directories.extend(newly_seeded_dirs);

        // 4. Prune removed files so unread counts stay accurate and re-created files become NEW.
        self.unread_keys.retain(|k| current_keys.contains(k));
        self.seen_keys.retain(|k| current_keys.contains(k));

        // 5. Evaluate selected report status against prior snapshot.
        let selected_status = match selected {
            None => SelectedReportStatus::NoneSelected,
            Some(sel_path) => {
                let sel_key = self.resolve_key(sel_path);
                match new_fingerprints.get(&sel_key) {
                    None => SelectedReportStatus::Disappeared,
                    Some(new_fp) => match prev_fingerprints.get(&sel_key) {
                        Some(old_fp) if old_fp != new_fp => SelectedReportStatus::Overwritten,
                        _ => SelectedReportStatus::Unchanged,
                    },
                }
            }
        };

        // 6. Compute inventory_changed and watchable_dirs_changed.
        let next_state: Vec<(String, FileFingerprint, bool)> = new_entry_keys
            .iter()
            .zip(new_entries.iter())
            .map(|(k, e)| (k.clone(), FileFingerprint::from_entry(e), e.is_new))
            .collect();
        let inventory_changed = prev_state != next_state;

        let next_watchable_keys: Vec<String> = batch
            .watchable_directories
            .iter()
            .map(|d| self.resolve_key(d))
            .collect();
        let watchable_dirs_changed = next_watchable_keys != self.watchable_dir_keys;

        self.entries = new_entries;
        self.entry_keys = new_entry_keys;
        self.entry_fingerprints = new_fingerprints;
        self.watchable_dirs = batch.watchable_directories;
        self.watchable_dir_keys = next_watchable_keys;

        RefreshOutcome::Applied(RefreshSummary {
            inventory_changed,
            watchable_dirs_changed,
            selected: selected_status,
        })
    }

    /// Clears the `NEW` flag on `path`, updating both [`Self::entries`] and
    /// [`Self::unread_count`]. Returns `true` if the entry was previously unread.
    ///
    /// Does not advance the scan generation so an in-flight discovery batch is not needlessly
    /// discarded.
    pub fn mark_read(&mut self, path: &Path) -> bool {
        let key = self.resolve_key(path);
        let was_unread = self.unread_keys.remove(&key);
        if was_unread && let Some(pos) = self.entry_keys.iter().position(|k| k == &key) {
            self.entries[pos].is_new = false;
        }
        was_unread
    }

    /// Immediately removes a locally deleted report from the catalog, seen set, and unread set,
    /// advancing the scan generation so an older in-flight scan cannot resurrect it. Does not
    /// touch the filesystem.
    pub fn remove_deleted(&mut self, path: &Path) -> RemoveOutcome {
        let key = self.resolve_key(path);
        self.seen_keys.remove(&key);
        self.unread_keys.remove(&key);
        self.entry_fingerprints.remove(&key);

        let Some(pos) = self.entry_keys.iter().position(|k| k == &key) else {
            return RemoveOutcome {
                removed: false,
                adjacent: None,
            };
        };

        self.entry_keys.remove(pos);
        self.entries.remove(pos);
        self.advance_generation();

        let adjacent = if self.entries.is_empty() {
            None
        } else {
            let next_idx = pos.min(self.entries.len() - 1);
            Some(self.entries[next_idx].path.clone())
        };

        RemoveOutcome {
            removed: true,
            adjacent,
        }
    }

    /// Canonical newest-first slice of currently discovered **Autoscan Reports**.
    #[must_use]
    pub fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    /// Zero-I/O lookup for a single entry by normalized path identity.
    #[must_use]
    pub fn entry(&self, path: &Path) -> Option<&CatalogEntry> {
        let key = self.resolve_key(path);
        self.entry_keys
            .iter()
            .position(|k| k == &key)
            .map(|pos| &self.entries[pos])
    }

    /// Returns whether `path` is currently marked unread (`NEW`).
    #[must_use]
    pub fn is_new(&self, path: &Path) -> bool {
        self.unread_keys.contains(&self.resolve_key(path))
    }

    /// Count of currently unread session-new **Autoscan Reports**.
    #[must_use]
    pub fn unread_count(&self) -> usize {
        self.unread_keys.len()
    }

    /// Newest **Autoscan Report** in the catalog, if any.
    #[must_use]
    pub fn newest(&self) -> Option<&CatalogEntry> {
        self.entries.first()
    }

    /// Newest unread (`NEW`) **Autoscan Report** currently in [`Self::entries`], if any.
    #[must_use]
    pub fn newest_unread(&self) -> Option<&CatalogEntry> {
        self.entries.iter().find(|entry| entry.is_new)
    }

    /// Returns `true` when `paths` is non-empty and every path is present in [`Self::entries`].
    #[must_use]
    pub fn contains_all<I, P>(&self, paths: I) -> bool
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        let mut any = false;
        for target in paths {
            any = true;
            let key = self.resolve_key(target.as_ref());
            if !self.entry_keys.iter().any(|existing| existing == &key) {
                return false;
            }
        }
        any
    }

    /// Deduplicated union of configured and session-extra scan directories (zero syscalls).
    #[must_use]
    pub fn directories(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        let mut seen = HashSet::new();
        for dir in self.configured_dirs.iter().chain(self.extra_dirs.iter()) {
            let key = self.resolve_key(dir);
            if seen.insert(key) {
                dirs.push(dir.clone());
            }
        }
        dirs
    }

    /// Extra session directories recorded via [`Self::add_extra_directory`] or
    /// [`Self::register_generated`].
    #[must_use]
    pub fn extra_directories(&self) -> &[PathBuf] {
        &self.extra_dirs
    }

    /// Existing directories observed during the last applied refresh (zero-I/O input for OS
    /// filesystem watchers).
    #[must_use]
    pub fn watchable_directories(&self) -> &[PathBuf] {
        &self.watchable_dirs
    }

    fn advance_generation(&mut self) -> u64 {
        self.issued_generation = self.issued_generation.wrapping_add(1);
        if self.issued_generation == 0 {
            self.issued_generation = 1;
        }
        self.issued_generation
    }

    fn resolve_key(&self, path: &Path) -> String {
        let lex = lexical_path_key(path);
        self.lexical_to_canonical.get(&lex).cloned().unwrap_or(lex)
    }

    fn record_alias(&mut self, lexical_key: &str, canonical_key: &str) {
        if lexical_key == canonical_key {
            return;
        }
        self.lexical_to_canonical
            .insert(lexical_key.to_string(), canonical_key.to_string());

        if self.seen_keys.remove(lexical_key) {
            self.seen_keys.insert(canonical_key.to_string());
        }
        if self.unread_keys.remove(lexical_key) {
            self.unread_keys.insert(canonical_key.to_string());
        }
        if self.seeded_directories.remove(lexical_key) {
            self.seeded_directories.insert(canonical_key.to_string());
        }
        if let Some(fp) = self.entry_fingerprints.remove(lexical_key) {
            self.entry_fingerprints
                .entry(canonical_key.to_string())
                .or_insert(fp);
        }
    }
}

/// Returns whether `filename` names an **Autoscan Report**: matches `*-AUTOSCAN.md` (ASCII
/// case-insensitive suffix with a non-empty prefix before `-AUTOSCAN.md`) and does **not** start
/// with `GameFiles-` (ASCII case-insensitive), excluding legacy **Game Setup Reports**.
#[must_use]
pub fn is_autoscan_report_filename(filename: &str) -> bool {
    let suffix_len = AUTOSCAN_REPORT_SUFFIX.len();
    let matches_suffix = filename.len() > suffix_len
        && filename.is_char_boundary(filename.len() - suffix_len)
        && filename[filename.len() - suffix_len..].eq_ignore_ascii_case(AUTOSCAN_REPORT_SUFFIX);
    if !matches_suffix {
        return false;
    }

    let prefix_len = GAME_SETUP_REPORT_PREFIX.len();
    let is_game_setup_report = filename.len() >= prefix_len
        && filename.is_char_boundary(prefix_len)
        && filename[..prefix_len].eq_ignore_ascii_case(GAME_SETUP_REPORT_PREFIX);
    !is_game_setup_report
}

/// Parses a structured timestamp from a report filename.
///
/// Recognizes `YYYY-MM-DD-HH-MM-SS`, `YYYY-MM-DD_HH-MM-SS`, underscore-separated date/time
/// tokens, and `YYYY-MM-DD` date-only fallbacks. Returns `None` when no valid calendar date
/// appears in `filename`.
#[must_use]
pub fn parse_report_filename_timestamp(filename: &str) -> Option<ReportFilenameTimestamp> {
    let parts: Vec<&str> = filename.split(['-', '_', '.']).collect();

    for i in 0..parts.len() {
        let Some(year) = parse_fixed_digits::<u16>(parts[i], 4) else {
            continue;
        };
        if !(1900..=2100).contains(&year) || i + 2 >= parts.len() {
            continue;
        }

        let Some(month) = parse_fixed_digits::<u8>(parts[i + 1], 2) else {
            continue;
        };
        if !(1..=12).contains(&month) {
            continue;
        }

        let Some(day) = parse_fixed_digits::<u8>(parts[i + 2], 2) else {
            continue;
        };
        if day == 0 || day > days_in_month(year, month) {
            continue;
        }

        let time = if i + 5 < parts.len() {
            match (
                parse_fixed_digits::<u8>(parts[i + 3], 2),
                parse_fixed_digits::<u8>(parts[i + 4], 2),
                parse_fixed_digits::<u8>(parts[i + 5], 2),
            ) {
                (Some(hour), Some(minute), Some(second))
                    if hour < 24 && minute < 60 && second < 60 =>
                {
                    Some((hour, minute, second))
                }
                _ => None,
            }
        } else {
            None
        };

        return Some(ReportFilenameTimestamp {
            year,
            month,
            day,
            time,
        });
    }

    None
}

/// Formats a byte count into canonical Display Content (`B`, `{:.1} KB`, `{:.2} MB`).
#[must_use]
pub fn format_report_size(size_bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if size_bytes < 1024 {
        format!("{size_bytes} B")
    } else if (size_bytes as f64) < MIB {
        format!("{:.1} KB", size_bytes as f64 / KIB)
    } else {
        format!("{:.2} MB", size_bytes as f64 / MIB)
    }
}

/// Formats canonical timestamp Display Content: `filename_timestamp` when present, else UTC
/// `modified` (`YYYY-MM-DD HH:MM:SS UTC`), else `None` (pre-epoch or missing).
#[must_use]
pub fn format_report_timestamp(
    filename_timestamp: Option<ReportFilenameTimestamp>,
    modified: Option<SystemTime>,
) -> Option<String> {
    if let Some(ts) = filename_timestamp {
        return Some(ts.to_string());
    }
    modified.and_then(format_system_time_utc)
}

/// Asynchronously reads an **Autoscan Report** file with encoding detection via
/// `classic-file-io-core`.
///
/// Decodes UTF-8 (including UTF-8 BOM) and falls back to Windows-1252 for legacy files.
///
/// # Errors
///
/// Returns [`FileIOError`] when the file cannot be read.
pub async fn read_report_file(path: &Path) -> Result<String, FileIOError> {
    read_text_file(path).await
}

/// Synchronously reads an **Autoscan Report** file with encoding detection via
/// `classic-file-io-core`.
///
/// Decodes UTF-8 (including UTF-8 BOM) and falls back to Windows-1252 for legacy files.
///
/// # Errors
///
/// Returns [`FileIOError`] when the file cannot be read.
pub fn read_report_file_sync(path: &Path) -> Result<String, FileIOError> {
    read_text_file_sync(path)
}

fn format_system_time_utc(time: SystemTime) -> Option<String> {
    let duration = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    let total_secs = duration.as_secs();
    let days = (total_secs / 86_400) as i64;
    let secs_of_day = total_secs % 86_400;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (proleptic Gregorian calendar, UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }

    Some(format!(
        "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC"
    ))
}

fn trim_path(path: &Path) -> PathBuf {
    match path.to_str() {
        Some(text) => PathBuf::from(text.trim()),
        None => path.to_path_buf(),
    }
}

fn lexical_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    #[cfg(not(windows))]
    let stripped = raw.into_owned();

    let cleaned = clean_lexical_path(Path::new(&stripped));
    let text = cleaned.to_string_lossy();
    #[cfg(windows)]
    {
        text.replace('/', r"\").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        text.into_owned()
    }
}

fn canonical_path_key(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| {
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
            && let Ok(canon_parent) = parent.canonicalize()
        {
            return canon_parent.join(name);
        }
        path.to_path_buf()
    });
    lexical_path_key(&resolved)
}

fn clean_lexical_path(path: &Path) -> PathBuf {
    let mut stack: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match stack.last() {
                Some(Component::Normal(_)) => {
                    stack.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => stack.push(component),
            },
            other => stack.push(other),
        }
    }
    stack.into_iter().collect()
}

fn parse_fixed_digits<T: std::str::FromStr>(token: &str, width: usize) -> Option<T> {
    if token.len() == width && token.bytes().all(|b| b.is_ascii_digit()) {
        token.parse().ok()
    } else {
        None
    }
}

const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

#[cfg(test)]
#[path = "report_discovery_tests.rs"]
mod tests;
