#include "app/settingsdialog.h"
#include "core/guiusersettings.h"

#include <QAbstractButton>
#include <QCheckBox>
#include <QComboBox>
#include <QFile>
#include <QLineEdit>
#include <QListWidget>
#include <QMessageBox>
#include <QPushButton>
#include <QSpinBox>
#include <QTemporaryDir>
#include <QTimer>
#include <QtTest>

namespace {

/// Writes one current-schema User Settings fixture into a temporary CLASSIC root.
void writeSettings(const QString& root, const QByteArray& content)
{
    QFile file(root + QStringLiteral("/CLASSIC Settings.yaml"));
    QVERIFY(file.open(QIODevice::WriteOnly | QIODevice::Truncate));
    QCOMPARE(file.write(content), content.size());
}

/// Returns a minimal current document containing every setting edited by the dialog.
QByteArray dialogSettings()
{
    return QByteArrayLiteral("schema_version: \"1.0\"\n"
                             "CLASSIC_Settings:\n"
                             "  Update Check: true\n"
                             "  Update Source: GitHub\n"
                             "  Managed Game: Fallout4\n"
                             "  Game Version: Original\n"
                             "  Game Folder Path: C:/Games/Fallout4\n"
                             "  Game EXE Path: C:/Games/Fallout4/Fallout4.exe\n"
                             "  Documents Folder Path: C:/Documents/Fallout4\n"
                             "  INI Folder Path: C:/Documents/Fallout4\n"
                             "  FCX Mode: false\n"
                             "  Simplify Logs: false\n"
                             "  Show FormID Values: false\n"
                             "  Move Unsolved Logs: true\n"
                             "  Unsolved Logs Destination: null\n"
                             "  Max Concurrent Scans: 2\n"
                             "  FormID Databases:\n"
                             "    Fallout4: []\n"
                             "  Future Setting: preserve\n"
                             "UI:\n"
                             "  preferences:\n"
                             "    auto_switch_after_scan: true\n");
}

/// Closes the next modal message box and records its user-facing content.
void closeNextMessageBox(QString* title = nullptr, QString* text = nullptr)
{
    QTimer::singleShot(0, [title, text]() {
        for (QWidget* widget : QApplication::topLevelWidgets()) {
            auto* box = qobject_cast<QMessageBox*>(widget);
            if (!box) {
                continue;
            }
            if (title) {
                *title = box->windowTitle();
            }
            if (text) {
                *text = box->text();
            }
            box->accept();
            return;
        }
    });
}

/// Accepts the next modal confirmation with its explicit Yes result.
void acceptNextQuestion()
{
    QTimer::singleShot(0, []() {
        for (QWidget* widget : QApplication::topLevelWidgets()) {
            if (auto* box = qobject_cast<QMessageBox*>(widget)) {
                if (auto* yes = box->button(QMessageBox::Yes)) {
                    QTest::mouseClick(yes, Qt::LeftButton);
                }
                return;
            }
        }
    });
}

/// Finds a dialog button by its stable user-facing action label.
QPushButton* findButton(SettingsDialog& dialog, const QString& text)
{
    const auto buttons = dialog.findChildren<QPushButton*>();
    for (auto* button : buttons) {
        if (button->text() == text) {
            return button;
        }
    }
    return nullptr;
}

/// Settings dialog whose FormID picker returns deterministic files for behavior tests.
class TestableSettingsDialog final : public SettingsDialog {
public:
    explicit TestableSettingsDialog(const QString& dataDir)
        : SettingsDialog(dataDir, nullptr)
    {
    }

    QStringList selectedDatabases;

protected:
    /// Returns the test-authored multi-selection without opening a platform dialog.
    QStringList selectFormIdDatabaseFiles() override { return selectedDatabases; }
};

} // namespace

