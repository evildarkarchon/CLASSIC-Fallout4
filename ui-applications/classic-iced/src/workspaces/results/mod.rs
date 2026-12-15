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

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use classic_scanlog_core::report_discovery::DiscoveredReport;
use classic_user_settings_core::UserSettings;
use iced::Subscription;
use iced::widget::markdown;

use crate::shell::desktop::validate_https_url;
use crate::shell::modals::{ActiveModal, DecisionKind};
use crate::shell::signal::ShellSignal;
use crate::shell::state::{format_system_time_utc, is_iced_state_persist_eligible};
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

/// Normalizes a filesystem path into a stable deduplication/lookup key.
///
/// Canonicalizes existing paths (or existing parent directories for just-deleted files) so
/// pre-delete and post-delete keys match reliably, strips Windows `\\?\` verbatim prefixes,
/// and compares ASCII case-insensitively on Windows.
#[must_use]
pub fn normalized_path_key(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| {
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
            && let Ok(canon_parent) = parent.canonicalize()
        {
            return canon_parent.join(name);
        }
        path.to_path_buf()
    });

    let raw = resolved.to_string_lossy();
    #[cfg(windows)]
    {
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        stripped.replace('/', r"\").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw.into_owned()
    }
}

/// Formats a byte count into a concise human-readable file size (`B`, `KB`, `MB`).
#[must_use]
pub fn format_file_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MIB {
        format!("{:.1} KB", bytes as f64 / KIB)
    } else {
        format!("{:.2} MB", bytes as f64 / MIB)
    }
}

/// Formats the timestamp shown for a [`DiscoveredReport`] in the left list and right header.
///
/// Prefers the structured filename timestamp when present, falling back to a formatted UTC
/// timestamp derived from `report.modified` (or `"Unknown date"` if neither is available).
#[must_use]
pub fn format_report_timestamp(report: &DiscoveredReport) -> String {
    if let Some(ts) = report.timestamp {
        return ts.to_string();
    }
    if let Some(modified) = report.modified {
        return format_system_time_utc(modified);
    }
    "Unknown date".to_string()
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

/// File signature cached for the currently loaded report so unchanged reloads do not flicker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportFileSignature {
    pub size_bytes: u64,
    pub modified: Option<SystemTime>,
}

impl From<&DiscoveredReport> for ReportFileSignature {
    fn from(report: &DiscoveredReport) -> Self {
        Self {
            size_bytes: report.size_bytes,
            modified: report.modified,
        }
    }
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
    Discovered {
        generation: u64,
        scanned_dirs: Vec<PathBuf>,
        reports: Vec<DiscoveredReport>,
    },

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
    DiscoverReports { generation: u64, dirs: Vec<PathBuf> },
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
    pub reports: Vec<DiscoveredReport>,
    pub search_query: String,
    pub selected_path: Option<PathBuf>,
    pub viewer: ReportViewerState,
    pub load_generation: u64,
    pub discovery_generation: u64,
    pub zoom_percent: u16,
    pub persisted_zoom_percent: u16,
    pub list_width_percent: u8,
    pub persisted_list_width_percent: u8,
    pub notice_generation: u64,
    pub notice: Option<ResultsNotice>,

