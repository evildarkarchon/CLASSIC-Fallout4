#include <QSet>
#include <QTemporaryDir>
#include <QtTest/QtTest>

#include "core/rust_qt_bridge.h"
#include "workers/scanrunpresentation.h"

#include <array>
#include <cstddef>
#include <initializer_list>
#include <utility>

namespace {

// Compliance anchor: these presentation cases consume Rust-owned terminal facts
// without reconstructing discovery, scheduling, or outcome policy in Qt.

/// Creates a result-bearing execution envelope for one expected lifecycle status.
classic::scanner::ScanRunContractExecutionResult executionWithStatus(classic::scanner::ScanRunContractStatus status)
{
    classic::scanner::ScanRunContractExecutionResult execution{};
    execution.has_result = true;
    execution.result.status = status;
    return execution;
}

/// Creates one discovery-ordered terminal Crash Log outcome.
classic::scanner::ScanRunContractLogResult logResult(std::size_t discoveryIndex, const char* crashLog,
                                                     classic::scanner::ScanRunContractLogDisposition disposition)
{
    classic::scanner::ScanRunContractLogResult result{};
    result.discovery_index = discoveryIndex;
    result.crash_log = crashLog;
    result.disposition = disposition;
    return result;
}

// Renderer-conformance fixtures below deliberately use words no Crash Log Scan Run would ever
// produce. Wording is pinned once, in `classic-scan-presentation`, and per-frontend golden suites
// were rejected on #170 precisely because they would assert the same sentence four times and give
// one rewording four chances to disagree. What this frontend must prove is narrower: that it did
// not reword, reorder, or re-derive what it was handed.

/// Creates one flattened display segment, filling only the field its kind selects.
classic::scanner::ScanRunDisplaySegment segment(classic::scanner::ScanRunDisplaySegmentKind kind, const char* text,
                                                 const char* path = "", quint64 count = 0)
{
    classic::scanner::ScanRunDisplaySegment created{};
    created.kind = kind;
    created.text = text;
    created.path = path;
    created.count = count;
    return created;
}

/// Builds a fixture `plain_text` string matching Rust's full plain-text projection so synthetic
/// bridge DTOs in unit fixtures mirror the real bridge invariant (`plain_text` always populated).
std::string fixturePlainText(std::initializer_list<classic::scanner::ScanRunDisplaySegment> segments)
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    std::string out;
    for (const auto& created : segments) {
        std::string piece;
        switch (created.kind) {
        case Kind::Count:
            piece = std::to_string(created.count) + " " + std::string(created.text);
            break;
        case Kind::Path:
            piece = std::string(created.path);
            break;
        case Kind::Text:
        case Kind::Label:
        case Kind::Name:
        case Kind::Emphasis:
            piece = std::string(created.text);
            break;
        }
        if (piece.empty()) {
            continue;
        }
        if (!out.empty()) {
            out.push_back(' ');
        }
        out.append(piece);
    }
    return out;
}

/// Creates one Qt-owned display line from bridge segments, through the real projection.
///
/// Built through `presentScanRunDisplayLines` rather than by filling the Qt struct directly, so the
/// flattening the bridge applies is exercised by every case below rather than assumed.
classic::gui::ScanRunDisplayLinePresentation presentedLine(
    classic::scanner::ScanRunDisplaySeverity severity,
    std::initializer_list<classic::scanner::ScanRunDisplaySegment> segments,
    const char* plainText = nullptr)
{
    rust::Vec<classic::scanner::ScanRunDisplayLine> lines;
    classic::scanner::ScanRunDisplayLine line{};
    line.severity = severity;
    for (const auto& created : segments) {
        line.segments.push_back(created);
    }
    line.plain_text = plainText != nullptr ? std::string(plainText) : fixturePlainText(segments);
    lines.push_back(std::move(line));
    return classic::gui::presentScanRunDisplayLines(lines).first();
}

/// Appends one rendered line to an execution envelope's mirrored Display Content.
void appendDisplayLine(classic::scanner::ScanRunContractExecutionResult& execution,
                       classic::scanner::ScanRunDisplaySeverity severity,
                       std::initializer_list<classic::scanner::ScanRunDisplaySegment> segments,
                       const char* plainText = nullptr)
{
    classic::scanner::ScanRunDisplayLine line{};
    line.severity = severity;
    for (const auto& created : segments) {
        line.segments.push_back(created);
    }
    line.plain_text = plainText != nullptr ? std::string(plainText) : fixturePlainText(segments);
    execution.display_lines.push_back(std::move(line));
}

/// Appends one rendered line to an execution envelope's Installed YAML Data warning lines.
void appendInstalledYamlDataWarningLine(classic::scanner::ScanRunContractExecutionResult& execution,
                                        classic::scanner::ScanRunDisplaySeverity severity,
                                        std::initializer_list<classic::scanner::ScanRunDisplaySegment> segments)
{
    classic::scanner::ScanRunDisplayLine line{};
    line.severity = severity;
    for (const auto& created : segments) {
        line.segments.push_back(created);
    }
    line.plain_text = fixturePlainText(segments);
    execution.installed_yaml_data_warning_lines.push_back(std::move(line));
}

/// Appends one rendered line to an execution envelope's FCX Mode setup Display Content.
void appendSetupDisplayLine(classic::scanner::ScanRunContractExecutionResult& execution,
                            classic::scanner::ScanRunDisplaySeverity severity,
                            std::initializer_list<classic::scanner::ScanRunDisplaySegment> segments,
                            const char* plainText = nullptr)
{
    classic::scanner::ScanRunDisplayLine line{};
    line.severity = severity;
    for (const auto& created : segments) {
        line.segments.push_back(created);
    }
    line.plain_text = plainText != nullptr ? std::string(plainText) : fixturePlainText(segments);
    execution.setup_display_lines.push_back(std::move(line));
}

} // namespace

class ScanRunPresentationTests : public QObject {
    Q_OBJECT

private slots:
    void targeted_rejections_preserve_paired_paths_and_reasons();
    void observer_delivery_failure_renders_bridge_display_lines();
    void discovery_report_directories_are_deduplicated_case_insensitively();
    void terminal_logs_preserve_discovery_order_and_structured_dispositions();
    void expected_lifecycle_statuses_remain_distinct_from_infrastructure_errors();
    /// Verifies Local Ignore recovery remains expected result data with its own terminal kind.
    void local_ignore_recovery_required_remains_distinct();
    /// Verifies the run's Reset To Default availability survives the projection into Qt-owned data.
    void local_ignore_reset_availability_is_projected_data();
    /// Verifies the offer rule honours an explicit denial and treats an absent report as available.
    void local_ignore_reset_is_offered_unless_the_run_denied_it();
    /// Verifies a run with nothing to ask carries no prompt for a frontend to show.
    void a_finished_run_carries_no_question_to_ask();
    void setup_failure_appends_rich_setup_display_lines_with_clickable_paths();
    void non_setup_failure_statuses_log_setup_display_lines_without_cluttering_dialog_rich_text();
    void installed_yaml_data_presence_preserves_generated_ignore_metadata_and_diagnostics();
    /// Verifies successful reset metadata remains typed and Qt-owned for later interaction work.
    void reset_to_default_preserves_durable_metadata_and_diagnostic();
    /// Verifies degraded selection and durable recovery aggregate into one run-level warning.
    void fallback_and_recovery_diagnostics_become_one_run_level_warning();
    /// Verifies an expected first-run Ignore generation never escalates to a run-level warning.
    void expected_local_ignore_generation_produces_no_run_level_warning();
    /// Verifies a recovery the user already answered is not re-reported as a warning.
    void answered_recovery_does_not_restate_the_local_ignore_problem();
    /// Verifies continuation replay misuse retains its stable code and message.
    void consumed_resume_error_preserves_typed_context();
    /// Verifies reset failures retain path, publication stage, identities, and any verified backup.
    void reset_resume_error_preserves_operational_context();
    void infrastructure_error_preserves_typed_stage_message_and_path();
    void invalid_execution_envelope_is_presented_as_an_infrastructure_error();
    // Renderer conformance, added with #178 when the GUI stopped composing sentences about a run.
    //
    // These assert the four things an adapter can get wrong about Display Content it did not write:
    // that segments concatenate in Rust's order, that a count prints Rust's noun rather than one
    // re-derived here, that a path is typed as a path and so becomes actionable, and that severity
    // reaches this frontend's own styling. None of them restates a sentence, because
    // `classic-scan-presentation` pins every sentence once and per-frontend golden suites were
    // rejected on #170 for reintroducing the drift they were meant to catch.
    void display_line_segments_concatenate_in_the_order_rust_supplied();
    void a_count_prints_the_noun_rust_resolved_rather_than_re_deciding_it();
    void a_path_segment_renders_as_selectable_actionable_text();
    void every_severity_maps_to_this_frontends_own_styling();
    void rendered_lines_reach_the_terminal_presentation_in_rust_order();
    void present_display_lines_preserves_severity_and_typed_segments();
    void present_execution_consumes_pre_projected_plain_text_and_headline_directly();

