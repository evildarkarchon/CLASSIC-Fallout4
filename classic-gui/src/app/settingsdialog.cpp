#include "settingsdialog.h"

#include <QApplication>
#include <QCloseEvent>
#include <QDir>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QFormLayout>
#include <QGroupBox>
#include <QHBoxLayout>
#include <QMessageBox>
#include <QMetaType>
#include <QSet>
#include <QStringList>
#include <QThread>
#include <QVBoxLayout>

#include <string>

#include "core/guiusersettings.h"
#include "core/rust_qt_bridge.h"
#include "core/signalhub.h"
#include "widgets/toggleswitch.h"
#include "workers/updateworker.h"
#include "workers/yamlupdateworker.h"

#include "classic_cxx_bridge/scangame.h"
#include "rust/cxx.h"

namespace {

/// Maps frozen `UpdateDisplaySeverity` Vocabulary Tokens to the GUI dark-theme palette.
QString updateSeverityColor(const QString& severity)
{
    if (severity == QLatin1String("notice")) {
        return QStringLiteral("#5599dd");
    }
    if (severity == QLatin1String("warning")) {
        return QStringLiteral("#e8b339");
    }
    if (severity == QLatin1String("failure")) {
        return QStringLiteral("#ff6b6b");
    }
    if (severity == QLatin1String("success")) {
        return QStringLiteral("#52ff52");
    }
    return QStringLiteral("#e0e0e0");
}

void applyUpdateSeverityStyle(QLabel* label, const QString& severity)
{
    if (!label) {
        return;
    }
    if (severity.isEmpty()) {
        label->setStyleSheet(QString());
        return;
    }
    label->setStyleSheet(QStringLiteral("color: %1;").arg(updateSeverityColor(severity)));
}

QString formatConfirmationBody(const YamlOperationConfirmation& confirmation)
{
    QStringList sections;
    if (!confirmation.summary.isEmpty()) {
        sections.push_back(confirmation.summary);
    }
    if (!confirmation.detailLines.isEmpty()) {
        sections.push_back(confirmation.detailLines.join(QLatin1Char('\n')));
    }
    return sections.join(QStringLiteral("\n\n"));
}

QString formatAppUpdateStatus(const AppUpdateDisplayResult& result)
{
    QStringList lines;
    if (!result.headline.isEmpty()) {
        lines.push_back(result.headline);
    }
    for (const QString& line : result.detailLines) {
        if (!line.isEmpty()) {
            lines.push_back(line);
        }
    }
    if (result.isActionable && !result.ctaUrl.isEmpty()) {
        lines.push_back(result.ctaUrl);
    }
    return lines.join(QLatin1Char('\n'));
}

QString formatYamlCheckDisplay(const YamlCheckResult& result)
{
    QStringList lines;
    if (!result.headline.isEmpty()) {
        lines.push_back(result.headline);
    }
    for (const QString& line : result.detailLines) {
        if (!line.isEmpty()) {
            lines.push_back(line);
        }
    }
    for (const QString& fileLine : result.compatibleFiles) {
        if (!fileLine.isEmpty()) {
            lines.push_back(QStringLiteral("• ") + fileLine);
        }
    }
    for (const QString& fileLine : result.incompatibleFiles) {
        if (!fileLine.isEmpty()) {
            lines.push_back(QStringLiteral("• ") + fileLine);
        }
    }
    if (!result.upgradeNotice.isEmpty()) {
        lines.push_back(result.upgradeNotice);
    }
    return lines.join(QLatin1Char('\n'));
}

QString formatYamlApplyDisplay(const YamlApplyResult& result)
{
    QStringList lines;
    if (!result.headline.isEmpty()) {
        lines.push_back(result.headline);
    }
    for (const QString& line : result.detailLines) {
        if (!line.isEmpty()) {
            lines.push_back(line);
        }
    }
    for (const QString& line : result.installedLines) {
        if (!line.isEmpty()) {
            lines.push_back(QStringLiteral("• ") + line);
        }
    }
    for (const QString& line : result.failedLines) {
        if (!line.isEmpty()) {
            lines.push_back(QStringLiteral("• ") + line);
        }
    }
    return lines.join(QLatin1Char('\n'));
}

QString formatYamlRollbackDisplay(const YamlRollbackResult& result)
{
    QStringList lines;
    if (!result.headline.isEmpty()) {
        lines.push_back(result.headline);
    }
    for (const QString& line : result.detailLines) {
        if (!line.isEmpty()) {
            lines.push_back(line);
        }
    }
    return lines.join(QLatin1Char('\n'));
}

} // namespace

// ── Construction ───────────────────────────────────────────────────

SettingsDialog::SettingsDialog(const QString& installationRoot, SignalHub* signalHub, QWidget* parent)
    : QDialog(parent)
    , m_installationRoot(installationRoot)
    , m_signalHub(signalHub)
{
    // Register the update result structs with Qt's meta system so queued
    // signals across worker threads can marshal them. Safe to call repeatedly
    // — Qt deduplicates internally.
    qRegisterMetaType<AppUpdateDisplayResult>("AppUpdateDisplayResult");
    qRegisterMetaType<YamlApprovedFile>("YamlApprovedFile");
    qRegisterMetaType<YamlDataUpdateApproval>("YamlDataUpdateApproval");
    qRegisterMetaType<YamlOperationConfirmation>("YamlOperationConfirmation");
    qRegisterMetaType<YamlCheckResult>("YamlCheckResult");
    qRegisterMetaType<YamlApplyResult>("YamlApplyResult");
    qRegisterMetaType<YamlRollbackResult>("YamlRollbackResult");

    setWindowTitle(QStringLiteral("Settings"));
    setModal(true);
    setupUi();
    loadSettings();
}