class SettingsDialogBehaviorTests : public QObject {
    Q_OBJECT

private slots:
    void cancel_discards_widget_changes_without_writing();
    void ok_commits_visible_settings_through_the_typed_update();
    /// Verifies that explicit first-run save bootstraps settings and derives the VR executable.
    void ok_bootstraps_missing_settings_with_the_selected_vr_executable();
    /// Verifies that Settings save normalizes executables for non-Fallout4 managed games too.
    void ok_normalizes_executable_for_non_fallout4_managed_game();
    void validation_failure_keeps_the_original_document();
    void concurrent_change_surfaces_conflict_and_preserves_newer_values();
    /// A VR user sees legacy Fallout4VR rows through the Rust read and is told when saving moves them.
    void vr_dialog_shows_legacy_formid_rows_and_reports_their_move_on_save();
    void formid_add_button_accepts_multiple_files_and_deduplicates_paths();
    void reset_uses_rust_owned_defaults_and_clears_dependent_executable();
    /// Verifies that rollback invalidates the reviewed update decision and disables Apply.
    void rollback_requires_a_fresh_update_check_before_apply();
    /// Verifies that YAML check/apply and app-update handlers render core Display Content verbatim.
    void update_handlers_render_display_content_and_respect_recheck();
    /// Verifies combo boxes and concurrency range come from core metadata with canonical item data.
    void controls_populate_from_core_validation_metadata_with_token_item_data();
    /// Verifies Unsolved Logs Destination accepts Unix/Proton paths on Windows via core path rules.
    void ok_accepts_unix_proton_unsolved_logs_destination_on_windows();
    /// Verifies legacy AE in YAML is normalized by core and SettingsDialog retains no dead AE branch.
    void legacy_ae_yaml_opens_as_anniversary_edition_without_gui_ae_alias();
};

void SettingsDialogBehaviorTests::cancel_discards_widget_changes_without_writing()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);
    auto* fcx = dialog.findChild<QCheckBox*>(QStringLiteral("settings.fcxMode"));
    auto* cancel = dialog.findChild<QPushButton*>(QStringLiteral("settings.cancelButton"));
    QVERIFY(fcx);
    QVERIFY(cancel);
    fcx->setChecked(true);

    QTest::mouseClick(cancel, Qt::LeftButton);

    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    QCOMPARE(persisted.readAll(), dialogSettings());
}