    // There is no Display Label coverage block here any more, and that is deliberate. The last two
    // enums this frontend labelled itself — Local Ignore state and YAML Data provenance — served
    // only the progress-row YAML Data suffix, which was removed as debug detail. Every label now
    // reaches the user inside a `Label` segment on a line Rust wrote, so pinning one here would
    // assert the presentation crate's wording a second time — exactly the
    // four-copies-of-one-sentence problem #170 exists to remove.
};

void ScanRunPresentationTests::targeted_rejections_preserve_paired_paths_and_reasons()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    using Severity = classic::scanner::ScanRunDisplaySeverity;

    classic::scanner::ScanRunContractEvent event{};
    event.kind = classic::scanner::ScanRunContractEventKind::DiscoveryCompleted;
    QVERIFY(classic::gui::formatScanRunRejections(event).isEmpty());

    auto pushRejectionLine = [&event](Severity severity,
                                      std::initializer_list<classic::scanner::ScanRunDisplaySegment> segments) {
        classic::scanner::ScanRunDisplayLine line{};
        line.severity = severity;
        for (const auto& created : segments) {
            line.segments.push_back(created);
        }
        event.rejection_display_lines.push_back(std::move(line));
    };

    pushRejectionLine(Severity::Notice,
                      {segment(Kind::Text, "Rejected"), segment(Kind::Count, "targeted inputs", "", 2)});
    pushRejectionLine(Severity::Notice, {segment(Kind::Text, "Rejected:"),
                                         segment(Kind::Path, "", "C:/picked/missing.log"), segment(Kind::Text, "-"),
                                         segment(Kind::Emphasis, "path does not exist")});
    pushRejectionLine(Severity::Notice, {segment(Kind::Text, "Rejected:"),
                                         segment(Kind::Path, "", "C:/picked/readme.txt"), segment(Kind::Text, "-"),
                                         segment(Kind::Emphasis, "unsupported Crash Log filename")});

    const QString formatted = classic::gui::formatScanRunRejections(event);
    QVERIFY(formatted.contains(QStringLiteral("Rejected <b>2</b> targeted inputs")));
    QVERIFY(formatted.contains(QStringLiteral("href=\"file:///C:/picked/missing.log\"")));
    QVERIFY(formatted.contains(QStringLiteral(">C:/picked/missing.log</a>")));
    QVERIFY(formatted.contains(QStringLiteral("<i>path does not exist</i>")));
    QVERIFY(formatted.contains(QStringLiteral("href=\"file:///C:/picked/readme.txt\"")));
    QVERIFY(formatted.contains(QStringLiteral(">C:/picked/readme.txt</a>")));
    QVERIFY(formatted.contains(QStringLiteral("<i>unsupported Crash Log filename</i>")));
    QVERIFY(!formatted.contains(QStringLiteral("Ignored")));
}

void ScanRunPresentationTests::observer_delivery_failure_renders_bridge_display_lines()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    using Severity = classic::scanner::ScanRunDisplaySeverity;

    classic::scanner::ScanRunContractExecutionResult execution =
        executionWithStatus(classic::scanner::ScanRunContractStatus::Cancelled);
    QVERIFY(classic::gui::formatScanRunObserverDeliveryFailure(execution).isEmpty());

    execution.has_observer_delivery_failure = true;
    classic::scanner::ScanRunDisplayLine line{};
    line.severity = Severity::Warning;
    line.segments.push_back(segment(Kind::Text, "unreal delivery failure warning"));
    execution.observer_delivery_failure_display_lines.push_back(std::move(line));

    const QString formatted = classic::gui::formatScanRunObserverDeliveryFailure(execution);
    QVERIFY(formatted.contains(classic::gui::scanRunSeverityColor(Severity::Warning)));
    QVERIFY(formatted.contains(QStringLiteral("unreal delivery failure warning")));
}

void ScanRunPresentationTests::installed_yaml_data_presence_preserves_generated_ignore_metadata_and_diagnostics()
{
    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::Completed);
    execution.result.has_installed_yaml_data = true;
    auto& installed = execution.result.installed_yaml_data;
    installed.main.role = classic::scanner::ScanRunInstalledYamlDataRole::Main;
    installed.main.provenance = classic::scanner::ScanRunInstalledYamlDataProvenance::Bundled;
    installed.main.schema_version = "2.0";
    installed.main.sha256 = "main-hash";
    installed.main.byte_len = 64;
    installed.game_file.role = classic::scanner::ScanRunInstalledYamlDataRole::Game;
    installed.game_file.provenance = classic::scanner::ScanRunInstalledYamlDataProvenance::Updated;
    installed.game_file.schema_version = "1.0";
    installed.game_file.sha256 = "game-hash";
    installed.game_file.byte_len = 48;
    installed.local_ignore_state = classic::scanner::ScanRunLocalIgnoreYamlDataState::Generated;
    installed.local_ignore_identity.sha256 = "ignore-hash";
    installed.local_ignore_identity.byte_len = 32;
    classic::scanner::ScanRunInstalledYamlDataDiagnosticDto diagnostic{};
    diagnostic.kind = classic::scanner::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreGenerated;
    diagnostic.has_path = true;
    diagnostic.path = "C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml";
    diagnostic.message = "generated missing Local Ignore YAML Data";
    installed.diagnostics.push_back(std::move(diagnostic));

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QVERIFY(presentation.hasInstalledYamlData);
    QCOMPARE(presentation.installedYamlData.main.schemaVersion, QStringLiteral("2.0"));
    QCOMPARE(presentation.installedYamlData.main.sha256, QStringLiteral("main-hash"));
    QCOMPARE(presentation.installedYamlData.gameFile.provenance,
             classic::scanner::ScanRunInstalledYamlDataProvenance::Updated);
    QCOMPARE(presentation.installedYamlData.localIgnoreState,
             classic::scanner::ScanRunLocalIgnoreYamlDataState::Generated);
    QCOMPARE(presentation.installedYamlData.localIgnoreIdentity.byteLength, quint64{32});
    QCOMPARE(presentation.installedYamlData.diagnostics.size(), 1);
    QCOMPARE(presentation.installedYamlData.diagnostics[0].kind,
             classic::scanner::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreGenerated);
    QVERIFY(presentation.installedYamlData.diagnostics[0].hasPath);
    QVERIFY(presentation.installedYamlData.diagnostics[0].path.endsWith(QStringLiteral("CLASSIC Ignore.yaml")));
}

