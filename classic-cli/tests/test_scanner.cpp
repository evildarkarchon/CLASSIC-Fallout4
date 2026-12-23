// SPDX-License-Identifier: MIT

#include <catch2/catch_test_macros.hpp>

#include "progress.h"
#include "scan_run_cli.h"
#include "scanner.h"

#include <chrono>
#include <cstddef>
#include <cstdint>
#include <filesystem>
#include <istream>
#include <sstream>
#include <streambuf>
#include <string>
#include <stdexcept>
#include <system_error>
#include <utility>
#include <vector>

namespace {

namespace scanner = classic::scanner;

/// Executes an opaque bridge operation and moves out its typed terminal envelope.
scanner::ScanRunContractExecutionResult execute_result(
    const scanner::ScanRunRequest& request, const scanner::ScanRunCancellation& cancellation,
    const scanner::ScanRunObserver* observer) {
    auto operation = scanner::scan_run_contract_execute(request, cancellation, observer, scanner::ScanRunObserverFailurePolicy::ContinueRun);
    return scanner::scan_run_contract_execution_take_result(*operation);
}

std::vector<std::string> message_text(const std::vector<CliScanRunMessage>& messages) {
    std::vector<std::string> lines;
    lines.reserve(messages.size());
    for (const auto& message : messages) {
        lines.push_back(message.text);
    }
    return lines;
}

scanner::ScanRunContractExecutionResult execution_with_result(scanner::ScanRunContractStatus status) {
    scanner::ScanRunContractExecutionResult execution{};
    execution.has_result = true;
    execution.result.status = status;
    return execution;
}

scanner::ScanRunContractLogResult log_result(std::size_t index, std::string path,
                                             scanner::ScanRunContractLogDisposition disposition) {
    scanner::ScanRunContractLogResult result{};
    result.discovery_index = index;
    result.crash_log = std::move(path);
    result.disposition = disposition;
    return result;
}

// Display Content is decided in Rust and pinned exactly once, by
// `business-logic/classic-scan-presentation/src/lib_tests.rs`. Asserting the same wording again here
// would mean one rewording produced two diffs and two chances to disagree, which is the drift this
// work removes. The fixtures below therefore carry deliberately unreal words: what they prove is
// that the CLI prints what it was handed, in the order it was handed it, and nothing more.

scanner::ScanRunDisplaySegment segment(scanner::ScanRunDisplaySegmentKind kind, std::string text) {
    scanner::ScanRunDisplaySegment value{};
    value.kind = kind;
    value.text = std::move(text);
    return value;
}

scanner::ScanRunDisplaySegment path_segment(std::string path) {
    scanner::ScanRunDisplaySegment value{};
    value.kind = scanner::ScanRunDisplaySegmentKind::Path;
    value.path = std::move(path);
    return value;
}

/// Builds a count segment the way the bridge does: the noun rides in `text`, already resolved.
scanner::ScanRunDisplaySegment count_segment(std::uint64_t count, std::string noun) {
    scanner::ScanRunDisplaySegment value{};
    value.kind = scanner::ScanRunDisplaySegmentKind::Count;
    value.text = std::move(noun);
    value.count = count;
    return value;
}

scanner::ScanRunDisplayLine display_line(scanner::ScanRunDisplaySeverity severity,
                                         std::vector<scanner::ScanRunDisplaySegment> segments) {
    scanner::ScanRunDisplayLine line{};
    line.severity = severity;
    std::string plain;
    for (auto& value : segments) {
        std::string piece;
        switch (value.kind) {
        case scanner::ScanRunDisplaySegmentKind::Count:
            piece = std::to_string(value.count) + " " + std::string(value.text);
            break;
        case scanner::ScanRunDisplaySegmentKind::Path:
            piece = std::string(value.path);
            break;
        case scanner::ScanRunDisplaySegmentKind::Text:
        case scanner::ScanRunDisplaySegmentKind::Label:
        case scanner::ScanRunDisplaySegmentKind::Name:
        case scanner::ScanRunDisplaySegmentKind::Emphasis:
            piece = std::string(value.text);
            break;
        }
        if (!piece.empty()) {
            if (!plain.empty()) {
                plain += ' ';
            }
            plain += piece;
        }
        line.segments.push_back(std::move(value));
    }
    line.plain_text = std::move(plain);
    return line;
}

/// Builds a one-segment informational line, which is all most fixtures need.
scanner::ScanRunDisplayLine text_line(std::string text) {
    return display_line(scanner::ScanRunDisplaySeverity::Info,
                        {segment(scanner::ScanRunDisplaySegmentKind::Text, std::move(text))});
}

void push_lines(rust::Vec<scanner::ScanRunDisplayLine>& target, std::vector<scanner::ScanRunDisplayLine> lines) {
    for (auto& line : lines) {
        target.push_back(std::move(line));
    }
}

/// Builds a decision list shaped like the bridged prompt, with `reset_available` deciding the one
/// availability that varies.
///
/// The wording here is deliberately *not* Rust's. What these prompt tests pin is that the menu
/// prints, advertises, and accepts exactly what it was handed — a fixture that reused Rust's
/// sentences would still pass if the prompt ignored its argument and printed a hard-coded copy.
/// The real sentences are pinned once, in `classic-scan-presentation`, and the fact that they
/// reach this seam is pinned by the `describe_cli_local_ignore_recovery` cases below.
std::vector<CliLocalIgnoreRecoveryDecisionOption> recovery_decisions(bool reset_available) {
    return {
        {scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore, "Proceed Without Ignore",
         "what proceeding does", true},
        {scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault, "Reset To Default", "what resetting does",
         reset_available},
    };
}

/// Serves console input one character at a time and cancels as the answer's newline is consumed.
///
/// Models Ctrl+C landing while a console read is already in flight: the answer is fully entered,
/// but cancellation is visible by the time the prompt inspects it.
class CancellingInputBuffer final : public std::streambuf {
public:
    /// Borrows the cancellation owner, which must outlive every read through this buffer.
    CancellingInputBuffer(std::string contents, CliScanRunCancellation& cancellation)
        : contents_(std::move(contents))
        , cancellation_(cancellation) {}

protected:
    /// Peeks the next character without consuming it, so no cancellation is published.
    int_type underflow() override {
        if (position_ >= contents_.size()) {
            return traits_type::eof();
        }
        return traits_type::to_int_type(contents_[position_]);
    }