void SettingsDialogBehaviorTests::ok_commits_visible_settings_through_the_typed_update()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);
    auto* version = dialog.findChild<QComboBox*>(QStringLiteral("settings.gameVersion"));
    auto* updateSource = dialog.findChild<QComboBox*>(QStringLiteral("settings.updateSource"));
    auto* updateCheck = dialog.findChild<QCheckBox*>(QStringLiteral("settings.updateCheck"));
    auto* fcx = dialog.findChild<QCheckBox*>(QStringLiteral("settings.fcxMode"));
    auto* simplify = dialog.findChild<QCheckBox*>(QStringLiteral("settings.simplifyLogs"));
    auto* showStatistics = dialog.findChild<QCheckBox*>(QStringLiteral("settings.showStatistics"));
    auto* formIdLookup = dialog.findChild<QCheckBox*>(QStringLiteral("settings.formIdValueLookup"));
    auto* moveUnsolved = dialog.findChild<QCheckBox*>(QStringLiteral("settings.moveUnsolvedLogs"));
    auto* autoSwitch = dialog.findChild<QCheckBox*>(QStringLiteral("settings.autoSwitchAfterScan"));
    auto* destination = dialog.findChild<QLineEdit*>(QStringLiteral("settings.unsolvedLogsDestination"));
    auto* gameRoot = dialog.findChild<QLineEdit*>(QStringLiteral("settings.gameRoot"));
    auto* documentsRoot = dialog.findChild<QLineEdit*>(QStringLiteral("settings.documentsRoot"));
    auto* databases = dialog.findChild<QListWidget*>(QStringLiteral("settings.formIdDatabases"));
    auto* concurrency = dialog.findChild<QSpinBox*>(QStringLiteral("settings.maxConcurrentScans"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    QVERIFY(version);
    QVERIFY(updateSource);
    QVERIFY(updateCheck);
    QVERIFY(fcx);
    QVERIFY(simplify);
    QVERIFY(showStatistics);
    QVERIFY(formIdLookup);
    QVERIFY(moveUnsolved);
    QVERIFY(autoSwitch);
    QVERIFY(destination);
    QVERIFY(gameRoot);
    QVERIFY(documentsRoot);
    QVERIFY(databases);
    QVERIFY(concurrency);
    QVERIFY(ok);
    version->setCurrentText(QStringLiteral("NextGen"));
    updateSource->setCurrentText(QStringLiteral("Both"));
    updateCheck->setChecked(false);
    fcx->setChecked(true);
    simplify->setChecked(true);
    showStatistics->setChecked(true);
    formIdLookup->setChecked(true);
    moveUnsolved->setChecked(false);
    autoSwitch->setChecked(false);
    destination->setText(QStringLiteral("E:/Unsolved"));
    gameRoot->setText(QStringLiteral("E:/Games/Fallout4"));
    documentsRoot->setText(QStringLiteral("E:/Documents/Fallout4"));
    databases->addItem(QStringLiteral("E:/Databases/community.db"));
    concurrency->setValue(8);

    QTest::mouseClick(ok, Qt::LeftButton);

    QCOMPARE(dialog.result(), static_cast<int>(QDialog::Accepted));
    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QVERIFY(!reopened.update.updateCheck);
    QCOMPARE(reopened.update.updateSource, QStringLiteral("Both"));
    QVERIFY(!reopened.frontend.autoSwitchAfterScan);
    QCOMPARE(reopened.scan.gameVersion, QStringLiteral("NextGen"));
    QVERIFY(reopened.scan.fcxMode);
    QVERIFY(reopened.scan.simplifyLogs);
    QVERIFY(reopened.scan.showStatistics);
    QVERIFY(reopened.scan.formIdValueLookup);
    QVERIFY(!reopened.scan.moveUnsolvedLogs);
    QCOMPARE(reopened.scan.unsolvedLogsDestination.value(), QStringLiteral("E:/Unsolved"));
    QCOMPARE(reopened.scan.maxConcurrentScans, 8);
    QCOMPARE(reopened.gameSetup.gameRoot.value(), QStringLiteral("E:/Games/Fallout4"));
    QCOMPARE(reopened.gameSetup.documentsRoot.value(), QStringLiteral("E:/Documents/Fallout4"));
    QCOMPARE(reopened.gameSetup.gameExecutable.value(), QStringLiteral("E:/Games/Fallout4/Fallout4.exe"));
    QCOMPARE(reopened.scan.scanFormIdDatabases.value(QStringLiteral("Fallout4")),
             QStringList({QStringLiteral("E:/Databases/community.db")}));
    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    QVERIFY(persisted.readAll().contains("Future Setting: preserve"));
}

void SettingsDialogBehaviorTests::ok_bootstraps_missing_settings_with_the_selected_vr_executable()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    SettingsDialog dialog(root.path(), nullptr);
    auto* version = dialog.findChild<QComboBox*>(QStringLiteral("settings.gameVersion"));
    auto* gameRoot = dialog.findChild<QLineEdit*>(QStringLiteral("settings.gameRoot"));
    auto* documentsRoot = dialog.findChild<QLineEdit*>(QStringLiteral("settings.documentsRoot"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    QVERIFY(version);
    QVERIFY(gameRoot);
    QVERIFY(documentsRoot);
    QVERIFY(ok);
    version->setCurrentText(QStringLiteral("VR"));
    gameRoot->setText(QStringLiteral("E:/Games/Fallout4VR"));
    documentsRoot->setText(QStringLiteral("E:/Documents/Fallout4VR"));

    QTest::mouseClick(ok, Qt::LeftButton);

    QCOMPARE(dialog.result(), static_cast<int>(QDialog::Accepted));
    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(reopened.revision.startsWith(QStringLiteral("sha256:")), true);
    QCOMPARE(reopened.scan.gameVersion, QStringLiteral("VR"));
    QCOMPARE(reopened.gameSetup.gameExecutable.value(), QStringLiteral("E:/Games/Fallout4VR/Fallout4VR.exe"));
}

void SettingsDialogBehaviorTests::ok_normalizes_executable_for_non_fallout4_managed_game()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QByteArray skyrimSettings = dialogSettings();
    skyrimSettings.replace("Managed Game: Fallout4", "Managed Game: Skyrim");
    skyrimSettings.replace("Game Version: Original", "Game Version: auto");
    skyrimSettings.replace("Game Folder Path: C:/Games/Fallout4", "Game Folder Path: C:/Games/SkyrimSE");
    skyrimSettings.replace("Game EXE Path: C:/Games/Fallout4/Fallout4.exe", "Game EXE Path: null");
    writeSettings(root.path(), skyrimSettings);

    SettingsDialog dialog(root.path(), nullptr);
    auto* gameRoot = dialog.findChild<QLineEdit*>(QStringLiteral("settings.gameRoot"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    QVERIFY(gameRoot);
    QVERIFY(ok);
    gameRoot->setText(QStringLiteral("E:/Games/SkyrimSE"));

    QTest::mouseClick(ok, Qt::LeftButton);

    QCOMPARE(dialog.result(), static_cast<int>(QDialog::Accepted));
    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(reopened.gameSetup.managedGame, QStringLiteral("Skyrim"));
    QCOMPARE(reopened.gameSetup.gameExecutable.value(), QStringLiteral("E:/Games/SkyrimSE/SkyrimSE.exe"));
}

void SettingsDialogBehaviorTests::validation_failure_keeps_the_original_document()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);
    auto* destination = dialog.findChild<QLineEdit*>(QStringLiteral("settings.unsolvedLogsDestination"));
    auto* updateCheck = dialog.findChild<QCheckBox*>(QStringLiteral("settings.updateCheck"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    QVERIFY(destination);
    QVERIFY(updateCheck);
    QVERIFY(ok);
    destination->setText(QStringLiteral("relative/path"));
    updateCheck->setChecked(false);
    closeNextMessageBox();

    QTest::mouseClick(ok, Qt::LeftButton);

    QVERIFY(dialog.result() != static_cast<int>(QDialog::Accepted));
    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    QCOMPARE(persisted.readAll(), dialogSettings());
}

void SettingsDialogBehaviorTests::concurrent_change_surfaces_conflict_and_preserves_newer_values()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);
    const auto opened = classic::gui::GuiUserSettings::open(root.path());
    classic::gui::GuiUserSettingsChanges external;
    external.maxConcurrentScans = 4;
    QCOMPARE(classic::gui::GuiUserSettings::commit(root.path(), opened.revision, external).status,
             QStringLiteral("committed"));
    auto* concurrency = dialog.findChild<QSpinBox*>(QStringLiteral("settings.maxConcurrentScans"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    QVERIFY(concurrency);
    QVERIFY(ok);
    concurrency->setValue(12);
    QString title;
    QString message;
    closeNextMessageBox(&title, &message);

    QTest::mouseClick(ok, Qt::LeftButton);

    QCOMPARE(title, QStringLiteral("User Settings Changed"));
    QVERIFY(message.contains(QStringLiteral("Reload Settings and try again")));
    QCOMPARE(classic::gui::GuiUserSettings::open(root.path()).scan.maxConcurrentScans, 4);
}

void SettingsDialogBehaviorTests::vr_dialog_shows_legacy_formid_rows_and_reports_their_move_on_save()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), QByteArrayLiteral("schema_version: \"1.0\"\n"
                                                 "CLASSIC_Settings:\n"
                                                 "  Managed Game: Fallout 4 VR\n"
                                                 "  Game Version: VR\n"
                                                 "  FormID Databases:\n"
                                                 "    Fallout4VR:\n"
                                                 "      - databases/Legacy VR FormIDs.db\n"));
    SettingsDialog dialog(root.path(), nullptr);
    auto* databases = dialog.findChild<QListWidget*>(QStringLiteral("settings.formIdDatabases"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    QVERIFY(databases);
    QVERIFY(ok);
    QCOMPARE(databases->count(), 1);
    QCOMPARE(databases->item(0)->text(), QStringLiteral("databases/Legacy VR FormIDs.db"));
    databases->addItem(QStringLiteral("E:/Databases/vr-extra.db"));
    QString title;
    QString message;
    closeNextMessageBox(&title, &message);

    QTest::mouseClick(ok, Qt::LeftButton);

    QCOMPARE(dialog.result(), static_cast<int>(QDialog::Accepted));
    QVERIFY(message.contains(QStringLiteral("legacy_formid_databases_key_removed")));
    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(reopened.scan.scanFormIdDatabases.value(QStringLiteral("Fallout4")),
             QStringList({QStringLiteral("databases/Legacy VR FormIDs.db"), QStringLiteral("E:/Databases/vr-extra.db")}));
    // The legacy key is checked in the persisted document itself: the snapshot only projects
    // the rows each game's scan reads, which cannot show which stored key held them.
    QFile persisted(root.filePath(QStringLiteral("CLASSIC Settings.yaml")));
    QVERIFY(persisted.open(QIODevice::ReadOnly));
    QVERIFY(!persisted.readAll().contains("Fallout4VR:"));
}

void SettingsDialogBehaviorTests::formid_add_button_accepts_multiple_files_and_deduplicates_paths()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    TestableSettingsDialog dialog(root.path());
    dialog.selectedDatabases = {QStringLiteral("E:/Databases/one.db"), QStringLiteral("E:/Databases/./one.db"),
                                QStringLiteral("E:/Databases/two.sqlite")};
    auto* add = dialog.findChild<QPushButton*>(QStringLiteral("settings.addFormIdDatabases"));
    auto* databases = dialog.findChild<QListWidget*>(QStringLiteral("settings.formIdDatabases"));
    QVERIFY(add);
    QVERIFY(databases);

    QTest::mouseClick(add, Qt::LeftButton);
    QTest::mouseClick(add, Qt::LeftButton);

    QCOMPARE(databases->count(), 2);
    QCOMPARE(databases->item(0)->text(), QStringLiteral("E:/Databases/one.db"));
    QCOMPARE(databases->item(1)->text(), QStringLiteral("E:/Databases/two.sqlite"));
}

void SettingsDialogBehaviorTests::reset_uses_rust_owned_defaults_and_clears_dependent_executable()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);
    auto* reset = dialog.findChild<QPushButton*>(QStringLiteral("settings.resetButton"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    auto* moveUnsolved = dialog.findChild<QCheckBox*>(QStringLiteral("settings.moveUnsolvedLogs"));
    QVERIFY(reset);
    QVERIFY(ok);
    QVERIFY(moveUnsolved);
    acceptNextQuestion();

    QTest::mouseClick(reset, Qt::LeftButton);
    QVERIFY(moveUnsolved->isChecked());
    auto* gameRoot = dialog.findChild<QLineEdit*>(QStringLiteral("settings.gameRoot"));
    QVERIFY(gameRoot);
    QVERIFY(gameRoot->text().isEmpty());
    QTest::mouseClick(ok, Qt::LeftButton);

    const auto defaults = classic::gui::GuiUserSettings::publishedDefaults();
    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QCOMPARE(reopened.update.updateCheck, defaults.update.updateCheck);
    QCOMPARE(reopened.update.updateSource, defaults.update.updateSource);
    QCOMPARE(reopened.frontend.autoSwitchAfterScan, defaults.frontend.autoSwitchAfterScan);
    QCOMPARE(reopened.scan.gameVersion, defaults.scan.gameVersion);
    QCOMPARE(reopened.scan.fcxMode, defaults.scan.fcxMode);
    QCOMPARE(reopened.scan.simplifyLogs, defaults.scan.simplifyLogs);
    QCOMPARE(reopened.scan.showStatistics, defaults.scan.showStatistics);
    QCOMPARE(reopened.scan.formIdValueLookup, defaults.scan.formIdValueLookup);
    QCOMPARE(reopened.scan.moveUnsolvedLogs, defaults.scan.moveUnsolvedLogs);
    QCOMPARE(reopened.scan.unsolvedLogsDestination, defaults.scan.unsolvedLogsDestination);
    QCOMPARE(reopened.scan.maxConcurrentScans, defaults.scan.maxConcurrentScans);
    QVERIFY(reopened.scan.scanFormIdDatabases.value(reopened.gameSetup.managedGame).isEmpty());
    QCOMPARE(reopened.gameSetup.gameRoot, defaults.gameSetup.gameRoot);
    QCOMPARE(reopened.gameSetup.gameExecutable, defaults.gameSetup.gameExecutable);
    QCOMPARE(reopened.gameSetup.documentsRoot, defaults.gameSetup.documentsRoot);
}

void SettingsDialogBehaviorTests::rollback_requires_a_fresh_update_check_before_apply()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);
    auto* apply = findButton(dialog, QStringLiteral("Apply Data Updates"));
    QVERIFY(apply);

    YamlCheckResult check;
    check.outcome = QStringLiteral("update_available");
    check.severity = QStringLiteral("notice");
    check.headline = QStringLiteral("1 compatible YAML Data file available in release yaml-data-v2.");
    check.compatibleFiles = {QStringLiteral("CLASSIC Fallout4.yaml (schema 2.2, 1024 bytes)")};
    check.canApply = true;
    check.approval.releaseTag = QStringLiteral("yaml-data-v2");
    check.approval.files = {YamlApprovedFile{QStringLiteral("CLASSIC Fallout4.yaml"), QString(64, QLatin1Char('a'))}};
    check.applyConfirmation.title = QStringLiteral("Apply YAML Data Updates");
    check.applyConfirmation.summary = QStringLiteral("Download and install 1 approved YAML Data file?");
    QVERIFY(QMetaObject::invokeMethod(&dialog, "onYamlCheckFinished", Qt::DirectConnection,
                                      Q_ARG(YamlCheckResult, check)));
    QVERIFY(apply->isEnabled());

    YamlRollbackResult rollback;
    rollback.outcome = QStringLiteral("rolled_back");
    rollback.severity = QStringLiteral("success");
    rollback.headline = QStringLiteral("Rolled back 1 YAML Data file.");
    rollback.detailLines = {QStringLiteral("Rolled back CLASSIC Fallout4.yaml.")};
    QVERIFY(QMetaObject::invokeMethod(&dialog, "onYamlRollbackFinished", Qt::DirectConnection,
                                      Q_ARG(YamlRollbackResult, rollback)));

    QVERIFY(!apply->isEnabled());
}

