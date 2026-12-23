#pragma once

#include <QDialog>
#include <QLabel>
#include <QLineEdit>
#include <QPushButton>

#include "classic_cxx_bridge/scangame.h"

/// Unified first-run Game Setup Intake dialog driven by Rust core's
/// `classic::scangame::plan_first_run_game_setup_intake`.
///
/// Displays both Game Folder and Documents Folder pre-filled from core's
/// `proposed -> resolved -> saved` plan with human-facing labels, `Detected`
/// badges for proposed paths, live XSE loader status, and inline validation
/// through `classic::scangame::validate_game_setup_paths`. Both fields must
/// pass validation before `Save Setup Paths` is enabled; `Skip for Now` or
/// cancelling leaves User Settings unchanged.
class GameSetupIntakeDialog : public QDialog {
    Q_OBJECT

public:
    /// Construct the unified dialog from the core-planned first-run intake DTO.
    explicit GameSetupIntakeDialog(const classic::scangame::FirstRunGameSetupIntakePlanDto& plan,
                                   QWidget* parent = nullptr);

    /// Returns the trimmed Game Folder path entered in the dialog.
    QString gamePath() const;

    /// Returns the trimmed Documents Folder path entered in the dialog.
    QString docsPath() const;

    /// Returns true when both folders currently pass core path validation.
    bool canSave() const;

protected:
    /// Virtual folder-picker seam allowing headless behavior tests to return
    /// deterministic directories without opening a native modal file dialog.
    virtual QString selectFolder(const QString& caption, const QString& currentDir);

private slots:
    void onBrowseGamePath();
    void onBrowseDocsPath();
    void onGamePathEdited();
    void onDocsPathEdited();
    void validateAndAccept();

private:
    void applyValidationState(const QString& xseLoaderName, bool xseLoaderFound, const QString& gameError,
                              const QString& docsError);
    void revalidate();

    QString m_managedGame;
    QString m_xseName;
    QString m_xseLoaderName;
    bool m_gameRootProposed = false;
    bool m_docsRootProposed = false;
    bool m_canSave = false;

    QLabel* m_lblGameDetectedBadge = nullptr;
    QLineEdit* m_editGamePath = nullptr;
    QLabel* m_lblGameError = nullptr;
    QLabel* m_lblXseStatus = nullptr;

    QLabel* m_lblDocsDetectedBadge = nullptr;
    QLineEdit* m_editDocsPath = nullptr;
    QLabel* m_lblDocsError = nullptr;

    QPushButton* m_btnSkip = nullptr;
    QPushButton* m_btnSave = nullptr;
};
