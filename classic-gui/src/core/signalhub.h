#pragma once

#include <QObject>
#include <QString>

class SignalHub : public QObject {
    Q_OBJECT

public:
    static SignalHub& instance();

signals:
    void scanStarted();
    void scanCompleted();
    void scanNoLogsFound(const QString& message);
    void scanCancelled(const QString& message);
    void scanError(const QString& message);
    void settingsChanged();

private:
    explicit SignalHub(QObject* parent = nullptr);
    Q_DISABLE_COPY_MOVE(SignalHub)
};