void ScanRunPresentationTests::reset_to_default_preserves_durable_metadata_and_diagnostic()
{
    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::Completed);
    execution.result.has_installed_yaml_data = true;
    auto& installed = execution.result.installed_yaml_data;
    installed.local_ignore_state = classic::scanner::ScanRunLocalIgnoreYamlDataState::ResetToDefault;
    installed.local_ignore_identity.sha256 = "replacement-hash";
    installed.local_ignore_identity.byte_len = 42;
    installed.has_local_ignore_reset = true;
    installed.local_ignore_reset.local_ignore_path = "C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml";
    installed.local_ignore_reset.backup_path = "C:/CLASSIC/CLASSIC Backup/CLASSIC Ignore.backup.yaml";
    installed.local_ignore_reset.malformed_identity.sha256 = "malformed-hash";
    installed.local_ignore_reset.malformed_identity.byte_len = 30;
    installed.local_ignore_reset.backup_identity = installed.local_ignore_reset.malformed_identity;
    installed.local_ignore_reset.replacement_identity = installed.local_ignore_identity;
    classic::scanner::ScanRunInstalledYamlDataDiagnosticDto diagnostic{};
    diagnostic.kind = classic::scanner::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreReset;
    diagnostic.has_path = true;
    diagnostic.path = installed.local_ignore_reset.local_ignore_path;
    diagnostic.message = "reset malformed Local Ignore from retained defaults";
    installed.diagnostics.push_back(std::move(diagnostic));

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QVERIFY(presentation.hasInstalledYamlData);
    QCOMPARE(presentation.installedYamlData.localIgnoreState,
             classic::scanner::ScanRunLocalIgnoreYamlDataState::ResetToDefault);
    QVERIFY(presentation.installedYamlData.hasLocalIgnoreReset);
    QCOMPARE(presentation.installedYamlData.localIgnoreReset.localIgnorePath,
             QStringLiteral("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"));
    QCOMPARE(presentation.installedYamlData.localIgnoreReset.backupPath,
             QStringLiteral("C:/CLASSIC/CLASSIC Backup/CLASSIC Ignore.backup.yaml"));
    QCOMPARE(presentation.installedYamlData.localIgnoreReset.malformedIdentity.sha256,
             QStringLiteral("malformed-hash"));
    QCOMPARE(presentation.installedYamlData.localIgnoreReset.backupIdentity.sha256,
             QStringLiteral("malformed-hash"));
    QCOMPARE(presentation.installedYamlData.localIgnoreReset.replacementIdentity.sha256,
             QStringLiteral("replacement-hash"));
    QCOMPARE(presentation.installedYamlData.diagnostics[0].kind,
             classic::scanner::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreReset);
}

void ScanRunPresentationTests::fallback_and_recovery_diagnostics_become_one_run_level_warning()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;

    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::Completed);
    execution.result.has_installed_yaml_data = true;
    execution.result.installed_yaml_data.local_ignore_state =
        classic::scanner::ScanRunLocalIgnoreYamlDataState::ResetToDefault;
    execution.result.installed_yaml_data.has_local_ignore_reset = true;
    execution.result.installed_yaml_data.local_ignore_reset.local_ignore_path =
        "C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml";
    execution.result.installed_yaml_data.local_ignore_reset.backup_path =
        "C:/CLASSIC/CLASSIC Backup/CLASSIC Ignore.yaml";

    // Unrelated discovery and per-log lines live on `display_lines`, never on the warning dialog.
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Info,
                      {segment(Kind::Text, "unreal discovery line"),
                       segment(Kind::Path, "", "C:/CLASSIC/Crash Logs/crash-unrelated.log")});
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Success,
                      {segment(Kind::Text, "unreal per-log outcome")});

    // Rust supplies only the pre-selected actionable warning lines; the GUI renders them directly
    // without filtering Emphasis payloads or inspecting unrelated run lines.
    appendInstalledYamlDataWarningLine(
        execution, classic::scanner::ScanRunDisplaySeverity::Warning,
        {segment(Kind::Label, "unreal diagnostic kind"), segment(Kind::Text, "-"),
         segment(Kind::Emphasis, "updated Main schema 9.0 is newer than this client supports")});
    appendInstalledYamlDataWarningLine(
        execution, classic::scanner::ScanRunDisplaySeverity::Info,
        {segment(Kind::Text, "unreal backup lead"),
         segment(Kind::Path, "", "C:/CLASSIC/CLASSIC Backup/CLASSIC Ignore.yaml")});
    appendInstalledYamlDataWarningLine(
        execution, classic::scanner::ScanRunDisplaySeverity::Info,
        {segment(Kind::Text, "unreal replacement lead"),
         segment(Kind::Path, "", "C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml")});

    auto presentation = classic::gui::presentScanRunExecution(execution);
    const QString warning = classic::gui::formatInstalledYamlDataWarning(presentation.installedYamlData);

    QVERIFY(!warning.isEmpty());
    // The section header is Display Layout and stays this frontend's.
    QVERIFY(warning.contains(QStringLiteral("CLASSIC could not use some of its installed YAML Data")));
    QVERIFY(warning.contains(QStringLiteral("updated Main schema 9.0 is newer than this client supports")));
    // Durable backup and replacement paths arrive as Path segments and render as clickable links.
    QVERIFY(warning.contains(QStringLiteral("href=\"file:///C:/CLASSIC/CLASSIC%20Backup/CLASSIC%20Ignore.yaml\"")));
    QVERIFY(warning.contains(QStringLiteral("href=\"file:///C:/CLASSIC/CLASSIC%20Data/CLASSIC%20Ignore.yaml\"")));
    // Unrelated discovery and per-log lines must never leak into the warning dialog.
    QVERIFY2(!warning.contains(QStringLiteral("unreal discovery line")),
             "unrelated discovery lines must not leak into the Installed YAML Data warning");
    QVERIFY2(!warning.contains(QStringLiteral("unreal per-log outcome")),
             "unrelated per-log outcome lines must not leak into the Installed YAML Data warning");

    // Empty warningDisplayLines stays silent rather than showing an empty dialog.
    presentation.installedYamlData.warningDisplayLines.clear();
    QVERIFY(classic::gui::formatInstalledYamlDataWarning(presentation.installedYamlData).isEmpty());
}

