// SPDX-License-Identifier: MIT
//
// Native round-trip tests for the final Crash Log Scan Run CXX contract.
// Invoke through `classic-cli/build_cli.ps1 -Test`; the wrapper owns the
// vcpkg, MSVC, generated-header, and Rust bridge setup.

#include <catch2/catch_test_macros.hpp>

#include "classic_cxx_bridge/scanner.h"
#include "scan_run_cli.h"
#include "scan_run_fixture_config.h"

#include <array>
#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <functional>
#include <iterator>
#include <memory>
#include <optional>
#include <set>
#include <sstream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <system_error>
#include <thread>
#include <vector>

namespace {

namespace fs = std::filesystem;
namespace scanner = classic::scanner;
namespace fixture = classic::scan_run_fixture;

/// Executes an opaque bridge operation and moves out its typed terminal envelope.
scanner::ScanRunContractExecutionResult execute_result(
    const scanner::ScanRunRequest& request, const scanner::ScanRunCancellation& cancellation,
    const scanner::ScanRunObserver* observer,
    scanner::ScanRunObserverFailurePolicy policy = scanner::ScanRunObserverFailurePolicy::ContinueRun) {
    auto operation = scanner::scan_run_contract_execute(request, cancellation, observer, policy);
    return scanner::scan_run_contract_execution_take_result(*operation);
}

const fs::path SHARED_FIXTURE_ROOT = fs::path(CLASSIC_REPO_ROOT) / "tests" / "fixtures" / "crash_log_scan_run";

/// Owns an isolated directory and removes it after a bridge test finishes.
class TemporaryDirectory final {
public:
    /// Creates a unique directory beneath the platform temporary directory.
    TemporaryDirectory() {
        const auto suffix = std::to_string(std::chrono::steady_clock::now().time_since_epoch().count());
        path_ = fs::temp_directory_path() / ("classic-scan-run-contract-" + suffix);
        fs::create_directories(path_);
    }

    /// Removes all test artifacts without allowing cleanup errors to escape.
    ~TemporaryDirectory() {
        std::error_code error;
        fs::remove_all(path_, error);
    }

    TemporaryDirectory(const TemporaryDirectory&) = delete;
    TemporaryDirectory& operator=(const TemporaryDirectory&) = delete;

    /// Returns the directory retained for this test's lifetime.
    [[nodiscard]] const fs::path& path() const noexcept { return path_; }

private:
    fs::path path_;
};

/// Models an adapter whose every delivery fails, reported by return value rather than by
/// throwing across CXX. It never touches cancellation: that is the policy's job now.
class FailingObserver final : public scanner::ScanRunObserver {
public:
    /// Records the delivery attempt and reports it failed.
    scanner::ScanRunObserverDelivery on_scan_run_event(const scanner::ScanRunContractEvent& event) const noexcept override {
        event_kind_ = event.kind;
        event_count_ += 1;
        return {true, "simulated progress view failure"};
    }

    /// Returns the kind of the last event delivery attempted.
    [[nodiscard]] scanner::ScanRunContractEventKind event_kind() const noexcept { return event_kind_; }

    /// Returns the number of serialized callback deliveries.
    [[nodiscard]] std::size_t event_count() const noexcept { return event_count_; }

private:
    mutable scanner::ScanRunContractEventKind event_kind_ = scanner::ScanRunContractEventKind::DiscoveryCompleted;
    mutable std::size_t event_count_ = 0;
};

/// Copies the immutable shared YAML corpus into one isolated execution root.
void copy_shared_yaml_tree(const fs::path& root) {
    const auto database = root / "CLASSIC Data" / "databases";
    fs::create_directories(database);
    fs::copy_file(SHARED_FIXTURE_ROOT / "CLASSIC Data" / "CLASSIC Ignore.yaml",
                  root / "CLASSIC Data" / "CLASSIC Ignore.yaml");
    fs::copy_file(SHARED_FIXTURE_ROOT / "CLASSIC Data" / "databases" / "CLASSIC Main.yaml",
                  database / "CLASSIC Main.yaml");
    fs::copy_file(SHARED_FIXTURE_ROOT / "CLASSIC Data" / "databases" / "CLASSIC Fallout4.yaml",
                  database / "CLASSIC Fallout4.yaml");
}

/// Materializes one named Crash Log from the shared valid-log template.
fs::path copy_shared_log(const fs::path& root, const fs::path& relative) {
    const auto destination = root / relative;
    fs::create_directories(destination.parent_path());
    fs::copy_file(SHARED_FIXTURE_ROOT / "valid-crash.log", destination);
    return destination;
}

/// Reads one generated report or retained YAML file as exact binary bytes.
std::string read_file_bytes(const fs::path& path) {
    std::ifstream input(path, std::ios::binary);
    if (!input) {
        throw std::runtime_error("cannot read fixture output: " + path.string());
    }
    return {std::istreambuf_iterator<char>(input), std::istreambuf_iterator<char>()};
}

/// Converts a generated CXX string into the native filesystem representation.
fs::path native_path(const rust::String& value) {
    return fs::path(std::string(value));
}

/// Returns one manifest-relative, slash-normalized path from a generated CXX string.
std::string relative_path(const fs::path& root, const rust::String& value) {
    return fs::relative(native_path(value), root).generic_string();
}

/// Converts a typed discovery source to the stable manifest identifier.
std::string_view source_name(scanner::ScanRunContractDiscoverySource source) {
    switch (source) {
    case scanner::ScanRunContractDiscoverySource::Standard:
        return "standard";
    case scanner::ScanRunContractDiscoverySource::Targeted:
        return "targeted";
    }
    return "unknown";
}

/// Converts a typed log disposition to the stable manifest identifier.
std::string_view disposition_name(scanner::ScanRunContractLogDisposition disposition) {
    switch (disposition) {
    case scanner::ScanRunContractLogDisposition::Succeeded:
        return "succeeded";
    case scanner::ScanRunContractLogDisposition::Failed:
        return "failed";
    case scanner::ScanRunContractLogDisposition::Unsolved:
        return "unsolved";
    case scanner::ScanRunContractLogDisposition::CancelledBeforeStart:
        return "cancelled_before_start";
    }
    return "unknown";
}

/// Records serialized public CXX events without controlling core execution.
class RecordingObserver final : public scanner::ScanRunObserver {
public:
    /// Retains the stable event kind in callback order.
    scanner::ScanRunObserverDelivery on_scan_run_event(const scanner::ScanRunContractEvent& event) const noexcept override {
        if (count_ < kinds_.size()) {
            kinds_[count_++] = event.kind;
        }
        return {};
    }

    /// Returns the stable set of event variants observed by this adapter.
    [[nodiscard]] std::set<scanner::ScanRunContractEventKind> kinds() const {
        return {kinds_.begin(), kinds_.begin() + static_cast<std::ptrdiff_t>(count_)};
    }

    /// Returns how many callbacks were retained without allocating in the observer.
    [[nodiscard]] std::size_t count() const noexcept { return count_; }

private:
    mutable std::array<scanner::ScanRunContractEventKind, 64> kinds_{};
    mutable std::size_t count_ = 0;
};

/// Retains cancellation-boundary facts and cancels at one selected public event.
class BoundaryCancellingObserver final : public scanner::ScanRunObserver {
public:
    /// Selects an event kind and, optionally, one discovery index as the safe seam.
    BoundaryCancellingObserver(const scanner::ScanRunCancellation& cancellation,
                               scanner::ScanRunContractEventKind trigger, bool has_trigger_index = false,
                               std::size_t trigger_index = 0) noexcept
        : cancellation_(cancellation)
        , trigger_(trigger)
        , has_trigger_index_(has_trigger_index)
        , trigger_index_(trigger_index) {}

    /// Records only trivial event facts before requesting monotonic cancellation.
    scanner::ScanRunObserverDelivery on_scan_run_event(const scanner::ScanRunContractEvent& event) const noexcept override {
        if (count_ < events_.size()) {
            events_[count_++] = EventSnapshot{event.kind, event.discovery_index, event.disposition};
        }
        if (!triggered_ && event.kind == trigger_ && (!has_trigger_index_ || event.discovery_index == trigger_index_)) {
            triggered_ = true;
            scanner::scan_run_cancellation_cancel(cancellation_);
        }
        return {};
    }

    /// Returns whether the configured cancellation boundary was observed.
    [[nodiscard]] bool triggered() const noexcept { return triggered_; }

    /// Counts retained callbacks of one stable event kind.
    [[nodiscard]] std::size_t count(scanner::ScanRunContractEventKind kind) const noexcept {
        std::size_t matches = 0;
        for (std::size_t index = 0; index < count_; ++index) {
            matches += events_[index].kind == kind ? 1U : 0U;
        }
        return matches;
    }

    /// Returns discovery indices retained for one stable event kind.
    [[nodiscard]] std::vector<std::size_t> discovery_indices(scanner::ScanRunContractEventKind kind) const {
        std::vector<std::size_t> indices;
        for (std::size_t index = 0; index < count_; ++index) {
            if (events_[index].kind == kind) {
                indices.push_back(events_[index].discovery_index);
            }
        }
        return indices;
    }

    /// Returns terminal dispositions retained for one stable event kind.
    [[nodiscard]] std::vector<scanner::ScanRunContractLogDisposition>
    dispositions(scanner::ScanRunContractEventKind kind) const {
        std::vector<scanner::ScanRunContractLogDisposition> dispositions;
        for (std::size_t index = 0; index < count_; ++index) {
            if (events_[index].kind == kind) {
                dispositions.push_back(events_[index].disposition);
            }
        }
        return dispositions;
    }

private:
    struct EventSnapshot {
        scanner::ScanRunContractEventKind kind{};
        std::size_t discovery_index = 0;
        scanner::ScanRunContractLogDisposition disposition{};
    };

