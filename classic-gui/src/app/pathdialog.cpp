#include "pathdialog.h"
#include "core/rust_qt_bridge.h"

#include <QFileDialog>
#include <QHBoxLayout>
#include <QLabel>
#include <QPushButton>
#include <QVBoxLayout>

namespace {

QLabel* createDetectedBadge(const QString& objectName, bool visible)
{
    auto* badge = new QLabel(QStringLiteral("Detected"));
    badge->setObjectName(objectName);
    badge->setStyleSheet(QStringLiteral("QLabel {"
                                        " color: #4ec9b0;"
                                        " background-color: rgba(78, 201, 176, 0.14);"
                                        " border: 1px solid #4ec9b0;"
                                        " border-radius: 4px;"
                                        " padding: 1px 6px;"
                                        " font-size: 11px;"
                                        " font-weight: bold;"
                                        "}"));
    badge->setVisible(visible);
    return badge;
}

QLabel* createInlineErrorLabel(const QString& objectName)
{
    auto* label = new QLabel();
    label->setObjectName(objectName);
    label->setWordWrap(true);
    label->setStyleSheet(QStringLiteral("QLabel { color: #e57373; font-size: 11px; }"));
    label->setVisible(false);
    return label;
}

} // namespace

GameSetupIntakeDialog::GameSetupIntakeDialog(const classic::scangame::FirstRunGameSetupIntakePlanDto& plan,
                                             QWidget* parent)
    : QDialog(parent)
    , m_managedGame(classic::toQString(plan.managed_game).isEmpty() ? QStringLiteral("Fallout4")
                                                                    : classic::toQString(plan.managed_game))
    , m_xseName(classic::toQString(plan.xse_name))
    , m_xseLoaderName(classic::toQString(plan.xse_loader_name))
    , m_gameRootProposed(plan.game_root_proposed)
    , m_docsRootProposed(plan.docs_root_proposed)
{
    setWindowTitle(QStringLiteral("CLASSIC - Game Setup Intake"));
    setModal(true);
    setMinimumWidth(560);

    auto* mainLayout = new QVBoxLayout(this);
    mainLayout->setContentsMargins(16, 16, 16, 16);
    mainLayout->setSpacing(12);

    const QString gameDisplayName =
        classic::toQString(plan.game_display_name).isEmpty() ? m_managedGame : classic::toQString(plan.game_display_name);
    auto* headerLabel = new QLabel(
        QStringLiteral("Configure the %1 Game and Documents folders so FCX Mode, Backups, and Game Files scans can "
                       "locate your installation.")
            .arg(gameDisplayName));
    headerLabel->setObjectName(QStringLiteral("intakeHeaderLabel"));
    headerLabel->setWordWrap(true);
    mainLayout->addWidget(headerLabel);

    // ── Game Folder section ────────────────────────────────────────────
    auto* gameLabelRow = new QHBoxLayout();
    gameLabelRow->setSpacing(8);
    auto* gameLabel = new QLabel(QStringLiteral("Game Folder"));
    gameLabel->setProperty("class", QStringLiteral("fieldLabel"));
    gameLabelRow->addWidget(gameLabel);
    m_lblGameDetectedBadge = createDetectedBadge(QStringLiteral("gameDetectedBadge"), m_gameRootProposed);
    gameLabelRow->addWidget(m_lblGameDetectedBadge);
    gameLabelRow->addStretch();
    mainLayout->addLayout(gameLabelRow);

    auto* gameRowLayout = new QHBoxLayout();
    gameRowLayout->setSpacing(8);
    m_editGamePath = new QLineEdit();
    m_editGamePath->setObjectName(QStringLiteral("gameFolderEdit"));
    m_editGamePath->setPlaceholderText(QStringLiteral("Select your game installation folder..."));
    m_editGamePath->setText(classic::toQString(plan.game_root_input));
    gameRowLayout->addWidget(m_editGamePath);

    auto* btnBrowseGame = new QPushButton(QStringLiteral("Browse..."));
    btnBrowseGame->setObjectName(QStringLiteral("browseGameButton"));
    btnBrowseGame->setFixedWidth(90);
    connect(btnBrowseGame, &QPushButton::clicked, this, &GameSetupIntakeDialog::onBrowseGamePath);
    gameRowLayout->addWidget(btnBrowseGame);
    mainLayout->addLayout(gameRowLayout);

    m_lblGameError = createInlineErrorLabel(QStringLiteral("gameFolderError"));
    mainLayout->addWidget(m_lblGameError);

    m_lblXseStatus = new QLabel();
    m_lblXseStatus->setObjectName(QStringLiteral("xseLoaderStatus"));
    m_lblXseStatus->setWordWrap(true);
    mainLayout->addWidget(m_lblXseStatus);

    // ── Documents Folder section ───────────────────────────────────────
    auto* docsLabelRow = new QHBoxLayout();
    docsLabelRow->setSpacing(8);
    auto* docsLabel = new QLabel(QStringLiteral("Documents Folder"));
    docsLabel->setProperty("class", QStringLiteral("fieldLabel"));
    docsLabelRow->addWidget(docsLabel);
    m_lblDocsDetectedBadge = createDetectedBadge(QStringLiteral("docsDetectedBadge"), m_docsRootProposed);
    docsLabelRow->addWidget(m_lblDocsDetectedBadge);
    docsLabelRow->addStretch();
    mainLayout->addLayout(docsLabelRow);

    auto* docsRowLayout = new QHBoxLayout();
    docsRowLayout->setSpacing(8);
    m_editDocsPath = new QLineEdit();
    m_editDocsPath->setObjectName(QStringLiteral("docsFolderEdit"));
    m_editDocsPath->setPlaceholderText(QStringLiteral("Select your Documents / INI folder (My Games)..."));
    m_editDocsPath->setText(classic::toQString(plan.docs_root_input));
    docsRowLayout->addWidget(m_editDocsPath);

    auto* btnBrowseDocs = new QPushButton(QStringLiteral("Browse..."));
    btnBrowseDocs->setObjectName(QStringLiteral("browseDocsButton"));
    btnBrowseDocs->setFixedWidth(90);
    connect(btnBrowseDocs, &QPushButton::clicked, this, &GameSetupIntakeDialog::onBrowseDocsPath);
    docsRowLayout->addWidget(btnBrowseDocs);
    mainLayout->addLayout(docsRowLayout);

    m_lblDocsError = createInlineErrorLabel(QStringLiteral("docsFolderError"));
    mainLayout->addWidget(m_lblDocsError);

    mainLayout->addStretch();

    // ── Action buttons: [Skip for Now] [Save Setup Paths] ──────────────
    auto* btnRow = new QHBoxLayout();
    btnRow->addStretch();

    m_btnSkip = new QPushButton(QStringLiteral("Skip for Now"));
    m_btnSkip->setObjectName(QStringLiteral("skipButton"));
    connect(m_btnSkip, &QPushButton::clicked, this, &QDialog::reject);
    btnRow->addWidget(m_btnSkip);

    m_btnSave = new QPushButton(QStringLiteral("Save Setup Paths"));
    m_btnSave->setObjectName(QStringLiteral("saveButton"));
    m_btnSave->setDefault(true);
    connect(m_btnSave, &QPushButton::clicked, this, &GameSetupIntakeDialog::validateAndAccept);
    btnRow->addWidget(m_btnSave);

    mainLayout->addLayout(btnRow);

    // Apply initial validation state from Rust core's single-pass plan before wiring live edits,
    // so construction preserves Detected badges and avoids redundant FFI calls.
    applyValidationState(m_xseLoaderName, plan.xse_loader_found, classic::toQString(plan.game_root_error),
                         classic::toQString(plan.docs_root_error));

    connect(m_editGamePath, &QLineEdit::textChanged, this, &GameSetupIntakeDialog::onGamePathEdited);
    connect(m_editDocsPath, &QLineEdit::textChanged, this, &GameSetupIntakeDialog::onDocsPathEdited);
}

