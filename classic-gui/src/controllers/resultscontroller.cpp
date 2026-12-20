#include "controllers/resultscontroller.h"

#include <QDesktopServices>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QMessageBox>
#include <QProcess>
#include <QTabWidget>
#include <QUrl>

#include "core/rust_qt_bridge.h"
#include "core/signalhub.h"
#include "widgets/markdownviewer.h"
#include "widgets/reportlistwidget.h"
#include "widgets/reportmetadatawidget.h"

// ── Construction ───────────────────────────────────────────────────

ResultsController::ResultsController(SignalHub* signalHub, QTabWidget* tabWidget, ReportListWidget* reportList,
                                     MarkdownViewer* markdownViewer, ReportMetadataWidget* metadata, QObject* parent)
    : QObject(parent)
    , m_signalHub(signalHub)
    , m_tabWidget(tabWidget)
    , m_reportList(reportList)
    , m_markdownViewer(markdownViewer)
    , m_metadata(metadata)
    , m_catalog(classic::files::report_catalog_new())
{
    // Widget signals → controller slots
    connect(m_reportList, &ReportListWidget::reportSelected, this, &ResultsController::onReportSelected);
    connect(m_reportList, &ReportListWidget::refreshRequested, this, &ResultsController::refreshReports);
    connect(m_reportList, &ReportListWidget::deleteRequested, this, &ResultsController::onDeleteReport);
    connect(m_reportList, &ReportListWidget::openFolderRequested, this, &ResultsController::onOpenFolder);
    connect(m_markdownViewer, &MarkdownViewer::copyAllRequested, this, &ResultsController::onCopyAll);

    // SignalHub scan lifecycle
    if (m_signalHub) {
        connect(m_signalHub, &SignalHub::scanStarted, this, &ResultsController::onScanStarted);
        connect(m_signalHub, &SignalHub::scanCompleted, this, &ResultsController::onScanCompleted);
        connect(m_signalHub, &SignalHub::scanNoLogsFound, this, &ResultsController::onScanError);
        connect(m_signalHub, &SignalHub::scanCancelled, this, &ResultsController::onScanError);
        connect(m_signalHub, &SignalHub::scanError, this, &ResultsController::onScanError);
    }

    // File system watcher
    connect(&m_watcher, &QFileSystemWatcher::directoryChanged, this, &ResultsController::onDirectoryChanged);
}

// ── Public interface ──────────────────────────────────────────────

void ResultsController::setReportDirectories(const QStringList& dirPaths, const QString& primaryDir)
{
    m_primaryReportDir = QDir::cleanPath(primaryDir.trimmed());
    m_fallbackReportDir.clear();

    if (!m_primaryReportDir.isEmpty()) {
        // Crash Logs is the primary report source and should always exist.
        QDir().mkpath(m_primaryReportDir);
    }

    rust::Vec<rust::String> rustDirs;
    if (!m_primaryReportDir.isEmpty()) {
        rustDirs.push_back(classic::toRustString(m_primaryReportDir));
    }

    for (const auto& rawDir : dirPaths) {
        const QString cleaned = QDir::cleanPath(rawDir.trimmed());
        if (cleaned.isEmpty()) {
            continue;
        }
        if (m_fallbackReportDir.isEmpty()) {
            m_fallbackReportDir = cleaned;
        }
        rustDirs.push_back(classic::toRustString(cleaned));
    }

    m_hasConfiguredDirs = !rustDirs.empty();
    classic::files::report_catalog_set_directories(*m_catalog, rustDirs);
    refreshReports();
}

void ResultsController::setAutoSwitchToResults(bool enabled)
{
    m_autoSwitchToResults = enabled;
}

void ResultsController::refreshReports()
{
    if (!m_hasConfiguredDirs) {
        syncWatcherDirectories({});
        m_entries.clear();
        m_reportList->clearReports();
        m_markdownViewer->clear();
        m_metadata->clear();
        return;
    }

    const QString currentPath = m_reportList->currentReportPath();
    const auto refreshed = classic::files::report_catalog_refresh(*m_catalog, classic::toRustString(currentPath));

    QStringList watchableDirs;
    watchableDirs.reserve(static_cast<int>(refreshed.watchable_directories.size()));
    for (const auto& dir : refreshed.watchable_directories) {
        watchableDirs.append(QDir::cleanPath(classic::toQString(dir)));
    }
    syncWatcherDirectories(watchableDirs);

    QVector<ReportListEntry> entries;
    entries.reserve(static_cast<int>(refreshed.entries.size()));
    for (const auto& row : refreshed.entries) {
        ReportListEntry entry;
        entry.path = QDir::cleanPath(classic::toQString(row.path));
        entry.filename = classic::toQString(row.filename);
        entry.displayTimestamp = classic::toQString(row.display_timestamp);
        entry.displaySize = classic::toQString(row.display_size);
        entry.isNew = row.is_new;
        entries.append(std::move(entry));
    }

    m_entries = entries;
    m_reportList->setReports(m_entries);

    if (m_entries.isEmpty() || refreshed.selected_disappeared) {
        m_markdownViewer->clear();
        m_metadata->clear();
    } else if (refreshed.selected_overwritten && !currentPath.isEmpty()) {
        loadReportIntoViewer(currentPath);
    }
}

// ── Private slots ─────────────────────────────────────────────────

void ResultsController::onReportSelected(const QString& filePath)
{
    if (classic::files::report_catalog_mark_read(*m_catalog, classic::toRustString(filePath))) {
        for (auto& entry : m_entries) {
            if (entry.path == filePath) {
                entry.isNew = false;
                break;
            }
        }
        m_reportList->markReportRead(filePath);
    }

    loadReportIntoViewer(filePath);
}

