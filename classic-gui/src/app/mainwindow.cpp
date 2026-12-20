#include "mainwindow.h"

#include <cstdint>
#include <limits>
#include <QApplication>
#include <QCoreApplication>
#include <QDebug>
#include <QDir>
#include <QDragEnterEvent>
#include <QDragMoveEvent>
#include <QDropEvent>
#include <QEvent>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QGridLayout>
#include <QHBoxLayout>
#include <QLayout>
#include <QMessageBox>
#include <QMimeData>
#include <QSet>
#include <QSignalBlocker>
#include <QSizePolicy>
#include <QSpacerItem>
#include <QSplitter>
#include <QTextDocumentFragment>
#include <QTextStream>
#include <QThread>
#include <QTimer>
#include <QVBoxLayout>
#include <string>
#include <utility>
#include <vector>

#include "app/aboutdialog.h"
#include "app/papyrusdialog.h"
#include "app/pathdialog.h"
#include "app/settingsdialog.h"
#include "controllers/backupcontroller.h"
#include "controllers/gamefilescontroller.h"
#include "controllers/resultscontroller.h"
#include "controllers/scancontroller.h"
#include "core/gamepathutils.h"
#include "core/guiusersettings.h"
#include "core/rust_qt_bridge.h"
#include "core/signalhub.h"
#include "core/threadmanager.h"
#include "widgets/markdownviewer.h"
#include "widgets/reportlistwidget.h"
#include "widgets/reportmetadatawidget.h"
#include "app/localignorerecoveryprompt.h"
#include "workers/papyrusworker.h"
#include "workers/updateworker.h"

#include "classic_cxx_bridge/config.h"
#include "classic_cxx_bridge/message.h"
#include "classic_cxx_bridge/path.h"
#include "classic_cxx_bridge/scangame.h"
#include "rust/cxx.h"

#include <QDateTime>
#include <QDesktopServices>
#include <QDialog>
#include <QElapsedTimer>
#include <QGroupBox>
#include <QPlainTextEdit>
#include <QTabBar>
#include <QUrl>
#include <QUrl>

namespace {
QString format_elapsed_seconds(const QElapsedTimer& timer)
{
    const qint64 elapsedMs = timer.isValid() ? timer.elapsed() : 0;
    return QString::number(static_cast<double>(elapsedMs) / 1000.0, 'f', 1);
}

/// Reduces a rendered Crash Log Scan Run to the one plain line the progress row can hold.
///
/// Terminal scan-run signals carry rich text, because they all end in a `QMessageBox` that can
/// colour a severity and open a path. The progress row cannot: `setStatusMessage` writes a
/// `QProgressBar` format string, which is plain and single-line. Every render entry point in the
/// presentation crate opens on the line that states the outcome, so the leading line is the right
/// one to keep.
QString scanRunStatusLine(const QString& richText)
{
    const QString plain = QTextDocumentFragment::fromHtml(richText).toPlainText();
    return plain.section(QLatin1Char('\n'), 0, 0);
}

/// Shows one rendered Crash Log Scan Run block with its paths selectable and openable.
///
/// The interaction flags are the load-bearing part. `QMessageBox` already renders rich text and
/// already opens external links from its own label, but the flags it starts with come from the
/// style and on several styles allow neither selection nor link activation — so without this the
/// `file:` anchors a run's paths render as would be inert text. Typing a path as a path is only
/// worth anything if a user can reach the Autoscan Report the run just wrote.
void showScanRunMessage(QWidget* parent, QMessageBox::Icon icon, const QString& title, const QString& richText)
{
    QMessageBox box(parent);
    box.setIcon(icon);
    box.setWindowTitle(title);
    // Deliberately left on auto-detection rather than forced to rich text: rendered Display
    // Content opens on a `<span>` so Qt reads it as rich text with active `file:` anchors, while
    // plain fallback errors (such as a bare `rust::Error` string) keep newline formatting intact.
    box.setTextFormat(Qt::AutoText);
    box.setText(richText);
    box.setTextInteractionFlags(Qt::TextBrowserInteraction);
    box.exec();
}

void logUpdateCheckFailure(const QString& headline)
{
    const QString text = headline.isEmpty() ? QStringLiteral("Update check failed") : headline;
    classic::message::log_warning(text.toStdString());
}

QString formatAppUpdateBody(const AppUpdateDisplayResult& result)
{
    QStringList blocks;
    if (!result.headline.isEmpty()) {
        blocks.push_back(result.headline);
    }
    for (const QString& line : result.detailLines) {
        if (!line.isEmpty()) {
            blocks.push_back(line);
        }
    }
    return blocks.join(QStringLiteral("\n\n"));
}

/// Formats the structured diagnostics retained by the cohesive GUI User Settings snapshot.
QString formatUserSettingsDiagnostics(const classic::gui::GuiUserSettingsSnapshot& snapshot)
{
    QStringList lines;
    for (const auto& diagnostic : snapshot.diagnostics) {
        lines.append(QStringLiteral("[%1] %2").arg(diagnostic.code, diagnostic.message));
    }
    return lines.join(QLatin1Char('\n'));
}

/// Presents degraded User Settings state without attempting repair or persistence.
void presentDegradedUserSettings(QWidget* parent, const classic::gui::GuiUserSettingsSnapshot& snapshot)
{
    if (snapshot.commitEligibility != QStringLiteral("blocked_untrusted")) {
        return;
    }

    QString detail = formatUserSettingsDiagnostics(snapshot);
    if (!detail.isEmpty()) {
        detail.prepend(QStringLiteral("\n\n"));
    }
    QMessageBox::warning(parent, QStringLiteral("User Settings Need Attention"),
                         QStringLiteral("The %1 User Settings document could not be trusted. "
                                        "CLASSIC will use safety-adjusted values and will not write to it.%2")
                             .arg(snapshot.classification, detail));
}

/// Logs non-silent outcomes from single-pass interactive User Settings startup (ADR-0016).
///
/// The Rust core owns migration and bootstrap ordering, verified backups, and rollback, so
/// normal no-op/applied migration and no-op/bootstrapped startup stay silent. Any other
/// outcome is logged via `qWarning` only, because the status bar is reserved for scan progress
/// and startup must never block on migration or bootstrap failures.
void logInteractiveStartupOutcomes(const classic::gui::GuiUserSettingsInteractiveStartupResult& startup)
{
    if (startup.migrationStatus != QStringLiteral("not_required") &&
        startup.migrationStatus != QStringLiteral("applied")) {
        if (startup.migrationDiagnostics.empty()) {
            qWarning().noquote() << QStringLiteral("User Settings migration %1").arg(startup.migrationStatus);
        } else {
            for (const auto& diagnostic : startup.migrationDiagnostics) {
                qWarning().noquote() << QStringLiteral("User Settings migration %1 [%2]: %3")
                                            .arg(startup.migrationStatus, diagnostic.code, diagnostic.message);
            }
        }
    }

    if (startup.bootstrapStatus == QStringLiteral("conflict") ||
        startup.bootstrapStatus == QStringLiteral("failed")) {
        if (startup.bootstrapDiagnostics.empty()) {
            qWarning().noquote() << QStringLiteral("User Settings bootstrap %1").arg(startup.bootstrapStatus);
        } else {
            for (const auto& diagnostic : startup.bootstrapDiagnostics) {
                qWarning().noquote() << QStringLiteral("User Settings bootstrap %1 [%2]: %3")
                                            .arg(startup.bootstrapStatus, diagnostic.code, diagnostic.message);
            }
        }
    }
}
} // namespace

// ── Construction / Destruction ─────────────────────────────────────

MainWindow::MainWindow(QWidget* parent, const QString& dataRootOverride, bool runStartup)
    : QMainWindow(parent)
    , m_dataRootOverride(dataRootOverride)
{
    setAcceptDrops(true);
    setupUi();
    loadStylesheet();
    loadSettings();
    initializeControllers();
    connectSignals();
    if (runStartup) {
        runStartupWorkflows();
    }
}

MainWindow::~MainWindow()
{
    if (m_papyrusDialog || (m_threadManager && m_threadManager->isRunning(QStringLiteral("papyrus")))) {
        stopPapyrusMonitoring();
    }
    if (m_geometryInitialized && m_lastTabIndex >= 0) {
        saveTabGeometry(m_lastTabIndex);
    }
}

void MainWindow::initializeControllers()
{
    m_signalHub = &SignalHub::instance();
    m_threadManager = new ThreadManager(this);
    m_scanController = new ScanController(m_signalHub, m_threadManager, this);
    m_scanController->setLocalIgnoreRecoveryPrompt(
        [this](const classic::gui::ScanRunLocalIgnoreRecoveryPresentation& recovery) {
            return classic::gui::promptLocalIgnoreRecoveryChoice(this, recovery);
        });
    m_gameFilesController = new GameFilesController(m_signalHub, m_threadManager, this);
    m_backupController = new BackupController(QString(), m_signalHub, this);
    m_resultsController =
        new ResultsController(m_signalHub, m_tabWidget, m_reportList, m_markdownViewer, m_reportMetadata, this);
    m_resultsController->setAutoSwitchToResults(m_autoSwitchToResultsAfterScan);
}

void MainWindow::runStartupWorkflows()
{
    initResultsReportDir();
    checkFirstRunPaths();

    // Startup update check (silent unless update/error), matching PySide6 behavior.
    if (m_updateCheckOnStartup) {
        QTimer::singleShot(0, this, [this]() { checkForUpdates(false); });
    }
}

// ── Public interface ───────────────────────────────────────────────

void MainWindow::setVersion(const QString& version)
{
    setWindowTitle(QStringLiteral("CLASSIC ") + version);
}

void MainWindow::setStatusMessage(const QString& message)
{
    QString fmt = message;
    // QProgressBar format strings treat %p/%v/%m as placeholders.
    // Escape only those tokens so normal percent signs render once.
    fmt.replace(QStringLiteral("%p"), QStringLiteral("%%p"));
    fmt.replace(QStringLiteral("%v"), QStringLiteral("%%v"));
    fmt.replace(QStringLiteral("%m"), QStringLiteral("%%m"));
    m_progressBar->setFormat(fmt);
}

void MainWindow::setPapyrusPollIntervalMs(int intervalMs)
{
    m_papyrusPollIntervalMs = intervalMs > 0 ? intervalMs : PapyrusWorker::kDefaultPollIntervalMs;
}

