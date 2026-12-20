#include "widgets/reportlistwidget.h"

#include <QFileInfo>
#include <QHBoxLayout>
#include <QVBoxLayout>

namespace {

const QString kNewReportMarker = QStringLiteral(" ✨");

} // namespace

// ── Construction ───────────────────────────────────────────────────

ReportListWidget::ReportListWidget(QWidget* parent)
    : QWidget(parent)
{
    setupUi();
}

// ── UI Setup ───────────────────────────────────────────────────────

void ReportListWidget::setupUi()
{
    auto* mainLayout = new QVBoxLayout(this);
    mainLayout->setContentsMargins(0, 0, 0, 0);
    mainLayout->setSpacing(8);

    // Search bar
    m_searchBar = new QLineEdit();
    m_searchBar->setPlaceholderText(QStringLiteral("Search reports..."));
    m_searchBar->setClearButtonEnabled(true);
    mainLayout->addWidget(m_searchBar);

    // Report list
    m_listWidget = new QListWidget();
    m_listWidget->setSelectionMode(QAbstractItemView::SingleSelection);
    mainLayout->addWidget(m_listWidget, 1);

    // Button bar
    {
        auto* btnLayout = new QHBoxLayout();
        btnLayout->setSpacing(8);

        m_btnRefresh = new QPushButton(QStringLiteral("Refresh"));
        m_btnDelete = new QPushButton(QStringLiteral("Delete"));
        m_btnOpenFolder = new QPushButton(QStringLiteral("Open Folder"));

        m_btnRefresh->setObjectName(QStringLiteral("reportListRefreshButton"));
        m_btnDelete->setObjectName(QStringLiteral("reportListDeleteButton"));
        m_btnOpenFolder->setObjectName(QStringLiteral("reportListOpenFolderButton"));

        btnLayout->addWidget(m_btnRefresh);
        btnLayout->addWidget(m_btnDelete);
        btnLayout->addWidget(m_btnOpenFolder);

        mainLayout->addLayout(btnLayout);
    }

    // Connections
    connect(m_searchBar, &QLineEdit::textChanged, this, &ReportListWidget::onSearchTextChanged);
    connect(m_listWidget, &QListWidget::itemSelectionChanged, this, &ReportListWidget::onItemSelectionChanged);
    connect(m_btnRefresh, &QPushButton::clicked, this, &ReportListWidget::refreshRequested);
    connect(m_btnDelete, &QPushButton::clicked, this, [this]() {
        QString path = currentReportPath();
        if (!path.isEmpty()) {
            emit deleteRequested(path);
        }
    });
    connect(m_btnOpenFolder, &QPushButton::clicked, this, [this]() { emit openFolderRequested(currentReportPath()); });
}

// ── Public interface ──────────────────────────────────────────────

void ReportListWidget::setReports(const QVector<ReportListEntry>& reports)
{
    // Preserve canonical newest-first ordering supplied by the Rust Autoscan Report Catalog.
    m_reports = reports;
    rebuildListItems(m_searchBar->text());
}

void ReportListWidget::markReportRead(const QString& path)
{
    for (auto& entry : m_reports) {
        if (entry.path == path) {
            entry.isNew = false;
            break;
        }
    }

    for (int i = 0; i < m_listWidget->count(); ++i) {
        auto* item = m_listWidget->item(i);
        if (item->data(Qt::UserRole).toString() == path) {
            for (const auto& entry : m_reports) {
                if (entry.path == path) {
                    applyItemPresentation(item, entry);
                    break;
                }
            }
            break;
        }
    }
}

void ReportListWidget::clearReports()
{
    m_reports.clear();
    m_listWidget->clear();
}

QString ReportListWidget::currentReportPath() const
{
    auto* item = m_listWidget->currentItem();
    if (!item) {
        return {};
    }
    return item->data(Qt::UserRole).toString();
}

// ── Private slots ─────────────────────────────────────────────────

void ReportListWidget::onSearchTextChanged(const QString& text)
{
    rebuildListItems(text);
}

void ReportListWidget::onItemSelectionChanged()
{
    QString path = currentReportPath();
    if (!path.isEmpty()) {
        emit reportSelected(path);
    }
}

// ── Helpers ───────────────────────────────────────────────────────

void ReportListWidget::applyItemPresentation(QListWidgetItem* item, const ReportListEntry& entry) const
{
    const QString filename = entry.filename.isEmpty() ? QFileInfo(entry.path).fileName() : entry.filename;

    QString tooltip;
    if (!entry.displayTimestamp.isEmpty()) {
        tooltip = QStringLiteral("Crash: ") + entry.displayTimestamp;
    }

    QFont font = item->font();
    if (entry.isNew) {
        item->setData(NewReportRole, true);
        font.setBold(true);
        item->setFont(font);
        item->setForeground(palette().highlight().color());
        item->setText(filename + kNewReportMarker);

        const QString newSuffix = QStringLiteral(" ✨ (new this session)");
        tooltip = tooltip.isEmpty() ? newSuffix.trimmed() : (tooltip + newSuffix);
    } else {
        item->setData(NewReportRole, false);
        font.setBold(false);
        item->setFont(font);
        item->setData(Qt::ForegroundRole, QVariant());
        item->setText(filename);
    }

    item->setToolTip(tooltip);
}

void ReportListWidget::rebuildListItems(const QString& filter)
{
    const QString selectedPath = currentReportPath();
    const bool blocked = m_listWidget->blockSignals(true);
    m_listWidget->clear();
    QListWidgetItem* selectedItem = nullptr;

    for (const auto& entry : m_reports) {
        const QString filename = entry.filename.isEmpty() ? QFileInfo(entry.path).fileName() : entry.filename;

        if (!filter.isEmpty() && !filename.contains(filter, Qt::CaseInsensitive)) {
            continue;
        }

        auto* item = new QListWidgetItem();
        item->setData(Qt::UserRole, entry.path);
        applyItemPresentation(item, entry);
        m_listWidget->addItem(item);

        if (!selectedPath.isEmpty() && entry.path == selectedPath) {
            selectedItem = item;
        }
    }

    if (selectedItem) {
        m_listWidget->setCurrentItem(selectedItem);
    }
    m_listWidget->blockSignals(blocked);
}
