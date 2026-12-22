#include <QLineEdit>
#include <QListWidget>
#include <QPushButton>
#include <QSignalSpy>
#include <QtTest/QtTest>

#include "widgets/reportlistwidget.h"

class ReportListWidgetTests : public QObject {
    Q_OBJECT

private slots:
    void setReports_preserves_catalog_order_and_renders_tooltips_and_new_badges();
    void markReportRead_clears_new_badge_in_place();
    void setReports_preserves_current_selection_when_selected_path_still_exists();
    void search_filter_rebuilds_visible_items();
    void selection_and_toolbar_buttons_emit_expected_signals();
};

namespace {
const QString kRefreshButtonObjectName = QStringLiteral("reportListRefreshButton");
const QString kDeleteButtonObjectName = QStringLiteral("reportListDeleteButton");
const QString kOpenFolderButtonObjectName = QStringLiteral("reportListOpenFolderButton");

ReportListEntry makeEntry(const QString& path, const QString& filename, const QString& timestamp,
                          const QString& size = QStringLiteral("1.0 KB"), bool isNew = false)
{
    ReportListEntry entry;
    entry.path = path;
    entry.filename = filename;
    entry.displayTimestamp = timestamp;
    entry.displaySize = size;
    entry.isNew = isNew;
    return entry;
}
} // namespace

void ReportListWidgetTests::setReports_preserves_catalog_order_and_renders_tooltips_and_new_badges()
{
    ReportListWidget widget;
    auto* list = widget.findChild<QListWidget*>();
    QVERIFY(list);

    // Intentionally non-alphabetical filenames to verify ReportListWidget does NOT clobber
    // canonical newest-first ordering supplied by the Rust Autoscan Report Catalog.
    const QVector<ReportListEntry> entries = {
        makeEntry(QStringLiteral("/logs/alpha-newest-AUTOSCAN.md"), QStringLiteral("alpha-newest-AUTOSCAN.md"),
                  QStringLiteral("2026-04-02 12:00:00"), QStringLiteral("2.0 KB"), true),
        makeEntry(QStringLiteral("/logs/zeta-older-AUTOSCAN.md"), QStringLiteral("zeta-older-AUTOSCAN.md"),
                  QStringLiteral("2026-04-01 08:30:45"), QStringLiteral("1.5 KB"), false),
    };

    widget.setReports(entries);

    QCOMPARE(list->count(), 2);
    QCOMPARE(list->item(0)->data(Qt::UserRole).toString(), QStringLiteral("/logs/alpha-newest-AUTOSCAN.md"));
    QCOMPARE(list->item(1)->data(Qt::UserRole).toString(), QStringLiteral("/logs/zeta-older-AUTOSCAN.md"));

    // First item is NEW.
    QVERIFY(list->item(0)->data(ReportListWidget::NewReportRole).toBool());
    QVERIFY(list->item(0)->data(Qt::ForegroundRole).isValid());
    QVERIFY(list->item(0)->text().endsWith(QStringLiteral("✨")));
    QVERIFY(list->item(0)->toolTip().contains(QStringLiteral("Crash: 2026-04-02 12:00:00")));
    QVERIFY(list->item(0)->toolTip().contains(QStringLiteral("new this session")));

    // Second item is baseline.
    QVERIFY(!list->item(1)->data(ReportListWidget::NewReportRole).toBool());
    QVERIFY(!list->item(1)->data(Qt::ForegroundRole).isValid());
    QCOMPARE(list->item(1)->text(), QStringLiteral("zeta-older-AUTOSCAN.md"));
    QCOMPARE(list->item(1)->toolTip(), QStringLiteral("Crash: 2026-04-01 08:30:45"));
}

void ReportListWidgetTests::markReportRead_clears_new_badge_in_place()
{
    ReportListWidget widget;
    auto* list = widget.findChild<QListWidget*>();
    QVERIFY(list);

    const QString path = QStringLiteral("/logs/crash-2026-04-02-12-00-00-AUTOSCAN.md");
    widget.setReports({makeEntry(path, QStringLiteral("crash-2026-04-02-12-00-00-AUTOSCAN.md"),
                                 QStringLiteral("2026-04-02 12:00:00"), QStringLiteral("1.0 KB"), true)});

    QVERIFY(list->item(0)->data(ReportListWidget::NewReportRole).toBool());
    widget.markReportRead(path);
    QVERIFY(!list->item(0)->data(ReportListWidget::NewReportRole).toBool());
    QVERIFY(!list->item(0)->data(Qt::ForegroundRole).isValid());
    QCOMPARE(list->item(0)->text(), QStringLiteral("crash-2026-04-02-12-00-00-AUTOSCAN.md"));
    QCOMPARE(list->item(0)->toolTip(), QStringLiteral("Crash: 2026-04-02 12:00:00"));
}

