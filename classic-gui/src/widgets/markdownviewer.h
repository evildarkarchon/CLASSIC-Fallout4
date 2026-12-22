#pragma once

#include <QLabel>
#include <QPushButton>
#include <QShortcut>
#include <QTextBrowser>
#include <QUrl>
#include <QWidget>
#include <functional>

class MarkdownViewer : public QWidget {
    Q_OBJECT

public:
    using LinkOpener = std::function<bool(const QUrl&)>;

    explicit MarkdownViewer(QWidget* parent = nullptr);

    void setMarkdownContent(const QString& markdown);
    void clear();
    void zoomIn();
    void zoomOut();
    void zoomReset();
    QString plainText() const;
    void setLinkOpener(LinkOpener opener);

signals:
    void copyAllRequested();
    void linkRejected(const QString& reason);

private:
    void setupUi();
    void applyZoom();
    void applyContentStylesheet();
    void handleAnchorClicked(const QUrl& url);

    QTextBrowser* m_browser = nullptr;
    QPushButton* m_btnCopyAll = nullptr;
    QPushButton* m_btnZoomIn = nullptr;
    QPushButton* m_btnZoomOut = nullptr;
    QPushButton* m_btnZoomReset = nullptr;
    QLabel* m_zoomLabel = nullptr;
    LinkOpener m_linkOpener;

    int m_zoomPercent = 100;
    static constexpr int kZoomMin = 80;
    static constexpr int kZoomMax = 200;
    static constexpr int kZoomStep = 10;
    static constexpr int kBasePointSize = 10; // ~13px at 96 DPI
};
