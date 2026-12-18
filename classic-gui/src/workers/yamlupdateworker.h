#pragma once

#include <QMetaType>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVector>

/// One approved YAML Data file `(name, sha256)` entry bound to a
/// `YamlDataUpdateApproval`.
struct YamlApprovedFile {
    QString name;
    QString sha256;
};

/// Review-bound approval captured from `check_yaml_data_updates` and passed
/// back verbatim to `apply_yaml_data_updates`.
struct YamlDataUpdateApproval {
    QString releaseTag;
    QVector<YamlApprovedFile> files;

    bool isEmpty() const { return releaseTag.isEmpty() || files.isEmpty(); }
    void clear()
    {
        releaseTag.clear();
        files.clear();
    }
};

/// Core-owned confirmation prompt Display Content for YAML Data Apply and
/// Rollback prompts.
struct YamlOperationConfirmation {
    QString title;
    QString summary;
    QStringList detailLines;

    bool isEmpty() const { return title.isEmpty() && summary.isEmpty() && detailLines.isEmpty(); }
    void clear()
    {
        title.clear();
        summary.clear();
        detailLines.clear();
    }
};

/// Flat, Qt-native Display Content projection of `classic::update::YamlDataCheckDto`.
/// Produced on the worker thread and consumed on the UI thread via `checkFinished`.
struct YamlCheckResult {
    /// Frozen `YamlCheckOutcome` Vocabulary Token:
    /// `"disabled"`, `"up_to_date"`, `"update_available"`, `"unknown"`, or `"failed"`.
    QString outcome;
    /// Frozen `UpdateDisplaySeverity` Vocabulary Token:
    /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
    QString severity;
    QString headline;
    QStringList detailLines;
    QStringList compatibleFiles;
    QStringList incompatibleFiles;
    QString upgradeNotice;
    bool canApply = false;
    YamlDataUpdateApproval approval;
    YamlOperationConfirmation applyConfirmation;
};

/// Flat, Qt-native Display Content projection of `classic::update::YamlDataApplyDto`.
struct YamlApplyResult {
    /// Frozen `YamlApplyOutcome` Vocabulary Token:
    /// `"installed"`, `"partial_failure"`, `"failed"`, `"no_changes"`,
    /// `"disabled"`, or `"stale_approval"`.
    QString outcome;
    /// Frozen `UpdateDisplaySeverity` Vocabulary Token:
    /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
    QString severity;
    QString headline;
    QStringList detailLines;
    QStringList installedLines;
    QStringList failedLines;
    bool requiresRecheck = false;
};

/// Flat, Qt-native Display Content projection of `classic::update::YamlDataRollbackDto`.
struct YamlRollbackResult {
    /// Frozen `YamlRollbackOutcome` Vocabulary Token:
    /// `"rolled_back"`, `"partial_failure"`, `"no_previous_version"`, or `"failed"`.
    QString outcome;
    /// Frozen `UpdateDisplaySeverity` Vocabulary Token:
    /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
    QString severity;
    QString headline;
    QStringList detailLines;
};

Q_DECLARE_METATYPE(YamlApprovedFile)
Q_DECLARE_METATYPE(YamlDataUpdateApproval)
Q_DECLARE_METATYPE(YamlOperationConfirmation)
Q_DECLARE_METATYPE(YamlCheckResult)
Q_DECLARE_METATYPE(YamlApplyResult)
Q_DECLARE_METATYPE(YamlRollbackResult)

/// Background worker that runs the first-party YAML Data Update Channel bridge
/// calls off the Qt UI thread.
///
/// The worker projects core-owned Display Content and frozen Vocabulary Tokens
/// directly into Qt-native value types so UI code never includes CXX bridge
/// headers, duplicates update prose, or parses status/error strings.
class YamlUpdateWorker : public QObject {
    Q_OBJECT

public:
    explicit YamlUpdateWorker(QObject* parent = nullptr);

    /// Synchronously obtain core-owned confirmation prompt Display Content for
    /// rolling back updated YAML Data (`classic::update::yaml_data_rollback_confirmation`).
    static YamlOperationConfirmation rollbackConfirmation();

public slots:
    /// Run `classic::update::check_yaml_data_updates(installationRoot, enabled)`.
    /// Emits `checkFinished`.
    void doCheck(const QString& installationRoot, bool enabled);

    /// Run `classic::update::apply_yaml_data_updates(installationRoot, enabled, approval)`.
    /// Emits `applyFinished`.
    void doApply(const QString& installationRoot, bool enabled, const YamlDataUpdateApproval& approval);

    /// Run `classic::update::rollback_yaml_data_updates()`.
    /// Emits `rollbackFinished`.
    void doRollback();

signals:
    void checkFinished(YamlCheckResult result);
    void applyFinished(YamlApplyResult result);
    void rollbackFinished(YamlRollbackResult result);
};
