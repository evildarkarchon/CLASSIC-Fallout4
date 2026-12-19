#pragma once

#include <QMetaType>
#include <QObject>
#include <QString>

#include <cstdint>
#include <memory>

class QTimer;

/// Snapshot of live Papyrus log counters transferred between PapyrusWorker and the GUI.
struct PapyrusMonitorStats {
    uint32_t dumps = 0;
    uint32_t stacks = 0;
    uint32_t warnings = 0;
    uint32_t errors = 0;
    uint32_t linesProcessed = 0;
    double dumpsStacksRatio = 0.0;
};

Q_DECLARE_METATYPE(PapyrusMonitorStats)

/// Background worker for live Papyrus Monitor polling.
///
/// Runs on a QThread managed by ThreadManager. Owns a Rust CxxPapyrusMonitor
/// behind a private RAII pImpl, runs an immediate initial poll inside
/// start(logPath), and polls periodically on a QTimer thereafter. Non-fatal
/// ReadError steps emit monitoringError without stopping the timer so
/// monitoring recovers automatically once the file becomes readable again.
class PapyrusWorker : public QObject {
    Q_OBJECT

public:
    static constexpr int kDefaultPollIntervalMs = 1000;

    /// Constructs a worker polling at `pollIntervalMs` (defaults to 1000 ms; non-positive values
    /// fall back to `kDefaultPollIntervalMs`).
    explicit PapyrusWorker(QObject* parent = nullptr, int pollIntervalMs = kDefaultPollIntervalMs);
    ~PapyrusWorker() override;

    PapyrusWorker(const PapyrusWorker&) = delete;
    PapyrusWorker& operator=(const PapyrusWorker&) = delete;

public slots:
    /// Begin (or re-key) monitoring the Papyrus log at the given path.
    /// Runs an immediate initial poll before starting the periodic QTimer.
    void start(const QString& logPath);

    /// Stop the polling timer and release the Rust monitor handle.
    void stop();

signals:
    /// Emitted when Papyrus.0.log does not exist yet or was removed while monitoring.
    void waitingForLog(QString logPath);

    /// Emitted when the monitor attaches to Papyrus.0.log or processes live line updates.
    void monitoringActive(QString logPath);

    /// Emitted with current counters on Attached, Updated, and Rotated poll steps.
    void statsUpdated(const PapyrusMonitorStats& stats);

    /// Emitted when Papyrus.0.log shrank (rotated/truncated) and counters were reset.
    void logRotated(QString logPath);

    /// Emitted on non-fatal I/O errors; polling remains active so monitoring recovers.
    void monitoringError(QString message);

private slots:
    void onPollTimer();

private:
    struct Impl;
    std::unique_ptr<Impl> m_impl;
    QTimer* m_timer = nullptr;
    QString m_logPath;
    int m_pollIntervalMs = kDefaultPollIntervalMs;
};
