//! Private canonical Autoscan Report assembly and persistence helpers.
//!
//! Semantic analyzers do not depend on this presentation layer. The complete
//! Crash Log Scan Run is the only public operation that reaches this module.

use crate::autoscan_report_contribution_collector::AutoscanReportContributions;
use crate::crash_suspect_analyzer::{CrashSuspectAnalysisResult, CrashSuspectFinding};
use crate::crashgen_settings_analyzer::{
    CrashgenExpectationOutcome, CrashgenSettingsAnalysisResult, DisabledSettingNotice,
};
use crate::error::{Result, ScanLogError};
use crate::formid_finding_analyzer::FormIDFindingAnalysisResult;
use crate::mod_guidance_analyzer::{
    ImportantModGuidance, ModGuidanceAnalysisResult, ModGuidanceMatchState, ModSolutionGuidance,
};
use crate::named_record_finding_analyzer::NamedRecordFindingAnalysisResult;
use crate::plugin_evidence_analyzer::PluginEvidenceAnalysisResult;
use crate::scan_run::CrashLogScanSetupResult;
use classic_config_core::{AutoscanReportPlacement, OutcomeKind, RuleSeverity};
use classic_file_io_core::write_text_file;
use classic_version_registry_core::CrashgenVersionStatus;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Initial capacity for the single Autoscan Report output buffer.
const INITIAL_REPORT_CAPACITY: usize = 4096;

/// Build the Autoscan Report path for a Crash Log path.
pub(crate) fn autoscan_report_path(log_path: &Path) -> PathBuf {
    let stem = log_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("unknown");
    log_path.with_file_name(format!("{stem}-AUTOSCAN.md"))
}

/// Write an Autoscan Report using the shared stateless text writer.
pub(crate) async fn write_autoscan_report(log_path: &Path, content: &str) -> Result<PathBuf> {
    let autoscan_path = autoscan_report_path(log_path);
    write_text_file(&autoscan_path, content)
        .await
        .map_err(|error| {
            ScanLogError::ReportError(format!(
                "Failed to write report {}: {}",
                autoscan_path.display(),
                error
            ))
        })?;
    Ok(autoscan_path)
}

/// Returns the legacy Crash Suspect source-group order owned by report assembly.
fn crash_suspect_kind_rank(finding: &CrashSuspectFinding) -> u8 {
    match finding {
        CrashSuspectFinding::MainErrorRule { .. } => 0,
        CrashSuspectFinding::StackRule { .. } => 1,
        CrashSuspectFinding::DllInvolvement => 2,
    }
}

/// Returns authored rule ordering facts when the finding came from a rule.
fn crash_suspect_rule_order(finding: &CrashSuspectFinding) -> Option<(i32, &str)> {
    match finding {
        CrashSuspectFinding::MainErrorRule { name, severity, .. }
        | CrashSuspectFinding::StackRule { name, severity, .. } => Some((*severity, name)),
        CrashSuspectFinding::DllInvolvement => None,
    }
}

/// Parses regular and light-plugin identifiers into the canonical report sort key.
fn parse_plugin_id_for_sort(plugin_id: &str) -> (bool, u32) {
    let id = plugin_id.to_uppercase();
    if id.starts_with("FE") && id.len() > 2 {
        (true, u32::from_str_radix(&id[2..], 16).unwrap_or(0))
    } else {
        (false, u32::from_str_radix(&id, 16).unwrap_or(0))
    }
}

/// Writes the `CLASSIC <version>` product label directly into the output buffer.
///
/// The bare SemVer version string from YAML (e.g., `"v8.0.0"`) gets the `CLASSIC `
/// prefix here, while an already-prefixed value is not duplicated.
fn write_classic_name(out: &mut String, classic_version: &str) {
    let trimmed = classic_version.trim();
    let version = trimmed
        .strip_prefix("CLASSIC")
        .map_or(trimmed, str::trim_start);

    out.push_str("CLASSIC");
    if !version.is_empty() {
        out.push(' ');
        out.push_str(version);
    }
}

