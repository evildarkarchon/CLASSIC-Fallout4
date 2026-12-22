// Qt Test coverage for ADR-0018 + yaml-update-delivery Section 12 — verifies
// the GUI and CLI wiring against the deepened first-party `classic::update`
// CXX bridge seams.
//
// Running requires the full MSVC + vcpkg + Qt 6 environment via
// `pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test`.

#include <QFile>
#include <QRegularExpression>
#include <QtTest/QtTest>

class YamlUpdateWiringTests : public QObject {
    Q_OBJECT

private slots:
    // The Updates tab must build three distinct YAML update buttons and wire each to its dedicated slot.
    void settings_dialog_wires_yaml_update_buttons_to_dedicated_slots();

    // Check dispatches asynchronously with explicit Installation Root + enabled flag to the deepened bridge.
    void settings_dialog_check_slot_calls_first_party_bridge_helper();

    // Check forwards `m_chkUpdateCheck->isChecked()` and `m_installationRoot` through to `check_yaml_data_updates`.
    void settings_dialog_check_slot_forwards_update_check_setting();

    // App update checks in SettingsDialog run asynchronously via UpdateWorker with zero classic::web or prose drift.
    void settings_dialog_and_mainwindow_use_deepened_async_app_updates();

    // Apply shows core-owned `apply_confirmation` BEFORE dispatching `doApply` with explicit root + paired approval.
    void settings_dialog_apply_slot_confirms_before_install();

    // Rollback obtains core-owned confirmation via `yaml_data_rollback_confirmation` and calls `rollback_yaml_data_updates`.
    void settings_dialog_rollback_slot_calls_bridge_and_uses_core_confirmation();

    // YAML worker operations cannot overlap and rollback disables all YAML buttons until completion.
    void settings_dialog_serializes_yaml_update_actions();

    // Apply starts disabled and re-enables only when `result.canApply && !result.approval.isEmpty()`.
    void settings_dialog_apply_button_starts_disabled_and_re_enables_on_update();

    // CLI registers all three YAML update flags and dispatches before running scan.
    void cli_registers_yaml_update_flags_and_dispatches_before_scan();

    // CLI reads typed Update Check preference and forwards installation root + enabled to `check_yaml_data_updates`.
    void cli_handler_reads_update_check_setting_and_forwards_to_bridge();

    // Native callers use deepened first-party bridge helpers with zero recipe duplication, TAG_* switches, or classic::web.
    void native_yaml_update_callers_use_first_party_bridge_helpers();
};

namespace {

QString readFile(const QString& relativePath)
{
    const QString path = QStringLiteral(QT_TESTCASE_SOURCEDIR "/../") + relativePath;
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly | QIODevice::Text)) {
        return {};
    }
    return QString::fromUtf8(file.readAll());
}

bool containsNativeYamlRecipeDuplication(const QString& source)
{
    const QStringList forbidden{
        QStringLiteral("YamlClientSchemaEntryDto"),
        QStringLiteral("kYamlPagesUrl"),
        QStringLiteral("kYamlTagPrefix"),
        QStringLiteral("kYamlTagDisabled"),
        QStringLiteral("kYamlTagUpdateAvailable"),
        QStringLiteral("TAG_DISABLED"),
        QStringLiteral("TAG_UPDATE_AVAILABLE"),
        QStringLiteral("https://evildarkarchon.github.io/CLASSIC-Fallout4/yaml-data/manifest-latest.json"),
        QStringLiteral("\"yaml-data-v\""),
        QStringLiteral("accepted_major"),
        QStringLiteral("accepted_minimum_minor"),
        QStringLiteral("decision stale:"),
    };
    for (const auto& needle : forbidden) {
        if (source.contains(needle)) {
            return true;
        }
    }
    return false;
}

bool containsRetiredWebSurface(const QString& source)
{
    return source.contains(QStringLiteral("classic::web")) ||
           source.contains(QStringLiteral("classic_cxx_bridge/web.h")) ||
           source.contains(QStringLiteral("web_get_user_agent"));
}

} // namespace