SettingsDialog::~SettingsDialog()
{
    // Tear down worker threads cleanly. `QThread::quit` returns as soon as the
    // current slot finishes, so in-flight check/apply work runs to completion
    // instead of being interrupted.
    if (m_appUpdateThread) {
        m_appUpdateThread->quit();
        m_appUpdateThread->wait();
    }
    if (m_yamlUpdateThread) {
        m_yamlUpdateThread->quit();
        m_yamlUpdateThread->wait();
    }
}

void SettingsDialog::closeEvent(QCloseEvent* event)
{
    if (!canCloseDialog()) {
        event->ignore();
        return;
    }

    QDialog::closeEvent(event);
}

void SettingsDialog::reject()
{
    if (!canCloseDialog()) {
        return;
    }

    QDialog::reject();
}

bool SettingsDialog::canCloseDialog()
{
    if (!m_yamlUpdateBusy && !m_appUpdateBusy) {
        return true;
    }

    QMessageBox::information(
        this, QStringLiteral("Update In Progress"),
        QStringLiteral("Please wait for the current update operation to finish before closing Settings."));
    return false;
}

// ── UI Setup ───────────────────────────────────────────────────────

void SettingsDialog::setupUi()
{
    setMinimumSize(500, 450);

    auto* mainLayout = new QVBoxLayout(this);
    mainLayout->setContentsMargins(16, 16, 16, 16);
    mainLayout->setSpacing(12);

    // Tab widget
    auto* tabs = new QTabWidget();
    setupGeneralTab(tabs);
    setupScanningTab(tabs);
    setupPathsTab(tabs);
    setupUpdatesTab(tabs);
    mainLayout->addWidget(tabs);

    // Button row: [Reset to Defaults] [stretch] [Cancel] [OK]
    {
        auto* btnRow = new QHBoxLayout();

        auto* btnReset = new QPushButton(QStringLiteral("Reset to Defaults"));
        btnReset->setObjectName(QStringLiteral("settings.resetButton"));
        connect(btnReset, &QPushButton::clicked, this, &SettingsDialog::resetToDefaults);
        btnRow->addWidget(btnReset);

        btnRow->addStretch();

        auto* btnCancel = new QPushButton(QStringLiteral("Cancel"));
        btnCancel->setObjectName(QStringLiteral("settings.cancelButton"));
        connect(btnCancel, &QPushButton::clicked, this, &QDialog::reject);
        btnRow->addWidget(btnCancel);

        auto* btnOk = new QPushButton(QStringLiteral("OK"));
        btnOk->setObjectName(QStringLiteral("settings.okButton"));
        btnOk->setDefault(true);
        connect(btnOk, &QPushButton::clicked, this, [this]() {
            if (saveSettings()) {
                accept();
            }
        });
        btnRow->addWidget(btnOk);

        mainLayout->addLayout(btnRow);
    }
}

void SettingsDialog::setupGeneralTab(QTabWidget* tabs)
{
    auto* tab = new QWidget();
    auto* layout = new QFormLayout(tab);
    layout->setContentsMargins(16, 16, 16, 16);
    layout->setSpacing(8);

    m_comboGameVersion = new QComboBox();
    m_comboGameVersion->setObjectName(QStringLiteral("settings.gameVersion"));
    m_comboGameVersion->addItems({QStringLiteral("Auto"), QStringLiteral("Original"), QStringLiteral("NextGen"),
                                  QStringLiteral("AnniversaryEdition"), QStringLiteral("VR")});
    layout->addRow(QStringLiteral("Game Version:"), m_comboGameVersion);

    m_comboUpdateSource = new QComboBox();
    m_comboUpdateSource->setObjectName(QStringLiteral("settings.updateSource"));
    m_comboUpdateSource->addItems({QStringLiteral("GitHub"), QStringLiteral("Both")});
    layout->addRow(QStringLiteral("Update Source:"), m_comboUpdateSource);

    // Keep startup update behavior in General so it's easy to find.
    m_chkUpdateCheck = new ToggleSwitch(QStringLiteral("Check for Updates on Startup"));
    m_chkUpdateCheck->setObjectName(QStringLiteral("settings.updateCheck"));
    layout->addRow(m_chkUpdateCheck);

    tabs->addTab(tab, QStringLiteral("General"));
}