// ── UI Setup ───────────────────────────────────────────────────────

void MainWindow::setupUi()
{
    // Main tab minimum/default geometry.
    resize(kTabMinSizes[0].minWidth, kTabMinSizes[0].minHeight);
    setMinimumSize(kTabMinSizes[0].minWidth, kTabMinSizes[0].minHeight);
    setWindowTitle(QStringLiteral("CLASSIC"));

    // Central tab widget
    m_tabWidget = new QTabWidget(this);
    auto* tabBar = m_tabWidget->tabBar();
    tabBar->setElideMode(Qt::ElideRight);
    tabBar->setExpanding(true);
    tabBar->setUsesScrollButtons(false);
    setCentralWidget(m_tabWidget);

    // Progress bar as unified status display (text renders on top of fill)
    m_progressBar = new AdaptiveProgressBar(this);
    m_progressBar->setTextVisible(true);
    m_progressBar->setRange(0, 100);
    m_progressBar->setValue(0);
    m_progressBar->setFormat(QStringLiteral("Ready"));
    statusBar()->addWidget(m_progressBar, 1);

    // Build each tab
    setupMainOptionsTab();
    setupFileBackupTab();
    setupArticlesTab();
    setupResultsTab();
}

void MainWindow::setupMainOptionsTab()
{
    auto* tabWidget = new QWidget();
    auto* mainLayout = new QVBoxLayout(tabWidget);
    mainLayout->setContentsMargins(16, 16, 16, 16);
    mainLayout->setSpacing(8);

    // ── Folder inputs section ──────────────────────────────────────
    // Row 1: Staging Mods Folder
    {
        auto* rowLayout = new QHBoxLayout();
        auto* label = new QLabel(QStringLiteral("Staging Mods Folder:"));
        label->setFixedWidth(150);
        m_editStagingFolder = new QLineEdit();
        m_editStagingFolder->setPlaceholderText(QStringLiteral("Path to staging mods folder..."));
        auto* btnBrowse = new QPushButton(QStringLiteral("Browse"));
        btnBrowse->setObjectName(QStringLiteral("btnBrowseStaging"));
        btnBrowse->setFixedWidth(80);
        rowLayout->addWidget(label);
        rowLayout->addWidget(m_editStagingFolder);
        rowLayout->addWidget(btnBrowse);
        mainLayout->addLayout(rowLayout);

        connect(btnBrowse, &QPushButton::clicked, this, &MainWindow::onBrowseStaging);
    }

    // Row 2: Custom Scan Folder
    {
        auto* rowLayout = new QHBoxLayout();
        auto* label = new QLabel(QStringLiteral("Custom Scan Folder:"));
        label->setFixedWidth(150);
        m_editCustomFolder = new QLineEdit();
        m_editCustomFolder->setPlaceholderText(QStringLiteral("Path to custom scan folder..."));
        auto* btnBrowse = new QPushButton(QStringLiteral("Browse"));
        btnBrowse->setObjectName(QStringLiteral("btnBrowseCustom"));
        btnBrowse->setFixedWidth(80);
        rowLayout->addWidget(label);
        rowLayout->addWidget(m_editCustomFolder);
        rowLayout->addWidget(btnBrowse);
        mainLayout->addLayout(rowLayout);

        connect(btnBrowse, &QPushButton::clicked, this, &MainWindow::onBrowseCustom);
    }

    // ── Targeted scan drop zone ───────────────────────────────────
    {
        m_targetedInputContainer = new QWidget();
        auto* containerLayout = new QVBoxLayout(m_targetedInputContainer);
        containerLayout->setContentsMargins(0, 4, 0, 0);
        containerLayout->setSpacing(4);

        auto* headerRow = new QHBoxLayout();
        m_targetedInputLabel = new QLabel(QStringLiteral("Targeted Scan: drop files or folders here"));
        m_targetedInputLabel->setStyleSheet(QStringLiteral("color: #888; font-style: italic;"));
        headerRow->addWidget(m_targetedInputLabel);
        headerRow->addStretch();

        m_btnClearTargeted = new QPushButton(QStringLiteral("Clear"));
        m_btnClearTargeted->setObjectName(QStringLiteral("btnClearTargeted"));
        m_btnClearTargeted->setMinimumWidth(qMax(80, m_btnClearTargeted->sizeHint().width()));
        m_btnClearTargeted->setSizePolicy(QSizePolicy::Minimum, QSizePolicy::Fixed);
        m_btnClearTargeted->setVisible(false);
        headerRow->addWidget(m_btnClearTargeted);
        containerLayout->addLayout(headerRow);

        m_targetedInputList = new QListWidget();
        m_targetedInputList->setFixedHeight(90);
        m_targetedInputList->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Fixed);
        m_targetedInputList->setVisible(false);
        containerLayout->addWidget(m_targetedInputList);

        mainLayout->addWidget(m_targetedInputContainer);

        connect(m_btnClearTargeted, &QPushButton::clicked, this, &MainWindow::onClearTargetedInputs);
        installTargetedDropForwarding();
    }

    // Spacer before primary buttons
    mainLayout->addSpacerItem(new QSpacerItem(20, 20, QSizePolicy::Minimum, QSizePolicy::Expanding));

    // ── Primary action buttons ─────────────────────────────────────
    {
        auto* btnLayout = new QHBoxLayout();
        btnLayout->setSpacing(12);

        m_btnScanCrashLogs = new QPushButton(QStringLiteral("SCAN CRASH LOGS"));
        m_btnScanCrashLogs->setObjectName(QStringLiteral("btnScanCrashLogs"));
        m_btnScanCrashLogs->setFixedHeight(48);

        m_btnScanGameFiles = new QPushButton(QStringLiteral("SCAN GAME FILES"));
        m_btnScanGameFiles->setObjectName(QStringLiteral("btnScanGameFiles"));
        m_btnScanGameFiles->setFixedHeight(48);

        btnLayout->addWidget(m_btnScanCrashLogs);
        btnLayout->addWidget(m_btnScanGameFiles);
        mainLayout->addLayout(btnLayout);
    }

    // Spacer after primary buttons
    mainLayout->addSpacerItem(new QSpacerItem(20, 20, QSizePolicy::Minimum, QSizePolicy::Expanding));

    // ── Bottom row 1: utility buttons ──────────────────────────────
    {
        auto* rowLayout = new QHBoxLayout();
        rowLayout->setSpacing(8);

        m_btnAbout = new QPushButton(QStringLiteral("ABOUT"));
        m_btnHelp = new QPushButton(QStringLiteral("HELP"));
        m_btnSettings = new QPushButton(QStringLiteral("SETTINGS"));
        m_btnOpenCrashLogs = new QPushButton(QStringLiteral("OPEN CRASH LOGS"));
        m_btnCheckUpdates = new QPushButton(QStringLiteral("CHECK UPDATES"));

        rowLayout->addWidget(m_btnAbout);
        rowLayout->addWidget(m_btnHelp);
        rowLayout->addWidget(m_btnSettings);
        rowLayout->addWidget(m_btnOpenCrashLogs);
        rowLayout->addWidget(m_btnCheckUpdates);

        mainLayout->addLayout(rowLayout);
    }

    // ── Bottom row 2: monitoring + exit ────────────────────────────
    {
        auto* rowLayout = new QHBoxLayout();
        rowLayout->setSpacing(8);

        m_btnPapyrusMonitor = new QPushButton(QStringLiteral("START PAPYRUS MONITORING"));
        m_btnPapyrusMonitor->setCheckable(true);
        m_btnPapyrusMonitor->setObjectName(QStringLiteral("btnPapyrusMonitor"));

        m_btnExit = new QPushButton(QStringLiteral("EXIT"));

        rowLayout->addWidget(m_btnPapyrusMonitor);
        rowLayout->addStretch();
        rowLayout->addWidget(m_btnExit);

        mainLayout->addLayout(rowLayout);
    }

    m_tabWidget->addTab(tabWidget, QStringLiteral("MAIN OPTIONS"));
}

void MainWindow::setupFileBackupTab()
{
    auto* tabWidget = new QWidget();
    auto* mainLayout = new QVBoxLayout(tabWidget);
    mainLayout->setContentsMargins(16, 16, 16, 16);
    mainLayout->setSpacing(12);

    // ── Header instruction labels ─────────────────────────────────
    {
        auto* headerLabel = new QLabel(QStringLiteral("BACKUP / RESTORE / REMOVE"));
        headerLabel->setProperty("class", QStringLiteral("sectionHeader"));
        headerLabel->setAlignment(Qt::AlignCenter);
        mainLayout->addWidget(headerLabel);

        auto* instructionLabel =
            new QLabel(QStringLiteral("Create backups of game files before modifying them. "
                                      "Restore to revert changes, or remove backups when no longer needed."));
        instructionLabel->setAlignment(Qt::AlignCenter);
        instructionLabel->setWordWrap(true);
        mainLayout->addWidget(instructionLabel);
    }

    // ── Helper lambda: create a backup section group box ──────────
    // Each section has 3 buttons: BACKUP, RESTORE, REMOVE
    auto createBackupSection = [this](const QString& title, const QString& backupType) -> QGroupBox* {
        auto* group = new QGroupBox(title);
        auto* layout = new QHBoxLayout(group);
        layout->setSpacing(8);

        auto* btnBackup = new QPushButton(QStringLiteral("BACKUP"));
        auto* btnRestore = new QPushButton(QStringLiteral("RESTORE"));
        auto* btnRemove = new QPushButton(QStringLiteral("REMOVE"));

        // Fixed button widths for consistent layout
        btnBackup->setFixedHeight(32);
        btnRestore->setFixedHeight(32);
        btnRemove->setFixedHeight(32);

        layout->addWidget(btnBackup);
        layout->addWidget(btnRestore);
        layout->addWidget(btnRemove);

        // Connect buttons to BackupController with the backup type
        connect(btnBackup, &QPushButton::clicked, this,
                [this, backupType]() { m_backupController->backup(backupType); });
        connect(btnRestore, &QPushButton::clicked, this,
                [this, backupType]() { m_backupController->restore(backupType); });
        connect(btnRemove, &QPushButton::clicked, this,
                [this, backupType]() { m_backupController->remove(backupType); });

        return group;
    };

    // ── 4 Backup sections ─────────────────────────────────────────
    mainLayout->addWidget(createBackupSection(QStringLiteral("Script Extender (XSE)"), QStringLiteral("xse")));
    mainLayout->addWidget(createBackupSection(QStringLiteral("ReShade"), QStringLiteral("reshade")));
    mainLayout->addWidget(createBackupSection(QStringLiteral("Vulkan"), QStringLiteral("vulkan")));
    mainLayout->addWidget(createBackupSection(QStringLiteral("ENB"), QStringLiteral("enb")));

    // ── Spacer ────────────────────────────────────────────────────
    mainLayout->addStretch();

    // ── Open Backups Folder button ────────────────────────────────
    {
        auto* btnOpenBackups = new QPushButton(QStringLiteral("OPEN CLASSIC BACKUPS"));
        btnOpenBackups->setFixedHeight(36);
        mainLayout->addWidget(btnOpenBackups);

        connect(btnOpenBackups, &QPushButton::clicked, this, &MainWindow::onOpenBackupsFolder);
    }

    m_tabWidget->addTab(tabWidget, QStringLiteral("FILE BACKUP"));
}