    // Per-directory baseline & `NEW` badge tracking.
    seeded_directories: HashSet<String>,
    seen_reports: HashSet<String>,
    unread_new_reports: HashSet<String>,
    extra_report_dirs: Vec<PathBuf>,
    pending_select_newest_new: bool,
    loaded_signatures: HashMap<String, ReportFileSignature>,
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
            reports: Vec::new(),
            search_query: String::new(),
            selected_path: None,
            viewer: ReportViewerState::Empty,
            load_generation: 0,
            discovery_generation: 0,
            zoom_percent: zoom,
            persisted_zoom_percent: zoom,
            list_width_percent: width,
            persisted_list_width_percent: width,
            notice_generation: 0,
            notice: None,
            seeded_directories: HashSet::new(),
            seen_reports: HashSet::new(),
            unread_new_reports: HashSet::new(),
            extra_report_dirs: Vec::new(),
            pending_select_newest_new: false,
            loaded_signatures: HashMap::new(),
        }
    }

    /// Returns the count of currently unread session-new Autoscan Reports (drives the left rail
    /// `Results` badge directly without a mirrored shell counter).
    #[must_use]
    pub fn unread_count(&self) -> usize {
        self.unread_new_reports.len()
    }

    /// Returns whether `path` currently carries the `NEW` badge.
    #[must_use]
    pub fn is_report_new(&self, path: &Path) -> bool {
        self.unread_new_reports.contains(&normalized_path_key(path))
    }

    /// Returns reports filtered case-insensitively by `search_query` while preserving newest-first
    /// order.
    #[must_use]
    pub fn filtered_reports(&self) -> Vec<&DiscoveredReport> {
        let needle = self.search_query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.reports.iter().collect();
        }
        self.reports
            .iter()
            .filter(|report| report.filename.to_ascii_lowercase().contains(&needle))
            .collect()
    }

    /// Returns the currently selected [`DiscoveredReport`] metadata, if present in `reports`.
    #[must_use]
    pub fn selected_report(&self) -> Option<&DiscoveredReport> {
        let selected_key = self.selected_path.as_deref().map(normalized_path_key)?;
        self.reports
            .iter()
            .find(|report| normalized_path_key(&report.path) == selected_key)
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
        &self.extra_report_dirs
    }

    /// Returns all directories currently scanned for Autoscan Reports.
    #[must_use]
    pub fn discovery_directories(
        &self,
        classic_root: &Path,
        settings: &UserSettings,
        custom_scan_folder: &str,
    ) -> Vec<PathBuf> {
        workflow::collect_report_directories(
            classic_root,
            settings,
            custom_scan_folder,
            &self.extra_report_dirs,
        )
    }

    /// Returns existing directories currently watched by the `Results` filesystem watcher.
    #[must_use]
    pub fn watched_directories(
        &self,
        classic_root: &Path,
        settings: &UserSettings,
        custom_scan_folder: &str,
    ) -> Vec<PathBuf> {
        workflow::collect_watchable_directories(
            classic_root,
            settings,
            custom_scan_folder,
            &self.extra_report_dirs,
        )
    }

    /// Builds the declarative `Results` directory watcher [`Subscription`] mapped to
    /// [`Message::DirectoryChanged`], paused whenever `paused` is `true`.
    pub fn watcher_subscription(watched_dirs: Vec<PathBuf>, paused: bool) -> Subscription<Message> {
        watcher::watch_directories_subscription(watched_dirs, paused)
            .map(|()| Message::DirectoryChanged)
    }

    /// Advances `discovery_generation` and builds an [`Effect::DiscoverReports`] for all active
    /// report directories (used on startup, refresh, and cross-workspace `DiscoverReports`
    /// signals).
    pub fn begin_discovery(
        &mut self,
        classic_root: &Path,
        settings: &UserSettings,
        custom_scan_folder: &str,
    ) -> Effect {
        let generation = self.next_discovery_generation();
        let dirs = self.discovery_directories(classic_root, settings, custom_scan_folder);
        Effect::DiscoverReports { generation, dirs }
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

    /// Marks `report_paths` produced during the current session (from a Crash Log Scan Run or
    /// Game Files scan) as `NEW` and records their parent directories for discovery/watching.
    pub fn record_session_generated_reports(&mut self, report_paths: &[PathBuf]) {
        for path in report_paths {
            let key = normalized_path_key(path);
            self.seen_reports.insert(key.clone());
            self.unread_new_reports.insert(key);
            if let Some(parent) = path.parent() {
                let parent_key = normalized_path_key(parent);
                if !self
                    .extra_report_dirs
                    .iter()
                    .any(|existing| normalized_path_key(existing) == parent_key)
                {
                    self.extra_report_dirs.push(parent.to_path_buf());
                }
            }
        }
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
            Message::Discovered {
                generation,
                scanned_dirs,
                reports,
            } => self
                .apply_discovered_reports(generation, &scanned_dirs, reports, ctx.is_results_active)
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
        self.unread_new_reports.remove(&normalized_path_key(path))
    }

    /// Advances `discovery_generation` and returns the new token.
    pub fn next_discovery_generation(&mut self) -> u64 {
        self.discovery_generation = self.discovery_generation.wrapping_add(1);
        self.discovery_generation
    }

    /// Returns whether every path in `paths` is already present in `self.reports`.
    #[must_use]
    pub fn contains_all_reports(&self, paths: &[PathBuf]) -> bool {
        !paths.is_empty()
            && paths.iter().all(|target| {
                let key = normalized_path_key(target);
                self.reports
                    .iter()
                    .any(|report| normalized_path_key(&report.path) == key)
            })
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

    fn cache_signature_and_load(
        &mut self,
        path: PathBuf,
        current_sigs: &HashMap<String, ReportFileSignature>,
        mark_read: bool,
    ) -> (PathBuf, u64) {
        let key = normalized_path_key(&path);
        if let Some(sig) = current_sigs.get(&key).copied() {
            self.loaded_signatures.insert(key, sig);
        }
        self.begin_load_internal(path, mark_read)
    }

    /// Selects the newest unread `NEW` report currently in `reports` (or newest report overall
    /// when `fallback_to_newest` is true), marks it read, and begins loading it.
    pub fn select_newest_session_report(
        &mut self,
        fallback_to_newest: bool,
    ) -> Option<(PathBuf, u64)> {
        let target = self
            .reports
            .iter()
            .find(|r| self.is_report_new(&r.path))
            .or_else(|| fallback_to_newest.then(|| self.reports.first()).flatten())
            .map(|r| r.path.clone())?;
        self.pending_select_newest_new = false;
        Some(self.select_and_begin_load(target))
    }

    /// Applies a completed report discovery batch, seeding baselines for any never-before-seen
    /// directories, marking newly appeared reports in already-seeded directories as `NEW`,
    /// pruning removed files, and reconciling active selection.
    ///
    /// Returns `Some((path, load_generation))` when a report load should be dispatched.
    pub fn apply_discovered_reports(
        &mut self,
        discovery_generation: u64,
        scanned_dirs: &[PathBuf],
        reports: Vec<DiscoveredReport>,
        is_results_active: bool,
    ) -> Option<(PathBuf, u64)> {
        if discovery_generation < self.discovery_generation {
            return None;
        }
        self.discovery_generation = discovery_generation;

        // Track which directories were already seeded before this pass.
        let mut newly_seeded_dirs = HashSet::new();
        for dir in scanned_dirs {
            let dir_key = normalized_path_key(dir);
            if !self.seeded_directories.contains(&dir_key) {
                newly_seeded_dirs.insert(dir_key);
            }
        }

        let mut current_keys = HashSet::with_capacity(reports.len());
        let mut current_sigs = HashMap::with_capacity(reports.len());

        for report in &reports {
            let key = normalized_path_key(&report.path);
            let parent_key = report.path.parent().map(normalized_path_key);
            let parent_already_seeded = parent_key
                .as_ref()
                .is_some_and(|pk| self.seeded_directories.contains(pk));

            if parent_already_seeded {
                if self.seen_reports.insert(key.clone()) {
                    // Newly appeared in an already-seeded directory -> mark NEW.
                    self.unread_new_reports.insert(key.clone());
                }
            } else {
                // First time seeing this directory: seed baseline without marking pre-existing
                // reports NEW (preserving any explicitly recorded session-generated NEW reports).
                self.seen_reports.insert(key.clone());
                if let Some(pk) = parent_key {
                    newly_seeded_dirs.insert(pk);
                }
            }

            current_sigs.insert(key.clone(), ReportFileSignature::from(report));
            current_keys.insert(key);
        }

        // Commit newly seeded directories.
        self.seeded_directories.extend(newly_seeded_dirs);

        // Prune files that no longer exist on disk so unread count stays accurate and re-created
        // files with the same name will count as NEW.
        self.unread_new_reports.retain(|k| current_keys.contains(k));
        self.seen_reports.retain(|k| current_keys.contains(k));
        self.loaded_signatures
            .retain(|k, _| current_keys.contains(k));

        self.reports = reports;

        // Reconcile selection.
        if self.pending_select_newest_new && is_results_active {
            if let Some(target) = self
                .reports
                .iter()
                .find(|r| self.is_report_new(&r.path))
                .or_else(|| self.reports.first())
                .map(|r| r.path.clone())
            {
                self.pending_select_newest_new = false;
                return Some(self.cache_signature_and_load(target, &current_sigs, true));
            }
            self.pending_select_newest_new = false;
        }

        if let Some(selected) = self.selected_path.clone() {
            let sel_key = normalized_path_key(&selected);
            if let Some(current_report) = self
                .reports
                .iter()
                .find(|r| normalized_path_key(&r.path) == sel_key)
            {
                let current_path = current_report.path.clone();
                let new_sig = ReportFileSignature::from(current_report);
                let prev_sig = self.loaded_signatures.get(&sel_key).copied();
                let needs_load = matches!(self.viewer, ReportViewerState::Empty)
                    || prev_sig.is_some_and(|old| old != new_sig);
                if is_results_active {
                    self.mark_report_read(&current_path);
                }
                if needs_load {
                    // Only mark as read when the user is actively viewing Results; background
                    // reloads of an overwritten report while off Results must preserve its NEW
                    // badge.
                    return Some(self.cache_signature_and_load(
                        current_path,
                        &current_sigs,
                        is_results_active,
                    ));
                }
                return None;
            }

            // Selected report disappeared on disk: fall back to newest remaining report or empty.
            if let Some(first) = self.reports.first().map(|r| r.path.clone()) {
                if is_results_active {
                    return Some(self.cache_signature_and_load(first, &current_sigs, true));
                }
                self.clear_selection_to_empty();
                return None;
            }

            self.clear_selection_to_empty();
            return None;
        }

        if is_results_active && let Some(first) = self.reports.first().map(|r| r.path.clone()) {
            return Some(self.cache_signature_and_load(first, &current_sigs, true));
        }

        None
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
                if let Some(report) = self
                    .reports
                    .iter()
                    .find(|r| normalized_path_key(&r.path) == normalized_path_key(&path))
                {
                    self.loaded_signatures.insert(
                        normalized_path_key(&path),
                        ReportFileSignature::from(report),
                    );
                }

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

    /// Removes a deleted report from state and selects the adjacent report (same index, or
    /// previous index when deleting the last item, or `None` for empty state).
    ///
    /// Returns `Some((adjacent_path, load_generation))` when an adjacent report should be loaded.
    pub fn handle_report_deleted(&mut self, deleted_path: &Path) -> Option<(PathBuf, u64)> {
        let deleted_key = normalized_path_key(deleted_path);
        self.unread_new_reports.remove(&deleted_key);
        self.seen_reports.remove(&deleted_key);
        self.loaded_signatures.remove(&deleted_key);

        let removed_index = self
            .reports
            .iter()
            .position(|r| normalized_path_key(&r.path) == deleted_key);

        if let Some(idx) = removed_index {
            self.reports.remove(idx);
        }

        let was_selected = self
            .selected_path
            .as_deref()
            .is_some_and(|p| normalized_path_key(p) == deleted_key);

        if !was_selected {
            return None;
        }

        if self.reports.is_empty() {
            self.clear_selection_to_empty();
            return None;
        }

        let adjacent_idx = removed_index
            .unwrap_or(0)
            .min(self.reports.len().saturating_sub(1));
        let adjacent_path = self.reports[adjacent_idx].path.clone();
        Some(self.select_and_begin_load(adjacent_path))
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
