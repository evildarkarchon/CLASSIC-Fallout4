#pragma once

#include <QObject>
#include <QString>

/// Worker object for stateless game-target backup, restore, and remove operations
/// on a background QThread.
///
/// Follows the moveToThread() pattern used by ScanWorker and GameFilesWorker:
/// BackupController creates the worker, moves it to a QThread via ThreadManager,
/// invokes `runOperation` once the thread starts, and quits the thread as soon
/// as the one-shot call returns.
class BackupWorker : public QObject {
    Q_OBJECT

public:
    enum class Operation {
        Create,
        Restore,
        Remove,
    };

    explicit BackupWorker(QObject* parent = nullptr);

public slots:
    /// Execute a single stateless game-target backup operation via CXX.
    ///
    /// Emits `completed` on success or `error` on failure, never allowing
    /// exceptions to escape the worker thread.
    void runOperation(Operation operation, const QString& gameRoot, const QString& backupType);

signals:
    /// Emitted after a successful backup/restore/remove operation.
    void completed(const QString& message);

    /// Emitted when an operation fails with an error.
    void error(const QString& error);
};