void MainWindow::setupArticlesTab()
{
    auto* tabWidget = new QWidget();
    auto* mainLayout = new QVBoxLayout(tabWidget);
    mainLayout->setContentsMargins(16, 16, 16, 16);
    mainLayout->setSpacing(12);

    // Header
    auto* headerLabel = new QLabel(QStringLiteral("USEFUL RESOURCES & LINKS"));
    headerLabel->setProperty("class", QStringLiteral("sectionHeader"));
    headerLabel->setAlignment(Qt::AlignCenter);
    mainLayout->addWidget(headerLabel);

    // 3x3 grid of URL buttons
    auto* grid = new QGridLayout();
    grid->setSpacing(8);

    // Article data: {text, url} in row-major order
    struct ArticleLink {
        const char* text;
        const char* url;
    };
    static constexpr ArticleLink links[] = {
        {"BUFFOUT 4 INSTALLATION", "https://www.nexusmods.com/fallout4/articles/3115"},
        {"FALLOUT 4 SETUP TIPS", "https://www.nexusmods.com/fallout4/articles/4141"},
        {"IMPORTANT PATCHES LIST", "https://www.nexusmods.com/fallout4/articles/3769"},
        {"BUFFOUT 4 NEXUS", "https://www.nexusmods.com/fallout4/mods/47359"},
        {"CLASSIC NEXUS", "https://www.nexusmods.com/fallout4/mods/56255"},
        {"CLASSIC GITHUB", "https://github.com/evildarkarchon/CLASSIC-Fallout4"},
        {"DDS TEXTURE SCANNER", "https://www.nexusmods.com/fallout4/mods/71588"},
        {"BETHINI PIE", "https://www.nexusmods.com/site/mods/631"},
        {"WRYE BASH", "https://www.nexusmods.com/fallout4/mods/20032"},
    };

    for (int i = 0; i < 9; ++i) {
        auto* btn = new QPushButton(QString::fromUtf8(links[i].text));
        btn->setFixedHeight(36);
        btn->setCursor(Qt::PointingHandCursor);

        // Capture URL by value for the lambda
        QString url = QString::fromUtf8(links[i].url);
        connect(btn, &QPushButton::clicked, this, [url]() { QDesktopServices::openUrl(QUrl(url)); });

        grid->addWidget(btn, i / 3, i % 3);
    }

    mainLayout->addLayout(grid);
    mainLayout->addStretch();

    m_tabWidget->addTab(tabWidget, QStringLiteral("ARTICLES"));
}

void MainWindow::setupResultsTab()
{
    auto* tabWidget = new QWidget();
    auto* layout = new QVBoxLayout(tabWidget);
    layout->setContentsMargins(8, 8, 8, 8);
    layout->setSpacing(0);

    // Horizontal splitter: report list (left) | viewer (right)
    auto* splitter = new QSplitter(Qt::Horizontal);

    // Left panel: report list
    m_reportList = new ReportListWidget();
    splitter->addWidget(m_reportList);

    // Right panel: metadata bar + markdown viewer
    auto* rightPanel = new QWidget();
    auto* rightLayout = new QVBoxLayout(rightPanel);
    rightLayout->setContentsMargins(0, 0, 0, 0);
    rightLayout->setSpacing(4);

    m_reportMetadata = new ReportMetadataWidget();
    rightLayout->addWidget(m_reportMetadata);

    m_markdownViewer = new MarkdownViewer();
    rightLayout->addWidget(m_markdownViewer, 1);

    splitter->addWidget(rightPanel);

    // Initial 30%/70% split ratio
    splitter->setStretchFactor(0, 3);
    splitter->setStretchFactor(1, 7);

    layout->addWidget(splitter);

    m_tabWidget->addTab(tabWidget, QStringLiteral("RESULTS"));
}

// ── Stylesheet ─────────────────────────────────────────────────────

void MainWindow::loadStylesheet()
{
    // Try loading from the application directory first (deployed)
    QString appDir = QCoreApplication::applicationDirPath();
    QString stylePath = appDir + QStringLiteral("/styles/dark_theme.qss");

    QFile styleFile(stylePath);
    if (!styleFile.exists()) {
        // Fallback: source tree path relative to exe (dev builds)
        stylePath = appDir + QStringLiteral("/../src/styles/dark_theme.qss");
        styleFile.setFileName(stylePath);
    }

    if (styleFile.open(QFile::ReadOnly | QFile::Text)) {
        QTextStream stream(&styleFile);
        QString stylesheet = stream.readAll();
        styleFile.close();
        qApp->setStyleSheet(stylesheet);
    }
}

// ── Signal connections ─────────────────────────────────────────────

void MainWindow::connectSignals()
{
    // Scan buttons
    connect(m_btnScanCrashLogs, &QPushButton::clicked, this, &MainWindow::onScanCrashLogs);
    connect(m_btnScanGameFiles, &QPushButton::clicked, this, &MainWindow::onScanGameFiles);

    // Exit button
    connect(m_btnExit, &QPushButton::clicked, this, &MainWindow::onExit);

    // Per-tab window geometry
    connect(m_tabWidget, &QTabWidget::currentChanged, this, &MainWindow::onTabChanged);

    // Custom scan folder validation on manual edit
    connect(m_editCustomFolder, &QLineEdit::editingFinished, this, &MainWindow::onCustomFolderEdited);

    // ScanController → MainWindow
    connect(m_scanController, &ScanController::scanProgress, this, &MainWindow::onCrashScanProgress);
    connect(m_scanController, &ScanController::scanDiscovered, this, &MainWindow::onCrashScanDiscovered);
    connect(m_scanController, &ScanController::scanLogScanned, this, &MainWindow::onCrashLogScanned);
    connect(m_scanController, &ScanController::scanFinished, this, &MainWindow::onScanCompleted);
    connect(m_scanController, &ScanController::scanNoLogsFound, this, &MainWindow::onScanNoLogsFound);
    connect(m_scanController, &ScanController::scanCancelled, this, &MainWindow::onScanCancelled);
    connect(m_scanController, &ScanController::scanError, this, &MainWindow::onScanError);
    connect(m_scanController, &ScanController::scanWarning, this, &MainWindow::onScanWarning);
    connect(m_scanController, &ScanController::scanReportDirectoriesResolved, this,
            &MainWindow::onScanReportDirectoriesResolved);
    connect(m_scanController, &ScanController::scanInstalledYamlDataResolved, this,
            &MainWindow::onScanInstalledYamlDataResolved);

    // Settings button
    connect(m_btnSettings, &QPushButton::clicked, this, &MainWindow::onShowSettings);

    // Re-read settings when they change (e.g. from SettingsDialog)
    connect(m_signalHub, &SignalHub::settingsChanged, this, &MainWindow::loadSettings);

    // GameFilesController → MainWindow
    connect(m_gameFilesController, &GameFilesController::scanProgress, this, &MainWindow::onScanProgress);
    connect(m_gameFilesController, &GameFilesController::scanFinished, this, &MainWindow::onGameFilesScanFinished);
    connect(m_gameFilesController, &GameFilesController::scanError, this, &MainWindow::onGameFilesScanError);

    // BackupController → MainWindow
    connect(m_backupController, &BackupController::operationCompleted, this, &MainWindow::onBackupCompleted);
    connect(m_backupController, &BackupController::operationError, this, &MainWindow::onBackupError);

    // About button -- show the About dialog
    connect(m_btnAbout, &QPushButton::clicked, this, [this]() {
        AboutDialog dlg(this);
        dlg.exec();
    });

    // Help button -- show in-app help from Installed YAML Data
    connect(m_btnHelp, &QPushButton::clicked, this, [this]() {
        if (m_dataRoot.isEmpty()) {
            QMessageBox::warning(this, QStringLiteral("Error"), QStringLiteral("CLASSIC Data directory not found."));
            return;
        }

        try {
            const auto helpText = classic::config::load_help_popup_main(classic::toRustString(m_dataRoot));
            if (!helpText.empty()) {
                QMessageBox::information(this, QStringLiteral("NEED HELP?"), classic::toQString(helpText));
            } else {
                QMessageBox::warning(this, QStringLiteral("Help"), QStringLiteral("Help content not available."));
            }
        } catch (const rust::Error& error) {
            const QString detail = QString::fromUtf8(error.what()).trimmed();
            QMessageBox::warning(this, QStringLiteral("Help"),
                                 detail.isEmpty() ? QStringLiteral("Failed to load help content.")
                                                  : QStringLiteral("Failed to load help content.\n\n%1").arg(detail));
        } catch (...) {
            QMessageBox::warning(this, QStringLiteral("Help"), QStringLiteral("Failed to load help content."));
        }
    });

    // Open Crash Logs -- open the crash logs directory in file explorer
    connect(m_btnOpenCrashLogs, &QPushButton::clicked, this, [this]() {
        QString crashDir = readCrashLogsDir();
        if (crashDir.isEmpty()) {
            QMessageBox::warning(this, QStringLiteral("Error"),
                                 QStringLiteral("Crash logs directory is not configured. "
                                                "Please set it in Settings."));
            return;
        }

        QDesktopServices::openUrl(QUrl::fromLocalFile(crashDir));
    });

    // Check Updates -- run update check in a background thread
    connect(m_btnCheckUpdates, &QPushButton::clicked, this, &MainWindow::onCheckUpdates);

    // Papyrus Monitor -- toggle monitoring on/off
    connect(m_btnPapyrusMonitor, &QPushButton::clicked, this, &MainWindow::onTogglePapyrusMonitor);
}

