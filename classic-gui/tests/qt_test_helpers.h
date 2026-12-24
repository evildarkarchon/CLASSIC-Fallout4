#pragma once

#include <QApplication>
#include <QMessageBox>
#include <QObject>
#include <QSet>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QWidget>

#include <atomic>
#include <functional>
#include <utility>

namespace classic::gui::test {

/// Captures `qWarning` messages during a test scope and restores the prior Qt message handler on exit.
///
/// Optionally flips `releaseFlag` to `true` as soon as a warning containing `needle` is observed
/// (used by timeout-wait tests that want to release a slow worker immediately after the warning logs).
struct ScopedQtWarningCapture {
    inline static QStringList* activeWarnings = nullptr;
    inline static std::atomic<bool>* activeReleaseFlag = nullptr;
    inline static QString activeNeedle;

    QtMessageHandler previous = nullptr;
    QStringList warnings;

    explicit ScopedQtWarningCapture(std::atomic<bool>* releaseFlag = nullptr, QString needle = {})
    {
        activeWarnings = &warnings;
        activeReleaseFlag = releaseFlag;
        activeNeedle = std::move(needle);
        previous = qInstallMessageHandler([](QtMsgType type, const QMessageLogContext&, const QString& msg) {
            if (type == QtWarningMsg) {
                if (activeWarnings != nullptr) {
                    activeWarnings->append(msg);
                }
                if (activeReleaseFlag != nullptr && !activeNeedle.isEmpty() && msg.contains(activeNeedle)) {
                    activeReleaseFlag->store(true, std::memory_order_release);
                }
            }
        });
    }

    ~ScopedQtWarningCapture()
    {
        qInstallMessageHandler(previous);
        activeWarnings = nullptr;
        activeReleaseFlag = nullptr;
        activeNeedle.clear();
    }

    ScopedQtWarningCapture(const ScopedQtWarningCapture&) = delete;
    ScopedQtWarningCapture& operator=(const ScopedQtWarningCapture&) = delete;
};

/// Polls top-level widgets on a 10 ms `QTimer` and accepts each modal `QMessageBox` once,
/// recording its `windowTitle()` in `titles`.
///
/// An optional `onIdleTick` callback runs when no unhandled `QMessageBox` was found on a tick
/// (for driving an outer modal dialog such as `SettingsDialog`). Stops automatically on destruction.
class ScopedModalMessageBoxDriver {
public:
    explicit ScopedModalMessageBoxDriver(QObject* context, std::function<void()> onIdleTick = {})
        : m_onIdleTick(std::move(onIdleTick))
    {
        m_timer.setInterval(10);
        QObject::connect(&m_timer, &QTimer::timeout, context, [this]() { poll(); });
    }

    ~ScopedModalMessageBoxDriver() { m_timer.stop(); }

    ScopedModalMessageBoxDriver(const ScopedModalMessageBoxDriver&) = delete;
    ScopedModalMessageBoxDriver& operator=(const ScopedModalMessageBoxDriver&) = delete;

    void start() { m_timer.start(); }
    void stop() { m_timer.stop(); }

    void reset()
    {
        titles.clear();
        m_dismissed.clear();
    }

    QStringList titles;

private:
    void poll()
    {
        for (QWidget* widget : QApplication::topLevelWidgets()) {
            if (auto* box = qobject_cast<QMessageBox*>(widget)) {
                if (!m_dismissed.contains(box)) {
                    m_dismissed.insert(box);
                    titles.append(box->windowTitle());
                    box->accept();
                    return;
                }
            }
        }
        if (m_onIdleTick) {
            m_onIdleTick();
        }
    }

    QTimer m_timer;
    QSet<QWidget*> m_dismissed;
    std::function<void()> m_onIdleTick;
};

} // namespace classic::gui::test
