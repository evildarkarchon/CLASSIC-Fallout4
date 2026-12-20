//! Deep vertical module for the `Results` Autoscan Report viewer workspace.
//!
//! Owns [`ResultsWorkspace`] (newest-first report list, search filter, per-directory `NEW` badge
//! baseline lifecycle, monotonic `load_generation` / `discovery_generation` guards, chunked
//! `markdown::Content` parsing mitigating Iced `#3547`, zoom `80..=200%`, and split-pane width
//! `20..=60%`), pure [`ResultsWorkspace::reduce`], [`view`] layout, and async/filesystem
//! [`workflow`] + [`watcher`] modules.
//!
//! Never mutates sibling workspaces or global shell chrome directly; cross-workspace intents are
//! returned as [`ShellSignal`] values inside [`Outcome`].

use std::path::{Path, PathBuf};

use classic_scanlog_core::report_discovery::{
    AutoscanReportCatalog, CatalogDirectories, CatalogEntry, CatalogRefreshBatch,
    CatalogRefreshPlan, RefreshOutcome, SelectedReportStatus,
};
use classic_user_settings_core::UserSettings;
use iced::Subscription;
use iced::widget::markdown;

use crate::shell::desktop::validate_https_url;
use crate::shell::modals::{ActiveModal, DecisionKind};
use crate::shell::signal::ShellSignal;
use crate::shell::state::is_iced_state_persist_eligible;
use crate::widgets::split_pane::clamp_split_percent;

pub mod view;
pub mod watcher;
pub mod workflow;

pub use workflow::FileOpenOutcome;

/// Minimum Results Markdown zoom percentage (`80%`).
pub const MIN_RESULTS_ZOOM_PERCENT: u16 = 80;
/// Maximum Results Markdown zoom percentage (`200%`).
pub const MAX_RESULTS_ZOOM_PERCENT: u16 = 200;
/// Default Results Markdown zoom percentage (`100%`).
pub const DEFAULT_RESULTS_ZOOM_PERCENT: u16 = 100;
/// Zoom button / shortcut increment (`10%`).
pub const RESULTS_ZOOM_STEP: u16 = 10;

/// Reports at or below `256 KB` parse in a single synchronous `~32 KB` blank-line chunked pass.
pub const LARGE_REPORT_THRESHOLD_BYTES: usize = 256 * 1024;
/// Target byte size per blank-line `markdown::Content::push_str` chunk (`~32 KB`).
pub const NORMAL_CHUNK_TARGET_BYTES: usize = 32 * 1024;
/// Per-frame byte budget for anomalously large (`> 256 KB`) reports (`~128 KB`).
pub const LARGE_FRAME_BUDGET_BYTES: usize = 128 * 1024;

/// Clamps a Results zoom percentage to `80..=200%`.
#[must_use]
pub const fn clamp_zoom_percent(percent: u16) -> u16 {
    if percent < MIN_RESULTS_ZOOM_PERCENT {
        MIN_RESULTS_ZOOM_PERCENT
    } else if percent > MAX_RESULTS_ZOOM_PERCENT {
        MAX_RESULTS_ZOOM_PERCENT
    } else {
        percent
    }
}

/// Formats the timestamp placeholder for a [`CatalogEntry`] as frontend **Display Layout**
/// (using the catalog's canonical `display_timestamp` or `"Unknown date"` when absent).
#[must_use]
pub fn report_timestamp_display(entry: &CatalogEntry) -> &str {
    entry.display_timestamp.as_deref().unwrap_or("Unknown date")
}

/// Classified safe link destination from a Results Markdown click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultsLinkTarget {
    Https(String),
    File(PathBuf),
}

/// Classifies a Markdown link URI into a safe `https:` URL or local `file:` path, rejecting all
/// other URI schemes (`http:`, `javascript:`, `ms-msdt:`, `ftp:`, etc.).
pub fn classify_results_link(uri: &str) -> Result<ResultsLinkTarget, String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err("Refused to open empty link.".to_string());
    }

    if let Some(prefix) = trimmed.get(..8)
        && prefix.eq_ignore_ascii_case("https://")
    {
        let validated = validate_https_url(trimmed)?;
        return Ok(ResultsLinkTarget::Https(validated.to_string()));
    }

    if let Some(prefix) = trimmed.get(..5)
        && prefix.eq_ignore_ascii_case("file:")
    {
        let path = parse_file_uri(trimmed)?;
        return Ok(ResultsLinkTarget::File(path));
    }

    Err(format!(
        "Refused to open unsupported link scheme (only https: and file: links are allowed): `{trimmed}`"
    ))
}