void ScanRunPresentationTests::answered_recovery_does_not_restate_the_local_ignore_problem()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;

    // Rust owns the actionable-warning selection policy. When ProceedWithoutIgnore had no
    // concurrent Main/game degradation, Rust leaves `installed_yaml_data_warning_lines` empty even
    // though the structured parse diagnostic and full `display_lines` remain on the envelope.
    auto proceededExecution = executionWithStatus(classic::scanner::ScanRunContractStatus::Completed);
    proceededExecution.result.has_installed_yaml_data = true;
    proceededExecution.result.installed_yaml_data.local_ignore_state =
        classic::scanner::ScanRunLocalIgnoreYamlDataState::ProceedWithoutIgnore;
    classic::scanner::ScanRunInstalledYamlDataDiagnosticDto answeredParse{};
    answeredParse.kind = classic::scanner::ScanRunInstalledYamlDataDiagnosticKind::Parse;
    answeredParse.message = "existing Local Ignore YAML Data could not be parsed";
    answeredParse.has_path = true;
    answeredParse.path = "C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml";
    proceededExecution.result.installed_yaml_data.diagnostics.push_back(std::move(answeredParse));
    appendDisplayLine(proceededExecution, classic::scanner::ScanRunDisplaySeverity::Warning,
                      {segment(Kind::Text, "unreal rendered run")});

    auto proceeded = classic::gui::presentScanRunExecution(proceededExecution);
    QVERIFY(proceeded.installedYamlData.warningDisplayLines.isEmpty());
    QVERIFY(classic::gui::formatInstalledYamlDataWarning(proceeded.installedYamlData).isEmpty());

    // When Rust emits warning lines for a concurrent Main/game fallback, the GUI renders every
    // supplied line directly without matching Emphasis payloads against structured diagnostics.
    proceeded.installedYamlData.warningDisplayLines.append(
        presentedLine(classic::scanner::ScanRunDisplaySeverity::Warning,
                      {segment(Kind::Text, "unreal concurrent degradation"),
                       segment(Kind::Emphasis, "existing Local Ignore YAML Data could not be parsed")}));

    const QString warning = classic::gui::formatInstalledYamlDataWarning(proceeded.installedYamlData);
    QVERIFY(warning.contains(QStringLiteral("unreal concurrent degradation")));
    QVERIFY2(warning.contains(QStringLiteral("existing Local Ignore YAML Data could not be parsed")),
             "GUI must render pre-selected warningDisplayLines directly without Emphasis payload filtering");
}

void ScanRunPresentationTests::expected_local_ignore_generation_produces_no_run_level_warning()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;

    // Clean first-run Local Ignore generation arrives with empty `installed_yaml_data_warning_lines`
    // even though `display_lines` and structured `diagnostics` are populated.
    auto generatedExecution = executionWithStatus(classic::scanner::ScanRunContractStatus::Completed);
    generatedExecution.result.has_installed_yaml_data = true;
    generatedExecution.result.installed_yaml_data.local_ignore_state =
        classic::scanner::ScanRunLocalIgnoreYamlDataState::Generated;
    classic::scanner::ScanRunInstalledYamlDataDiagnosticDto generated{};
    generated.kind = classic::scanner::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreGenerated;
    generated.message = "generated missing Local Ignore YAML Data";
    generated.has_path = true;
    generated.path = "C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml";
    generatedExecution.result.installed_yaml_data.diagnostics.push_back(std::move(generated));
    appendDisplayLine(generatedExecution, classic::scanner::ScanRunDisplaySeverity::Info,
                      {segment(Kind::Text, "unreal rendered run")});

    const auto generatedPresentation = classic::gui::presentScanRunExecution(generatedExecution);
    QVERIFY(generatedPresentation.installedYamlData.warningDisplayLines.isEmpty());
    QVERIFY(classic::gui::formatInstalledYamlDataWarning(generatedPresentation.installedYamlData).isEmpty());

    // A run with nothing to report at all is likewise silent.
    QVERIFY(classic::gui::formatInstalledYamlDataWarning({}).isEmpty());

    // A paused `RecoveryRequired` snapshot also leaves `warningDisplayLines` empty so the recovery
    // prompt remains its sole presentation.
    auto awaitingExecution =
        executionWithStatus(classic::scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
    awaitingExecution.result.has_installed_yaml_data = true;
    awaitingExecution.result.installed_yaml_data.local_ignore_state =
        classic::scanner::ScanRunLocalIgnoreYamlDataState::RecoveryRequired;
    appendDisplayLine(awaitingExecution, classic::scanner::ScanRunDisplaySeverity::Warning,
                      {segment(Kind::Text, "unreal paused run")});

    const auto awaitingPresentation = classic::gui::presentScanRunExecution(awaitingExecution);
    QVERIFY(awaitingPresentation.installedYamlData.warningDisplayLines.isEmpty());
    QVERIFY(classic::gui::formatInstalledYamlDataWarning(awaitingPresentation.installedYamlData).isEmpty());
}

void ScanRunPresentationTests::discovery_report_directories_are_deduplicated_case_insensitively()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());

    const QString firstDirectory = root.filePath(QStringLiteral("Picked"));
    const QString secondDirectory = root.filePath(QStringLiteral("Elsewhere"));
    classic::scanner::ScanRunContractDiscoveryResult discovery{};
    discovery.source = classic::scanner::ScanRunContractDiscoverySource::Targeted;
    discovery.accepted_logs.push_back((firstDirectory + QStringLiteral("/crash-one.log")).toStdString());
    discovery.accepted_logs.push_back((firstDirectory.toUpper() + QStringLiteral("/crash-two.log")).toStdString());
    discovery.accepted_logs.push_back((secondDirectory + QStringLiteral("/crash-three.log")).toStdString());

    QCOMPARE(classic::gui::scanRunReportDirectories(discovery), QStringList({firstDirectory, secondDirectory}));
}

void ScanRunPresentationTests::terminal_logs_preserve_discovery_order_and_structured_dispositions()
{
    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::Completed);
    execution.result.total = 3;
    execution.result.succeeded = 1;
    execution.result.failed = 1;
    execution.result.cancelled = 1;

    auto succeeded = logResult(0, "C:/logs/first.log", classic::scanner::ScanRunContractLogDisposition::Succeeded);
    succeeded.has_autoscan_report = true;
    succeeded.autoscan_report = "C:/logs/first-AUTOSCAN.md";
    execution.result.logs.push_back(std::move(succeeded));

    auto failed = logResult(1, "C:/logs/second.log", classic::scanner::ScanRunContractLogDisposition::Failed);
    failed.has_message = true;
    failed.message = "durable finalization had errors";
    failed.moved_to_unsolved_logs = true;
    // Structured failures are carried on the DTO but deliberately not projected into GUI strings any
    // more: Rust renders one display line per failure beneath the log's outcome, so a
    // `<stage>: <message>` list here would be that sentence written a second time.
    classic::scanner::ScanRunContractLogFailure failure{};
    failure.stage = classic::scanner::ScanRunContractLogFailureStage::Analysis;
    failure.message = "analysis failed";
    failed.failures.push_back(std::move(failure));
    execution.result.logs.push_back(std::move(failed));
    execution.result.logs.push_back(
        logResult(2, "C:/logs/third.log", classic::scanner::ScanRunContractLogDisposition::CancelledBeforeStart));

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QCOMPARE(presentation.kind, classic::gui::ScanRunTerminalKind::Completed);
    QCOMPARE(presentation.total, 3);
    QCOMPARE(presentation.succeeded, 1);
    QCOMPARE(presentation.failed, 1);
    QCOMPARE(presentation.cancelled, 1);
    QCOMPARE(presentation.logs.size(), 3);

    QCOMPARE(presentation.logs[0].discoveryIndex, 0);
    QVERIFY(presentation.logs[0].succeeded);
    QCOMPARE(presentation.logs[0].autoscanReport, QStringLiteral("C:/logs/first-AUTOSCAN.md"));

    QCOMPARE(presentation.logs[1].discoveryIndex, 1);
    QVERIFY(presentation.logs[1].failed);
    QVERIFY(presentation.logs[1].movedToUnsolvedLogs);
    QCOMPARE(presentation.logs[1].message, QStringLiteral("durable finalization had errors"));

    QCOMPARE(presentation.logs[2].discoveryIndex, 2);
    QVERIFY(presentation.logs[2].cancelledBeforeStart);
    QVERIFY(!presentation.logs[2].succeeded);
    QVERIFY(!presentation.logs[2].failed);
}