// ── Settings persistence ───────────────────────────────────────────

void MainWindow::loadSettings()
{
    m_guiSettings = classic::gui::GuiUserSettings::publishedDefaults();
    m_updateCheckOnStartup = m_guiSettings.update.updateCheck;
    m_autoSwitchToResultsAfterScan = m_guiSettings.frontend.autoSwitchAfterScan;

    m_dataRoot = m_dataRootOverride.isEmpty() ? findDataRoot() : m_dataRootOverride;
    if (m_dataRoot.isEmpty()) {
        m_dataDir = QString();
        syncPapyrusMonitorWithSettings();
        return;
    }
    m_dataDir = m_dataRoot + QStringLiteral("/CLASSIC Data");

    try {
        auto startup = classic::gui::GuiUserSettings::prepareInteractiveStartup(m_dataRoot);
        logInteractiveStartupOutcomes(startup);
        m_guiSettings = std::move(startup.snapshot);
        m_updateCheckOnStartup = m_guiSettings.update.updateCheck;
        m_autoSwitchToResultsAfterScan = m_guiSettings.frontend.autoSwitchAfterScan;
        m_editStagingFolder->setText(m_guiSettings.gameSetup.modsRoot.value_or(QString{}));
        m_editCustomFolder->setText(m_guiSettings.scan.customScanInput.value_or(QString{}));
        if (m_guiSettings.gameSetup.gameRoot.has_value() && m_backupController) {
            m_backupController->setGameRoot(*m_guiSettings.gameSetup.gameRoot);
        }
        if (m_resultsController) {
            m_resultsController->setAutoSwitchToResults(m_autoSwitchToResultsAfterScan);
        }
        presentDegradedUserSettings(this, m_guiSettings);
    } catch (const std::exception& e) {
        setStatusMessage(QStringLiteral("Settings load failed: ") + QString::fromUtf8(e.what()));
    } catch (...) {
        setStatusMessage(QStringLiteral("Settings load failed: unknown error"));
    }

    // Geometry is restored from the same typed snapshot so startup renders one cohesive revision.
    int initialTab = m_tabWidget ? m_tabWidget->currentIndex() : 0;
    restoreTabGeometry(initialTab);
    m_lastTabIndex = initialTab;
    m_geometryInitialized = true;

    // Keep results directory watching in sync when settings are reloaded
    // (e.g. after Settings dialog changes).
    if (m_resultsController) {
        initResultsReportDir();
    }

    syncPapyrusMonitorWithSettings();
}

void MainWindow::saveRememberedPath(RememberedPath path)
{
    if (m_dataRoot.isEmpty()) {
        return;
    }

    try {
        classic::gui::GuiUserSettingsChanges changes;
        if (path == RememberedPath::Staging) {
            changes.modsRoot.selected = true;
            changes.modsRoot.value =
                m_editStagingFolder->text().trimmed().isEmpty()
                    ? std::nullopt
                    : std::optional<QString>{QDir::cleanPath(m_editStagingFolder->text().trimmed())};
        } else {
            changes.customScanInput.selected = true;
            changes.customScanInput.value =
                m_editCustomFolder->text().trimmed().isEmpty()
                    ? std::nullopt
                    : std::optional<QString>{QDir::cleanPath(m_editCustomFolder->text().trimmed())};
        }

        const auto result = classic::gui::GuiUserSettings::commit(m_dataRoot, m_guiSettings.revision, changes);
        if (result.status == QStringLiteral("conflict")) {
            QMessageBox::warning(this, QStringLiteral("User Settings Changed"),
                                 QStringLiteral("User Settings changed before the selected paths could be saved. "
                                                "Reload Settings and try again.\n\nExpected: %1\nFound: %2")
                                     .arg(result.expectedRevision, result.actualRevision));
            return;
        } else if (result.status != QStringLiteral("committed")) {
            QStringList diagnostics;
            for (const auto& diagnostic : result.diagnostics) {
                diagnostics.append(QStringLiteral("[%1] %2").arg(diagnostic.code, diagnostic.message));
            }
            setStatusMessage(QStringLiteral("Settings save rejected: ") + diagnostics.join(QLatin1Char(' ')));
            return;
        }
        // Only refresh the launch cache after Rust confirms the complete path update committed.
        m_guiSettings = classic::gui::GuiUserSettings::open(m_dataRoot);
    } catch (const std::exception& e) {
        setStatusMessage(QStringLiteral("Settings save failed: ") + QString::fromUtf8(e.what()));
        return;
    } catch (...) {
        setStatusMessage(QStringLiteral("Settings save failed: unknown error"));
        return;
    }
}

void MainWindow::initResultsReportDir()
{
    if (!m_resultsController) {
        return;
    }

    const QString crashDir = QDir::cleanPath(readCrashLogsDir().trimmed());
    if (crashDir.isEmpty()) {
        m_resultsController->setReportDirectories(QStringList(), QString());
        return;
    }

    // Ensure the primary Crash Logs directory exists before watching.
    QDir().mkpath(crashDir);

    QStringList reportDirs;
    QSet<QString> seenReportDirs;

    const auto appendUniqueReportDir = [&reportDirs, &seenReportDirs](const QString& rawDir) {
        const QString cleanedDir = QDir::cleanPath(rawDir.trimmed());
        if (cleanedDir.isEmpty()) {
            return;
        }

        const QString key = cleanedDir.toLower();
        if (seenReportDirs.contains(key)) {
            return;
        }

        seenReportDirs.insert(key);
        reportDirs.append(cleanedDir);
    };

    appendUniqueReportDir(crashDir);

    if (m_editCustomFolder) {
        const QString customDir = QDir::cleanPath(m_editCustomFolder->text().trimmed());
        if (!customDir.isEmpty() && QDir(customDir).exists() && customDir.compare(crashDir, Qt::CaseInsensitive) != 0) {
            appendUniqueReportDir(customDir);
        }
    }

    for (const auto& reportDir : m_lastScanReportDirs) {
        appendUniqueReportDir(reportDir);
    }

    m_resultsController->setReportDirectories(reportDirs, crashDir);
}

void MainWindow::checkFirstRunPaths()
{
    if (m_dataDir.isEmpty()) {
        return;
    }

    try {
        auto snapshot = classic::gui::GuiUserSettings::open(m_dataRoot);
        const auto intake = classic::scangame::run_game_setup_intake(classic::toRustString(m_dataRoot));

        const auto commitChanges = [this, &snapshot](const classic::gui::GuiUserSettingsChanges& changes) {
            const auto outcome = classic::gui::GuiUserSettings::commit(m_dataRoot, snapshot.revision, changes);
            if (outcome.status == QStringLiteral("committed")) {
                return true;
            }
            if (outcome.status == QStringLiteral("conflict")) {
                QMessageBox::warning(this, QStringLiteral("User Settings Changed"),
                                     QStringLiteral("User Settings changed while the accepted setup paths were being "
                                                    "committed. No paths were written.\n\nExpected: %1\nFound: %2")
                                         .arg(outcome.expectedRevision, outcome.actualRevision));
            } else {
                QStringList diagnostics;
                for (const auto& diagnostic : outcome.diagnostics) {
                    diagnostics.append(QStringLiteral("[%1] %2").arg(diagnostic.code, diagnostic.message));
                }
                QMessageBox::warning(this, QStringLiteral("Setup Paths Not Saved"),
                                     diagnostics.join(QLatin1Char('\n')));
            }
            return false;
        };

        QString acceptedGameRoot;
        QString acceptedDocsRoot;
        const QString intakeGameExecutable = classic::toQString(intake.game_executable);
        if (!intake.path_updates.empty()) {
            QStringList proposals;
            for (const auto& proposal : intake.path_updates) {
                const QString kind = classic::toQString(proposal.kind);
                const QString path = classic::toQString(proposal.path);
                proposals.append(QStringLiteral("%1: %2").arg(kind, path));
                if (kind == QStringLiteral("game_root")) {
                    acceptedGameRoot = path;
                } else if (kind == QStringLiteral("docs_root")) {
                    acceptedDocsRoot = path;
                }
            }

            const auto choice = QMessageBox::question(
                this, QStringLiteral("Game Setup Paths Detected"),
                QStringLiteral("Game Setup Intake found these path updates. Save all accepted paths as one User "
                               "Settings update?\n\n%1")
                    .arg(proposals.join(QLatin1Char('\n'))),
                QMessageBox::Yes, QMessageBox::No);
            if (choice != QMessageBox::Yes) {
                return;
            }
        }

        QString gamePath = classic::toQString(intake.game_root);
        QString docsPath = classic::toQString(intake.docs_root);
        const bool needsGame = gamePath.isEmpty() || !QDir(gamePath).exists();
        const bool needsDocs = docsPath.isEmpty() || !QDir(docsPath).exists();
        if (needsGame || needsDocs) {
            ManualPathDialog dialog(needsGame, needsDocs, snapshot.gameSetup.managedGame,
                                    classic::toQString(intake.xse_loader_name), this);
            if (dialog.exec() != QDialog::Accepted) {
                return;
            }

            if (needsGame) {
                gamePath = dialog.gamePath();
                acceptedGameRoot = gamePath;
            }
            if (needsDocs) {
                docsPath = dialog.docsPath();
                acceptedDocsRoot = docsPath;
            }
        }

        if (!acceptedGameRoot.isEmpty() || !acceptedDocsRoot.isEmpty()) {
            const auto normalized = classic::scangame::normalize_accepted_game_setup_paths(
                classic::toRustString(snapshot.gameSetup.managedGame),
                classic::toRustString(snapshot.scan.gameVersion), classic::toRustString(acceptedGameRoot),
                classic::toRustString(acceptedDocsRoot), classic::toRustString(intakeGameExecutable));
            classic::gui::GuiUserSettingsChanges changes;
            if (!normalized.game_root.empty()) {
                changes.gameRoot = {true, classic::toQString(normalized.game_root)};
            }
            if (!normalized.game_executable.empty()) {
                changes.gameExecutable = {true, classic::toQString(normalized.game_executable)};
            }
            if (!normalized.documents_root.empty()) {
                changes.documentsRoot = {true, classic::toQString(normalized.documents_root)};
            }
            if (!normalized.ini_folder.empty()) {
                changes.iniFolder = {true, classic::toQString(normalized.ini_folder)};
            }

            if (!commitChanges(changes)) {
                return;
            }
            // Accepted startup paths must immediately feed later scan launches and remembered-path
            // actions from the exact revision Rust published, not the pre-intake startup snapshot.
            m_guiSettings = classic::gui::GuiUserSettings::open(m_dataRoot);
        }

        if (m_backupController && !gamePath.isEmpty()) {
            m_backupController->setGameRoot(gamePath);
        }
    } catch (const std::exception& e) {
        setStatusMessage(QStringLiteral("Path detection failed: ") + QString::fromUtf8(e.what()));
    } catch (...) {
        setStatusMessage(QStringLiteral("Path detection failed: unknown error"));
    }
}