/// Appends the legacy found-entry presentation for one semantic guidance item.
fn append_mod_found_entry(out: &mut String, plugin_ids: &[String], title: &str, body: &str) {
    out.push_str("**[!] FOUND : ");
    for (index, plugin_id) in plugin_ids.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "[{plugin_id}]");
    }
    let _ = write!(out, " {}**\n\n", title.trim());
    for line in body.lines() {
        if line.trim().is_empty() {
            out.push_str("  \n");
        } else {
            out.push_str(line);
            out.push_str("  \n");
        }
    }
}

/// Appends each line of authored `text` with a Markdown hard break (two trailing spaces).
///
/// Surrounding blank lines are dropped, and each line's own leading and trailing
/// whitespace is replaced. That way authored indentation cannot open a code block
/// and authored trailing spaces cannot stack onto the hard break. An interior blank
/// line still ends the paragraph, as the author wrote it.
fn push_hard_break_lines(out: &mut String, text: &str) {
    for line in text.trim().lines() {
        let line = line.trim();
        if line.is_empty() {
            out.push('\n');
        } else {
            out.push_str(line);
            out.push_str("  \n");
        }
    }
}

/// Appends authored `text` as a single Markdown bullet list item (`- ...`).
///
/// Surrounding blank lines are dropped and each line's own leading and trailing
/// whitespace is trimmed so authored indentation cannot open a code block and
/// authored trailing spaces cannot stack onto hard breaks. Continuation lines
/// within the same item are indented by two spaces to align under `- `, and
/// non-empty lines followed immediately by another non-empty line receive a
/// two-space hard break.
fn push_markdown_bullet_item(out: &mut String, text: &str) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    let mut lines = trimmed.lines().map(str::trim).peekable();
    let mut is_first = true;
    while let Some(line) = lines.next() {
        if line.is_empty() {
            out.push('\n');
            is_first = false;
            continue;
        }

        let prefix = if is_first { "- " } else { "  " };
        is_first = false;
        let next_is_non_empty = lines.peek().is_some_and(|next| !next.is_empty());
        let suffix = if next_is_non_empty { "  \n" } else { "\n" };
        out.push_str(prefix);
        out.push_str(line);
        out.push_str(suffix);
    }
}

/// Per-log facts that affect Autoscan Report rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AutoscanReportFacts {
    pub classic_version: String,
    pub crashlog_filename: String,
    pub main_error: String,
    pub crashgen_name: String,
    pub crashgen_version: String,
    pub crashgen_status: Option<CrashgenVersionStatus>,
    pub fake_bot_compatible_mode: bool,
    pub fcx_setup: Option<Arc<CrashLogScanSetupResult>>,
    /// Authored YAML notice for a load order past the plugin limit, present only when
    /// this log hit the limit.
    pub plugin_limit_notice: Option<String>,
}

/// Deep module for canonical Autoscan Report assembly.
pub(crate) struct AutoscanReportAssembler;

impl Default for AutoscanReportAssembler {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoscanReportAssembler {
    pub(crate) fn new() -> Self {
        Self
    }

    /// Renders one typed aggregate directly into one buffer in the canonical
    /// Autoscan Report section order.
    ///
    /// Optional results preserve the collector's performed-versus-not-run distinction;
    /// the assembler alone decides whether completed-empty results produce report text.
    pub(crate) fn assemble(
        &self,
        facts: &AutoscanReportFacts,
        contributions: AutoscanReportContributions,
    ) -> String {
        let mut out = String::with_capacity(INITIAL_REPORT_CAPACITY);

        Self::write_header(&mut out, facts);
        Self::write_error_section(&mut out, facts, contributions.crashgen_settings.as_ref());
        Self::write_crash_suspect_section(&mut out, contributions.crash_suspects.as_ref());

        if let Some(setup) = facts.fcx_setup.as_deref() {
            Self::write_fcx_setup_section(&mut out, setup);
        }

        if let Some(settings) = contributions.crashgen_settings.as_ref() {
            Self::write_settings_section(&mut out, settings, &facts.crashgen_name);
        }

        if let Some(mod_guidance) = contributions.mod_guidance.as_ref() {
            Self::write_mod_guidance_sections(&mut out, mod_guidance);
        }

        Self::write_plugin_section(
            &mut out,
            facts.plugin_limit_notice.as_deref(),
            contributions.plugin_evidence.as_ref(),
            &facts.crashgen_name,
        );

        if let Some(formid_findings) = contributions.formid_findings.as_ref() {
            Self::write_formid_findings_section(&mut out, formid_findings, &facts.crashgen_name);
        }

        if let Some(named_record_findings) = contributions.named_record_findings.as_ref() {
            Self::write_named_record_findings_section(
                &mut out,
                named_record_findings,
                &facts.crashgen_name,
            );
        }

        Self::write_footer(&mut out, &facts.classic_version);
        out
    }