void YamlUpdateWiringTests::settings_dialog_wires_yaml_update_buttons_to_dedicated_slots()
{
    const QString source = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!source.isEmpty(), "settingsdialog.cpp must be readable");

    QVERIFY2(source.contains(QStringLiteral("m_btnCheckYamlUpdates = new QPushButton")),
             "SettingsDialog should create a dedicated Check Data Updates button");
    QVERIFY2(source.contains(QStringLiteral("m_btnApplyYamlUpdates = new QPushButton")),
             "SettingsDialog should create a dedicated Apply Data Updates button");
    QVERIFY2(source.contains(QStringLiteral("m_btnRollbackYamlUpdates = new QPushButton")),
             "SettingsDialog should create a dedicated Rollback Data Update button");

    QVERIFY2(source.contains(QStringLiteral("&SettingsDialog::onCheckForYamlUpdates")),
             "Check button should connect to onCheckForYamlUpdates");
    QVERIFY2(source.contains(QStringLiteral("&SettingsDialog::onApplyYamlUpdates")),
             "Apply button should connect to onApplyYamlUpdates");
    QVERIFY2(source.contains(QStringLiteral("&SettingsDialog::onRollbackYamlUpdate")),
             "Rollback button should connect to onRollbackYamlUpdate");
}

void YamlUpdateWiringTests::settings_dialog_check_slot_calls_first_party_bridge_helper()
{
    const QString worker = readFile(QStringLiteral("src/workers/yamlupdateworker.cpp"));
    QVERIFY2(!worker.isEmpty(), "yamlupdateworker.cpp must be readable");

    QVERIFY2(worker.contains(QStringLiteral("classic::update::check_yaml_data_updates(")),
             "YamlUpdateWorker::doCheck should call the deepened check_yaml_data_updates bridge");
    QVERIFY2(!containsNativeYamlRecipeDuplication(worker),
             "YamlUpdateWorker must not duplicate Pages URL, tag prefix, numeric tags, or schema entries");

    const QString dialog = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!dialog.isEmpty(), "settingsdialog.cpp must be readable");
    QVERIFY2(dialog.contains(QStringLiteral("invokeMethod(m_yamlUpdateWorker, \"doCheck\"")),
             "onCheckForYamlUpdates should dispatch to the worker's doCheck slot");
}

void YamlUpdateWiringTests::settings_dialog_check_slot_forwards_update_check_setting()
{
    const QString dialog = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!dialog.isEmpty(), "settingsdialog.cpp must be readable");

    const QRegularExpression gating(QStringLiteral(R"(m_chkUpdateCheck\s*&&\s*m_chkUpdateCheck->isChecked\(\))"));
    QVERIFY2(gating.match(dialog).hasMatch(),
             "onCheckForYamlUpdates should derive `enabled` from m_chkUpdateCheck->isChecked()");

    const QRegularExpression invoke(QStringLiteral(
        R"(invokeMethod\(\s*m_yamlUpdateWorker\s*,\s*"doCheck"[^;]*Q_ARG\(\s*QString\s*,\s*m_installationRoot\s*\)[^;]*Q_ARG\(\s*bool\s*,\s*enabled\s*\))"));
    QVERIFY2(invoke.match(dialog).hasMatch(),
             "onCheckForYamlUpdates must forward explicit m_installationRoot and enabled to doCheck");

    const QString worker = readFile(QStringLiteral("src/workers/yamlupdateworker.cpp"));
    const QRegularExpression call(QStringLiteral(R"(check_yaml_data_updates\([^;]*,\s*enabled\s*\))"));
    QVERIFY2(call.match(worker).hasMatch(),
             "YamlUpdateWorker::doCheck must forward explicit Installation Root and enabled to check_yaml_data_updates");
}