    /// Consumes one character and publishes cancellation once the entered line terminates.
    int_type uflow() override {
        if (position_ >= contents_.size()) {
            return traits_type::eof();
        }
        const char character = contents_[position_++];
        if (character == '\n') {
            cancellation_.request();
        }
        return traits_type::to_int_type(character);
    }

private:
    std::string contents_;
    CliScanRunCancellation& cancellation_;
    std::size_t position_ = 0;
};

/// An empty Installation Root: no User Settings document, so Crash Log Scan Launch uses defaults.
class EmptyInstallationRoot final {
public:
    /// Creates a unique directory beneath the platform temporary directory.
    EmptyInstallationRoot() {
        const auto suffix = std::to_string(std::chrono::steady_clock::now().time_since_epoch().count());
        path_ = std::filesystem::temp_directory_path() / ("classic-cli-scanner-" + suffix);
        std::filesystem::create_directories(path_);
    }

    /// Removes the directory without letting cleanup failures replace a test outcome.
    ~EmptyInstallationRoot() {
        std::error_code error;
        std::filesystem::remove_all(path_, error);
    }

    EmptyInstallationRoot(const EmptyInstallationRoot&) = delete;
    EmptyInstallationRoot& operator=(const EmptyInstallationRoot&) = delete;

    /// Launches `args` through the CLI seam and returns the executable request.
    [[nodiscard]] rust::Box<scanner::ScanRunRequest> launch(const CliArgs& args) const {
        auto launched = launch_cli_scan_run(args, path_.string());
        REQUIRE(launched.has_value());
        REQUIRE_FALSE(scanner::scan_run_launch_error(**launched).has_error);
        return scanner::scan_run_launch_request(**launched);
    }

private:
    std::filesystem::path path_;
};

} // namespace

TEST_CASE("CLI scan adapter submits Standard intent to the single execution operation", "[scanner][scan-run]") {
    const EmptyInstallationRoot root;
    const auto request = root.launch(CliArgs{});
    const auto cancellation = scanner::scan_run_cancellation_new();
    scanner::scan_run_cancellation_cancel(*cancellation);

    const auto execution = execute_result(*request, *cancellation, nullptr);

    REQUIRE(execution.has_result);
    REQUIRE_FALSE(execution.has_error);
    REQUIRE(execution.result.status == scanner::ScanRunContractStatus::CancelledBeforeDiscovery);
}

TEST_CASE("CLI scan adapter submits raw Targeted inputs to Rust discovery", "[scanner][scan-run]") {
    const EmptyInstallationRoot root;
    CliArgs args{};
    args.input_paths.push_back("C:/not-a-crash-log.txt");
    const auto request = root.launch(args);
    const auto cancellation = scanner::scan_run_cancellation_new();

    const auto execution = execute_result(*request, *cancellation, nullptr);

    REQUIRE(execution.has_result);
    REQUIRE_FALSE(execution.has_error);
    REQUIRE(execution.result.status == scanner::ScanRunContractStatus::NoCrashLogsFound);
    REQUIRE(execution.result.has_discovery);
    REQUIRE(execution.result.discovery.source == scanner::ScanRunContractDiscoverySource::Targeted);
    REQUIRE(execution.result.discovery.accepted_logs.empty());
    REQUIRE(execution.result.discovery.rejected_inputs.size() == 1);
    REQUIRE(std::string(execution.result.discovery.rejected_inputs[0].path) == "C:/not-a-crash-log.txt");
}

TEST_CASE("CLI scan presentation consumes pre-projected plain_text directly",
          "[scanner][scan-run][render]") {
    // Set `plain_text` to an exact Rust-projected string while putting distinct decoy payloads in
    // `segments` (and an empty segment list on the second line). If the CLI ever re-flattened
    // `segments` in C++, either line would diverge from `plain_text`.
    auto execution = execution_with_result(scanner::ScanRunContractStatus::NoCrashLogsFound);
    scanner::ScanRunDisplayLine with_decoy_segments{};
    with_decoy_segments.severity = scanner::ScanRunDisplaySeverity::Info;
    with_decoy_segments.segments.push_back(segment(scanner::ScanRunDisplaySegmentKind::Text, "stale segment"));
    with_decoy_segments.plain_text =
        "Report: 1 crash log C:/CLASSIC/Crash Logs/crash-2026-08-06-AUTOSCAN.md";

    scanner::ScanRunDisplayLine without_segments{};
    without_segments.severity = scanner::ScanRunDisplaySeverity::Warning;
    without_segments.plain_text = "plain warning with no terminal escape styling";

    execution.display_lines.push_back(std::move(with_decoy_segments));
    execution.display_lines.push_back(std::move(without_segments));

    const auto presentation = present_cli_scan_run_execution(execution, 0.25);

    REQUIRE(presentation.exit_code == 0);
    REQUIRE(presentation.messages.size() == 2);
    REQUIRE_FALSE(presentation.messages[0].error);
    REQUIRE(presentation.messages[0].text ==
            "Report: 1 crash log C:/CLASSIC/Crash Logs/crash-2026-08-06-AUTOSCAN.md");
    REQUIRE(presentation.messages[1].error);
    REQUIRE(presentation.messages[1].text == "plain warning with no terminal escape styling");
}