    fn write_header(out: &mut String, facts: &AutoscanReportFacts) {
        let _ = writeln!(out, "# {}", facts.crashlog_filename);
        out.push_str("**AUTOSCAN REPORT GENERATED BY ");
        write_classic_name(out, &facts.classic_version);
        out.push_str(
            "**\n\n\
             > **FOR BEST VIEWING EXPERIENCE OPEN THIS FILE IN NOTEPAD++ OR SIMILAR**\n\n\
             > **PLEASE READ EVERYTHING CAREFULLY AND BEWARE OF FALSE POSITIVES**\n\n\
             ---\n\n",
        );
    }

    fn write_error_section(
        out: &mut String,
        facts: &AutoscanReportFacts,
        crashgen_settings: Option<&CrashgenSettingsAnalysisResult>,
    ) {
        out.push_str("### Error Information\n\n");
        let _ = write!(
            out,
            "**Main Error:** {}\n\n**Detected {} Version:** {}\n\n",
            facts.main_error, facts.crashgen_name, facts.crashgen_version
        );

        if facts.fake_bot_compatible_mode {
            out.push_str(
                "**# ⚠️ NOTICE : This report was generated in Bot Compatible Mode. Version and Settings checks are disabled. #**\n\n",
            );
        } else {
            match facts.crashgen_status {
                Some(CrashgenVersionStatus::Valid) => {
                    let _ = write!(
                        out,
                        "✅ *You have a valid version of {}!*\n\n",
                        facts.crashgen_name
                    );
                }
                Some(CrashgenVersionStatus::Outdated) => {
                    let _ = write!(
                        out,
                        "***❌ WARNING: YOUR {} IS OUTDATED! PLEASE UPDATE TO A VALID VERSION!***\n\n",
                        facts.crashgen_name
                    );
                }
                Some(CrashgenVersionStatus::NoSupportedVersion) => {
                    out.push_str(
                        "⚠️ *No supported crash log generator for this game version yet.*\n\n",
                    );
                }
                None => {
                    let _ = write!(
                        out,
                        "⚠️ *Unable to verify {} version.*\n\n",
                        facts.crashgen_name
                    );
                }
            }
        }

        if let Some(settings) = crashgen_settings {
            for outcome in settings
                .expectation_outcomes
                .iter()
                .filter(|outcome| outcome.placement == AutoscanReportPlacement::ErrorInformation)
            {
                write_error_information_outcome(out, outcome);
            }
        }

        out.push_str("---\n\n");
    }