    const scanner::ScanRunCancellation& cancellation_;
    scanner::ScanRunContractEventKind trigger_;
    bool has_trigger_index_;
    std::size_t trigger_index_;
    mutable std::array<EventSnapshot, 64> events_{};
    mutable std::size_t count_ = 0;
    mutable bool triggered_ = false;
};

/// Launches `args` through the CLI's Crash Log Scan Launch seam and returns the executable request.
///
/// Every request comes from the launch, as in production: the bridge exports no request
/// constructors (#309). A fixture root with no User Settings document launches with Rust's
/// defaults: managed Fallout 4, automatic game version, no FCX Mode, and Unsolved Logs left in
/// place.
rust::Box<scanner::ScanRunRequest> cli_launch_request(const CliArgs& args, const std::string& root) {
    auto launch = launch_cli_scan_run(args, root);
    if (!launch.has_value() || scanner::scan_run_launch_error(**launch).has_error) {
        throw std::runtime_error("CLI could not launch the fixture Crash Log Scan Run");
    }
    return scanner::scan_run_launch_request(**launch);
}

/// Launches a Targeted request for exactly `source.inputs` with the launch's defaults.
///
/// `max_concurrent` becomes an explicit concurrency override when supplied; otherwise Rust
/// selects adaptive concurrency.
rust::Box<scanner::ScanRunRequest> launch_targeted_request(const fs::path& root,
                                                           const scanner::ScanRunTargetedSourceDto& source,
                                                           std::optional<std::size_t> max_concurrent = std::nullopt) {
    CliArgs args{};
    for (const auto& input : source.inputs) {
        args.input_paths.emplace_back(input);
    }
    if (max_concurrent.has_value()) {
        args.max_concurrent = static_cast<std::uint32_t>(*max_concurrent);
        args.max_concurrent_was_explicit = true;
    }
    return cli_launch_request(args, root.string());
}

/// Flattens CLI presentation lines so tests can assert on retained text and its order.
std::vector<std::string> message_text(const std::vector<CliScanRunMessage>& messages) {
    std::vector<std::string> lines;
    lines.reserve(messages.size());
    for (const auto& message : messages) {
        lines.push_back(message.text);
    }
    return lines;
}

/// Returns the first presentation line index containing `needle`, or the line count when absent.
std::size_t line_index(const std::vector<std::string>& lines, std::string_view needle) {
    for (std::size_t index = 0; index < lines.size(); ++index) {
        if (lines[index].find(needle) != std::string::npos) {
            return index;
        }
    }
    return lines.size();
}

/// Overwrites Local Ignore YAML Data with the shared malformed fixture bytes.
void malform_local_ignore(const fs::path& root) {
    std::ofstream malformed(root / "CLASSIC Data" / "CLASSIC Ignore.yaml", std::ios::binary | std::ios::trunc);
    malformed << fixture::MALFORMED_LOCAL_IGNORE;
}

/// Records every recovery prompt invocation and answers with one fixed choice.
class RecordingRecoveryPrompt final {
public:
    /// Selects the choice this prompt returns for every invocation.
    explicit RecordingRecoveryPrompt(CliLocalIgnoreRecoveryChoice choice) noexcept
        : choice_(choice) {}

    /// Retains the offered recovery presentation and answers with the configured choice.
    CliLocalIgnoreRecoveryChoice operator()(const CliLocalIgnoreRecoveryPresentation& recovery) {
        invocations_ += 1;
        details_ = message_text(recovery.details);
        decisions_ = recovery.decisions;
        return choice_;
    }

    /// Returns how many times the run asked for an explicit decision.
    [[nodiscard]] std::size_t invocations() const noexcept { return invocations_; }

    /// Returns the recovery facts presented with the most recent question.
    [[nodiscard]] const std::vector<std::string>& details() const noexcept { return details_; }

    /// Returns every decision the most recent question described, available or not.
    [[nodiscard]] const std::vector<CliLocalIgnoreRecoveryDecisionOption>& decisions() const noexcept {
        return decisions_;
    }

    /// Returns whether the most recent question offered one decision as one this run can honor.
    ///
    /// Reads the availability attached to the decision itself, which is the whole point of the
    /// shape: a caller asking this question cannot answer it from anything but the decision.
    [[nodiscard]] bool offered(scanner::ScanRunLocalIgnoreRecoveryDecision decision) const noexcept {
        for (const auto& option : decisions_) {
            if (option.decision == decision) {
                return option.available;
            }
        }
        return false;
    }

private:
    CliLocalIgnoreRecoveryChoice choice_;
    std::size_t invocations_ = 0;
    std::vector<std::string> details_;
    std::vector<CliLocalIgnoreRecoveryDecisionOption> decisions_;
};

/// Builds the bridge's optional-decision settlement; `decision` is read only with `has_decision`.
scanner::ScanRunLocalIgnoreRecoverySettlement settlement_of(
    std::optional<scanner::ScanRunLocalIgnoreRecoveryDecision> decision) {
    scanner::ScanRunLocalIgnoreRecoverySettlement settlement{};
    settlement.has_decision = decision.has_value();
    settlement.decision = decision.value_or(scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore);
    return settlement;
}

/// Settles one pending recovery under the continue policy and returns its envelope.
///
/// Settling is the only way to answer a paused run; the separate resume and abandon entry points
/// were removed (ADR-0009). `observer` may be null.
scanner::ScanRunContractExecutionResult settle_pending(
    const scanner::ScanRunPendingRecovery& pending,
    std::optional<scanner::ScanRunLocalIgnoreRecoveryDecision> decision,
    const scanner::ScanRunObserver* observer = nullptr) {
    return scanner::scan_run_pending_recovery_settle(pending, settlement_of(decision), observer,
                                                     scanner::ScanRunObserverFailurePolicy::ContinueRun);
}

} // namespace

TEST_CASE("CXX executes the shared Standard fixture with Rust-owned facts", "[bridge][scan-run][parity]") {
    // shared Standard fixture
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    for (const auto log : fixture::STANDARD_LOGS) {
        copy_shared_log(temporary.path(), log);
    }
    fs::create_directories(temporary.path() / "Documents");

    // The Standard base folder is always the Installation Root; the documents root is the
    // saved Game Setup folder, so discovery never reaches the host's real Documents folder.
    {
        std::ofstream settings(temporary.path() / "CLASSIC Settings.yaml", std::ios::binary);
        settings << "schema_version: \"1.0\"\n"
                    "CLASSIC_Settings:\n"
                    "  Managed Game: Fallout 4\n"
                    "  Move Unsolved Logs: false\n"
                    "  Documents Folder Path: '"
                 << (temporary.path() / "Documents").generic_string() << "'\n";
    }
    CliArgs args{};
    args.max_concurrent = static_cast<std::uint32_t>(fixture::STANDARD_MAX_CONCURRENT);
    args.max_concurrent_was_explicit = true;
    const auto request = cli_launch_request(args, temporary.path().string());
    const auto cancellation = scanner::scan_run_cancellation_new();
    const RecordingObserver observer;

    const auto execution = execute_result(*request, *cancellation, &observer);

    INFO("scan-run error: " << std::string(execution.error.message));
    REQUIRE(execution.has_result);
    REQUIRE_FALSE(execution.has_error);
    REQUIRE(execution.result.status == scanner::ScanRunContractStatus::Completed);
    REQUIRE(execution.result.has_installed_yaml_data);
    REQUIRE(execution.result.installed_yaml_data.main.role == scanner::ScanRunInstalledYamlDataRole::Main);
    REQUIRE(execution.result.installed_yaml_data.game_file.role == scanner::ScanRunInstalledYamlDataRole::Game);
    REQUIRE(execution.result.installed_yaml_data.local_ignore_state ==
            scanner::ScanRunLocalIgnoreYamlDataState::Existing);
    REQUIRE(source_name(execution.result.discovery.source) == fixture::STANDARD_SOURCE);
    REQUIRE(execution.result.discovery.accepted_logs.size() == fixture::STANDARD_LOGS.size());
    for (std::size_t index = 0; index < fixture::STANDARD_LOGS.size(); ++index) {
        REQUIRE(relative_path(temporary.path(), execution.result.discovery.accepted_logs[index]) ==
                fixture::STANDARD_LOGS[index]);
    }
    REQUIRE(execution.result.has_effective_concurrency);
    REQUIRE(execution.result.effective_concurrency == fixture::STANDARD_EFFECTIVE_CONCURRENCY);
    REQUIRE(execution.result.logs.size() == fixture::STANDARD_LOGS.size());
    for (std::size_t index = 0; index < execution.result.logs.size(); ++index) {
        const auto& log = execution.result.logs[index];
        REQUIRE(relative_path(temporary.path(), log.crash_log) == fixture::STANDARD_LOGS[index]);
        REQUIRE(log.discovery_index == fixture::STANDARD_DISCOVERY_ORDER[index]);
        REQUIRE(disposition_name(log.disposition) == fixture::STANDARD_DISPOSITIONS[index]);
        REQUIRE(log.has_autoscan_report);
        const auto report = native_path(log.autoscan_report);
        REQUIRE(report.generic_string().ends_with(fixture::STANDARD_ARTIFACT_SUFFIX));
        REQUIRE(fs::is_regular_file(report));
    }
    const std::set expected_event_kinds{
        scanner::ScanRunContractEventKind::DiscoveryCompleted,
        scanner::ScanRunContractEventKind::EffectiveConcurrencySelected,
        scanner::ScanRunContractEventKind::LogQueued,
        scanner::ScanRunContractEventKind::LogStarted,
        scanner::ScanRunContractEventKind::LogPhase,
        scanner::ScanRunContractEventKind::LogFinished,
    };
    REQUIRE(observer.kinds() == expected_event_kinds);
}