void SettingsDialogBehaviorTests::update_handlers_render_display_content_and_respect_recheck()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);
    auto* apply = findButton(dialog, QStringLiteral("Apply Data Updates"));
    auto* checkNow = findButton(dialog, QStringLiteral("Check for Updates Now"));
    QVERIFY(apply);
    QVERIFY(checkNow);

    YamlCheckResult check;
    check.outcome = QStringLiteral("update_available");
    check.severity = QStringLiteral("notice");
    check.headline = QStringLiteral("1 compatible YAML Data file available in release yaml-data-v3.");
    check.compatibleFiles = {QStringLiteral("CLASSIC Main.yaml (schema 2.2, 512 bytes)")};
    check.incompatibleFiles = {QStringLiteral("CLASSIC Future.yaml (schema 3.0 — requires newer CLASSIC)")};
    check.upgradeNotice = QStringLiteral("Upgrade CLASSIC to consume the newer YAML Data.");
    check.canApply = true;
    check.approval.releaseTag = QStringLiteral("yaml-data-v3");
    check.approval.files = {YamlApprovedFile{QStringLiteral("CLASSIC Main.yaml"), QString(64, QLatin1Char('b'))}};
    check.applyConfirmation.title = QStringLiteral("Apply YAML Data Updates");
    check.applyConfirmation.summary = QStringLiteral("Download and install 1 approved YAML Data file?");
    QVERIFY(QMetaObject::invokeMethod(&dialog, "onYamlCheckFinished", Qt::DirectConnection,
                                      Q_ARG(YamlCheckResult, check)));
    QVERIFY(apply->isEnabled());

    YamlApplyResult staleApply;
    staleApply.outcome = QStringLiteral("stale_approval");
    staleApply.severity = QStringLiteral("warning");
    staleApply.headline = QStringLiteral("Approved YAML Data release yaml-data-v3 is stale; live release is yaml-data-v4.");
    staleApply.detailLines = {QStringLiteral("Run \"Check for Data Updates\" again to review the latest release before applying.")};
    staleApply.requiresRecheck = true;
    QVERIFY(QMetaObject::invokeMethod(&dialog, "onYamlApplyFinished", Qt::DirectConnection,
                                      Q_ARG(YamlApplyResult, staleApply)));
    QVERIFY(!apply->isEnabled());

    AppUpdateDisplayResult appUpdate;
    appUpdate.outcome = QStringLiteral("update_available");
    appUpdate.severity = QStringLiteral("notice");
    appUpdate.label = QStringLiteral("Update available");
    appUpdate.headline = QStringLiteral("Update available: v9.3.0");
    appUpdate.detailLines = {QStringLiteral("Release notes summary.")};
    appUpdate.ctaUrl = QStringLiteral("https://github.com/evildarkarchon/CLASSIC-Fallout4/releases/tag/v9.3.0");
    appUpdate.isActionable = true;
    checkNow->setEnabled(false);
    QVERIFY(QMetaObject::invokeMethod(&dialog, "onAppUpdateCheckFinished", Qt::DirectConnection,
                                      Q_ARG(AppUpdateDisplayResult, appUpdate)));
    QVERIFY(checkNow->isEnabled());
}