    /// Renders semantic Crash Suspect Findings at the sole presentation boundary.
    fn write_crash_suspect_section(out: &mut String, result: Option<&CrashSuspectAnalysisResult>) {
        out.push_str("### Checking for Known Crash Messages, Errors and Suspects\n\n");

        let mut findings = result
            .into_iter()
            .flat_map(|result| result.findings.iter())
            .collect::<Vec<_>>();

        // The analyzer preserves semantic rule order; canonical report grouping and sorting live here.
        findings.sort_by(|left, right| {
            crash_suspect_kind_rank(left)
                .cmp(&crash_suspect_kind_rank(right))
                .then_with(|| {
                    match (
                        crash_suspect_rule_order(left),
                        crash_suspect_rule_order(right),
                    ) {
                        (Some((left_severity, left_name)), Some((right_severity, right_name))) => {
                            right_severity
                                .cmp(&left_severity)
                                .then_with(|| left_name.cmp(right_name))
                        }
                        _ => std::cmp::Ordering::Equal,
                    }
                })
        });

        let found_suspect = !findings.is_empty();
        for finding in findings {
            match finding {
                CrashSuspectFinding::MainErrorRule { name, severity, .. }
                | CrashSuspectFinding::StackRule { name, severity, .. } => {
                    let _ = write!(
                        out,
                        "- **Checking for {name:.<50} SUSPECT FOUND! > Severity : {severity}** \n\n-----\n"
                    );
                }
                CrashSuspectFinding::DllInvolvement => {
                    out.push_str(
                        "* NOTICE : MAIN ERROR REPORTS THAT A DLL FILE WAS INVOLVED IN THIS CRASH! * \n\
                         If that dll file belongs to a mod, that mod is a prime suspect for the crash. \n\n\
                         -----\n",
                    );
                }
            }
        }

        if found_suspect {
            out.push_str(
                "* **ONE OR MORE SUSPECTS DETECTED! CHECK LOG ABOVE FOR MORE INFORMATION!** *\n\n\
                 ---\n\n",
            );
        } else {
            out.push_str("* **NO SUSPECTS DETECTED** *\n\n---\n\n");
        }
    }

    /// Renders the immutable setup snapshot owned by the current scan run.
    fn write_fcx_setup_section(out: &mut String, setup: &CrashLogScanSetupResult) {
        out.push_str(
            "* NOTICE: FCX LOCAL FILE CHECKS ARE ENABLED FOR THIS SCAN * \n\n\
             [ Use FCX only with crash logs from your own installation. ] \n\n",
        );

        if !setup.rendered_report.trim().is_empty() {
            out.push_str("\n--- FCX SETUP VALIDATION ---\n\n");
            out.push_str(&setup.rendered_report);
            if !setup.rendered_report.ends_with('\n') {
                out.push('\n');
            }
        }

        if !setup.configuration_issues.is_empty() {
            out.push_str("\n--- DETECTED CONFIGURATION ISSUES ---\n\n");
            for issue in &setup.configuration_issues {
                Self::write_configuration_issue(out, issue);
            }
        }
    }

    /// Renders one semantic FCX configuration issue inside private report assembly.
    fn write_configuration_issue(out: &mut String, issue: &crate::ConfigIssue) {
        let icon = match issue.severity {
            classic_scangame_core::IssueSeverity::Error => "❌",
            classic_scangame_core::IssueSeverity::Warning => "⚠️",
            classic_scangame_core::IssueSeverity::Info => "ℹ️",
        };

        let _ = write!(
            out,
            "{icon} DETECTED ISSUE: {}\n   File: {}\n   Section: ",
            issue.description,
            issue.file_path.display()
        );
        if issue.section.trim().is_empty() {
            out.push_str("N/A");
        } else {
            let _ = write!(out, "[{}]", issue.section);
        }
        let _ = write!(
            out,
            "\n   Setting: {}\n   Current Value: {}\n   Recommended Value: {}\n\n",
            issue.setting, issue.current_value, issue.recommended_value
        );
    }

    /// Renders settings-placement expectations before universal disabled-setting notices.
    fn write_settings_section(
        out: &mut String,
        result: &CrashgenSettingsAnalysisResult,
        crashgen_name: &str,
    ) {
        let has_settings_outcomes = result
            .expectation_outcomes
            .iter()
            .any(|outcome| outcome.placement == AutoscanReportPlacement::Settings);
        if !has_settings_outcomes && result.disabled_setting_notices.is_empty() {
            return;
        }

        out.push_str("### Checking for Settings-related Issues\n\n");
        for outcome in result
            .expectation_outcomes
            .iter()
            .filter(|outcome| outcome.placement == AutoscanReportPlacement::Settings)
        {
            write_settings_outcome(out, outcome);
        }
        for notice in &result.disabled_setting_notices {
            write_disabled_setting_notice(out, notice, crashgen_name);
        }
    }

