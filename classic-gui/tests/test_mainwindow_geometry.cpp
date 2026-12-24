#include <QFile>
#include <QRegularExpression>
#include <QtTest/QtTest>

class MainWindowGeometryTests : public QObject {
    Q_OBJECT

private slots:
    void main_tab_minimum_geometry_constant_matches_default_layout();
    /// GUI production code never constructs or writes raw first-party geometry paths.
    void gui_production_has_no_raw_user_settings_geometry_paths();
    void tab_bar_configuration_is_responsive_for_narrow_windows();
    void custom_folder_handlers_refresh_results_directories();
    void entering_results_tab_forces_report_reload();
    void crash_scan_status_bar_tracks_scan_statistics();
    void first_run_path_detection_treats_invalid_directories_as_unresolved();
    void first_run_bootstraps_and_updates_local_yaml();
    void manual_path_dialog_validates_before_accepting();
};

void MainWindowGeometryTests::main_tab_minimum_geometry_constant_matches_default_layout()
{
    const QString headerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.h");
    QFile file(headerPath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(headerPath)));

    const QString headerText = QString::fromUtf8(file.readAll());
    const QRegularExpression entryRegex(QStringLiteral(R"(\{\s*(\d+)\s*,\s*(\d+)\s*\},\s*//\s*Main Options)"));
    const QRegularExpressionMatch match = entryRegex.match(headerText);
    QVERIFY2(match.hasMatch(), "Main Options tab minimum geometry entry not found");

    QCOMPARE(match.captured(1).toInt(), 640);
    QCOMPARE(match.captured(2).toInt(), 500);
}

void MainWindowGeometryTests::gui_production_has_no_raw_user_settings_geometry_paths()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(!sourceText.contains(QStringLiteral("UI.window_geometry.")),
             "GUI production code must not construct raw first-party geometry paths");
    QVERIFY2(!sourceText.contains(QStringLiteral("yaml_ops_set_bool_setting")) &&
                 !sourceText.contains(QStringLiteral("yaml_ops_set_integer_setting")) &&
                 !sourceText.contains(QStringLiteral("yaml_ops_save_file")),
             "GUI production code must not mutate first-party User Settings through generic YAML operations");
}

void MainWindowGeometryTests::tab_bar_configuration_is_responsive_for_narrow_windows()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());

    QVERIFY2(sourceText.contains(QStringLiteral("setElideMode(Qt::ElideRight)")),
             "Expected tab bar elide mode configuration was not found");
    QVERIFY2(sourceText.contains(QStringLiteral("setExpanding(true)")),
             "Expected tab bar expanding configuration was not found");
}

void MainWindowGeometryTests::custom_folder_handlers_refresh_results_directories()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());

    const auto extractFunctionBody = [&](const QString& signature) -> QString {
        const QString marker = QStringLiteral("void MainWindow::") + signature;
        const qsizetype start = sourceText.indexOf(marker);
        if (start < 0) {
            return {};
        }

        const qsizetype nextFunction = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::"), start + marker.size());
        const qsizetype end = (nextFunction < 0) ? sourceText.size() : nextFunction;
        return sourceText.mid(start, end - start);
    };

    const QString browseBody = extractFunctionBody(QStringLiteral("onBrowseCustom()"));
    QVERIFY2(!browseBody.isEmpty(), "Could not locate MainWindow::onBrowseCustom()");
    QVERIFY2(browseBody.contains(QStringLiteral("initResultsReportDir();")),
             "onBrowseCustom should refresh Results report directories after updating custom path");

    const QString editedBody = extractFunctionBody(QStringLiteral("onCustomFolderEdited()"));
    QVERIFY2(!editedBody.isEmpty(), "Could not locate MainWindow::onCustomFolderEdited()");
    QVERIFY2(editedBody.contains(QStringLiteral("initResultsReportDir();")),
             "onCustomFolderEdited should refresh Results report directories after updating custom path");
}

void MainWindowGeometryTests::entering_results_tab_forces_report_reload()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const auto extractFunctionBody = [&](const QString& signature) -> QString {
        const QString marker = QStringLiteral("void MainWindow::") + signature;
        const qsizetype start = sourceText.indexOf(marker);
        if (start < 0) {
            return {};
        }

        const qsizetype nextFunction = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::"), start + marker.size());
        const qsizetype end = (nextFunction < 0) ? sourceText.size() : nextFunction;
        return sourceText.mid(start, end - start);
    };

    const QString body = extractFunctionBody(QStringLiteral("onTabChanged(int index)"));
    QVERIFY2(!body.isEmpty(), "Could not locate MainWindow::onTabChanged(int index)");
    QVERIFY2(body.contains(QStringLiteral("index == (TAB_COUNT - 1)")),
             "onTabChanged should gate forced refresh on the Results tab index");
    QVERIFY2(body.contains(QStringLiteral("m_resultsController->refreshReports();")),
             "onTabChanged should force a Results report reload when entering the Results tab");
}