void SettingsDialogBehaviorTests::controls_populate_from_core_validation_metadata_with_token_item_data()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);

    const auto metadata = classic::gui::GuiUserSettings::validationMetadata();
    auto* version = dialog.findChild<QComboBox*>(QStringLiteral("settings.gameVersion"));
    auto* updateSource = dialog.findChild<QComboBox*>(QStringLiteral("settings.updateSource"));
    auto* concurrency = dialog.findChild<QSpinBox*>(QStringLiteral("settings.maxConcurrentScans"));
    QVERIFY(version);
    QVERIFY(updateSource);
    QVERIFY(concurrency);

    QCOMPARE(concurrency->minimum(), 0);
    QCOMPARE(concurrency->maximum(), metadata.maxConcurrentScansMax);

    QCOMPARE(version->count(), static_cast<int>(metadata.gameVersionOptions.size()));
    for (int i = 0; i < version->count(); ++i) {
        const auto& expected = metadata.gameVersionOptions[static_cast<std::size_t>(i)];
        QCOMPARE(version->itemText(i), expected.label);
        QCOMPARE(version->itemData(i).toString(), expected.token);
    }

    QCOMPARE(updateSource->count(), static_cast<int>(metadata.updateSourceOptions.size()));
    for (int i = 0; i < updateSource->count(); ++i) {
        const auto& expected = metadata.updateSourceOptions[static_cast<std::size_t>(i)];
        QCOMPARE(updateSource->itemText(i), expected.label);
        QCOMPARE(updateSource->itemData(i).toString(), expected.token);
    }
}

