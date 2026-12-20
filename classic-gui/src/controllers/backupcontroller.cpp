#include "backupcontroller.h"
#include "core/rust_qt_bridge.h"
#include "core/signalhub.h"

#include "classic_cxx_bridge/files.h"
#include "rust/cxx.h"

BackupController::BackupController(const QString& gameRoot, SignalHub* signalHub, QObject* parent)
    : QObject(parent)
    , m_gameRoot(gameRoot)
    , m_signalHub(signalHub)
{
}

QString BackupController::gameRoot() const
{
    return m_gameRoot;
}

void BackupController::setGameRoot(const QString& gameRoot)
{
    m_gameRoot = gameRoot;
}

void BackupController::backup(const QString& backupType)
{
    try {
        const auto message = classic::files::create_game_backup(classic::toRustString(m_gameRoot),
                                                                classic::toRustString(backupType));
        emit operationCompleted(classic::toQString(message));
    } catch (const rust::Error& e) {
        emit operationError(QString::fromUtf8(e.what()));
    }
}

void BackupController::restore(const QString& backupType)
{
    try {
        const auto message = classic::files::restore_game_backup(classic::toRustString(m_gameRoot),
                                                                 classic::toRustString(backupType));
        emit operationCompleted(classic::toQString(message));
    } catch (const rust::Error& e) {
        emit operationError(QString::fromUtf8(e.what()));
    }
}

void BackupController::remove(const QString& backupType)
{
    try {
        const auto message = classic::files::remove_game_backup(classic::toRustString(m_gameRoot),
                                                                classic::toRustString(backupType));
        emit operationCompleted(classic::toQString(message));
    } catch (const rust::Error& e) {
        emit operationError(QString::fromUtf8(e.what()));
    }
}
