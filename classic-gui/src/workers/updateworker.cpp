#include "updateworker.h"
#include "core/rust_qt_bridge.h"

#include "classic_cxx_bridge/update.h"
#include "rust/cxx.h"

#include <exception>

UpdateWorker::UpdateWorker(QObject* parent)
    : QObject(parent)
{
    qRegisterMetaType<AppUpdateDisplayResult>("AppUpdateDisplayResult");
}

void UpdateWorker::checkForUpdates(const QString& currentVersion)
{
    AppUpdateDisplayResult result;

    try {
        const QByteArray versionUtf8 = currentVersion.toUtf8();
        const auto dto = classic::update::check_app_updates(
            rust::Str(versionUtf8.constData(), static_cast<std::size_t>(versionUtf8.size())));

        result.outcome = classic::toQString(dto.outcome);
        result.severity = classic::toQString(dto.severity);
        result.label = classic::toQString(dto.label);
        result.headline = classic::toQString(dto.headline);
        result.detailLines.reserve(static_cast<qsizetype>(dto.detail_lines.size()));
        for (const auto& line : dto.detail_lines) {
            result.detailLines.push_back(classic::toQString(line));
        }
        result.ctaUrl = classic::toQString(dto.cta_url);
        result.isActionable = dto.is_actionable;
    } catch (const rust::Error& e) {
        result.outcome = QString::fromUtf8(kOutcomeFailed);
        result.severity = QStringLiteral("failure");
        result.label = QStringLiteral("Update check failed");
        result.headline = QString::fromUtf8(e.what());
    } catch (const std::exception& e) {
        result.outcome = QString::fromUtf8(kOutcomeFailed);
        result.severity = QStringLiteral("failure");
        result.label = QStringLiteral("Update check failed");
        result.headline = QString::fromUtf8(e.what());
    } catch (...) {
        result.outcome = QString::fromUtf8(kOutcomeFailed);
        result.severity = QStringLiteral("failure");
        result.label = QStringLiteral("Update check failed");
        result.headline = QStringLiteral("Unknown error");
    }

    emit updateCheckCompleted(result);
}
