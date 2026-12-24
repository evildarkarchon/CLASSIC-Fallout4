#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QRegularExpression>
#include <QtTest/QtTest>

class ScanSettingsWiringTests : public QObject {
    Q_OBJECT

private slots:
    void mainwindow_sources_initial_policy_from_rust_defaults();
    void mainwindow_delegates_xse_log_lookup_to_core();
    void mainwindow_forwards_game_version_to_game_files_controller();
    void game_files_controller_forwards_game_version_to_worker();
    void game_files_worker_forwards_game_version_to_setup_intake();
    void game_files_worker_marks_required_actions_as_attention();
    void game_files_worker_catches_non_standard_exceptions();
    void mainwindow_wires_live_crash_scan_progress_updates();
    void mainwindow_does_not_use_deprecated_vr_mode_setting();
    /// Verifies that explicit remembered-path saves can create a previously declined settings document.
    void mainwindow_bootstraps_missing_settings_when_saving_remembered_paths();
    /// Verifies that detected and manual paths reach one final consent-gated commit.
    void mainwindow_defers_setup_commit_until_manual_completion();
    /// Verifies that the GUI keeps no Installation Root candidate search of its own.
    void mainwindow_locates_installation_root_through_config();
    void main_finds_icon_under_the_config_located_installation_root();
    void mainwindow_preserves_legacy_settings_on_failed_migration();
    void update_worker_declares_not_published_classification();
    void mainwindow_handles_not_published_without_error_dialog();
    void mainwindow_shows_error_details_for_explicit_update_failures();
    void settings_dialog_handles_not_published_as_benign();
    void mainwindow_blocks_game_files_scan_when_paths_unresolved();
    void mainwindow_uses_installation_root_crash_logs_dir();
    void mainwindow_resets_stale_game_exe_path_outside_selected_root();
    void controllers_emit_global_scan_started_signal_on_scan_start();
    void scan_controller_delegates_xse_folder_resolution_to_core();
    void mainwindow_enables_drag_and_drop();
    void mainwindow_forwards_drops_through_targeted_child_event_filter();
    void mainwindow_forwards_drag_moves_through_targeted_child_event_filter();
    void mainwindow_acknowledges_duplicate_non_local_and_unsupported_drops();
    void mainwindow_reports_wrong_tab_drops();
    void mainwindow_passes_targeted_inputs_to_scan_controller();
    void mainwindow_has_clear_targeted_inputs_slot();
    void mainwindow_sizes_clear_targeted_button_to_fit_text();
    void mainwindow_refreshes_layout_when_targeted_list_visibility_changes();
    void mainwindow_wires_scan_warnings_to_user_feedback();
    void mainwindow_includes_last_scan_report_dirs_in_results_setup();
    void mainwindow_seeds_targeted_report_dirs_before_scan_finishes();
    void mainwindow_deduplicates_report_dirs_before_results_setup();
    // Local Ignore recovery wiring is no longer inspected here. `classic-gui-test-scancontroller-recovery`
    // exercises the GUI-thread handoff across a real worker thread, `classic-gui-test-local-ignore-recovery-prompt`
    // drives the actual modal choices, and `classic-gui-test-scanworker-cancellation` runs both
    // decisions plus cancellation through Rust's retained continuation.
    void installed_yaml_data_propagates_from_worker_to_the_window_warning_but_not_the_progress_row();
    void mainwindow_routes_help_through_installed_yaml_data_and_gui_has_no_yaml_ops();
    /// Verifies bundled font registration logs via classic::message::log_warning with no correlationId
    /// and main.cpp has no CLASSIC_CORRELATION_ID plumbing or unreachable catch around init_runtime().
    void gui_startup_and_typography_retire_binding_contract_logging();
    /// Verifies MainWindow populates the Articles tab from classic::links::curated_articles()
    /// with description tooltips, holds zero hardcoded article URLs, and wires MarkdownViewer::linkRejected
    /// to MainWindow::setStatusMessage.
    void mainwindow_populates_articles_from_rust_bridge_and_wires_link_rejected();
    /// Verifies MainWindow retires QTextDocumentFragment::fromHtml / scanRunStatusLine and
    /// ScanWorker consumes Rust's pre-projected status_line and headline while preserving rich-text errors.
    void gui_consumes_pre_projected_status_line_and_headline_without_html_stripping();
    /// Verifies SettingsDialog sources limits, options, and path absoluteness from core without dead AE aliases.
    void settings_dialog_sources_limits_options_and_path_absoluteness_from_core();
    /// Verifies retired SignalHub dependencies, dead controller signals/getters, and no-op Results slot stay gone.
    void controllers_and_dialogs_retire_dead_signalhub_and_unused_seams();
    /// Verifies GameFilesController error path reaps its worker and MainWindow cancels scans before thread teardown.
    void controllers_and_mainwindow_reap_oneshot_workers_and_cancel_on_teardown();
};

void ScanSettingsWiringTests::mainwindow_sources_initial_policy_from_rust_defaults()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const QRegularExpression loadRegex(QStringLiteral(
        R"(void MainWindow::loadInitialSettings\(\)\s*\{\s*m_guiSettings = classic::gui::GuiUserSettings::publishedDefaults\(\);\s*m_updateCheckOnStartup = m_guiSettings\.update\.updateCheck;\s*m_autoSwitchToResultsAfterScan = m_guiSettings\.frontend\.autoSwitchAfterScan;)"));
    QVERIFY2(loadRegex.match(sourceText).hasMatch(),
             "MainWindow should derive no-root policy from the Rust-owned published-default snapshot");
}

void ScanSettingsWiringTests::mainwindow_delegates_xse_log_lookup_to_core()
{
    const QString mainWindowPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile mainWindowFile(mainWindowPath);
    QVERIFY2(mainWindowFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(mainWindowPath)));
    const QString mainWindowSource = QString::fromUtf8(mainWindowFile.readAll());

    // XSE Folder / XSE log lookup now runs entirely inside Rust Game Setup orchestration
    // and Crash Log Scan Launch; MainWindow neither names log files nor calls classic::xse.
    QVERIFY2(!mainWindowSource.contains(QStringLiteral("classic::xse::")),
             "MainWindow must not resolve XSE logs through the retired classic::xse bridge");
    QVERIFY2(!mainWindowSource.contains(QStringLiteral("f4se.log"), Qt::CaseInsensitive) &&
                 !mainWindowSource.contains(QStringLiteral("f4sevr.log"), Qt::CaseInsensitive),
             "MainWindow must not hard-code XSE log file names");
}

void ScanSettingsWiringTests::mainwindow_forwards_game_version_to_game_files_controller()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());

    const QRegularExpression callRegex(
        QStringLiteral(R"(m_gameFilesController->startScan\(\s*m_dataRoot\s*\))"));
    QVERIFY2(callRegex.match(sourceText).hasMatch(),
             "MainWindow should delegate Game Setup scan-and-write to Rust using the Installation Root");
}

void ScanSettingsWiringTests::game_files_controller_forwards_game_version_to_worker()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/controllers/gamefilescontroller.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());

    QVERIFY2(sourceText.contains(QStringLiteral("const QString& classicRoot")),
             "GameFilesController::startScan() should receive the Installation Root for Rust orchestration");
    const QRegularExpression workerCallRegex(QStringLiteral(R"(worker->doScan\(classicRoot\))"));
    QVERIFY2(workerCallRegex.match(sourceText).hasMatch(),
             "GameFilesController should pass the Installation Root directly to its worker");
}

void ScanSettingsWiringTests::game_files_worker_forwards_game_version_to_setup_intake()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/workers/gamefilesworker.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());

    QVERIFY2(sourceText.contains(QStringLiteral("run_game_setup_scan_and_write_report")),
             "GameFilesWorker should invoke the unified Rust Game Setup scan-and-write operation");
    QVERIFY2(sourceText.contains(QStringLiteral("classic::toRustString(classicRoot)")),
             "GameFilesWorker should pass the selected Installation Root to Rust");
    QVERIFY2(!sourceText.contains(QStringLiteral("run_game_setup_intake_from_user_settings")),
             "GameFilesWorker should not call the retired intake-only bridge export");
}

