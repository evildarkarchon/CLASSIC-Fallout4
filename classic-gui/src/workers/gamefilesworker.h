#pragma once

#include <cstdint>
#include <QMetaType>
#include <QObject>
#include <QString>
#include <QStringList>

/// Flat, Qt-native Display Content projection of `classic::scangame::GameSetupScanReportDto`.
/// Produced on the worker thread and delivered to the UI thread via `finished`.
struct GameSetupScanDisplayResult {
    /// Frozen `GameSetupDisplaySeverity` Vocabulary Token:
    /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
    QString severity;
    /// Core-owned Display Label for `GameSetupIntakeStatus`.
    QString statusLabel;
    /// Whether the underlying intake result requires user attention.
    bool requiresAttention = false;
    /// Single-line core-owned completion or failure headline.
    QString headline;
    /// Core-owned structured summary lines (status, 6-state check breakdown,
    /// and saved path or write-failure notice).
    QStringList detailLines;
    uint32_t totalChecks = 0;
    uint32_t passedChecks = 0;
    uint32_t warningChecks = 0;
    uint32_t failedChecks = 0;
    uint32_t actionRequiredChecks = 0;
    uint32_t skippedChecks = 0;
    uint32_t unsupportedChecks = 0;
    /// Whether Durable Publication persisted the Markdown report to disk.
    bool reportWritten = false;
    /// Full path to the saved Game Setup Report when written.
    QString reportPath;
    /// Canonical hyphenated filename when written.
    QString reportFilename;
    /// Error detail when `reportWritten` is false.
    QString writeError;
    /// Unified in-app report body (`intake.rendered_report`), preserved even on write failure.
    QString reportBody;
};

Q_DECLARE_METATYPE(GameSetupScanDisplayResult)

/// Worker object for Game Setup Intake, texture dimension compliance scanning,
/// and Game Setup Report publishing on a background QThread.
///
/// Follows the same moveToThread() pattern as ScanWorker: the controller
/// creates the worker, moves it to a QThread, and connects signals/slots.
/// The worker calls `classic::scangame::run_game_setup_scan_and_write_report`,
/// which runs settings-backed intake, resolves the XSE log hint internally,
/// scans unpacked DDS and BA2 DX10 textures for multiple-of-4 dimension
/// compliance, publishes the canonical Game Setup Report via Durable Publication,
/// and projects core-owned completion Display Content.
class GameFilesWorker : public QObject {
    Q_OBJECT

public:
    explicit GameFilesWorker(QObject* parent = nullptr);

public slots:
    /// Run Game Setup Intake and write the canonical Game Setup Report via CXX.
    ///
    /// Called from the QThread once it starts. Emits progress/finished/error
    /// signals back to the controller on the main thread.
    /// @param classicRoot CLASSIC Installation Root used by Rust.
    void doScan(const QString& classicRoot);

signals:
    /// Emitted periodically to indicate scan progress.
    void progress(float percent, const QString& status);

    /// Emitted when the scan completes (including write-failure and fatal-error outcomes
    /// projected by Rust core into `GameSetupScanDisplayResult`).
    void finished(const GameSetupScanDisplayResult& result);

    /// Emitted when the scan fails with an unrecoverable FFI exception.
    void error(const QString& message);
};