void SettingsDialog::setupScanningTab(QTabWidget* tabs)
{
    auto* tab = new QWidget();
    auto* layout = new QVBoxLayout(tab);
    layout->setContentsMargins(16, 16, 16, 16);
    layout->setSpacing(8);

    m_chkFcxMode = new ToggleSwitch(QStringLiteral("FCX Mode"));
    m_chkFcxMode->setObjectName(QStringLiteral("settings.fcxMode"));
    m_chkFcxMode->setToolTip(QStringLiteral("Enable FCX local file checks for crash logs from your own installation."));
    m_chkSimplifyLogs = new ToggleSwitch(QStringLiteral("Simplify Logs"));
    m_chkSimplifyLogs->setObjectName(QStringLiteral("settings.simplifyLogs"));
    m_chkShowStatistics = new ToggleSwitch(QStringLiteral("Show Scan Statistics"));
    m_chkShowStatistics->setObjectName(QStringLiteral("settings.showStatistics"));
    m_chkShowFormIdValues = new ToggleSwitch(QStringLiteral("Show FormID Values"));
    m_chkShowFormIdValues->setObjectName(QStringLiteral("settings.formIdValueLookup"));
    m_chkMoveUnsolvedLogs = new ToggleSwitch(QStringLiteral("Move Unsolved Logs"));
    m_chkMoveUnsolvedLogs->setObjectName(QStringLiteral("settings.moveUnsolvedLogs"));
    m_chkAutoSwitchAfterScan = new ToggleSwitch(QStringLiteral("Auto Switch to Results After Scan"));
    m_chkAutoSwitchAfterScan->setObjectName(QStringLiteral("settings.autoSwitchAfterScan"));

    layout->addWidget(m_chkFcxMode);
    layout->addWidget(m_chkSimplifyLogs);
    layout->addWidget(m_chkShowStatistics);
    layout->addWidget(m_chkShowFormIdValues);
    layout->addWidget(m_chkMoveUnsolvedLogs);

    {
        auto* group = new QGroupBox(QStringLiteral("Unsolved Logs Destination"));
        auto* groupLayout = new QVBoxLayout(group);

        auto* helpLabel = new QLabel(
            QStringLiteral("Optional absolute folder for moved Unsolved Logs. Leave empty to use the canonical "
                           "CLASSIC Backup/Unsolved Logs folder."));
        helpLabel->setWordWrap(true);
        groupLayout->addWidget(helpLabel);

        auto* row = new QHBoxLayout();
        m_editUnsolvedLogsDestination = new QLineEdit();
        m_editUnsolvedLogsDestination->setObjectName(QStringLiteral("settings.unsolvedLogsDestination"));
        m_editUnsolvedLogsDestination->setPlaceholderText(QStringLiteral("Leave empty for canonical destination..."));
        row->addWidget(m_editUnsolvedLogsDestination);

        auto* btnBrowse = new QPushButton(QStringLiteral("Browse"));
        btnBrowse->setFixedWidth(80);
        connect(btnBrowse, &QPushButton::clicked, this, &SettingsDialog::onBrowseUnsolvedLogsDestination);
        row->addWidget(btnBrowse);

        auto* btnReset = new QPushButton(QStringLiteral("Reset"));
        btnReset->setFixedWidth(60);
        connect(btnReset, &QPushButton::clicked, this, &SettingsDialog::onResetUnsolvedLogsDestination);
        row->addWidget(btnReset);

        groupLayout->addLayout(row);
        layout->addWidget(group);
    }

    layout->addWidget(m_chkAutoSwitchAfterScan);

    // Max Concurrent Scans
    {
        auto* row = new QHBoxLayout();
        auto* label = new QLabel(QStringLiteral("Max Concurrent Scans (0 = auto):"));
        m_spinMaxConcurrentScans = new QSpinBox();
        m_spinMaxConcurrentScans->setObjectName(QStringLiteral("settings.maxConcurrentScans"));
        m_spinMaxConcurrentScans->setRange(0, 32);
        m_spinMaxConcurrentScans->setValue(0);
        m_spinMaxConcurrentScans->setButtonSymbols(QAbstractSpinBox::UpDownArrows);
        row->addWidget(label);
        row->addWidget(m_spinMaxConcurrentScans);
        row->addStretch();
        layout->addLayout(row);
    }

    layout->addStretch();
    tabs->addTab(tab, QStringLiteral("Scanning"));
}

void SettingsDialog::setupPathsTab(QTabWidget* tabs)
{
    auto* tab = new QWidget();
    auto* layout = new QVBoxLayout(tab);
    layout->setContentsMargins(16, 16, 16, 16);
    layout->setSpacing(8);

    // Game Folder section
    {
        auto* group = new QGroupBox(QStringLiteral("Game Folder"));
        auto* groupLayout = new QHBoxLayout(group);

        m_editGameFolder = new QLineEdit();
        m_editGameFolder->setObjectName(QStringLiteral("settings.gameRoot"));
        m_editGameFolder->setPlaceholderText(QStringLiteral("Path to game installation folder..."));
        groupLayout->addWidget(m_editGameFolder);

        auto* btnBrowse = new QPushButton(QStringLiteral("Browse"));
        btnBrowse->setFixedWidth(80);
        connect(btnBrowse, &QPushButton::clicked, this, &SettingsDialog::onBrowseGameFolder);
        groupLayout->addWidget(btnBrowse);

        auto* btnReset = new QPushButton(QStringLiteral("Reset"));
        btnReset->setFixedWidth(60);
        connect(btnReset, &QPushButton::clicked, this, &SettingsDialog::onResetGameFolder);
        groupLayout->addWidget(btnReset);

        layout->addWidget(group);
    }

    // INI Folder section
    {
        auto* group = new QGroupBox(QStringLiteral("INI Folder"));
        auto* groupLayout = new QHBoxLayout(group);

        m_editIniFolder = new QLineEdit();
        m_editIniFolder->setObjectName(QStringLiteral("settings.documentsRoot"));
        m_editIniFolder->setPlaceholderText(QStringLiteral("Leave empty for auto-detect..."));
        groupLayout->addWidget(m_editIniFolder);

        auto* btnBrowse = new QPushButton(QStringLiteral("Browse"));
        btnBrowse->setFixedWidth(80);
        connect(btnBrowse, &QPushButton::clicked, this, &SettingsDialog::onBrowseIniFolder);
        groupLayout->addWidget(btnBrowse);

        auto* btnReset = new QPushButton(QStringLiteral("Reset"));
        btnReset->setFixedWidth(60);
        connect(btnReset, &QPushButton::clicked, this, &SettingsDialog::onResetIniFolder);
        groupLayout->addWidget(btnReset);

        layout->addWidget(group);
    }

    // FormID Databases section
    {
        auto* group = new QGroupBox(QStringLiteral("Additional FormID Databases"));
        auto* groupLayout = new QVBoxLayout(group);

        auto* helpLabel = new QLabel(QStringLiteral("The built-in database is always included.\n"
                                                    "Add extra databases here if needed."));
        helpLabel->setWordWrap(true);
        groupLayout->addWidget(helpLabel);

        m_listFormIdDbs = new QListWidget();
        m_listFormIdDbs->setObjectName(QStringLiteral("settings.formIdDatabases"));
        groupLayout->addWidget(m_listFormIdDbs);

        auto* btnRow = new QHBoxLayout();
        auto* btnAdd = new QPushButton(QStringLiteral("Add..."));
        btnAdd->setObjectName(QStringLiteral("settings.addFormIdDatabases"));
        connect(btnAdd, &QPushButton::clicked, this, &SettingsDialog::onAddFormIdDb);
        btnRow->addWidget(btnAdd);

        auto* btnRemove = new QPushButton(QStringLiteral("Remove"));
        connect(btnRemove, &QPushButton::clicked, this, &SettingsDialog::onRemoveFormIdDb);
        btnRow->addWidget(btnRemove);

        btnRow->addStretch();
        groupLayout->addLayout(btnRow);

        layout->addWidget(group);
    }

    tabs->addTab(tab, QStringLiteral("Paths"));
}

