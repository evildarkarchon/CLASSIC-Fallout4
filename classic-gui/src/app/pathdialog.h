#pragma once

#include <QDialog>
#include <QLineEdit>

/// First-run dialog shown when game or documents paths are not detected.
///
/// Uses the typed Game Setup Intake result to determine which paths are missing
/// and displays the active game's XSE loader filename supplied by Rust. OK
/// validates both fields through `classic::scangame::validate_game_setup_paths`
/// and returns selected paths to the caller for an explicit typed commit.
class ManualPathDialog : public QDialog {
    Q_OBJECT

public:
    /// Construct the dialog for the active game.
    explicit ManualPathDialog(bool needsGamePath, bool needsDocsPath, const QString& managedGame,
                              const QString& xseLoaderName, QWidget* parent = nullptr);

    /// Returns the user-entered game folder path (empty if not needed).
    QString gamePath() const;

    /// Returns the user-entered documents/INI path (empty if not needed).
    QString docsPath() const;

private slots:
    void onBrowseGamePath();
    void onBrowseDocsPath();
    void validateAndAccept();

private:
    bool m_needsGamePath = false;
    bool m_needsDocsPath = false;
    QString m_managedGame;
    QLineEdit* m_editGamePath = nullptr;
    QLineEdit* m_editDocsPath = nullptr;
};
