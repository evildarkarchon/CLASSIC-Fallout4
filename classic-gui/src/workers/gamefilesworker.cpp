#include "gamefilesworker.h"
#include "core/rust_qt_bridge.h"

#include "classic_cxx_bridge/scangame.h"
#include "rust/cxx.h"

GameFilesWorker::GameFilesWorker(QObject* parent)
    : QObject(parent)
{
}

void GameFilesWorker::doScan(const QString& classicRoot)
{
    // Emit indeterminate progress -- Game Setup Intake + texture scan runs as one Rust workflow call.
    emit progress(-1.0f, QStringLiteral("Scanning game setup and textures..."));

    try {
        const auto result =
            classic::scangame::run_game_setup_scan_and_write_report(classic::toRustString(classicRoot));

        emit progress(100.0f, QStringLiteral("Complete"));
        emit finished(classic::toQString(result.rendered_report), result.requires_attention, result.total_checks,
                      result.report_written, classic::toQString(result.report_path),
                      classic::toQString(result.report_filename), classic::toQString(result.write_error));

    } catch (const rust::Error& e) {
        emit error(QString::fromUtf8(e.what()));
    } catch (const std::exception& e) {
        emit error(QString::fromUtf8(e.what()));
    } catch (...) {
        // Keep non-standard bridge exceptions from escaping the worker thread.
        emit error(QStringLiteral("unknown error"));
    }
}