void SettingsDialog::setupUpdatesTab(QTabWidget* tabs)
{
    auto* tab = new QWidget();
    auto* layout = new QVBoxLayout(tab);
    layout->setContentsMargins(16, 16, 16, 16);
    layout->setSpacing(8);

    auto* startupHint = new QLabel(QStringLiteral("Startup update checks are configured in the General tab."));
    startupHint->setWordWrap(true);
    layout->addWidget(startupHint);

    // Binary release updates (existing flow)
    {
        auto* group = new QGroupBox(QStringLiteral("Application Updates"));
        auto* groupLayout = new QVBoxLayout(group);

        auto* row = new QHBoxLayout();
        m_btnCheckNow = new QPushButton(QStringLiteral("Check for Updates Now"));
        connect(m_btnCheckNow, &QPushButton::clicked, this, &SettingsDialog::onCheckForUpdates);
        row->addWidget(m_btnCheckNow);
        row->addStretch();
        groupLayout->addLayout(row);

        m_lblUpdateStatus = new QLabel();
        m_lblUpdateStatus->setWordWrap(true);
        groupLayout->addWidget(m_lblUpdateStatus);

        layout->addWidget(group);
    }

    // YAML data updates (yaml-update-delivery Section 12)
    //
    // The worker calls the first-party YAML Data bridge entry points off the
    // UI thread because the Pages + Releases fallback path may block on
    // network timeouts.
    {
        auto* group = new QGroupBox(QStringLiteral("Data File Updates"));
        auto* groupLayout = new QVBoxLayout(group);

        auto* helpLabel =
            new QLabel(QStringLiteral("CLASSIC's crash-signature and mod-conflict data evolves faster than the binary. "
                                      "Check for and apply data updates here, or roll back the last applied update."));
        helpLabel->setWordWrap(true);
        groupLayout->addWidget(helpLabel);

        auto* btnRow = new QHBoxLayout();
        m_btnCheckYamlUpdates = new QPushButton(QStringLiteral("Check for Data Updates"));
        connect(m_btnCheckYamlUpdates, &QPushButton::clicked, this, &SettingsDialog::onCheckForYamlUpdates);
        btnRow->addWidget(m_btnCheckYamlUpdates);

        m_btnApplyYamlUpdates = new QPushButton(QStringLiteral("Apply Data Updates"));
        m_btnApplyYamlUpdates->setEnabled(false); // Enabled only after a successful check reveals updates.
        connect(m_btnApplyYamlUpdates, &QPushButton::clicked, this, &SettingsDialog::onApplyYamlUpdates);
        btnRow->addWidget(m_btnApplyYamlUpdates);

        m_btnRollbackYamlUpdates = new QPushButton(QStringLiteral("Rollback Data Update"));
        // The bridge returns a graceful "rolled_back=false, empty error" outcome
        // when no `.prev` exists, so we keep the button enabled and surface
        // "No previous version to roll back to" in the status label.
        connect(m_btnRollbackYamlUpdates, &QPushButton::clicked, this, &SettingsDialog::onRollbackYamlUpdate);
        btnRow->addWidget(m_btnRollbackYamlUpdates);

        btnRow->addStretch();
        groupLayout->addLayout(btnRow);

        m_lblYamlUpdateStatus = new QLabel();
        m_lblYamlUpdateStatus->setWordWrap(true);
        groupLayout->addWidget(m_lblYamlUpdateStatus);

        layout->addWidget(group);
    }

    layout->addStretch();
    tabs->addTab(tab, QStringLiteral("Updates"));
}

// ── Settings persistence ───────────────────────────────────────────

