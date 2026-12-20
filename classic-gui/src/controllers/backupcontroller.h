#pragma once

#include <QObject>
#include <QString>

class SignalHub;

/// Controller for game-target file backup, restore, and remove operations.
///
/// Thin Qt wrapper over the stateless `classic::files::*_game_backup` bridge
/// functions for the 4 backup categories (XSE, ReShade, Vulkan, ENB).
///
/// Backup type strings recognized by the CXX bridge: "xse",
/// "reshade", "vulkan", "enb".
class BackupController : public QObject {
    Q_OBJECT

public:
    /// Create a backup controller for the given game root directory.
    /// @param gameRoot Root directory of the game installation.
    /// @param signalHub Optional SignalHub for global event routing.
    /// @param parent Qt parent object.
    explicit BackupController(const QString& gameRoot, SignalHub* signalHub = nullptr, QObject* parent = nullptr);

    /// @return The game root path this controller was initialized with.
    QString gameRoot() const;

    /// Update the game root path (e.g. after settings change).
    void setGameRoot(const QString& gameRoot);

public slots:
    /// Create a backup of the specified type.
    void backup(const QString& backupType);

    /// Restore a backup of the specified type.
    void restore(const QString& backupType);

    /// Remove a backup of the specified type.
    void remove(const QString& backupType);

signals:
    /// Emitted after a successful backup/restore/remove operation.
    void operationCompleted(const QString& message);

    /// Emitted when an operation fails with an error.
    void operationError(const QString& error);

private:
    QString m_gameRoot;
    SignalHub* m_signalHub = nullptr;
};
