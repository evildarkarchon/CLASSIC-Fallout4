//! Semantic Named Record Finding analysis.

use std::collections::HashSet;
use std::sync::Arc;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder};
use indexmap::IndexMap;

use crate::analyzer::{AnalyzerError, AnalyzerErrorCode, AnalyzerKind, AnalyzerResult};

/// Borrowed Crash Log facts read by one Named Record Finding analysis call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NamedRecordFindingAnalysisInput<'a> {
    /// Crash Log lines in their caller-provided casing.
    pub crash_lines: &'a [String],
}

/// One distinct named record observed in Crash Log evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedRecordFinding {
    /// Extracted record text in its source casing.
    pub record: String,
    /// Number of times the exact extracted record occurred.
    pub occurrences: u32,
}

/// Completed Named Record Finding analysis, including explicit empty success.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamedRecordFindingAnalysisResult {
    /// Distinct typed findings in first-observed order.
    pub findings: Vec<NamedRecordFinding>,
}

#[derive(Debug)]
struct CompiledConfiguration {
    target_matcher: Option<AhoCorasick>,
    ignore_matcher: Option<AhoCorasick>,
}

/// Immutable analyzer for authored named records observed in Crash Log evidence.
#[derive(Clone, Debug)]
pub struct NamedRecordFindingAnalyzer {
    configuration: Arc<CompiledConfiguration>,
}

impl NamedRecordFindingAnalyzer {
    /// Validates owned record configuration and compiles reusable matcher state.
    pub fn new(target_records: Vec<String>, ignored_records: Vec<String>) -> AnalyzerResult<Self> {
        let target_records = normalize_patterns(target_records, "target record")?;
        let ignored_records = normalize_patterns(ignored_records, "ignored record")?;
        Ok(Self {
            configuration: Arc::new(CompiledConfiguration {
                target_matcher: compile_matcher(target_records, "target record")?,
                ignore_matcher: compile_matcher(ignored_records, "ignored record")?,
            }),
        })
    }

    /// Analyzes borrowed Crash Log lines without producing report text.
    pub fn analyze(
        &self,
        input: NamedRecordFindingAnalysisInput<'_>,
    ) -> AnalyzerResult<NamedRecordFindingAnalysisResult> {
        let Some(target_matcher) = &self.configuration.target_matcher else {
            return Ok(NamedRecordFindingAnalysisResult::default());
        };
        let mut findings = IndexMap::<String, u32>::new();
        for line in input.crash_lines {
            let lowercase_line = (!line.is_ascii()).then(|| line.to_lowercase());
            let searchable_line = lowercase_line.as_deref().unwrap_or(line.as_str());
            if !target_matcher.is_match(searchable_line)
                || self
                    .configuration
                    .ignore_matcher
                    .as_ref()
                    .is_some_and(|matcher| matcher.is_match(searchable_line))
            {
                continue;
            }
            let Some(record) = extract_record_line(line) else {
                continue;
            };
            if let Some(occurrences) = findings.get_mut(record) {
                *occurrences = occurrences.checked_add(1).ok_or_else(|| {
                    analysis_failure("Named Record Finding occurrence count exceeded u32")
                })?;
            } else {
                findings.insert(record.to_string(), 1);
            }
        }

        Ok(NamedRecordFindingAnalysisResult {
            findings: findings
                .into_iter()
                .map(|(record, occurrences)| NamedRecordFinding {
                    record,
                    occurrences,
                })
                .collect(),
        })
    }
}

/// Extracts the record text from one Crash Log line.
///
/// Stack-dump lines containing `[RSP+` drop the 30-byte register/pointer prefix
/// before trimming, while other lines are trimmed directly. Empty extracted text
/// returns `None`.
fn extract_record_line(line: &str) -> Option<&str> {
    const RSP_MARKER: &str = "[RSP+";
    const RSP_OFFSET: usize = 30;
    let extracted = if line.contains(RSP_MARKER) {
        if line.len() > RSP_OFFSET {
            line.get(RSP_OFFSET..)?.trim()
        } else {
            return None;
        }
    } else {
        line.trim()
    };
    (!extracted.is_empty()).then_some(extracted)
}

/// Normalizes and validates caller-authored matcher patterns.
fn normalize_patterns(patterns: Vec<String>, label: &str) -> AnalyzerResult<Vec<String>> {
    let mut seen = HashSet::new();
    patterns
        .into_iter()
        .map(|pattern| {
            let pattern = pattern.trim();
            if pattern.is_empty() {
                return Err(invalid_configuration(format!(
                    "Named Record Finding {label} must not be empty"
                )));
            }
            Ok(pattern.to_lowercase())
        })
        .filter_map(|pattern| match pattern {
            Ok(pattern) if seen.insert(pattern.clone()) => Some(Ok(pattern)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
        .collect()
}

/// Compiles one immutable multi-pattern matcher during analyzer construction.
fn compile_matcher(patterns: Vec<String>, label: &str) -> AnalyzerResult<Option<AhoCorasick>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    AhoCorasickBuilder::new()
        .ascii_case_insensitive(true)
        .build(patterns)
        .map(Some)
        .map_err(|error| {
            invalid_configuration(format!(
                "Named Record Finding {label} matcher could not be compiled: {error}"
            ))
        })
}

/// Creates the shared typed error for invalid Named Record Finding configuration.
fn invalid_configuration(message: String) -> AnalyzerError {
    AnalyzerError::new(
        AnalyzerKind::NamedRecordFinding,
        AnalyzerErrorCode::InvalidConfiguration,
        message,
    )
}

/// Creates the shared typed error for a Named Record Finding analysis failure.
fn analysis_failure(message: impl Into<String>) -> AnalyzerError {
    // The shared contract currently uses InvalidConfiguration for matcher/count failures.
    AnalyzerError::new(
        AnalyzerKind::NamedRecordFinding,
        AnalyzerErrorCode::InvalidConfiguration,
        message,
    )
}

#[rustfmt::skip]
#[cfg(test)] #[path = "named_record_finding_analyzer_tests.rs"] mod tests;