void ScanRunPresentationTests::expected_lifecycle_statuses_remain_distinct_from_infrastructure_errors()
{
    // Each expected lifecycle status still selects exactly one GUI-facing terminal kind, and that
    // kind is what decides which lifecycle signal the worker emits. The prose these cases used to
    // assert is gone from this frontend: what the run says arrives already written, and is pinned
    // once in `classic-scan-presentation`.
    auto noLogs = executionWithStatus(classic::scanner::ScanRunContractStatus::NoCrashLogsFound);
    noLogs.result.has_discovery = true;
    noLogs.result.discovery.searched_locations.push_back("C:/searched/Crash Logs");
    QCOMPARE(classic::gui::presentScanRunExecution(noLogs).kind, classic::gui::ScanRunTerminalKind::NoCrashLogsFound);

    QCOMPARE(classic::gui::presentScanRunExecution(
                 executionWithStatus(classic::scanner::ScanRunContractStatus::CancelledBeforeDiscovery))
                 .kind,
             classic::gui::ScanRunTerminalKind::CancelledBeforeDiscovery);

    auto cancelled = executionWithStatus(classic::scanner::ScanRunContractStatus::Cancelled);
    cancelled.result.total = 5;
    cancelled.result.succeeded = 2;
    cancelled.result.failed = 1;
    cancelled.result.cancelled = 2;
    const auto cancelledPresentation = classic::gui::presentScanRunExecution(cancelled);
    QCOMPARE(cancelledPresentation.kind, classic::gui::ScanRunTerminalKind::Cancelled);
    QCOMPARE(cancelledPresentation.total, 5);
    QCOMPARE(cancelledPresentation.succeeded + cancelledPresentation.failed, 3);
    QCOMPARE(cancelledPresentation.cancelled, 2);
}

void ScanRunPresentationTests::local_ignore_recovery_required_remains_distinct()
{
    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
    execution.result.has_message = true;
    execution.result.message = "Local Ignore recovery is required";
    execution.result.has_installed_yaml_data = true;
    execution.result.installed_yaml_data.local_ignore_state =
        classic::scanner::ScanRunLocalIgnoreYamlDataState::RecoveryRequired;

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QCOMPARE(presentation.kind, classic::gui::ScanRunTerminalKind::LocalIgnoreRecoveryRequired);
    QVERIFY(presentation.hasInstalledYamlData);
    QCOMPARE(presentation.installedYamlData.localIgnoreState,
             classic::scanner::ScanRunLocalIgnoreYamlDataState::RecoveryRequired);
}

void ScanRunPresentationTests::local_ignore_reset_availability_is_projected_data()
{
    // The projection dropped this one field while mirroring every neighbouring one, which is how
    // both C++ frontends came to offer a decision the run had already said could not succeed. Both
    // directions are pinned so a projection that hard-codes either value fails here.
    for (const bool available : {true, false}) {
        auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
        execution.result.has_installed_yaml_data = true;
        execution.result.installed_yaml_data.local_ignore_state =
            classic::scanner::ScanRunLocalIgnoreYamlDataState::RecoveryRequired;
        execution.result.installed_yaml_data.local_ignore_reset_available = available;

        const auto presentation = classic::gui::presentScanRunExecution(execution);

        QVERIFY(presentation.hasInstalledYamlData);
        QCOMPARE(presentation.installedYamlData.localIgnoreResetAvailable, available);
    }
}

void ScanRunPresentationTests::local_ignore_reset_is_offered_unless_the_run_denied_it()
{
    // The "silence is not a denial" rule this used to assert here is gone from every frontend:
    // `render_local_ignore_recovery` takes the optional Installed YAML Data and resolves it once, in
    // Rust, rather than three times in three adapters. What this pins now is the half that is still
    // this frontend's — that the described decisions cross the projection intact, availability and
    // all, so a dialog reading `available` reads what the run actually said.
    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
    classic::scanner::ScanRunDisplayLine unrelatedRunLine{};
    unrelatedRunLine.severity = classic::scanner::ScanRunDisplaySeverity::Info;
    unrelatedRunLine.segments.push_back(
        segment(classic::scanner::ScanRunDisplaySegmentKind::Text, "Outcomes: 0 logs succeeded"));
    execution.display_lines.push_back(std::move(unrelatedRunLine));

    execution.has_recovery_prompt = true;
    classic::scanner::ScanRunDisplayLine contextLine{};
    contextLine.severity = classic::scanner::ScanRunDisplaySeverity::Info;
    contextLine.segments.push_back(
        segment(classic::scanner::ScanRunDisplaySegmentKind::Text, "Installed YAML Data"));
    execution.recovery_prompt.context_lines.push_back(std::move(contextLine));

    classic::scanner::ScanRunDisplayLine promptLine{};
    promptLine.severity = classic::scanner::ScanRunDisplaySeverity::Warning;
    promptLine.segments.push_back(segment(classic::scanner::ScanRunDisplaySegmentKind::Text, "why the run paused"));
    execution.recovery_prompt.lines.push_back(std::move(promptLine));

    classic::scanner::ScanRunDisplayLine retainedLine{};
    retainedLine.severity = classic::scanner::ScanRunDisplaySeverity::Info;
    retainedLine.segments.push_back(
        segment(classic::scanner::ScanRunDisplaySegmentKind::Text, "Retained discovery:"));
    classic::scanner::ScanRunDisplaySegment countSegment{};
    countSegment.kind = classic::scanner::ScanRunDisplaySegmentKind::Count;
    countSegment.count = 2;
    countSegment.text = "crash logs";
    retainedLine.segments.push_back(std::move(countSegment));
    retainedLine.segments.push_back(
        segment(classic::scanner::ScanRunDisplaySegmentKind::Text, "will be scanned once you decide."));
    execution.recovery_prompt.lines.push_back(std::move(retainedLine));

    classic::scanner::ScanRunRecoveryDecisionDescription proceed{};
    proceed.decision = classic::scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore;
    proceed.label = "Proceed Without Ignore";
    proceed.description.push_back(segment(classic::scanner::ScanRunDisplaySegmentKind::Text, "what proceeding does"));
    proceed.available = true;
    classic::scanner::ScanRunRecoveryDecisionDescription reset{};
    reset.decision = classic::scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault;
    reset.label = "Reset To Default";
    reset.description.push_back(segment(classic::scanner::ScanRunDisplaySegmentKind::Text, "what resetting does"));
    reset.available = false;
    execution.recovery_prompt.decisions.push_back(std::move(proceed));
    execution.recovery_prompt.decisions.push_back(std::move(reset));

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QVERIFY(presentation.hasRecoveryPrompt);
    QVERIFY(presentation.recoveryPrompt.prompt.contains(QStringLiteral("why the run paused")));
    QVERIFY(presentation.recoveryPrompt.prompt.contains(QStringLiteral("Retained discovery:")));
    QVERIFY(presentation.recoveryPrompt.prompt.contains(QStringLiteral("crash logs")));
    // Recovery message comes from focused `prompt.context_lines` rather than dumping full-run
    // `execution.display_lines` (which include unrelated zeroed tallies and searched directories).
    QVERIFY(presentation.recoveryPrompt.message.contains(QStringLiteral("Installed YAML Data")));
    QVERIFY(!presentation.recoveryPrompt.message.contains(QStringLiteral("Outcomes:")));
    QCOMPARE(presentation.recoveryPrompt.decisions.size(), 2);
    QCOMPARE(presentation.recoveryPrompt.decisions[0].label, QStringLiteral("Proceed Without Ignore"));
    QVERIFY(presentation.recoveryPrompt.decisions[0].description.contains(QStringLiteral("what proceeding does")));
    QVERIFY(presentation.recoveryPrompt.decisions[0].available);
    // Withheld decisions are projected too, so a dialog can explain the absence it is about to make.
    QCOMPARE(presentation.recoveryPrompt.decisions[1].decision,
             classic::scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    QVERIFY(!presentation.recoveryPrompt.decisions[1].available);
}

void ScanRunPresentationTests::a_finished_run_carries_no_question_to_ask()
{
    // A prompt attached to a run that is not waiting on an answer would invite a frontend to show
    // one. Rust decides this; the projection must not widen it.
    const auto presentation = classic::gui::presentScanRunExecution(
        executionWithStatus(classic::scanner::ScanRunContractStatus::Completed));

    QVERIFY(!presentation.hasRecoveryPrompt);
    QVERIFY(presentation.recoveryPrompt.decisions.isEmpty());
    QVERIFY(presentation.recoveryPrompt.message.isEmpty());
    QVERIFY(presentation.recoveryPrompt.prompt.isEmpty());
}

void ScanRunPresentationTests::setup_failure_appends_rich_setup_display_lines_with_clickable_paths()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    using Severity = classic::scanner::ScanRunDisplaySeverity;

    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::SetupFailed);
    appendDisplayLine(execution, Severity::Failure, {segment(Kind::Label, "unreal run headline")});
    appendSetupDisplayLine(execution, Severity::Warning,
                           {segment(Kind::Text, "unreal setup lead"), segment(Kind::Label, "unreal status")});
    appendSetupDisplayLine(
        execution, Severity::Info,
        {segment(Kind::Text, "unreal path lead"), segment(Kind::Path, "", "C:/Games/Fallout 4/Fallout4Custom.ini"),
         segment(Kind::Text, "setting"), segment(Kind::Name, "iPresentInterval"), segment(Kind::Text, "-"),
         segment(Kind::Emphasis, "unreal advice")});

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QCOMPARE(presentation.kind, classic::gui::ScanRunTerminalKind::SetupFailed);
    QCOMPARE(presentation.setupDisplayLines.size(), 2);
    // `message` carries only run lines while `setupDetails` carries setup lines as plain text so
    // `ScanWorker` logs each block once.
    QCOMPARE(presentation.message, QStringLiteral("unreal run headline"));
    QCOMPARE(presentation.setupDetails,
             QStringLiteral("unreal setup lead unreal status\n"
                            "unreal path lead C:/Games/Fallout 4/Fallout4Custom.ini setting iPresentInterval - "
                            "unreal advice"));

    // On `SetupFailed`, `richText` appends setup display lines rendered through the shared rich
    // renderer so paths become clickable `file:` anchors and severities keep their theme colours.
    const QString expectedRich = classic::gui::renderScanRunDisplayLinesAsRichText(presentation.displayLines) +
                                 QStringLiteral("<br>") +
                                 classic::gui::renderScanRunDisplayLinesAsRichText(presentation.setupDisplayLines);
    QCOMPARE(presentation.richText, expectedRich);
    QVERIFY2(
        presentation.richText.contains(QStringLiteral("href=\"file:///C:/Games/Fallout%204/Fallout4Custom.ini\"")),
        qPrintable(presentation.richText));
    QVERIFY2(presentation.richText.contains(classic::gui::scanRunSeverityColor(Severity::Warning)),
             qPrintable(presentation.richText));
}

