#include "widgets/markdownviewer.h"

#include <QApplication>
#include <QClipboard>
#include <QCoreApplication>
#include <QDesktopServices>
#include <QFile>
#include <QFont>
#include <QHBoxLayout>
#include <QKeySequence>
#include <QShortcut>
#include <QTextStream>
#include <QTimer>
#include <QUrl>
#include <QVBoxLayout>
#include <utility>

#include "classic_cxx_bridge/links.h"
#include "classic_cxx_bridge/markdown.h"
#include "classic_cxx_bridge/message.h"
#include "core/rust_qt_bridge.h"
#include "rust/cxx.h"

// ── Construction ───────────────────────────────────────────────────

MarkdownViewer::MarkdownViewer(QWidget* parent)
    : QWidget(parent)
    , m_linkOpener([](const QUrl& url) { return QDesktopServices::openUrl(url); })
{
    setupUi();
    applyContentStylesheet();
}

// ── UI Setup ───────────────────────────────────────────────────────

void MarkdownViewer::setupUi()
{
    auto* mainLayout = new QVBoxLayout(this);
    mainLayout->setContentsMargins(0, 0, 0, 0);
    mainLayout->setSpacing(8);

    // Toolbar
    {
        auto* toolbar = new QHBoxLayout();
        // Match the metadata bar horizontal insets so controls line up visually.
        toolbar->setContentsMargins(12, 0, 12, 0);
        toolbar->setSpacing(8);

        m_btnCopyAll = new QPushButton(QStringLiteral("Copy All"));
        toolbar->addWidget(m_btnCopyAll);

        toolbar->addStretch();

        m_btnZoomOut = new QPushButton(QStringLiteral("-"));
        m_btnZoomOut->setMinimumWidth(44);
        toolbar->addWidget(m_btnZoomOut);

        m_zoomLabel = new QLabel(QStringLiteral("100%"));
        m_zoomLabel->setFixedWidth(48);
        m_zoomLabel->setAlignment(Qt::AlignCenter);
        toolbar->addWidget(m_zoomLabel);

        m_btnZoomIn = new QPushButton(QStringLiteral("+"));
        m_btnZoomIn->setMinimumWidth(44);
        toolbar->addWidget(m_btnZoomIn);

        m_btnZoomReset = new QPushButton(QStringLiteral("Reset"));
        m_btnZoomReset->setMinimumWidth(80);
        toolbar->addWidget(m_btnZoomReset);

        mainLayout->addLayout(toolbar);
    }

    // Text browser
    m_browser = new QTextBrowser();
    m_browser->setReadOnly(true);
    m_browser->setOpenLinks(false);
    m_browser->setOpenExternalLinks(false);
    mainLayout->addWidget(m_browser, 1);

    connect(m_browser, &QTextBrowser::anchorClicked, this, &MarkdownViewer::handleAnchorClicked);

    // Button connections
    connect(m_btnCopyAll, &QPushButton::clicked, this, [this]() {
        QApplication::clipboard()->setText(m_browser->toPlainText());
        m_btnCopyAll->setText(QStringLiteral("Copied!"));
        // Reset label after a short delay
        QTimer::singleShot(1500, this, [this]() { m_btnCopyAll->setText(QStringLiteral("Copy All")); });
        emit copyAllRequested();
    });
    connect(m_btnZoomIn, &QPushButton::clicked, this, &MarkdownViewer::zoomIn);
    connect(m_btnZoomOut, &QPushButton::clicked, this, &MarkdownViewer::zoomOut);
    connect(m_btnZoomReset, &QPushButton::clicked, this, &MarkdownViewer::zoomReset);

    // Keyboard shortcuts
    auto* scZoomIn = new QShortcut(QKeySequence(QStringLiteral("Ctrl+=")), this);
    connect(scZoomIn, &QShortcut::activated, this, &MarkdownViewer::zoomIn);

    auto* scZoomOut = new QShortcut(QKeySequence(QStringLiteral("Ctrl+-")), this);
    connect(scZoomOut, &QShortcut::activated, this, &MarkdownViewer::zoomOut);

    auto* scZoomReset = new QShortcut(QKeySequence(QStringLiteral("Ctrl+0")), this);
    connect(scZoomReset, &QShortcut::activated, this, &MarkdownViewer::zoomReset);
}

