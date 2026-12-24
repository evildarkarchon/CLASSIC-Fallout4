#include "scancontroller.h"
#include "core/signalhub.h"
#include "core/threadmanager.h"
#include "workers/scanworker.h"

#include <QMetaObject>
#include <QMetaType>
#include <QPointer>
#include <QThread>

#include <condition_variable>
#include <exception>
#include <mutex>
#include <utility>

struct ScanController::GuiDispatchGate {
    std::mutex mutex;
    std::condition_variable cv;
    bool aborted = false;

    void abort()
    {
        {
            std::lock_guard<std::mutex> lock(mutex);
            aborted = true;
        }
        cv.notify_all();
    }
};

ScanController::ScanController(SignalHub* signalHub, ThreadManager* threadManager, QObject* parent)
    : QObject(parent)
    , m_signalHub(signalHub)
    , m_threadManager(threadManager)
{
    qRegisterMetaType<classic::gui::ScanRunInstalledYamlDataPresentation>(
        "classic::gui::ScanRunInstalledYamlDataPresentation");
}

ScanController::~ScanController()
{
    if (m_guiDispatchGate) {
        m_guiDispatchGate->abort();
    }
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

std::shared_ptr<ScanController::GuiDispatchGate> ScanController::ensureGuiDispatchGate()
{
    if (m_scanning && m_guiDispatchGate) {
        return m_guiDispatchGate;
    }
    if (m_guiDispatchGate) {
        std::lock_guard<std::mutex> lock(m_guiDispatchGate->mutex);
        if (!m_guiDispatchGate->aborted) {
            return m_guiDispatchGate;
        }
    }
    m_guiDispatchGate = std::make_shared<GuiDispatchGate>();
    return m_guiDispatchGate;
}

bool ScanController::dispatchToGuiThreadAbortable(const QPointer<ScanController>& controller, QThread* targetThread,
                                                  const std::shared_ptr<GuiDispatchGate>& gate,
                                                  std::function<void()> work)
{
    if (!gate) {
        return false;
    }

    std::unique_lock<std::mutex> lock(gate->mutex);
    if (gate->aborted || !controller) {
        return false;
    }

    // Load-bearing, not an optimisation: waiting for a queued dispatch onto the current thread
    // would self-deadlock, which is exactly the case in single-threaded tests driving this seam.
    if (QThread::currentThread() == targetThread) {
        lock.unlock();
        work();
        return true;
    }

    struct CallState {
        bool completed = false;
        std::exception_ptr exception;
    };
    auto call = std::make_shared<CallState>();

    // Enqueue while holding `gate->mutex` so `gate->abort()` is strictly ordered either before
    // this enqueue (causing the early return above) or after it (waking `cv.wait` immediately).
    // `gate->mutex` is never held while `work()` runs on the GUI thread.
    const bool invoked = QMetaObject::invokeMethod(
        controller.data(),
        [controller, gate, call, work = std::move(work)]() mutable {
            {
                std::lock_guard<std::mutex> guiLock(gate->mutex);
                if (gate->aborted || !controller) {
                    return;
                }
            }
            std::exception_ptr caught;
            try {
                work();
            } catch (...) {
                caught = std::current_exception();
            }
            {
                std::lock_guard<std::mutex> guiLock(gate->mutex);
                call->exception = caught;
                call->completed = true;
            }
            gate->cv.notify_all();
        },
        Qt::QueuedConnection);

    if (!invoked) {
        return false;
    }

    gate->cv.wait(lock, [&gate, &call]() { return gate->aborted || call->completed; });
    if (gate->aborted || !call->completed) {
        return false;
    }
    const std::exception_ptr exception = call->exception;
    lock.unlock();
    if (exception) {
        std::rethrow_exception(exception);
    }
    return true;
}

classic::gui::ScanRunLocalIgnoreRecoveryPrompt ScanController::makeLocalIgnoreRecoveryPrompt()
{
    auto gate = ensureGuiDispatchGate();
    QThread* const targetThread = thread();
    return [controller = QPointer<ScanController>(this), targetThread, gate = std::move(gate)](
               const classic::gui::ScanRunLocalIgnoreRecoveryPresentation& recovery) {
        using Choice = classic::gui::ScanRunLocalIgnoreRecoveryChoice;
        // Keep the Rust pending recovery and observer on the worker stack while the GUI owns the modal
        // prompt. The payload is captured by value and carries only Qt-owned copies — no
        // continuation and no `rust::Box` — and `choice` lives in a `shared_ptr` so an early abort
        // wakeup can never leave the GUI lambda writing into a returned worker stack frame.
        auto choice = std::make_shared<Choice>(Choice::Cancel);
        const bool completed = dispatchToGuiThreadAbortable(
            controller, targetThread, gate, [controller, recovery, choice]() {
                if (controller) {
                    *choice = controller->requestLocalIgnoreRecoveryChoice(recovery);
                }
            });
        return completed ? *choice : Choice::Cancel;
    };
}

void ScanController::startScan(const QString& installationRoot, const QStringList& targetedInputs)
{
    if (m_scanning || !m_threadManager) {
        return;
    }

    m_scanning = true;
    m_guiDispatchGate = std::make_shared<GuiDispatchGate>();
    const auto runGate = m_guiDispatchGate;
    QThread* const guiThread = thread();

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
    // Run discovery completion on the worker thread and wait on the run's abortable GUI gate so
    // report directory baselines seed before scanning proceeds while cancelScan()/teardown can
    // unblock the worker immediately without deadlocking `ThreadManager::stopAll()`.
    m_discoveryConnection = connect(
        worker, &ScanWorker::discoveryCompleted, worker,
        [controller = QPointer<ScanController>(this), guiThread, runGate](int total, const QString& warning,
                                                                          const QStringList& reportDirectories) {
            dispatchToGuiThreadAbortable(
                controller, guiThread, runGate, [controller, total, warning, reportDirectories]() {
                    if (!controller) {
                        return;
                    }
                    emit controller->scanDiscovered(total);
                    if (!warning.isEmpty()) {
                        emit controller->scanWarning(warning);
                    }
                    emit controller->scanReportDirectoriesResolved(reportDirectories);
                });
        },
        Qt::DirectConnection);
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
    if (m_guiDispatchGate) {
        m_guiDispatchGate->abort();
    }
    if (m_scanning && m_currentWorker) {
        QObject::disconnect(m_discoveryConnection);
        m_discoveryConnection = {};
        m_currentWorker->requestCancel();
    }
}

void ScanController::finishWorkerRun()
{
    m_scanning = false;
    m_currentWorker = nullptr;
    m_discoveryConnection = {};
    m_guiDispatchGate.reset();
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("crash_scan"));
    }
}

void ScanController::onWorkerFinished(int total, int success, int errors, const QString& headline)
{
    finishWorkerRun();
    emit scanFinished(total, success, errors, headline);
    if (m_signalHub) {
        emit m_signalHub->scanCompleted();
    }
}

void ScanController::onWorkerNoLogsFound(const QString& headline)
{
    finishWorkerRun();
    emit scanNoLogsFound(headline);
    if (m_signalHub) {
        emit m_signalHub->scanNoLogsFound(headline);
    }
}

void ScanController::onWorkerCancelled(const QString& headline)
{
    finishWorkerRun();
    emit scanCancelled(headline);
    if (m_signalHub) {
        emit m_signalHub->scanCancelled(headline);
    }
}

void ScanController::onWorkerError(const QString& headline, const QString& richText)
{
    finishWorkerRun();
    emit scanError(headline, richText);
    if (m_signalHub) {
        emit m_signalHub->scanError(headline);
    }
}