void MainWindowGeometryTests::crash_scan_status_bar_tracks_scan_statistics()
{
    const QString headerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.h");
    QFile headerFile(headerPath);
    QVERIFY2(headerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(headerPath)));

    const QString headerText = QString::fromUtf8(headerFile.readAll());
    QVERIFY2(headerText.contains(QStringLiteral("QElapsedTimer m_crashScanTimer")),
             "MainWindow should keep a crash-scan elapsed timer for status updates");
    QVERIFY2(headerText.contains(QStringLiteral("int m_crashScanLogsCompleted")),
             "MainWindow should track completed crash-log count for status updates");
    QVERIFY2(headerText.contains(QStringLiteral("int m_crashScanTotalLogs")),
             "MainWindow should track total crash-log count for status updates");

    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    const auto extractFunctionBody = [&](const QString& signature) -> QString {
        const QString marker = QStringLiteral("void MainWindow::") + signature;
        const qsizetype start = sourceText.indexOf(marker);
        if (start < 0) {
            return {};
        }

        const qsizetype nextFunction = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::"), start + marker.size());
        const qsizetype end = (nextFunction < 0) ? sourceText.size() : nextFunction;
        return sourceText.mid(start, end - start);
    };

    const QString crashScanProgressBody = extractFunctionBody(
        QStringLiteral("onCrashScanProgress(float percent, const QString& status, int completed, int total)"));
    QVERIFY2(!crashScanProgressBody.isEmpty(), "Could not locate MainWindow::onCrashScanProgress(float percent, const "
                                               "QString& status, int completed, int total)");

    const QString scanProgressBody =
        extractFunctionBody(QStringLiteral("onScanProgress(float percent, const QString& status)"));
    QVERIFY2(!scanProgressBody.isEmpty(),
             "Could not locate MainWindow::onScanProgress(float percent, const QString& status)");

    QVERIFY2(sourceText.contains(QStringLiteral("logs scanned")),
             "Crash scan status text should include scanned-log statistics");
    QVERIFY2(sourceText.contains(QStringLiteral("elapsed")),
             "Crash scan status text should include elapsed time statistics");
    QVERIFY2(sourceText.contains(QStringLiteral("onCrashScanProgress")),
             "Crash scan status should update scanned-log stats during live progress events");
    QVERIFY2(sourceText.contains(QStringLiteral("completed, int total")),
             "Crash scan progress updates should carry structured completed and total counts");
    QVERIFY2(crashScanProgressBody.contains(
                 QStringLiteral("m_crashScanLogsCompleted = qMax(m_crashScanLogsCompleted, qMin(completed, total));")),
             "Crash scan progress updates should keep completed-log counts monotonic when total is known");
    QVERIFY2(crashScanProgressBody.contains(
                 QStringLiteral("m_crashScanLogsCompleted = qMax(m_crashScanLogsCompleted, completed);")),
             "Crash scan progress updates should keep completed-log counts monotonic when total is unknown");
    QVERIFY2(scanProgressBody.contains(QStringLiteral("m_crashScanLogsCompleted")),
             "Crash scan status formatting should read tracked completed-log counts");
    QVERIFY2(!crashScanProgressBody.contains(QStringLiteral("progressCompletedEstimate")),
             "Crash scan progress handling should not infer completed-log counts from percent progress");
}

void MainWindowGeometryTests::first_run_path_detection_treats_invalid_directories_as_unresolved()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("classic::scangame::plan_first_run_game_setup_intake(")),
             "First-run path detection should delegate eligibility, trigger rules, and directory checks to Rust core");
    QVERIFY2(!sourceText.contains(QStringLiteral("scangame::run_game_setup_intake(")),
             "First-run path detection must not call retired classic::scangame::run_game_setup_intake");
}

