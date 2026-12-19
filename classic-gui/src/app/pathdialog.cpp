#include "pathdialog.h"
#include "core/rust_qt_bridge.h"

#include <QDir>
#include <QFileDialog>
#include <QHBoxLayout>
#include <QLabel>
#include <QMessageBox>
#include <QPushButton>
#include <QVBoxLayout>

#include "classic_cxx_bridge/scangame.h"

ManualPathDialog::ManualPathDialog(bool needsGamePath, bool needsDocsPath, const QString& managedGame,
                                   const QString& xseLoaderName, QWidget* parent)
    : QDialog(parent)
    , m_needsGamePath(needsGamePath)
    , m_needsDocsPath(needsDocsPath)
    , m_managedGame(managedGame.isEmpty() ? QStringLiteral("Fallout4") : managedGame)
{
    setWindowTitle(QStringLiteral("CLASSIC - Path Setup"));
    setModal(true);
    setMinimumWidth(500);

    auto* mainLayout = new QVBoxLayout(this);
    mainLayout->setContentsMargins(16, 16, 16, 16);
    mainLayout->setSpacing(12);

    // Explanation header
    auto* headerLabel = new QLabel(QStringLiteral("CLASSIC could not automatically detect some required paths.\n"
                                                  "Please provide the following:"));
    headerLabel->setWordWrap(true);
    mainLayout->addWidget(headerLabel);

    // Game folder path row (only shown if needed)
    if (needsGamePath) {
        auto* label = new QLabel(QStringLiteral("Game Folder Path:"));
        label->setProperty("class", QStringLiteral("fieldLabel"));
        mainLayout->addWidget(label);

        if (!xseLoaderName.isEmpty()) {
            auto* xseHint = new QLabel(QStringLiteral("The game folder should contain: %1").arg(xseLoaderName));
            xseHint->setProperty("class", QStringLiteral("hintLabel"));
            mainLayout->addWidget(xseHint);
        }

        auto* rowLayout = new QHBoxLayout();
        m_editGamePath = new QLineEdit();
        m_editGamePath->setPlaceholderText(
            QStringLiteral("e.g. C:/Games/Steam/steamapps/common/Fallout 4"));
        rowLayout->addWidget(m_editGamePath);

        auto* btnBrowse = new QPushButton(QStringLiteral("Browse"));
        btnBrowse->setFixedWidth(80);
        connect(btnBrowse, &QPushButton::clicked, this, &ManualPathDialog::onBrowseGamePath);
        rowLayout->addWidget(btnBrowse);

        mainLayout->addLayout(rowLayout);
    }

    // Documents/INI path row (only shown if needed)
    if (needsDocsPath) {
        auto* label = new QLabel(QStringLiteral("Documents / INI Folder Path:"));
        label->setProperty("class", QStringLiteral("fieldLabel"));
        mainLayout->addWidget(label);

        auto* rowLayout = new QHBoxLayout();
        m_editDocsPath = new QLineEdit();
        m_editDocsPath->setPlaceholderText(QStringLiteral("e.g. C:/Users/You/Documents/My Games/Fallout4"));
        rowLayout->addWidget(m_editDocsPath);

        auto* btnBrowse = new QPushButton(QStringLiteral("Browse"));
        btnBrowse->setFixedWidth(80);
        connect(btnBrowse, &QPushButton::clicked, this, &ManualPathDialog::onBrowseDocsPath);
        rowLayout->addWidget(btnBrowse);

        mainLayout->addLayout(rowLayout);
    }

    mainLayout->addStretch();

    // Button row: [Cancel] [OK]
    auto* btnRow = new QHBoxLayout();
    btnRow->addStretch();

    auto* btnCancel = new QPushButton(QStringLiteral("Cancel"));
    connect(btnCancel, &QPushButton::clicked, this, &QDialog::reject);
    btnRow->addWidget(btnCancel);

    auto* btnOk = new QPushButton(QStringLiteral("OK"));
    btnOk->setDefault(true);
    connect(btnOk, &QPushButton::clicked, this, &ManualPathDialog::validateAndAccept);
    btnRow->addWidget(btnOk);

    mainLayout->addLayout(btnRow);
}

QString ManualPathDialog::gamePath() const
{
    return m_editGamePath ? m_editGamePath->text().trimmed() : QString();
}

QString ManualPathDialog::docsPath() const
{
    return m_editDocsPath ? m_editDocsPath->text().trimmed() : QString();
}

void ManualPathDialog::onBrowseGamePath()
{
    QString dir = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Game Folder"), m_editGamePath->text());
    if (!dir.isEmpty()) {
        m_editGamePath->setText(dir);
    }
}

void ManualPathDialog::onBrowseDocsPath()
{
    QString dir = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Documents / INI Folder"),
                                                    m_editDocsPath->text());
    if (!dir.isEmpty()) {
        m_editDocsPath->setText(dir);
    }
}

void ManualPathDialog::validateAndAccept()
{
    const QString gameInput = m_needsGamePath && m_editGamePath ? m_editGamePath->text().trimmed() : QString();
    const QString docsInput = m_needsDocsPath && m_editDocsPath ? m_editDocsPath->text().trimmed() : QString();

    const auto validation = classic::scangame::validate_game_setup_paths(
        classic::toRustString(m_managedGame), m_needsGamePath, classic::toRustString(gameInput), m_needsDocsPath,
        classic::toRustString(docsInput));

    if (!validation.game_root_error.empty()) {
        QMessageBox::warning(this, QStringLiteral("Invalid Game Folder"),
                             classic::toQString(validation.game_root_error));
        return;
    }

    if (!validation.docs_root_error.empty()) {
        QMessageBox::warning(this, QStringLiteral("Invalid Documents / INI Folder"),
                             classic::toQString(validation.docs_root_error));
        return;
    }

    accept();
}
