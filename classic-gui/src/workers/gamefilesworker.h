#pragma once

#include <QObject>
#include <QString>

/// Worker object for Game Setup Intake, texture dimension compliance scanning,
/// and Game Setup Report publishing on a background QThread.
///
/// Follows the same moveToThread() pattern as ScanWorker: the controller
/// creates the worker, moves it to a QThread, and connects signals/slots.
/// The worker calls `classic::scangame::run_game_setup_scan_and_write_report`,
/// which runs settings-backed intake, resolves the XSE log hint internally,
/// scans unpacked DDS and BA2 DX10 textures for multiple-of-4 dimension
/// compliance, and publishes the canonical Game Setup Report via Durable Publication.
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

    /// Emitted when the scan completes.
    /// @param output The Rust-rendered Game Setup Intake report body.
    /// @param requiresAttention Whether the intake result requires user attention.
    /// @param totalChecks Number of Game Setup Checks executed.
    /// @param reportWritten Whether Durable Publication persisted the Game Setup Report.
    /// @param reportPath Full path to the saved Game Setup Report when written.
    /// @param reportFilename Canonical hyphenated filename when written.
    /// @param writeError Error detail when `reportWritten` is false.
    void finished(const QString& output, bool requiresAttention, uint32_t totalChecks, bool reportWritten,
                  const QString& reportPath, const QString& reportFilename, const QString& writeError);

    /// Emitted when the scan fails with an unrecoverable error.
    void error(const QString& message);
};