void ScanRunPresentationTests::
    non_setup_failure_statuses_log_setup_display_lines_without_cluttering_dialog_rich_text()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    using Severity = classic::scanner::ScanRunDisplaySeverity;
    using Status = classic::scanner::ScanRunContractStatus;

    for (const Status status : {Status::Completed, Status::Cancelled, Status::LocalIgnoreRecoveryRequired}) {
        auto execution = executionWithStatus(status);
        appendDisplayLine(execution, Severity::Success, {segment(Kind::Text, "unreal run line")});
        appendSetupDisplayLine(execution, Severity::Info,
                               {segment(Kind::Text, "unreal setup line"),
                                segment(Kind::Path, "", "C:/Games/Fallout 4/Fallout4.ini")});

        const auto presentation = classic::gui::presentScanRunExecution(execution);

        QCOMPARE(presentation.setupDisplayLines.size(), 1);
        QCOMPARE(presentation.setupDetails, QStringLiteral("unreal setup line C:/Games/Fallout 4/Fallout4.ini"));
        QCOMPARE(presentation.message, QStringLiteral("unreal run line"));
        QCOMPARE(presentation.richText, classic::gui::renderScanRunDisplayLinesAsRichText(presentation.displayLines));
        QVERIFY(!presentation.richText.contains(QStringLiteral("unreal setup line")));
        QVERIFY(!presentation.richText.contains(QStringLiteral("Fallout4.ini")));
    }
}

void ScanRunPresentationTests::infrastructure_error_preserves_typed_stage_message_and_path()
{
    // Two things are asserted and they are deliberately different in kind. The terminal kind and the
    // typed stage are the machine-facing surface a consumer matches on, and they stay exactly where
    // they were. The words are Rust's, so they are checked for arriving intact and in order rather
    // than for saying anything in particular.
    classic::scanner::ScanRunContractExecutionResult execution{};
    execution.has_error = true;
    execution.error.stage = classic::scanner::ScanRunContractInfrastructureErrorStage::FormIdDatabaseAccess;
    execution.error.message = "database could not be opened";
    execution.error.has_path = true;
    execution.error.path = "C:/CLASSIC/databases/formids.db";
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Failure,
                      {segment(Kind::Text, "unreal headline"), segment(Kind::Label, "unreal stage")});
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Info,
                      {segment(Kind::Text, "unreal lead"), segment(Kind::Path, "", "C:/CLASSIC/databases/formids.db")});

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QCOMPARE(presentation.kind, classic::gui::ScanRunTerminalKind::InfrastructureError);
    QCOMPARE(presentation.displayLines.size(), 2);
    QCOMPARE(presentation.message,
             QStringLiteral("unreal headline unreal stage\nunreal lead C:/CLASSIC/databases/formids.db"));
    QVERIFY(presentation.richText.contains(QStringLiteral("file:///C:/CLASSIC/databases/formids.db")));
}

void ScanRunPresentationTests::display_line_segments_concatenate_in_the_order_rust_supplied()
{
    // Ordering is the one thing an adapter is forbidden to touch inside a line. The fixture puts
    // every kind in an order no real line uses, so a renderer that grouped by kind, sorted, or
    // dropped a kind it did not recognise would produce a different string.
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    const auto line = presentedLine(classic::scanner::ScanRunDisplaySeverity::Info,
                                    {segment(Kind::Emphasis, "zulu"), segment(Kind::Count, "widgets", "", 4),
                                     segment(Kind::Path, "", "C:/alpha/beta.log"), segment(Kind::Label, "yankee"),
                                     segment(Kind::Name, "xray"), segment(Kind::Text, "whiskey")});

    QCOMPARE(line.plainText, QStringLiteral("zulu 4 widgets C:/alpha/beta.log yankee xray whiskey"));

    // The rich-text shape carries the same six payloads in the same six positions; only the markup
    // around them is this frontend's.
    const QString rich = classic::gui::renderScanRunDisplayLineAsRichText(line);
    qsizetype cursor = 0;
    for (const QString& payload : {QStringLiteral("zulu"), QStringLiteral("widgets"), QStringLiteral("beta.log"),
                                   QStringLiteral("yankee"), QStringLiteral("xray"), QStringLiteral("whiskey")}) {
        const qsizetype found = rich.indexOf(payload, cursor);
        QVERIFY2(found >= 0, qPrintable(QStringLiteral("rich text dropped %1").arg(payload)));
        cursor = found + payload.size();
    }

    // Empty payloads across Text, Path, and Emphasis must be skipped without leading or doubled spaces.
    const auto withEmpties = presentedLine(
        classic::scanner::ScanRunDisplaySeverity::Info,
        {segment(Kind::Text, ""), segment(Kind::Text, "alpha"), segment(Kind::Path, "", ""),
         segment(Kind::Emphasis, ""), segment(Kind::Text, "beta")});
    QCOMPARE(classic::gui::renderScanRunDisplayLineAsRichText(withEmpties),
             QStringLiteral("<span style=\"color:#e0e0e0;\">alpha beta</span>"));
}