void SettingsDialog::loadSettings()
{
    if (m_installationRoot.isEmpty())
        return;

    try {
        m_settingsSnapshot = classic::gui::GuiUserSettings::open(m_installationRoot);
        applySettingsToWidgets(m_settingsSnapshot);

    } catch (const std::exception& e) {
        // Settings load failure is not fatal -- widgets keep defaults
        (void)e;
    } catch (...) {
        // Silently use defaults
    }
}

void SettingsDialog::applySettingsToWidgets(const classic::gui::GuiUserSettingsSnapshot& settings)
{
    const QString& gv = settings.scan.gameVersion;
    if (gv == QStringLiteral("Original"))
        m_comboGameVersion->setCurrentIndex(1);
    else if (gv == QStringLiteral("NextGen"))
        m_comboGameVersion->setCurrentIndex(2);
    else if (gv == QStringLiteral("AnniversaryEdition") || gv == QStringLiteral("AE"))
        m_comboGameVersion->setCurrentIndex(3);
    else if (gv == QStringLiteral("VR"))
        m_comboGameVersion->setCurrentIndex(4);
    else
        m_comboGameVersion->setCurrentIndex(0); // Auto

    m_chkFcxMode->setChecked(settings.scan.fcxMode);
    m_chkSimplifyLogs->setChecked(settings.scan.simplifyLogs);
    m_chkShowStatistics->setChecked(settings.scan.showStatistics);
    m_chkShowFormIdValues->setChecked(settings.scan.formIdValueLookup);
    m_chkMoveUnsolvedLogs->setChecked(settings.scan.moveUnsolvedLogs);
    m_chkAutoSwitchAfterScan->setChecked(settings.frontend.autoSwitchAfterScan);
    m_editUnsolvedLogsDestination->setText(settings.scan.unsolvedLogsDestination.value_or(QString{}));
    m_spinMaxConcurrentScans->setValue(settings.scan.maxConcurrentScans);
    m_editGameFolder->setText(settings.gameSetup.gameRoot.value_or(QString{}));
    m_editIniFolder->setText(settings.gameSetup.documentsRoot.value_or(QString{}));

    m_listFormIdDbs->clear();
    // Show the rows the managed game's scans actually read; Rust owns that selection (for
    // Fallout 4 VR it merges the shared Fallout4 rows with any legacy Fallout4VR rows).
    const auto databases = settings.scan.scanFormIdDatabases.value(settings.gameSetup.managedGame);
    for (const auto& database : databases) {
        m_listFormIdDbs->addItem(database);
    }

    m_chkUpdateCheck->setChecked(settings.update.updateCheck);
    m_comboUpdateSource->setCurrentText(settings.update.updateSource);
}