TEST_CASE("CXX executes the shared Targeted fixture without Unsolved Logs movement", "[bridge][scan-run][parity]") {
    // shared Targeted fixture
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    for (const auto accepted : fixture::TARGETED_ACCEPTED) {
        copy_shared_log(temporary.path(), accepted);
    }

    scanner::ScanRunTargetedSourceDto source{};
    for (const auto input : fixture::TARGETED_INPUTS) {
        source.inputs.push_back((temporary.path() / input).string());
    }
    const auto request = launch_targeted_request(temporary.path(), source, fixture::TARGETED_MAX_CONCURRENT);

    const auto execution = execute_result(*request, *scanner::scan_run_cancellation_new(), nullptr);

    INFO("scan-run error: " << std::string(execution.error.message));
    REQUIRE(execution.has_result);
    REQUIRE_FALSE(execution.has_error);
    REQUIRE(source_name(execution.result.discovery.source) == fixture::TARGETED_SOURCE);
    REQUIRE(execution.result.discovery.accepted_logs.size() == fixture::TARGETED_ACCEPTED.size());
    for (std::size_t index = 0; index < fixture::TARGETED_ACCEPTED.size(); ++index) {
        REQUIRE(relative_path(temporary.path(), execution.result.discovery.accepted_logs[index]) ==
                fixture::TARGETED_ACCEPTED[index]);
    }
    REQUIRE(execution.result.discovery.rejected_inputs.size() == fixture::TARGETED_REJECTED.size());
    REQUIRE(relative_path(temporary.path(), execution.result.discovery.rejected_inputs[0].path) ==
            fixture::TARGETED_REJECTED[0]);
    REQUIRE(execution.result.effective_concurrency == fixture::TARGETED_EFFECTIVE_CONCURRENCY);
    REQUIRE(execution.result.logs.size() == fixture::TARGETED_ACCEPTED.size());
    for (std::size_t index = 0; index < execution.result.logs.size(); ++index) {
        const auto& log = execution.result.logs[index];
        REQUIRE(relative_path(temporary.path(), log.crash_log) == fixture::TARGETED_ACCEPTED[index]);
        REQUIRE(log.discovery_index == fixture::TARGETED_DISCOVERY_ORDER[index]);
        REQUIRE(disposition_name(log.disposition) == fixture::TARGETED_DISPOSITIONS[index]);
        REQUIRE(log.has_autoscan_report);
        const auto report = native_path(log.autoscan_report);
        REQUIRE(report.generic_string().ends_with(fixture::TARGETED_ARTIFACT_SUFFIX));
        REQUIRE(fs::is_regular_file(report));
        REQUIRE_FALSE(log.moved_to_unsolved_logs);
    }
    REQUIRE(fixture::TARGETED_UNSOLVED_ARTIFACT_COUNT == 0);
    REQUIRE_FALSE(fs::exists(temporary.path() / "Unsolved Logs"));
}

TEST_CASE("CXX final result preserves generated Local Ignore metadata and diagnostics", "[bridge][scan-run][parity]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    fs::remove(temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml");
    const auto crash_log = copy_shared_log(temporary.path(), "crash-generated-ignore.log");
    scanner::ScanRunTargetedSourceDto source{};
    source.inputs.push_back(crash_log.string());
    const auto request = launch_targeted_request(temporary.path(), source);

    const auto execution = execute_result(*request, *scanner::scan_run_cancellation_new(), nullptr);

    INFO("scan-run error: " << std::string(execution.error.message));
    REQUIRE(execution.has_result);
    REQUIRE_FALSE(execution.has_error);
    REQUIRE(execution.result.has_installed_yaml_data);
    REQUIRE(execution.result.installed_yaml_data.local_ignore_state ==
            scanner::ScanRunLocalIgnoreYamlDataState::Generated);
    REQUIRE(execution.result.installed_yaml_data.local_ignore_identity.byte_len > 0);
    bool saw_generation = false;
    for (const auto& diagnostic : execution.result.installed_yaml_data.diagnostics) {
        saw_generation = saw_generation ||
                         diagnostic.kind == scanner::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreGenerated;
    }
    REQUIRE(saw_generation);
}

