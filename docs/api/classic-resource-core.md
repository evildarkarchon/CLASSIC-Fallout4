# `classic-resource-core` API Guide

Contributor-facing API documentation for [`business-logic/classic-resource-core/`](../../business-logic/classic-resource-core).

Crate metadata:

- Crate: `classic-resource-core`
- Description: `Game-target backup management for Bethesda game installations`

Under [ADR-0026](../adr/0026-deepen-stateless-game-target-backups.md), `classic-resource-core` is a lean, zero-internal-dependency leaf crate owning CLASSIC's stateless game-target backup policy (`backup` module, re-exported at the crate root).

*(Historical notes: unwired `DDSAnalyzer` retired under [ADR-0020](../adr/0020-deepen-game-setup-and-fcx-config-checks.md); zero-caller `game_files` retired under [ADR-0013](../adr/0013-consumer-driven-bridge-and-retire-conformance-anchors.md) / [ADR-0024](../adr/0024-stateless-file-io-primitives-and-error-boundaries.md); zero-caller resource classification/enumeration (`ResourceType`, `ResourceInfo`, `ResourceError`, `detect_resource_type`, `enumerate_resources`, `count_resources_by_type`, `validate_resource`), `VersionBackupManager`, and the stateful `BackupManager` wrapper retired under [ADR-0026](../adr/0026-deepen-stateless-game-target-backups.md).)*

Game-target backup I/O functions are async and run on the caller's (shared) Tokio runtime; pure path resolution and on-demand "Open CLASSIC Backups" preparation are synchronous. The crate does not own a Tokio runtime or use Durable Publication.

Reference: [`AGENTS.md`](../../AGENTS.md).

---

## Purpose And Scope

Use this crate when you need to:

- validate a game installation root for game-target backup operations
- inspect, create, restore, or remove per-target game-folder backups (`XSE`, `ReShade`, `Vulkan`, `ENB`) under `<game_root>/CLASSIC_Backups`
- run a backup mutation plus immediate 4-target snapshot refresh with canonical user-facing status prose
- resolve or prepare (creating `<game_root>/CLASSIC_Backups` on demand) the target directory for an "Open CLASSIC Backups" action

Do not use this crate for:

- YAML Data / User Settings / Local Ignore backups (those live under `<Installation Root>/CLASSIC Backup/` and are owned by `classic-config-core` / `classic-user-settings-core` via `classic-durable-publication`)
- texture compliance scanning (owned by [`classic-scangame-core`](classic-scangame-core.md))
- game/documents path discovery or general text file I/O

---

## Public API Surface (`backup` module & root re-exports)

### Constants

- `GAME_BACKUPS_DIR_NAME = "CLASSIC_Backups"` — canonical directory under `<game_root>`
- `INSTALLATION_BACKUPS_DIR_NAME = "CLASSIC Backup"` — fallback installation-level backup directory under `<Installation Root>`

### Types

- `BackupType` — `XSE`, `ReShade`, `Vulkan`, `ENB`
  - `BackupType::ALL: [BackupType; 4]` and `BackupType::all() -> [BackupType; 4]`
  - `index(self) -> usize` (matches `ALL` order)
  - `display_name(self) -> &'static str` (`"Script Extender (XSE)"`, `"ReShade"`, `"Vulkan"`, `"ENB"`)
  - `file_patterns(self) -> &'static [&'static str]`:
    - `XSE`: `&["f4se*.dll", "f4se*_loader.exe", "skse*.dll", "skse*_loader.exe", "sfse*.dll", "sfse*_loader.exe", "xse_*.dll", "xse_*.exe"]`
    - `ReShade`: `&["dxgi.dll", "d3d11.dll", "ReShade*.ini"]`
    - `Vulkan`: `&["vulkan-1.dll", "VkLayer_*.dll"]`
    - `ENB`: `&["d3d11.dll", "d3dcompiler_*.dll", "enbseries.ini", "enblocal.ini", "enbseries"]`
  - `backup_dir_name(self) -> &'static str` (`"XSE_Backup"`, `"ReShade_Backup"`, `"Vulkan_Backup"`, `"ENB_Backup"`)
  - `FromStr<Err = BackupError>` (case-insensitive `"xse"`, `"reshade"`, `"vulkan"`, `"enb"`)