bool SettingsDialog::saveSettings()
{
    if (m_installationRoot.isEmpty())
        return true;

    const QString rawUnsolvedDestination =
        m_editUnsolvedLogsDestination ? m_editUnsolvedLogsDestination->text().trimmed() : QString();
    const QString unsolvedDestination =
        rawUnsolvedDestination.isEmpty() ? QString() : QDir::cleanPath(rawUnsolvedDestination);
    if (!unsolvedDestination.isEmpty() && !QDir::isAbsolutePath(unsolvedDestination)) {
        QMessageBox::warning(this, QStringLiteral("Settings Error"),
                             QStringLiteral("Unsolved Logs Destination must be an absolute path."));
        return false;
    }

    try {
        static const char* gameVersionStrings[] = {"auto", "Original", "NextGen", "AnniversaryEdition", "VR"};
        const int versionIndex = m_comboGameVersion->currentIndex();
        const QString selectedGameVersion =
            versionIndex >= 0 && versionIndex <= 4 ? QString::fromLatin1(gameVersionStrings[versionIndex]) : QString{};
        const QString rawGameText = m_editGameFolder ? m_editGameFolder->text().trimmed() : QString();
        const QString gameText = rawGameText.isEmpty() ? QString() : QDir::cleanPath(rawGameText);
        const QString rawExePath = m_settingsSnapshot.gameSetup.gameExecutable.value_or(QString{}).trimmed();
        const QString exePath = rawExePath.isEmpty() ? QString() : QDir::cleanPath(rawExePath);
        const QString rawIniText = m_editIniFolder->text().trimmed();
        const QString iniText = rawIniText.isEmpty() ? QString() : QDir::cleanPath(rawIniText);
        const auto normalized = classic::scangame::normalize_accepted_game_setup_paths(
            classic::toRustString(m_settingsSnapshot.gameSetup.managedGame),
            classic::toRustString(selectedGameVersion), classic::toRustString(gameText),
            classic::toRustString(iniText), classic::toRustString(exePath));
        const QString normalizedGameRoot =
            normalized.game_root.empty() ? QString() : QDir::cleanPath(classic::toQString(normalized.game_root));
        const QString normalizedExePath = normalized.game_executable.empty()
                                              ? QString()
                                              : QDir::cleanPath(classic::toQString(normalized.game_executable));
        const QString normalizedDocsRoot = normalized.documents_root.empty()
                                               ? QString()
                                               : QDir::cleanPath(classic::toQString(normalized.documents_root));
        const QString normalizedIniFolder =
            normalized.ini_folder.empty() ? QString() : QDir::cleanPath(classic::toQString(normalized.ini_folder));

        classic::gui::GuiUserSettingsChanges changes;
        changes.updateCheck = m_chkUpdateCheck->isChecked();
        changes.updateSource = m_comboUpdateSource->currentText();
        changes.autoSwitchAfterScan = m_chkAutoSwitchAfterScan->isChecked();
        if (!selectedGameVersion.isEmpty()) {
            changes.gameVersion = selectedGameVersion;
        }
        changes.fcxMode = m_chkFcxMode->isChecked();
        changes.simplifyLogs = m_chkSimplifyLogs->isChecked();
        changes.showStatistics = m_chkShowStatistics->isChecked();
        changes.formIdValueLookup = m_chkShowFormIdValues->isChecked();
        changes.moveUnsolvedLogs = m_chkMoveUnsolvedLogs->isChecked();
        changes.unsolvedLogsDestination = {
            true, unsolvedDestination.isEmpty() ? std::nullopt : std::optional<QString>{unsolvedDestination}};
        changes.maxConcurrentScans = m_spinMaxConcurrentScans->value();
        changes.gameRoot = {true,
                            normalizedGameRoot.isEmpty() ? std::nullopt : std::optional<QString>{normalizedGameRoot}};
        changes.gameExecutable = {
            true, normalizedExePath.isEmpty() ? std::nullopt : std::optional<QString>{normalizedExePath}};
        changes.documentsRoot = {
            true, normalizedDocsRoot.isEmpty() ? std::nullopt : std::optional<QString>{normalizedDocsRoot}};
        changes.iniFolder = {
            true, normalizedIniFolder.isEmpty() ? std::nullopt : std::optional<QString>{normalizedIniFolder}};

        // Rust decides which stored key these rows land under, so the dialog never writes the
        // managed game's raw key itself.
        QStringList selectedDatabases;
        for (int i = 0; i < m_listFormIdDbs->count(); ++i) {
            selectedDatabases.append(m_listFormIdDbs->item(i)->text());
        }
        changes.formIdDatabaseSave =
            classic::gui::GuiFormIdDatabaseSave{m_settingsSnapshot.gameSetup.managedGame, selectedDatabases};

        const auto result =
            classic::gui::GuiUserSettings::commit(m_installationRoot, m_settingsSnapshot.revision, changes);
        if (result.status == QStringLiteral("conflict")) {
            QMessageBox::warning(this, QStringLiteral("User Settings Changed"),
                                 QStringLiteral("User Settings changed while the dialog was open. "
                                                "Reload Settings and try again.\n\nExpected: %1\nFound: %2")
                                     .arg(result.expectedRevision, result.actualRevision));
            return false;
        }
        if (result.status != QStringLiteral("committed")) {
            QStringList diagnostics;
            for (const auto& diagnostic : result.diagnostics) {
                diagnostics.append(QStringLiteral("[%1] %2").arg(diagnostic.code, diagnostic.message));
            }
            QMessageBox::warning(this, QStringLiteral("Settings Error"),
                                 diagnostics.isEmpty() ? QStringLiteral("The settings update was rejected.")
                                                       : diagnostics.join(QLatin1Char('\n')));
            return false;
        }
        if (!result.diagnostics.empty()) {
            // Committed effects such as removing a legacy FormID Databases key must never be silent.
            QStringList diagnostics;
            for (const auto& diagnostic : result.diagnostics) {
                diagnostics.append(QStringLiteral("[%1] %2").arg(diagnostic.code, diagnostic.message));
            }
            QMessageBox::information(this, QStringLiteral("Settings Saved"), diagnostics.join(QLatin1Char('\n')));
        }

        return true;

    } catch (const std::exception& e) {
        QMessageBox::warning(this, QStringLiteral("Settings Error"),
                             QStringLiteral("Failed to save settings: ") + QString::fromUtf8(e.what()));
    } catch (...) {
        QMessageBox::warning(this, QStringLiteral("Settings Error"),
                             QStringLiteral("Failed to save settings: unknown error"));
    }

    return false;
}

void SettingsDialog::resetToDefaults()
{
    auto result =
        QMessageBox::question(this, QStringLiteral("Reset to Defaults"),
                              QStringLiteral("Are you sure you want to reset all settings to their defaults?"),
                              QMessageBox::Yes | QMessageBox::No, QMessageBox::No);

    if (result != QMessageBox::Yes)
        return;

    // Keep reset non-persistent until OK while sourcing all policy from the Rust-owned registry.
    applySettingsToWidgets(classic::gui::GuiUserSettings::publishedDefaults());
    m_lblUpdateStatus->clear();
    m_lblUpdateStatus->setStyleSheet(QString());
    m_btnApplyYamlUpdates->setEnabled(false);
    m_lblYamlUpdateStatus->clear();
    m_lblYamlUpdateStatus->setStyleSheet(QString());
    m_pendingApproval.clear();
    m_pendingApplyConfirmation.clear();
}

// ── Slot implementations ───────────────────────────────────────────

void SettingsDialog::onBrowseGameFolder()
{
    const QString initial = m_editGameFolder ? m_editGameFolder->text() : QString();
    QString dir = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Game Folder"), initial);
    if (!dir.isEmpty() && m_editGameFolder) {
        m_editGameFolder->setText(dir);
    }
}

void SettingsDialog::onResetGameFolder()
{
    if (m_editGameFolder) {
        m_editGameFolder->clear();
    }
}

void SettingsDialog::onBrowseIniFolder()
{
    QString dir = QFileDialog::getExistingDirectory(this, QStringLiteral("Select INI Folder"), m_editIniFolder->text());
    if (!dir.isEmpty()) {
        m_editIniFolder->setText(dir);
    }
}

void SettingsDialog::onResetIniFolder()
{
    m_editIniFolder->clear();
}