void ScanRunPresentationTests::a_count_prints_the_noun_rust_resolved_rather_than_re_deciding_it()
{
    // A count crosses the bridge as a value plus the noun Rust already agreed with it, so this
    // frontend has nothing to decide. Both grammatical numbers are asserted, and the singular case
    // is the one that matters: a renderer that appended its own "s" would read "1 logs" here, which
    // is the exact bug the typed count exists to make unrepresentable.
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    const auto singular =
        presentedLine(classic::scanner::ScanRunDisplaySeverity::Info, {segment(Kind::Count, "sprocket", "", 1)});
    const auto plural =
        presentedLine(classic::scanner::ScanRunDisplaySeverity::Info, {segment(Kind::Count, "sprockets", "", 12)});

    // The value is emphasised and the noun is not, which is styling; neither word changes.
    // Escaped rather than a raw string literal: moc's preprocessor cannot parse `R"(...)"` inside a
    // `QStringLiteral`, and it reads this file to find the test class.
    QCOMPARE(classic::gui::renderScanRunDisplayLineAsRichText(singular),
             QStringLiteral("<span style=\"color:#e0e0e0;\"><b>1</b> sprocket</span>"));
    QCOMPARE(classic::gui::renderScanRunDisplayLineAsRichText(plural),
             QStringLiteral("<span style=\"color:#e0e0e0;\"><b>12</b> sprockets</span>"));
}

void ScanRunPresentationTests::a_path_segment_renders_as_selectable_actionable_text()
{
    // The point of typing a path as a path rather than as text: this frontend can make it openable
    // without re-deciding any of the words around it. The label stays the whole path, because a
    // shortened one is not a path a user can copy anywhere else.
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    const auto line = presentedLine(classic::scanner::ScanRunDisplaySeverity::Success,
                                    {segment(Kind::Text, "unreal report lead"),
                                     segment(Kind::Path, "", "C:/CLASSIC/Crash Logs/crash-AUTOSCAN.md")});

    const QString rich = classic::gui::renderScanRunDisplayLineAsRichText(line);
    QVERIFY(rich.contains(QStringLiteral("href=\"file:///C:/CLASSIC/Crash%20Logs/crash-AUTOSCAN.md\"")));
    QVERIFY(rich.contains(QStringLiteral(">C:/CLASSIC/Crash Logs/crash-AUTOSCAN.md</a>")));
    // Plain text arrives pre-projected from Rust with the full path intact.
    QCOMPARE(line.plainText, QStringLiteral("unreal report lead C:/CLASSIC/Crash Logs/crash-AUTOSCAN.md"));
}

void ScanRunPresentationTests::every_severity_maps_to_this_frontends_own_styling()
{
    // The Rust core names no colour — it says only how gravely a line should read. Five distinct
    // colours are asserted rather than five particular ones, because which hue means "failure" is
    // this frontend's to change; what would be a bug is two severities becoming indistinguishable.
    using Severity = classic::scanner::ScanRunDisplaySeverity;
    QSet<QString> colors;
    for (const auto severity :
         {Severity::Info, Severity::Notice, Severity::Warning, Severity::Failure, Severity::Success}) {
        const QString color = classic::gui::scanRunSeverityColor(severity);
        QVERIFY2(color.startsWith(QLatin1Char('#')), qPrintable(color));
        colors.insert(color);
    }
    QCOMPARE(colors.size(), 5);

    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    const auto failure =
        presentedLine(Severity::Failure, {segment(Kind::Text, "unreal failure line")});
    QVERIFY(classic::gui::renderScanRunDisplayLineAsRichText(failure).contains(
        classic::gui::scanRunSeverityColor(Severity::Failure)));
}

void ScanRunPresentationTests::rendered_lines_reach_the_terminal_presentation_in_rust_order()
{
    // Line order is the adapter's to change, but only deliberately. This asserts the default is to
    // change nothing: the envelope's lines arrive in the presentation in the order the bridge
    // supplied them, and the plain and rich shapes are the same sequence twice.
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::Completed);
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Success,
                      {segment(Kind::Text, "unreal first")});
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Info,
                      {segment(Kind::Text, "unreal second")});
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Notice,
                      {segment(Kind::Text, "unreal third")});

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QCOMPARE(presentation.kind, classic::gui::ScanRunTerminalKind::Completed);
    QCOMPARE(presentation.displayLines.size(), 3);
    QCOMPARE(presentation.displayLines[0].severity, classic::scanner::ScanRunDisplaySeverity::Success);
    QCOMPARE(presentation.displayLines[2].severity, classic::scanner::ScanRunDisplaySeverity::Notice);
    QCOMPARE(presentation.message, QStringLiteral("unreal first\nunreal second\nunreal third"));
    QVERIFY(presentation.richText.indexOf(QStringLiteral("unreal first")) <
            presentation.richText.indexOf(QStringLiteral("unreal third")));
}

void ScanRunPresentationTests::present_display_lines_preserves_severity_and_typed_segments()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    using Severity = classic::scanner::ScanRunDisplaySeverity;

    rust::Vec<classic::scanner::ScanRunDisplayLine> lines;

    classic::scanner::ScanRunDisplayLine first{};
    first.severity = Severity::Success;
    first.segments.push_back(segment(Kind::Text, "sentinel text"));
    first.segments.push_back(segment(Kind::Count, "sprockets", "", 12));
    first.segments.push_back(segment(Kind::Path, "", "C:/CLASSIC/Crash Logs/crash-AUTOSCAN.md"));
    first.plain_text = "sentinel text 12 sprockets C:/CLASSIC/Crash Logs/crash-AUTOSCAN.md";
    lines.push_back(std::move(first));

    classic::scanner::ScanRunDisplayLine second{};
    second.severity = Severity::Warning;
    second.segments.push_back(segment(Kind::Label, "sentinel label"));
    second.segments.push_back(segment(Kind::Name, "sentinel name"));
    second.segments.push_back(segment(Kind::Emphasis, "sentinel emphasis"));
    second.plain_text = "sentinel label sentinel name sentinel emphasis";
    lines.push_back(std::move(second));

    const auto presented = classic::gui::presentScanRunDisplayLines(lines);

    QCOMPARE(presented.size(), 2);
    QCOMPARE(presented[0].severity, Severity::Success);
    QCOMPARE(presented[0].plainText,
             QStringLiteral("sentinel text 12 sprockets C:/CLASSIC/Crash Logs/crash-AUTOSCAN.md"));
    QCOMPARE(presented[0].segments.size(), 3);
    QCOMPARE(presented[0].segments[0].kind, Kind::Text);
    QCOMPARE(presented[0].segments[0].text, QStringLiteral("sentinel text"));
    QCOMPARE(presented[0].segments[0].path, QString());
    QCOMPARE(presented[0].segments[0].count, quint64{0});
    QCOMPARE(presented[0].segments[1].kind, Kind::Count);
    QCOMPARE(presented[0].segments[1].text, QStringLiteral("sprockets"));
    QCOMPARE(presented[0].segments[1].path, QString());
    QCOMPARE(presented[0].segments[1].count, quint64{12});
    QCOMPARE(presented[0].segments[2].kind, Kind::Path);
    QCOMPARE(presented[0].segments[2].text, QString());
    QCOMPARE(presented[0].segments[2].path, QStringLiteral("C:/CLASSIC/Crash Logs/crash-AUTOSCAN.md"));
    QCOMPARE(presented[0].segments[2].count, quint64{0});

    QCOMPARE(presented[1].severity, Severity::Warning);
    QCOMPARE(presented[1].plainText, QStringLiteral("sentinel label sentinel name sentinel emphasis"));
    QCOMPARE(presented[1].segments.size(), 3);
    QCOMPARE(presented[1].segments[0].kind, Kind::Label);
    QCOMPARE(presented[1].segments[0].text, QStringLiteral("sentinel label"));
    QCOMPARE(presented[1].segments[1].kind, Kind::Name);
    QCOMPARE(presented[1].segments[1].text, QStringLiteral("sentinel name"));
    QCOMPARE(presented[1].segments[2].kind, Kind::Emphasis);
    QCOMPARE(presented[1].segments[2].text, QStringLiteral("sentinel emphasis"));
}