void ScanSettingsWiringTests::game_files_worker_marks_required_actions_as_attention()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/workers/gamefilesworker.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());

    QVERIFY2(sourceText.contains(QStringLiteral("result.requires_attention")),
             "GameFilesWorker should forward Rust-owned requires_attention without re-deriving it in C++");
    QVERIFY2(sourceText.contains(QStringLiteral("result.report_written")),
             "GameFilesWorker should forward Durable Publication report-write status to the GUI");
    QVERIFY2(sourceText.contains(QStringLiteral("result.headline")) &&
                 sourceText.contains(QStringLiteral("result.detail_lines")) &&
                 sourceText.contains(QStringLiteral("result.report_body")),
             "GameFilesWorker should project core-owned GameSetupScanDisplayContent fields");

    const QString mainWindowPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile mainWindowFile(mainWindowPath);
    QVERIFY2(mainWindowFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(mainWindowPath)));
    const QString mainWindowSource = QString::fromUtf8(mainWindowFile.readAll());
    QVERIFY2(!mainWindowSource.contains(QStringLiteral("Game files scan completed:")),
             "MainWindow must consume core-owned GameSetupScanDisplayContent headline instead of composing local completion prose");
}

void ScanSettingsWiringTests::game_files_worker_catches_non_standard_exceptions()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/workers/gamefilesworker.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("catch (...)")),
             "GameFilesWorker should surface non-standard worker exceptions");
    QVERIFY2(sourceText.contains(QStringLiteral("emit error(QStringLiteral(\"unknown error\"))")),
             "GameFilesWorker should report a stable fallback error message");
}

void ScanSettingsWiringTests::mainwindow_wires_live_crash_scan_progress_updates()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const QRegularExpression slotRegex(QStringLiteral(
        R"(onCrashScanProgress\s*\(\s*float\s+percent,\s*const\s+QString&\s+status,\s*int\s+completed,\s*int\s+total\s*\))"));
    QVERIFY2(sourceText.contains(QStringLiteral("&ScanController::scanProgress")),
             "MainWindow should connect crash-scan progress updates from ScanController");
    QVERIFY2(sourceText.contains(QStringLiteral("&MainWindow::onCrashScanProgress")),
             "MainWindow should route crash-scan progress through a dedicated live progress slot");
    QVERIFY2(slotRegex.match(sourceText).hasMatch(),
             "MainWindow should receive structured completed and total counts in the live crash-scan progress slot");
}

void ScanSettingsWiringTests::mainwindow_does_not_use_deprecated_vr_mode_setting()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(!sourceText.contains(QStringLiteral("CLASSIC_Settings.VR Mode")),
             "MainWindow should not read deprecated CLASSIC_Settings.VR Mode");
}

void ScanSettingsWiringTests::mainwindow_bootstraps_missing_settings_when_saving_remembered_paths()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString source = QString::fromUtf8(file.readAll());
    const qsizetype start = source.indexOf(QStringLiteral("void MainWindow::saveRememberedPath"));
    const qsizetype end = source.indexOf(QStringLiteral("\nvoid MainWindow::initResultsReportDir"), start);
    QVERIFY2(start >= 0 && end > start, "saveRememberedPath should be readable as one function body");
    const QString body = source.mid(start, end - start);

    QVERIFY2(body.contains(QStringLiteral("GuiUserSettings::commit(m_dataRoot, m_guiSettings.revision, changes)")) &&
                 !body.contains(QStringLiteral("m_guiSettings.revision == QStringLiteral(\"missing\")")) &&
                 !body.contains(QStringLiteral("bootstrapWithSelectedPaths")) &&
                 !body.contains(QStringLiteral("commitSelectedPaths")),
             "Remembered-path saves should route missing and existing settings through one GuiUserSettings::commit");
}

void ScanSettingsWiringTests::mainwindow_defers_setup_commit_until_manual_completion()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString source = QString::fromUtf8(file.readAll());
    const qsizetype start = source.indexOf(QStringLiteral("void MainWindow::checkFirstRunPaths()"));
    const qsizetype end = source.indexOf(QStringLiteral("\nQString MainWindow::findDataRoot()"), start);
    QVERIFY2(start >= 0 && end > start, "checkFirstRunPaths should be readable as one function body");
    const QString body = source.mid(start, end - start);

    QCOMPARE(body.count(QStringLiteral("GuiUserSettings::commit(")), 1);
    const qsizetype planCall = body.indexOf(QStringLiteral("plan_first_run_game_setup_intake("));
    const qsizetype intakeDialog = body.indexOf(QStringLiteral("GameSetupIntakeDialog dialog"));
    const qsizetype finalCommit = body.indexOf(QStringLiteral("GuiUserSettings::commit("));
    QVERIFY2(planCall >= 0 && intakeDialog > planCall && finalCommit > intakeDialog,
             "First-run intake must plan in a single pass and wait for unified dialog acceptance before committing");
    QVERIFY2(body.contains(QStringLiteral("GuiUserSettings::commit(m_dataRoot, classic::toQString(plan.base_revision), changes)")) &&
                 !body.contains(QStringLiteral("classification == QStringLiteral(\"missing\")")) &&
                 !body.contains(QStringLiteral("bootstrapWithSelectedPaths")) &&
                 !body.contains(QStringLiteral("commitSelectedPaths")),
             "Missing and existing documents should route through one revision-checked GuiUserSettings::commit");
}