void SettingsDialog::onBrowseUnsolvedLogsDestination()
{
    const QString initial = m_editUnsolvedLogsDestination ? m_editUnsolvedLogsDestination->text() : QString();
    QString dir = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Unsolved Logs Destination"), initial);
    if (!dir.isEmpty() && m_editUnsolvedLogsDestination) {
        m_editUnsolvedLogsDestination->setText(dir);
    }
}

void SettingsDialog::onResetUnsolvedLogsDestination()
{
    if (m_editUnsolvedLogsDestination) {
        m_editUnsolvedLogsDestination->clear();
    }
}

void SettingsDialog::onAddFormIdDb()
{
    const QStringList files = selectFormIdDatabaseFiles();

    QSet<QString> seen;
    for (int i = 0; i < m_listFormIdDbs->count(); ++i) {
        seen.insert(QDir::cleanPath(m_listFormIdDbs->item(i)->text()).toLower());
    }

    for (const QString& file : files) {
        const QString key = QDir::cleanPath(file).toLower();
        if (seen.contains(key)) {
            continue;
        }

        m_listFormIdDbs->addItem(file);
        seen.insert(key);
    }
}

QStringList SettingsDialog::selectFormIdDatabaseFiles()
{
    return QFileDialog::getOpenFileNames(this, QStringLiteral("Select FormID Databases"), QString(),
                                         QStringLiteral("Database Files (*.db *.sqlite);;All Files (*)"));
}

void SettingsDialog::onRemoveFormIdDb()
{
    auto* item = m_listFormIdDbs->currentItem();
    if (item) {
        delete m_listFormIdDbs->takeItem(m_listFormIdDbs->row(item));
    }
}

void SettingsDialog::ensureAppUpdateWorker()
{
    if (m_appUpdateWorker) {
        return;
    }

    m_appUpdateThread = new QThread(this);
    m_appUpdateWorker = new UpdateWorker();
    m_appUpdateWorker->moveToThread(m_appUpdateThread);

    connect(m_appUpdateThread, &QThread::finished, m_appUpdateWorker, &QObject::deleteLater);
    connect(m_appUpdateWorker, &UpdateWorker::updateCheckCompleted, this, &SettingsDialog::onAppUpdateCheckFinished);

    m_appUpdateThread->start();
}

void SettingsDialog::onCheckForUpdates()
{
    if (m_appUpdateBusy) {
        return;
    }

    ensureAppUpdateWorker();
    m_appUpdateBusy = true;
    m_btnCheckNow->setEnabled(false);
    m_lblUpdateStatus->setStyleSheet(QString());
    m_lblUpdateStatus->setText(QStringLiteral("Checking for updates..."));

    const QString currentVersion = QApplication::applicationVersion();
    QMetaObject::invokeMethod(m_appUpdateWorker, "checkForUpdates", Qt::QueuedConnection,
                              Q_ARG(QString, currentVersion));
}

void SettingsDialog::onAppUpdateCheckFinished(const AppUpdateDisplayResult& result)
{
    m_appUpdateBusy = false;
    m_lblUpdateStatus->setText(formatAppUpdateStatus(result));
    applyUpdateSeverityStyle(m_lblUpdateStatus, result.severity);
    m_btnCheckNow->setEnabled(true);
}

// ── YAML data update slots (yaml-update-delivery Section 12) ──────────

void SettingsDialog::ensureYamlUpdateWorker()
{
    if (m_yamlUpdateWorker) {
        return;
    }

    m_yamlUpdateThread = new QThread(this);
    m_yamlUpdateWorker = new YamlUpdateWorker();
    m_yamlUpdateWorker->moveToThread(m_yamlUpdateThread);

    // Delete the worker object when the thread finishes (dialog close).
    // Parented to nullptr above so its lifetime is tied to the thread,
    // not to the QObject tree — otherwise we would race the parent
    // destructor with `moveToThread`.
    connect(m_yamlUpdateThread, &QThread::finished, m_yamlUpdateWorker, &QObject::deleteLater);

    // Queued connections (auto across threads) for the three result
    // signals. All UI mutations happen in the slots on the UI thread.
    connect(m_yamlUpdateWorker, &YamlUpdateWorker::checkFinished, this, &SettingsDialog::onYamlCheckFinished);
    connect(m_yamlUpdateWorker, &YamlUpdateWorker::applyFinished, this, &SettingsDialog::onYamlApplyFinished);
    connect(m_yamlUpdateWorker, &YamlUpdateWorker::rollbackFinished, this, &SettingsDialog::onYamlRollbackFinished);

    m_yamlUpdateThread->start();
}

void SettingsDialog::onCheckForYamlUpdates()
{
    // Result handlers are the sole owners of clearing this flag. Refusing
    // re-entry prevents another operation from being queued behind the active
    // worker call and clearing the dialog's busy state out of order.
    if (m_yamlUpdateBusy) {
        return;
    }

    ensureYamlUpdateWorker();
    m_yamlUpdateBusy = true;

    m_btnCheckYamlUpdates->setEnabled(false);
    m_btnApplyYamlUpdates->setEnabled(false);
    m_btnRollbackYamlUpdates->setEnabled(false);
    m_lblYamlUpdateStatus->setStyleSheet(QString());
    m_lblYamlUpdateStatus->setText(QStringLiteral("Checking for data updates..."));

    // Clear any prior review-bound approval before launching a fresh check.
    m_pendingApproval.clear();
    m_pendingApplyConfirmation.clear();

    const bool enabled = m_chkUpdateCheck && m_chkUpdateCheck->isChecked();

    // Fire-and-forget: the worker serializes the blocking bridge call on
    // its own thread with the explicit Installation Root.
    QMetaObject::invokeMethod(m_yamlUpdateWorker, "doCheck", Qt::QueuedConnection,
                              Q_ARG(QString, m_installationRoot), Q_ARG(bool, enabled));
}

