#pragma once

#include <QMap>
#include <QString>
#include <QStringList>

#include <optional>
#include <vector>

namespace classic::gui {

/// One structured diagnostic returned while opening or updating GUI User Settings.
struct GuiUserSettingsDiagnostic {
    QString code;
    QString message;
};

/// One Rust-owned selectable User Settings option pairing its canonical token with its core Display Label.
struct GuiUserSettingsOption {
    QString token;
    QString label;
};

/// Rust-owned validation bounds and ordered selectable options consumed by the Settings dialog.
struct GuiUserSettingsValidationMetadata {
    int maxConcurrentScansMax{};
    std::vector<GuiUserSettingsOption> gameVersionOptions;
    std::vector<GuiUserSettingsOption> updateSourceOptions;
};

/// Typed update preferences consumed by the native GUI.
struct GuiUpdatePreferences {
    bool updateCheck{};
    QString updateSource;
};

/// Typed Crash Log Scan User Settings consumed by the native GUI.
struct GuiCrashLogScanSettings {
    bool fcxMode = false;
    bool simplifyLogs = false;
    bool showStatistics = false;
    bool formIdValueLookup = false;
    /// Rust-selected FormID rows that apply to each game's Crash Log Scan.
    ///
    /// Already carries the Fallout 4 VR read rule (shared Fallout4 rows, then legacy
    /// Fallout4VR rows, de-duplicated). The Settings dialog lists this projection and saves
    /// through `GuiUserSettingsChanges::formIdDatabaseSave`; a Crash Log Scan does not read it,
    /// because Crash Log Scan Launch selects the same rows in Rust. The raw stored mapping is
    /// deliberately not projected: no GUI code may pick rows by stored key.
    QMap<QString, QStringList> scanFormIdDatabases;
    bool moveUnsolvedLogs{};
    std::optional<QString> unsolvedLogsDestination;
    std::optional<QString> customScanInput;
    QString gameVersion;
    int maxConcurrentScans{};
};

/// Typed Game Setup User Settings needed by the dialog and scan launch.
struct GuiGameSetupSettings {
    QString managedGame;
    std::optional<QString> gameRoot;
    std::optional<QString> gameExecutable;
    std::optional<QString> documentsRoot;
    std::optional<QString> modsRoot;
    std::optional<QString> resolvedPapyrusLog;
};

/// Stable identity for one maintained native GUI window.
enum class GuiWindow {
    Main,
    Backups,
    Articles,
    Results,
};

/// Widget-independent normal-state size and maximized state for one GUI window.
struct GuiWindowGeometry {
    bool maximized{};
    int width{};
    int height{};
};

/// Typed frontend preferences edited or consumed by the native GUI.
struct GuiFrontendPreferences {
    bool autoSwitchAfterScan{};
    QMap<GuiWindow, GuiWindowGeometry> windowGeometry;
};

/// One revision-cohesive projection of every User Settings group used by the native GUI.
struct GuiUserSettingsSnapshot {
    GuiUpdatePreferences update;
    GuiCrashLogScanSettings scan;
    GuiGameSetupSettings gameSetup;
    GuiFrontendPreferences frontend;
    QString classification;
    QString revision;
    QString commitEligibility;
    std::vector<GuiUserSettingsDiagnostic> diagnostics;
};

/// One selected optional-string update; a selected null value explicitly clears the field.
struct SelectedGuiOptionalString {
    bool selected = false;
    std::optional<QString> value;
};

/// One accepted frontend-state transition for a maintained GUI window.
struct GuiWindowGeometryChange {
    GuiWindow window{};
    GuiWindowGeometry geometry;
};

/// One game's FormID database rows, saved through the Rust game-aware save.
///
/// Rust decides which stored key the rows land under: Fallout 4 VR rows are stored under
/// `Fallout4` and a legacy `Fallout4VR` key is removed (reported as a commit diagnostic);
/// every other game replaces only its own rows.
struct GuiFormIdDatabaseSave {
    QString game;
    QStringList paths;
};

/// Caller-authored GUI changes that are validated and committed as one User Settings Update.
struct GuiUserSettingsChanges {
    std::optional<bool> updateCheck;
    std::optional<QString> updateSource;
    std::optional<bool> autoSwitchAfterScan;
    std::optional<QString> gameVersion;
    SelectedGuiOptionalString gameRoot;
    SelectedGuiOptionalString gameExecutable;
    SelectedGuiOptionalString documentsRoot;
    SelectedGuiOptionalString iniFolder;
    SelectedGuiOptionalString modsRoot;
    SelectedGuiOptionalString customScanInput;
    std::optional<bool> fcxMode;
    std::optional<bool> simplifyLogs;
    std::optional<bool> showStatistics;
    std::optional<bool> formIdValueLookup;
    std::optional<GuiFormIdDatabaseSave> formIdDatabaseSave;
    std::optional<bool> moveUnsolvedLogs;
    SelectedGuiOptionalString unsolvedLogsDestination;
    std::optional<int> maxConcurrentScans;
};

/// Structured result of one explicit GUI User Settings commit.
struct GuiUserSettingsCommitResult {
    QString status;
    QString expectedRevision;
    QString actualRevision;
    std::vector<GuiUserSettingsDiagnostic> diagnostics;
};

/// One core-formatted Silent Startup Migration or Bootstrap log entry.
struct GuiUserSettingsStartupLogEntry {
    QString level;
    QString message;
};

/// Result of single-pass interactive User Settings startup (ADR-0016).
struct GuiUserSettingsInteractiveStartupResult {
    QString migrationStatus;
    std::vector<GuiUserSettingsDiagnostic> migrationDiagnostics;
    QString bootstrapStatus;
    std::vector<GuiUserSettingsDiagnostic> bootstrapDiagnostics;
    std::vector<GuiUserSettingsStartupLogEntry> logEntries;
    GuiUserSettingsSnapshot snapshot;
};

/// Thin Qt-facing adapter over the cohesive Rust-owned GUI User Settings contract.
class GuiUserSettings final {
public:
    /// Returns all GUI-consumed Rust-owned published defaults without filesystem access.
    static GuiUserSettingsSnapshot publishedDefaults();

