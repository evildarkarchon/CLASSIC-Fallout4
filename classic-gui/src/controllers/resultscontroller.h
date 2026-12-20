#pragma once

#include <QFileSystemWatcher>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVector>

#include "classic_cxx_bridge/files.h"
#include "rust/cxx.h"
#include "widgets/reportlistwidget.h"

class SignalHub;
class QTabWidget;
class MarkdownViewer;
class ReportMetadataWidget;

class ResultsController : public QObject {
    Q_OBJECT

public:
    explicit ResultsController(SignalHub* signalHub, QTabWidget* tabWidget, ReportListWidget* reportList,
                               MarkdownViewer* markdownViewer, ReportMetadataWidget* metadata,
                               QObject* parent = nullptr);

    void setReportDirectories(const QStringList& dirPaths, const QString& primaryDir = QString());
    void setAutoSwitchToResults(bool enabled);
    void refreshReports();

private slots:
    void onReportSelected(const QString& filePath);
    void onDeleteReport(const QString& filePath);
    void onOpenFolder(const QString& filePath);
    void onCopyAll();
    void onScanStarted();
    void onScanCompleted();
    void onScanError(const QString& message);
    void onDirectoryChanged();

private:
    void syncWatcherDirectories(const QStringList& watchableDirs);
    void loadReportIntoViewer(const QString& filePath);
    void resumeFileWatching();
    virtual bool openFolderInFileBrowser(const QString& folderPath);
    virtual bool revealFileInFileBrowser(const QString& filePath);
    virtual bool startDetachedProcess(const QString& program, const QStringList& arguments = {},
                                      const QString& nativeArguments = QString());

    SignalHub* m_signalHub = nullptr;
    QTabWidget* m_tabWidget = nullptr;
    ReportListWidget* m_reportList = nullptr;
    MarkdownViewer* m_markdownViewer = nullptr;
    ReportMetadataWidget* m_metadata = nullptr;
    QFileSystemWatcher m_watcher;

    rust::Box<classic::files::CxxReportCatalog> m_catalog;
    QVector<ReportListEntry> m_entries;
    QStringList m_watchableDirs;
    QString m_primaryReportDir;
    QString m_fallbackReportDir;
    bool m_hasConfiguredDirs = false;
    bool m_autoSwitchToResults = true;
    bool m_fileWatchingPaused = false;
    static constexpr int kResultsTabIndex = 3;
};