QString MainWindow::findDataRoot() const
{
    // Config owns the one Installation Root search shared with the TUI and update-core, so the
    // GUI only supplies its two process facts. A development build in classic-gui/build still
    // resolves the repository root (the executable's grandparent). An empty result means no
    // Installation Root; callers show their own "CLASSIC Data not found" dialogs.
    const QByteArray executableDir = QCoreApplication::applicationDirPath().toUtf8();
    const QByteArray workingDir = QDir::currentPath().toUtf8();
    return classic::toQString(classic::config::locate_installation_root(
        rust::Str(executableDir.constData(), static_cast<std::size_t>(executableDir.size())),
        rust::Str(workingDir.constData(), static_cast<std::size_t>(workingDir.size()))));
}

// ── Per-tab window geometry ────────────────────────────────────────

void MainWindow::saveTabGeometry(int tabIndex)
{
    if (tabIndex < 0 || tabIndex >= TAB_COUNT || m_dataRoot.isEmpty()) {
        return;
    }

    if (m_guiSettings.classification != QStringLiteral("current") ||
        m_guiSettings.commitEligibility != QStringLiteral("eligible")) {
        return;
    }

    try {
        const bool maximized = isMaximized();
        const QSize normalSize = maximized ? normalGeometry().size() : size();
        const classic::gui::GuiWindowGeometryChange transition{kGuiWindows[tabIndex],
                                                               {maximized, normalSize.width(), normalSize.height()}};

        const auto result =
            classic::gui::GuiUserSettings::commitFrontendTransition(m_dataRoot, m_guiSettings, transition);
        if (result.status != QStringLiteral("committed")) {
            setStatusMessage(QStringLiteral("Window geometry was not saved (%1).").arg(result.status));
        }
    } catch (const std::exception& error) {
        setStatusMessage(QStringLiteral("Window geometry save failed: ") + QString::fromUtf8(error.what()));
    } catch (...) {
        setStatusMessage(QStringLiteral("Window geometry save failed: unknown error"));
    }
}

void MainWindow::restoreTabGeometry(int tabIndex)
{
    if (tabIndex < 0 || tabIndex >= TAB_COUNT) {
        return;
    }

    int minW = kTabMinSizes[tabIndex].minWidth;
    int minH = kTabMinSizes[tabIndex].minHeight;
    setMinimumSize(minW, minH);

    if (m_dataDir.isEmpty()) {
        resize(minW, minH);
        return;
    }

    const auto geometry = m_guiSettings.frontend.windowGeometry.value(kGuiWindows[tabIndex]);
    const int savedW = geometry.width;
    const int savedH = geometry.height;
    const bool wasMax = geometry.maximized;

    int w = (savedW > 0) ? qMax(savedW, minW) : minW;
    int h = (savedH > 0) ? qMax(savedH, minH) : minH;

    if (wasMax) {
        resize(w, h);
        showMaximized();
    } else {
        if (isMaximized()) {
            showNormal();
        }
        resize(w, h);
    }
}

void MainWindow::onTabChanged(int index)
{
    if (!m_geometryInitialized) {
        return;
    }

    // Save geometry for the outgoing tab
    if (m_lastTabIndex >= 0) {
        saveTabGeometry(m_lastTabIndex);
    }

    // Restore geometry for the incoming tab
    restoreTabGeometry(index);

    // Entering the Results tab should always force a report reload so
    // newly generated files are visible even if no watcher event fired.
    if (index == (TAB_COUNT - 1) && m_resultsController) {
        m_resultsController->refreshReports();
    }

    m_lastTabIndex = index;
}

QString MainWindow::readCrashLogsDir() const
{
    // A Standard scan's base folder is the Installation Root (Crash Log Scan Launch decides that),
    // so this is where it looks for Crash Logs and where the Results tab must watch. No
    // Installation Root means no Crash Logs folder; callers treat empty as "not configured".
    if (m_dataRoot.isEmpty()) {
        return {};
    }
    return QDir::cleanPath(QDir(m_dataRoot).filePath(QStringLiteral("Crash Logs")));
}

// ── Slot implementations ───────────────────────────────────────────

void MainWindow::onBrowseStaging()
{
    QString dir = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Staging Mods Folder"),
                                                    m_editStagingFolder->text());

    if (!dir.isEmpty()) {
        m_editStagingFolder->setText(dir);
        saveRememberedPath(RememberedPath::Staging);
    }
}

void MainWindow::onBrowseCustom()
{
    QString dir = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Custom Scan Folder"),
                                                    m_editCustomFolder->text());

    if (!dir.isEmpty()) {
        if (validateCustomScanFolder(dir)) {
            m_editCustomFolder->setText(dir);
            saveRememberedPath(RememberedPath::CustomScan);
            initResultsReportDir();
        }
    }
}

bool MainWindow::validateCustomScanFolder(const QString& path)
{
    if (path.isEmpty()) {
        return true; // Empty is valid (clears the setting)
    }

    // Check if path exists and is a directory
    if (!QDir(path).exists()) {
        QMessageBox::warning(this, QStringLiteral("Invalid Path"),
                             QStringLiteral("The path '%1' does not exist or is not a directory.\n\n"
                                            "The custom scan path has been cleared.")
                                 .arg(path));
        m_editCustomFolder->clear();
        return false;
    }

    // Check if path is a restricted Windows system directory
    try {
        if (classic::path::check_restricted_path(std::string(path.toUtf8().constData()))) {
            QMessageBox::warning(this, QStringLiteral("Invalid Custom Scan Path"),
                                 QStringLiteral("The entered directory cannot be used as a custom scan path.\n\n"
                                                "System directories (Program Files, Windows, etc.) are restricted "
                                                "because they can interfere with the operation of the program.\n\n"
                                                "The custom scan path has been cleared."));
            m_editCustomFolder->clear();
            return false;
        }
    } catch (...) {
        // If the bridge call fails, allow the path (non-critical check)
    }

    // Check if path is inside the Crash Logs directory
    QString crashDir = readCrashLogsDir();
    if (!crashDir.isEmpty()) {
        QString normalizedPath = QDir::cleanPath(path).toLower();
        QString normalizedCrashDir = QDir::cleanPath(crashDir).toLower();
        if (normalizedPath == normalizedCrashDir ||
            normalizedPath.startsWith(normalizedCrashDir + QStringLiteral("/"))) {
            QMessageBox::warning(this, QStringLiteral("Invalid Custom Scan Path"),
                                 QStringLiteral("The entered directory cannot be used as a custom scan path.\n\n"
                                                "The 'Crash Logs' folder and its subfolders are managed by CLASSIC "
                                                "and cannot be set as custom scan directories.\n\n"
                                                "The custom scan path has been cleared."));
            m_editCustomFolder->clear();
            return false;
        }
    }

    return true;
}

void MainWindow::onCustomFolderEdited()
{
    QString text = m_editCustomFolder->text().trimmed();

    if (text.isEmpty()) {
        // The typed update persists the empty text as an explicit canonical clear.
        saveRememberedPath(RememberedPath::CustomScan);
        initResultsReportDir();
        return;
    }

    if (validateCustomScanFolder(text)) {
        // Normalize and save
        QString normalized = QDir::cleanPath(text);
        m_editCustomFolder->setText(normalized);
        saveRememberedPath(RememberedPath::CustomScan);
        initResultsReportDir();
    } else {
        // Validation cleared the text box, so persist the canonical clear.
        saveRememberedPath(RememberedPath::CustomScan);
        initResultsReportDir();
    }
}

void MainWindow::onScanCrashLogs()
{
    if (m_dataRoot.isEmpty()) {
        QMessageBox::warning(this, QStringLiteral("Error"),
                             QStringLiteral("Cannot find CLASSIC Data directory. "
                                            "Ensure the application is in the correct location."));
        return;
    }
    if (m_dataDir.isEmpty()) {
        QMessageBox::warning(this, QStringLiteral("Error"),
                             QStringLiteral("Cannot find CLASSIC Data directory. "
                                            "Ensure the application is in the correct location."));
        return;
    }

    // Nothing about the saved settings is checked or resolved here. Crash Log Scan Launch reads them
    // on the worker thread and fills in the FCX setup context (game folder, documents folder, game
    // executable, XSE log) itself; an FCX scan with a missing folder runs and reports the problem in
    // its Crash Log Scan Setup Result instead of being refused before it starts.
    m_btnScanCrashLogs->setEnabled(false);
    m_btnScanCrashLogs->setText(QStringLiteral("SCANNING..."));
    m_crashScanTotalLogs = 0;
    m_crashScanLogsCompleted = 0;
    m_crashScanInProgress = true;
    m_lastScanReportDirs.clear();
    m_crashScanTimer.start();
    setStatusMessage(QStringLiteral("Scanning crash logs... 0 logs scanned | elapsed %1s")
                         .arg(format_elapsed_seconds(m_crashScanTimer)));

    m_scanController->startScan(m_dataRoot, m_targetedInputPaths);
}

void MainWindow::onScanGameFiles()
{
    if (m_dataRoot.isEmpty()) {
        QMessageBox::warning(this, QStringLiteral("Error"),
                             QStringLiteral("Cannot find CLASSIC Data directory. "
                                            "Ensure the application is in the correct location."));
        return;
    }

    m_btnScanGameFiles->setEnabled(false);
    m_btnScanGameFiles->setText(QStringLiteral("SCANNING..."));
    setStatusMessage(QStringLiteral("Scanning game files..."));

    // Keep the backup controller synchronized when a game root is configured,
    // without blocking Game Setup Intake from reporting missing paths.
    const QString savedGameRoot = m_guiSettings.gameSetup.gameRoot.value_or(QString{}).trimmed();
    if (m_backupController && !savedGameRoot.isEmpty()) {
        m_backupController->setGameRoot(QDir::cleanPath(savedGameRoot));
    }

    m_gameFilesController->startScan(m_dataRoot);
}

