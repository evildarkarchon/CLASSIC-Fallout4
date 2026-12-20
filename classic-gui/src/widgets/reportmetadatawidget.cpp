#include "widgets/reportmetadatawidget.h"

#include <QHBoxLayout>

// ── Construction ───────────────────────────────────────────────────

ReportMetadataWidget::ReportMetadataWidget(QWidget* parent)
    : QWidget(parent)
{
    setupUi();
}

// ── UI Setup ───────────────────────────────────────────────────────

void ReportMetadataWidget::setupUi()
{
    auto* layout = new QHBoxLayout(this);
    layout->setContentsMargins(12, 6, 12, 6);
    layout->setSpacing(24);

    // Common label styling: semi-bold key, normal value
    auto makeField = [&](const QString& prefix) -> QLabel* {
        auto* label = new QLabel(prefix + QStringLiteral(" --"));
        label->setTextFormat(Qt::RichText);
        layout->addWidget(label);
        return label;
    };

    m_dateLabel = makeField(QStringLiteral("Date:"));
    m_sizeLabel = makeField(QStringLiteral("Size:"));

    layout->addStretch();
}

// ── Public interface ──────────────────────────────────────────────

void ReportMetadataWidget::setMetadata(const QString& date, const QString& fileSize)
{
    m_dateLabel->setText(QStringLiteral("<b>Date:</b> ") + date);
    m_sizeLabel->setText(QStringLiteral("<b>Size:</b> ") + fileSize);
}

void ReportMetadataWidget::clear()
{
    m_dateLabel->setText(QStringLiteral("<b>Date:</b> --"));
    m_sizeLabel->setText(QStringLiteral("<b>Size:</b> --"));
}