TEST_CASE("CXX shared Local Ignore recovery retains snapshots and rejects replay", "[bridge][scan-run][parity]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    const auto crash_log = copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT);
    scanner::ScanRunTargetedSourceDto source{};
    source.inputs.push_back(crash_log.string());
    const auto request = launch_targeted_request(temporary.path(), source);

    const auto baseline = execute_result(*request, *scanner::scan_run_cancellation_new(), nullptr);
    REQUIRE(baseline.has_result);
    REQUIRE(baseline.result.status == scanner::ScanRunContractStatus::Completed);
    const auto baseline_report = read_file_bytes(native_path(baseline.result.logs[0].autoscan_report));
    const auto ignore_path = temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    {
        std::ofstream malformed(ignore_path, std::ios::binary | std::ios::trunc);
        malformed << fixture::MALFORMED_LOCAL_IGNORE;
    }

    auto initial_operation = scanner::scan_run_contract_execute(
        *request, *scanner::scan_run_cancellation_new(), nullptr,
        scanner::ScanRunObserverFailurePolicy::ContinueRun);
    REQUIRE(scanner::scan_run_contract_execution_has_pending_recovery(*initial_operation));
    const auto initial = scanner::scan_run_contract_execution_take_result(*initial_operation);
    REQUIRE(initial.has_result);
    REQUIRE(initial.result.status == scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
    REQUIRE(initial.result.installed_yaml_data.local_ignore_state ==
            scanner::ScanRunLocalIgnoreYamlDataState::RecoveryRequired);
    REQUIRE(initial.result.discovery.accepted_logs.size() == 1);
    const auto retained_log = std::string(initial.result.discovery.accepted_logs[0]);
    const auto retained_main_sha = std::string(initial.result.installed_yaml_data.main.sha256);
    const auto retained_game_sha = std::string(initial.result.installed_yaml_data.game_file.sha256);
    auto pending = scanner::scan_run_contract_execution_take_pending_recovery(*initial_operation);

    {
        std::ofstream changed(temporary.path() / "CLASSIC Data" / "databases" / "CLASSIC Main.yaml",
                              std::ios::binary | std::ios::trunc);
        changed << "invalid: [unterminated";
    }
    const RecordingObserver observer;
    const auto resumed =
        settle_pending(*pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore, &observer);

    REQUIRE(resumed.has_result);
    REQUIRE(resumed.result.status == scanner::ScanRunContractStatus::Completed);
    REQUIRE(std::string(resumed.result.discovery.accepted_logs[0]) == retained_log);
    REQUIRE(std::string(resumed.result.installed_yaml_data.main.sha256) == retained_main_sha);
    REQUIRE(std::string(resumed.result.installed_yaml_data.game_file.sha256) == retained_game_sha);
    REQUIRE(resumed.result.installed_yaml_data.local_ignore_state ==
            scanner::ScanRunLocalIgnoreYamlDataState::ProceedWithoutIgnore);
    REQUIRE_FALSE(observer.kinds().contains(scanner::ScanRunContractEventKind::DiscoveryCompleted));
    REQUIRE(read_file_bytes(native_path(resumed.result.logs[0].autoscan_report)) == baseline_report);
    REQUIRE(read_file_bytes(ignore_path) == fixture::MALFORMED_LOCAL_IGNORE);

    const auto replay = settle_pending(*pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore);
    REQUIRE_FALSE(replay.has_result);
    REQUIRE_FALSE(replay.has_error);
    REQUIRE(replay.has_resume_error);
    REQUIRE(replay.resume_error.kind == scanner::ScanRunContractResumeErrorKind::ContinuationConsumed);
    REQUIRE(std::string(replay.resume_error.code) == "scan_run_continuation_consumed");
}

TEST_CASE("CXX Reset To Default exposes durable metadata and typed failures", "[bridge][scan-run][parity]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    const auto crash_log = copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT);
    scanner::ScanRunTargetedSourceDto source{};
    source.inputs.push_back(crash_log.string());
    const auto request = launch_targeted_request(temporary.path(), source);
    const auto baseline = execute_result(*request, *scanner::scan_run_cancellation_new(), nullptr);
    const auto baseline_report = read_file_bytes(native_path(baseline.result.logs[0].autoscan_report));
    const auto ignore_path = temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    {
        std::ofstream malformed(ignore_path, std::ios::binary | std::ios::trunc);
        malformed << fixture::MALFORMED_LOCAL_IGNORE;
    }
    auto initial_operation = scanner::scan_run_contract_execute(
        *request, *scanner::scan_run_cancellation_new(), nullptr,
        scanner::ScanRunObserverFailurePolicy::ContinueRun);
    const auto initial = scanner::scan_run_contract_execution_take_result(*initial_operation);
    REQUIRE(initial.has_result);
    const auto retained_main_sha = std::string(initial.result.installed_yaml_data.main.sha256);
    const auto retained_game_sha = std::string(initial.result.installed_yaml_data.game_file.sha256);
    auto pending = scanner::scan_run_contract_execution_take_pending_recovery(*initial_operation);

    {
        std::ofstream changed_main(
            temporary.path() / "CLASSIC Data" / "databases" / "CLASSIC Main.yaml",
            std::ios::binary | std::ios::trunc);
        changed_main << "invalid: [unterminated";
        std::ofstream changed_game(
            temporary.path() / "CLASSIC Data" / "databases" / "CLASSIC Fallout4.yaml",
            std::ios::binary | std::ios::trunc);
        changed_game << "invalid: [unterminated";
    }
    const RecordingObserver reset_observer;
    const auto reset =
        settle_pending(*pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault, &reset_observer);
    REQUIRE(reset.has_result);
    REQUIRE(reset.result.status == scanner::ScanRunContractStatus::Completed);
    REQUIRE(reset.result.discovery.accepted_logs.size() == initial.result.discovery.accepted_logs.size());
    REQUIRE(std::string(reset.result.discovery.accepted_logs[0]) ==
            std::string(initial.result.discovery.accepted_logs[0]));
    REQUIRE(std::string(reset.result.installed_yaml_data.main.sha256) == retained_main_sha);
    REQUIRE(std::string(reset.result.installed_yaml_data.game_file.sha256) == retained_game_sha);
    REQUIRE_FALSE(reset_observer.kinds().contains(scanner::ScanRunContractEventKind::DiscoveryCompleted));
    REQUIRE(reset.result.installed_yaml_data.local_ignore_state ==
            scanner::ScanRunLocalIgnoreYamlDataState::ResetToDefault);
    REQUIRE(reset.result.installed_yaml_data.has_local_ignore_reset);
    bool saw_reset_diagnostic = false;
    for (const auto& diagnostic : reset.result.installed_yaml_data.diagnostics) {
        saw_reset_diagnostic =
            saw_reset_diagnostic ||
            diagnostic.kind == scanner::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreReset;
    }
    REQUIRE(saw_reset_diagnostic);
    REQUIRE(read_file_bytes(native_path(reset.result.installed_yaml_data.local_ignore_reset.backup_path)) ==
            fixture::MALFORMED_LOCAL_IGNORE);
    REQUIRE(reset.result.installed_yaml_data.local_ignore_reset.malformed_identity.sha256 ==
            reset.result.installed_yaml_data.local_ignore_reset.backup_identity.sha256);
    REQUIRE(reset.result.installed_yaml_data.local_ignore_reset.replacement_identity.sha256 ==
            reset.result.installed_yaml_data.local_ignore_identity.sha256);
    REQUIRE(read_file_bytes(native_path(reset.result.logs[0].autoscan_report)) == baseline_report);
    const auto replay = settle_pending(*pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    REQUIRE(replay.has_resume_error);
    REQUIRE(std::string(replay.resume_error.code) == fixture::RESET_CONSUMED_CODE);
    fs::copy_file(SHARED_FIXTURE_ROOT / "CLASSIC Data" / "databases" / "CLASSIC Main.yaml",
                  temporary.path() / "CLASSIC Data" / "databases" / "CLASSIC Main.yaml",
                  fs::copy_options::overwrite_existing);
    fs::copy_file(SHARED_FIXTURE_ROOT / "CLASSIC Data" / "databases" / "CLASSIC Fallout4.yaml",
                  temporary.path() / "CLASSIC Data" / "databases" / "CLASSIC Fallout4.yaml",
                  fs::copy_options::overwrite_existing);

    TemporaryDirectory pre_cancel_temporary;
    copy_shared_yaml_tree(pre_cancel_temporary.path());
    const auto pre_cancel_log =
        copy_shared_log(pre_cancel_temporary.path(), fixture::INSTALLED_YAML_INPUT);
    const auto pre_cancel_ignore =
        pre_cancel_temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    {
        std::ofstream malformed(pre_cancel_ignore, std::ios::binary | std::ios::trunc);
        malformed << fixture::MALFORMED_LOCAL_IGNORE;
    }
    scanner::ScanRunTargetedSourceDto pre_cancel_source{};
    pre_cancel_source.inputs.push_back(pre_cancel_log.string());
    const auto pre_cancel_request = launch_targeted_request(pre_cancel_temporary.path(), pre_cancel_source);
    // Settling runs under the paused run's own control, so cancellation is requested on the
    // control the run was started with, after the pause and before settling.
    auto pre_cancel_cancellation = scanner::scan_run_cancellation_new();
    auto pre_cancel_initial = scanner::scan_run_contract_execute(
        *pre_cancel_request, *pre_cancel_cancellation, nullptr,
        scanner::ScanRunObserverFailurePolicy::ContinueRun);
    auto pre_cancel_pending =
        scanner::scan_run_contract_execution_take_pending_recovery(*pre_cancel_initial);
    scanner::scan_run_cancellation_cancel(*pre_cancel_cancellation);
    const RecordingObserver pre_cancel_observer;
    const auto pre_cancelled = settle_pending(
        *pre_cancel_pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault, &pre_cancel_observer);
    REQUIRE(pre_cancelled.has_result);
    REQUIRE(pre_cancelled.result.status == scanner::ScanRunContractStatus::Cancelled);
    REQUIRE(pre_cancelled.result.has_discovery);
    REQUIRE_FALSE(pre_cancelled.result.has_installed_yaml_data);
    REQUIRE_FALSE(pre_cancelled.result.has_effective_concurrency);
    REQUIRE(pre_cancelled.result.logs.size() == 1);
    REQUIRE(pre_cancelled.result.logs[0].disposition ==
            scanner::ScanRunContractLogDisposition::CancelledBeforeStart);
    REQUIRE_FALSE(pre_cancelled.result.logs[0].has_autoscan_report);
    REQUIRE(pre_cancel_observer.count() == 0);
    REQUIRE(read_file_bytes(pre_cancel_ignore) == fixture::MALFORMED_LOCAL_IGNORE);
    REQUIRE_FALSE(fs::exists(pre_cancel_temporary.path() / "CLASSIC Backup"));

    {
        std::ofstream malformed(ignore_path, std::ios::binary | std::ios::trunc);
        malformed << fixture::MALFORMED_LOCAL_IGNORE;
    }
    auto conflict_operation = scanner::scan_run_contract_execute(
        *request, *scanner::scan_run_cancellation_new(), nullptr,
        scanner::ScanRunObserverFailurePolicy::ContinueRun);
    auto conflict_pending =
        scanner::scan_run_contract_execution_take_pending_recovery(*conflict_operation);
    {
        std::ofstream changed(ignore_path, std::ios::binary | std::ios::trunc);
        changed << "CLASSIC_Ignore_Fallout4: []\n";
    }
    const auto conflict =
        settle_pending(*conflict_pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    REQUIRE(conflict.has_resume_error);
    REQUIRE(conflict.resume_error.kind ==
            scanner::ScanRunContractResumeErrorKind::LocalIgnoreResetConflict);
    REQUIRE(std::string(conflict.resume_error.code) == fixture::RESET_CONFLICT_CODE);
    REQUIRE(conflict.resume_error.has_expected_identity);
    REQUIRE(conflict.resume_error.has_actual_identity);

    TemporaryDirectory backup_failure_temporary;
    copy_shared_yaml_tree(backup_failure_temporary.path());
    const auto backup_failure_log =
        copy_shared_log(backup_failure_temporary.path(), fixture::INSTALLED_YAML_INPUT);
    const auto backup_failure_ignore =
        backup_failure_temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    {
        std::ofstream malformed(backup_failure_ignore, std::ios::binary | std::ios::trunc);
        malformed << fixture::MALFORMED_LOCAL_IGNORE;
    }
    scanner::ScanRunTargetedSourceDto backup_failure_source{};
    backup_failure_source.inputs.push_back(backup_failure_log.string());
    const auto backup_failure_request = launch_targeted_request(backup_failure_temporary.path(), backup_failure_source);
    auto backup_failure_initial = scanner::scan_run_contract_execute(
        *backup_failure_request, *scanner::scan_run_cancellation_new(), nullptr,
        scanner::ScanRunObserverFailurePolicy::ContinueRun);
    auto backup_failure_pending =
        scanner::scan_run_contract_execution_take_pending_recovery(*backup_failure_initial);
    {
        std::ofstream blocker(backup_failure_temporary.path() / "CLASSIC Backup",
                              std::ios::binary | std::ios::trunc);
        blocker << "not a directory";
    }
    const auto backup_failure =
        settle_pending(*backup_failure_pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    REQUIRE(backup_failure.has_resume_error);
    REQUIRE(backup_failure.resume_error.kind ==
            scanner::ScanRunContractResumeErrorKind::LocalIgnoreResetBackupFailure);
    REQUIRE(std::string(backup_failure.resume_error.code) == fixture::RESET_BACKUP_FAILURE_CODE);
    REQUIRE(read_file_bytes(backup_failure_ignore) == fixture::MALFORMED_LOCAL_IGNORE);

    TemporaryDirectory racing_cancellation_temporary;
    copy_shared_yaml_tree(racing_cancellation_temporary.path());
    const auto racing_log =
        copy_shared_log(racing_cancellation_temporary.path(), fixture::INSTALLED_YAML_INPUT);
    const auto racing_ignore =
        racing_cancellation_temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    const std::string large_malformed_ignore =
        std::string(fixture::MALFORMED_LOCAL_IGNORE) + std::string(16U * 1024U * 1024U, 'x');
    {
        std::ofstream malformed(racing_ignore, std::ios::binary | std::ios::trunc);
        malformed << large_malformed_ignore;
    }
    scanner::ScanRunTargetedSourceDto racing_source{};
    racing_source.inputs.push_back(racing_log.string());
    const auto racing_request = launch_targeted_request(racing_cancellation_temporary.path(), racing_source);
    // The racing cancel must land on the run's own control, which settling runs under.
    auto racing_cancellation = scanner::scan_run_cancellation_new();
    auto racing_initial = scanner::scan_run_contract_execute(
        *racing_request, *racing_cancellation, nullptr,
        scanner::ScanRunObserverFailurePolicy::ContinueRun);
    auto racing_pending = scanner::scan_run_contract_execution_take_pending_recovery(*racing_initial);
    const auto reset_lock = racing_cancellation_temporary.path() / ".classic-local-ignore-reset.lock";
    std::atomic_bool observed_reset_entry = false;
    std::thread cancel_after_reset_entry([&] {
        const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
        while (!fs::exists(reset_lock) && std::chrono::steady_clock::now() < deadline) {
            std::this_thread::yield();
        }
        if (fs::exists(reset_lock)) {
            observed_reset_entry.store(true, std::memory_order_release);
            scanner::scan_run_cancellation_cancel(*racing_cancellation);
        }
    });
    const auto racing_result =
        settle_pending(*racing_pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    cancel_after_reset_entry.join();
    REQUIRE(observed_reset_entry.load(std::memory_order_acquire));
    REQUIRE(fixture::RESET_POST_CRITICAL_CANCELLATION_STATUS == "cancelled");
    REQUIRE(racing_result.result.status == scanner::ScanRunContractStatus::Cancelled);
    REQUIRE_FALSE(racing_result.result.logs[0].has_autoscan_report);
    const auto racing_backup_directory =
        racing_cancellation_temporary.path() / "CLASSIC Backup" / "YAML Data" / "Local Ignore";
    std::vector<fs::path> racing_backups;
    for (const auto& entry : fs::directory_iterator(racing_backup_directory)) {
        racing_backups.push_back(entry.path());
    }
    REQUIRE(racing_backups.size() == 1);
    REQUIRE(read_file_bytes(racing_backups[0]) == large_malformed_ignore);
    REQUIRE(read_file_bytes(racing_ignore) != large_malformed_ignore);
}

TEST_CASE("CXX shared cancellation fixture distinguishes every safe seam", "[bridge][scan-run][parity]") {
    // All sections use the same two manifest-owned Targeted logs so only the
    // cancellation boundary changes between executions.
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    for (const auto accepted : fixture::TARGETED_ACCEPTED) {
        copy_shared_log(temporary.path(), accepted);
    }

    auto make_request = [&temporary]() {
        scanner::ScanRunTargetedSourceDto source{};
        for (const auto accepted : fixture::TARGETED_ACCEPTED) {
            source.inputs.push_back((temporary.path() / accepted).string());
        }
        return launch_targeted_request(temporary.path(), source, 1);
    };

    SECTION("pre-discovery cancellation has no retained discovery or work") {
        const auto cancellation = scanner::scan_run_cancellation_new();
        scanner::scan_run_cancellation_cancel(*cancellation);
        const RecordingObserver observer;

        const auto execution = execute_result(*make_request(), *cancellation, &observer);

        REQUIRE(execution.has_result);
        REQUIRE(execution.result.status == scanner::ScanRunContractStatus::CancelledBeforeDiscovery);
        REQUIRE_FALSE(execution.result.has_discovery);
        REQUIRE_FALSE(execution.result.has_effective_concurrency);
        REQUIRE(execution.result.logs.empty());
        REQUIRE(observer.count() == 0);
    }

    SECTION("post-discovery queued cancellation never admits work") {
        const auto cancellation = scanner::scan_run_cancellation_new();
        const BoundaryCancellingObserver observer(*cancellation, scanner::ScanRunContractEventKind::LogQueued);

        const auto execution = execute_result(*make_request(), *cancellation, &observer);

        REQUIRE(observer.triggered());
        REQUIRE(execution.result.status == scanner::ScanRunContractStatus::Cancelled);
        REQUIRE(execution.result.has_discovery);
        REQUIRE(execution.result.succeeded == 0);
        REQUIRE(execution.result.cancelled == fixture::TARGETED_ACCEPTED.size());
        REQUIRE(observer.count(scanner::ScanRunContractEventKind::LogStarted) == 0);
        REQUIRE(observer.count(scanner::ScanRunContractEventKind::LogFinished) == fixture::TARGETED_ACCEPTED.size());
        REQUIRE(observer.dispositions(scanner::ScanRunContractEventKind::LogFinished) ==
                std::vector{scanner::ScanRunContractLogDisposition::CancelledBeforeStart,
                            scanner::ScanRunContractLogDisposition::CancelledBeforeStart});
        for (const auto& log : execution.result.logs) {
            REQUIRE(log.disposition == scanner::ScanRunContractLogDisposition::CancelledBeforeStart);
            REQUIRE_FALSE(log.has_autoscan_report);
        }
    }

    SECTION("admitted work crosses its durable boundary before cancellation") {
        const auto cancellation = scanner::scan_run_cancellation_new();
        const BoundaryCancellingObserver observer(*cancellation, scanner::ScanRunContractEventKind::LogStarted, true,
                                                  0);

        const auto execution = execute_result(*make_request(), *cancellation, &observer);

        REQUIRE(observer.triggered());
        REQUIRE(execution.result.status == scanner::ScanRunContractStatus::Cancelled);
        REQUIRE(execution.result.succeeded == 1);
        REQUIRE(execution.result.cancelled == 1);
        REQUIRE(observer.discovery_indices(scanner::ScanRunContractEventKind::LogStarted) ==
                std::vector<std::size_t>{0});
        REQUIRE(execution.result.logs[0].disposition == scanner::ScanRunContractLogDisposition::Succeeded);
        REQUIRE(execution.result.logs[0].has_autoscan_report);
        REQUIRE(fs::is_regular_file(native_path(execution.result.logs[0].autoscan_report)));
        REQUIRE(execution.result.logs[1].disposition == scanner::ScanRunContractLogDisposition::CancelledBeforeStart);
        REQUIRE_FALSE(execution.result.logs[1].has_autoscan_report);
        REQUIRE(observer.discovery_indices(scanner::ScanRunContractEventKind::LogFinished) ==
                std::vector<std::size_t>{0, 1});
        REQUIRE(observer.dispositions(scanner::ScanRunContractEventKind::LogFinished) ==
                std::vector{scanner::ScanRunContractLogDisposition::Succeeded,
                            scanner::ScanRunContractLogDisposition::CancelledBeforeStart});
    }
}

TEST_CASE("Rust cancels a run whose C++ observer reports a delivery failure under the cancel policy",
          "[bridge][scan-run][observer-failure]") {
    TemporaryDirectory temporary;
    const fs::path crash_log = temporary.path() / "crash-2026-07-14-00-00-00.log";
    {
        std::ofstream output(crash_log, std::ios::binary);
        output << "targeted bridge test";
    }

    scanner::ScanRunTargetedSourceDto source{};
    source.inputs.push_back(crash_log.string());
    const auto request = launch_targeted_request(temporary.path(), source);
    const auto cancellation = scanner::scan_run_cancellation_new();
    const FailingObserver observer;

    const auto execution = execute_result(*request, *cancellation, &observer,
                                          scanner::ScanRunObserverFailurePolicy::CancelRun);

    // Rust stops delivering after the first failure, and it is Rust that cancelled.
    REQUIRE(observer.event_count() == 1);
    REQUIRE(observer.event_kind() == scanner::ScanRunContractEventKind::DiscoveryCompleted);
    REQUIRE(scanner::scan_run_cancellation_is_cancelled(*cancellation));
    REQUIRE(execution.has_observer_delivery_failure);
    REQUIRE(std::string(execution.observer_delivery_failure_message) == "simulated progress view failure");
    REQUIRE(execution.observer_delivery_failure_display_lines.size() == 1);
    REQUIRE(execution.observer_delivery_failure_display_lines[0].severity ==
            scanner::ScanRunDisplaySeverity::Warning);
    REQUIRE(execution.has_result);
    REQUIRE_FALSE(execution.has_error);
    REQUIRE(execution.result.status == scanner::ScanRunContractStatus::Cancelled);
    REQUIRE(execution.result.has_discovery);
    REQUIRE(execution.result.discovery.accepted_logs.size() == 1);
}

TEST_CASE("A C++ observer delivery failure under the continue policy is reported without cancelling",
          "[bridge][scan-run][observer-failure]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    const auto log = copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT);
    scanner::ScanRunTargetedSourceDto source{};
    source.inputs.push_back(log.string());
    const auto request = launch_targeted_request(temporary.path(), source);
    const auto cancellation = scanner::scan_run_cancellation_new();
    const FailingObserver observer;

    const auto execution = execute_result(*request, *cancellation, &observer,
                                          scanner::ScanRunObserverFailurePolicy::ContinueRun);

    REQUIRE(observer.event_count() == 1);
    REQUIRE_FALSE(scanner::scan_run_cancellation_is_cancelled(*cancellation));
    REQUIRE(execution.has_observer_delivery_failure);
    REQUIRE(execution.observer_delivery_failure_display_lines.size() == 1);
    REQUIRE(execution.observer_delivery_failure_display_lines[0].severity ==
            scanner::ScanRunDisplaySeverity::Warning);
    REQUIRE(execution.has_result);
    REQUIRE(execution.result.status == scanner::ScanRunContractStatus::Completed);
}

TEST_CASE("CLI Standard and Targeted scans reach recovery from one installation root",
          "[cli][scan-run][local-ignore]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    for (const auto log : fixture::STANDARD_LOGS) {
        copy_shared_log(temporary.path(), log);
    }
    const auto targeted_log = copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT);
    malform_local_ignore(temporary.path());
    const auto root = temporary.path().string();

    // No prompt is supplied: a non-interactive caller must receive the typed recovery outcome
    // rather than an implicit decision.
    const CliLocalIgnoreRecoveryPrompt no_prompt;

    const CliArgs standard_args{};
    const auto standard_request = cli_launch_request(standard_args, root);
    CliScanRunCancellation standard_cancellation(false);
    const auto standard = execute_cli_scan_run(*standard_request, standard_cancellation, nullptr, no_prompt);

    REQUIRE(standard.execution.has_result);
    REQUIRE_FALSE(standard.local_ignore_recovery_settled);
    REQUIRE_FALSE(standard.settled_decision.has_value());
    REQUIRE(standard.execution.result.status == scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
    REQUIRE(standard.execution.result.discovery.source == scanner::ScanRunContractDiscoverySource::Standard);
    REQUIRE(standard.execution.result.installed_yaml_data.local_ignore_state ==
            scanner::ScanRunLocalIgnoreYamlDataState::RecoveryRequired);

    CliArgs targeted_args{};
    targeted_args.input_paths.push_back(targeted_log.string());
    const auto targeted_request = cli_launch_request(targeted_args, root);
    CliScanRunCancellation targeted_cancellation(false);
    const auto targeted = execute_cli_scan_run(*targeted_request, targeted_cancellation, nullptr, no_prompt);

    REQUIRE(targeted.execution.has_result);
    REQUIRE(targeted.execution.result.status == scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
    REQUIRE(targeted.execution.result.discovery.source == scanner::ScanRunContractDiscoverySource::Targeted);
    REQUIRE(std::string(targeted.execution.result.installed_yaml_data.main.sha256) ==
            std::string(standard.execution.result.installed_yaml_data.main.sha256));

    // Recovery required stays separate from setup failure and infrastructure failure.
    const auto presentation = present_cli_scan_run_execution(targeted.execution, 0.5);
    REQUIRE(presentation.exit_code == 1);
    REQUIRE_FALSE(targeted.execution.has_error);
    REQUIRE_FALSE(targeted.execution.has_resume_error);
    REQUIRE(targeted.execution.setup_display_lines.empty());
    REQUIRE(read_file_bytes(temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml") ==
            fixture::MALFORMED_LOCAL_IGNORE);
}

TEST_CASE("CLI Proceed Without Ignore settles the retained discovery once", "[cli][scan-run][local-ignore]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    CliArgs args{};
    for (const auto accepted : fixture::TARGETED_ACCEPTED) {
        args.input_paths.push_back(copy_shared_log(temporary.path(), accepted).string());
    }
    const auto root = temporary.path().string();
    const auto request = cli_launch_request(args, root);
    const auto ignore_path = temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    malform_local_ignore(temporary.path());

    RecordingRecoveryPrompt prompt(CliLocalIgnoreRecoveryChoice::ProceedWithoutIgnore);
    CliScanRunCancellation cancellation(false);
    const auto outcome = execute_cli_scan_run(*request, cancellation, nullptr,
                                              [&prompt](const CliLocalIgnoreRecoveryPresentation& recovery) {
                                                  return prompt(recovery);
                                              });

    REQUIRE(prompt.invocations() == 1);
    REQUIRE(outcome.local_ignore_recovery_settled);
    REQUIRE(outcome.settled_decision == scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore);
    REQUIRE(outcome.execution.has_result);
    REQUIRE(outcome.execution.result.status == scanner::ScanRunContractStatus::Completed);
    REQUIRE(outcome.execution.result.installed_yaml_data.local_ignore_state ==
            scanner::ScanRunLocalIgnoreYamlDataState::ProceedWithoutIgnore);
    // The operation-scoped choice must leave the user's malformed file available for repair.
    REQUIRE(read_file_bytes(ignore_path) == fixture::MALFORMED_LOCAL_IGNORE);
    REQUIRE_FALSE(fs::exists(temporary.path() / "CLASSIC Backup"));
    REQUIRE_FALSE(prompt.details().empty());
    REQUIRE(prompt.details()[0] == "Installed YAML Data");
    REQUIRE(line_index(prompt.details(), "Local Ignore") < prompt.details().size());
    REQUIRE(line_index(prompt.details(), "Retained discovery: 2 crash logs will be scanned once you decide.") <
            prompt.details().size());
    REQUIRE(line_index(prompt.details(), "Outcomes:") == prompt.details().size());
    REQUIRE(line_index(prompt.details(), "Searched:") == prompt.details().size());

    const auto& logs = outcome.execution.result.logs;
    REQUIRE(logs.size() == fixture::TARGETED_ACCEPTED.size());
    // Anchored on each log's own path rather than on a section header, because the header the CLI
    // used to print above these lines is gone: the per-log outcomes now arrive inside the block Rust
    // renders, and there is no structure in a flat sequence for the CLI to caption a sub-range of.
    // What still has to hold is the ordering, which is what this ever tested.
    const auto presentation = present_cli_scan_run_outcome(outcome, 1.0);
    REQUIRE(presentation.exit_code == 0);
    const auto lines = message_text(presentation.messages);
    std::size_t previous = 0;
    for (std::size_t index = 0; index < logs.size(); ++index) {
        REQUIRE(logs[index].discovery_index == index);
        const auto position = line_index(lines, fs::path(std::string(logs[index].crash_log)).filename().string());
        REQUIRE(position < lines.size());
        if (index > 0) {
            REQUIRE(position > previous);
        }
        previous = position;
    }
}

TEST_CASE("CLI Reset To Default settles with durable backup metadata", "[cli][scan-run][local-ignore]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    CliArgs args{};
    args.input_paths.push_back(copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT).string());
    const auto root = temporary.path().string();
    const auto request = cli_launch_request(args, root);
    const auto ignore_path = temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    malform_local_ignore(temporary.path());

    RecordingRecoveryPrompt prompt(CliLocalIgnoreRecoveryChoice::ResetToDefault);
    CliScanRunCancellation cancellation(false);
    const auto outcome = execute_cli_scan_run(*request, cancellation, nullptr,
                                              [&prompt](const CliLocalIgnoreRecoveryPresentation& recovery) {
                                                  return prompt(recovery);
                                              });

    REQUIRE(prompt.invocations() == 1);
    REQUIRE(outcome.local_ignore_recovery_settled);
    REQUIRE(outcome.settled_decision == scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    // End-to-end proof that the described decisions survive the bridge rather than defaulting: this
    // fixture's Main YAML Data does retain a usable default, and the reset below is what proves the
    // availability attached to that decision was true. Both decisions are described whether or not
    // they can be honored, which is what lets a frontend explain an absence it is about to create.
    REQUIRE(prompt.decisions().size() == 2);
    REQUIRE(prompt.offered(scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault));
    REQUIRE(prompt.offered(scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore));
    // Every word beside the decision came from Rust, so the label is Rust's Display Label rather
    // than any spelling this frontend once used.
    for (const auto& option : prompt.decisions()) {
        REQUIRE_FALSE(option.label.empty());
        REQUIRE_FALSE(option.description.empty());
    }
    REQUIRE(outcome.execution.has_result);
    REQUIRE(outcome.execution.result.status == scanner::ScanRunContractStatus::Completed);
    const auto& installed = outcome.execution.result.installed_yaml_data;
    REQUIRE(installed.local_ignore_state == scanner::ScanRunLocalIgnoreYamlDataState::ResetToDefault);
    REQUIRE(installed.has_local_ignore_reset);
    REQUIRE(read_file_bytes(native_path(installed.local_ignore_reset.backup_path)) ==
            fixture::MALFORMED_LOCAL_IGNORE);
    REQUIRE(read_file_bytes(ignore_path) != fixture::MALFORMED_LOCAL_IGNORE);

    // Anchored on the reset's own durable facts rather than on the sentences around them: the
    // backup path and the two content identities are data the DTO carries, so this keeps testing
    // that the receipt reached the user without pinning wording the presentation crate already pins.
    const auto presentation = present_cli_scan_run_outcome(outcome, 1.0);
    REQUIRE(presentation.exit_code == 0);
    const auto lines = message_text(presentation.messages);
    REQUIRE(line_index(lines, std::string(installed.local_ignore_reset.backup_path)) < lines.size());
    REQUIRE(line_index(lines, std::string(installed.local_ignore_reset.backup_identity.sha256)) < lines.size());
    REQUIRE(line_index(lines, std::string(installed.local_ignore_reset.replacement_identity.sha256)) < lines.size());
}

TEST_CASE("CLI cancellation at the recovery prompt mutates nothing", "[cli][scan-run][local-ignore]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    CliArgs args{};
    args.input_paths.push_back(copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT).string());
    const auto root = temporary.path().string();
    const auto request = cli_launch_request(args, root);
    const auto ignore_path = temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    malform_local_ignore(temporary.path());

    RecordingRecoveryPrompt prompt(CliLocalIgnoreRecoveryChoice::Cancel);
    CliScanRunCancellation cancellation(false);
    const auto outcome = execute_cli_scan_run(*request, cancellation, nullptr,
                                              [&prompt](const CliLocalIgnoreRecoveryPresentation& recovery) {
                                                  return prompt(recovery);
                                              });

    REQUIRE(prompt.invocations() == 1);
    // Cancel is settled as the absence of a decision, not as a third decision.
    REQUIRE(outcome.local_ignore_recovery_settled);
    REQUIRE_FALSE(outcome.settled_decision.has_value());
    REQUIRE(scanner::scan_run_cancellation_is_cancelled(cancellation.token()));
    REQUIRE(outcome.execution.has_result);
    REQUIRE(outcome.execution.result.status == scanner::ScanRunContractStatus::Cancelled);
    REQUIRE(outcome.execution.result.logs.size() == 1);
    REQUIRE(outcome.execution.result.logs[0].disposition ==
            scanner::ScanRunContractLogDisposition::CancelledBeforeStart);
    REQUIRE_FALSE(outcome.execution.result.logs[0].has_autoscan_report);
    // Dismissal must reach neither the backup nor the replacement half of the reset.
    REQUIRE(read_file_bytes(ignore_path) == fixture::MALFORMED_LOCAL_IGNORE);
    REQUIRE_FALSE(fs::exists(temporary.path() / "CLASSIC Backup"));
    REQUIRE(present_cli_scan_run_execution(outcome.execution, 1.0).exit_code == 130);
}

TEST_CASE("CLI settles a pending recovery whose run was already cancelled without prompting",
          "[cli][scan-run][local-ignore][settle]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    CliArgs args{};
    args.input_paths.push_back(copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT).string());
    const auto root = temporary.path().string();
    const auto request = cli_launch_request(args, root);
    const auto ignore_path = temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    malform_local_ignore(temporary.path());

    CliScanRunCancellation cancellation(false);
    auto operation = scanner::scan_run_contract_execute(*request, cancellation.token(), nullptr,
                                                        CLI_SCAN_RUN_OBSERVER_FAILURE_POLICY);
    // Ctrl+C lands after the run paused and before the CLI reads the pause.
    cancellation.request();

    // A prompt that would reset is the worst case: it must never be asked.
    RecordingRecoveryPrompt prompt(CliLocalIgnoreRecoveryChoice::ResetToDefault);
    const auto outcome = resolve_cli_local_ignore_recovery(
        *operation, nullptr,
        [&prompt](const CliLocalIgnoreRecoveryPresentation& recovery) { return prompt(recovery); });

    REQUIRE(prompt.invocations() == 0);
    REQUIRE(outcome.local_ignore_recovery_settled);
    REQUIRE_FALSE(outcome.settled_decision.has_value());
    REQUIRE(outcome.execution.has_result);
    REQUIRE(outcome.execution.result.status == scanner::ScanRunContractStatus::Cancelled);
    REQUIRE(read_file_bytes(ignore_path) == fixture::MALFORMED_LOCAL_IGNORE);
    REQUIRE_FALSE(fs::exists(temporary.path() / "CLASSIC Backup"));
    REQUIRE(present_cli_scan_run_outcome(outcome, 1.0).exit_code == 130);
}

TEST_CASE("CLI reports observer delivery failure from the run result under its cancel policy",
          "[cli][scan-run][observer-failure]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    CliArgs args{};
    args.input_paths.push_back(copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT).string());
    const auto root = temporary.path().string();
    const auto request = cli_launch_request(args, root);

    // The failing observer never touches cancellation itself; any cancel is Rust applying the
    // policy the CLI chose.
    CliScanRunCancellation cancellation(false);
    const FailingObserver observer;
    const auto outcome = execute_cli_scan_run(*request, cancellation, &observer, CliLocalIgnoreRecoveryPrompt{});

    REQUIRE(CLI_SCAN_RUN_OBSERVER_FAILURE_POLICY == scanner::ScanRunObserverFailurePolicy::CancelRun);
    REQUIRE(observer.event_count() == 1);
    REQUIRE(outcome.execution.has_observer_delivery_failure);
    REQUIRE(outcome.execution.observer_delivery_failure_display_lines.size() == 1);
    REQUIRE(outcome.execution.has_result);
    REQUIRE(outcome.execution.result.status == scanner::ScanRunContractStatus::Cancelled);
    REQUIRE(scanner::scan_run_cancellation_is_cancelled(cancellation.token()));

    const auto presentation = present_cli_scan_run_outcome(outcome, 1.0);
    REQUIRE(presentation.exit_code == 130);
    REQUIRE_FALSE(presentation.messages.empty());
    REQUIRE(presentation.messages[0].error);
    REQUIRE(presentation.messages[0].text == "Scan progress delivery failed; safe cancellation was requested.");
}

TEST_CASE("CLI surfaces a typed reset conflict raised while the user decided", "[cli][scan-run][local-ignore]") {
    TemporaryDirectory temporary;
    copy_shared_yaml_tree(temporary.path());
    CliArgs args{};
    args.input_paths.push_back(copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT).string());
    const auto root = temporary.path().string();
    const auto request = cli_launch_request(args, root);
    const auto ignore_path = temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    malform_local_ignore(temporary.path());

    CliScanRunCancellation cancellation(false);
    const auto outcome =
        execute_cli_scan_run(*request, cancellation, nullptr,
                             [&ignore_path](const CliLocalIgnoreRecoveryPresentation&) {
            // The malformed file is repaired externally while the question is on screen.
            std::ofstream changed(ignore_path, std::ios::binary | std::ios::trunc);
            changed << "CLASSIC_Ignore_Fallout4: []\n";
            return CliLocalIgnoreRecoveryChoice::ResetToDefault;
        });

    REQUIRE(outcome.execution.has_resume_error);
    REQUIRE_FALSE(outcome.execution.has_result);
    REQUIRE(outcome.execution.resume_error.kind ==
            scanner::ScanRunContractResumeErrorKind::LocalIgnoreResetConflict);
    REQUIRE(std::string(outcome.execution.resume_error.code) == fixture::RESET_CONFLICT_CODE);

    const auto presentation = present_cli_scan_run_execution(outcome.execution, 1.0);
    const auto lines = message_text(presentation.messages);
    REQUIRE(presentation.exit_code == 2);
    // Anchored on the two content identities rather than on the prose around them. Those are data
    // the DTO carries, so this stays a test that the conflict's actionable facts reached the user
    // even after a rewording — and the wording itself is pinned once, in the presentation crate,
    // rather than a second time here.
    REQUIRE_FALSE(lines.empty());
    REQUIRE(line_index(lines, std::string(outcome.execution.resume_error.expected_identity.sha256)) < lines.size());
    REQUIRE(line_index(lines, std::string(outcome.execution.resume_error.actual_identity.sha256)) < lines.size());
    for (const auto& message : presentation.messages) {
        REQUIRE(message.error);
    }
    REQUIRE(read_file_bytes(ignore_path) == "CLASSIC_Ignore_Fallout4: []\n");
}

namespace {

/// One paused targeted run, the control it was started under, and its initial envelope.
struct PausedSettleRun {
    std::unique_ptr<TemporaryDirectory> temporary;
    fs::path ignore_path;
    rust::Box<scanner::ScanRunCancellation> cancellation;
    rust::Box<scanner::ScanRunContractExecution> operation;
    scanner::ScanRunContractExecutionResult initial;
};

/// Pauses one targeted run on the shared malformed Local Ignore fixture.
PausedSettleRun paused_settle_run() {
    auto temporary = std::make_unique<TemporaryDirectory>();
    copy_shared_yaml_tree(temporary->path());
    const auto log = copy_shared_log(temporary->path(), fixture::INSTALLED_YAML_INPUT);
    malform_local_ignore(temporary->path());
    scanner::ScanRunTargetedSourceDto source{};
    source.inputs.push_back(log.string());
    const auto request = launch_targeted_request(temporary->path(), source);
    auto cancellation = scanner::scan_run_cancellation_new();
    auto operation = scanner::scan_run_contract_execute(*request, *cancellation, nullptr, scanner::ScanRunObserverFailurePolicy::ContinueRun);
    auto initial = scanner::scan_run_contract_execution_take_result(*operation);
    REQUIRE(initial.result.status == scanner::ScanRunContractStatus::LocalIgnoreRecoveryRequired);
    auto ignore_path = temporary->path() / "CLASSIC Data" / "CLASSIC Ignore.yaml";
    return PausedSettleRun{std::move(temporary), std::move(ignore_path), std::move(cancellation),
                           std::move(operation), std::move(initial)};
}

}  // namespace

TEST_CASE("CXX pending recovery carries the rendered prompt and settles each decision",
          "[bridge][scan-run][local-ignore][settle]") {
    for (const auto decision : {scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
                                scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault}) {
        auto paused = paused_settle_run();
        REQUIRE(scanner::scan_run_contract_execution_has_pending_recovery(*paused.operation));
        auto pending = scanner::scan_run_contract_execution_take_pending_recovery(*paused.operation);
        REQUIRE_FALSE(scanner::scan_run_contract_execution_has_pending_recovery(*paused.operation));

        // The pending recovery's prompt is the one the paused envelope already carries.
        const auto prompt = scanner::scan_run_pending_recovery_prompt(*pending);
        REQUIRE_FALSE(prompt.context_lines.empty());
        REQUIRE(prompt.context_lines.size() == paused.initial.recovery_prompt.context_lines.size());
        REQUIRE(prompt.lines.size() == paused.initial.recovery_prompt.lines.size());
        REQUIRE(prompt.decisions.size() == paused.initial.recovery_prompt.decisions.size());
        for (std::size_t index = 0; index < prompt.decisions.size(); ++index) {
            REQUIRE(prompt.decisions[index].decision == paused.initial.recovery_prompt.decisions[index].decision);
            REQUIRE(prompt.decisions[index].available == paused.initial.recovery_prompt.decisions[index].available);
        }
        REQUIRE_FALSE(scanner::scan_run_pending_recovery_cancellation_requested(*pending));

        const RecordingObserver observer;
        const auto settled = scanner::scan_run_pending_recovery_settle(*pending, settlement_of(decision), &observer, scanner::ScanRunObserverFailurePolicy::ContinueRun);
        REQUIRE(settled.has_result);
        REQUIRE(settled.result.status == scanner::ScanRunContractStatus::Completed);
        REQUIRE(std::string(settled.result.discovery.accepted_logs[0]) ==
                std::string(paused.initial.result.discovery.accepted_logs[0]));
        // Settling resumes the same discovery; it never rediscovers.
        REQUIRE_FALSE(observer.kinds().contains(scanner::ScanRunContractEventKind::DiscoveryCompleted));
        REQUIRE_FALSE(settled.has_recovery_prompt);
        REQUIRE_FALSE(scanner::scan_run_cancellation_is_cancelled(*paused.cancellation));
    }
}

TEST_CASE("CXX settling without a decision abandons the run and touches nothing",
          "[bridge][scan-run][local-ignore][settle]") {
    // The C++ half of the one abandonment operation. The Rust-side bridge test cannot cover the
    // observer at all — `ScanRunObserver` is a C++ virtual class Rust has no way to implement — so
    // "an abandoned run emits nothing" is only assertable from here.
    auto paused = paused_settle_run();
    auto pending = scanner::scan_run_contract_execution_take_pending_recovery(*paused.operation);

    const RecordingObserver observer;
    const auto settled = scanner::scan_run_pending_recovery_settle(*pending, settlement_of(std::nullopt), &observer, scanner::ScanRunObserverFailurePolicy::ContinueRun);

    REQUIRE(settled.has_result);
    REQUIRE(settled.result.status == scanner::ScanRunContractStatus::Cancelled);
    REQUIRE(settled.result.has_discovery);
    REQUIRE(settled.result.logs.size() == 1);
    REQUIRE(settled.result.logs[0].disposition == scanner::ScanRunContractLogDisposition::CancelledBeforeStart);
    REQUIRE_FALSE(settled.result.logs[0].has_autoscan_report);
    // Cancellation short-circuits ahead of every stage that emits, so no event can reach C++.
    REQUIRE(observer.count() == 0);
    // The run's own control, the one handed to execute, is what no decision cancels.
    REQUIRE(scanner::scan_run_cancellation_is_cancelled(*paused.cancellation));
    // A cancelled run still describes itself; the frontends render these rather than composing a
    // cancellation sentence of their own.
    REQUIRE_FALSE(settled.display_lines.empty());
    REQUIRE(read_file_bytes(paused.ignore_path) == fixture::MALFORMED_LOCAL_IGNORE);
    REQUIRE_FALSE(fs::exists(paused.temporary->path() / "CLASSIC Backup"));
}

TEST_CASE("CXX pending recovery reports a run already cancelled and settles inert",
          "[bridge][scan-run][local-ignore][settle]") {
    auto paused = paused_settle_run();
    scanner::scan_run_cancellation_cancel(*paused.cancellation);
    auto pending = scanner::scan_run_contract_execution_take_pending_recovery(*paused.operation);

    REQUIRE(scanner::scan_run_pending_recovery_cancellation_requested(*pending));
    // Reset To Default is the one decision that could write; cancellation still wins.
    const auto settled = scanner::scan_run_pending_recovery_settle(
        *pending, settlement_of(scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault), nullptr,
        scanner::ScanRunObserverFailurePolicy::ContinueRun);

    REQUIRE(settled.has_result);
    REQUIRE(settled.result.status == scanner::ScanRunContractStatus::Cancelled);
    REQUIRE(read_file_bytes(paused.ignore_path) == fixture::MALFORMED_LOCAL_IGNORE);
    REQUIRE_FALSE(fs::exists(paused.temporary->path() / "CLASSIC Backup"));
}

TEST_CASE("CXX settling replays share one consumed continuation",
          "[bridge][scan-run][local-ignore][settle]") {
    auto paused = paused_settle_run();
    auto pending = scanner::scan_run_contract_execution_take_pending_recovery(*paused.operation);

    const auto settled = scanner::scan_run_pending_recovery_settle(
        *pending, settlement_of(scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore), nullptr,
        scanner::ScanRunObserverFailurePolicy::ContinueRun);
    REQUIRE(settled.has_result);

    const auto replay = scanner::scan_run_pending_recovery_settle(*pending, settlement_of(std::nullopt), nullptr, scanner::ScanRunObserverFailurePolicy::ContinueRun);
    REQUIRE(replay.has_resume_error);
    REQUIRE(replay.resume_error.kind == scanner::ScanRunContractResumeErrorKind::ContinuationConsumed);
    REQUIRE(std::string(replay.resume_error.code) == fixture::RESET_CONSUMED_CODE);

    // Reset To Default is the decision that could have written to disk had the claim survived.
    const auto reset_replay = settle_pending(*pending, scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault);
    REQUIRE(reset_replay.has_resume_error);
    REQUIRE(std::string(reset_replay.resume_error.code) == fixture::RESET_CONSUMED_CODE);
    REQUIRE_FALSE(fs::exists(paused.temporary->path() / "CLASSIC Backup"));
}

TEST_CASE("A C++ observer delivery failure before a pending recovery makes Rust abandon it",
          "[bridge][scan-run][local-ignore][observer-failure]") {
    for (const auto policy : {scanner::ScanRunObserverFailurePolicy::ContinueRun,
                              scanner::ScanRunObserverFailurePolicy::CancelRun}) {
        TemporaryDirectory temporary;
        copy_shared_yaml_tree(temporary.path());
        const auto log = copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT);
        malform_local_ignore(temporary.path());
        scanner::ScanRunTargetedSourceDto source{};
        source.inputs.push_back(log.string());
        const auto request = launch_targeted_request(temporary.path(), source);
        const auto cancellation = scanner::scan_run_cancellation_new();
        const FailingObserver observer;

        auto operation = scanner::scan_run_contract_execute(*request, *cancellation, &observer, policy);
        const auto execution = scanner::scan_run_contract_execution_take_result(*operation);

        // No pending recovery is left for the frontend to drop: Rust abandoned it.
        REQUIRE_FALSE(scanner::scan_run_contract_execution_has_pending_recovery(*operation));
        REQUIRE(execution.has_observer_delivery_failure);
        REQUIRE(execution.has_result);
        REQUIRE(execution.result.status == scanner::ScanRunContractStatus::Cancelled);
        REQUIRE_FALSE(execution.has_recovery_prompt);
        REQUIRE(scanner::scan_run_cancellation_is_cancelled(*cancellation));
        REQUIRE(read_file_bytes(temporary.path() / "CLASSIC Data" / "CLASSIC Ignore.yaml") ==
                fixture::MALFORMED_LOCAL_IGNORE);
        REQUIRE_FALSE(fs::exists(temporary.path() / "CLASSIC Backup"));
    }
}

TEST_CASE("CXX settling applies the observer failure policy and reports the failure",
          "[bridge][scan-run][local-ignore][settle][observer-failure]") {
    for (const auto policy : {scanner::ScanRunObserverFailurePolicy::ContinueRun,
                              scanner::ScanRunObserverFailurePolicy::CancelRun}) {
        auto paused = paused_settle_run();
        auto pending = scanner::scan_run_contract_execution_take_pending_recovery(*paused.operation);
        const FailingObserver observer;

        const auto settled = scanner::scan_run_pending_recovery_settle(
            *pending, settlement_of(scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore), &observer,
            policy);

        const bool cancels = policy == scanner::ScanRunObserverFailurePolicy::CancelRun;
        REQUIRE(observer.event_count() == 1);
        REQUIRE(settled.has_observer_delivery_failure);
        REQUIRE(settled.observer_delivery_failure_display_lines.size() == 1);
        REQUIRE(settled.has_result);
        REQUIRE(settled.result.status == (cancels ? scanner::ScanRunContractStatus::Cancelled
                                                  : scanner::ScanRunContractStatus::Completed));
        REQUIRE(scanner::scan_run_cancellation_is_cancelled(*paused.cancellation) == cancels);
    }
}

TEST_CASE("CLI interactive recovery input drives settlement and terminal exit codes end-to-end",
          "[cli][scan-run][local-ignore][settle]") {
    struct Case {
        std::string_view input_line;
        std::optional<scanner::ScanRunLocalIgnoreRecoveryDecision> expected_decision;
        int expected_exit_code;
    };

    const std::array<Case, 3> cases = {{
        {"p\n", scanner::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore, 0},
        {"r\n", scanner::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault, 0},
        {"c\n", std::nullopt, 130},
    }};

    for (const auto& entry : cases) {
        TemporaryDirectory temporary;
        copy_shared_yaml_tree(temporary.path());
        CliArgs args{};
        args.max_concurrent = 1;
        args.max_concurrent_was_explicit = true;
        args.input_paths.push_back(copy_shared_log(temporary.path(), fixture::INSTALLED_YAML_INPUT).string());
        malform_local_ignore(temporary.path());

        const auto request = cli_launch_request(args, temporary.path().string());
        CliScanRunCancellation cancellation(false);
        bool prompted = false;
        const auto outcome = execute_cli_scan_run(
            *request, cancellation, nullptr, [&](const CliLocalIgnoreRecoveryPresentation& recovery) {
                prompted = true;
                REQUIRE(recovery.decisions.size() == 2);
                REQUIRE(recovery.decisions[0].available);
                REQUIRE(recovery.decisions[1].available);
                std::istringstream input{std::string(entry.input_line)};
                std::ostringstream output;
                return read_cli_local_ignore_recovery_choice(input, output, cancellation, recovery.decisions);
            });

        REQUIRE(prompted);
        REQUIRE(outcome.local_ignore_recovery_settled);
        REQUIRE(outcome.settled_decision == entry.expected_decision);
        REQUIRE(present_cli_scan_run_outcome(outcome, 1.0).exit_code == entry.expected_exit_code);
    }
}