QString GameSetupIntakeDialog::gamePath() const
{
    return m_editGamePath ? m_editGamePath->text().trimmed() : QString();
}

QString GameSetupIntakeDialog::docsPath() const
{
    return m_editDocsPath ? m_editDocsPath->text().trimmed() : QString();
}

bool GameSetupIntakeDialog::canSave() const
{
    return m_canSave;
}

QString GameSetupIntakeDialog::selectFolder(const QString& caption, const QString& currentDir)
{
    return QFileDialog::getExistingDirectory(this, caption, currentDir);
}

void GameSetupIntakeDialog::onBrowseGamePath()
{
    const QString dir = selectFolder(QStringLiteral("Select Game Installation Folder"), gamePath());
    if (!dir.isEmpty()) {
        m_editGamePath->setText(dir);
    }
}

void GameSetupIntakeDialog::onBrowseDocsPath()
{
    const QString dir = selectFolder(QStringLiteral("Select Documents / INI Folder"), docsPath());
    if (!dir.isEmpty()) {
        m_editDocsPath->setText(dir);
    }
}

void GameSetupIntakeDialog::onGamePathEdited()
{
    m_gameRootProposed = false;
    if (m_lblGameDetectedBadge) {
        m_lblGameDetectedBadge->setVisible(false);
    }
    revalidate();
}