    /// Returns Rust-owned validation bounds and ordered selectable options for Settings controls.
    static GuiUserSettingsValidationMetadata validationMetadata();

    /// Returns whether a user-supplied path is absolute under the cross-platform Rust core rule.
    static bool isAbsoluteUserPath(const QString& path);

    /// Opens all GUI-consumed typed groups from one source revision without persistence.
    static GuiUserSettingsSnapshot open(const QString& classicRoot);

    /// Runs single-pass Silent Startup Migration and Silent Startup Bootstrap, returning both
    /// outcomes together with the final cohesive GUI snapshot (ADR-0016).
    static GuiUserSettingsInteractiveStartupResult prepareInteractiveStartup(const QString& classicRoot);

    /// Validates and atomically commits all selected changes against `expectedRevision`.
    ///
    /// Passing `"missing"` explicitly authorizes first-run bootstrap-with-update; any
    /// disk-revision drift (external edit, deletion, creation, or corruption) returns
    /// `"conflict"` without writing. Operational publication failures propagate as bridge
    /// exceptions and never partially persist selected fields. A `"committed"` result may
    /// carry non-rejecting effect diagnostics (for example
    /// `legacy_formid_databases_key_removed`) that the caller should show the user.
    static GuiUserSettingsCommitResult commit(const QString& classicRoot, const QString& expectedRevision,
                                              const GuiUserSettingsChanges& changes);

    /// Commits one accepted geometry transition through the Rust-owned bounded retry operation.
    ///
    /// The supplied snapshot is refreshed after success so subsequent GUI actions consume the
    /// revision published by this transition.
    static GuiUserSettingsCommitResult commitFrontendTransition(const QString& classicRoot,
                                                                GuiUserSettingsSnapshot& snapshot,
                                                                const GuiWindowGeometryChange& transition);
};

} // namespace classic::gui