void YamlUpdateWiringTests::settings_dialog_and_mainwindow_use_deepened_async_app_updates()
{
    const QString dialog = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!dialog.isEmpty(), "settingsdialog.cpp must be readable");

    const qsizetype checkStart = dialog.indexOf(QStringLiteral("void SettingsDialog::onCheckForUpdates()"));
    QVERIFY2(checkStart >= 0, "onCheckForUpdates must exist");
    const qsizetype nextFn = dialog.indexOf(QStringLiteral("\nvoid SettingsDialog::"), checkStart + 1);
    const QString body = dialog.mid(checkStart, (nextFn < 0 ? dialog.size() : nextFn) - checkStart);

    QVERIFY2(body.contains(QStringLiteral("invokeMethod(m_appUpdateWorker, \"checkForUpdates\"")),
             "SettingsDialog::onCheckForUpdates must dispatch asynchronously via UpdateWorker");
    QVERIFY2(!dialog.contains(QStringLiteral("classic::update::check_app_updates")),
             "SettingsDialog must not call classic::update::check_app_updates synchronously on the UI thread");
    QVERIFY2(!dialog.contains(QStringLiteral("check_app_notification")),
             "SettingsDialog must not reference retired check_app_notification");
    QVERIFY2(!dialog.contains(QStringLiteral("classic_cxx_bridge/update.h")),
             "SettingsDialog should leave all CXX update bridge calls in worker translation units");

    const QString updateWorker = readFile(QStringLiteral("src/workers/updateworker.cpp"));
    QVERIFY2(!updateWorker.isEmpty(), "updateworker.cpp must be readable");
    QVERIFY2(updateWorker.contains(QStringLiteral("classic::update::check_app_updates(")),
             "UpdateWorker must call classic::update::check_app_updates");
    QVERIFY2(!updateWorker.contains(QStringLiteral("evildarkarchon")) &&
                 !updateWorker.contains(QStringLiteral("CLASSIC-Fallout4")),
             "UpdateWorker must not hardcode GitHub owner/repo slugs");
    QVERIFY2(!containsRetiredWebSurface(updateWorker), "UpdateWorker must not reference retired classic::web");

    const QString mainWindow = readFile(QStringLiteral("src/app/mainwindow.cpp"));
    QVERIFY2(!mainWindow.isEmpty(), "mainwindow.cpp must be readable");
    QVERIFY2(!mainWindow.contains(QStringLiteral("QVariantMap")) ||
                 !mainWindow.contains(QStringLiteral("updateCheckCompleted, this, [this, explicitCheck](const QVariantMap")),
             "MainWindow must consume typed AppUpdateDisplayResult rather than QVariantMap");
    QVERIFY2(!mainWindow.contains(QStringLiteral("scheme == QLatin1String(\"https\")")),
             "MainWindow must trust core-validated ctaUrl without duplicating HTTPS scheme validation");
    QVERIFY2(mainWindow.contains(QStringLiteral("QDesktopServices::openUrl(QUrl(result.ctaUrl))")),
             "MainWindow should open pre-validated result.ctaUrl when actionable");
    QVERIFY2(!containsRetiredWebSurface(mainWindow), "MainWindow must not reference retired classic::web");
}

void YamlUpdateWiringTests::settings_dialog_apply_slot_confirms_before_install()
{
    const QString source = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!source.isEmpty(), "settingsdialog.cpp must be readable");

    const qsizetype applyStart = source.indexOf(QStringLiteral("void SettingsDialog::onApplyYamlUpdates()"));
    QVERIFY2(applyStart >= 0, "onApplyYamlUpdates must exist");
    const qsizetype nextFn = source.indexOf(QStringLiteral("\nvoid SettingsDialog::"), applyStart + 1);
    const QString body = source.mid(applyStart, (nextFn < 0 ? source.size() : nextFn) - applyStart);

    const qsizetype confirmIdx = body.indexOf(QStringLiteral("QMessageBox::question"));
    const qsizetype dispatchIdx = body.indexOf(QStringLiteral("invokeMethod(m_yamlUpdateWorker, \"doApply\""));
    QVERIFY2(confirmIdx >= 0, "onApplyYamlUpdates should show a confirm dialog");
    QVERIFY2(body.contains(QStringLiteral("m_pendingApplyConfirmation")),
             "onApplyYamlUpdates must render core-owned apply_confirmation copy");
    QVERIFY2(dispatchIdx >= 0, "onApplyYamlUpdates should dispatch the apply work to the worker");
    QVERIFY2(confirmIdx < dispatchIdx,
             "onApplyYamlUpdates must confirm BEFORE dispatching the apply — order matters");
    QVERIFY2(body.contains(QStringLiteral("Q_ARG(QString, m_installationRoot)")) &&
                 body.contains(QStringLiteral("Q_ARG(YamlDataUpdateApproval, m_pendingApproval)")),
             "onApplyYamlUpdates must forward explicit m_installationRoot and paired m_pendingApproval");

    const QString worker = readFile(QStringLiteral("src/workers/yamlupdateworker.cpp"));
    QVERIFY2(worker.contains(QStringLiteral("classic::update::apply_yaml_data_updates(")),
             "YamlUpdateWorker::doApply should call the deepened apply_yaml_data_updates bridge");
    QVERIFY2(worker.contains(QStringLiteral("YamlApprovedFileDto")) &&
                 worker.contains(QStringLiteral("YamlDataUpdateApprovalDto")),
             "YamlUpdateWorker::doApply must marshal paired YamlApprovedFileDto entries");
}

