#pragma once

#include "cli_args.h"
#include "installation_root.h"

#include "classic_cxx_bridge/update.h"

#include <iosfwd>
#include <string>
#include <vector>

/// One line of native CLI output rendered from a YAML Data update DTO.
struct CliYamlUpdateLine {
    bool error = false;
    std::string text;
};

/// Rendered CLI presentation and process exit code for one YAML Data update DTO.
struct CliYamlUpdatePresentation {
    int exit_code = 0;
    std::vector<CliYamlUpdateLine> lines;
};

/// Projects a Rust-owned `YamlDataCheckDto` onto verbatim CLI output lines and exit code.
///
/// Branches strictly on frozen `outcome` Vocabulary Tokens (`disabled`, `up_to_date`,
/// `update_available` -> exit 0 to stdout; `unknown`, `failed`, or any unrecognized
/// token -> exit 1 to stderr) and renders all core Display Content fields verbatim.
CliYamlUpdatePresentation present_yaml_data_check(const classic::update::YamlDataCheckDto& check);

/// Returns the CLI exit code for `--apply-yaml-updates` when `!check.can_apply`.
///
/// Returns `0` only for `up_to_date`, and `1` for `disabled`, `unknown`, `failed`,
/// or any unrecognized token.
int yaml_apply_precheck_exit_code(const classic::update::YamlDataCheckDto& check);

/// Renders core-owned `YamlOperationConfirmationDto` copy and reads a `[y/N]: ` answer.
bool confirm_yaml_apply_prompt(const classic::update::YamlOperationConfirmationDto& confirmation,
                               std::istream& input, std::ostream& output);

/// Projects a Rust-owned `YamlDataApplyDto` onto verbatim CLI output lines and exit code.
///
/// Branches strictly on frozen `outcome` Vocabulary Tokens (`installed`, `no_changes` -> exit 0;
/// `partial_failure`, `failed`, `disabled`, `stale_approval`, or unrecognized -> exit 1).
CliYamlUpdatePresentation present_yaml_data_apply(const classic::update::YamlDataApplyDto& apply);

/// Projects a Rust-owned `YamlDataRollbackDto` onto verbatim CLI output lines and exit code.
///
/// Branches strictly on frozen `outcome` Vocabulary Tokens (`rolled_back`, `no_previous_version`
/// -> exit 0; `partial_failure`, `failed`, or unrecognized -> exit 1).
CliYamlUpdatePresentation present_yaml_data_rollback(const classic::update::YamlDataRollbackDto& rollback);

/// CLI handlers for YAML Data update actions exposed by the bridge.
///
/// The CLI dispatches to exactly one of these when `--check-yaml-updates`,
/// `--apply-yaml-updates`, or `--rollback-yaml-updates` is supplied — the
/// normal scan pipeline is skipped in that case. Check and apply locate the
/// Installation Root through Config's shared locator, stop with
/// "CLASSIC Data not found" (exit 2) before any runtime or network work when
/// absent, honor the typed User Settings Update Check preference, and pass the
/// explicit Installation Root to Rust. Rollback is synchronous and local-only
/// and does not initialize the async Tokio runtime.
///
/// Returns:
///   0 = success (for check: `disabled`, `up_to_date`, `update_available`; for
///       apply: `up_to_date` pre-check or `installed`/`no_changes`; for
///       rollback: `rolled_back`/`no_previous_version`)
///   1 = failure / blocked apply (network error, settings disabled on apply,
///       stale approval, checksum mismatch, user declined, partial failure, etc.)
///   2 = fatal (no Installation Root, or runtime/logging init failed)
int run_check_yaml_updates(const CliArgs& args);
int run_apply_yaml_updates(const CliArgs& args);

/// Check/apply with the Installation Root search starting from `location`.
///
/// The single-argument forms pass this process's own location; tests pass theirs.
int run_check_yaml_updates(const CliArgs& args, const CliProcessLocation& location);
int run_apply_yaml_updates(const CliArgs& args, const CliProcessLocation& location);
int run_rollback_yaml_updates(const CliArgs& args);