void MainWindow::onExit()
{
    if (m_geometryInitialized && m_lastTabIndex >= 0) {
        saveTabGeometry(m_lastTabIndex);
        // The explicit exit transition already persisted geometry; avoid a duplicate destructor commit.
        m_geometryInitialized = false;
    }
    QApplication::quit();
}

void MainWindow::onCrashScanProgress(float percent, const QString& status, int completed, int total)
{
    if (m_crashScanInProgress) {
        if (total > 0) {
            m_crashScanTotalLogs = total;
            m_crashScanLogsCompleted = qMax(m_crashScanLogsCompleted, qMin(completed, total));
        } else {
            m_crashScanLogsCompleted = qMax(m_crashScanLogsCompleted, completed);
        }
    }

    onScanProgress(percent, status);
}

void MainWindow::onScanProgress(float percent, const QString& status)
{
    if (m_crashScanInProgress) {
        const int completedLogs = (m_crashScanTotalLogs > 0) ? qMin(m_crashScanLogsCompleted, m_crashScanTotalLogs)
                                                             : m_crashScanLogsCompleted;
        const QString scanStats =
            (m_crashScanTotalLogs > 0)
                ? QStringLiteral("%1/%2 logs scanned").arg(completedLogs).arg(m_crashScanTotalLogs)
                : QStringLiteral("%1 logs scanned").arg(completedLogs);

        if (percent < 0.0f) {
            // Indeterminate: range(0,0) triggers bouncing animation
            m_progressBar->setRange(0, 0);
            setStatusMessage(QStringLiteral("%1 | elapsed %2s | %3")
                                 .arg(scanStats)
                                 .arg(format_elapsed_seconds(m_crashScanTimer))
                                 .arg(status));
        } else {
            // Determinate: fill bar to percentage
            m_progressBar->setRange(0, 100);
            m_progressBar->setValue(static_cast<int>(percent));
            setStatusMessage(QStringLiteral("Scanning: %1% | %2 | elapsed %3s | %4")
                                 .arg(static_cast<int>(percent))
                                 .arg(scanStats)
                                 .arg(format_elapsed_seconds(m_crashScanTimer))
                                 .arg(status));
        }
        return;
    }

    if (percent < 0.0f) {
        // Indeterminate: range(0,0) triggers bouncing animation
        m_progressBar->setRange(0, 0);
        setStatusMessage(status);
    } else {
        // Determinate: fill bar to percentage
        m_progressBar->setRange(0, 100);
        m_progressBar->setValue(static_cast<int>(percent));
        setStatusMessage(QStringLiteral("Scanning: %1% - %2").arg(static_cast<int>(percent)).arg(status));
    }
}

void MainWindow::onCrashScanDiscovered(int totalLogs)
{
    m_crashScanTotalLogs = totalLogs;
}

void MainWindow::onCrashLogScanned(int /*index*/, bool /*success*/, const QString& /*logPath*/)
{
    if (m_crashScanTotalLogs > 0) {
        m_crashScanLogsCompleted = qMin(m_crashScanLogsCompleted + 1, m_crashScanTotalLogs);
    } else {
        ++m_crashScanLogsCompleted;
    }
}

void MainWindow::onScanCompleted(int total, int success, int errors, const QString& message)
{
    Q_UNUSED(success);
    Q_UNUSED(errors);

    m_btnScanCrashLogs->setEnabled(true);
    m_btnScanCrashLogs->setText(QStringLiteral("SCAN CRASH LOGS"));
    m_progressBar->setRange(0, 100);
    m_progressBar->setValue(0);
    m_crashScanInProgress = false;
    m_crashScanTotalLogs = total;
    m_crashScanLogsCompleted = total;
    initResultsReportDir();

    // The same shape as every other terminal path in this window: the run states its own outcome,
    // and this window adds only what the run cannot know: the elapsed time, measured from a clock
    // Rust does not carry.
    //
    // The progress row used to end in an Installed YAML Data suffix naming each file's provenance,
    // schema version, and Local Ignore state. It is gone on purpose: the row reports operation
    // progress, and the selected YAML Data is diagnostic detail that already reaches the log inside
    // the rendered run, with a degraded selection still raised as a Scan Warning by
    // `onScanInstalledYamlDataResolved`.
    //
    // This used to read `Scan completed: %1 logs scanned in %2s (%3 succeeded, %4 failed)`, composed
    // from the counts alone. It was the last sentence about a Crash Log Scan Run that this frontend
    // wrote for itself, and it re-derived the plural of "logs" — so a one-log run read "1 logs"
    // here while every other frontend read "1 log". `success` and `errors` stay in the signal
    // because they are data a consumer may key on; they are simply no longer the raw material for
    // prose. The counts a user reads now arrive inside the rendered run as `Count` segments whose
    // noun Rust already agreed with its value.
    setStatusMessage(QStringLiteral("%1 (%2s)")
                         .arg(scanRunStatusLine(message))
                         .arg(format_elapsed_seconds(m_crashScanTimer)));

    // Auto-switch to Results tab is handled by ResultsController::onScanCompleted()
}

void MainWindow::onScanCancelled(const QString& message)
{
    m_btnScanCrashLogs->setEnabled(true);
    m_btnScanCrashLogs->setText(QStringLiteral("SCAN CRASH LOGS"));
    m_progressBar->setRange(0, 100);
    m_progressBar->setValue(0);
    m_crashScanInProgress = false;
    initResultsReportDir();
    setStatusMessage(QStringLiteral("%1 (%2s)")
                         .arg(scanRunStatusLine(message))
                         .arg(format_elapsed_seconds(m_crashScanTimer)));
}

void MainWindow::onScanNoLogsFound(const QString& message)
{
    m_btnScanCrashLogs->setEnabled(true);
    m_btnScanCrashLogs->setText(QStringLiteral("SCAN CRASH LOGS"));
    m_progressBar->setRange(0, 100);
    m_progressBar->setValue(0);
    m_crashScanInProgress = false;
    initResultsReportDir();
    setStatusMessage(scanRunStatusLine(message));
}

void MainWindow::onScanError(const QString& message)
{
    m_btnScanCrashLogs->setEnabled(true);
    m_btnScanCrashLogs->setText(QStringLiteral("SCAN CRASH LOGS"));
    m_progressBar->setRange(0, 100);
    m_progressBar->setValue(0);
    m_crashScanInProgress = false;
    initResultsReportDir();
    setStatusMessage(QStringLiteral("Scan failed after %1s: %2")
                         .arg(format_elapsed_seconds(m_crashScanTimer))
                         .arg(scanRunStatusLine(message)));

    showScanRunMessage(this, QMessageBox::Critical, QStringLiteral("Scan Error"), message);
}

void MainWindow::onScanWarning(const QString& message)
{
    showScanRunMessage(this, QMessageBox::Warning, QStringLiteral("Scan Warning"), message);
}

void MainWindow::onScanReportDirectoriesResolved(const QStringList& reportDirs)
{
    m_lastScanReportDirs = reportDirs;
    initResultsReportDir();
}

void MainWindow::onScanInstalledYamlDataResolved(
    const classic::gui::ScanRunInstalledYamlDataPresentation& installedYamlData)
{
    // The three log blocks that used to live here — the selection summary, the reset backup line,
    // and one line per structured diagnostic — are gone rather than moved. Every fact they carried
    // is a line in the Installed YAML Data block the Rust core renders, and `ScanWorker` logs the
    // whole rendered run once. Restating them here would be the same sentence written twice in two
    // places able to disagree, which is the drift this change exists to remove.

    // Degraded selection and durable Local Ignore recovery are run-level facts the user should see
    // once, not per Crash Log. They never reach Autoscan Report content.
    const QString warning = classic::gui::formatInstalledYamlDataWarning(installedYamlData);
    if (!warning.isEmpty()) {
        onScanWarning(warning);
    }
}

void MainWindow::onShowSettings()
{
    SettingsDialog dlg(m_dataRoot, m_signalHub, this);
    if (dlg.exec() == QDialog::Accepted) {
        loadSettings();
        emit m_signalHub->settingsChanged();
    }
}

// ── Game Files Scan slots ──────────────────────────────────────────

void MainWindow::onGameFilesScanFinished(const QString& output, bool requiresAttention, uint32_t totalChecks,
                                         bool reportWritten, const QString& reportPath, const QString& reportFilename,
                                         const QString& writeError)
{
    m_btnScanGameFiles->setEnabled(true);
    m_btnScanGameFiles->setText(QStringLiteral("SCAN GAME FILES"));
    m_progressBar->setRange(0, 100);
    m_progressBar->setValue(0);

    QString statusMsg = QStringLiteral("Game files scan completed: %1 checks").arg(totalChecks);
    if (requiresAttention) {
        statusMsg += QStringLiteral(" (issues found)");
    }
    if (reportWritten && !reportFilename.isEmpty()) {
        statusMsg += QStringLiteral(" - %1").arg(reportFilename);
    }
    setStatusMessage(statusMsg);

    // Game Setup Reports are displayed directly in their own completion dialog rather than
    // routed into the Crash Log Autoscan Report Results tab (ADR-0025).
    QDialog dialog(this);
    dialog.setWindowTitle(QStringLiteral("Game Setup Report"));
    dialog.resize(760, 560);

    auto* layout = new QVBoxLayout(&dialog);

    QString headerText = statusMsg;
    if (reportWritten && !reportPath.isEmpty()) {
        headerText += QStringLiteral("\nSaved to: %1").arg(QDir::toNativeSeparators(reportPath));
    } else if (!writeError.isEmpty()) {
        headerText += QStringLiteral("\nCould not save report: %1").arg(writeError);
    }
    auto* headerLabel = new QLabel(headerText, &dialog);
    headerLabel->setWordWrap(true);
    headerLabel->setTextInteractionFlags(Qt::TextSelectableByMouse);
    layout->addWidget(headerLabel);

    auto* reportView = new QPlainTextEdit(&dialog);
    reportView->setReadOnly(true);
    reportView->setPlainText(output.isEmpty() ? QStringLiteral("No report content available.") : output);
    layout->addWidget(reportView, 1);

    auto* buttonRow = new QHBoxLayout();
    buttonRow->addStretch();

    if (reportWritten && !reportPath.isEmpty()) {
        auto* btnOpenFolder = new QPushButton(QStringLiteral("Open Folder"), &dialog);
        connect(btnOpenFolder, &QPushButton::clicked, &dialog, [reportPath]() {
            const QFileInfo info(reportPath);
            QDesktopServices::openUrl(QUrl::fromLocalFile(info.absolutePath()));
        });
        buttonRow->addWidget(btnOpenFolder);

        auto* btnOpenReport = new QPushButton(QStringLiteral("Open Report"), &dialog);
        connect(btnOpenReport, &QPushButton::clicked, &dialog, [reportPath]() {
            QDesktopServices::openUrl(QUrl::fromLocalFile(reportPath));
        });
        buttonRow->addWidget(btnOpenReport);
    }

    auto* btnClose = new QPushButton(QStringLiteral("Close"), &dialog);
    btnClose->setDefault(true);
    connect(btnClose, &QPushButton::clicked, &dialog, &QDialog::accept);
    buttonRow->addWidget(btnClose);

    layout->addLayout(buttonRow);
    dialog.exec();
}