void ScanSettingsWiringTests::mainwindow_preserves_legacy_settings_on_failed_migration()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const qsizetype initialStart = sourceText.indexOf(QStringLiteral("void MainWindow::loadInitialSettings()"));
    const qsizetype reloadStart = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::reloadSettings()"), initialStart);
    const qsizetype applyStart =
        sourceText.indexOf(QStringLiteral("\nvoid MainWindow::applyLoadedSettings()"), reloadStart);
    const qsizetype saveStart = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::saveRememberedPath"), applyStart);
    QVERIFY2(initialStart >= 0 && reloadStart > initialStart && applyStart > reloadStart && saveStart > applyStart,
             "loadInitialSettings, reloadSettings, and applyLoadedSettings should be readable as distinct functions");
    const QString initialBody = sourceText.mid(initialStart, reloadStart - initialStart);
    const QString reloadBody = sourceText.mid(reloadStart, applyStart - reloadStart);

    // ADR-0016: The Rust core owns single-pass interactive startup (Silent Startup Migration
    // before Silent Startup Bootstrap, verified backup, and rollback), so MainWindow delegates
    // to GuiUserSettings::prepareInteractiveStartup once at startup without modal bootstrap prompts
    // or redundant startup opens, while post-startup reloads stay strictly read-only.
    QCOMPARE(initialBody.count(QStringLiteral("GuiUserSettings::prepareInteractiveStartup")), 1);
    QVERIFY2(!initialBody.contains(QStringLiteral("GameSetupUserSettings::open")) &&
                 !initialBody.contains(QStringLiteral("GuiUserSettings::open")),
             "MainWindow::loadInitialSettings should not perform redundant startup open calls");
    QVERIFY2(initialBody.contains(QStringLiteral("applyLoadedSettings();")) &&
                 initialBody.contains(QStringLiteral("restoreTabGeometry(initialTab);")),
             "MainWindow::loadInitialSettings should apply settings and restore initial tab geometry");

    QCOMPARE(reloadBody.count(QStringLiteral("GuiUserSettings::open")), 1);
    QVERIFY2(!reloadBody.contains(QStringLiteral("prepareInteractiveStartup")),
             "MainWindow::reloadSettings must stay strictly read-only and never re-run interactive startup");
    QVERIFY2(!reloadBody.contains(QStringLiteral("restoreTabGeometry")),
             "MainWindow::reloadSettings must preserve active window geometry");
    QVERIFY2(reloadBody.contains(QStringLiteral("applyLoadedSettings();")) &&
                 reloadBody.contains(QStringLiteral("presentDegradedUserSettings(this, m_guiSettings);")),
             "MainWindow::reloadSettings should apply reloaded settings and warn once when degraded");

    QVERIFY2(sourceText.contains(
                 QStringLiteral("connect(m_signalHub, &SignalHub::settingsChanged, this, &MainWindow::reloadSettings);")),
             "MainWindow::connectSignals should route SignalHub::settingsChanged to reloadSettings()");

    const qsizetype showSettingsStart = sourceText.indexOf(QStringLiteral("void MainWindow::onShowSettings()"));
    const qsizetype showSettingsEnd = sourceText.indexOf(QStringLiteral("\n}"), showSettingsStart);
    QVERIFY2(showSettingsStart >= 0 && showSettingsEnd > showSettingsStart,
             "onShowSettings should be readable as one function body");
    const QString showSettingsBody = sourceText.mid(showSettingsStart, showSettingsEnd - showSettingsStart);
    QCOMPARE(showSettingsBody.count(QStringLiteral("emit m_signalHub->settingsChanged();")), 1);
    QVERIFY2(!showSettingsBody.contains(QStringLiteral("reloadSettings")) &&
                 !showSettingsBody.contains(QStringLiteral("loadInitialSettings")) &&
                 !showSettingsBody.contains(QStringLiteral("loadSettings")),
             "MainWindow::onShowSettings must emit settingsChanged once without calling reload directly");

    const qsizetype saveRememberedEnd = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::initResultsReportDir"), saveStart);
    QVERIFY2(saveRememberedEnd > saveStart, "saveRememberedPath should be readable as one function body");
    const QString saveRememberedBody = sourceText.mid(saveStart, saveRememberedEnd - saveStart);
    QVERIFY2(saveRememberedBody.contains(QStringLiteral("GuiUserSettings::open(m_dataRoot)")) &&
                 !saveRememberedBody.contains(QStringLiteral("reloadSettings")),
             "saveRememberedPath should retain its targeted read-only snapshot refresh without resetting focus");

    const qsizetype papyrusToggleStart = sourceText.indexOf(QStringLiteral("void MainWindow::onTogglePapyrusMonitor()"));
    const qsizetype papyrusToggleEnd =
        sourceText.indexOf(QStringLiteral("\nvoid MainWindow::startPapyrusWorker"), papyrusToggleStart);
    QVERIFY2(papyrusToggleStart >= 0 && papyrusToggleEnd > papyrusToggleStart,
             "onTogglePapyrusMonitor should be readable as one function body");
    const QString papyrusToggleBody = sourceText.mid(papyrusToggleStart, papyrusToggleEnd - papyrusToggleStart);
    QVERIFY2(papyrusToggleBody.contains(QStringLiteral("GuiUserSettings::open(m_dataRoot)")),
             "onTogglePapyrusMonitor should retain its fresh read-only GuiUserSettings::open lookup");

    QVERIFY2(!sourceText.contains(QStringLiteral("user_settings_migrate_if_required")),
             "MainWindow should use GuiUserSettings::prepareInteractiveStartup instead of standalone migration");
    QVERIFY2(!sourceText.contains(QStringLiteral("Create User Settings")),
             "MainWindow should not present a first-run bootstrap confirmation modal");
    QVERIFY2(sourceText.contains(QStringLiteral(
                 "presentDegradedUserSettings(QWidget* parent, const classic::gui::GuiUserSettingsSnapshot& snapshot)")),
             "Degraded User Settings warning should operate directly on GuiUserSettingsSnapshot");
    QVERIFY2(!sourceText.contains(QStringLiteral("user_settings_plan_migration")) &&
                 !sourceText.contains(QStringLiteral("user_settings_apply_migration")) &&
                 !sourceText.contains(QStringLiteral("user_settings_restore_migration")),
             "MainWindow should not drive a migration plan, approval, or restore");
    QVERIFY2(!sourceText.contains(QStringLiteral("User Settings Migrat")),
             "The silent migration should present no migration dialogs");
    QVERIFY2(!sourceText.contains(QStringLiteral("QFile::rename")) && !sourceText.contains(QStringLiteral("QSaveFile")),
             "MainWindow should not implement migration publication itself");
    QVERIFY2(sourceText.contains(QStringLiteral("startup.logEntries")) &&
                 !sourceText.contains(QStringLiteral("User Settings migration %1")) &&
                 !sourceText.contains(QStringLiteral("User Settings bootstrap %1")),
             "MainWindow::logInteractiveStartupOutcomes should consume core-owned startup.logEntries");
}

void ScanSettingsWiringTests::mainwindow_locates_installation_root_through_config()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString source = QString::fromUtf8(file.readAll());
    // findDataRoot() stays as the GUI adapter seam; mainwindow_defers_setup_commit_until_manual_completion
    // also uses its signature as the end anchor of checkFirstRunPaths().
    const qsizetype start = source.indexOf(QStringLiteral("\nQString MainWindow::findDataRoot() const"));
    const qsizetype end = source.indexOf(QStringLiteral("\n}\n"), start);
    QVERIFY2(start >= 0 && end > start, "findDataRoot should be readable as one function body");
    const QString body = source.mid(start, end - start);

    QVERIFY2(body.contains(QStringLiteral("classic::config::locate_installation_root(")),
             "The Installation Root must come from config's one shared locator");
    QVERIFY2(body.contains(QStringLiteral("QCoreApplication::applicationDirPath()")),
             "The GUI supplies its executable folder as the locator's first input");
    QVERIFY2(!body.contains(QStringLiteral("\"install\"")) && !body.contains(QStringLiteral("parent_path")) &&
                 !body.contains(QStringLiteral("\"CLASSIC Data\"")),
             "The GUI must not keep a private Installation Root candidate search");
}

void ScanSettingsWiringTests::main_finds_icon_under_the_config_located_installation_root()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/main.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString source = QString::fromUtf8(file.readAll());
    const qsizetype start = source.indexOf(QStringLiteral("\nstatic QString findIcon()"));
    const qsizetype end = source.indexOf(QStringLiteral("\n}\n"), start);
    QVERIFY2(start >= 0 && end > start, "findIcon should be readable as one function body");
    const QString body = source.mid(start, end - start);

    QVERIFY2(body.contains(QStringLiteral("classic::config::locate_installation_root(")),
             "The icon must be found under the Installation Root from config's one shared locator");
    QVERIFY2(!body.contains(QStringLiteral("candidates")) && !body.contains(QStringLiteral("\"/..\"")) &&
                 !body.contains(QStringLiteral("QDir::current()")),
             "findIcon must not keep a private CLASSIC Data candidate search");
}

void ScanSettingsWiringTests::update_worker_declares_not_published_classification()
{
    const QString headerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/workers/updateworker.h");
    QFile file(headerPath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(headerPath)));

    const QString headerText = QString::fromUtf8(file.readAll());
    QVERIFY2(headerText.contains(QStringLiteral("kOutcomeNotPublished")),
             "UpdateWorker should declare the not_published outcome token constant");
    QVERIFY2(headerText.contains(QStringLiteral("\"not_published\"")),
             "UpdateWorker constant should match the frozen CXX bridge outcome token");
    QVERIFY2(headerText.contains(QStringLiteral("kOutcomeFailed")) &&
                 headerText.contains(QStringLiteral("\"failed\"")),
             "UpdateWorker should declare the frozen failed outcome token constant");
}

void ScanSettingsWiringTests::mainwindow_handles_not_published_without_error_dialog()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const qsizetype fnStart = sourceText.indexOf(QStringLiteral("void MainWindow::checkForUpdates("));
    const qsizetype fnEnd = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::onTogglePapyrusMonitor()"), fnStart);
    QVERIFY2(fnStart >= 0 && fnEnd > fnStart, "MainWindow::checkForUpdates() should be readable as one function body");
    const QString fnBody = sourceText.mid(fnStart, fnEnd - fnStart);

    const qsizetype branchStart = fnBody.indexOf(QStringLiteral("} else if (explicitCheck) {"));
    QVERIFY2(branchStart >= 0, "MainWindow should handle non-actionable outcomes only on explicitCheck");

    const qsizetype branchEnd = fnBody.indexOf(QStringLiteral("});"), branchStart);
    QVERIFY2(branchEnd > branchStart, "non-actionable explicitCheck branch should terminate cleanly inside completion handler");

    const QString branch = fnBody.mid(branchStart, branchEnd - branchStart);
    QVERIFY2(branch.contains(QStringLiteral("QMessageBox::information")),
             "explicit non-actionable checks (including not_published) should show an informational dialog");
    QVERIFY2(!branch.contains(QStringLiteral("QMessageBox::warning")),
             "not_published must not reach the warning/error dialog path");
}