void ReportListWidgetTests::setReports_preserves_current_selection_when_selected_path_still_exists()
{
    ReportListWidget widget;
    auto* list = widget.findChild<QListWidget*>();
    QVERIFY(list);

    const QString a = QStringLiteral("/logs/crash-2024-01-15-08-30-45-AUTOSCAN.md");
    const QString b = QStringLiteral("/logs/crash-2025-06-01-12-00-00-AUTOSCAN.md");
    const QVector<ReportListEntry> entries = {
        makeEntry(b, QStringLiteral("crash-2025-06-01-12-00-00-AUTOSCAN.md"), QStringLiteral("2025-06-01 12:00:00")),
        makeEntry(a, QStringLiteral("crash-2024-01-15-08-30-45-AUTOSCAN.md"), QStringLiteral("2024-01-15 08:30:45")),
    };

    widget.setReports(entries);
    list->setCurrentRow(1);
    QCOMPARE(widget.currentReportPath(), a);

    widget.setReports(entries);
    QCOMPARE(widget.currentReportPath(), a);
}

void ReportListWidgetTests::search_filter_rebuilds_visible_items()
{
    ReportListWidget widget;
    auto* list = widget.findChild<QListWidget*>();
    auto* search = widget.findChild<QLineEdit*>();
    QVERIFY(list);
    QVERIFY(search);

    widget.setReports({
        makeEntry(QStringLiteral("/logs/crash-2025-06-01-12-00-00-AUTOSCAN.md"),
                  QStringLiteral("crash-2025-06-01-12-00-00-AUTOSCAN.md"), QStringLiteral("2025-06-01 12:00:00")),
        makeEntry(QStringLiteral("/logs/crash-2024-01-15-08-30-45-AUTOSCAN.md"),
                  QStringLiteral("crash-2024-01-15-08-30-45-AUTOSCAN.md"), QStringLiteral("2024-01-15 08:30:45")),
    });
    QCOMPARE(list->count(), 2);

    search->setText(QStringLiteral("2025-06"));
    QTRY_COMPARE(list->count(), 1);
    QVERIFY(list->item(0)->text().contains(QStringLiteral("2025-06")));

    search->clear();
    QTRY_COMPARE(list->count(), 2);
}

void ReportListWidgetTests::selection_and_toolbar_buttons_emit_expected_signals()
{
    ReportListWidget widget;
    auto* list = widget.findChild<QListWidget*>();
    QVERIFY(list);

    auto* refreshButton = widget.findChild<QPushButton*>(kRefreshButtonObjectName);
    auto* deleteButton = widget.findChild<QPushButton*>(kDeleteButtonObjectName);
    auto* openFolderButton = widget.findChild<QPushButton*>(kOpenFolderButtonObjectName);
    QVERIFY(refreshButton);
    QVERIFY(deleteButton);
    QVERIFY(openFolderButton);

    widget.setReports({
        makeEntry(QStringLiteral("/logs/crash-2025-06-01-12-00-00-AUTOSCAN.md"),
                  QStringLiteral("crash-2025-06-01-12-00-00-AUTOSCAN.md"), QStringLiteral("2025-06-01 12:00:00")),
        makeEntry(QStringLiteral("/logs/crash-2024-01-15-08-30-45-AUTOSCAN.md"),
                  QStringLiteral("crash-2024-01-15-08-30-45-AUTOSCAN.md"), QStringLiteral("2024-01-15 08:30:45")),
    });

    QSignalSpy selectedSpy(&widget, &ReportListWidget::reportSelected);
    QSignalSpy refreshSpy(&widget, &ReportListWidget::refreshRequested);
    QSignalSpy deleteSpy(&widget, &ReportListWidget::deleteRequested);
    QSignalSpy openFolderSpy(&widget, &ReportListWidget::openFolderRequested);

    list->setCurrentRow(0);
    QTRY_COMPARE(selectedSpy.count(), 1);
    QCOMPARE(selectedSpy.takeFirst().at(0).toString(), widget.currentReportPath());

    refreshButton->click();
    QTRY_COMPARE(refreshSpy.count(), 1);

    deleteButton->click();
    QTRY_COMPARE(deleteSpy.count(), 1);
    QCOMPARE(deleteSpy.takeFirst().at(0).toString(), widget.currentReportPath());

    openFolderButton->click();
    QTRY_COMPARE(openFolderSpy.count(), 1);
    QCOMPARE(openFolderSpy.takeFirst().at(0).toString(), widget.currentReportPath());
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-reportlist", ReportListWidgetTests)
#include "test_reportlistwidget.moc"
