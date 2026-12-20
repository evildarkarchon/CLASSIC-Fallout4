#pragma once

#include <QLineEdit>
#include <QListWidget>
#include <QPushButton>
#include <QString>
#include <QVector>
#include <QWidget>

struct ReportListEntry {
    QString path;
    QString filename;
    QString displayTimestamp;
    QString displaySize;
    bool isNew = false;
};

class ReportListWidget : public QWidget {
    Q_OBJECT

public:
    explicit ReportListWidget(QWidget* parent = nullptr);

    static constexpr int NewReportRole = Qt::UserRole + 1;

    /// Displays canonical newest-first catalog entries in the exact order supplied by Rust.
    void setReports(const QVector<ReportListEntry>& reports);
    /// Clears the `NEW` visual badge on `path` in-place after the user selects/reads it.
    void markReportRead(const QString& path);
    void clearReports();
    QString currentReportPath() const;

signals:
    void reportSelected(const QString& filePath);
    void refreshRequested();
    void deleteRequested(const QString& filePath);
    void openFolderRequested(const QString& filePath);

private slots:
    void onSearchTextChanged(const QString& text);
    void onItemSelectionChanged();

private:
    void setupUi();
    void rebuildListItems(const QString& filter);
    void applyItemPresentation(QListWidgetItem* item, const ReportListEntry& entry) const;

    QLineEdit* m_searchBar = nullptr;
    QListWidget* m_listWidget = nullptr;
    QPushButton* m_btnRefresh = nullptr;
    QPushButton* m_btnDelete = nullptr;
    QPushButton* m_btnOpenFolder = nullptr;

    QVector<ReportListEntry> m_reports;
};
