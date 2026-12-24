#include "gamefilescontroller.h"
#include "core/threadmanager.h"

#include <QThread>

GameFilesController::GameFilesController(ThreadManager* threadManager, QObject* parent)
    : QObject(parent)
    , m_threadManager(threadManager)
{
    qRegisterMetaType<GameSetupScanDisplayResult>("GameSetupScanDisplayResult");
}

void GameFilesController::startScan(const QString& classicRoot)
{
    if (m_scanning || !m_threadManager) {
        return;
    }

    m_scanning = true;

    // Create worker and thread (same pattern as ScanController)
    auto* worker = new GameFilesWorker();
    auto* thread = new QThread();

    // Connect worker signals to controller slots
    connect(worker, &GameFilesWorker::progress, this, &GameFilesController::scanProgress);
    connect(worker, &GameFilesWorker::finished, this, &GameFilesController::onWorkerFinished);
    connect(worker, &GameFilesWorker::error, this, &GameFilesController::onWorkerError);

    // Start the worker thread; invoke doScan once the thread is running and quit its event loop
    // as soon as this one-shot task returns so it never stays parked idle.
    connect(thread, &QThread::started, worker, [worker, thread, classicRoot]() {
        worker->doScan(classicRoot);
        thread->quit();
    });

    m_threadManager->startWorker(QStringLiteral("game_files_scan"), thread, worker);
}

void GameFilesController::onWorkerFinished(const GameSetupScanDisplayResult& result)
{
    m_scanning = false;
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("game_files_scan"));
    }
    // Game Setup Reports are displayed in their own dialog rather than routed into Results (ADR-0025).
    emit scanFinished(result);
}

void GameFilesController::onWorkerError(const QString& message)
{
    m_scanning = false;
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("game_files_scan"));
    }
    emit scanError(message);
}
