#pragma once

#include "core/guiusersettings.h"
#include "widgets/adaptiveprogressbar.h"
#include "workers/gamefilesworker.h"
#include "workers/scanrunpresentation.h"
#include <cstdint>
#include <memory>
#include <QDialog>
#include <QElapsedTimer>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QMainWindow>
#include <QPushButton>
#include <QStatusBar>
#include <QStringList>
#include <QTabWidget>
#include <QVector>

class QDragEnterEvent;
class QDragMoveEvent;
class QDropEvent;

class SignalHub;
class ScanController;
class GameFilesController;
class BackupController;
class ResultsController;
class ThreadManager;
class ReportListWidget;
class MarkdownViewer;
class ReportMetadataWidget;
class PapyrusDialog;

class MainWindow : public QMainWindow {
    Q_OBJECT

public:
    /// Optional `dataRootOverride` and `runStartup = false` allow deterministic UI testing against
    /// an isolated installation root without triggering interactive startup workflows.
    explicit MainWindow(QWidget* parent = nullptr, const QString& dataRootOverride = QString(),
                        bool runStartup = true);
    ~MainWindow() override;

    void setVersion(const QString& version);
    void setStatusMessage(const QString& message);
    /// Overrides the Papyrus Monitor worker poll cadence (used by GUI tests for fast polling).
    void setPapyrusPollIntervalMs(int intervalMs);
    /// Builds the Game Setup Report completion dialog from core-owned Display Content
    /// without running a modal event loop (used by `onGameFilesScanFinished` and Qt tests).
    static std::unique_ptr<QDialog> createGameSetupReportDialog(const GameSetupScanDisplayResult& result,
                                                                QWidget* parent = nullptr);

private:
    void setupUi();
    void setupMainOptionsTab();
    void setupFileBackupTab();
    void setupArticlesTab();
    void setupResultsTab();
    void loadStylesheet();
    void initializeControllers();
    void connectSignals();
    void runStartupWorkflows();

    /// Runs single-pass interactive User Settings startup once (Silent Startup Migration,
    /// Silent Startup Bootstrap, warning forwarding, UI sync, degraded-state notice, and
    /// initial tab geometry restoration).
    void loadInitialSettings();

    /// Performs a strictly read-only User Settings reload after startup without running
    /// migration/bootstrap or resetting active window geometry.
    void reloadSettings();

    /// Applies the cached `m_guiSettings` snapshot to downstream widgets and controllers.
    void applyLoadedSettings();

    enum class RememberedPath { Staging, CustomScan };

    /// Commits only the path selected by the current user action against the displayed revision.
    void saveRememberedPath(RememberedPath path);
    void initResultsReportDir();

    /// Runs typed Game Setup Intake and commits only paths explicitly accepted by the user.
    /// Declined proposals and cancelled manual entry leave User Settings unchanged.
    void checkFirstRunPaths();
    /// Returns the Installation Root from config's shared locator, or an empty string when no
    /// candidate folder holds CLASSIC Data. Holds no candidate list of its own.
    QString findDataRoot() const;

    /// Persists one accepted frontend geometry transition through the revision-aware typed update.
    void saveTabGeometry(int tabIndex);
    /// Restores one tab's geometry from the cached typed snapshot, falling back to its minimum size.
    void restoreTabGeometry(int tabIndex);
    bool validateCustomScanFolder(const QString& path);
    QString readCrashLogsDir() const;
    void checkForUpdates(bool explicitCheck);
    void updateTargetedInputUi();
    void installTargetedDropForwarding();
    bool handleTargetedDragEnter(QDragEnterEvent* event);
    bool handleTargetedDragMove(QDragMoveEvent* event);
    bool handleTargetedDrop(QDropEvent* event);
    void acknowledgeTargetedDrop(int addedCount, int duplicateCount, int nonLocalCount, bool unsupportedPayload,
                                 bool wrongTab);
    void startPapyrusWorker(const QString& logPath);
    void stopPapyrusMonitoring(const QString& statusMessage = QStringLiteral("Papyrus monitoring stopped"));
    void syncPapyrusMonitorWithSettings();
    void setBackupControlsEnabled(bool enabled);
    bool hasActiveScan() const;
    void restoreProgressBarIfIdle();

protected:
    bool eventFilter(QObject* watched, QEvent* event) override;
    void dragEnterEvent(QDragEnterEvent* event) override;
    void dragMoveEvent(QDragMoveEvent* event) override;
    void dropEvent(QDropEvent* event) override;

private slots:
    void onClearTargetedInputs();
    void onBrowseStaging();
    void onBrowseCustom();
    void onCustomFolderEdited();
    void onScanCrashLogs();