TEST_CASE("CLI scan events consume pre-projected plain_text directly", "[scanner][scan-run][render]") {
    scanner::ScanRunContractEvent event{};
    event.kind = scanner::ScanRunContractEventKind::LogFinished;
    scanner::ScanRunDisplayLine line{};
    line.severity = scanner::ScanRunDisplaySeverity::Failure;
    line.segments.push_back(segment(scanner::ScanRunDisplaySegmentKind::Text, "stale event segment"));
    line.plain_text = "failed C:/CLASSIC/Crash Logs/crash-01.log - 1 of 2 logs";
    event.display_lines.push_back(std::move(line));

    const auto messages = describe_cli_scan_run_event(event);

    REQUIRE(messages.size() == 1);
    REQUIRE(messages[0].error);
    REQUIRE(messages[0].text == "failed C:/CLASSIC/Crash Logs/crash-01.log - 1 of 2 logs");
}

TEST_CASE("CLI scan presentation states a terminal result in Rust's words and order",
          "[scanner][scan-run][render]") {
    auto execution = execution_with_result(scanner::ScanRunContractStatus::NoCrashLogsFound);
    push_lines(execution.display_lines,
               {text_line("first"), text_line("second"), text_line("third")});

    const auto presentation = present_cli_scan_run_execution(execution, 0.25);
    const auto lines = message_text(presentation.messages);

    REQUIRE(presentation.exit_code == 0);
    REQUIRE(lines == std::vector<std::string>{"first", "second", "third"});
}

TEST_CASE("CLI scan presentation routes a line by the severity Rust gave it", "[scanner][scan-run][render]") {
    auto execution = execution_with_result(scanner::ScanRunContractStatus::Completed);
    push_lines(execution.display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Info,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "neutral")}),
                display_line(scanner::ScanRunDisplaySeverity::Notice,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "worth noticing")}),
                display_line(scanner::ScanRunDisplaySeverity::Warning,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "incomplete")}),
                display_line(scanner::ScanRunDisplaySeverity::Failure,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "broken")}),
                display_line(scanner::ScanRunDisplaySeverity::Success,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "done")})});

    const auto presentation = present_cli_scan_run_execution(execution, 1.0);

    // stderr carries what needs attention; stdout carries the run's ordinary narrative.
    REQUIRE_FALSE(presentation.messages[0].error); // Info
    REQUIRE_FALSE(presentation.messages[1].error); // Notice
    REQUIRE(presentation.messages[2].error);       // Warning
    REQUIRE(presentation.messages[3].error);       // Failure
    REQUIRE_FALSE(presentation.messages[4].error); // Success
}

TEST_CASE("CLI scan events are stated in Rust's words", "[scanner][scan-run][render]") {
    for (const auto kind : {scanner::ScanRunContractEventKind::DiscoveryCompleted,
                            scanner::ScanRunContractEventKind::EffectiveConcurrencySelected,
                            scanner::ScanRunContractEventKind::LogStarted,
                            scanner::ScanRunContractEventKind::LogFinished}) {
        scanner::ScanRunContractEvent event{};
        event.kind = kind;
        push_lines(event.display_lines, {text_line("what happened"), text_line("and a second thing")});

        REQUIRE(message_text(describe_cli_scan_run_event(event)) ==
                std::vector<std::string>{"what happened", "and a second thing"});
    }
}

TEST_CASE("CLI scan events omit whole lines rather than rewording them", "[scanner][scan-run][render]") {
    // Queued and phase events are rendered by Rust like every other event; this frontend declines to
    // print them because the progress display already covers them. Omitting is what an adapter may
    // do, and it is the only thing this frontend does to them.
    for (const auto kind :
         {scanner::ScanRunContractEventKind::LogQueued, scanner::ScanRunContractEventKind::LogPhase}) {
        scanner::ScanRunContractEvent event{};
        event.kind = kind;
        push_lines(event.display_lines, {text_line("would have been printed")});

        REQUIRE(describe_cli_scan_run_event(event).empty());
    }
}

TEST_CASE("CLI scan events route a failed outcome to stderr", "[scanner][scan-run][render]") {
    scanner::ScanRunContractEvent event{};
    event.kind = scanner::ScanRunContractEventKind::LogFinished;
    push_lines(event.display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Failure,
                             {segment(scanner::ScanRunDisplaySegmentKind::Label, "failed"),
                              path_segment("C:/two.log")})});

    const auto messages = describe_cli_scan_run_event(event);

    REQUIRE(messages.size() == 1);
    REQUIRE(messages[0].error);
    REQUIRE(messages[0].text == "failed C:/two.log");
}

TEST_CASE("CLI scan cancellation is actionable and has a distinct terminal result", "[scanner][scan-run]") {
    CliScanRunCancellation cancellation(false);
    cancellation.request();
    REQUIRE(scanner::scan_run_cancellation_is_cancelled(cancellation.token()));

    auto execution = execution_with_result(scanner::ScanRunContractStatus::Cancelled);
    execution.result.total = 3;
    execution.result.succeeded = 1;
    execution.result.cancelled = 2;
    push_lines(execution.display_lines, {text_line("the run stopped early")});

    const auto presentation = present_cli_scan_run_execution(execution, 0.5);

    REQUIRE(presentation.exit_code == 130);
    REQUIRE(message_text(presentation.messages).back() == "the run stopped early");
}

