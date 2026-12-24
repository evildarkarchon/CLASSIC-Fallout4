#include "backupcontroller.h"
#include "core/threadmanager.h"

#include <QThread>

namespace {

QString backupTargetDisplayName(const QString& backupType)
{
    const QString normalized = backupType.trimmed().toLower();
    if (normalized == QStringLiteral("xse")) {
        return QStringLiteral("Script Extender (XSE)");
    }
    if (normalized == QStringLiteral("reshade")) {
        return QStringLiteral("ReShade");
    }
    if (normalized == QStringLiteral("vulkan")) {
        return QStringLiteral("Vulkan");
    }
    if (normalized == QStringLiteral("enb")) {
        return QStringLiteral("ENB");
    }
    return backupType.trimmed();
}

QString formatOperationStartedMessage(BackupWorker::Operation operation, const QString& backupType)
{
    const QString target = backupTargetDisplayName(backupType);
    switch (operation) {
    case BackupWorker::Operation::Create:
        return target.isEmpty() ? QStringLiteral("Backing up files...")
                                : QStringLiteral("Backing up %1...").arg(target);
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

void BackupController::onWorkerCompleted(const QString& message)
{
    m_busy = false;
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("backup_operation"));
    }
    emit operationCompleted(message);
}

void BackupController::onWorkerError(const QString& error)
{
    m_busy = false;
    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("backup_operation"));
    }
    emit operationError(error);
}