void ScanSettingsWiringTests::mainwindow_shows_error_details_for_explicit_update_failures()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const qsizetype branchStart = sourceText.indexOf(QStringLiteral("kOutcomeFailed"));
    QVERIFY2(branchStart >= 0, "MainWindow should branch on the frozen failed outcome token");

    const qsizetype nextBranch = sourceText.indexOf(QStringLiteral("} else if"), branchStart);
    QVERIFY2(nextBranch > branchStart, "failed outcome should be handled in its own branch");

    const QString branch = sourceText.mid(branchStart, nextBranch - branchStart);
    QVERIFY2(branch.contains(QStringLiteral("logUpdateCheckFailure(result.headline)")),
             "update-check failures should still be logged using core Display Content");
    QVERIFY2(branch.contains(QStringLiteral("if (explicitCheck)")),
             "manual update-check failures should be separated from background checks");
    QVERIFY2(branch.contains(QStringLiteral("QMessageBox::warning(this, title, body)")),
             "manual update-check failures should show a warning dialog with core Display Content");
}

void ScanSettingsWiringTests::settings_dialog_handles_not_published_as_benign()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/settingsdialog.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const qsizetype slotStart = sourceText.indexOf(QStringLiteral("void SettingsDialog::onAppUpdateCheckFinished("));
    QVERIFY2(slotStart >= 0, "SettingsDialog should handle async app-update completions via onAppUpdateCheckFinished");

    const qsizetype nextFn = sourceText.indexOf(QStringLiteral("\nvoid SettingsDialog::"), slotStart + 1);
    const QString slotBody = sourceText.mid(slotStart, (nextFn < 0 ? sourceText.size() : nextFn) - slotStart);
    QVERIFY2(slotBody.contains(QStringLiteral("formatAppUpdateStatus(result)")),
             "SettingsDialog should render core-owned AppUpdateDisplayResult verbatim");
    QVERIFY2(!slotBody.contains(QStringLiteral("Error:")),
             "SettingsDialog must not invent bespoke Error: prefixes for app-update outcomes");
}

void ScanSettingsWiringTests::mainwindow_blocks_game_files_scan_when_paths_unresolved()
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

    const QString body = extractFunctionBody(QStringLiteral("onScanGameFiles()"));
    QVERIFY2(!body.isEmpty(), "MainWindow game file scan slot should exist");

    QVERIFY2(!body.contains(QStringLiteral("loadValidatedGameAndDocsPaths")),
             "MainWindow game-file scan should let Rust Game Setup Intake report missing paths instead of pre-gating");
    QVERIFY2(body.contains(QStringLiteral("m_gameFilesController->startScan(m_dataRoot)")),
             "MainWindow game-file scan should delegate directly to the Rust workflow");
}

void ScanSettingsWiringTests::mainwindow_resets_stale_game_exe_path_outside_selected_root()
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

    const QString body = extractFunctionBody(QStringLiteral("onScanGameFiles()"));
    QVERIFY2(!body.isEmpty(), "MainWindow game-file scan slot should exist");
    QVERIFY2(body.contains(QStringLiteral("startScan(m_dataRoot)")),
             "MainWindow should delegate executable and path interpretation to unified Rust Game Setup workflow");
    QVERIFY2(!body.contains(QStringLiteral("yaml_ops")) && !body.contains(QStringLiteral("CLASSIC_Settings.")),
             "MainWindow game-file scan should not reinterpret raw setup settings");
}

void ScanSettingsWiringTests::mainwindow_uses_installation_root_crash_logs_dir()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const auto extractFunctionBody = [&](const QString& signature) -> QString {
        const QString marker = QStringLiteral("QString MainWindow::") + signature;
        const qsizetype start = sourceText.indexOf(marker);
        if (start < 0) {
            return {};
        }

        const qsizetype nextFunction = sourceText.indexOf(QStringLiteral("\nbool MainWindow::"), start + marker.size());
        const qsizetype end = (nextFunction < 0) ? sourceText.size() : nextFunction;
        return sourceText.mid(start, end - start);
    };

    // The Results tab and the Open Crash Logs button must look where a Standard scan looks, and
    // Crash Log Scan Launch makes that the Installation Root's Crash Logs folder.
    const QString body = extractFunctionBody(QStringLiteral("readCrashLogsDir() const"));
    QVERIFY2(!body.isEmpty(), "MainWindow::readCrashLogsDir() should exist");
    QVERIFY2(body.contains(QStringLiteral("m_dataRoot")),
             "MainWindow should resolve Crash Logs under the Installation Root");
    QVERIFY2(!body.contains(QStringLiteral("QCoreApplication::applicationDirPath()")),
             "MainWindow should not resolve Crash Logs relative to the GUI executable directory");
    QVERIFY2(!body.contains(QStringLiteral("CLASSIC_Settings.Crash Logs Folder")),
             "MainWindow should not load a separate Crash Logs Folder setting");
    QVERIFY2(!body.contains(QStringLiteral("QDir::current().filePath(QStringLiteral(\"Crash Logs\"))")),
             "MainWindow should not fall back to the current working directory for Crash Logs");
}

void ScanSettingsWiringTests::controllers_emit_global_scan_started_signal_on_scan_start()
{
    const QString scanControllerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/controllers/scancontroller.cpp");
    QFile scanControllerFile(scanControllerPath);
    QVERIFY2(scanControllerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(scanControllerPath)));
    const QString scanControllerSource = QString::fromUtf8(scanControllerFile.readAll());
    QVERIFY2(scanControllerSource.contains(QStringLiteral("emit m_signalHub->scanStarted();")),
             "ScanController should emit SignalHub::scanStarted() when a crash scan begins");

    const QString gameFilesControllerPath =
        QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/controllers/gamefilescontroller.cpp");
    QFile gameFilesControllerFile(gameFilesControllerPath);
    QVERIFY2(gameFilesControllerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(gameFilesControllerPath)));
    const QString gameFilesControllerSource = QString::fromUtf8(gameFilesControllerFile.readAll());
    QVERIFY2(!gameFilesControllerSource.contains(QStringLiteral("emit m_signalHub->scanCompleted();")),
             "GameFilesController must not emit SignalHub::scanCompleted() or route Game Setup Reports to Results");
}

void ScanSettingsWiringTests::scan_controller_delegates_xse_folder_resolution_to_core()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/controllers/scancontroller.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(!sourceText.contains(QStringLiteral("Game_Info.Docs_Folder_XSE")),
             "ScanController should not parse Docs_Folder_XSE itself");
    QVERIFY2(!sourceText.contains(QStringLiteral("Game_Info.Root_Folder_Docs")),
             "ScanController should not parse Root_Folder_Docs itself");
    QVERIFY2(!sourceText.contains(QStringLiteral("classic::settings::yaml_ops")),
             "ScanController should not load Local.yaml through settings helpers");
}

void ScanSettingsWiringTests::mainwindow_enables_drag_and_drop()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("setAcceptDrops(true)")),
             "MainWindow should enable drag-and-drop via setAcceptDrops(true)");
    QVERIFY2(sourceText.contains(QStringLiteral("handleTargetedDrop")),
             "MainWindow should route drop handling through a shared targeted-drop helper");
    QVERIFY2(sourceText.contains(QStringLiteral("handleTargetedDragEnter")),
             "MainWindow should route drag-enter handling through a shared targeted-drop helper");
    QVERIFY2(sourceText.contains(QStringLiteral("currentIndex() == 0")),
             "Drag-and-drop should be restricted to the Main Options tab (index 0)");
}

void ScanSettingsWiringTests::mainwindow_forwards_drops_through_targeted_child_event_filter()
{
    const QString headerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.h");
    QFile headerFile(headerPath);
    QVERIFY2(headerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(headerPath)));

    const QString headerText = QString::fromUtf8(headerFile.readAll());
    QVERIFY2(headerText.contains(QStringLiteral("bool eventFilter(QObject* watched, QEvent* event) override;")),
             "MainWindow should override eventFilter to forward targeted-area drops from child widgets");

    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("installTargetedDropForwarding")),
             "MainWindow should install targeted drop forwarding after creating the drop zone");
    QVERIFY2(sourceText.contains(QStringLiteral("m_targetedInputContainer->installEventFilter(this)")) ||
                 sourceText.contains(QStringLiteral("installEventFilter(this)")),
             "MainWindow should install itself as the event filter for targeted drop widgets");
    QVERIFY2(sourceText.contains(QStringLiteral("m_targetedInputLabel")) &&
                 sourceText.contains(QStringLiteral("m_targetedInputList")) &&
                 sourceText.contains(QStringLiteral("m_btnClearTargeted")),
             "MainWindow should forward drops from all visible targeted-input child widgets");
    QVERIFY2(sourceText.contains(QStringLiteral("m_targetedInputList ? m_targetedInputList->viewport() : nullptr")) &&
                 sourceText.contains(QStringLiteral("watched == m_targetedInputList->viewport()")),
             "MainWindow should forward drops that land on the QListWidget viewport");
}

