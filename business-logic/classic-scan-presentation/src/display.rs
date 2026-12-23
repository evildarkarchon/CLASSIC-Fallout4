//! The typed display shape every Crash Log Scan Run renderer produces.
//!
//! A rendered surface is a flat, ordered sequence of [`DisplayLine`]s. It is deliberately
//! not a tree: grouping, sections, and collapsibility are Display Layout and belong to the
//! frontend, which composes them from lines.

use std::borrow::Cow;
use std::path::PathBuf;

/// How a display line should read in severity terms.
///
/// Adapters map this onto their own styling. Core never names a colour, a text attribute,
/// or a widget — only how gravely the line should read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisplaySeverity {
    /// Neutral fact about the run.
    Info,
    /// Worth noticing, but nothing failed.
    Notice,
    /// Something is wrong or incomplete and may need attention.
    Warning,
    /// Something failed.
    Failure,
    /// Something completed as intended.
    Success,
}

/// One typed piece of a display line.
///
/// [`Text`](Self::Text) and [`Label`](Self::Label) carry fixed prose that core owns. Every
/// other variant carries a value core refuses to splice into a sentence, so an adapter can
/// render a path as a clickable link or emphasise a number without re-deriving the wording
/// around it.
///
/// The taxonomy is fixed at six kinds for its first version. Each addition touches the C++
/// bridge DTO and every frontend renderer, so growth must be a deliberate decision rather
/// than incidental.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DisplaySegment {
    /// Fixed core-owned prose. Never contains a placeholder.
    Text(&'static str),
    /// A Display Label obtained from `Vocabulary::label()`.
    Label(&'static str),
    /// A count and the noun it counts. `noun` is already resolved to its singular or
    /// plural form by core, so no adapter re-decides pluralization.
    Count {
        /// The counted quantity.
        value: u64,
        /// The noun, already in the form that agrees with `value`.
        noun: &'static str,
    },
    /// A filesystem path, whole and untruncated. Truncation is Display Layout.
    Path(PathBuf),
    /// The name of a domain entity that is not a filesystem path.
    ///
    /// Launch diagnostics emit one per game they name. The variant was declared before any
    /// render path used it because the taxonomy is fixed for this version and a later
    /// addition is a deliberate, baseline-touching decision.
    Name(String),
    /// A value core wants set apart from the prose around it: a free-text diagnostic, an
    /// ordinal position, a content hash.
    Emphasis(String),
}

/// One line of Display Content: a severity and an ordered list of typed segments.
///
/// An adapter concatenates `segments` in order and never reorders within a line. It may
/// reorder, group, or omit whole lines.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisplayLine {
    /// How gravely this line should read.
    pub severity: DisplaySeverity,
    /// The line's content, in reading order.
    pub segments: Vec<DisplaySegment>,
}

impl DisplayLine {
    /// Builds a line from a severity and its segments.
    pub(crate) const fn new(severity: DisplaySeverity, segments: Vec<DisplaySegment>) -> Self {
        Self { severity, segments }
    }

    /// Projects this line into full plain text in segment order.
    ///
    /// Renders `Count` segments as `"{value} {noun}"`, keeps `Path` segments whole and
    /// untruncated, preserves exact casing, and skips empty segment payloads so no leading,
    /// trailing, or doubled spaces are emitted.
    #[must_use]
    pub fn plain_text(&self) -> String {
        format_segments_plain(&self.segments)
    }

    /// Projects this line into compact single-row status text.
    ///
    /// Shortens `Path` segments to their non-empty `file_name()` (falling back to
    /// `path.display()` when `file_name()` is absent or empty), skips empty segment payloads,
    /// and sentence-cases the leading character.
    #[must_use]
    pub fn status_text(&self) -> String {
        sentence_case(&join_segments(&self.segments, true))
    }
}

/// Concatenates a bare slice of [`DisplaySegment`]s in order into full plain text.
///
/// Renders `Text`, `Label`, `Name`, and `Emphasis` verbatim, `Count` as `"{value} {noun}"`,
/// and `Path` untruncated via `path.display()`. Empty rendered payloads are skipped so segments
/// never introduce leading, trailing, or doubled spaces.
#[must_use]
pub fn format_segments_plain(segments: &[DisplaySegment]) -> String {
    join_segments(segments, false)
}