/// Parses a `file:` URI into a local [`PathBuf`], handling percent-decoding, `localhost`,
/// Windows drive letters (`/C:/...` -> `C:\...`), and Windows UNC paths (`file://server/share/...`).
pub fn parse_file_uri(uri: &str) -> Result<PathBuf, String> {
    let trimmed = uri.trim();
    let Some(rest) = trimmed
        .get(..5)
        .filter(|prefix| prefix.eq_ignore_ascii_case("file:"))
        .map(|_| &trimmed[5..])
    else {
        return Err(format!("Not a file: URI: `{trimmed}`"));
    };

    // Strip optional query / fragment suffix.
    let without_suffix = rest.split(['?', '#']).next().unwrap_or(rest);

    let raw_path = if let Some(after_slashes) = without_suffix.strip_prefix("//") {
        if let Some(after_localhost) = after_slashes
            .get(..10)
            .filter(|s| s.eq_ignore_ascii_case("localhost/"))
            .map(|_| &after_slashes[9..])
        {
            after_localhost.to_string()
        } else if after_slashes.starts_with('/') {
            after_slashes.to_string()
        } else if !after_slashes.is_empty() {
            // UNC authority (e.g. file://server/share/file.md)
            #[cfg(windows)]
            {
                let decoded = percent_decode(after_slashes)?;
                let unc = format!(r"\\{}", decoded.replace('/', r"\"));
                if unc.trim_matches('\\').is_empty() {
                    return Err(format!("Malformed empty file: URI: `{trimmed}`"));
                }
                return Ok(PathBuf::from(unc));
            }
            #[cfg(not(windows))]
            {
                format!("/{after_slashes}")
            }
        } else {
            return Err(format!("Malformed empty file: URI: `{trimmed}`"));
        }
    } else {
        without_suffix.to_string()
    };

    let decoded = percent_decode(&raw_path)?;
    if decoded.is_empty() || decoded == "/" {
        return Err(format!("Malformed empty file: URI: `{trimmed}`"));
    }

    #[cfg(windows)]
    {
        let normalized = strip_leading_slash_for_windows_drive(&decoded).replace('/', r"\");
        if normalized.is_empty() {
            return Err(format!("Malformed empty file: URI: `{trimmed}`"));
        }
        Ok(PathBuf::from(normalized))
    }
    #[cfg(not(windows))]
    {
        Ok(PathBuf::from(decoded))
    }
}

#[cfg(windows)]
fn strip_leading_slash_for_windows_drive(path: &str) -> &str {
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        &path[1..]
    } else {
        path
    }
}

fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).map_err(|_| format!("Invalid UTF-8 in file: URI path `{input}`"))
}

const fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Finds the end byte offset of the next blank-line-delimited Markdown chunk starting at `start`
/// targeting roughly `target_bytes`, avoiding splits inside fenced code blocks when possible and
/// always landing on a valid UTF-8 character boundary.
#[must_use]
pub fn find_blank_line_chunk_end(source: &str, start: usize, target_bytes: usize) -> usize {
    let len = source.len();
    if start >= len {
        return len;
    }
    let target_bytes = target_bytes.max(1);
    let ideal = start.saturating_add(target_bytes);
    if ideal >= len {
        return len;
    }
    let hard_cap = start
        .saturating_add(target_bytes.saturating_mul(2))
        .min(len);

    let mut pos = start;
    let mut in_fence = false;
    let mut fence_char: Option<u8> = None;
    let mut last_blank_before_ideal: Option<usize> = None;

    while pos < len {
        let remaining = &source[pos..];
        let line_len = remaining.find('\n').map_or(remaining.len(), |idx| idx + 1);
        let line = &remaining[..line_len];
        let trimmed = line.trim();

        if let Some(marker) = fence_marker(trimmed) {
            if !in_fence {
                in_fence = true;
                fence_char = Some(marker);
            } else if fence_char == Some(marker) {
                in_fence = false;
                fence_char = None;
            }
        }

        let next_pos = pos + line_len;
        if !in_fence && trimmed.is_empty() {
            if next_pos >= ideal {
                return next_pos;
            }
            last_blank_before_ideal = Some(next_pos);
        }

        if next_pos >= hard_cap {
            if let Some(prev_blank) = last_blank_before_ideal {
                return prev_blank;
            }
            return next_pos;
        }

        pos = next_pos;
    }

    len
}

fn fence_marker(trimmed_line: &str) -> Option<u8> {
    if trimmed_line.starts_with("```") {
        Some(b'`')
    } else if trimmed_line.starts_with("~~~") {
        Some(b'~')
    } else {
        None
    }
}

/// Pushes up to `budget_bytes` of `source[start..]` into `content` in `~32 KB` blank-line chunks,
/// returning the updated byte offset.
pub fn push_markdown_budget(
    content: &mut markdown::Content,
    source: &str,
    start: usize,
    budget_bytes: usize,
) -> usize {
    let len = source.len();
    if start >= len {
        return len;
    }

    let limit = start.saturating_add(budget_bytes.max(1)).min(len);
    let mut offset = start;

    while offset < limit {
        let next = find_blank_line_chunk_end(source, offset, NORMAL_CHUNK_TARGET_BYTES);
        if next <= offset {
            break;
        }
        content.push_str(&source[offset..next]);
        offset = next;
    }

    offset
}

