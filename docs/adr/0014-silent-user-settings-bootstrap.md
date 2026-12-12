# Bootstrap missing User Settings silently at startup

When an Installation Root has no User Settings document (neither canonical `CLASSIC Settings.yaml` nor the previous `CLASSIC Data/CLASSIC Settings.yaml`), an interactive frontend creates a complete `schema_version: "1.0"` document from the Rust-owned published-default registry without asking. Interactive frontends (`classic-tui` and `classic-iced`) call `classic_user_settings_core::bootstrap_if_missing` once right after `migrate_if_required` and before their first `UserSettings::open`. The transition presents nothing: there is no first-run bootstrap prompt, no confirmation modal, and no status-bar or status-line text, because the status bar is reserved for scan progress. Concurrent creation (`Conflict`) and I/O or permission failures (`Failed`, such as a read-only Installation Root) are only logged via `tracing`; startup is never blocked, and the session continues with in-memory published defaults.

This supersedes the "adapters own consent" part of ADR-0004 for first-run missing-document creation only, mirroring ADR-0011 (`Silent Startup Migration`). Prompting users on first launch whether to create `CLASSIC Settings.yaml` asked a question with no meaningful alternative: declining left window state unpersistable and forced a second bootstrap decision on the first save. Everything else that keeps User Settings safe stays in the core and is unchanged:

- `UserSettings::open` remains strictly read-only and never creates files or directories.
- `bootstrap_if_missing` acts only when `UserSettings::open` reports `Revision::Missing` and publishes `preview_bootstrap(UserSettingsUpdate::default())` through the cross-process locked Durable Publication seam.
- Existing canonical, legacy-location, migration-required, malformed, incompatible, and unreadable documents are never overwritten (`AutomaticBootstrapOutcome::NotRequired`).
- Concurrent creators resolve cleanly through revision checks under the persistent commit lock (`AutomaticBootstrapOutcome::Conflict`).
- Read-only CLI commands remain non-writing and do not call `bootstrap_if_missing`.
- Interactive frontends keep their defensive `Missing`-on-Save `preview_bootstrap` fallback for sessions whose Installation Root was unwritable at startup, while close-time presentation-state transitions (`commit_iced_state_transition`) never auto-bootstrap a `Missing` document.

## Considered options

- **Keep an interactive first-run bootstrap modal or confirmation prompt.** Rejected: it interrupts first launch with an implementation detail users have no basis to decline, and forces every interactive frontend to duplicate modal plumbing for the default happy path.
- **Create `CLASSIC Settings.yaml` inside `UserSettings::open`.** Rejected: opens are strictly read-only by contract (ADR-0004, ADR-0009, ADR-0011), and scan launch, intake, read-only CLI commands, and tests depend on `open` never touching disk. A separate explicit startup entry point keeps the write visible and in one place.
- **Block startup or show a persistent status error on a read-only Installation Root.** Rejected: CLASSIC must remain usable from read-only or restricted installations using in-memory published defaults, surfacing write errors only when the user invokes an explicit Save action.

## Consequences

- `classic-user-settings-core` exposes `bootstrap_if_missing(classic_root) -> AutomaticBootstrapOutcome` (`NotRequired`, `Bootstrapped { revision }`, `Conflict { expected_revision, actual_revision }`, `Failed(UserSettingsCommitError)`).
- `ui-applications/classic-tui` calls `bootstrap_if_missing` immediately after `migrate_if_required` before its first `UserSettings::open`, logs `Conflict`/`Failed` via `tracing`, and keeps its defensive `Missing`-on-Save `preview_bootstrap` fallback.
- `ui-applications/classic-iced` adopts the same startup sequence without implementing a first-run settings bootstrap modal.
- `classic-gui` (C++) is deliberately left unchanged under the consumer-driven CXX bridge rule (ADR-0013), so no new CXX bridge export is added until a C++ frontend adopts `bootstrap_if_missing`.