void ScanSettingsWiringTests::mainwindow_forwards_drag_moves_through_targeted_child_event_filter()
{
    const QString headerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.h");
    QFile headerFile(headerPath);
    QVERIFY2(headerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(headerPath)));

    const QString headerText = QString::fromUtf8(headerFile.readAll());
    QVERIFY2(headerText.contains(QStringLiteral("bool handleTargetedDragMove(QDragMoveEvent* event)")),
             "MainWindow should expose a shared targeted drag-move helper");
    QVERIFY2(headerText.contains(QStringLiteral("void dragMoveEvent(QDragMoveEvent* event) override")),
             "MainWindow should override dragMoveEvent for top-level targeted drags");

    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("case QEvent::DragMove:")),
             "MainWindow eventFilter should handle DragMove on targeted drop surfaces");
    QVERIFY2(sourceText.contains(QStringLiteral("handleTargetedDragMove")),
             "MainWindow should route drag-move handling through a shared targeted-drop helper");
}

void ScanSettingsWiringTests::mainwindow_acknowledges_duplicate_non_local_and_unsupported_drops()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("acknowledgeTargetedDrop")),
             "MainWindow should acknowledge targeted drops that do not add new paths");
    QVERIFY2(sourceText.contains(QStringLiteral("duplicateCount")),
             "MainWindow should track duplicate targeted drops for user acknowledgement");
    QVERIFY2(sourceText.contains(QStringLiteral("nonLocalCount")),
             "MainWindow should track non-local URL drops for user acknowledgement");
    QVERIFY2(sourceText.contains(QStringLiteral("unsupportedPayload")),
             "MainWindow should acknowledge unsupported drop payloads");
    QVERIFY2(sourceText.contains(QStringLiteral("Skipped %1 duplicate path%2 already in the list.")),
             "MainWindow should surface duplicate-drop acknowledgement in the status bar");
    QVERIFY2(sourceText.contains(QStringLiteral("Skipped %1 non-local URL%2; only local files are supported.")),
             "MainWindow should surface non-local URL acknowledgement in the status bar");
}

void ScanSettingsWiringTests::mainwindow_reports_wrong_tab_drops()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("Switch to the Main Options tab to add targeted scan inputs.")),
             "MainWindow should tell users to switch tabs when dropping on a non-main tab");
}

void ScanSettingsWiringTests::mainwindow_passes_targeted_inputs_to_scan_controller()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("m_targetedInputPaths")),
             "MainWindow should pass m_targetedInputPaths to ScanController");
}

void ScanSettingsWiringTests::mainwindow_has_clear_targeted_inputs_slot()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("onClearTargetedInputs")),
             "MainWindow should have an onClearTargetedInputs slot");
    QVERIFY2(sourceText.contains(QStringLiteral("m_targetedInputPaths.clear()")),
             "onClearTargetedInputs should clear the targeted input paths list");
}

void ScanSettingsWiringTests::mainwindow_sizes_clear_targeted_button_to_fit_text()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    QVERIFY2(!sourceText.contains(QStringLiteral("m_btnClearTargeted->setFixedWidth(60)")),
             "The targeted input Clear button should not be locked to a clipping-prone 60px width");
    QVERIFY2(sourceText.contains(QStringLiteral("m_btnClearTargeted->setMinimumWidth(")),
             "The targeted input Clear button should use a minimum width that can grow with text metrics");
    QVERIFY2(sourceText.contains(QStringLiteral("m_btnClearTargeted->setSizePolicy(QSizePolicy::Minimum")),
             "The targeted input Clear button should keep a button-sized minimum while allowing theme/font growth");
}

void ScanSettingsWiringTests::mainwindow_refreshes_layout_when_targeted_list_visibility_changes()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(file.readAll());
    const QString marker = QStringLiteral("void MainWindow::updateTargetedInputUi()");
    const qsizetype start = sourceText.indexOf(marker);
    QVERIFY2(start >= 0, "Could not locate MainWindow::updateTargetedInputUi()");

    const qsizetype nextFunction = sourceText.indexOf(QStringLiteral("\nvoid MainWindow::"), start + marker.size());
    const qsizetype end = (nextFunction < 0) ? sourceText.size() : nextFunction;
    const QString body = sourceText.mid(start, end - start);

    QVERIFY2(body.contains(QStringLiteral("updateGeometry()")),
             "updateTargetedInputUi should notify layouts after the file list visibility changes");
    QVERIFY2(body.contains(QStringLiteral("layout()->activate()")),
             "updateTargetedInputUi should force the main layout to react when the file list is populated");
    QVERIFY2(body.contains(QStringLiteral("sizeHint()")),
             "updateTargetedInputUi should resize the window upward when visible targeted inputs need more room");
}

void ScanSettingsWiringTests::mainwindow_wires_scan_warnings_to_user_feedback()
{
    const QString headerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.h");
    QFile headerFile(headerPath);
    QVERIFY2(headerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(headerPath)));

    const QString headerText = QString::fromUtf8(headerFile.readAll());
    QVERIFY2(headerText.contains(QStringLiteral("void onScanWarning(const QString& message);")),
             "MainWindow should define a slot for non-fatal scan warnings");

    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("&ScanController::scanWarning")),
             "MainWindow should connect ScanController::scanWarning to user-visible feedback");
    // The dialog now goes through `showScanRunMessage` rather than the bare `QMessageBox::warning`
    // convenience. The intent this pins is unchanged — a warning still reaches the user as a warning
    // dialog — but a scan warning may now carry rendered Display Content, and the helper is what
    // sets the interaction flags that keep a run's paths selectable and openable.
    QVERIFY2(sourceText.contains(
                 QStringLiteral("showScanRunMessage(this, QMessageBox::Warning, QStringLiteral(\"Scan Warning\")")),
             "MainWindow should surface scan warnings through a warning dialog");
}

void ScanSettingsWiringTests::mainwindow_includes_last_scan_report_dirs_in_results_setup()
{
    const QString headerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.h");
    QFile headerFile(headerPath);
    QVERIFY2(headerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(headerPath)));

    const QString headerText = QString::fromUtf8(headerFile.readAll());
    QVERIFY2(headerText.contains(QStringLiteral("QStringList m_lastScanReportDirs;")),
             "MainWindow should retain report directories resolved for the active or last scan");
    QVERIFY2(
        headerText.contains(QStringLiteral("void onScanReportDirectoriesResolved(const QStringList& reportDirs);")),
        "MainWindow should define a slot to receive resolved report directories from ScanController");

    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("&ScanController::scanReportDirectoriesResolved")),
             "MainWindow should listen for resolved report directories from ScanController");
    QVERIFY2(sourceText.contains(QStringLiteral("m_lastScanReportDirs")),
             "MainWindow::initResultsReportDir should include last scan report directories");
}

void ScanSettingsWiringTests::mainwindow_seeds_targeted_report_dirs_before_scan_finishes()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    const QRegularExpression slotRegex(QStringLiteral(
        R"(void MainWindow::onScanReportDirectoriesResolved\(const QStringList& reportDirs\)\s*\{(?<body>(?:.|\n)*?)\n\})"));
    const QRegularExpressionMatch match = slotRegex.match(sourceText);
    QVERIFY2(match.hasMatch(), "MainWindow::onScanReportDirectoriesResolved() should exist");

    const QString body = match.captured(QStringLiteral("body"));
    QVERIFY2(body.contains(QStringLiteral("m_lastScanReportDirs = reportDirs;")),
             "MainWindow should retain targeted report directories");
    QVERIFY2(body.contains(QStringLiteral("initResultsReportDir();")),
             "MainWindow should seed targeted report directory baselines before scan completion");
}