/// Projects a sequence of [`DisplayLine`]s into newline-separated full plain text.
///
/// Each line is rendered via [`DisplayLine::plain_text`], preserving core's line order,
/// untruncated paths, and exact casing.
#[must_use]
pub fn format_lines_plain(lines: &[DisplayLine]) -> String {
    lines
        .iter()
        .map(DisplayLine::plain_text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Projects a rendered event's [`DisplayLine`]s onto one compact single-row status string.
///
/// Each non-empty line is rendered with filename-shortened paths (falling back to
/// `path.display()` when `file_name()` is absent or empty) and empty segment payloads skipped,
/// joined with `" - "`, and sentence-cased on the leading character.
#[must_use]
pub fn format_event_status(lines: &[DisplayLine]) -> String {
    let mut joined = String::new();
    for line in lines {
        let rendered = join_segments(&line.segments, true);
        if rendered.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push_str(" - ");
        }
        joined.push_str(&rendered);
    }
    sentence_case(&joined)
}

/// Extracts the leading compact single-row headline from a rendered result or failure.
///
/// Projects the first line via [`DisplayLine::status_text`], returning an empty string when
/// `lines` is empty.
#[must_use]
pub fn format_headline(lines: &[DisplayLine]) -> String {
    lines
        .first()
        .map(DisplayLine::status_text)
        .unwrap_or_default()
}

/// Renders one segment's payload, optionally shortening `Path` segments to their filename.
fn render_segment(segment: &DisplaySegment, shorten_paths: bool) -> Cow<'_, str> {
    match segment {
        DisplaySegment::Text(text) | DisplaySegment::Label(text) => Cow::Borrowed(text),
        DisplaySegment::Count { value, noun } => Cow::Owned(format!("{value} {noun}")),
        DisplaySegment::Path(path) => {
            if shorten_paths {
                let compact = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| path.display().to_string());
                Cow::Owned(compact)
            } else {
                Cow::Owned(path.display().to_string())
            }
        }
        DisplaySegment::Name(name) | DisplaySegment::Emphasis(name) => Cow::Borrowed(name.as_str()),
    }
}

/// Concatenates rendered segment payloads with single spaces, skipping empty payloads.
fn join_segments(segments: &[DisplaySegment], shorten_paths: bool) -> String {
    let mut out = String::new();
    for segment in segments {
        let rendered = render_segment(segment, shorten_paths);
        if rendered.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&rendered);
    }
    out
}

/// Upper-cases the first Unicode scalar value of `input`, leaving the rest unchanged.
fn sentence_case(input: &str) -> String {
    let mut chars = input.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(input.len());
    out.extend(first.to_uppercase());
    out.push_str(chars.as_str());
    out
}

/// A noun in both grammatical numbers, so a count can never disagree with the word beside it.
///
/// This exists so agreement is structural rather than remembered. A renderer cannot name a
/// noun without also naming its counterpart, and it cannot choose between the two — only
/// [`for_value`](Self::for_value) does, from the value itself. That is what removes the
/// duplicated `plural(count, "log", "logs")` helper each frontend wrote for itself, along
/// with every future chance for one of them to pass the arguments the wrong way round.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CountedNoun {
    singular: &'static str,
    plural: &'static str,
}

impl CountedNoun {
    /// Declares a noun's singular and plural forms.
    const fn new(singular: &'static str, plural: &'static str) -> Self {
        Self { singular, plural }
    }

    /// Returns the form that agrees with `value`.
    pub(crate) const fn for_value(self, value: u64) -> &'static str {
        if value == 1 {
            self.singular
        } else {
            self.plural
        }
    }
}

/// Crash Logs, counted as the generic unit of scanning work.
pub(crate) const LOG: CountedNoun = CountedNoun::new("log", "logs");
/// Crash Logs, counted where the line does not already establish what is being counted.
pub(crate) const CRASH_LOG: CountedNoun = CountedNoun::new("crash log", "crash logs");
/// Discovered Crash Logs retained across a Local Ignore recovery pause.
pub(crate) const DISCOVERED_CRASH_LOG: CountedNoun =
    CountedNoun::new("discovered crash log", "discovered crash logs");
/// Explicit user-selected inputs that discovery refused.
pub(crate) const TARGETED_INPUT: CountedNoun =
    CountedNoun::new("targeted input", "targeted inputs");
/// Directories discovery searched.
pub(crate) const SEARCHED_LOCATION: CountedNoun = CountedNoun::new("location", "locations");
/// Crash Logs Rust admits concurrently.
pub(crate) const CONCURRENT_SCAN: CountedNoun =
    CountedNoun::new("concurrent scan", "concurrent scans");
/// Bytes of YAML Data content.
pub(crate) const BYTE: CountedNoun = CountedNoun::new("byte", "bytes");

/// Builds a count segment with the noun form that agrees with `value`.
pub(crate) const fn count(value: u64, noun: CountedNoun) -> DisplaySegment {
    DisplaySegment::Count {
        value,
        noun: noun.for_value(value),
    }
}

/// Builds a count segment from a `usize` quantity carried by the scan-run contract.
pub(crate) const fn count_usize(value: usize, noun: CountedNoun) -> DisplaySegment {
    count(value as u64, noun)
}

#[cfg(test)]
#[path = "display_tests.rs"]
mod tests;
