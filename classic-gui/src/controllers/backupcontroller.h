#pragma once

#include "workers/backupworker.h"

#include <QObject>
#include <QString>

#include <array>

class ThreadManager;

/// Controller for asynchronous, stateless game-target file backup, restore, and remove operations.
///
/// Thin Qt wrapper over `BackupWorker` and `ThreadManager` delegating to the stateless
/// `classic::files::*_game_backup` bridge functions for the 4 backup categories
/// (XSE, ReShade, Vulkan, ENB) per ADR-0026.
///
/// Backup type strings recognized by the CXX bridge: "xse",
/// "reshade", "vulkan", "enb".
class BackupController : public QObject {
    Q_OBJECT

public:
    struct BackupTargetDescriptor {
        const char* id;
        const char* displayName;
    };

    /// Canonical order and display titles of the 4 game-target backup categories
    /// recognized by `classic::files::*_game_backup`.
    static constexpr std::array<BackupTargetDescriptor, 4> kBackupTargets{{
        {"xse", "Script Extender (XSE)"},
        {"reshade", "ReShade"},
        {"vulkan", "Vulkan"},
        {"enb", "ENB"},
    }};

    /// Returns the canonical display title for `backupType`, or the trimmed input if unknown.
    [[nodiscard]] static QString targetDisplayName(const QString& backupType);

    /// Create an asynchronous backup controller backed by `threadManager`.
    /// @param threadManager Shared worker thread lifecycle manager.
    /// @param parent Qt parent object.
    explicit BackupController(ThreadManager* threadManager, QObject* parent = nullptr);

public slots:
    /// Create a backup of the specified type under `gameRoot`.
    void backup(const QString& gameRoot, const QString& backupType);

    /// Restore a backup of the specified type into `gameRoot`.
    void restore(const QString& gameRoot, const QString& backupType);

    /// Remove a backup of the specified type under `gameRoot`.
    void remove(const QString& gameRoot, const QString& backupType);

signals:
    /// Emitted when an asynchronous backup/restore/remove operation starts.
    void operationStarted(const QString& statusMessage);

    /// Emitted after a successful backup/restore/remove operation.
    void operationCompleted(const QString& message);

    /// Emitted when an operation fails with an error.
    void operationError(const QString& error);

private slots:
    void onWorkerCompleted(const QString& message);
    void onWorkerError(const QString& error);

private:
    void startOperation(BackupWorker::Operation operation, const QString& gameRoot, const QString& backupType);
    void finishOperation();

    bool m_busy = false;
    ThreadManager* m_threadManager = nullptr;
};