TEST_CASE("CLI scan presentation places setup display lines after run lines on setup failure",
          "[scanner][scan-run]") {
    auto execution = execution_with_result(scanner::ScanRunContractStatus::SetupFailed);
    push_lines(execution.display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Failure,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "run headline")})});
    push_lines(execution.setup_display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Warning,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "setup lead"),
                              segment(scanner::ScanRunDisplaySegmentKind::Label, "unreal status")}),
                display_line(scanner::ScanRunDisplaySeverity::Info,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "setup path"),
                              path_segment("C:/Games/Fallout 4/Fallout4.ini")}),
                display_line(scanner::ScanRunDisplaySeverity::Failure,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "setup detail"),
                              segment(scanner::ScanRunDisplaySegmentKind::Emphasis, "missing exe")})});

    const auto presentation = present_cli_scan_run_execution(execution, 0.25);
    const auto lines = message_text(presentation.messages);

    REQUIRE(presentation.exit_code == 1);
    REQUIRE(lines.size() == 4);
    REQUIRE(lines[0] == "run headline");
    REQUIRE(lines[1] == "setup lead unreal status");
    REQUIRE(lines[2] == "setup path C:/Games/Fallout 4/Fallout4.ini");
    REQUIRE(lines[3] == "setup detail missing exe");
    REQUIRE(presentation.messages[0].error);
    REQUIRE(presentation.messages[1].error);
    REQUIRE_FALSE(presentation.messages[2].error);
    REQUIRE(presentation.messages[3].error);
}

TEST_CASE("CLI scan presentation leads completed, cancelled, and recovery-required runs with setup display lines",
          "[scanner][scan-run]") {
    struct Case {
        scanner::ScanRunContractStatus status;
        int expected_exit_code;
    };
    const std::vector<Case> cases = {
        {scanner::ScanRunContractStatus::Completed, 0},
        {scanner::ScanRunContractStatus::Cancelled, 130},
        {scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired, 1},
    };

    for (const auto& entry : cases) {
        auto execution = execution_with_result(entry.status);
        push_lines(execution.setup_display_lines, {text_line("setup summary")});
        push_lines(execution.display_lines, {text_line("what the run says")});

        const auto presentation = present_cli_scan_run_execution(execution, 1.0);
        const auto lines = message_text(presentation.messages);

        REQUIRE(presentation.exit_code == entry.expected_exit_code);
        REQUIRE(lines.size() >= 2);
        REQUIRE(lines[0] == "setup summary");
        REQUIRE(lines[1] == "what the run says");
    }
}

TEST_CASE("CLI scan presentation keeps Local Ignore recovery distinct from setup and infrastructure failures",
          "[scanner][scan-run]") {
    auto execution = execution_with_result(scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
    push_lines(execution.display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Warning,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "a decision is needed")})});

    const auto presentation = present_cli_scan_run_execution(execution, 0.5);

    // Exit 1 rather than 2: a run awaiting a decision is a status, not an infrastructure failure.
    REQUIRE(presentation.exit_code == 1);
    REQUIRE(presentation.messages.back().text == "a decision is needed");
    // A run that stopped to ask a question has always reached the user on stderr, and Rust marks
    // that status `Warning` — which is exactly why the severity cut for this frontend puts
    // `Warning` there rather than only `Failure`.
    REQUIRE(presentation.messages.back().error);
}

TEST_CASE("CLI scan presentation never exits on a failure it could not describe", "[scanner][scan-run][render]") {
    // Unreachable through the bridge, since both failure renderers always produce a headline. The
    // point is that exit 2 is never silent: a process that dies wordlessly reads as a crash rather
    // than as a run that failed.
    scanner::ScanRunContractExecutionResult execution{};
    execution.has_error = true;

    const auto presentation = present_cli_scan_run_execution(execution, 0.5);

    REQUIRE(presentation.exit_code == 2);
    REQUIRE(presentation.messages.size() == 1);
    REQUIRE(presentation.messages[0].error);
    REQUIRE_FALSE(presentation.messages[0].text.empty());
}

TEST_CASE("CLI scan presentation delivers all Display Content segment kinds unchanged on stdout",
          "[scanner][scan-run][render]") {
    auto execution = execution_with_result(scanner::ScanRunContractStatus::NoCrashLogsFound);
    push_lines(execution.display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Info,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "unowned preface"),
                              segment(scanner::ScanRunDisplaySegmentKind::Label, "unowned label"),
                              count_segment(7, "singular-widget"),
                              path_segment("C:/Receipt Fixture/unowned crash.log"),
                              segment(scanner::ScanRunDisplaySegmentKind::Name, "unowned name"),
                              segment(scanner::ScanRunDisplaySegmentKind::Emphasis, "unowned emphasis")})});

    const auto presentation = present_cli_scan_run_execution(execution, 1.0);

    REQUIRE(presentation.exit_code == 0);
    REQUIRE(presentation.messages.size() == 1);
    REQUIRE_FALSE(presentation.messages[0].error);
    REQUIRE(presentation.messages[0].text ==
            "unowned preface unowned label 7 singular-widget C:/Receipt Fixture/unowned crash.log unowned name "
            "unowned emphasis");
}

TEST_CASE("CLI scan presentation routes every line of an intake failure to stderr with exit code 2",
          "[scanner][scan-run][render]") {
    scanner::ScanRunContractExecutionResult execution{};
    execution.has_error = true;
    push_lines(execution.display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Failure,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "unowned failure")}),
                display_line(scanner::ScanRunDisplaySeverity::Info,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "unowned detail")})});

    const auto presentation = present_cli_scan_run_execution(execution, 1.0);

    REQUIRE(presentation.exit_code == 2);
    REQUIRE(presentation.messages.size() == 2);
    REQUIRE(presentation.messages[0].error);
    REQUIRE(presentation.messages[0].text == "unowned failure");
    REQUIRE(presentation.messages[1].error);
    REQUIRE(presentation.messages[1].text == "unowned detail");
}