void MainWindowGeometryTests::first_run_bootstraps_and_updates_local_yaml()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    const auto extractFunctionBody = [&](const QString& signature) -> QString {
        const QString marker = QStringLiteral("void MainWindow::") + signature;
        const qsizetype start = sourceText.indexOf(marker);
        if (start < 0) {
            return {};
        }

        const qsizetype nextFunction = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::"), start + marker.size());
        const qsizetype end = (nextFunction < 0) ? sourceText.size() : nextFunction;
        return sourceText.mid(start, end - start);
    };

    QVERIFY2(!sourceText.contains(QStringLiteral("classic::config::save_local_yaml_paths")),
             "First-run setup must not write Game Local Facts (ADR-0020); User Settings is the sole persisted path store");

    const QString firstRunBody = extractFunctionBody(QStringLiteral("checkFirstRunPaths()"));
    QVERIFY2(!firstRunBody.isEmpty(), "Could not locate MainWindow::checkFirstRunPaths()");

    const qsizetype intakePlan = firstRunBody.indexOf(QStringLiteral("plan_first_run_game_setup_intake("));
    const qsizetype unifiedDialog = firstRunBody.indexOf(QStringLiteral("GameSetupIntakeDialog dialog"));
    const qsizetype normalizePaths = firstRunBody.indexOf(QStringLiteral("normalize_accepted_game_setup_paths("));
    const qsizetype acceptedCommit = firstRunBody.indexOf(QStringLiteral("GuiUserSettings::commit"));

    QVERIFY2(intakePlan >= 0 && unifiedDialog > intakePlan && normalizePaths > unifiedDialog &&
                 acceptedCommit > normalizePaths,
             "First-run setup should plan in Rust, open one unified intake dialog, normalize accepted paths, and commit");
    QVERIFY2(!firstRunBody.contains(QStringLiteral("saveLocalYamlPaths")),
             "First-run setup must not write Local.yaml");
    QVERIFY2(!firstRunBody.contains(QStringLiteral("QMessageBox::question")),
             "First-run setup must not show the retired Step 1 confirmation QMessageBox");
    QVERIFY2(!firstRunBody.contains(QStringLiteral("QStringLiteral(\"game_root\")")),
             "First-run setup must not format raw game_root Vocabulary Tokens");
    QVERIFY2(!firstRunBody.contains(QStringLiteral("QStringLiteral(\"docs_root\")")),
             "First-run setup must not format raw docs_root Vocabulary Tokens");
    QVERIFY2(firstRunBody.contains(QStringLiteral("plan.existing_game_executable")),
             "Accepted setup paths should normalize against saved plan.existing_game_executable");
    QVERIFY2(firstRunBody.contains(QStringLiteral("changes.iniFolder")),
             "Accepted setup paths should keep iniFolder synchronized with documentsRoot");
    QVERIFY2(firstRunBody.contains(QStringLiteral("if (dialog.exec() != QDialog::Accepted)")),
             "Skipping or cancelling the unified dialog should return before User Settings is written");
    QVERIFY2(firstRunBody.contains(QStringLiteral("reloadSettings();")),
             "A successful startup-path commit should route its refresh through reloadSettings()");
    QVERIFY2(!firstRunBody.contains(QStringLiteral("GuiUserSettings::open")),
             "checkFirstRunPaths() should delegate its post-commit read-only reload to reloadSettings()");
    QVERIFY2(!firstRunBody.contains(QStringLiteral("CLASSIC_Settings.")),
             "First-run setup should not interpret raw User Settings keys");

    const QString initControllersBody = extractFunctionBody(QStringLiteral("initializeControllers()"));
    QVERIFY2(!initControllersBody.isEmpty(), "Could not locate MainWindow::initializeControllers()");
    QVERIFY2(initControllersBody.contains(QStringLiteral("new BackupController(m_threadManager, this)")),
             "initializeControllers should construct stateless BackupController with ThreadManager");
    QVERIFY2(!initControllersBody.contains(QStringLiteral("m_guiSettings.gameSetup.gameRoot")),
             "initializeControllers must not seed cached gameRoot into BackupController");
    QVERIFY2(!sourceText.contains(QStringLiteral("setGameRoot(")),
             "MainWindow must not keep partial setGameRoot synchronization sites");
}

void MainWindowGeometryTests::manual_path_dialog_validates_before_accepting()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/pathdialog.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("validateAndAccept")),
             "GameSetupIntakeDialog should route Save through validation before accepting");
    QVERIFY2(sourceText.contains(QStringLiteral("classic::scangame::validate_game_setup_paths")),
             "GameSetupIntakeDialog should validate both game and documents paths live through Rust");
    QVERIFY2(!sourceText.contains(QStringLiteral("classic::xse::")),
             "GameSetupIntakeDialog must not hardcode F4SE via the retired classic::xse bridge");
    QVERIFY2(sourceText.contains(QStringLiteral("m_lblGameError")) &&
                 sourceText.contains(QStringLiteral("m_lblDocsError")),
             "GameSetupIntakeDialog should display inline validation feedback for both folders");
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-mainwindow-geometry", MainWindowGeometryTests)
#include "test_mainwindow_geometry.moc"
