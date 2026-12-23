//! Unit tests for the Crash Log Scan Run module's own types.
//!
//! The run *behaviour* is exercised from `scan_run/contract_tests.rs`, which
//! drives whole runs through the public contract. What belongs here is what only
//! this module can assert about the types it declares - starting with the
//! Vocabulary naming contract for `CrashLogScanRunStatus`, whose tokens are the
//! exact bytes three binding surfaces already publish.

use super::*;
use classic_vocabulary::{Vocabulary, assert_vocabulary_conformance};

#[test]
fn crash_log_scan_run_status_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<CrashLogScanRunStatus>();
}

#[test]
fn every_crash_log_scan_run_status_variant_is_listed_for_iteration() {
    // Nothing at runtime can observe whether `VARIANTS` is complete - no Rust
    // construct reports how many variants an enum has - so adding a status must
    // land a contributor on a line that says so. This count is also the arity
    // every binding's exhaustive projection test iterates, and the arity of the
    // parallel status enums the bridge and the Qt GUI still maintain by hand.
    assert_eq!(CrashLogScanRunStatus::VARIANTS.len(), 6);
}

#[test]
fn crash_log_scan_run_status_tokens_are_the_frozen_published_spelling() {
    // One of the few places in the workspace where these literals are legitimate:
    // this is the definition of the frozen identifiers, not a restatement of
    // them. They are byte-identical to what the inherent `as_str` this trait
    // method replaced already published, so a change to any arm below is a
    // breaking change to every binding consumer and must fail loudly right now.
    assert_eq!(CrashLogScanRunStatus::Completed.as_str(), "completed");
    assert_eq!(
        CrashLogScanRunStatus::NoCrashLogsFound.as_str(),
        "no_crash_logs_found"
    );
    assert_eq!(CrashLogScanRunStatus::SetupFailed.as_str(), "setup_failed");
    assert_eq!(
        CrashLogScanRunStatus::LocalIgnoreRecoveryRequired.as_str(),
        "local_ignore_recovery_required"
    );
    assert_eq!(
        CrashLogScanRunStatus::CancelledBeforeDiscovery.as_str(),
        "cancelled_before_discovery"
    );
    assert_eq!(CrashLogScanRunStatus::Cancelled.as_str(), "cancelled");
}

#[test]
fn every_crash_log_scan_run_status_label_stays_distinct_from_its_token() {
    // The per-variant shape of `every_infrastructure_stage_renders_its_display
    // _label` in the TUI, exhaustive over `VARIANTS` rather than over a literal
    // table, so a status added later is covered from the day it lands.
    //
    // The negative half carries the weight, and `Completed` is why it needs a
    // per-variant shape rather than a blanket one. Its two forms are the same
    // word, legitimately - `completed` is already the right prose - so a test
    // asserting every label differs from every token would be wrong here, and a
    // test asserting none does would be vacuous. Pinning which variants are
    // which is what makes a later collapse of the two forms fail.
    for status in CrashLogScanRunStatus::VARIANTS.iter().copied() {
        let token = Vocabulary::as_str(status);
        let label = status.label();
        match status {
            CrashLogScanRunStatus::Completed => assert_eq!(
                label, token,
                "`completed` is already the right prose for this status"
            ),
            other => assert_ne!(
                label, token,
                "the Display Label for {other:?} is still its Vocabulary Token"
            ),
        }
        assert!(
            !label.contains('_'),
            "Display Label `{label}` looks like a Vocabulary Token"
        );
    }
}

#[test]
fn the_run_status_labels_are_the_glossary_wording() {
    // The wording decision this module is the arbiter of, pinned exactly because
    // it is a settled decision rather than free prose. Every label below is the
    // prose `GLOSSARY.md` already uses to define this concept, so this adoption
    // records a decision the glossary had made rather than making a new one.
    //
    // Two of them could not have been derived from their tokens. `no Crash Logs
    // found` capitalizes a glossary domain term, and `cancelled after discovery`
    // says something its token `cancelled` does not - without the qualifier it is
    // indistinguishable from `cancelled before discovery`, and telling those two
    // apart is the whole reason both variants exist.
    assert_eq!(CrashLogScanRunStatus::Completed.label(), "completed");
    assert_eq!(
        CrashLogScanRunStatus::NoCrashLogsFound.label(),
        "no Crash Logs found"
    );
    assert_eq!(CrashLogScanRunStatus::SetupFailed.label(), "setup failed");
    assert_eq!(
        CrashLogScanRunStatus::LocalIgnoreRecoveryRequired.label(),
        "Local Ignore recovery required"
    );
    assert_eq!(
        CrashLogScanRunStatus::CancelledBeforeDiscovery.label(),
        "cancelled before discovery"
    );
    assert_eq!(
        CrashLogScanRunStatus::Cancelled.label(),
        "cancelled after discovery"
    );
}