/// Non-blocking inline notice displayed inside the Results workspace (missing `file:` fallback,
/// rejected URL scheme warning, delete error, etc.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultsNotice {
    pub generation: u64,
    pub is_warning: bool,
    pub message: String,
}

/// Parsed Markdown report ready for display in the right viewer sheet.
pub struct LoadedReportView {
    pub path: PathBuf,
    /// Raw normalized Markdown text copied verbatim by **`Copy All`** and sliced across frames
    /// for reports `> 256 KB`.
    pub raw_markdown: String,
    pub content: markdown::Content,
    pub parsed_offset: usize,
    pub is_rendering: bool,
}

/// Active state of the right-hand Results report viewer.
pub enum ReportViewerState {
    Empty,
    Loading { path: PathBuf },
    Ready(Box<LoadedReportView>),
    Error { path: PathBuf, message: String },
}

/// Read-only context supplied by `App` into [`ResultsWorkspace::reduce`].
#[derive(Debug, Clone, Copy)]
pub struct ResultsContext<'a> {
    pub classic_root: &'a Path,
    pub settings: &'a UserSettings,
    pub custom_scan_folder: &'a str,
    pub is_results_active: bool,
    pub watcher_paused: bool,
    pub shortcuts_enabled: bool,
}

/// Scoped MVU messages owned by the `Results` workspace.
#[derive(Debug, Clone)]
pub enum Message {
    // List, search & discovery
    SearchChanged(String),
    ClearSearch,
    SelectReport(PathBuf),
    Refresh,
    DirectoryChanged,
    Discovered(CatalogRefreshBatch),

    // Report loading & chunked rendering
    ReportLoaded {
        generation: u64,
        path: PathBuf,
        result: Result<String, String>,
    },
    RenderChunkTick(u64),

    // Layout & zoom
    SplitResized(u8),
    ZoomIn,
    ZoomOut,
    ZoomReset,

    // Toolbar & report actions
    OpenFolder,
    CopyPath,
    CopyAll,
    CopyCodeBlock(String),
    RequestDelete,
    ConfirmDelete(PathBuf),
    ReportDeleted {
        path: PathBuf,
        result: Result<(), String>,
    },

    // Markdown links & notices
    LinkClicked(String),
    FileLinkOpened(Result<FileOpenOutcome, String>),
    ClearNotice(u64),

    // Keyboard shortcuts (gated by `ctx.shortcuts_enabled`)
    ShortcutFocusSearch,
    ShortcutRefresh,
    ShortcutZoomIn,
    ShortcutZoomOut,
    ShortcutZoomReset,
}

/// Pure side-effect intents emitted by [`ResultsWorkspace::reduce`] and executed by
/// [`workflow::execute`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    DiscoverReports(CatalogRefreshPlan),
    LoadReport { path: PathBuf, generation: u64 },
    ScheduleMarkdownChunkTick { generation: u64 },
    DeleteReport { path: PathBuf },
    OpenFileLink(PathBuf),
    ScheduleNoticeClear { generation: u64 },
    FocusSearchInput,
}

/// Pure return bundle of [`ResultsWorkspace::reduce`] and shell entry/open helpers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub effects: Vec<Effect>,
    pub signals: Vec<ShellSignal>,
}

impl Outcome {
    /// Returns an empty [`Outcome`] with no effects or shell signals.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Returns an [`Outcome`] carrying one workspace [`Effect`].
    #[must_use]
    pub fn effect(effect: Effect) -> Self {
        Self {
            effects: vec![effect],
            signals: Vec::new(),
        }
    }

    /// Returns an [`Outcome`] carrying one [`ShellSignal`].
    #[must_use]
    pub fn signal(signal: ShellSignal) -> Self {
        Self {
            effects: Vec::new(),
            signals: vec![signal],
        }
    }
}

/// Complete UI-thread state and pure reducer for the `Results` workspace.
pub struct ResultsWorkspace {
    pub catalog: AutoscanReportCatalog,
    pub search_query: String,
    pub selected_path: Option<PathBuf>,
    pub viewer: ReportViewerState,
    pub load_generation: u64,
    pub zoom_percent: u16,
    pub persisted_zoom_percent: u16,
    pub list_width_percent: u8,
    pub persisted_list_width_percent: u8,
    pub notice_generation: u64,
    pub notice: Option<ResultsNotice>,
    pending_select_newest_new: bool,
}

impl ResultsWorkspace {
    /// Initializes `ResultsWorkspace` presentation state from opened [`UserSettings`], clamping
    /// persisted zoom (`80..=200%`) and split-pane list width (`20..=60%`).
    #[must_use]
    pub fn from_settings(settings: &UserSettings) -> Self {
        let iced_state = settings.frontend_state().iced();
        let zoom = clamp_zoom_percent(iced_state.results_zoom_percent());
        let width = clamp_split_percent(iced_state.results_list_width_percent());

        Self {
            catalog: AutoscanReportCatalog::new(),
            search_query: String::new(),
            selected_path: None,
            viewer: ReportViewerState::Empty,
            load_generation: 0,
            zoom_percent: zoom,
            persisted_zoom_percent: zoom,
            list_width_percent: width,
            persisted_list_width_percent: width,
            notice_generation: 0,
            notice: None,
            pending_select_newest_new: false,
        }
    }