TEST_CASE("CLI scan presentation maps pre-discovery cancellation to exit code 130", "[scanner][scan-run][render]") {
    const auto execution = execution_with_result(scanner::ScanRunContractStatus::CancelledBeforeDiscovery);

    const auto presentation = present_cli_scan_run_execution(execution, 1.0);

    REQUIRE(presentation.exit_code == 130);
}

TEST_CASE("CLI Local Ignore recovery description offers retained discovery and diagnostics",
          "[scanner][scan-run][local-ignore]") {
    // The pending recovery's prompt is self-contained: `context_lines` carries the focused
    // Installed YAML Data block and `lines` carries the pause statement, retained-discovery count,
    // and any unavailability notice.
    scanner::ScanRunRecoveryPrompt prompt{};
    push_lines(prompt.context_lines,
               {text_line("Installed YAML Data"), text_line("what is wrong with the file")});
    scanner::ScanRunDisplayLine retained_line{};
    retained_line.severity = scanner::ScanRunDisplaySeverity::Info;
    retained_line.segments.push_back(segment(scanner::ScanRunDisplaySegmentKind::Text, "Retained discovery:"));
    scanner::ScanRunDisplaySegment count_segment{};
    count_segment.kind = scanner::ScanRunDisplaySegmentKind::Count;
    count_segment.count = 2;
    count_segment.text = "crash logs";
    retained_line.segments.push_back(std::move(count_segment));
    retained_line.segments.push_back(
        segment(scanner::ScanRunDisplaySegmentKind::Text, "will be scanned once you decide."));
    retained_line.plain_text = "Retained discovery: 2 crash logs will be scanned once you decide.";
    prompt.lines.push_back(text_line("Rust asks the question here"));
    prompt.lines.push_back(std::move(retained_line));

    const auto recovery = describe_cli_local_ignore_recovery(prompt);
    const auto lines = message_text(recovery.details);

    REQUIRE(lines.size() == 4);
    REQUIRE(lines[0] == "Installed YAML Data");
    REQUIRE(lines[1] == "what is wrong with the file");
    // Rust's prompt lines come last so the question and retained-discovery count sit immediately
    // above the menu in a scrolling terminal.
    REQUIRE(lines[2] == "Rust asks the question here");
    REQUIRE(lines[3] == "Retained discovery: 2 crash logs will be scanned once you decide.");
}

TEST_CASE("CLI Local Ignore recovery description carries every decision Rust described",
          "[scanner][scan-run][local-ignore]") {
    SECTION("each decision arrives labelled, explained, and marked available or not") {
        scanner::ScanRunRecoveryPrompt prompt{};
        scanner::ScanRunRecoveryDecisionDescription proceed{};
        proceed.decision = scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore;
        proceed.label = "Proceed Without Ignore";
        proceed.description.push_back(segment(scanner::ScanRunDisplaySegmentKind::Text, "decoy segment"));
        proceed.description_plain = "what proceeding does";
        proceed.available = true;
        scanner::ScanRunRecoveryDecisionDescription reset{};
        reset.decision = scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault;
        reset.label = "Reset To Default";
        reset.description.push_back(segment(scanner::ScanRunDisplaySegmentKind::Text, "decoy reset segment"));
        reset.description_plain = "what resetting does";
        reset.available = false;
        prompt.decisions.push_back(std::move(proceed));
        prompt.decisions.push_back(std::move(reset));

        const auto recovery = describe_cli_local_ignore_recovery(prompt);

        REQUIRE(recovery.decisions.size() == 2);
        REQUIRE(recovery.decisions[0].decision == scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore);
        REQUIRE(recovery.decisions[0].label == "Proceed Without Ignore");
        REQUIRE(recovery.decisions[0].description == "what proceeding does");
        REQUIRE(recovery.decisions[0].available);
        // Carried through rather than filtered out: a menu that must explain the absence it is
        // about to create can only do so if it is told what is being withheld.
        REQUIRE(recovery.decisions[1].decision == scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
        REQUIRE_FALSE(recovery.decisions[1].available);
    }

    SECTION("a prompt describing no decision offers nothing rather than guessing") {
        // A pending recovery always describes both decisions, so this is a broken contract rather
        // than a user-visible state. Failing closed leaves Cancel as the only answer, which is the
        // one outcome that cannot touch the user's files.
        REQUIRE(describe_cli_local_ignore_recovery(scanner::ScanRunRecoveryPrompt{}).decisions.empty());
    }
}

TEST_CASE("CLI Local Ignore recovery prompt accepts both Rust-defined decisions when reset is available",
          "[scanner][scan-run][local-ignore]") {
    for (const auto& answer : {std::string("p"), std::string("Proceed"), std::string("  P  ")}) {
        std::istringstream input(answer + "\n");
        std::ostringstream output;
        const CliScanRunCancellation cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(true)) ==
                CliLocalIgnoreRecoveryChoice::ProceedWithoutIgnore);
    }

    for (const auto& answer : {std::string("r"), std::string("RESET")}) {
        std::istringstream input(answer + "\n");
        std::ostringstream output;
        const CliScanRunCancellation cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(true)) ==
                CliLocalIgnoreRecoveryChoice::ResetToDefault);
    }

    std::istringstream input("c\n");
    std::ostringstream output;
    const CliScanRunCancellation cancellation(false);
    REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(true)) ==
            CliLocalIgnoreRecoveryChoice::Cancel);
    // The bracketed letter is this frontend's; every word beside it came from the decision list.
    REQUIRE(output.str().find("[P] Proceed Without Ignore - what proceeding does") != std::string::npos);
    REQUIRE(output.str().find("[R] Reset To Default - what resetting does") != std::string::npos);
    REQUIRE(output.str().find("[P/R/C]") != std::string::npos);
}

