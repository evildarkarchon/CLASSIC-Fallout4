#pragma once

#include <QObject>
#include <QString>

class SignalHub;
class ThreadManager;
class GameFilesWorker;

/// Controller that orchestrates Game Setup Intake and canonical Game Setup Report publishing.
///
/// Follows the same pattern as ScanController: creates a GameFilesWorker,
/// moves it to a QThread via ThreadManager, and relays signals to the UI.
class GameFilesController : public QObject {
    Q_OBJECT

public:
    explicit GameFilesController(SignalHub* signalHub, ThreadManager* threadManager, QObject* parent = nullptr);

    /// Start a settings-backed Game Setup scan and canonical report write in a background thread.
    /// @param classicRoot CLASSIC Installation Root used by Rust.
    void startScan(const QString& classicRoot);

    /// @return true if a scan is currently in progress.
    bool isScanning() const;

signals:
    void scanStarted();
    void scanProgress(float percent, const QString& status);
    void scanFinished(const QString& output, bool requiresAttention, uint32_t totalChecks, bool reportWritten,
                      const QString& reportPath, const QString& reportFilename, const QString& writeError);
    void scanError(const QString& message);

private slots:
    void onWorkerFinished(const QString& output, bool requiresAttention, uint32_t totalChecks, bool reportWritten,
                          const QString& reportPath, const QString& reportFilename, const QString& writeError);
    void onWorkerError(const QString& message);

private:
    bool m_scanning = false;
    SignalHub* m_signalHub = nullptr;
    ThreadManager* m_threadManager = nullptr;
};