void ScanSettingsWiringTests::mainwindow_deduplicates_report_dirs_before_results_setup()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile sourceFile(sourcePath);
    QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));

    const QString sourceText = QString::fromUtf8(sourceFile.readAll());
    QVERIFY2(sourceText.contains(QStringLiteral("QSet<QString> seenReportDirs;")),
             "MainWindow should deduplicate report directories before updating ResultsController");
    QVERIFY2(sourceText.contains(QStringLiteral("seenReportDirs.insert(key);")),
             "MainWindow should track report directories case-insensitively before appending them");
}

void ScanSettingsWiringTests::installed_yaml_data_propagates_from_worker_to_the_window_warning_but_not_the_progress_row()
{
    const QString workerHeaderPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/workers/scanworker.h");
    QFile workerHeader(workerHeaderPath);
    QVERIFY2(workerHeader.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(workerHeaderPath)));
    const QString workerHeaderText = QString::fromUtf8(workerHeader.readAll());
    QVERIFY2(workerHeaderText.contains(QStringLiteral("installedYamlDataResolved")),
             "ScanWorker should publish the Qt-owned Installed YAML Data projection");

    const QString controllerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/controllers/scancontroller.cpp");
    QFile controllerFile(controllerPath);
    QVERIFY2(controllerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(controllerPath)));
    const QString controllerText = QString::fromUtf8(controllerFile.readAll());
    QVERIFY2(controllerText.contains(QStringLiteral("&ScanWorker::installedYamlDataResolved")) &&
                 controllerText.contains(QStringLiteral("&ScanController::scanInstalledYamlDataResolved")),
             "ScanController should relay Installed YAML Data across the worker-thread boundary");

    const QString mainWindowPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile mainWindowFile(mainWindowPath);
    QVERIFY2(mainWindowFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(mainWindowPath)));
    const QString mainWindowText = QString::fromUtf8(mainWindowFile.readAll());
    QVERIFY2(mainWindowText.contains(QStringLiteral("&ScanController::scanInstalledYamlDataResolved")),
             "MainWindow should receive the exact Installed YAML Data selected for the run");
    QVERIFY2(mainWindowText.contains(QStringLiteral("formatInstalledYamlDataWarning(installedYamlData)")),
             "MainWindow should raise degraded YAML Data selection as a run-level Scan Warning");
    // The progress row reports operation progress only. The selected YAML Data (provenance, schema
    // versions, Local Ignore state) is diagnostic detail that already reaches the log inside the
    // rendered run, so it must not creep back onto the bar as a status suffix.
    QVERIFY2(!mainWindowText.contains(QStringLiteral("YAML Data: Main")),
             "MainWindow must not append selected YAML Data metadata to the progress-row status");
}

void ScanSettingsWiringTests::mainwindow_routes_help_through_installed_yaml_data_and_gui_has_no_yaml_ops()
{
    const QString mainWindowPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile mainWindowFile(mainWindowPath);
    QVERIFY2(mainWindowFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(mainWindowPath)));
    const QString mainWindowText = QString::fromUtf8(mainWindowFile.readAll());

    const QRegularExpression helpHandlerRegex(
        QStringLiteral(
            R"(connect\(m_btnHelp,\s*&QPushButton::clicked,\s*this,\s*\[this\]\(\)\s*\{(?<body>.*?)\n    \}\);)"),
        QRegularExpression::DotMatchesEverythingOption);
    const QRegularExpressionMatch match = helpHandlerRegex.match(mainWindowText);
    QVERIFY2(match.hasMatch(), "MainWindow Help button handler should exist");

    const QString helpBody = match.captured(QStringLiteral("body"));
    QVERIFY2(helpBody.contains(QStringLiteral("if (m_dataRoot.isEmpty())")),
             "MainWindow Help handler should check m_dataRoot before calling Rust");
    QVERIFY2(!helpBody.contains(QStringLiteral("m_dataDir.isEmpty()")),
             "MainWindow Help handler should key off Installation Root (m_dataRoot), not m_dataDir");
    QVERIFY2(helpBody.contains(QStringLiteral("classic::config::load_help_popup_main")) &&
                 helpBody.contains(QStringLiteral("m_dataRoot")),
             "MainWindow Help handler should call classic::config::load_help_popup_main with m_dataRoot");
    QVERIFY2(helpBody.contains(QStringLiteral("QMessageBox::information(this, QStringLiteral(\"NEED HELP?\")")),
             "MainWindow Help handler should preserve the information dialog UX");
    QVERIFY2(helpBody.contains(QStringLiteral("QMessageBox::warning(this, QStringLiteral(\"Help\")")),
             "MainWindow Help handler should preserve the warning dialog UX");
    QVERIFY2(!helpBody.contains(QStringLiteral("CLASSIC Main.yaml")),
             "MainWindow Help handler must not open CLASSIC Main.yaml directly");

    const QString guiSrcDir = QDir::cleanPath(QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src"));
    QDirIterator it(guiSrcDir, QStringList{QStringLiteral("*.cpp"), QStringLiteral("*.h"), QStringLiteral("*.hpp")},
                    QDir::Files, QDirIterator::Subdirectories);
    const QRegularExpression lineCommentRegex(QStringLiteral(R"(//[^\n]*)"));
    const QRegularExpression blockCommentRegex(QStringLiteral(R"(/\*.*?\*/)"),
                                               QRegularExpression::DotMatchesEverythingOption);
    int scannedFiles = 0;
    while (it.hasNext()) {
        const QString filePath = it.next();
        QFile sourceFile(filePath);
        QVERIFY2(sourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
                 qPrintable(QStringLiteral("Unable to read %1").arg(filePath)));
        QString codeText = QString::fromUtf8(sourceFile.readAll());
        codeText.remove(blockCommentRegex);
        codeText.remove(lineCommentRegex);
        ++scannedFiles;

        QVERIFY2(!codeText.contains(QStringLiteral("classic::settings::yaml_ops")) &&
                     !codeText.contains(QStringLiteral("yaml_ops_")) &&
                     !codeText.contains(QStringLiteral("YamlOps")),
                 qPrintable(QStringLiteral("Retired YamlOps reference found in %1").arg(filePath)));
        QVERIFY2(!codeText.contains(QStringLiteral("CLASSIC Main.yaml")),
                 qPrintable(QStringLiteral("Direct CLASSIC Main.yaml reference found in %1").arg(filePath)));
    }
    QVERIFY2(scannedFiles > 0, "GUI production source audit must inspect at least one source file");
}

void ScanSettingsWiringTests::gui_startup_and_typography_retire_binding_contract_logging()
{
    const QString typographyHeaderPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/typography.h");
    QFile typographyHeaderFile(typographyHeaderPath);
    QVERIFY2(typographyHeaderFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(typographyHeaderPath)));
    const QString typographyHeader = QString::fromUtf8(typographyHeaderFile.readAll());
    QVERIFY2(typographyHeader.contains(QStringLiteral("void registerBundledFonts();")),
             "typography.h should declare registerBundledFonts() without a correlationId parameter");
    QVERIFY2(!typographyHeader.contains(QStringLiteral("correlationId")),
             "typography.h must not reference correlationId");

    const QString typographySourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/typography.cpp");
    QFile typographySourceFile(typographySourcePath);
    QVERIFY2(typographySourceFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(typographySourcePath)));
    const QString typographySource = QString::fromUtf8(typographySourceFile.readAll());
    QVERIFY2(typographySource.contains(QStringLiteral("void registerBundledFonts()")),
             "typography.cpp should define registerBundledFonts() without a correlationId parameter");
    QVERIFY2(typographySource.contains(QStringLiteral("classic::message::log_warning(")),
             "typography.cpp should log bundled font registration failures via classic::message::log_warning");
    QVERIFY2(!typographySource.contains(QStringLiteral("log_startup_binding_contract_failed")),
             "typography.cpp must not call retired startup binding-contract logging");

    const QString mainPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/main.cpp");
    QFile mainFile(mainPath);
    QVERIFY2(mainFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(mainPath)));
    const QString mainSource = QString::fromUtf8(mainFile.readAll());
    QVERIFY2(mainSource.contains(QStringLiteral("classic::gui::registerBundledFonts();")),
             "main.cpp should call classic::gui::registerBundledFonts() without correlationId");
    QVERIFY2(!mainSource.contains(QStringLiteral("CLASSIC_CORRELATION_ID")) &&
                 !mainSource.contains(QStringLiteral("startupCorrelationId")),
             "main.cpp must not retain CLASSIC_CORRELATION_ID startup plumbing");
    QVERIFY2(!mainSource.contains(QStringLiteral("log_startup_binding_contract_validated")) &&
                 !mainSource.contains(QStringLiteral("log_startup_binding_contract_failed")) &&
                 !mainSource.contains(QStringLiteral("log_startup_acceleration_status")),
             "main.cpp must not call retired startup binding-contract exports");
    QVERIFY2(!mainSource.contains(QStringLiteral("catch (const rust::Error&")),
             "main.cpp must not wrap infallible init_runtime() in an unreachable rust::Error catch block");
}

