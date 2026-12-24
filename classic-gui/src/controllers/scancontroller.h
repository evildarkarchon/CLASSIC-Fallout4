#pragma once

#include <QMetaObject>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QStringList>

#include <functional>
#include <memory>

#include "workers/scanrunpresentation.h"

class QThread;
class SignalHub;
class ThreadManager;
class ScanWorker;

class ScanController : public QObject {
    Q_OBJECT

public:
    explicit ScanController(SignalHub* signalHub, ThreadManager* threadManager, QObject* parent = nullptr);
    ~ScanController() override;

    /// Installs the GUI-thread prompt used to choose how a paused Local Ignore recovery continues.
    void setLocalIgnoreRecoveryPrompt(classic::gui::ScanRunLocalIgnoreRecoveryPrompt prompt);

    /// Starts one scan of the Installation Root through Rust's Crash Log Scan Launch.
    ///
    /// An empty `targetedInputs` list is a Standard scan whose base folder is `installationRoot`; a
    /// non-empty one is a Targeted scan of exactly those inputs. The worker thread launches the
    /// request, so Rust reads the saved User Settings, the FCX setup context, and the XSE log
    /// itself; the GUI resolves none of them for a Crash Log Scan.
    void startScan(const QString& installationRoot, const QStringList& targetedInputs = {});
    void cancelScan();

    /// Builds the prompt handed to a ScanWorker so a paused recovery is decided on the GUI thread.
    ///
    /// The returned callable is invoked on the worker thread while Rust still holds the single-use
    /// continuation. It marshals only the message and the run's reset availability across, blocks
    /// until the GUI thread answers, and returns a typed decision; no continuation or discovery
    /// state crosses the boundary. Every failure to reach a live controller resolves to `Cancel`,
    /// which mutates nothing.
    [[nodiscard]] classic::gui::ScanRunLocalIgnoreRecoveryPrompt makeLocalIgnoreRecoveryPrompt();

signals:
    void scanDiscovered(int totalLogs);
    void scanLogScanned(int index, bool success, const QString& logPath);
    /// Relays a completed run's counts together with Rust's pre-projected single-row headline.
    void scanFinished(int total, int success, int errors, const QString& headline);
    void scanNoLogsFound(const QString& headline);
    void scanCancelled(const QString& headline);
    void scanError(const QString& headline, const QString& richText);
    void scanWarning(const QString& message);
    void scanProgress(float percent, const QString& status, int completed, int total);
    void scanReportDirectoriesResolved(const QStringList& reportDirs);
    /// Relays the immutable Installed YAML Data selected for the active run to GUI consumers.
    void scanInstalledYamlDataResolved(const classic::gui::ScanRunInstalledYamlDataPresentation& installedYamlData);

private slots:
    void onWorkerFinished(int total, int success, int errors, const QString& headline);
    /// Completes GUI cleanup for the expected no-logs terminal lifecycle state.
    void onWorkerNoLogsFound(const QString& headline);
    /// Completes GUI cleanup for an expected safe-seam cancellation without presenting an error.
    void onWorkerCancelled(const QString& headline);
    void onWorkerError(const QString& headline, const QString& richText);

private:
    struct GuiDispatchGate;

    /// Runs the configured recovery prompt on the controller's GUI thread, defaulting safely to cancellation.
    ///
    /// The presentation is passed through untouched: the controller marshals the run's question, it
    /// does not decide it, and it never withdraws a decision the run offered or adds one it did not.
    [[nodiscard]] classic::gui::ScanRunLocalIgnoreRecoveryChoice
    requestLocalIgnoreRecoveryChoice(const classic::gui::ScanRunLocalIgnoreRecoveryPresentation& recovery) const;

    /// Returns the active run's abortable GUI-dispatch gate, allocating a fresh one when idle.
    [[nodiscard]] std::shared_ptr<GuiDispatchGate> ensureGuiDispatchGate();

    /// Dispatches `work` to `controller`'s GUI thread via `Qt::QueuedConnection` and waits on `gate`
    /// until `work` finishes or `gate` is aborted by cancellation/teardown.
    static bool dispatchToGuiThreadAbortable(const QPointer<ScanController>& controller, QThread* targetThread,
                                             const std::shared_ptr<GuiDispatchGate>& gate,
                                             std::function<void()> work);

    /// Resets active scan bookkeeping and reaps the one-shot worker thread before emitting terminal signals.
    void finishWorkerRun();

    bool m_scanning = false;
    SignalHub* m_signalHub = nullptr;
    ThreadManager* m_threadManager = nullptr;
    QPointer<ScanWorker> m_currentWorker;
    QMetaObject::Connection m_discoveryConnection;
    std::shared_ptr<GuiDispatchGate> m_guiDispatchGate;
    classic::gui::ScanRunLocalIgnoreRecoveryPrompt m_localIgnoreRecoveryPrompt;
};