void ScanRunPresentationTests::present_execution_consumes_pre_projected_plain_text_and_headline_directly()
{
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    using Severity = classic::scanner::ScanRunDisplaySeverity;

    auto execution = executionWithStatus(classic::scanner::ScanRunContractStatus::SetupFailed);
    execution.headline = "Pre-projected single-row headline";
    appendDisplayLine(execution, Severity::Failure,
                      {segment(Kind::Text, "decoy run segment"),
                       segment(Kind::Path, "", "C:/Games/Fallout 4/Fallout4.exe")},
                      "pre-projected run plain text");
    appendSetupDisplayLine(execution, Severity::Warning,
                           {segment(Kind::Text, "decoy setup segment"),
                            segment(Kind::Path, "", "C:/Games/Fallout 4/Fallout4Custom.ini")},
                           "pre-projected setup plain text");

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    // Headline, plain message, and setupDetails come directly from Rust's pre-projected fields,
    // never recomputed from segments or stripped from HTML.
    QCOMPARE(presentation.headline, QStringLiteral("Pre-projected single-row headline"));
    QCOMPARE(presentation.message, QStringLiteral("pre-projected run plain text"));
    QCOMPARE(presentation.setupDetails, QStringLiteral("pre-projected setup plain text"));
    // Typed rich text stays driven by typed segments with severity colors and clickable file: links.
    QVERIFY(presentation.richText.contains(QStringLiteral("decoy run segment")));
    QVERIFY(presentation.richText.contains(QStringLiteral("href=\"file:///C:/Games/Fallout%204/Fallout4.exe\"")));
    QVERIFY(presentation.richText.contains(QStringLiteral("decoy setup segment")));
    QVERIFY(presentation.richText.contains(
        QStringLiteral("href=\"file:///C:/Games/Fallout%204/Fallout4Custom.ini\"")));
    QVERIFY(presentation.richText.contains(classic::gui::scanRunSeverityColor(Severity::Failure)));
    QVERIFY(presentation.richText.contains(classic::gui::scanRunSeverityColor(Severity::Warning)));
}

void ScanRunPresentationTests::consumed_resume_error_preserves_typed_context()
{
    // The stable resume error code is the point of this case. The rendered sentences deliberately
    // omit it — a code is machine-facing identity, not prose — so it has to survive on the DTO, or
    // a consumer that matches on it would have nothing left to match.
    classic::scanner::ScanRunContractExecutionResult execution{};
    execution.has_resume_error = true;
    execution.resume_error.kind = classic::scanner::ScanRunContractResumeErrorKind::ContinuationConsumed;
    execution.resume_error.code = "scan_run_continuation_consumed";
    execution.resume_error.message = "Crash Log Scan Run continuation was already consumed";
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Failure,
                      {segment(Kind::Text, "unreal recovery headline")});

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QCOMPARE(presentation.kind, classic::gui::ScanRunTerminalKind::InfrastructureError);
    QCOMPARE(presentation.message, QStringLiteral("unreal recovery headline"));
    QVERIFY2(!presentation.message.contains(QStringLiteral("scan_run_continuation_consumed")),
             "a Vocabulary Token must not reach a sentence a person reads");
    QCOMPARE(classic::toQString(execution.resume_error.code), QStringLiteral("scan_run_continuation_consumed"));
}

void ScanRunPresentationTests::reset_resume_error_preserves_operational_context()
{
    // Every optional field a reset failure can carry stays on the envelope for a consumer, and the
    // rendered lines describe them for a person. Both halves matter: the durability receipt in
    // particular is how a user learns their Local Ignore file was already rewritten and which bytes
    // were preserved, and dropping either half would make this frontend less informative than the
    // native CLI on the one outcome where that matters most.
    classic::scanner::ScanRunContractExecutionResult execution{};
    execution.has_resume_error = true;
    execution.resume_error.kind =
        classic::scanner::ScanRunContractResumeErrorKind::LocalIgnoreResetReplacementFailure;
    execution.resume_error.code = "local_ignore_reset_replacement_failure";
    execution.resume_error.message = "could not publish retained defaults";
    execution.resume_error.has_path = true;
    execution.resume_error.path = "C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml";
    execution.resume_error.has_stage = true;
    execution.resume_error.stage = classic::scanner::ScanRunLocalIgnoreResetFailureStage::Publish;
    execution.resume_error.has_expected_identity = true;
    execution.resume_error.expected_identity.sha256 = "expected-hash";
    execution.resume_error.expected_identity.byte_len = 31;
    execution.resume_error.has_actual_identity = true;
    execution.resume_error.actual_identity.sha256 = "actual-hash";
    execution.resume_error.actual_identity.byte_len = 32;
    execution.resume_error.has_backup_path = true;
    execution.resume_error.backup_path = "C:/CLASSIC/CLASSIC Backup/CLASSIC Ignore.backup.yaml";
    using Kind = classic::scanner::ScanRunDisplaySegmentKind;
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Failure,
                      {segment(Kind::Text, "unreal reset headline")});
    appendDisplayLine(execution, classic::scanner::ScanRunDisplaySeverity::Info,
                      {segment(Kind::Text, "unreal backup lead"),
                       segment(Kind::Path, "", "C:/CLASSIC/CLASSIC Backup/CLASSIC Ignore.backup.yaml")});

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QCOMPARE(presentation.kind, classic::gui::ScanRunTerminalKind::InfrastructureError);
    QCOMPARE(presentation.message, QStringLiteral("unreal reset headline\n"
                                                  "unreal backup lead C:/CLASSIC/CLASSIC Backup/CLASSIC "
                                                  "Ignore.backup.yaml"));
    QVERIFY(execution.resume_error.has_stage);
    QCOMPARE(execution.resume_error.stage, classic::scanner::ScanRunLocalIgnoreResetFailureStage::Publish);
    QVERIFY(execution.resume_error.has_expected_identity);
    QVERIFY(execution.resume_error.has_actual_identity);
    QVERIFY(execution.resume_error.has_backup_path);
}

void ScanRunPresentationTests::invalid_execution_envelope_is_presented_as_an_infrastructure_error()
{
    const classic::scanner::ScanRunContractExecutionResult execution{};

    const auto presentation = classic::gui::presentScanRunExecution(execution);

    QCOMPARE(presentation.kind, classic::gui::ScanRunTerminalKind::InfrastructureError);
    QCOMPARE(presentation.message,
             QStringLiteral("Crash Log Scan Run returned neither a result nor an infrastructure error."));
    QCOMPARE(presentation.headline, presentation.message);
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-scan-run-presentation", ScanRunPresentationTests)
#include "test_scanrunpresentation.moc"