void SettingsDialogBehaviorTests::ok_accepts_unix_proton_unsolved_logs_destination_on_windows()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    writeSettings(root.path(), dialogSettings());
    SettingsDialog dialog(root.path(), nullptr);
    auto* destination = dialog.findChild<QLineEdit*>(QStringLiteral("settings.unsolvedLogsDestination"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    QVERIFY(destination);
    QVERIFY(ok);

    const QString protonPath =
        QStringLiteral("/home/deck/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/Unsolved");
    destination->setText(protonPath);

    QTest::mouseClick(ok, Qt::LeftButton);

    QCOMPARE(dialog.result(), static_cast<int>(QDialog::Accepted));
    const auto reopened = classic::gui::GuiUserSettings::open(root.path());
    QVERIFY(reopened.scan.unsolvedLogsDestination.has_value());
    QCOMPARE(reopened.scan.unsolvedLogsDestination.value(), protonPath);
}

void SettingsDialogBehaviorTests::legacy_ae_yaml_opens_as_anniversary_edition_without_gui_ae_alias()
{
    QTemporaryDir root;
    QVERIFY(root.isValid());
    QByteArray aeSettings = dialogSettings();
    aeSettings.replace("Game Version: Original", "Game Version: AE");
    writeSettings(root.path(), aeSettings);

    SettingsDialog dialog(root.path(), nullptr);
    auto* version = dialog.findChild<QComboBox*>(QStringLiteral("settings.gameVersion"));
    auto* ok = dialog.findChild<QPushButton*>(QStringLiteral("settings.okButton"));
    QVERIFY(version);
    QVERIFY(ok);

    // Rust core normalizes legacy AE on open, so the combo selects AnniversaryEdition by canonical token.
    QCOMPARE(version->currentData().toString(), QStringLiteral("AnniversaryEdition"));
    QCOMPARE(version->currentText(), QStringLiteral("AnniversaryEdition"));

    QTest::mouseClick(ok, Qt::LeftButton);
    QCOMPARE(dialog.result(), static_cast<int>(QDialog::Accepted));
    QCOMPARE(classic::gui::GuiUserSettings::open(root.path()).scan.gameVersion, QStringLiteral("AnniversaryEdition"));
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-settings-dialog-behavior", SettingsDialogBehaviorTests)
#include "test_settingsdialog_behavior.moc"
