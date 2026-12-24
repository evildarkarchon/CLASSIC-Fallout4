#include "backupcontroller.h"
#include "core/threadmanager.h"

#include <QThread>

namespace {

QString formatOperationStartedMessage(BackupWorker::Operation operation, const QString& backupType)
{
    const QString target = BackupController::targetDisplayName(backupType);
    switch (operation) {
    case BackupWorker::Operation::Create:
        return target.isEmpty() ? QStringLiteral("Creating backup...")
                                : QStringLiteral("Creating %1 backup...").arg(target);
    case BackupWorker::Operation::Restore:
        return target.isEmpty() ? QStringLiteral("Restoring backup...")
                                : QStringLiteral("Restoring %1 backup...").arg(target);
    case BackupWorker::Operation::Remove:
        return target.isEmpty() ? QStringLiteral("Removing backup...")
                                : QStringLiteral("Removing %1 backup...").arg(target);
    }
    return QStringLiteral("Running backup operation...");
}

} // namespace

QString BackupController::targetDisplayName(const QString& backupType)
{
    const QString normalized = backupType.trimmed().toLower();
    for (const auto& target : kBackupTargets) {
        if (normalized == QLatin1String(target.id)) {
            return QString::fromLatin1(target.displayName);
        }
    }
    return backupType.trimmed();
}

BackupController::BackupController(ThreadManager* threadManager, QObject* parent)
    : QObject(parent)
    , m_threadManager(threadManager)
{
}

void BackupController::backup(const QString& gameRoot, const QString& backupType)
{
    startOperation(BackupWorker::Operation::Create, gameRoot, backupType);
}

void BackupController::restore(const QString& gameRoot, const QString& backupType)
{
    startOperation(BackupWorker::Operation::Restore, gameRoot, backupType);
}

void BackupController::remove(const QString& gameRoot, const QString& backupType)
{
    startOperation(BackupWorker::Operation::Remove, gameRoot, backupType);
}

void BackupController::startOperation(BackupWorker::Operation operation, const QString& gameRoot,
                                      const QString& backupType)
{
    if (m_busy || !m_threadManager) {
        return;
    }

    m_busy = true;
    emit operationStarted(formatOperationStartedMessage(operation, backupType));

    auto* worker = new BackupWorker();
    auto* thread = new QThread();

    connect(worker, &BackupWorker::completed, this, &BackupController::onWorkerCompleted);
    connect(worker, &BackupWorker::error, this, &BackupController::onWorkerError);

    // Invoke the one-shot backup operation once the thread is running and quit its event loop
    // immediately on return so the worker thread never stays parked idle.
    connect(thread, &QThread::started, worker, [worker, thread, operation, gameRoot, backupType]() {
        worker->runOperation(operation, gameRoot, backupType);
        thread->quit();
    });

    m_threadManager->startWorker(QStringLiteral("backup_operation"), thread, worker);
}

void BackupController::finishOperation()
{
    m_busy = false;
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("backup_operation"));
    }
}

void BackupController::onWorkerCompleted(const QString& message)
{
    finishOperation();
    emit operationCompleted(message);
}

void BackupController::onWorkerError(const QString& error)
{
    finishOperation();
    emit operationError(error);
}
