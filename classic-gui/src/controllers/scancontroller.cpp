#include "scancontroller.h"
#include "core/signalhub.h"
#include "core/threadmanager.h"
#include "workers/scanworker.h"

#include <QMetaObject>
#include <QMetaType>
#include <QPointer>
#include <QThread>

#include <utility>

ScanController::ScanController(SignalHub* signalHub, ThreadManager* threadManager, QObject* parent)
    : QObject(parent)
    , m_signalHub(signalHub)
    , m_threadManager(threadManager)
{
    qRegisterMetaType<classic::gui::ScanRunInstalledYamlDataPresentation>(
        "classic::gui::ScanRunInstalledYamlDataPresentation");
}

void ScanController::setLocalIgnoreRecoveryPrompt(classic::gui::ScanRunLocalIgnoreRecoveryPrompt prompt)
{
    m_localIgnoreRecoveryPrompt = std::move(prompt);
}

classic::gui::ScanRunLocalIgnoreRecoveryChoice ScanController::requestLocalIgnoreRecoveryChoice(
    const classic::gui::ScanRunLocalIgnoreRecoveryPresentation& recovery) const
{
    if (!m_localIgnoreRecoveryPrompt) {
        return classic::gui::ScanRunLocalIgnoreRecoveryChoice::Cancel;
    }
    return m_localIgnoreRecoveryPrompt(recovery);
}

classic::gui::ScanRunLocalIgnoreRecoveryPrompt ScanController::makeLocalIgnoreRecoveryPrompt()
{
    return [controller = QPointer<ScanController>(this)](
               const classic::gui::ScanRunLocalIgnoreRecoveryPresentation& recovery) {
        using Choice = classic::gui::ScanRunLocalIgnoreRecoveryChoice;
        if (!controller) {
            return Choice::Cancel;
        }
        // Load-bearing, not an optimisation: `Qt::BlockingQueuedConnection` self-deadlocks when the
        // source and target threads are the same, which is exactly the case in a single-threaded
        // test that drives this seam directly.
        if (QThread::currentThread() == controller->thread()) {
            return controller->requestLocalIgnoreRecoveryChoice(recovery);
        }

        Choice choice = Choice::Cancel;
        // Keep the Rust pending recovery and observer on the worker stack while the GUI owns the modal
        // prompt. The payload is captured by value and carries only Qt-owned copies — no
        // continuation and no `rust::Box` — which is what makes copying it across the hop safe.
        // No metatype registration is needed because this is the functor overload of
        // `invokeMethod` rather than the string-based one.
        const bool invoked = QMetaObject::invokeMethod(
            controller.data(),
            [controller, recovery, &choice]() {
                if (controller) {
                    choice = controller->requestLocalIgnoreRecoveryChoice(recovery);
                }
            },
            Qt::BlockingQueuedConnection);
        return invoked ? choice : Choice::Cancel;
    };
}

void ScanController::startScan(const QString& installationRoot, const QStringList& targetedInputs)
{
    if (m_scanning || !m_threadManager) {
        return;
    }

    m_scanning = true;
    if (m_signalHub) {
        emit m_signalHub->scanStarted();
    }

    // Create worker and thread
    auto* worker = new ScanWorker(makeLocalIgnoreRecoveryPrompt());
    auto* thread = new QThread();
    m_currentWorker = worker;

    // Connect worker signals to controller slots
    // Launch diagnostics surface through the same warning path as discovery rejections. The
    // connection is queued, so the run does not wait for the user to read them.
    connect(worker, &ScanWorker::launchWarning, this, &ScanController::scanWarning);
    connect(worker, &ScanWorker::progressDetailed, this, &ScanController::scanProgress);
    m_discoveryConnection = connect(
        worker, &ScanWorker::discoveryCompleted, this,
        [this](int total, const QString& warning, const QStringList& reportDirectories) {
            emit scanDiscovered(total);
            if (!warning.isEmpty()) {
                emit scanWarning(warning);
            }
            emit scanReportDirectoriesResolved(reportDirectories);
        },
        Qt::BlockingQueuedConnection);
    connect(worker, &ScanWorker::reportDirectoriesResolved, this, &ScanController::scanReportDirectoriesResolved);
    connect(worker, &ScanWorker::installedYamlDataResolved, this, &ScanController::scanInstalledYamlDataResolved);
    connect(worker, &ScanWorker::logScanned, this, &ScanController::scanLogScanned);
    connect(worker, &ScanWorker::finished, this, &ScanController::onWorkerFinished);
    connect(worker, &ScanWorker::noLogsFound, this, &ScanController::onWorkerNoLogsFound);
    connect(worker, &ScanWorker::cancelled, this, &ScanController::onWorkerCancelled);
    connect(worker, &ScanWorker::error, this, &ScanController::onWorkerError);

    // Start the worker thread and invoke doScan once the thread is running; quit the thread's
    // event loop as soon as this one-shot task returns so it never stays parked idle.
    connect(thread, &QThread::started, worker, [worker, thread, installationRoot, targetedInputs]() {
        worker->doScan(installationRoot, targetedInputs);
        thread->quit();
    });

    m_threadManager->startWorker(QStringLiteral("crash_scan"), thread, worker);
}

void ScanController::cancelScan()
{
    if (m_scanning && m_currentWorker) {
        QObject::disconnect(m_discoveryConnection);
        m_discoveryConnection = {};
        m_currentWorker->requestCancel();
    }
}

void ScanController::onWorkerFinished(int total, int success, int errors, const QString& headline)
{
    m_scanning = false;
    m_currentWorker = nullptr;
    m_discoveryConnection = {};
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("crash_scan"));
    }
    emit scanFinished(total, success, errors, headline);
    if (m_signalHub) {
        emit m_signalHub->scanCompleted();
    }
}

void ScanController::onWorkerNoLogsFound(const QString& headline)
{
    m_scanning = false;
    m_currentWorker = nullptr;
    m_discoveryConnection = {};
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("crash_scan"));
    }
    emit scanNoLogsFound(headline);
    if (m_signalHub) {
        emit m_signalHub->scanNoLogsFound(headline);
    }
}

void ScanController::onWorkerCancelled(const QString& headline)
{
    m_scanning = false;
    m_currentWorker = nullptr;
    m_discoveryConnection = {};
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("crash_scan"));
    }
    emit scanCancelled(headline);
    if (m_signalHub) {
        emit m_signalHub->scanCancelled(headline);
    }
}

void ScanController::onWorkerError(const QString& headline, const QString& richText)
{
    m_scanning = false;
    m_currentWorker = nullptr;
    m_discoveryConnection = {};
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("crash_scan"));
    }
    emit scanError(headline, richText);
    if (m_signalHub) {
        emit m_signalHub->scanError(headline);
    }
}