void YamlUpdateWiringTests::settings_dialog_rollback_slot_calls_bridge_and_uses_core_confirmation()
{
    const QString dialog = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!dialog.isEmpty(), "settingsdialog.cpp must be readable");

    const qsizetype rollbackStart = dialog.indexOf(QStringLiteral("void SettingsDialog::onRollbackYamlUpdate()"));
    QVERIFY2(rollbackStart >= 0, "onRollbackYamlUpdate must exist");
    const qsizetype nextFn = dialog.indexOf(QStringLiteral("\nvoid SettingsDialog::"), rollbackStart + 1);
    const QString body = dialog.mid(rollbackStart, (nextFn < 0 ? dialog.size() : nextFn) - rollbackStart);

    const qsizetype confirmFetchIdx = body.indexOf(QStringLiteral("YamlUpdateWorker::rollbackConfirmation()"));
    const qsizetype confirmDialogIdx = body.indexOf(QStringLiteral("QMessageBox::question"));
    const qsizetype dispatchIdx = body.indexOf(QStringLiteral("invokeMethod(m_yamlUpdateWorker, \"doRollback\""));
    QVERIFY2(confirmFetchIdx >= 0 && confirmDialogIdx > confirmFetchIdx && dispatchIdx > confirmDialogIdx,
             "onRollbackYamlUpdate must fetch core rollback confirmation and confirm before dispatching doRollback");

    const QString worker = readFile(QStringLiteral("src/workers/yamlupdateworker.cpp"));
    QVERIFY2(worker.contains(QStringLiteral("classic::update::yaml_data_rollback_confirmation()")),
             "YamlUpdateWorker::rollbackConfirmation should call classic::update::yaml_data_rollback_confirmation");
    QVERIFY2(worker.contains(QStringLiteral("classic::update::rollback_yaml_data_updates()")),
             "YamlUpdateWorker::doRollback should call classic::update::rollback_yaml_data_updates");
    QVERIFY2(worker.contains(QStringLiteral("dto.outcome")) && worker.contains(QStringLiteral("dto.severity")) &&
                 worker.contains(QStringLiteral("dto.headline")) && worker.contains(QStringLiteral("dto.detail_lines")),
             "YamlUpdateWorker::doRollback should project core Display Content and frozen tokens");
}

void YamlUpdateWiringTests::settings_dialog_serializes_yaml_update_actions()
{
    const QString source = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!source.isEmpty(), "settingsdialog.cpp must be readable");

    const auto functionBody = [&source](const QString& signature) {
        const qsizetype start = source.indexOf(signature);
        if (start < 0) {
            return QString{};
        }
        const qsizetype next = source.indexOf(QStringLiteral("\nvoid SettingsDialog::"), start + 1);
        return source.mid(start, (next < 0 ? source.size() : next) - start);
    };

    const QStringList actionSignatures{
        QStringLiteral("void SettingsDialog::onCheckForYamlUpdates()"),
        QStringLiteral("void SettingsDialog::onApplyYamlUpdates()"),
        QStringLiteral("void SettingsDialog::onRollbackYamlUpdate()"),
    };
    for (const auto& signature : actionSignatures) {
        const QString body = functionBody(signature);
        QVERIFY2(!body.isEmpty(), qPrintable(signature + QStringLiteral(" must exist")));
        const qsizetype guardIndex = body.indexOf(QStringLiteral("if (m_yamlUpdateBusy)"));
        const qsizetype busyStartIndex = body.indexOf(QStringLiteral("m_yamlUpdateBusy = true"));
        QVERIFY2(guardIndex >= 0,
                 qPrintable(signature + QStringLiteral(" must reject clicks while another YAML operation is active")));
        QVERIFY2(busyStartIndex >= 0 && guardIndex < busyStartIndex,
                 qPrintable(signature + QStringLiteral(" must reject re-entry before starting new worker work")));
    }

    const QString rollbackBody = functionBody(QStringLiteral("void SettingsDialog::onRollbackYamlUpdate()"));
    const qsizetype dispatchIndex =
        rollbackBody.indexOf(QStringLiteral("invokeMethod(m_yamlUpdateWorker, \"doRollback\""));
    QVERIFY2(dispatchIndex >= 0, "onRollbackYamlUpdate must dispatch to the worker");

    const QString beforeDispatch = rollbackBody.left(dispatchIndex);
    QVERIFY2(beforeDispatch.contains(QStringLiteral("m_btnCheckYamlUpdates->setEnabled(false)")),
             "Rollback must disable Check before queueing worker work");
    QVERIFY2(beforeDispatch.contains(QStringLiteral("m_btnApplyYamlUpdates->setEnabled(false)")),
             "Rollback must disable Apply before queueing worker work");
    QVERIFY2(beforeDispatch.contains(QStringLiteral("m_btnRollbackYamlUpdates->setEnabled(false)")),
             "Rollback must disable itself before queueing worker work");

    const QString finishedBody = functionBody(QStringLiteral("void SettingsDialog::onYamlRollbackFinished"));
    QVERIFY2(finishedBody.contains(QStringLiteral("m_btnCheckYamlUpdates->setEnabled(true)")),
             "Rollback completion must restore Check");
    QVERIFY2(finishedBody.contains(QStringLiteral("m_pendingApproval.clear()")) &&
                 finishedBody.contains(QStringLiteral("m_pendingApplyConfirmation.clear()")),
             "Rollback completion must invalidate the reviewed approval because the installed state changed");
    QVERIFY2(finishedBody.contains(QStringLiteral("m_btnApplyYamlUpdates->setEnabled(false)")),
             "Rollback completion must keep Apply disabled until a fresh Check reviews the new installed state");
    QVERIFY2(finishedBody.contains(QStringLiteral("m_btnRollbackYamlUpdates->setEnabled(true)")),
             "Rollback completion must restore Rollback");
}

