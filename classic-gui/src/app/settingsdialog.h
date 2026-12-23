#pragma once

#include <QCheckBox>
#include <QComboBox>
#include <QDialog>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QPushButton>
#include <QSpinBox>
#include <QStringList>
#include <QTabWidget>

#include "core/guiusersettings.h"

// Qt's MOC-generated slot trampolines read queued-signal arguments out of
// QGenericArgument and pass them by value to the matching slot. That
// requires the complete definition of every slot argument type here, not
// just a forward declaration; otherwise moc_settingsdialog.cpp fails with
// "use of undefined type". Pulling the worker headers in gives MOC the
// full `AppUpdateDisplayResult` / `YamlCheckResult` / `YamlApplyResult` /
// `YamlRollbackResult` layouts without adding any dependency on the
// workers' bridge includes, which live in their `.cpp` translation units.
#include "../workers/updateworker.h"
#include "../workers/yamlupdateworker.h"

class QThread;
class QCloseEvent;
class SignalHub;
class UpdateWorker;
class YamlUpdateWorker;

class SettingsDialog : public QDialog {
    Q_OBJECT

public:
    explicit SettingsDialog(const QString& installationRoot, SignalHub* signalHub, QWidget* parent = nullptr);
    ~SettingsDialog() override;

protected:
    void closeEvent(QCloseEvent* event) override;
    void reject() override;

    /// Opens the platform file picker for additional FormID databases.
    ///
    /// The virtual seam keeps the modal picker replaceable in GUI behavior tests without changing production flow.
    virtual QStringList selectFormIdDatabaseFiles();

private:
    bool canCloseDialog();
    void setupUi();
    void setupGeneralTab(QTabWidget* tabs, const classic::gui::GuiUserSettingsValidationMetadata& metadata);
    void setupScanningTab(QTabWidget* tabs, const classic::gui::GuiUserSettingsValidationMetadata& metadata);
    void setupPathsTab(QTabWidget* tabs);
    void setupUpdatesTab(QTabWidget* tabs);
    /// Loads one revision-cohesive typed snapshot and applies it to every User Settings widget.
    void loadSettings();

    /// Previews and atomically commits all widget values against the loaded revision.
    ///
    /// Returns false without writing when validation rejects the update or another process changed the document.
    bool saveSettings();

    /// Applies one typed snapshot to all User Settings widgets without persistence.
    void applySettingsToWidgets(const classic::gui::GuiUserSettingsSnapshot& settings);

    /// Repopulates widgets from Rust-owned published defaults without writing User Settings.
    ///
    /// The originally loaded revision remains the base for the later atomic save, so Reset followed by Cancel
    /// changes nothing and Reset followed by OK still detects concurrent edits.
    void resetToDefaults();

    /// Lazily construct the app-update worker + its QThread on first use.
    void ensureAppUpdateWorker();

    /// Lazily construct the YAML-update worker + its QThread on first use.
    /// Kept lazy so the thread is only paid for when the user opens the
    /// Updates tab and clicks something. Safe to call repeatedly; subsequent
    /// calls are no-ops.
    void ensureYamlUpdateWorker();

private slots:
    void onBrowseGameFolder();
    void onResetGameFolder();
    void onBrowseIniFolder();
    void onResetIniFolder();
    void onBrowseUnsolvedLogsDestination();
    void onResetUnsolvedLogsDestination();
    void onAddFormIdDb();
    void onRemoveFormIdDb();
    void onCheckForUpdates();
    void onAppUpdateCheckFinished(const AppUpdateDisplayResult& result);
    void onCheckForYamlUpdates();
    void onApplyYamlUpdates();
    void onRollbackYamlUpdate();

    /// Marshal worker-thread results back to the UI. These are invoked
    /// via queued connections, so all Qt widget mutations here run on the
    /// UI thread.
    void onYamlCheckFinished(YamlCheckResult result);
    void onYamlApplyFinished(YamlApplyResult result);
    void onYamlRollbackFinished(YamlRollbackResult result);

private:
    QString m_installationRoot;
    SignalHub* m_signalHub;
    classic::gui::GuiUserSettingsSnapshot m_settingsSnapshot;

    // General tab
    QComboBox* m_comboGameVersion = nullptr;
    QComboBox* m_comboUpdateSource = nullptr;

    // Scanning tab
    QCheckBox* m_chkFcxMode = nullptr;
    QCheckBox* m_chkSimplifyLogs = nullptr;
    QCheckBox* m_chkShowStatistics = nullptr;
    QCheckBox* m_chkShowFormIdValues = nullptr;
    QCheckBox* m_chkMoveUnsolvedLogs = nullptr;
    QLineEdit* m_editUnsolvedLogsDestination = nullptr;
    QCheckBox* m_chkAutoSwitchAfterScan = nullptr;
    QSpinBox* m_spinMaxConcurrentScans = nullptr;

    // Paths tab
    QLineEdit* m_editGameFolder = nullptr;
    QLineEdit* m_editIniFolder = nullptr;
    QListWidget* m_listFormIdDbs = nullptr;

    // Updates tab (app update notifications)
    QCheckBox* m_chkUpdateCheck = nullptr;
    QLabel* m_lblUpdateStatus = nullptr;
    QPushButton* m_btnCheckNow = nullptr;
    bool m_appUpdateBusy = false;
    QThread* m_appUpdateThread = nullptr;
    UpdateWorker* m_appUpdateWorker = nullptr;

    // Updates tab (YAML data updates — yaml-update-delivery Section 12)
    QPushButton* m_btnCheckYamlUpdates = nullptr;
    QPushButton* m_btnApplyYamlUpdates = nullptr;
    QPushButton* m_btnRollbackYamlUpdates = nullptr;
    QLabel* m_lblYamlUpdateStatus = nullptr;

    // Review-bound approval + confirmation copy captured from the most recent
    // `onCheckForYamlUpdates` call. Populated iff `result.canApply` is true
    // and cleared otherwise.
    YamlDataUpdateApproval m_pendingApproval;
    YamlOperationConfirmation m_pendingApplyConfirmation;
    bool m_yamlUpdateBusy = false;

    // Dedicated worker thread for the YAML update check/apply/rollback
    // calls. Owned by the dialog; created lazily via
    // `ensureYamlUpdateWorker()`; torn down in the destructor. The worker
    // lives on `m_yamlUpdateThread` and communicates with the dialog via
    // queued signals so every UI mutation still happens on the UI thread.
    QThread* m_yamlUpdateThread = nullptr;
    YamlUpdateWorker* m_yamlUpdateWorker = nullptr;
};