TEST_CASE("CLI Local Ignore recovery prompt withholds Reset To Default when it cannot succeed",
          "[scanner][scan-run][local-ignore]") {
    SECTION("the option is neither listed nor advertised") {
        std::istringstream input("c\n");
        std::ostringstream output;
        const CliScanRunCancellation cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(false)) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
        const auto printed = output.str();
        REQUIRE(printed.find("[R] Reset To Default") == std::string::npos);
        REQUIRE(printed.find("what resetting does") == std::string::npos);
        REQUIRE(printed.find("[P/R/C]") == std::string::npos);
        REQUIRE(printed.find("[P/C]") != std::string::npos);
        // The remaining decisions are untouched.
        REQUIRE(printed.find("[P] Proceed Without Ignore") != std::string::npos);
        REQUIRE(printed.find("[C] Cancel") != std::string::npos);
        // Why it is gone is Rust's sentence now, printed among the prompt lines above this menu, so
        // the menu says nothing about the absence and this prompt writes no explanation of its own.
        REQUIRE(printed.find("Reset To Default is unavailable") == std::string::npos);
    }

    SECTION("the reset letter is refused if it is entered anyway") {
        // Spending the one-shot continuation on a decision the run already reported it cannot
        // satisfy costs the user the whole scan, so an unlisted letter is rejected like any other
        // unrecognized word rather than honored.
        for (const auto& answer : {std::string("r"), std::string("RESET"), std::string("  reset  ")}) {
            std::istringstream input(answer + "\n" + answer + "\n" + answer + "\n");
            std::ostringstream output;
            const CliScanRunCancellation cancellation(false);
            REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(false)) ==
                    CliLocalIgnoreRecoveryChoice::Cancel);
            REQUIRE(output.str().find("Unrecognized answer. Enter P or C.") != std::string::npos);
            REQUIRE(output.str().find("No usable answer after 3 attempts") != std::string::npos);
        }
    }

    SECTION("the decisions that can succeed still work") {
        std::istringstream proceed_input("p\n");
        std::ostringstream proceed_output;
        const CliScanRunCancellation proceed_cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(proceed_input, proceed_output, proceed_cancellation,
                                                      recovery_decisions(false)) ==
                CliLocalIgnoreRecoveryChoice::ProceedWithoutIgnore);

        std::istringstream cancel_input("cancel\n");
        std::ostringstream cancel_output;
        const CliScanRunCancellation cancel_cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(cancel_input, cancel_output, cancel_cancellation,
                                                      recovery_decisions(false)) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
    }

    SECTION("end of input still cancels without answering") {
        std::istringstream input("");
        std::ostringstream output;
        const CliScanRunCancellation cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(false)) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
        REQUIRE(output.str().find("No answer was available") != std::string::npos);
    }

    SECTION("a prompt offering no decision at all still cancels cleanly") {
        // The shape a broken contract produces. Cancel must stay reachable and must stay the only
        // answer: no decision was offered, so none can be accepted.
        std::istringstream input("p\nr\nc\n");
        std::ostringstream output;
        const CliScanRunCancellation cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, {}) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
        REQUIRE(output.str().find("[C]") != std::string::npos);
        REQUIRE(output.str().find("Unrecognized answer. Enter C.") != std::string::npos);
    }
}

TEST_CASE("CLI Local Ignore recovery prompt never infers Reset To Default", "[scanner][scan-run][local-ignore]") {
    SECTION("end of input cancels instead of answering") {
        std::istringstream input("");
        std::ostringstream output;
        const CliScanRunCancellation cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(true)) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
        REQUIRE(output.str().find("No answer was available") != std::string::npos);
    }

    SECTION("exhausted invalid answers cancel instead of defaulting") {
        std::istringstream input("yes\nreset to default please\n1\nr\n");
        std::ostringstream output;
        const CliScanRunCancellation cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(true)) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
        REQUIRE(output.str().find("No usable answer after 3 attempts") != std::string::npos);
    }

    SECTION("only the advertised P/R/C answers are honored") {
        // `q` is deliberately not a synonym: the offered menu is the whole input surface.
        std::istringstream input("q\nquit\ny\nr\n");
        std::ostringstream output;
        const CliScanRunCancellation cancellation(false);
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(true)) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
        REQUIRE(output.str().find("No usable answer after 3 attempts") != std::string::npos);
    }

    SECTION("cancellation observed before the question consumes no input") {
        std::istringstream input("r\n");
        std::ostringstream output;
        CliScanRunCancellation cancellation(false);
        cancellation.request();
        REQUIRE(read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery_decisions(true)) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
        REQUIRE(output.str().empty());
        std::string unread;
        REQUIRE(static_cast<bool>(std::getline(input, unread)));
        REQUIRE(unread == "r");
    }

    SECTION("cancellation racing the answer overrides an entered reset") {
        std::ostringstream output;
        CliScanRunCancellation cancellation(false);
        CancellingInputBuffer buffer("r\n", cancellation);
        std::istream racing_input(&buffer);
        REQUIRE(read_cli_local_ignore_recovery_choice(racing_input, output, cancellation, recovery_decisions(true)) ==
                CliLocalIgnoreRecoveryChoice::Cancel);
    }
}