void ScanSettingsWiringTests::mainwindow_populates_articles_from_rust_bridge_and_wires_link_rejected()
{
    const QString mainWindowPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile mainWindowFile(mainWindowPath);
    QVERIFY2(mainWindowFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(mainWindowPath)));
    const QString source = QString::fromUtf8(mainWindowFile.readAll());

    QVERIFY2(source.contains(QStringLiteral("#include \"classic_cxx_bridge/links.h\"")),
             "mainwindow.cpp should include classic_cxx_bridge/links.h");
    QVERIFY2(!source.contains(QStringLiteral("https://www.nexusmods.com/")) &&
                 !source.contains(QStringLiteral("https://github.com/evildarkarchon/CLASSIC-Fallout4")) &&
                 !source.contains(QStringLiteral("struct ArticleLink")),
             "mainwindow.cpp must not hardcode curated article URLs or an ArticleLink table");

    const qsizetype articlesStart = source.indexOf(QStringLiteral("void MainWindow::setupArticlesTab()"));
    QVERIFY2(articlesStart >= 0, "MainWindow::setupArticlesTab() must exist");
    const qsizetype nextFn = source.indexOf(QStringLiteral("\nvoid MainWindow::"), articlesStart + 1);
    const QString articlesBody = source.mid(articlesStart, (nextFn < 0 ? source.size() : nextFn) - articlesStart);

    QVERIFY2(articlesBody.contains(QStringLiteral("classic::links::curated_articles()")),
             "setupArticlesTab() must populate buttons from classic::links::curated_articles()");
    QVERIFY2(articlesBody.contains(QStringLiteral(".description")) &&
                 articlesBody.contains(QStringLiteral("setToolTip(")),
             "setupArticlesTab() must attach each curated article's description as the button tooltip");

    const QRegularExpression linkRejectedWire(QStringLiteral(
        R"(connect\(\s*m_markdownViewer\s*,\s*&MarkdownViewer::linkRejected\s*,\s*this\s*,\s*&MainWindow::setStatusMessage\s*\))"));
    QVERIFY2(linkRejectedWire.match(source).hasMatch(),
             "MainWindow::connectSignals() must wire MarkdownViewer::linkRejected to MainWindow::setStatusMessage");
}

void ScanSettingsWiringTests::gui_consumes_pre_projected_status_line_and_headline_without_html_stripping()
{
    const QString mainWindowPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/mainwindow.cpp");
    QFile mainWindowFile(mainWindowPath);
    QVERIFY2(mainWindowFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(mainWindowPath)));
    const QString mainWindowSource = QString::fromUtf8(mainWindowFile.readAll());

    QVERIFY2(!mainWindowSource.contains(QStringLiteral("QTextDocumentFragment")),
             "MainWindow must not use QTextDocumentFragment::fromHtml to extract scan status lines");
    QVERIFY2(!mainWindowSource.contains(QStringLiteral("scanRunStatusLine")),
             "MainWindow must delete local scanRunStatusLine HTML-stripping helper");

    const QString workerPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/workers/scanworker.cpp");
    QFile workerFile(workerPath);
    QVERIFY2(workerFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(workerPath)));
    const QString workerSource = QString::fromUtf8(workerFile.readAll());

    QVERIFY2(workerSource.contains(QStringLiteral("event.status_line")),
             "GuiScanRunObserver must drive progress status directly from pre-projected event.status_line");
    QVERIFY2(!workerSource.contains(QStringLiteral("QString eventStatus(")),
             "ScanWorker must not keep a local C++ eventStatus flattener");
    QVERIFY2(workerSource.contains(QStringLiteral("terminal.headline")),
             "ScanWorker must emit pre-projected terminal.headline for status bar updates");

    const QString presentationPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/workers/scanrunpresentation.cpp");
    QFile presentationFile(presentationPath);
    QVERIFY2(presentationFile.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(presentationPath)));
    const QString presentationSource = QString::fromUtf8(presentationFile.readAll());

    QVERIFY2(!presentationSource.contains(QStringLiteral("renderScanRunDisplayLineAsPlainText")),
             "scanrunpresentation.cpp must delete local C++ plain-text line flattener");
    QVERIFY2(!presentationSource.contains(QStringLiteral("renderScanRunDisplayLinesAsPlainText")),
             "scanrunpresentation.cpp must delete local C++ plain-text lines flattener");
    QVERIFY2(presentationSource.contains(QStringLiteral("renderScanRunDisplayLineAsRichText")),
             "scanrunpresentation.cpp must preserve rich-text segment rendering");
}

void ScanSettingsWiringTests::settings_dialog_sources_limits_options_and_path_absoluteness_from_core()
{
    const QString sourcePath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../src/app/settingsdialog.cpp");
    QFile file(sourcePath);
    QVERIFY2(file.open(QIODevice::ReadOnly | QIODevice::Text),
             qPrintable(QStringLiteral("Unable to read %1").arg(sourcePath)));
    const QString source = QString::fromUtf8(file.readAll());

    QVERIFY2(source.contains(QStringLiteral("GuiUserSettings::validationMetadata()")),
             "SettingsDialog must populate options and spinbox limits from GuiUserSettings::validationMetadata()");
    QVERIFY2(source.contains(QStringLiteral("GuiUserSettings::isAbsoluteUserPath(")),
             "SettingsDialog must validate Unsolved Logs Destination via GuiUserSettings::isAbsoluteUserPath()");
    QVERIFY2(!source.contains(QStringLiteral("QDir::isAbsolutePath(")),
             "SettingsDialog must not use OS-native QDir::isAbsolutePath() on Unsolved Logs Destination");
    QVERIFY2(!source.contains(QStringLiteral("gameVersionStrings")),
             "SettingsDialog must not keep a hardcoded gameVersionStrings table");
    QVERIFY2(!source.contains(QStringLiteral("\"AE\"")),
             "SettingsDialog must not keep the dead AE read alias");
}