#[test]
fn setup_result_fields_use_the_typed_scangame_vocabulary_enums() {
    let setup = CrashLogScanSetupResult {
        status: GameSetupIntakeStatus::ActionRequired,
        checks: vec![crate::GameSetupCheck {
            kind: GameSetupCheckKind::ExecutableVersion,
            state: GameSetupCheckState::Failed,
            message: "Version mismatch".to_string(),
            details: vec!["detail".to_string()],
        }],
        path_updates: vec![crate::GameSetupPathUpdate {
            kind: GameSetupPathUpdateKind::GameRoot,
            path: PathBuf::from("detected-game"),
        }],
        configuration_issues: vec![classic_scangame_core::ConfigIssue {
            file_path: PathBuf::from("Fallout4Custom.ini"),
            section: "Display".to_string(),
            setting: "iPresentInterval".to_string(),
            current_value: "1".to_string(),
            recommended_value: "0".to_string(),
            description: "Disable VSync".to_string(),
            severity: IssueSeverity::Error,
        }],
        actions: vec![GameSetupRequiredAction::ChooseGameVersion],
        fatal_errors: Vec::new(),
        message: Some("Game setup requires additional input".to_string()),
        rendered_report: String::new(),
    };

    let unified_check: &crate::scan_run::GameSetupCheck = &setup.checks[0];
    let scangame_check: &classic_scangame_core::GameSetupCheck = unified_check;
    let unified_update: &crate::scan_run::GameSetupPathUpdate = &setup.path_updates[0];
    let scangame_update: &classic_scangame_core::GameSetupPathUpdate = unified_update;
    let unified_issue: &crate::ConfigIssue = &setup.configuration_issues[0];
    let scangame_issue: &classic_scangame_core::ConfigIssue = unified_issue;

    assert_eq!(setup.status.as_str(), "action_required");
    assert_eq!(scangame_check.kind.as_str(), "executable_version");
    assert_eq!(scangame_check.state.as_str(), "failed");
    assert_eq!(scangame_update.kind.as_str(), "game_root");
    assert_eq!(
        scangame_issue.file_path,
        PathBuf::from("Fallout4Custom.ini")
    );
    assert_eq!(scangame_issue.section, "Display");
    assert_eq!(scangame_issue.severity.as_str(), "error");
    assert_eq!(setup.actions[0].as_str(), "choose_game_version");
}

#[test]
fn the_two_cancellation_labels_stay_tellable_apart() {
    // The one relationship between two labels that matters to a person reading
    // them. Both statuses mean a cancelled run, and a frontend shows one line, so
    // a label that did not distinguish before-discovery from after-discovery
    // would leave the user unable to tell whether anything was scanned. Asserted
    // rather than reviewed because the shorter of the two is one word away from
    // collapsing back onto its token.
    assert_ne!(
        CrashLogScanRunStatus::Cancelled.label(),
        CrashLogScanRunStatus::CancelledBeforeDiscovery.label()
    );
}

#[test]
fn scan_progress_phase_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<ScanProgressPhase>();
}

#[test]
fn every_scan_progress_phase_variant_is_listed_for_iteration() {
    // Nothing at runtime can observe whether `VARIANTS` is complete, so adding a
    // phase must land a contributor on a line that says so. This count is also
    // the arity every binding's exhaustive projection test iterates.
    assert_eq!(ScanProgressPhase::VARIANTS.len(), 4);
}

#[test]
fn scan_progress_phase_tokens_are_the_frozen_published_spelling() {
    // This enum never had a token method, so these are not a respelling of one -
    // they are the exact strings the Python and Node surfaces (since retired)
    // published from two separate hand-written tables, adopted here so those
    // tables could be deleted without moving a byte on either surface. A change
    // to any arm below is a breaking change to every binding consumer.
    assert_eq!(ScanProgressPhase::Setup.as_str(), "setup");
    assert_eq!(ScanProgressPhase::Parse.as_str(), "parse");
    assert_eq!(ScanProgressPhase::Analyze.as_str(), "analyze");
    assert_eq!(ScanProgressPhase::Finalize.as_str(), "finalize");
}

#[test]
fn every_scan_progress_phase_label_stays_distinct_from_its_token() {
    // The per-variant shape of `every_infrastructure_stage_renders_its_display
    // _label` in the TUI, exhaustive over `VARIANTS` rather than over a literal
    // table, so a phase added later is covered from the day it lands.
    //
    // Every variant's two forms differ here, and they have to: the token names
    // the phase as a noun for a machine, the label describes work in flight for
    // a person. A label that had collapsed back onto its token would mean a
    // progress line reading `parse crash.log`, which is the identifier-in-prose
    // leak this contract exists to prevent.
    for phase in ScanProgressPhase::VARIANTS.iter().copied() {
        let token = Vocabulary::as_str(phase);
        let label = phase.label();
        assert_ne!(
            label, token,
            "the Display Label for {phase:?} is still its Vocabulary Token"
        );
        assert!(
            !label.contains('_'),
            "Display Label `{label}` looks like a Vocabulary Token"
        );
    }
}

#[test]
fn the_scan_progress_phase_labels_are_the_participle_form() {
    // The wording decision this module is the arbiter of, pinned exactly because
    // it is a settled decision rather than free prose. This is the widest of the
    // four divergences the adoption closes: the TUI renders these four as
    // participles and the Qt GUI renders `setup`, `parse`, `analysis`,
    // `finalization`. The participle wins because it is the only form that reads
    // grammatically in the progress sentence both frontends build around it.
    assert_eq!(ScanProgressPhase::Setup.label(), "preparing");
    assert_eq!(ScanProgressPhase::Parse.label(), "parsing");
    assert_eq!(ScanProgressPhase::Analyze.label(), "analyzing");
    assert_eq!(ScanProgressPhase::Finalize.label(), "finalizing");
}