void MainWindow::onGameFilesScanError(const QString& message)
{
    m_btnScanGameFiles->setEnabled(true);
    m_btnScanGameFiles->setText(QStringLiteral("SCAN GAME FILES"));
    m_progressBar->setRange(0, 100);
    m_progressBar->setValue(0);
    setStatusMessage(QStringLiteral("Game files scan failed: ") + message);

    QMessageBox::critical(this, QStringLiteral("Game Files Scan Error"), message);
}

// ── Backup operation slots ─────────────────────────────────────────

void MainWindow::onBackupCompleted(const QString& message)
{
    setStatusMessage(message);
}

void MainWindow::onBackupError(const QString& error)
{
    setStatusMessage(QStringLiteral("Backup error: ") + error);
    QMessageBox::warning(this, QStringLiteral("Backup Error"), error);
}

void MainWindow::onOpenBackupsFolder()
{
    // Two different backup roots exist, and they are not spellings of one thing:
    //
    //   <game root>/CLASSIC Backups/<game>   - game-file backups (XSE etc.), written by the
    //                                          bridge's BackupManager helpers in path.rs.
    //   <installation>/CLASSIC Backup/       - YAML Data backups, written by the Rust core:
    //                                          the Local Ignore reset receipt lives under
    //                                          YAML Data/Local Ignore, alongside User Settings
    //                                          migrations and the legacy TUI state import.
    //
    // This action historically opened the first and unconditionally mkpath'd it. After a
    // "Back Up & Reset" recovery that meant the user was shown a freshly created, empty, unrelated
    // folder rather than the backup they had just been promised — with nothing to explain the
    // mismatch. Prefer whichever root actually exists, so the button lands on real content, and
    // only create a directory when neither does.
    const QString gameBackups = m_backupController->gameRoot().isEmpty()
                                    ? QString()
                                    : m_backupController->gameRoot() + QStringLiteral("/CLASSIC Backups");
    const QString yamlDataBackups =
        m_dataRoot.isEmpty() ? QString() : m_dataRoot + QStringLiteral("/CLASSIC Backup");

    QString backupDir;
    if (!gameBackups.isEmpty() && QDir(gameBackups).exists()) {
        backupDir = gameBackups;
    } else if (!yamlDataBackups.isEmpty() && QDir(yamlDataBackups).exists()) {
        backupDir = yamlDataBackups;
    } else if (!gameBackups.isEmpty()) {
        backupDir = gameBackups;
    } else {
        backupDir = yamlDataBackups;
    }

    if (backupDir.isEmpty()) {
        QMessageBox::warning(this, QStringLiteral("Error"), QStringLiteral("Cannot determine backup folder location."));
        return;
    }

    // Create the directory if it doesn't exist yet
    QDir().mkpath(backupDir);
    QDesktopServices::openUrl(QUrl::fromLocalFile(backupDir));
}

// ── Update check slot ─────────────────────────────────────────────

void MainWindow::onCheckUpdates()
{
    checkForUpdates(true);
}

void MainWindow::checkForUpdates(bool explicitCheck)
{
    if (m_threadManager->isRunning(QStringLiteral("updateCheck"))) {
        if (explicitCheck) {
            QMessageBox::information(this, QStringLiteral("Update Check"),
                                     QStringLiteral("An update check is already in progress."));
        }
        return;
    }

    if (explicitCheck) {
        m_btnCheckUpdates->setEnabled(false);
        m_btnCheckUpdates->setText(QStringLiteral("CHECKING..."));
        setStatusMessage(QStringLiteral("Checking for updates..."));
    }

    // Create worker + thread for the background update check
    auto* thread = new QThread();
    auto* worker = new UpdateWorker();

    // Wire completion signal (queued connection across threads). The worker
    // emits a typed `AppUpdateDisplayResult` carrying core-owned Display
    // Content, frozen Vocabulary Tokens, and a pre-validated `https://` CTA URL
    // when actionable.
    connect(worker, &UpdateWorker::updateCheckCompleted, this,
            [this, explicitCheck](const AppUpdateDisplayResult& result) {
                if (explicitCheck) {
                    m_btnCheckUpdates->setEnabled(true);
                    m_btnCheckUpdates->setText(QStringLiteral("CHECK UPDATES"));
                }

                const QString title = result.label.isEmpty() ? QStringLiteral("Update Check") : result.label;
                const QString body = formatAppUpdateBody(result);

                if (result.outcome == QLatin1String(UpdateWorker::kOutcomeFailed)) {
                    setStatusMessage(result.headline);
                    logUpdateCheckFailure(result.headline);
                    if (explicitCheck) {
                        QMessageBox::warning(this, title, body);
                    }
                } else if (result.isActionable) {
                    setStatusMessage(result.headline);
                    const bool hasCta = !result.ctaUrl.isEmpty();
                    QString prompt = body;
                    if (hasCta) {
                        prompt += QStringLiteral("\n\nOpen the release page in your browser?");
                    }

                    if (result.outcome == QLatin1String(UpdateWorker::kOutcomeDeprecatedClient)) {
                        if (hasCta) {
                            const auto response = QMessageBox::warning(
                                this, title, prompt, QMessageBox::Yes | QMessageBox::No, QMessageBox::Yes);
                            if (response == QMessageBox::Yes) {
                                QDesktopServices::openUrl(QUrl(result.ctaUrl));
                            }
                        } else {
                            QMessageBox::warning(this, title, body);
                        }
                    } else if (hasCta) {
                        const auto response = QMessageBox::question(
                            this, title, prompt, QMessageBox::Yes | QMessageBox::No, QMessageBox::Yes);
                        if (response == QMessageBox::Yes) {
                            QDesktopServices::openUrl(QUrl(result.ctaUrl));
                        }
                    } else {
                        QMessageBox::information(this, title, body);
                    }
                } else if (explicitCheck) {
                    // Non-actionable outcomes (`up_to_date`, `not_published`, `unknown`):
                    // stay quiet on background startup checks, surface Display Content on explicit checks.
                    setStatusMessage(result.headline);
                    QMessageBox::information(this, title, body);
                }

                // Clean up the worker thread
                m_threadManager->stopWorker(QStringLiteral("updateCheck"));
            });

    // Start the background check via ThreadManager
    QString currentVersion = QApplication::applicationVersion();
    connect(thread, &QThread::started, worker, [worker, currentVersion]() { worker->checkForUpdates(currentVersion); });

    m_threadManager->startWorker(QStringLiteral("updateCheck"), thread, worker);
}

// ── Papyrus monitoring slot ───────────────────────────────────────

void MainWindow::onTogglePapyrusMonitor()
{
    bool isChecked = m_btnPapyrusMonitor->isChecked();

    if (isChecked) {
        // Starting monitoring: read resolved Papyrus log path from typed User Settings
        if (m_dataDir.isEmpty()) {
            QMessageBox::warning(this, QStringLiteral("Error"), QStringLiteral("CLASSIC Data directory not found."));
            m_btnPapyrusMonitor->setChecked(false);
            return;
        }

        QString papyrusLogPath;
        try {
            const auto setup = classic::gui::GuiUserSettings::open(m_dataRoot);
            papyrusLogPath = setup.gameSetup.resolvedPapyrusLog.value_or(QString{});
        } catch (...) {
            // The warning below explains the unavailable typed path to the user.
        }

        if (papyrusLogPath.isEmpty()) {
            QMessageBox::warning(
                this, QStringLiteral("Error"),
                QStringLiteral("Papyrus log path is not configured.\n\n"
                               "Configure either Documents Folder (for <Documents>/Logs/Script/Papyrus.0.log) "
                               "or Papyrus Log Path in Settings."));
            m_btnPapyrusMonitor->setChecked(false);
            return;
        }

        // Update button appearance
        m_btnPapyrusMonitor->setText(QStringLiteral("STOP PAPYRUS MONITORING"));

        // Create the non-modal monitoring dialog
        m_papyrusDialog = new PapyrusDialog(this);
        connect(m_papyrusDialog, &PapyrusDialog::stopRequested, this, [this]() { stopPapyrusMonitoring(); });

        startPapyrusWorker(papyrusLogPath);

        // Show the dialog (non-modal)
        m_papyrusDialog->show();

    } else {
        stopPapyrusMonitoring();
    }
}