void ResultsController::onDeleteReport(const QString& filePath)
{
    QFileInfo info(filePath);
    auto result = QMessageBox::question(qobject_cast<QWidget*>(parent()), QStringLiteral("Delete Report"),
                                        QStringLiteral("Delete \"%1\"?\n\nThis cannot be undone.").arg(info.fileName()),
                                        QMessageBox::Yes | QMessageBox::No, QMessageBox::No);

    if (result != QMessageBox::Yes) {
        return;
    }

    QFile file(filePath);
    if (file.remove()) {
        classic::files::report_catalog_remove_deleted(*m_catalog, classic::toRustString(filePath));
        refreshReports();
    } else {
        QMessageBox::warning(qobject_cast<QWidget*>(parent()), QStringLiteral("Delete Failed"),
                             QStringLiteral("Could not delete \"%1\".").arg(info.fileName()));
    }
}

void ResultsController::onOpenFolder(const QString& filePath)
{
    const QString selectedPath = QDir::cleanPath(filePath.trimmed());
    const QFileInfo selectedInfo(selectedPath);
    if (!selectedPath.isEmpty() && selectedInfo.exists() && selectedInfo.isFile()) {
        if (revealFileInFileBrowser(selectedInfo.absoluteFilePath())) {
            return;
        }

        const QString selectedDir = selectedInfo.absolutePath();
        if (!selectedDir.isEmpty() && openFolderInFileBrowser(selectedDir)) {
            return;
        }
    }

    QString openDir = m_primaryReportDir;
    if (openDir.isEmpty()) {
        openDir = m_fallbackReportDir;
    }

    if (!openDir.isEmpty()) {
        openFolderInFileBrowser(openDir);
    }
}

void ResultsController::onCopyAll()
{
    // The MarkdownViewer already copies to clipboard in its own handler.
    // This slot exists so the controller is aware the action happened,
    // e.g. for future status bar feedback.
}

void ResultsController::onScanStarted()
{
    // Pause file watching during scans to avoid spurious refreshes
    m_fileWatchingPaused = true;
    auto dirs = m_watcher.directories();
    if (!dirs.isEmpty()) {
        m_watcher.removePaths(dirs);
    }
}

void ResultsController::onScanCompleted()
{
    resumeFileWatching();

    // Refresh the report list
    refreshReports();

    // Auto-switch to Results tab only when enabled in settings
    if (m_autoSwitchToResults && m_tabWidget && m_tabWidget->count() > kResultsTabIndex) {
        m_tabWidget->setCurrentIndex(kResultsTabIndex);
    }
}

void ResultsController::onScanError(const QString& message)
{
    Q_UNUSED(message);
    resumeFileWatching();
    refreshReports();
}

void ResultsController::onDirectoryChanged()
{
    refreshReports();
}

// ── Helpers ───────────────────────────────────────────────────────

void ResultsController::syncWatcherDirectories(const QStringList& watchableDirs)
{
    m_watchableDirs = watchableDirs;
    auto current = m_watcher.directories();
    if (!current.isEmpty()) {
        m_watcher.removePaths(current);
    }

    if (m_fileWatchingPaused) {
        return;
    }

    for (const auto& dir : m_watchableDirs) {
        if (QDir(dir).exists()) {
            m_watcher.addPath(dir);
        }
    }
}

void ResultsController::loadReportIntoViewer(const QString& filePath)
{
    // Use Rust's encoding-detecting file reader for reports that may contain mixed encodings.
    QString content;
    try {
        auto rustContent = classic::files::read_report_file(classic::toRustString(filePath));
        content = classic::toQString(rustContent);
    } catch (const rust::Error&) {
        m_markdownViewer->clear();
        m_metadata->clear();
        return;
    }

    m_markdownViewer->setMarkdownContent(content);

    QString date = QStringLiteral("Unknown");
    QString size = QStringLiteral("--");
    for (const auto& entry : m_entries) {
        if (entry.path == filePath) {
            if (!entry.displayTimestamp.isEmpty()) {
                date = entry.displayTimestamp;
            }
            if (!entry.displaySize.isEmpty()) {
                size = entry.displaySize;
            }
            break;
        }
    }
    m_metadata->setMetadata(date, size);
}

void ResultsController::resumeFileWatching()
{
    if (!m_fileWatchingPaused) {
        return;
    }

    m_fileWatchingPaused = false;
    for (const auto& dir : m_watchableDirs) {
        if (QDir(dir).exists()) {
            m_watcher.addPath(dir);
        }
    }
}

bool ResultsController::openFolderInFileBrowser(const QString& folderPath)
{
    return QDesktopServices::openUrl(QUrl::fromLocalFile(folderPath));
}

bool ResultsController::startDetachedProcess(const QString& program, const QStringList& arguments,
                                             const QString& nativeArguments)
{
    QProcess process;
    process.setProgram(program);
    process.setArguments(arguments);
#ifdef Q_OS_WIN
    if (!nativeArguments.isEmpty()) {
        process.setNativeArguments(nativeArguments);
    }
#else
    Q_UNUSED(nativeArguments);
#endif
    return process.startDetached();
}

bool ResultsController::revealFileInFileBrowser(const QString& filePath)
{
#ifdef Q_OS_WIN
    const QString nativePath = QDir::toNativeSeparators(QDir::cleanPath(filePath));
    const QString nativeArguments = QStringLiteral("/select,\"%1\"").arg(nativePath);
    return startDetachedProcess(QStringLiteral("explorer.exe"), {}, nativeArguments);
#else
    const QFileInfo info(filePath);
    return QDesktopServices::openUrl(QUrl::fromLocalFile(info.absolutePath()));
#endif
}