- `BackupOperation` — `Create`, `Restore`, `Remove`, with `in_progress_verb() -> &'static str`
- `BackupInfo` — `{ backup_type, backup_dir, created_at, file_count, exists }` plus `formatted_timestamp() -> Option<String>`
- `BackupTargetSnapshot` — UI-ready per-target projection `{ backup_type, backup_dir, exists, file_count, last_snapshot, query_error }` with `empty()`, `empty_all()`, `from_info()`, `from_error()`
- `BackupOperationOutcome` — `{ backup_type, operation, result: Result<String, String>, refreshed_snapshots: [BackupTargetSnapshot; 4] }`
- `OpenBackupsDir` — `GameBackups(PathBuf)` or `InstallationBackups(PathBuf)`, with `path()`, `into_path()`, `should_create_if_missing()`, and `prepare() -> Result<&Path, BackupError>`
- `BackupError` — `InvalidGameRoot(String)`, `IoError(#[from] std::io::Error)`, `NotFound(String)`, `InvalidPath(String)`, `UnknownBackupType(String)`

### Stateless Functions

- `default_backup_dir(game_root: &Path) -> PathBuf` — `<game_root>/CLASSIC_Backups`
- `validate_game_root(game_root: &Path) -> Result<(), BackupError>` — rejects empty/whitespace, missing, or non-directory paths
- `resolve_open_backups_dir(game_root: Option<&Path>, installation_root: Option<&Path>) -> Option<OpenBackupsDir>` — read-only target resolution:
  1. Valid existing `game_root` directory -> `OpenBackupsDir::GameBackups(<game_root>/CLASSIC_Backups)`
  2. Otherwise, if `<Installation Root>/CLASSIC Backup` already exists -> `OpenBackupsDir::InstallationBackups(...)`
  3. Otherwise -> `None` (never creates `<Installation Root>/CLASSIC_Backups`)
- `prepare_open_backups_dir(game_root: Option<&Path>, installation_root: Option<&Path>) -> Result<Option<OpenBackupsDir>, BackupError>` — resolves via `resolve_open_backups_dir` and calls `target.prepare()` to create `<game_root>/CLASSIC_Backups` on demand when applicable
- `inspect_backup(game_root: &Path, backup_type: BackupType) -> Result<BackupInfo, BackupError>`
- `inspect_all_backups(game_root: &Path) -> Result<[BackupTargetSnapshot; 4], BackupError>`
- `create_backup(game_root: &Path, backup_type: BackupType) -> Result<BackupInfo, BackupError>`
- `restore_backup(game_root: &Path, backup_type: BackupType) -> Result<usize, BackupError>`
- `remove_backup(game_root: &Path, backup_type: BackupType) -> Result<(), BackupError>`
- `execute_backup_operation(game_root: &Path, backup_type: BackupType, operation: BackupOperation) -> BackupOperationOutcome`
- `format_operation_success(backup_type, operation, file_count) -> String` and `format_operation_error(backup_type, operation, error) -> String`

---

## Safety & Behavioral Invariants

- **Root validation**: Every inspect/create/restore/remove call validates `game_root` before touching the filesystem, preventing fallback into an installation root or CWD.
- **Case-insensitive matching & symlink safety**: Top-level entries in `game_root` match ASCII case-insensitively with `*` globs. File patterns match only regular files; directory patterns (`enbseries`) match only directories and copy recursively. Symlinks are skipped during matching, counting, copying, and restoring.
- **Stage-then-swap creation**: `create_backup` counts regular matching files before creating `CLASSIC_Backups` or touching any existing snapshot. Matching files/directories are copied into a sibling staging directory and swapped into place (retaining and restoring the previous backup if the swap fails).
- **Merge/overwrite restore**: `restore_backup` copies backed-up regular files and nested directory contents (such as `enbseries/...`) into `game_root`, overwriting backed-up files while preserving unrelated user files.
- **Empty backup handling**: `file_count` counts regular files recursively. An empty backup directory reports `exists: false` and `file_count: 0`, cannot be restored (`BackupError::NotFound`), and can still be cleaned up idempotently via `remove_backup`.

---

## Dependencies And Callers

Direct `[dependencies]` (guarded by `tests/game_file_dependency_boundary.rs`):

- `tokio` (`features = ["fs"]`)
- `chrono`
- `thiserror`

Zero internal workspace crate dependencies (`classic-shared-core`, `classic-file-io-core`, and `classic-durable-publication` are all excluded).

Callers:

- `classic-cpp-bridge` (`src/files.rs`: `create_game_backup`, `restore_game_backup`, `remove_game_backup`, `prepare_open_backups_dir`) consumed by `classic-gui`
- `classic-iced` (`src/workspaces/backups/`)
- `classic-tui` (`src/app/backup_workflow.rs`)