void MainWindow::startPapyrusWorker(const QString& logPath)
{
    if (!m_papyrusDialog || !m_threadManager) {
        return;
    }

    const uint64_t sessionId = ++m_papyrusSessionId;
    m_activePapyrusLogPath = logPath;
    m_papyrusWasMonitoring = false;

    m_papyrusDialog->updateStats(PapyrusMonitorStats{});
    m_papyrusDialog->setMonitoringStatus(QStringLiteral("Waiting for Papyrus.0.log...\n%1").arg(logPath));
    setStatusMessage(QStringLiteral("Waiting for Papyrus.0.log..."));

    auto* thread = new QThread();
    auto* worker = new PapyrusWorker(nullptr, m_papyrusPollIntervalMs);

    connect(worker, &PapyrusWorker::waitingForLog, this, [this, sessionId](const QString& path) {
        if (sessionId != m_papyrusSessionId || !m_papyrusDialog) {
            return;
        }
        if (m_papyrusWasMonitoring) {
            m_papyrusDialog->updateStats(PapyrusMonitorStats{});
            m_papyrusWasMonitoring = false;
        }
        m_papyrusDialog->setMonitoringStatus(QStringLiteral("Waiting for Papyrus.0.log...\n%1").arg(path));
        setStatusMessage(QStringLiteral("Waiting for Papyrus.0.log..."));
    });

    connect(worker, &PapyrusWorker::statsUpdated, this,
            [this, sessionId](const PapyrusMonitorStats& stats) {
                if (sessionId != m_papyrusSessionId || !m_papyrusDialog) {
                    return;
                }
                m_papyrusDialog->updateStats(stats);
            });

    connect(worker, &PapyrusWorker::monitoringActive, this, [this, sessionId](const QString& path) {
        if (sessionId != m_papyrusSessionId || !m_papyrusDialog) {
            return;
        }
        m_papyrusWasMonitoring = true;
        m_papyrusDialog->setMonitoringStatus(QStringLiteral("Monitoring Papyrus.0.log\n%1").arg(path));
        setStatusMessage(QStringLiteral("Papyrus monitoring active"));
    });

    connect(worker, &PapyrusWorker::logRotated, this, [this, sessionId](const QString& path) {
        if (sessionId != m_papyrusSessionId || !m_papyrusDialog) {
            return;
        }
        m_papyrusWasMonitoring = true;
        m_papyrusDialog->setMonitoringStatus(
            QStringLiteral("Log rotated \u2014 counters reset\n%1").arg(path));
        setStatusMessage(QStringLiteral("Papyrus log rotated \u2014 counters reset"));
    });

    connect(worker, &PapyrusWorker::monitoringError, this, [this, sessionId](const QString& msg) {
        if (sessionId != m_papyrusSessionId || !m_papyrusDialog) {
            return;
        }
        m_papyrusDialog->setMonitoringStatus(
            QStringLiteral("Monitoring error: %1\n%2").arg(msg, m_activePapyrusLogPath));
        setStatusMessage(QStringLiteral("Papyrus error: ") + msg);
    });

    connect(thread, &QThread::started, worker, [worker, logPath]() { worker->start(logPath); });

    m_threadManager->startWorker(QStringLiteral("papyrus"), thread, worker);
}

void MainWindow::stopPapyrusMonitoring(const QString& statusMessage)
{
    ++m_papyrusSessionId;
    m_activePapyrusLogPath.clear();
    m_papyrusWasMonitoring = false;

    if (m_threadManager) {
        m_threadManager->stopWorker(QStringLiteral("papyrus"));
    }

    if (m_btnPapyrusMonitor) {
        const QSignalBlocker blocker(m_btnPapyrusMonitor);
        m_btnPapyrusMonitor->setChecked(false);
        m_btnPapyrusMonitor->setText(QStringLiteral("START PAPYRUS MONITORING"));
    }

    setStatusMessage(statusMessage);

    if (m_papyrusDialog) {
        auto* dialog = std::exchange(m_papyrusDialog, nullptr);
        dialog->disconnect(this);
        dialog->close();
        dialog->deleteLater();
    }
}

void MainWindow::syncPapyrusMonitorWithSettings()
{
    if (!m_papyrusDialog) {
        return;
    }

    const QString nextPath = m_guiSettings.gameSetup.resolvedPapyrusLog.value_or(QString{});
    if (nextPath.isEmpty()) {
        stopPapyrusMonitoring(
            QStringLiteral("Papyrus monitoring stopped: Papyrus log path is not configured"));
        return;
    }

    if (nextPath != m_activePapyrusLogPath) {
        startPapyrusWorker(nextPath);
    }
}

// ── Drag-and-drop for targeted scan inputs ─────────────────────────

void MainWindow::installTargetedDropForwarding()
{
    const auto enableDropTarget = [this](QWidget* widget) {
        if (widget) {
            widget->setAcceptDrops(true);
            widget->installEventFilter(this);
        }
    };

    enableDropTarget(m_targetedInputContainer);
    enableDropTarget(m_targetedInputLabel);
    enableDropTarget(m_targetedInputList);
    // QListWidget routes drops over its item area through the internal viewport.
    enableDropTarget(m_targetedInputList ? m_targetedInputList->viewport() : nullptr);
    enableDropTarget(m_btnClearTargeted);
}

bool MainWindow::eventFilter(QObject* watched, QEvent* event)
{
    const bool isTargetedDropSurface =
        watched == m_targetedInputContainer || watched == m_targetedInputLabel || watched == m_targetedInputList ||
        (m_targetedInputList && watched == m_targetedInputList->viewport()) || watched == m_btnClearTargeted;

    if (isTargetedDropSurface) {
        switch (event->type()) {
        case QEvent::DragEnter:
            if (handleTargetedDragEnter(static_cast<QDragEnterEvent*>(event))) {
                return true;
            }
            break;
        case QEvent::DragMove:
            if (handleTargetedDragMove(static_cast<QDragMoveEvent*>(event))) {
                return true;
            }
            break;
        case QEvent::Drop:
            if (handleTargetedDrop(static_cast<QDropEvent*>(event))) {
                return true;
            }
            break;
        default:
            break;
        }
    }

    return QMainWindow::eventFilter(watched, event);
}

bool MainWindow::handleTargetedDragEnter(QDragEnterEvent* event)
{
    if (!event->mimeData()->hasUrls()) {
        return false;
    }

    if (m_tabWidget && m_tabWidget->currentIndex() == 0) {
        event->acceptProposedAction();
    } else {
        event->ignore();
    }
    return true;
}

bool MainWindow::handleTargetedDragMove(QDragMoveEvent* event)
{
    if (!event->mimeData()->hasUrls()) {
        return false;
    }

    if (m_tabWidget && m_tabWidget->currentIndex() == 0) {
        event->acceptProposedAction();
    } else {
        event->ignore();
    }
    return true;
}

bool MainWindow::handleTargetedDrop(QDropEvent* event)
{
    const bool wrongTab = !m_tabWidget || m_tabWidget->currentIndex() != 0;
    const bool unsupportedPayload = !event->mimeData()->hasUrls();

    if (unsupportedPayload) {
        acknowledgeTargetedDrop(0, 0, 0, true, wrongTab);
        event->ignore();
        return true;
    }

    if (wrongTab) {
        acknowledgeTargetedDrop(0, 0, 0, false, true);
        event->ignore();
        return true;
    }

    int addedCount = 0;
    int duplicateCount = 0;
    int nonLocalCount = 0;

    for (const QUrl& url : event->mimeData()->urls()) {
        if (!url.isLocalFile()) {
            ++nonLocalCount;
            continue;
        }

        const QString path = QDir::toNativeSeparators(url.toLocalFile());
        if (m_targetedInputPaths.contains(path)) {
            ++duplicateCount;
            continue;
        }

        m_targetedInputPaths.append(path);
        ++addedCount;
    }

    if (addedCount > 0) {
        updateTargetedInputUi();
    }

    acknowledgeTargetedDrop(addedCount, duplicateCount, nonLocalCount, false, false);
    event->acceptProposedAction();
    return true;
}

void MainWindow::acknowledgeTargetedDrop(int addedCount, int duplicateCount, int nonLocalCount, bool unsupportedPayload,
                                         bool wrongTab)
{
    if (wrongTab) {
        setStatusMessage(QStringLiteral("Switch to the Main Options tab to add targeted scan inputs."));
        return;
    }

    if (unsupportedPayload) {
        setStatusMessage(QStringLiteral("Drop ignored: only local file paths are supported for targeted scans."));
        return;
    }

    QStringList parts;
    if (addedCount > 0) {
        parts.append(QStringLiteral("Added %1 targeted input%2.").arg(addedCount).arg(addedCount == 1 ? "" : "s"));
    }
    if (duplicateCount > 0) {
        parts.append(QStringLiteral("Skipped %1 duplicate path%2 already in the list.")
                         .arg(duplicateCount)
                         .arg(duplicateCount == 1 ? "" : "s"));
    }
    if (nonLocalCount > 0) {
        parts.append(QStringLiteral("Skipped %1 non-local URL%2; only local files are supported.")
                         .arg(nonLocalCount)
                         .arg(nonLocalCount == 1 ? "" : "s"));
    }

    if (parts.isEmpty()) {
        setStatusMessage(QStringLiteral("Drop ignored: no local file paths were found."));
        return;
    }

    setStatusMessage(parts.join(QStringLiteral(" ")));
}

void MainWindow::dragEnterEvent(QDragEnterEvent* event)
{
    handleTargetedDragEnter(event);
}

void MainWindow::dragMoveEvent(QDragMoveEvent* event)
{
    handleTargetedDragMove(event);
}

void MainWindow::dropEvent(QDropEvent* event)
{
    handleTargetedDrop(event);
}

void MainWindow::onClearTargetedInputs()
{
    m_targetedInputPaths.clear();
    updateTargetedInputUi();
}

void MainWindow::updateTargetedInputUi()
{
    const bool hasInputs = !m_targetedInputPaths.isEmpty();
    m_targetedInputList->setVisible(hasInputs);
    m_btnClearTargeted->setVisible(hasInputs);

    if (hasInputs) {
        m_targetedInputLabel->setText(QStringLiteral("Targeted Scan: %1 path%2 selected")
                                          .arg(m_targetedInputPaths.size())
                                          .arg(m_targetedInputPaths.size() == 1 ? "" : "s"));
        m_targetedInputLabel->setStyleSheet(QStringLiteral("font-weight: bold;"));

        m_targetedInputList->clear();
        for (const auto& p : m_targetedInputPaths) {
            m_targetedInputList->addItem(p);
        }
    } else {
        m_targetedInputLabel->setText(QStringLiteral("Targeted Scan: drop files or folders here"));
        m_targetedInputLabel->setStyleSheet(QStringLiteral("color: #888; font-style: italic;"));
    }

    m_targetedInputList->updateGeometry();
    m_btnClearTargeted->updateGeometry();
    m_targetedInputContainer->updateGeometry();
    if (auto* central = centralWidget()) {
        central->updateGeometry();
        if (central->layout()) {
            central->layout()->activate();
        }
    }

    if (hasInputs && !isMaximized() && !isFullScreen()) {
        const QSize requestedSize = sizeHint().expandedTo(minimumSize());
        const QSize currentSize = size();
        if (requestedSize.width() > currentSize.width() || requestedSize.height() > currentSize.height()) {
            resize(qMax(currentSize.width(), requestedSize.width()),
                   qMax(currentSize.height(), requestedSize.height()));
        }
    }
}