    /// Renders all non-empty Mod Guidance groups in canonical Autoscan Report order.
    fn write_mod_guidance_sections(out: &mut String, result: &ModGuidanceAnalysisResult) {
        if !result.conflicts.is_empty() {
            out.push_str("### Checking For Mods That May Conflict With Each Other\n\n");
            Self::write_mod_conflicts(out, result);
        }
        if !result.frequent_crashes.is_empty() {
            out.push_str("### Checking For Mods That Can Cause Frequent Crashes\n\n");
            Self::write_mod_solutions(out, &result.frequent_crashes);
        }
        if !result.solutions.is_empty() {
            out.push_str("### Checking For Mods That HAVE SOLUTIONS\n\n");
            Self::write_mod_solutions(out, &result.solutions);
        }
        if !result.important_mods.is_empty() {
            out.push_str("### Checking for Important Mods\n\n");
            Self::write_important_mods(out, &result.important_mods);
        }
    }

    /// Renders matched conflict guidance without leaking formatting into the analyzer.
    ///
    /// Each conflict renders as a bold header followed by a bullet list of its
    /// description, optional fix, and optional link. Using explicit Markdown list
    /// items gives natural visual hierarchy in raw text and guarantees each field
    /// stays on its own line in Discord and other CommonMark renderers without
    /// relying on bare single newlines or 4-space indentation.
    fn write_mod_conflicts(out: &mut String, result: &ModGuidanceAnalysisResult) {
        out.push_str("> **[!] CAUTION : Conflicting mods detected**\n\n");
        for conflict in &result.conflicts {
            let _ = write!(
                out,
                "**{} ❌ CONFLICTS WITH : {}**\n\n",
                conflict.name_a.trim(),
                conflict.name_b.trim()
            );
            push_markdown_bullet_item(out, &conflict.description);
            if let Some(fix) = &conflict.fix {
                push_markdown_bullet_item(out, fix);
            }
            if let Some(link) = &conflict.link {
                let link = link.trim();
                if !link.is_empty() {
                    let _ = writeln!(out, "- Link: {link}");
                }
            }
            // The blank line closes the bullet list and keeps `-----` from becoming
            // a setext heading underline in CommonMark viewers.
            out.push_str("\n-----\n\n");
        }
    }

    /// Sorts matched semantic entries by load order and renders their report bodies.
    fn write_mod_solutions(out: &mut String, entries: &[ModSolutionGuidance]) {
        let mut ordered = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let mut plugin_ids = entry.matched_plugin_ids.clone();
                plugin_ids.sort_by_key(|plugin_id| parse_plugin_id_for_sort(plugin_id));
                (index, entry, plugin_ids)
            })
            .collect::<Vec<_>>();
        ordered.sort_by(|(left_index, _, left_ids), (right_index, _, right_ids)| {
            let left_key = left_ids
                .first()
                .map(|id| parse_plugin_id_for_sort(id))
                .unwrap_or((false, 0));
            let right_key = right_ids
                .first()
                .map(|id| parse_plugin_id_for_sort(id))
                .unwrap_or((false, 0));
            left_key
                .cmp(&right_key)
                .then_with(|| left_index.cmp(right_index))
        });