void YamlUpdateWiringTests::settings_dialog_apply_button_starts_disabled_and_re_enables_on_update()
{
    const QString source = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!source.isEmpty(), "settingsdialog.cpp must be readable");

    const QRegularExpression initialDisabled(QStringLiteral(R"(m_btnApplyYamlUpdates->setEnabled\(false\))"));
    QVERIFY2(initialDisabled.match(source).hasMatch(),
             "Apply button must start disabled (nothing to apply until Check reveals updates)");

    const qsizetype handlerStart = source.indexOf(QStringLiteral("void SettingsDialog::onYamlCheckFinished"));
    QVERIFY2(handlerStart >= 0, "onYamlCheckFinished must exist to receive worker results");
    const qsizetype nextFn = source.indexOf(QStringLiteral("\nvoid SettingsDialog::"), handlerStart + 1);
    const QString body = source.mid(handlerStart, (nextFn < 0 ? source.size() : nextFn) - handlerStart);
    QVERIFY2(body.contains(QStringLiteral("result.canApply && !result.approval.isEmpty()")),
             "onYamlCheckFinished must gate Apply strictly on result.canApply && !result.approval.isEmpty()");
    QVERIFY2(body.contains(QStringLiteral("m_btnApplyYamlUpdates->setEnabled(true)")),
             "onYamlCheckFinished must re-enable Apply when compatible updates are approved");
}

void YamlUpdateWiringTests::cli_registers_yaml_update_flags_and_dispatches_before_scan()
{
    const QString argsSource = readFile(QStringLiteral("../classic-cli/src/cli_args.cpp"));
    QVERIFY2(!argsSource.isEmpty(), "classic-cli/src/cli_args.cpp must be readable");

    QVERIFY2(argsSource.contains(QStringLiteral("--check-yaml-updates")),
             "CLI should register a --check-yaml-updates flag");
    QVERIFY2(argsSource.contains(QStringLiteral("--apply-yaml-updates")),
             "CLI should register an --apply-yaml-updates flag");
    QVERIFY2(argsSource.contains(QStringLiteral("--rollback-yaml-updates")),
             "CLI should register a --rollback-yaml-updates flag");

    const QString mainSource = readFile(QStringLiteral("../classic-cli/src/main.cpp"));
    QVERIFY2(!mainSource.isEmpty(), "classic-cli/src/main.cpp must be readable");

    const qsizetype applyIdx = mainSource.indexOf(QStringLiteral("run_apply_yaml_updates(args)"));
    const qsizetype checkIdx = mainSource.indexOf(QStringLiteral("run_check_yaml_updates(args)"));
    const qsizetype scanIdx = mainSource.indexOf(QStringLiteral("run_scan(args)"));

    QVERIFY2(applyIdx >= 0, "main.cpp should dispatch to run_apply_yaml_updates");
    QVERIFY2(checkIdx >= 0, "main.cpp should dispatch to run_check_yaml_updates");
    QVERIFY2(scanIdx >= 0, "main.cpp should still have the run_scan fallback");
    QVERIFY2(applyIdx < scanIdx && checkIdx < scanIdx,
             "main.cpp must dispatch YAML update handlers BEFORE falling through to run_scan");
}

