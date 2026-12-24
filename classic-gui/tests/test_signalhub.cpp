#include <QMetaMethod>
#include <QMetaObject>
#include <QSignalSpy>
#include <QStringList>
#include <QtTest/QtTest>

#include "core/signalhub.h"

class SignalHubTests : public QObject {
    Q_OBJECT

private slots:
    void instance_returns_same_singleton_reference();
    void scanStarted_signal_is_emitted();
    void scanCompleted_signal_is_emitted();
    void scanNoLogsFound_signal_carries_expected_message();
    void scanCancelled_signal_carries_expected_message();
    void scanError_signal_carries_expected_message();
    void settingsChanged_signal_is_emitted();
    void retired_signals_are_not_declared();
};

void SignalHubTests::instance_returns_same_singleton_reference()
{
    SignalHub& first = SignalHub::instance();
    SignalHub& second = SignalHub::instance();
    QCOMPARE(&first, &second);
}

void SignalHubTests::scanStarted_signal_is_emitted()
{
    SignalHub& hub = SignalHub::instance();
    QSignalSpy spy(&hub, &SignalHub::scanStarted);

    const bool invoked = QMetaObject::invokeMethod(&hub, "scanStarted", Qt::DirectConnection);

    QVERIFY(invoked);
    QCOMPARE(spy.count(), 1);
}

void SignalHubTests::scanCompleted_signal_is_emitted()
{
    SignalHub& hub = SignalHub::instance();
    QSignalSpy spy(&hub, &SignalHub::scanCompleted);

    const bool invoked = QMetaObject::invokeMethod(&hub, "scanCompleted", Qt::DirectConnection);

    QVERIFY(invoked);
    QCOMPARE(spy.count(), 1);
}

void SignalHubTests::scanNoLogsFound_signal_carries_expected_message()
{
    SignalHub& hub = SignalHub::instance();
    QSignalSpy spy(&hub, &SignalHub::scanNoLogsFound);

    const bool invoked = QMetaObject::invokeMethod(&hub, "scanNoLogsFound", Qt::DirectConnection,
                                                   Q_ARG(QString, QStringLiteral("No crash logs found")));

    QVERIFY(invoked);
    QCOMPARE(spy.count(), 1);
    QCOMPARE(spy.takeFirst().at(0).toString(), QStringLiteral("No crash logs found"));
}

void SignalHubTests::scanCancelled_signal_carries_expected_message()
{
    SignalHub& hub = SignalHub::instance();
    QSignalSpy spy(&hub, &SignalHub::scanCancelled);

    const bool invoked = QMetaObject::invokeMethod(&hub, "scanCancelled", Qt::DirectConnection,
                                                   Q_ARG(QString, QStringLiteral("Scan cancelled")));

    QVERIFY(invoked);
    QCOMPARE(spy.count(), 1);
    QCOMPARE(spy.takeFirst().at(0).toString(), QStringLiteral("Scan cancelled"));
}

void SignalHubTests::scanError_signal_carries_expected_message()
{
    SignalHub& hub = SignalHub::instance();
    QSignalSpy spy(&hub, &SignalHub::scanError);

    const bool invoked = QMetaObject::invokeMethod(&hub, "scanError", Qt::DirectConnection,
                                                   Q_ARG(QString, QStringLiteral("Scan failed")));

    QVERIFY(invoked);
    QCOMPARE(spy.count(), 1);
    QCOMPARE(spy.takeFirst().at(0).toString(), QStringLiteral("Scan failed"));
}

void SignalHubTests::settingsChanged_signal_is_emitted()
{
    SignalHub& hub = SignalHub::instance();
    QSignalSpy spy(&hub, &SignalHub::settingsChanged);

    const bool invoked = QMetaObject::invokeMethod(&hub, "settingsChanged", Qt::DirectConnection);

    QVERIFY(invoked);
    QCOMPARE(spy.count(), 1);
}

void SignalHubTests::retired_signals_are_not_declared()
{
    const QMetaObject& meta = SignalHub::staticMetaObject;

    QCOMPARE(meta.indexOfSignal(QMetaObject::normalizedSignature("scanProgress(float,QString)").constData()), -1);
    QCOMPARE(meta.indexOfSignal(QMetaObject::normalizedSignature("gameChanged(QString)").constData()), -1);
    QCOMPARE(meta.indexOfSignal(QMetaObject::normalizedSignature("fileWatchTriggered(QString)").constData()), -1);

    QStringList declaredSignals;
    for (int i = meta.methodOffset(); i < meta.methodCount(); ++i) {
        const QMetaMethod method = meta.method(i);
        if (method.methodType() == QMetaMethod::Signal) {
            declaredSignals.append(QString::fromLatin1(method.methodSignature()));
        }
    }
    declaredSignals.sort();

    QStringList expectedSignals{
        QStringLiteral("scanCancelled(QString)"),
        QStringLiteral("scanCompleted()"),
        QStringLiteral("scanError(QString)"),
        QStringLiteral("scanNoLogsFound(QString)"),
        QStringLiteral("scanStarted()"),
        QStringLiteral("settingsChanged()"),
    };
    expectedSignals.sort();

    QCOMPARE(declaredSignals, expectedSignals);
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_GUILESS_TEST("classic-gui-test-signalhub", SignalHubTests)
#include "test_signalhub.moc"
