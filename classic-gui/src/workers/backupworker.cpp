#include "backupworker.h"
#include "core/rust_qt_bridge.h"

#include "classic_cxx_bridge/files.h"
#include "rust/cxx.h"

#include <exception>

BackupWorker::BackupWorker(QObject* parent)
    : QObject(parent)
{
}

void BackupWorker::runOperation(Operation operation, const QString& gameRoot, const QString& backupType)
{
    try {
        const auto rustGameRoot = classic::toRustString(gameRoot);
        const auto rustBackupType = classic::toRustString(backupType);
        rust::String message;
        switch (operation) {
        case Operation::Create:
            message = classic::files::create_game_backup(rustGameRoot, rustBackupType);
            break;
        case Operation::Restore:
            message = classic::files::restore_game_backup(rustGameRoot, rustBackupType);
            break;
        case Operation::Remove:
            message = classic::files::remove_game_backup(rustGameRoot, rustBackupType);
            break;
        }
        emit completed(classic::toQString(message));
    } catch (const rust::Error& e) {
        emit error(QString::fromUtf8(e.what()));
    } catch (const std::exception& e) {
        emit error(QString::fromUtf8(e.what()));
    } catch (...) {
        emit error(QStringLiteral("Unknown backup error"));
    }
}