void YamlUpdateWiringTests::cli_handler_reads_update_check_setting_and_forwards_to_bridge()
{
    const QString handlerSource = readFile(QStringLiteral("../classic-cli/src/yaml_update.cpp"));
    QVERIFY2(!handlerSource.isEmpty(), "classic-cli/src/yaml_update.cpp must be readable");

    QVERIFY2(handlerSource.contains(QStringLiteral("user_settings_open_update_preferences")),
             "CLI YAML update handler must read the typed User Settings update preferences");
    QVERIFY2(handlerSource.contains(QStringLiteral("preferences.update_check")),
             "CLI YAML update handler must use the typed Update Check preference");
    QVERIFY2(handlerSource.contains(QStringLiteral("read_update_check_setting")),
             "CLI handler should use a dedicated setting-reader helper");

    const QRegularExpression forward(QStringLiteral(R"(check_yaml_data_updates\([^;]*,\s*enabled\s*\))"));
    QVERIFY2(forward.match(handlerSource).hasMatch(),
             "CLI handler must pass the explicit Installation Root and Update Check setting to check_yaml_data_updates");
}

void YamlUpdateWiringTests::native_yaml_update_callers_use_first_party_bridge_helpers()
{
    const QString cliSource = readFile(QStringLiteral("../classic-cli/src/yaml_update.cpp"));
    QVERIFY2(!cliSource.isEmpty(), "classic-cli/src/yaml_update.cpp must be readable");
    QVERIFY2(cliSource.contains(QStringLiteral("classic::update::check_yaml_data_updates(")),
             "CLI check path should call check_yaml_data_updates");
    QVERIFY2(cliSource.contains(QStringLiteral("classic::update::apply_yaml_data_updates(")),
             "CLI apply path should call apply_yaml_data_updates");
    QVERIFY2(cliSource.contains(QStringLiteral("classic::update::rollback_yaml_data_updates(")),
             "CLI rollback path should call rollback_yaml_data_updates");
    QVERIFY2(!containsNativeYamlRecipeDuplication(cliSource),
             "CLI must not duplicate YAML Data channel constants, numeric tags, or schema entries");

    const QString dialogSource = readFile(QStringLiteral("src/app/settingsdialog.cpp"));
    QVERIFY2(!dialogSource.isEmpty(), "settingsdialog.cpp must be readable");
    QVERIFY2(!containsNativeYamlRecipeDuplication(dialogSource),
             "SettingsDialog must not duplicate YAML Data channel constants, numeric tags, or schema entries");
    QVERIFY2(!containsRetiredWebSurface(dialogSource), "SettingsDialog must not reference retired classic::web");

    const QString workerSource = readFile(QStringLiteral("src/workers/yamlupdateworker.cpp"));
    QVERIFY2(!workerSource.isEmpty(), "yamlupdateworker.cpp must be readable");
    QVERIFY2(workerSource.contains(QStringLiteral("classic::update::check_yaml_data_updates(")),
             "YamlUpdateWorker check path should call check_yaml_data_updates");
    QVERIFY2(workerSource.contains(QStringLiteral("classic::update::apply_yaml_data_updates(")),
             "YamlUpdateWorker apply path should call apply_yaml_data_updates");
    QVERIFY2(workerSource.contains(QStringLiteral("classic::update::rollback_yaml_data_updates(")),
             "YamlUpdateWorker rollback path should call rollback_yaml_data_updates");
    QVERIFY2(workerSource.contains(QStringLiteral("classic::update::yaml_data_rollback_confirmation(")),
             "YamlUpdateWorker should call yaml_data_rollback_confirmation");
    QVERIFY2(!containsNativeYamlRecipeDuplication(workerSource),
             "YamlUpdateWorker must not duplicate YAML Data channel constants, numeric tags, or schema entries");
    QVERIFY2(!containsRetiredWebSurface(workerSource), "YamlUpdateWorker must not reference retired classic::web");
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-yaml-update-wiring", YamlUpdateWiringTests)
#include "test_yaml_update_wiring.moc"