void MarkdownViewer::applyContentStylesheet()
{
    // CSS for QTextBrowser document matching PRD section 2.8 dark theme.
    // This is applied as the document's default stylesheet, separate from
    // the application-wide QSS theme.
    // Load from external file; fall back to built-in CSS if not found.
    QString css;
    const QString appDir = QCoreApplication::applicationDirPath();
    for (const auto& candidate : {appDir + QStringLiteral("/styles/markdownviewer_content.css"),
                                  appDir + QStringLiteral("/../src/styles/markdownviewer_content.css")}) {
        QFile file(candidate);
        if (file.open(QFile::ReadOnly | QFile::Text)) {
            QTextStream stream(&file);
            css = stream.readAll();
            break;
        }
    }

    if (css.isEmpty()) {
        css = QStringLiteral("body { font-family: 'Inter', 'Segoe UI Variable', 'Segoe UI', sans-serif; font-size: "
                             "13px; color: #e0e0e0; }"
                             "h1 { font-size: 22px; font-weight: bold; color: #e0e0e0; }"
                             "h2 { font-size: 18px; font-weight: bold; color: #e0e0e0; }"
                             "h3 { font-size: 15px; font-weight: bold; color: #e0e0e0; }"
                             "code { font-family: 'Consolas'; font-size: 12px;"
                             "       background-color: #2a2a2e; border-radius: 3px; padding: 2px 4px; }"
                             "pre  { font-family: 'Consolas'; font-size: 12px;"
                             "       background-color: #2a2a2e; border-radius: 4px; padding: 8px; }"
                             "hr   { border: none; border-top: 1px solid #555555; }"
                             "blockquote { border-left: 3px solid #555555; font-style: italic;"
                             "             padding-left: 8px; margin-left: 0; }"
                             "a    { color: #5599dd; }");
    }

    m_browser->document()->setDefaultStyleSheet(css);
}

// ── Public interface ──────────────────────────────────────────────

void MarkdownViewer::setMarkdownContent(const QString& markdown)
{
    try {
        auto rustMarkdown = classic::toRustString(markdown);
        auto html = classic::markdown::markdown_to_html(rustMarkdown);
        m_browser->setHtml(classic::toQString(html));
    } catch (const rust::Error&) {
        // Fallback: show raw markdown if conversion fails
        m_browser->setPlainText(markdown);
    }
}

void MarkdownViewer::clear()
{
    m_browser->clear();
}

void MarkdownViewer::zoomIn()
{
    if (m_zoomPercent < kZoomMax) {
        m_zoomPercent += kZoomStep;
        applyZoom();
    }
}

void MarkdownViewer::zoomOut()
{
    if (m_zoomPercent > kZoomMin) {
        m_zoomPercent -= kZoomStep;
        applyZoom();
    }
}

void MarkdownViewer::zoomReset()
{
    m_zoomPercent = 100;
    applyZoom();
}

QString MarkdownViewer::plainText() const
{
    return m_browser->toPlainText();
}

void MarkdownViewer::setLinkOpener(LinkOpener opener)
{
    m_linkOpener = opener ? std::move(opener) : [](const QUrl& url) { return QDesktopServices::openUrl(url); };
}

// ── Helpers ───────────────────────────────────────────────────────

void MarkdownViewer::handleAnchorClicked(const QUrl& url)
{
    const auto classified = classic::links::classify_safe_link(classic::toRustString(url.toString(QUrl::FullyEncoded)));
    switch (classified.kind) {
    case classic::links::SafeLinkKind::Https: {
        const QUrl target(classic::toQString(classified.target));
        m_linkOpener(target);
        break;
    }
    case classic::links::SafeLinkKind::File: {
        const QUrl target = QUrl::fromLocalFile(classic::toQString(classified.target));
        m_linkOpener(target);
        break;
    }
    case classic::links::SafeLinkKind::Rejected:
    default: {
        const QString reason = classic::toQString(classified.error);
        classic::message::log_warning(classic::toRustString(reason));
        emit linkRejected(reason);
        break;
    }
    }
}

void MarkdownViewer::applyZoom()
{
    // Scale the base font size by zoom percentage
    auto font = m_browser->font();
    int scaledSize = kBasePointSize * m_zoomPercent / 100;
    if (scaledSize < 1) {
        scaledSize = 1;
    }
    font.setPointSize(scaledSize);
    m_browser->setFont(font);

    m_zoomLabel->setText(QString::number(m_zoomPercent) + QStringLiteral("%"));
}