        for (_, entry, plugin_ids) in ordered {
            append_mod_found_entry(out, &plugin_ids, &entry.name, &entry.description);
        }
    }

    /// Renders important-mod states while keeping icons and fallback prose private.
    fn write_important_mods(out: &mut String, entries: &[ImportantModGuidance]) {
        for entry in entries {
            match entry.state {
                ModGuidanceMatchState::Matched => {
                    let _ = write!(out, "✔️ {} is installed!\n\n", entry.name);
                }
                ModGuidanceMatchState::GpuMismatch => {
                    if let Some(warning) = &entry.gpu_mismatch_warning {
                        out.push_str("❓ ");
                        for (index, part) in warning.trim_end().split('\n').enumerate() {
                            if index > 0 {
                                out.push_str("\n\n");
                            }
                            out.push_str(part);
                        }
                        out.push_str("\n\n");
                    } else {
                        let gpu = entry.gpu.as_deref().unwrap_or("UNKNOWN").to_uppercase();
                        let _ = write!(
                            out,
                            "❓ {} is installed, BUT IT SEEMS YOU DON'T HAVE AN {} GPU?\n\n\
                             IF THIS IS CORRECT, COMPLETELY UNINSTALL THIS MOD TO AVOID ANY PROBLEMS!\n\n",
                            entry.name, gpu
                        );
                    }
                }
                ModGuidanceMatchState::Missing => {
                    let mut description_lines = entry.description.trim_end().lines();
                    let first_line = description_lines.next().map_or("", str::trim);
                    let _ = writeln!(out, "❌ {} is not installed! {}  ", entry.name, first_line);
                    for line in description_lines {
                        let line = line.trim();
                        if !line.is_empty() {
                            let _ = writeln!(out, "{line}  ");
                        }
                    }
                    out.push('\n');
                }
            }
        }
    }

    /// Renders the plugin-limit notice and Plugin Evidence under one section header.
    ///
    /// The plugin-limit notice leads the plugin section: a load order past the limit
    /// explains plugin-related errors better than any one plugin suspect can.
    fn write_plugin_section(
        out: &mut String,
        plugin_limit_notice: Option<&str>,
        plugin_evidence: Option<&PluginEvidenceAnalysisResult>,
        crashgen_name: &str,
    ) {
        let notice = plugin_limit_notice
            .map(str::trim)
            .filter(|notice| !notice.is_empty());
        if notice.is_none() && plugin_evidence.is_none() {
            return;
        }

        out.push_str("### Checking for Plugin-related Errors\n\n");

        if let Some(notice) = notice {
            push_hard_break_lines(out, notice);
            out.push('\n');
        }

        if let Some(result) = plugin_evidence {
            Self::write_plugin_evidence(out, result, crashgen_name);
        }
    }

    /// Owns canonical sorting and prose for typed Plugin Evidence.
    fn write_plugin_evidence(
        out: &mut String,
        result: &PluginEvidenceAnalysisResult,
        crashgen_name: &str,
    ) {
        if result.evidence.is_empty() {
            out.push_str("* COULDN'T FIND ANY PLUGIN SUSPECTS *\n\n");
            return;
        }

        let mut evidence = result.evidence.iter().collect::<Vec<_>>();
        evidence.sort_by(|left, right| {
            right
                .occurrences
                .cmp(&left.occurrences)
                .then_with(|| left.plugin.cmp(&right.plugin))
        });

        out.push_str("The following PLUGINS were found in the CRASH STACK:\n");
        for entry in evidence {
            let _ = writeln!(out, "- {} | {}", entry.plugin, entry.occurrences);
        }
        let _ = write!(
            out,
            "\n[Last number counts how many times each Plugin Suspect shows up in the crash log.]\n\
             These Plugins were caught by {crashgen_name} and some of them might be responsible for this crash.\n\
             You can try disabling these plugins and check if the game still crashes, though this method can be unreliable.\n\n"
        );
    }

    /// Owns canonical FormID sorting, resolved-value formatting, and report prose.
    ///
    /// Preserves completed-empty FormID analysis as no section.
    fn write_formid_findings_section(
        out: &mut String,
        result: &FormIDFindingAnalysisResult,
        crashgen_name: &str,
    ) {
        if result.findings.is_empty() {
            return;
        }

        out.push_str("### Checking FormIDs\n\n");

        let mut findings = result.findings.iter().collect::<Vec<_>>();
        findings.sort_by(|left, right| left.identifier.cmp(&right.identifier));
        for finding in findings {
            let plugin = finding.plugin.as_deref().unwrap_or("Unknown Plugin");
            match finding.value.as_deref() {
                Some(value) => {
                    let _ = writeln!(
                        out,
                        "- {plugin} | {} | {value} | {}",
                        finding.identifier, finding.occurrences
                    );
                }
                None => {
                    let _ = writeln!(
                        out,
                        "- {plugin} | {} | {}",
                        finding.identifier, finding.occurrences
                    );
                }
            }
        }
        let _ = write!(
            out,
            "\n[Last number counts how many times each Form ID shows up in the crash log.]\n\
             These Form IDs were caught by {crashgen_name} and some of them might be related to this crash.\n\
             You can try searching any listed Form IDs in xEdit and see if they lead to relevant records.\n\n"
        );
    }

    /// Owns canonical sorting, occurrence formatting, and prose for Named Record Findings.
    fn write_named_record_findings_section(
        out: &mut String,
        result: &NamedRecordFindingAnalysisResult,
        crashgen_name: &str,
    ) {
        out.push_str("### Checking for Named Records\n\n");

        if result.findings.is_empty() {
            out.push_str("* COULDN'T FIND ANY NAMED RECORDS *\n\n");
            return;
        }

        let mut findings = result.findings.iter().collect::<Vec<_>>();
        findings.sort_by(|left, right| left.record.cmp(&right.record));
        for finding in findings {
            let _ = writeln!(out, "- {} | {}", finding.record, finding.occurrences);
        }
        let _ = write!(
            out,
            "\n[Last number counts how many times each Named Record shows up in the crash log.]\n\
             These records were caught by {crashgen_name} and some of them might be related to this crash.\n\
             Named records should give extra info on involved game objects, record types or mod files.\n\n"
        );
    }

    fn write_footer(out: &mut String, classic_version: &str) {
        out.push_str("---\n\n### End of Report\n\nGenerated by ");
        write_classic_name(out, classic_version);
        out.push_str(
            "\n\n\
             ---\n\n\
             Author/Made By: Poet (guidance.of.grace) | https://discord.gg/DfFYJtt8p4\n\n\
             CONTRIBUTORS | evildarkarchon | kittivelae | AtomicFallout757 | wxMichael\n\n\
             FO4 CLASSIC | https://www.nexusmods.com/fallout4/mods/56255\n",
        );
    }
}

