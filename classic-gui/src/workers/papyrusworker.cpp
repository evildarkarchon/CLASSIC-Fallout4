#include "papyrusworker.h"
#include "core/rust_qt_bridge.h"

#include <QDebug>
#include <QTimer>

#include <optional>

#include "classic_cxx_bridge/scanner.h"
#include "rust/cxx.h"

namespace {
PapyrusMonitorStats toMonitorStats(const classic::scanner::PapyrusStatsDto& dto)
{
    return PapyrusMonitorStats{
        dto.dumps,
        dto.stacks,
        dto.warnings,
        dto.errors,
        dto.lines_processed,
        dto.dumps_stacks_ratio,
    };
}
} // namespace

struct PapyrusWorker::Impl {
    std::optional<rust::Box<classic::scanner::CxxPapyrusMonitor>> monitor;
};

PapyrusWorker::PapyrusWorker(QObject* parent, int pollIntervalMs)
    : QObject(parent)
    , m_impl(std::make_unique<Impl>())
    , m_pollIntervalMs(pollIntervalMs > 0 ? pollIntervalMs : kDefaultPollIntervalMs)
{
    qRegisterMetaType<PapyrusMonitorStats>("PapyrusMonitorStats");
}

PapyrusWorker::~PapyrusWorker()
{
    stop();
}

void PapyrusWorker::start(const QString& logPath)
{
    stop();
    m_logPath = logPath;

    try {
        m_impl->monitor.emplace(classic::scanner::papyrus_monitor_new(classic::toRustString(logPath)));
        qDebug() << "PapyrusWorker: monitoring started for" << logPath;

        // Run an immediate first poll so Waiting / Attached / ReadError state renders without
        // waiting for the first periodic QTimer tick.
        onPollTimer();

        if (!m_impl->monitor.has_value()) {
            return;
        }

        if (!m_timer) {
            m_timer = new QTimer(this);
            connect(m_timer, &QTimer::timeout, this, &PapyrusWorker::onPollTimer);
        }
        m_timer->start(m_pollIntervalMs);
    } catch (const rust::Error& e) {
        emit monitoringError(QString::fromUtf8(e.what()));
    } catch (const std::exception& e) {
        emit monitoringError(QString::fromUtf8(e.what()));
    }
}

void PapyrusWorker::stop()
{
    if (m_timer && m_timer->isActive()) {
        m_timer->stop();
    }

    if (m_impl && m_impl->monitor.has_value()) {
        qDebug() << "PapyrusWorker: monitoring stopped";
        m_impl->monitor.reset();
    }
}

void PapyrusWorker::onPollTimer()
{
    if (!m_impl || !m_impl->monitor.has_value()) {
        return;
    }

    try {
        const auto step = classic::scanner::papyrus_monitor_poll(**m_impl->monitor);
        switch (step.kind) {
        case classic::scanner::PapyrusPollEventKind::NoChange:
            break;
        case classic::scanner::PapyrusPollEventKind::Waiting:
            emit waitingForLog(m_logPath);
            break;
        case classic::scanner::PapyrusPollEventKind::Attached:
        case classic::scanner::PapyrusPollEventKind::Updated:
            emit statsUpdated(toMonitorStats(step.stats));
            emit monitoringActive(m_logPath);
            break;
        case classic::scanner::PapyrusPollEventKind::Rotated:
            emit statsUpdated(toMonitorStats(step.stats));
            emit logRotated(m_logPath);
            break;
        case classic::scanner::PapyrusPollEventKind::ReadError:
            emit monitoringError(classic::toQString(step.error_message));
            break;
        }
    } catch (const rust::Error& e) {
        emit monitoringError(QString::fromUtf8(e.what()));
    } catch (const std::exception& e) {
        emit monitoringError(QString::fromUtf8(e.what()));
    }
}