void SettingsDialog::onApplyYamlUpdates()
{
    if (m_yamlUpdateBusy) {
        return;
    }

    // Refuse apply until a prior Check populated a review-bound approval.
    if (m_pendingApproval.isEmpty()) {
        m_lblYamlUpdateStatus->setText(
            QStringLiteral("Please run \"Check for Data Updates\" first to review the files that will be installed."));
        return;
    }

    const QString title = m_pendingApplyConfirmation.title.isEmpty() ? QStringLiteral("Apply YAML Data Updates")
                                                                     : m_pendingApplyConfirmation.title;
    const auto response = QMessageBox::question(this, title, formatConfirmationBody(m_pendingApplyConfirmation),
                                                QMessageBox::Yes | QMessageBox::No, QMessageBox::Yes);
    if (response != QMessageBox::Yes) {
        return;
    }

    ensureYamlUpdateWorker();
    m_yamlUpdateBusy = true;

    m_btnCheckYamlUpdates->setEnabled(false);
    m_btnApplyYamlUpdates->setEnabled(false);
    m_btnRollbackYamlUpdates->setEnabled(false);
    m_lblYamlUpdateStatus->setStyleSheet(QString());
    m_lblYamlUpdateStatus->setText(QStringLiteral("Applying data updates..."));

    const bool enabled = m_chkUpdateCheck && m_chkUpdateCheck->isChecked();

    QMetaObject::invokeMethod(m_yamlUpdateWorker, "doApply", Qt::QueuedConnection,
                              Q_ARG(QString, m_installationRoot), Q_ARG(bool, enabled),
                              Q_ARG(YamlDataUpdateApproval, m_pendingApproval));
}

void SettingsDialog::onRollbackYamlUpdate()
{
    if (m_yamlUpdateBusy) {
        return;
    }

    const YamlOperationConfirmation confirmation = YamlUpdateWorker::rollbackConfirmation();
    const QString title =
        confirmation.title.isEmpty() ? QStringLiteral("Rollback YAML Data Update") : confirmation.title;
    const auto response = QMessageBox::question(this, title, formatConfirmationBody(confirmation),
                                                QMessageBox::Yes | QMessageBox::No, QMessageBox::No);
    if (response != QMessageBox::Yes) {
        return;
    }

    ensureYamlUpdateWorker();
    m_yamlUpdateBusy = true;

    m_btnCheckYamlUpdates->setEnabled(false);
    m_btnApplyYamlUpdates->setEnabled(false);
    m_btnRollbackYamlUpdates->setEnabled(false);
    m_lblYamlUpdateStatus->setStyleSheet(QString());
    m_lblYamlUpdateStatus->setText(QStringLiteral("Rolling back data updates..."));

    QMetaObject::invokeMethod(m_yamlUpdateWorker, "doRollback", Qt::QueuedConnection);
}

void SettingsDialog::onYamlCheckFinished(YamlCheckResult result)
{
    m_yamlUpdateBusy = false;

    m_lblYamlUpdateStatus->setText(formatYamlCheckDisplay(result));
    applyUpdateSeverityStyle(m_lblYamlUpdateStatus, result.severity);

    if (result.canApply && !result.approval.isEmpty()) {
        m_pendingApproval = result.approval;
        m_pendingApplyConfirmation = result.applyConfirmation;
        m_btnApplyYamlUpdates->setEnabled(true);
    } else {
        m_pendingApproval.clear();
        m_pendingApplyConfirmation.clear();
        m_btnApplyYamlUpdates->setEnabled(false);
    }

    m_btnCheckYamlUpdates->setEnabled(true);
    m_btnRollbackYamlUpdates->setEnabled(true);
}

void SettingsDialog::onYamlApplyFinished(YamlApplyResult result)
{
    m_yamlUpdateBusy = false;

    m_lblYamlUpdateStatus->setText(formatYamlApplyDisplay(result));
    applyUpdateSeverityStyle(m_lblYamlUpdateStatus, result.severity);

    m_btnCheckYamlUpdates->setEnabled(true);
    m_btnRollbackYamlUpdates->setEnabled(true);

    // Clear the reviewed approval after any apply outcome (including
    // `requiresRecheck` / `"stale_approval"`), so Apply always requires a fresh Check.
    if (result.requiresRecheck || !m_pendingApproval.isEmpty()) {
        m_pendingApproval.clear();
        m_pendingApplyConfirmation.clear();
    }
    m_btnApplyYamlUpdates->setEnabled(false);
}

void SettingsDialog::onYamlRollbackFinished(YamlRollbackResult result)
{
    m_yamlUpdateBusy = false;

    m_lblYamlUpdateStatus->setText(formatYamlRollbackDisplay(result));
    applyUpdateSeverityStyle(m_lblYamlUpdateStatus, result.severity);

    m_btnCheckYamlUpdates->setEnabled(true);
    // Rollback changes the installed-state base of any reviewed approval, so Apply requires a fresh Check.
    m_pendingApproval.clear();
    m_pendingApplyConfirmation.clear();
    m_btnApplyYamlUpdates->setEnabled(false);
    m_btnRollbackYamlUpdates->setEnabled(true);
}