void ScanSettingsWiringTests::controllers_and_dialogs_retire_dead_signalhub_and_unused_seams()
{
    const auto readGuiFile = [](const QString& relativePath) -> QString {
        const QString fullPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../") + relativePath;
        QFile file(fullPath);
        if (!file.open(QIODevice::ReadOnly | QIODevice::Text)) {
            return {};
        }
        return QString::fromUtf8(file.readAll());
    };

    const QString scanControllerHeader = readGuiFile(QStringLiteral("src/controllers/scancontroller.h"));
    const QString scanControllerSource = readGuiFile(QStringLiteral("src/controllers/scancontroller.cpp"));
    QVERIFY(!scanControllerHeader.isEmpty() && !scanControllerSource.isEmpty());
    QVERIFY2(!scanControllerHeader.contains(QStringLiteral("isScanning")) &&
                 !scanControllerSource.contains(QStringLiteral("isScanning")),
             "ScanController must not retain dead isScanning() getter");
    QVERIFY2(!scanControllerHeader.contains(QStringLiteral("scanStarted")) &&
                 !scanControllerSource.contains(QStringLiteral("emit scanStarted();")),
             "ScanController must not retain dead local scanStarted() signal");
    QVERIFY2(!scanControllerHeader.contains(QStringLiteral("scanConcurrencySelected")) &&
                 !scanControllerSource.contains(QStringLiteral("scanConcurrencySelected")),
             "ScanController must not retain dead scanConcurrencySelected signal or relay");
    QVERIFY2(!scanControllerSource.contains(QStringLiteral("&SignalHub::scanProgress")),
             "ScanController must not relay progress to retired SignalHub::scanProgress");
    QVERIFY2(scanControllerHeader.contains(QStringLiteral("void cancelScan();")),
             "ScanController::cancelScan() must remain intact");

    const QString gameFilesHeader = readGuiFile(QStringLiteral("src/controllers/gamefilescontroller.h"));
    const QString gameFilesSource = readGuiFile(QStringLiteral("src/controllers/gamefilescontroller.cpp"));
    QVERIFY(!gameFilesHeader.isEmpty() && !gameFilesSource.isEmpty());
    QVERIFY2(!gameFilesHeader.contains(QStringLiteral("SignalHub")) &&
                 !gameFilesSource.contains(QStringLiteral("SignalHub")) &&
                 !gameFilesSource.contains(QStringLiteral("signalhub.h")),
             "GameFilesController must not depend on SignalHub");
    QVERIFY2(!gameFilesHeader.contains(QStringLiteral("isScanning")) &&
                 !gameFilesSource.contains(QStringLiteral("isScanning")),
             "GameFilesController must not retain dead isScanning() getter");
    QVERIFY2(!gameFilesHeader.contains(QStringLiteral("scanStarted")) &&
                 !gameFilesSource.contains(QStringLiteral("scanStarted")),
             "GameFilesController must not retain dead scanStarted() signal");

    const QString backupHeader = readGuiFile(QStringLiteral("src/controllers/backupcontroller.h"));
    const QString backupSource = readGuiFile(QStringLiteral("src/controllers/backupcontroller.cpp"));
    QVERIFY(!backupHeader.isEmpty() && !backupSource.isEmpty());
    QVERIFY2(!backupHeader.contains(QStringLiteral("SignalHub")) &&
                 !backupSource.contains(QStringLiteral("SignalHub")) &&
                 !backupSource.contains(QStringLiteral("signalhub.h")),
             "BackupController must not depend on SignalHub");

    const QString settingsHeader = readGuiFile(QStringLiteral("src/app/settingsdialog.h"));
    const QString settingsSource = readGuiFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY(!settingsHeader.isEmpty() && !settingsSource.isEmpty());
    QVERIFY2(!settingsHeader.contains(QStringLiteral("SignalHub")) &&
                 !settingsSource.contains(QStringLiteral("SignalHub")) &&
                 !settingsSource.contains(QStringLiteral("signalhub.h")),
             "SettingsDialog must not depend on SignalHub");

    const QString resultsHeader = readGuiFile(QStringLiteral("src/controllers/resultscontroller.h"));
    const QString resultsSource = readGuiFile(QStringLiteral("src/controllers/resultscontroller.cpp"));
    QVERIFY(!resultsHeader.isEmpty() && !resultsSource.isEmpty());
    QVERIFY2(!resultsHeader.contains(QStringLiteral("onCopyAll")) &&
                 !resultsSource.contains(QStringLiteral("onCopyAll")),
             "ResultsController must not retain empty onCopyAll slot or connection");

    const QString mainWindowHeader = readGuiFile(QStringLiteral("src/app/mainwindow.h"));
    QVERIFY(!mainWindowHeader.isEmpty());
    QVERIFY2(!mainWindowHeader.contains(QStringLiteral("FeatureContext")),
             "MainWindow header must not retain dead FeatureContext forward declaration");
}

void ScanSettingsWiringTests::controllers_and_mainwindow_reap_oneshot_workers_and_cancel_on_teardown()
{
    const auto readGuiFile = [](const QString& relativePath) -> QString {
        const QString fullPath = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../") + relativePath;
        QFile file(fullPath);
        if (!file.open(QIODevice::ReadOnly | QIODevice::Text)) {
            return {};
        }
        return QString::fromUtf8(file.readAll());
    };

    const QString gameFilesSource = readGuiFile(QStringLiteral("src/controllers/gamefilescontroller.cpp"));
    QVERIFY(!gameFilesSource.isEmpty());
    const qsizetype errorSlotStart = gameFilesSource.indexOf(QStringLiteral("void GameFilesController::onWorkerError("));
    QVERIFY2(errorSlotStart >= 0, "GameFilesController::onWorkerError must exist");
    const QString errorSlotBody = gameFilesSource.mid(errorSlotStart);
    const qsizetype stopPos = errorSlotBody.indexOf(QStringLiteral("m_threadManager->stopWorker(QStringLiteral(\"game_files_scan\"))"));
    const qsizetype emitPos = errorSlotBody.indexOf(QStringLiteral("emit scanError("));
    QVERIFY2(stopPos >= 0 && emitPos > stopPos,
             "GameFilesController::onWorkerError must reap game_files_scan before emitting scanError");

    const QString mainWindowSource = readGuiFile(QStringLiteral("src/app/mainwindow.cpp"));
    QVERIFY(!mainWindowSource.isEmpty());
    const qsizetype dtorStart = mainWindowSource.indexOf(QStringLiteral("MainWindow::~MainWindow()"));
    const qsizetype dtorEnd = mainWindowSource.indexOf(QStringLiteral("\nvoid MainWindow::initializeControllers()"), dtorStart);
    QVERIFY2(dtorStart >= 0 && dtorEnd > dtorStart, "MainWindow::~MainWindow() should be readable as one function body");
    const QString dtorBody = mainWindowSource.mid(dtorStart, dtorEnd - dtorStart);
    const qsizetype cancelPos = dtorBody.indexOf(QStringLiteral("m_scanController->cancelScan()"));
    const qsizetype stopAllPos = dtorBody.indexOf(QStringLiteral("m_threadManager->stopAll()"));
    QVERIFY2(cancelPos >= 0 && stopAllPos > cancelPos,
             "MainWindow::~MainWindow() must call m_scanController->cancelScan() before m_threadManager->stopAll()");

    const QString scanControllerSource = readGuiFile(QStringLiteral("src/controllers/scancontroller.cpp"));
    QVERIFY(!scanControllerSource.isEmpty());
    QVERIFY2(!scanControllerSource.contains(QStringLiteral("BlockingQueuedConnection")),
             "ScanController must use an abortable wait gate instead of BlockingQueuedConnection");

    const qsizetype updateStart = mainWindowSource.indexOf(QStringLiteral("void MainWindow::checkForUpdates("));
    const qsizetype updateEnd =
        mainWindowSource.indexOf(QStringLiteral("\nvoid MainWindow::onTogglePapyrusMonitor()"), updateStart);
    QVERIFY2(updateStart >= 0 && updateEnd > updateStart,
             "MainWindow::checkForUpdates() should be readable as one function body");
    const QString updateBody = mainWindowSource.mid(updateStart, updateEnd - updateStart);

    const qsizetype completionStart = updateBody.indexOf(QStringLiteral("&UpdateWorker::updateCheckCompleted"));
    const qsizetype startedConnectPos = updateBody.indexOf(QStringLiteral("&QThread::started"), completionStart);
    QVERIFY2(completionStart >= 0 && startedConnectPos > completionStart,
             "MainWindow::checkForUpdates() should wire updateCheckCompleted before QThread::started");

    const QString completionHandler = updateBody.mid(completionStart, startedConnectPos - completionStart);
    const qsizetype updateStopPos =
        completionHandler.indexOf(QStringLiteral("m_threadManager->stopWorker(QStringLiteral(\"updateCheck\"))"));
    const qsizetype firstDialogPos = completionHandler.indexOf(QStringLiteral("QMessageBox::"));
    QVERIFY2(updateStopPos >= 0 && firstDialogPos > updateStopPos,
             "MainWindow::checkForUpdates() must reap updateCheck immediately on completion before any modal QMessageBox");

    const QString startedHandler = updateBody.mid(startedConnectPos);
    const qsizetype checkCallPos = startedHandler.indexOf(QStringLiteral("worker->checkForUpdates(currentVersion);"));
    const qsizetype quitCallPos = startedHandler.indexOf(QStringLiteral("thread->quit();"));
    QVERIFY2(checkCallPos >= 0 && quitCallPos > checkCallPos,
             "MainWindow::checkForUpdates() QThread::started lambda must call thread->quit() immediately after checkForUpdates()");
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-scan-settings-wiring", ScanSettingsWiringTests)
#include "test_scan_settings_wiring.moc"