void GameSetupIntakeDialog::onDocsPathEdited()
{
    m_docsRootProposed = false;
    if (m_lblDocsDetectedBadge) {
        m_lblDocsDetectedBadge->setVisible(false);
    }
    revalidate();
}

void GameSetupIntakeDialog::applyValidationState(const QString& xseLoaderName, bool xseLoaderFound,
                                                 const QString& gameError, const QString& docsError)
{
    if (!xseLoaderName.isEmpty()) {
        m_xseLoaderName = xseLoaderName;
    }

    if (m_lblGameError) {
        m_lblGameError->setText(gameError);
        m_lblGameError->setVisible(!gameError.isEmpty());
    }

    if (m_lblDocsError) {
        m_lblDocsError->setText(docsError);
        m_lblDocsError->setVisible(!docsError.isEmpty());
    }

    if (m_lblXseStatus) {
        const QString loaderDisplay = m_xseName.isEmpty()
                                          ? m_xseLoaderName
                                          : QStringLiteral("%1 (%2)").arg(m_xseLoaderName, m_xseName);
        if (loaderDisplay.isEmpty()) {
            m_lblXseStatus->setVisible(false);
        } else {
            m_lblXseStatus->setVisible(true);
            if (xseLoaderFound) {
                m_lblXseStatus->setText(
                    QStringLiteral("Expected XSE loader: %1 — found in selected folder").arg(loaderDisplay));
                m_lblXseStatus->setStyleSheet(QStringLiteral("QLabel { color: #4ec9b0; font-size: 11px; }"));
            } else {
                m_lblXseStatus->setText(QStringLiteral("Expected XSE loader: %1").arg(loaderDisplay));
                m_lblXseStatus->setStyleSheet(QStringLiteral("QLabel { color: #9e9e9e; font-size: 11px; }"));
            }
        }
    }

    m_canSave = gameError.isEmpty() && docsError.isEmpty() && !gamePath().isEmpty() && !docsPath().isEmpty();
    if (m_btnSave) {
        m_btnSave->setEnabled(m_canSave);
    }
}

void GameSetupIntakeDialog::revalidate()
{
    const QString gameInput = gamePath();
    const QString docsInput = docsPath();
    const auto validation = classic::scangame::validate_game_setup_paths(
        classic::toRustString(m_managedGame), true, classic::toRustString(gameInput), true,
        classic::toRustString(docsInput));

    applyValidationState(classic::toQString(validation.xse_loader_name), validation.xse_loader_found,
                         classic::toQString(validation.game_root_error),
                         classic::toQString(validation.docs_root_error));
}

void GameSetupIntakeDialog::validateAndAccept()
{
    revalidate();
    if (!m_canSave) {
        return;
    }
    accept();
}