TEST_CASE("CLI scan presentation states a resume failure in Rust's words and keeps its code machine-facing",
          "[scanner][scan-run][render]") {
    scanner::ScanRunContractExecutionResult execution{};
    execution.has_resume_error = true;
    execution.resume_error.kind = scanner::ScanRunContractResumeErrorKind::ContinuationConsumed;
    execution.resume_error.code = "scan_run_continuation_consumed";
    execution.resume_error.message = "Crash Log Scan Run continuation was already consumed";
    push_lines(execution.display_lines,
               {text_line("this decision was already applied"), text_line("start again to retry")});

    const auto presentation = present_cli_scan_run_execution(execution, 0.5);
    const auto lines = message_text(presentation.messages);

    REQUIRE(presentation.exit_code == 2);
    REQUIRE(lines == std::vector<std::string>{"this decision was already applied", "start again to retry"});
    // The stable code stays on the DTO for a consumer that matches on it, and stays out of the
    // prose a person reads. Printing it was how a machine identifier used to reach a sentence.
    for (const auto& line : lines) {
        REQUIRE(line.find("scan_run_continuation_consumed") == std::string::npos);
    }
}

TEST_CASE("CLI outcome presentation leads with an observer delivery failure the run reported",
          "[scanner][scan-run][observer-failure]") {
    CliScanRunExecutionOutcome outcome{};
    outcome.execution = execution_with_result(scanner::ScanRunContractStatus::Cancelled);
    outcome.execution.has_observer_delivery_failure = true;
    outcome.execution.observer_delivery_failure_message = "the progress view broke";
    push_lines(outcome.execution.observer_delivery_failure_display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Warning,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "unreal delivery warning")})});
    push_lines(outcome.execution.display_lines, {text_line("the run was cancelled")});

    const auto direct = present_cli_scan_run_execution(outcome.execution, 0.5);
    const auto presentation = present_cli_scan_run_outcome(outcome, 0.5);
    const auto lines = message_text(presentation.messages);

    // The fact comes from the run result, not from the CLI's own observer. It is a warning on
    // stderr ahead of the run's own account, and it leaves the exit code to the run's status.
    REQUIRE(presentation.exit_code == direct.exit_code);
    REQUIRE(presentation.messages.size() == direct.messages.size() + 1);
    REQUIRE(presentation.messages[0].error);
    REQUIRE(lines[0] == "unreal delivery warning");
    REQUIRE(lines.back() == "the run was cancelled");
}

TEST_CASE("CLI outcome presentation is unchanged when every event was delivered",
          "[scanner][scan-run][local-ignore]") {
    CliScanRunExecutionOutcome outcome{};
    outcome.execution = execution_with_result(scanner::ScanRunContractStatus::Completed);
    outcome.execution.result.total = 1;
    outcome.execution.result.succeeded = 1;
    outcome.local_ignore_recovery_settled = true;
    outcome.settled_decision = scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore;

    const auto direct = present_cli_scan_run_execution(outcome.execution, 1.0);
    const auto via_outcome = present_cli_scan_run_outcome(outcome, 1.0);

    REQUIRE(via_outcome.exit_code == direct.exit_code);
    REQUIRE(message_text(via_outcome.messages) == message_text(direct.messages));
}

TEST_CASE("CLI scan presentation keeps one failure diagnostic on one stream",
          "[scanner][scan-run][local-ignore][render]") {
    // The detail lines of a failure are neutral facts about it, so Rust marks most of them Info.
    // Routing them by severity would put "failed during discovery" on stderr and the path it failed
    // on into stdout, and redirecting stdout would separate the two.
    scanner::ScanRunContractExecutionResult execution{};
    execution.has_resume_error = true;
    execution.resume_error.kind = scanner::ScanRunContractResumeErrorKind::LocalIgnoreResetConflict;
    execution.resume_error.code = "scan_run_local_ignore_reset_conflict";
    push_lines(execution.display_lines,
               {display_line(scanner::ScanRunDisplaySeverity::Failure,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "the reset conflicted")}),
                display_line(scanner::ScanRunDisplaySeverity::Info,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "Expected sha256"),
                              segment(scanner::ScanRunDisplaySegmentKind::Emphasis, "expected-hash")}),
                display_line(scanner::ScanRunDisplaySeverity::Notice,
                             {segment(scanner::ScanRunDisplaySegmentKind::Text, "nothing was replaced")})});

    const auto presentation = present_cli_scan_run_execution(execution, 0.5);

    REQUIRE(presentation.exit_code == 2);
    REQUIRE(message_text(presentation.messages) ==
            std::vector<std::string>{"the reset conflicted", "Expected sha256 expected-hash",
                                     "nothing was replaced"});
    for (const auto& message : presentation.messages) {
        REQUIRE(message.error);
    }
}

TEST_CASE("CLI scan presentation never reorders the lines Rust rendered", "[scanner][scan-run][render]") {
    // An adapter may reorder, group, or omit whole lines; this one keeps Rust's order for the block
    // it renders, so per-log outcomes still arrive in discovery order without the CLI sorting them.
    auto execution = execution_with_result(scanner::ScanRunContractStatus::Completed);
    execution.result.total = 3;
    execution.result.succeeded = 3;
    push_lines(execution.display_lines,
               {text_line("z-first.log"), text_line("a-second.log"), text_line("m-third.log")});

    const auto lines = message_text(present_cli_scan_run_execution(execution, 1.0).messages);

    REQUIRE(lines[0] == "z-first.log");
    REQUIRE(lines[1] == "a-second.log");
    REQUIRE(lines[2] == "m-third.log");
}

