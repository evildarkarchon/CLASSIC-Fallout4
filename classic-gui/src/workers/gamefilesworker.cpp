#include "gamefilesworker.h"
#include "core/rust_qt_bridge.h"

#include "classic_cxx_bridge/scangame.h"
#include "rust/cxx.h"

GameFilesWorker::GameFilesWorker(QObject* parent)
    : QObject(parent)
{
    qRegisterMetaType<GameSetupScanDisplayResult>("GameSetupScanDisplayResult");
}

void GameFilesWorker::doScan(const QString& classicRoot)
{
    // Emit indeterminate progress -- Game Setup Intake + texture scan runs as one Rust workflow call.
    emit progress(-1.0f, QStringLiteral("Scanning game setup and textures..."));

    try {
        const auto result =
            classic::scangame::run_game_setup_scan_and_write_report(classic::toRustString(classicRoot));

        GameSetupScanDisplayResult display;
        display.severity = classic::toQString(result.severity);
        display.statusLabel = classic::toQString(result.status_label);
        display.requiresAttention = result.requires_attention;
        display.headline = classic::toQString(result.headline);
        display.detailLines.reserve(static_cast<qsizetype>(result.detail_lines.size()));
        for (const auto& line : result.detail_lines) {
            display.detailLines.push_back(classic::toQString(line));
        }
        display.totalChecks = result.total_checks;
        display.passedChecks = result.passed_checks;
        display.warningChecks = result.warning_checks;
        display.failedChecks = result.failed_checks;
        display.actionRequiredChecks = result.action_required_checks;
        display.skippedChecks = result.skipped_checks;
        display.unsupportedChecks = result.unsupported_checks;
        display.reportWritten = result.report_written;
        display.reportPath = classic::toQString(result.report_path);
        display.reportFilename = classic::toQString(result.report_filename);
        display.writeError = classic::toQString(result.write_error);
        display.reportBody = classic::toQString(result.report_body);

        emit progress(100.0f, QStringLiteral("Complete"));
        emit finished(display);

    } catch (const rust::Error& e) {
        emit error(QString::fromUtf8(e.what()));
    } catch (const std::exception& e) {
        emit error(QString::fromUtf8(e.what()));
    } catch (...) {
        // Keep non-standard bridge exceptions from escaping the worker thread.
        emit error(QStringLiteral("unknown error"));
    }
}