/// Renders one universal disabled-setting notice with presentation supplied by report assembly.
fn write_disabled_setting_notice(
    out: &mut String,
    notice: &DisabledSettingNotice,
    crashgen_name: &str,
) {
    let _ = write!(
        out,
        "* NOTICE : {} is disabled in your {} settings, is this intentional? * \n\n-----\n",
        notice.setting_name, crashgen_name
    );
}

/// Renders one semantic expectation under settings-related guidance.
fn write_settings_outcome(out: &mut String, outcome: &CrashgenExpectationOutcome) {
    match outcome.kind {
        OutcomeKind::Issue => {
            let _ = writeln!(out, "# ❌ CAUTION : {} # ", outcome.message);
            if let Some(fix) = outcome.fix.as_deref() {
                let _ = write!(out, " FIX: {fix}\n\n-----\n");
            } else {
                out.push_str("\n-----\n");
            }
        }
        OutcomeKind::Notice => {
            let _ = writeln!(
                out,
                "# {} NOTICE : {} # ",
                notice_icon(outcome.severity),
                outcome.message
            );
            if let Some(fix) = outcome.fix.as_deref() {
                let _ = write!(out, " {fix}\n\n-----\n");
            } else {
                out.push_str("\n-----\n");
            }
        }
        OutcomeKind::Success => {
            let _ = write!(out, "✔️ {}\n\n-----\n", outcome.message);
        }
    }
}

/// Renders one semantic expectation promoted into Error Information.
fn write_error_information_outcome(out: &mut String, outcome: &CrashgenExpectationOutcome) {
    match outcome.kind {
        OutcomeKind::Issue => {
            let _ = write!(out, "**# ❌ CAUTION : {} #**\n\n", outcome.message);
            if let Some(fix) = outcome.fix.as_deref() {
                let _ = write!(out, "FIX: {fix}\n\n");
            }
        }
        OutcomeKind::Notice => {
            let _ = write!(
                out,
                "**# {} NOTICE : {} #**\n\n",
                notice_icon(outcome.severity),
                outcome.message
            );
            if let Some(fix) = outcome.fix.as_deref() {
                let _ = write!(out, "{fix}\n\n");
            }
        }
        OutcomeKind::Success => {
            let _ = write!(out, "**✔️ {}**\n\n", outcome.message);
        }
    }
}

fn notice_icon(severity: RuleSeverity) -> &'static str {
    match severity {
        RuleSeverity::Error => "❌",
        RuleSeverity::Warning => "⚠️",
        RuleSeverity::Info => "[!]",
    }
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
