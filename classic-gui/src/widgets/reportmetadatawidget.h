#pragma once

#include <QLabel>
#include <QString>
#include <QWidget>

class ReportMetadataWidget : public QWidget {
    Q_OBJECT

public:
    explicit ReportMetadataWidget(QWidget* parent = nullptr);

    void setMetadata(const QString& date, const QString& fileSize);
    void clear();

private:
    void setupUi();

    QLabel* m_dateLabel = nullptr;
    QLabel* m_sizeLabel = nullptr;
};