    /// Returns the count of currently unread session-new Autoscan Reports (drives the left rail
    /// `Results` badge directly without a mirrored shell counter).
    #[must_use]
    pub fn unread_count(&self) -> usize {
        self.catalog.unread_count()
    }

    /// Returns whether `path` currently carries the `NEW` badge.
    #[must_use]
    pub fn is_report_new(&self, path: &Path) -> bool {
        self.catalog.is_new(path)
    }

    /// Returns reports filtered case-insensitively by `search_query` while preserving newest-first
    /// order.
    #[must_use]
    pub fn filtered_reports(&self) -> Vec<&CatalogEntry> {
        let needle = self.search_query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.catalog.entries().iter().collect();
        }
        self.catalog
            .entries()
            .iter()
            .filter(|report| report.filename.to_ascii_lowercase().contains(&needle))
            .collect()
    }

    /// Returns the currently selected [`CatalogEntry`] metadata, if present in the catalog.
    #[must_use]
    pub fn selected_report(&self) -> Option<&CatalogEntry> {
        self.selected_path
            .as_deref()
            .and_then(|path| self.catalog.entry(path))
    }

    /// Returns the raw normalized Markdown of the currently loaded report, when available.
    #[must_use]
    pub fn loaded_raw_markdown(&self) -> Option<&str> {
        match &self.viewer {
            ReportViewerState::Ready(view) => Some(view.raw_markdown.as_str()),
            _ => None,
        }
    }

    /// Returns whether the active report is currently slicing `> 256 KB` Markdown across frames.
    #[must_use]
    pub fn is_rendering_chunks(&self) -> bool {
        matches!(&self.viewer, ReportViewerState::Ready(view) if view.is_rendering)
    }

    /// Returns any extra report directories discovered from session targeted scans.
    #[must_use]
    pub fn extra_report_dirs(&self) -> &[PathBuf] {
        self.catalog.extra_directories()
    }

    /// Builds the plain-path [`CatalogDirectories`] projection from the **Installation Root**,
    /// saved `UserSettings`, and any in-memory custom scan folder override.
    #[must_use]
    pub fn build_catalog_directories(
        classic_root: &Path,
        settings: &UserSettings,
        custom_scan_folder: &str,
    ) -> CatalogDirectories {
        let custom = [
            Some(custom_scan_folder),
            settings.crash_log_scan_settings().custom_scan_input(),
        ]
        .into_iter()
        .flatten()
        .map(PathBuf::from);
        CatalogDirectories::for_installation_root(classic_root, custom)
    }

    /// Returns all directories currently configured or session-tracked for Autoscan Report
    /// discovery.
    #[must_use]
    pub fn discovery_directories(
        &self,
        classic_root: &Path,
        settings: &UserSettings,
        custom_scan_folder: &str,
    ) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        let configured =
            Self::build_catalog_directories(classic_root, settings, custom_scan_folder);
        let mut preview = AutoscanReportCatalog::with_directories(configured);
        for extra in self.catalog.extra_directories() {
            preview.add_extra_directory(extra.clone());
        }
        dirs.extend(preview.directories());
        dirs
    }

    /// Returns existing directories observed during the latest applied refresh for the `Results`
    /// filesystem watcher (zero UI-thread syscalls).
    #[must_use]
    pub fn watched_directories(&self) -> Vec<PathBuf> {
        self.catalog.watchable_directories().to_vec()
    }

    /// Builds the declarative `Results` directory watcher [`Subscription`] mapped to
    /// [`Message::DirectoryChanged`], paused whenever `paused` is `true`.
    pub fn watcher_subscription(watched_dirs: Vec<PathBuf>, paused: bool) -> Subscription<Message> {
        watcher::watch_directories_subscription(watched_dirs, paused)
            .map(|()| Message::DirectoryChanged)
    }

    /// Configures directories and prepares an off-thread [`Effect::DiscoverReports`] plan for the
    /// catalog (used on startup, refresh, and cross-workspace `DiscoverReports` signals).
    pub fn begin_discovery(
        &mut self,
        classic_root: &Path,
        settings: &UserSettings,
        custom_scan_folder: &str,
    ) -> Effect {
        let dirs = Self::build_catalog_directories(classic_root, settings, custom_scan_folder);
        self.catalog.set_directories(dirs);
        Effect::DiscoverReports(self.catalog.prepare_refresh())
    }

    /// Called by `App` when the user navigates into the `Results` workspace: selects & loads the
    /// newest report if nothing is selected yet, or marks the currently visible report as read.
    pub fn mark_visible_read_on_enter(&mut self) -> Outcome {
        if self.selected_path.is_none()
            && let Some((path, generation)) = self.select_newest_session_report(true)
        {
            return Outcome::effect(Effect::LoadReport { path, generation });
        }
        let _ = self.mark_selected_read();
        Outcome::empty()
    }

    /// Marks `report_paths` produced during a **Crash Log Scan Run** as `NEW` and records their
    /// parent directories for discovery/watching (ignoring any non-Autoscan Report paths).
    pub fn record_session_generated_reports(&mut self, report_paths: &[PathBuf]) {
        self.catalog.register_generated(report_paths);
    }

    /// Requests that the next discovery / switch selects the newest session-new Autoscan Report.
    pub fn request_select_newest_new(&mut self) {
        self.pending_select_newest_new = true;
    }

    /// Handles `Open Results` from a `Scan Summary` modal: arms `pending_select_newest_new`,
    /// immediately loads the newest session-new report only if every path in `expected_reports` is
    /// already present in `self.reports`, and always triggers a fresh discovery pass.
    pub fn request_open_reports(
        &mut self,
        expected_reports: &[PathBuf],
        classic_root: &Path,
        settings: &UserSettings,
        custom_scan_folder: &str,
    ) -> Outcome {
        self.request_select_newest_new();
        let mut effects = Vec::new();
        // Only select immediately if the latest scan's reports are already in the list;
        // otherwise keep `pending_select_newest_new` armed so the refreshed discovery batch
        // selects the truly newest session-new report instead of an older unread one.
        if self.contains_all_reports(expected_reports)
            && let Some((path, generation)) = self.select_newest_session_report(false)
        {
            effects.push(Effect::LoadReport { path, generation });
        }
        effects.push(self.begin_discovery(classic_root, settings, custom_scan_folder));
        Outcome {
            effects,
            signals: Vec::new(),
        }
    }

    /// Returns `(results_zoom_percent, results_list_width_percent)` overrides to persist on
    /// application close when `User Settings` is persist-eligible and values changed.
    #[must_use]
    pub fn persistable_zoom_and_split(&self, settings: &UserSettings) -> (Option<u16>, Option<u8>) {
        (
            self.changed_zoom_for_persist(settings),
            self.changed_list_width_for_persist(settings),
        )
    }

    /// Returns `Some(zoom_percent)` if `UI.iced.results_zoom_percent` should be persisted on close.
    #[must_use]
    pub fn changed_zoom_for_persist(&self, settings: &UserSettings) -> Option<u16> {
        if !is_iced_state_persist_eligible(settings) {
            return None;
        }
        (self.zoom_percent != self.persisted_zoom_percent).then_some(self.zoom_percent)
    }

    /// Returns `Some(width_percent)` if `UI.iced.results_list_width_percent` should be persisted
    /// on close.
    #[must_use]
    pub fn changed_list_width_for_persist(&self, settings: &UserSettings) -> Option<u8> {
        if !is_iced_state_persist_eligible(settings) {
            return None;
        }
        (self.list_width_percent != self.persisted_list_width_percent)
            .then_some(self.list_width_percent)
    }

    /// Pure state transition function for all `Results` workspace interactions, shortcuts,
    /// discovery/watcher ticks, and async completions.
    pub fn reduce(&mut self, msg: Message, ctx: ResultsContext<'_>) -> Outcome {
        match msg {
            Message::SearchChanged(query) => {
                self.search_query = query;
                Outcome::empty()
            }
            Message::ClearSearch => {
                self.search_query.clear();
                Outcome::empty()
            }
            Message::SelectReport(path) => {
                let (path, generation) = self.select_and_begin_load(path);
                Outcome::effect(Effect::LoadReport { path, generation })
            }
            Message::Refresh => Outcome::effect(self.begin_discovery(
                ctx.classic_root,
                ctx.settings,
                ctx.custom_scan_folder,
            )),
            Message::DirectoryChanged => {
                if ctx.watcher_paused {
                    return Outcome::empty();
                }
                Outcome::effect(self.begin_discovery(
                    ctx.classic_root,
                    ctx.settings,
                    ctx.custom_scan_folder,
                ))
            }
            Message::Discovered(batch) => self
                .apply_discovered_batch(batch, ctx.is_results_active)
                .map(|(path, load_gen)| {
                    Outcome::effect(Effect::LoadReport {
                        path,
                        generation: load_gen,
                    })
                })
                .unwrap_or_default(),
            Message::ReportLoaded {
                generation,
                path,
                result,
            } => self
                .apply_report_loaded(generation, path, result)
                .map(|chunk_gen| {
                    Outcome::effect(Effect::ScheduleMarkdownChunkTick {
                        generation: chunk_gen,
                    })
                })
                .unwrap_or_default(),
            Message::RenderChunkTick(generation) => self
                .advance_markdown_chunk(generation)
                .map(|chunk_gen| {
                    Outcome::effect(Effect::ScheduleMarkdownChunkTick {
                        generation: chunk_gen,
                    })
                })
                .unwrap_or_default(),
            Message::SplitResized(percent) => {
                self.set_list_width_percent(percent);
                Outcome::empty()
            }
            Message::ZoomIn => {
                self.zoom_in();
                Outcome::empty()
            }
            Message::ZoomOut => {
                self.zoom_out();
                Outcome::empty()
            }
            Message::ZoomReset => {
                self.zoom_reset();
                Outcome::empty()
            }
            Message::OpenFolder => {
                if let Some(path) = self.selected_path.clone() {
                    Outcome::signal(ShellSignal::RevealPath(path))
                } else {
                    Outcome::signal(ShellSignal::OpenPath(ctx.classic_root.join("Crash Logs")))
                }
            }
            Message::CopyPath => {
                let Some(path) = self.selected_path.as_ref() else {
                    return Outcome::empty();
                };
                Outcome::signal(ShellSignal::CopyToClipboard {
                    label: "Path".to_string(),
                    text: path.display().to_string(),
                })
            }
            Message::CopyAll => {
                let Some(raw) = self.loaded_raw_markdown() else {
                    return Outcome::empty();
                };
                Outcome::signal(ShellSignal::CopyToClipboard {
                    label: "Report".to_string(),
                    text: raw.to_string(),
                })
            }
            Message::CopyCodeBlock(code) => Outcome::signal(ShellSignal::CopyToClipboard {
                label: "Code Block".to_string(),
                text: code,
            }),
            Message::RequestDelete => {
                let Some(path) = self.selected_path.clone() else {
                    return Outcome::empty();
                };
                let filename = self
                    .selected_report()
                    .map(|report| report.filename.clone())
                    .unwrap_or_else(|| {
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    });
                Outcome::signal(ShellSignal::OpenModal(ActiveModal::Decision {
                    kind: DecisionKind::DeleteReport { path },
                    title: "Delete Autoscan Report?".to_string(),
                    body: format!("Permanently delete \"{filename}\"? This cannot be undone."),
                    confirm_label: "Delete Permanently".to_string(),
                    cancel_label: "Cancel".to_string(),
                }))
            }
            Message::ConfirmDelete(path) => Outcome::effect(Effect::DeleteReport { path }),
            Message::ReportDeleted { path, result } => match result {
                Ok(()) => {
                    let mut effects = Vec::new();
                    if let Some((next_path, generation)) = self.handle_report_deleted(&path) {
                        effects.push(Effect::LoadReport {
                            path: next_path,
                            generation,
                        });
                    }
                    effects.push(self.begin_discovery(
                        ctx.classic_root,
                        ctx.settings,
                        ctx.custom_scan_folder,
                    ));
                    Outcome {
                        effects,
                        signals: Vec::new(),
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to delete Autoscan Report");
                    let generation = self.set_notice(err, true);
                    Outcome::effect(Effect::ScheduleNoticeClear { generation })
                }
            },
            Message::LinkClicked(uri) => match classify_results_link(&uri) {
                Ok(ResultsLinkTarget::Https(url)) => {
                    Outcome::signal(ShellSignal::OpenExternalUrl(url))
                }
                Ok(ResultsLinkTarget::File(path)) => Outcome::effect(Effect::OpenFileLink(path)),
                Err(warning) => {
                    let generation = self.set_notice(warning, true);
                    Outcome::effect(Effect::ScheduleNoticeClear { generation })
                }
            },
            Message::FileLinkOpened(result) => match result {
                Ok(FileOpenOutcome::OpenedTarget) => Outcome::empty(),
                Ok(FileOpenOutcome::OpenedParentFallback {
                    missing_target,
                    opened_parent,
                }) => {
                    let target_name = missing_target
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| missing_target.display().to_string());
                    let msg = format!(
                        "Target \"{target_name}\" not found — opened parent folder: {}",
                        opened_parent.display()
                    );
                    let generation = self.set_notice(msg, true);
                    Outcome::effect(Effect::ScheduleNoticeClear { generation })
                }
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to open file: link");
                    let generation = self.set_notice(err, true);
                    Outcome::effect(Effect::ScheduleNoticeClear { generation })
                }
            },
            Message::ClearNotice(generation) => {
                self.clear_notice_if_current(generation);
                Outcome::empty()
            }
            Message::ShortcutFocusSearch => {
                if !ctx.shortcuts_enabled {
                    return Outcome::empty();
                }
                Outcome::effect(Effect::FocusSearchInput)
            }
            Message::ShortcutRefresh => {
                if !ctx.shortcuts_enabled {
                    return Outcome::empty();
                }
                Outcome::effect(self.begin_discovery(
                    ctx.classic_root,
                    ctx.settings,
                    ctx.custom_scan_folder,
                ))
            }
            Message::ShortcutZoomIn => {
                if !ctx.shortcuts_enabled {
                    return Outcome::empty();
                }
                self.zoom_in();
                Outcome::empty()
            }
            Message::ShortcutZoomOut => {
                if !ctx.shortcuts_enabled {
                    return Outcome::empty();
                }
                self.zoom_out();
                Outcome::empty()
            }
            Message::ShortcutZoomReset => {
                if !ctx.shortcuts_enabled {
                    return Outcome::empty();
                }
                self.zoom_reset();
                Outcome::empty()
            }
        }
    }

    // -------------------------------------------------------------------------
    // State helpers (also callable by tests and internal reducer paths)
    // -------------------------------------------------------------------------

    /// Sets a brief inline notice inside the Results workspace and returns its generation token.
    pub fn set_notice(&mut self, message: impl Into<String>, is_warning: bool) -> u64 {
        self.notice_generation = self.notice_generation.wrapping_add(1);
        self.notice = Some(ResultsNotice {
            generation: self.notice_generation,
            is_warning,
            message: message.into(),
        });
        self.notice_generation
    }

    /// Clears the inline Results notice only when `generation` matches the active notice.
    pub fn clear_notice_if_current(&mut self, generation: u64) {
        if self
            .notice
            .as_ref()
            .is_some_and(|n| n.generation == generation)
        {
            self.notice = None;
        }
    }

    /// Updates split width percentage in memory (clamped to `20..=60%`; persisted only on close).
    pub fn set_list_width_percent(&mut self, percent: u8) {
        self.list_width_percent = clamp_split_percent(percent);
    }

    /// Steps zoom in by `+10%`, clamped to `80..=200%`.
    pub fn zoom_in(&mut self) {
        self.zoom_percent = clamp_zoom_percent(self.zoom_percent.saturating_add(RESULTS_ZOOM_STEP));
    }

    /// Steps zoom out by `-10%`, clamped to `80..=200%`.
    pub fn zoom_out(&mut self) {
        self.zoom_percent = clamp_zoom_percent(self.zoom_percent.saturating_sub(RESULTS_ZOOM_STEP));
    }

    /// Resets zoom to `100%`.
    pub fn zoom_reset(&mut self) {
        self.zoom_percent = DEFAULT_RESULTS_ZOOM_PERCENT;
    }

    /// Marks `path` as read, clearing its `NEW` badge and decrementing [`Self::unread_count`].
    /// Returns `true` if the report was previously unread.
    pub fn mark_report_read(&mut self, path: &Path) -> bool {
        self.catalog.mark_read(path)
    }

    /// Returns whether every path in `paths` is already present in the catalog.
    #[must_use]
    pub fn contains_all_reports(&self, paths: &[PathBuf]) -> bool {
        self.catalog.contains_all(paths)
    }

    /// Marks the currently selected report as read when the user enters the `Results` workspace.
    pub fn mark_selected_read(&mut self) -> bool {
        let Some(selected) = self.selected_path.clone() else {
            return false;
        };
        self.mark_report_read(&selected)
    }

    /// Selects `path`, marks it as read, advances `load_generation`, transitions the viewer to
    /// `Loading`, and returns `(path, load_generation)` for `Effect::LoadReport`.
    pub fn select_and_begin_load(&mut self, path: PathBuf) -> (PathBuf, u64) {
        self.begin_load_internal(path, true)
    }

    fn begin_load_internal(&mut self, path: PathBuf, mark_read: bool) -> (PathBuf, u64) {
        if mark_read {
            self.mark_report_read(&path);
        }
        self.selected_path = Some(path.clone());
        self.load_generation = self.load_generation.wrapping_add(1);
        self.viewer = ReportViewerState::Loading { path: path.clone() };
        (path, self.load_generation)
    }

    fn clear_selection_to_empty(&mut self) {
        self.selected_path = None;
        self.load_generation = self.load_generation.wrapping_add(1);
        self.viewer = ReportViewerState::Empty;
    }

    /// Selects the newest unread `NEW` report currently in the catalog (or newest report overall
    /// when `fallback_to_newest` is true), marks it read, and begins loading it.
    pub fn select_newest_session_report(
        &mut self,
        fallback_to_newest: bool,
    ) -> Option<(PathBuf, u64)> {
        let target = self
            .catalog
            .newest_unread()
            .or_else(|| fallback_to_newest.then(|| self.catalog.newest()).flatten())
            .map(|entry| entry.path.clone())?;
        self.pending_select_newest_new = false;
        Some(self.select_and_begin_load(target))
    }

    /// Applies an off-thread [`CatalogRefreshBatch`] through [`AutoscanReportCatalog`] and
    /// reconciles active selection / viewer reload.
    ///
    /// Returns `Some((path, load_generation))` when a report load should be dispatched.
    pub fn apply_discovered_batch(
        &mut self,
        batch: CatalogRefreshBatch,
        is_results_active: bool,
    ) -> Option<(PathBuf, u64)> {
        let RefreshOutcome::Applied(summary) = self
            .catalog
            .apply_refresh(batch, self.selected_path.as_deref())
        else {
            return None;
        };

        if self.pending_select_newest_new && is_results_active {
            self.pending_select_newest_new = false;
            if let Some(target) = self
                .catalog
                .newest_unread()
                .or_else(|| self.catalog.newest())
                .map(|entry| entry.path.clone())
            {
                return Some(self.begin_load_internal(target, true));
            }
        }

        match summary.selected {
            SelectedReportStatus::Overwritten => {
                let current_path = self
                    .selected_report()
                    .map(|entry| entry.path.clone())
                    .or_else(|| self.selected_path.clone())?;
                // Only mark read when actively viewing Results; background reloads preserve `NEW`.
                Some(self.begin_load_internal(current_path, is_results_active))
            }
            SelectedReportStatus::Unchanged => {
                let current_path = self
                    .selected_report()
                    .map(|entry| entry.path.clone())
                    .or_else(|| self.selected_path.clone())?;
                if is_results_active {
                    self.mark_report_read(&current_path);
                }
                if matches!(self.viewer, ReportViewerState::Empty) {
                    Some(self.begin_load_internal(current_path, is_results_active))
                } else {
                    None
                }
            }
            SelectedReportStatus::Disappeared => {
                if let Some(first) = self.catalog.newest().map(|entry| entry.path.clone()) {
                    if is_results_active {
                        return Some(self.begin_load_internal(first, true));
                    }
                    self.clear_selection_to_empty();
                    return None;
                }
                self.clear_selection_to_empty();
                None
            }
            SelectedReportStatus::NoneSelected => {
                if is_results_active
                    && let Some(first) = self.catalog.newest().map(|entry| entry.path.clone())
                {
                    return Some(self.begin_load_internal(first, true));
                }
                None
            }
        }
    }

    /// Finishes an async report load if `generation` still matches `load_generation`.
    ///
    /// - Reports `<= 256 KB` are parsed in one synchronous `~32 KB` blank-line chunked loop and
    ///   return `None`.
    /// - Reports `> 256 KB` parse the first `~128 KB` slice immediately and return
    ///   `Some(generation)` so the caller schedules the next chunk tick.
    /// - Stale completions (`generation != load_generation`) are discarded and return `None`.
    pub fn apply_report_loaded(
        &mut self,
        generation: u64,
        path: PathBuf,
        result: Result<String, String>,
    ) -> Option<u64> {
        if generation != self.load_generation {
            return None;
        }

        match result {
            Ok(normalized_markdown) => {
                let mut content = markdown::Content::new();
                let total_len = normalized_markdown.len();
                let parsed_offset = if total_len <= LARGE_REPORT_THRESHOLD_BYTES {
                    push_markdown_budget(&mut content, &normalized_markdown, 0, total_len)
                } else {
                    push_markdown_budget(
                        &mut content,
                        &normalized_markdown,
                        0,
                        LARGE_FRAME_BUDGET_BYTES,
                    )
                };
                let is_rendering = parsed_offset < total_len;
                self.viewer = ReportViewerState::Ready(Box::new(LoadedReportView {
                    path,
                    raw_markdown: normalized_markdown,
                    content,
                    parsed_offset,
                    is_rendering,
                }));

                is_rendering.then_some(generation)
            }
            Err(message) => {
                self.viewer = ReportViewerState::Error { path, message };
                None
            }
        }
    }

    /// Advances incremental parsing of a `> 256 KB` report by one `~128 KB` frame budget.
    ///
    /// Immediately aborts (returning `None`) if `generation != load_generation`.
    pub fn advance_markdown_chunk(&mut self, generation: u64) -> Option<u64> {
        if generation != self.load_generation {
            return None;
        }

        let ReportViewerState::Ready(view) = &mut self.viewer else {
            return None;
        };
        if !view.is_rendering {
            return None;
        }

        let next_offset = push_markdown_budget(
            &mut view.content,
            &view.raw_markdown,
            view.parsed_offset,
            LARGE_FRAME_BUDGET_BYTES,
        );
        view.parsed_offset = next_offset;
        view.is_rendering = view.parsed_offset < view.raw_markdown.len();

        view.is_rendering.then_some(generation)
    }

    /// Removes a deleted report from the catalog and selects the adjacent report (same index, or
    /// previous index when deleting the last item, or `None` for empty state).
    ///
    /// Returns `Some((adjacent_path, load_generation))` when an adjacent report should be loaded.
    pub fn handle_report_deleted(&mut self, deleted_path: &Path) -> Option<(PathBuf, u64)> {
        let was_selected = self
            .selected_path
            .as_deref()
            .zip(self.catalog.entry(deleted_path))
            .is_some_and(|(sel, deleted)| {
                self.catalog
                    .entry(sel)
                    .is_some_and(|selected_entry| selected_entry.path == deleted.path)
            })
            || self
                .selected_path
                .as_deref()
                .is_some_and(|sel| sel == deleted_path);

        let removed = self.catalog.remove_deleted(deleted_path);
        if !was_selected {
            return None;
        }

        match removed.adjacent {
            Some(adjacent_path) => Some(self.select_and_begin_load(adjacent_path)),
            None => {
                self.clear_selection_to_empty();
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