    /// Runs background Game Setup Intake and writes the canonical Game Setup Report via Rust.
    void onScanGameFiles();
    void onExit();
    void onCrashScanProgress(float percent, const QString& status, int completed, int total);
    void onScanProgress(float percent, const QString& status);
    void onScanCompleted(int total, int success, int errors, const QString& headline);
    /// Restores idle scan controls for the expected no-logs lifecycle state.
    void onScanNoLogsFound(const QString& headline);
    /// Restores idle scan controls and presents a Rust-owned cancellation terminal summary.
    void onScanCancelled(const QString& headline);
    void onScanError(const QString& headline, const QString& richText);
    void onScanWarning(const QString& message);
    void onCrashScanDiscovered(int totalLogs);
    void onCrashLogScanned(int index, bool success, const QString& logPath);
    void onScanReportDirectoriesResolved(const QStringList& reportDirs);
    /// Retains the worker-owned run snapshot after the worker thread terminates.
    void onScanInstalledYamlDataResolved(const classic::gui::ScanRunInstalledYamlDataPresentation& installedYamlData);
    void onShowSettings();
    void onGameFilesScanFinished(const GameSetupScanDisplayResult& result);
    void onGameFilesScanError(const QString& message);
    void onBackupStarted(const QString& statusMessage);
    void onBackupCompleted(const QString& message);
    void onBackupError(const QString& error);
    void onOpenBackupsFolder();
    void onCheckUpdates();
    void onTogglePapyrusMonitor();
    void onTabChanged(int index);

private:
    // Tabs
    QTabWidget* m_tabWidget = nullptr;

    // Main Options tab widgets
    QLineEdit* m_editStagingFolder = nullptr;
    QLineEdit* m_editCustomFolder = nullptr;
    QPushButton* m_btnScanCrashLogs = nullptr;
    QPushButton* m_btnScanGameFiles = nullptr;
    QPushButton* m_btnAbout = nullptr;
    QPushButton* m_btnHelp = nullptr;
    QPushButton* m_btnSettings = nullptr;
    QPushButton* m_btnOpenCrashLogs = nullptr;
    QPushButton* m_btnCheckUpdates = nullptr;
    QPushButton* m_btnPapyrusMonitor = nullptr;
    QPushButton* m_btnExit = nullptr;
    AdaptiveProgressBar* m_progressBar = nullptr;

    // File Backup tab action buttons (12 BACKUP/RESTORE/REMOVE + OPEN CLASSIC BACKUPS)
    QVector<QPushButton*> m_backupActionButtons;

    // Controllers
    ScanController* m_scanController = nullptr;
    GameFilesController* m_gameFilesController = nullptr;
    BackupController* m_backupController = nullptr;
    ResultsController* m_resultsController = nullptr;
    SignalHub* m_signalHub = nullptr;
    ThreadManager* m_threadManager = nullptr;

    // Results tab widgets
    ReportListWidget* m_reportList = nullptr;
    MarkdownViewer* m_markdownViewer = nullptr;
    ReportMetadataWidget* m_reportMetadata = nullptr;

    // Targeted scan input state (ephemeral, not persisted)
    QStringList m_targetedInputPaths;
    QStringList m_lastScanReportDirs;
    QWidget* m_targetedInputContainer = nullptr;
    QListWidget* m_targetedInputList = nullptr;
    QLabel* m_targetedInputLabel = nullptr;
    QPushButton* m_btnClearTargeted = nullptr;

    // Papyrus monitoring state
    PapyrusDialog* m_papyrusDialog = nullptr;
    QString m_activePapyrusLogPath;
    uint64_t m_papyrusSessionId = 0;
    bool m_papyrusWasMonitoring = false;
    int m_papyrusPollIntervalMs = 1000;

    // Data root paths
    QString m_dataRootOverride;
    QString m_dataRoot;
    QString m_dataDir;
    classic::gui::GuiUserSettingsSnapshot m_guiSettings;
    bool m_updateCheckOnStartup{};
    bool m_autoSwitchToResultsAfterScan{};
    QElapsedTimer m_crashScanTimer;
    int m_crashScanTotalLogs = 0;
    int m_crashScanLogsCompleted = 0;
    bool m_crashScanInProgress = false;
    bool m_gameFilesScanInProgress = false;
    bool m_backupInProgress = false;

    // Per-tab window geometry
    int m_lastTabIndex = -1;
    bool m_geometryInitialized = false;

    static constexpr int TAB_COUNT = 4;
    static constexpr struct {
        int minWidth;
        int minHeight;
    } kTabMinSizes[TAB_COUNT] = {
        {640, 500}, // Main Options
        {750, 580}, // File Backup
        {550, 350}, // Articles
        {750, 450}, // Results
    };
    static constexpr classic::gui::GuiWindow kGuiWindows[TAB_COUNT] = {
        classic::gui::GuiWindow::Main,
        classic::gui::GuiWindow::Backups,
        classic::gui::GuiWindow::Articles,
        classic::gui::GuiWindow::Results,
    };
};
