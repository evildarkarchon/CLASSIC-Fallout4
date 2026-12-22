#include <QLabel>
#include <QtTest/QtTest>

#include "widgets/reportmetadatawidget.h"

class ReportMetadataWidgetTests : public QObject {
    Q_OBJECT

private slots:
    void setMetadata_and_clear_update_labels();
};

void ReportMetadataWidgetTests::setMetadata_and_clear_update_labels()
{
    ReportMetadataWidget widget;
    widget.setMetadata(QStringLiteral("2024-01-15 08:30:45"), QStringLiteral("1.5 KB"));

    QLabel* dateLabel = nullptr;
    QLabel* sizeLabel = nullptr;
    for (auto* label : widget.findChildren<QLabel*>()) {
        const QString text = label->text();
        if (text.startsWith(QStringLiteral("<b>Date:</b>"))) {
            dateLabel = label;
        } else if (text.startsWith(QStringLiteral("<b>Size:</b>"))) {
            sizeLabel = label;
        }
    }

    QVERIFY(dateLabel);
    QVERIFY(sizeLabel);

    QCOMPARE(dateLabel->text(), QStringLiteral("<b>Date:</b> 2024-01-15 08:30:45"));
    QCOMPARE(sizeLabel->text(), QStringLiteral("<b>Size:</b> 1.5 KB"));

    bool hasIssues = false;
    bool hasStatus = false;
    for (auto* label : widget.findChildren<QLabel*>()) {
        if (label->text().startsWith(QStringLiteral("<b>Issues:</b>"))) {
            hasIssues = true;
        }
        if (label->text().startsWith(QStringLiteral("<b>Status:</b>"))) {
            hasStatus = true;
        }
    }
    QVERIFY(!hasIssues);
    QVERIFY(!hasStatus);

    widget.clear();
    QCOMPARE(dateLabel->text(), QStringLiteral("<b>Date:</b> --"));
    QCOMPARE(sizeLabel->text(), QStringLiteral("<b>Size:</b> --"));
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-reportmetadata", ReportMetadataWidgetTests)
#include "test_reportmetadatawidget.moc"