TEST_CASE("CLI completed summary reports only what this process measured", "[scanner][scan-run]") {
    // Scanned, failed, and not-started totals are stated by Rust in the lines above. What remains
    // here is the two aggregates over per-log outcomes and the two facts derived from a clock the
    // contract does not carry, so the CLI is not writing a second account of the same run.
    auto execution = execution_with_result(scanner::ScanRunContractStatus::Completed);
    execution.result.total = 2;
    execution.result.succeeded = 2;

    auto reported = log_result(0, "C:/one.log", scanner::ScanRunContractLogDisposition::Succeeded);
    reported.has_autoscan_report = true;
    reported.autoscan_report = "C:/one-AUTOSCAN.md";
    reported.moved_to_unsolved_logs = true;
    execution.result.logs.push_back(std::move(reported));
    execution.result.logs.push_back(log_result(1, "C:/two.log", scanner::ScanRunContractLogDisposition::Succeeded));

    const auto presentation = present_cli_scan_run_execution(execution, 2.0);
    const auto lines = message_text(presentation.messages);

    REQUIRE(presentation.exit_code == 0);
    REQUIRE(lines == std::vector<std::string>{"Scan Complete", "  Reports: 1 written", "  Unsolved: 1 moved",
                                              "  Duration: 2.00s", "  Speed: 1.0 logs/sec"});
}

TEST_CASE("A real Crash Log Scan Run reaches the CLI already carrying what it says",
          "[scanner][scan-run][render]") {
    // The fixtures above hand-build envelopes, which is what lets them assert rendering without
    // pinning wording. This one runs the real contract, so it is what proves the display lines are
    // actually populated on the way across rather than merely rendered correctly once present.
    const EmptyInstallationRoot root;
    const auto request = root.launch(CliArgs{});
    const auto cancellation = scanner::scan_run_cancellation_new();
    scanner::scan_run_cancellation_cancel(*cancellation);

    const auto execution = execute_result(*request, *cancellation, nullptr);

    REQUIRE(execution.has_result);
    REQUIRE_FALSE(execution.display_lines.empty());
    REQUIRE_FALSE(execution.display_lines[0].plain_text.empty());
    REQUIRE_FALSE(execution.headline.empty());
    const auto presentation = present_cli_scan_run_execution(execution, 0.1);
    REQUIRE_FALSE(presentation.messages.empty());
    REQUIRE(presentation.messages[0].text == std::string(execution.display_lines[0].plain_text));
}

TEST_CASE("CLI progress consumes bridge progress_percent across phases while keeping durable stdout quiet",
          "[scanner][scan-run][progress]") {
    ProgressDisplay progress(2, "Fallout4");

    auto make_event = [](scanner::ScanRunContractEventKind kind, scanner::ScanRunContractProgressPhase phase,
                         std::size_t index, std::size_t completed, std::size_t total, double percent,
                         scanner::ScanRunContractLogDisposition disposition =
                             scanner::ScanRunContractLogDisposition::Succeeded) {
        scanner::ScanRunContractEvent event{};
        event.kind = kind;
        event.phase = phase;
        event.discovery_index = index;
        event.completed = completed;
        event.total = total;
        event.crash_log = "C:/Crash Logs/crash-slow.log";
        event.disposition = disposition;
        event.progress_percent = percent;
        push_lines(event.display_lines, {text_line("live event line")});
        return event;
    };

    const auto queued =
        make_event(scanner::ScanRunContractEventKind::LogQueued, scanner::ScanRunContractProgressPhase::Setup, 0, 0, 2,
                   0.0);
    REQUIRE(describe_cli_scan_run_event(queued).empty());
    apply_cli_scan_run_progress_event(progress, queued);
    REQUIRE(progress.progress_percent() == 0.0);
    REQUIRE(progress.completed() == 0);

    const auto started =
        make_event(scanner::ScanRunContractEventKind::LogStarted, scanner::ScanRunContractProgressPhase::Setup, 0, 0, 2,
                   4.0);
    REQUIRE_FALSE(describe_cli_scan_run_event(started).empty());
    apply_cli_scan_run_progress_event(progress, started);
    REQUIRE(progress.progress_percent() == 4.0);
    REQUIRE(progress.completed() == 0);

    for (const auto& [phase, percent] : std::vector<std::pair<scanner::ScanRunContractProgressPhase, double>>{
             {scanner::ScanRunContractProgressPhase::Setup, 7.5},
             {scanner::ScanRunContractProgressPhase::Parse, 20.0},
             {scanner::ScanRunContractProgressPhase::Analyze, 41.0},
             {scanner::ScanRunContractProgressPhase::Finalize, 47.5},
         }) {
        const auto phase_event =
            make_event(scanner::ScanRunContractEventKind::LogPhase, phase, 0, 0, 2, percent);
        REQUIRE(describe_cli_scan_run_event(phase_event).empty());
        apply_cli_scan_run_progress_event(progress, phase_event);
        REQUIRE(progress.progress_percent() == percent);
        REQUIRE(progress.completed() == 0);
        REQUIRE(progress.format_bar_line(1.0).find("(0/2)") != std::string::npos);
    }

    const auto finished_first =
        make_event(scanner::ScanRunContractEventKind::LogFinished, scanner::ScanRunContractProgressPhase::Finalize, 0,
                   1, 2, 50.0);
    REQUIRE_FALSE(describe_cli_scan_run_event(finished_first).empty());
    apply_cli_scan_run_progress_event(progress, finished_first);
    REQUIRE(progress.progress_percent() == 50.0);
    REQUIRE(progress.completed() == 1);
    REQUIRE(progress.errors() == 0);
    REQUIRE(progress.format_bar_line(2.0).find(" 50% (1/2)") != std::string::npos);

    const auto finished_failed =
        make_event(scanner::ScanRunContractEventKind::LogFinished, scanner::ScanRunContractProgressPhase::Finalize, 1,
                   2, 2, 100.0, scanner::ScanRunContractLogDisposition::Failed);
    apply_cli_scan_run_progress_event(progress, finished_failed);
    REQUIRE(progress.progress_percent() == 100.0);
    REQUIRE(progress.completed() == 2);
    REQUIRE(progress.errors() == 1);
    REQUIRE(progress.format_bar_line(3.0).find("100% (2/2)") != std::string::npos);
}
