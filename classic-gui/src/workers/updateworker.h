#pragma once

#include <QMetaType>
#include <QObject>
#include <QString>
#include <QStringList>

/// Flat, Qt-native Display Content projection of `classic::update::AppUpdateCheckDto`.
/// Produced on a worker thread and delivered to the UI thread via a queued
/// `updateCheckCompleted` signal.
struct AppUpdateDisplayResult {
    /// Frozen `AppUpdateOutcome` Vocabulary Token:
    /// `"up_to_date"`, `"update_available"`, `"deprecated_client"`,
    /// `"unknown"`, `"not_published"`, or `"failed"`.
    QString outcome;
    /// Frozen `UpdateDisplaySeverity` Vocabulary Token:
    /// `"info"`, `"notice"`, `"warning"`, `"failure"`, or `"success"`.
    QString severity;
    /// Core-owned Display Label for `outcome`.
    QString label;
    /// Single-line status summary ready for verbatim rendering.
    QString headline;
    /// Secondary detail/guidance lines ready for verbatim rendering.
    QStringList detailLines;
    /// Pre-validated `https://` call-to-action URL; empty when `!isActionable`.
    QString ctaUrl;
    /// Whether this outcome invites the user to open `ctaUrl`.
    bool isActionable = false;
};

Q_DECLARE_METATYPE(AppUpdateDisplayResult)

/// Background worker for the CLASSIC payload-free App Update Notification check
/// via the CXX bridge entry point `classic::update::check_app_updates`.
///
/// Runs a single blocking call on a `QThread` and emits a typed
/// `AppUpdateDisplayResult` carrying core-owned Display Content and frozen
/// Vocabulary Tokens so the UI thread never blocks on network calls or
/// duplicates update prose.
class UpdateWorker : public QObject {
    Q_OBJECT

public:
    explicit UpdateWorker(QObject* parent = nullptr);

    /// Frozen `AppUpdateOutcome` Vocabulary Tokens projected by
    /// `classic::update::check_app_updates`.
    static constexpr const char* kOutcomeUpToDate = "up_to_date";
    static constexpr const char* kOutcomeUpdateAvailable = "update_available";
    static constexpr const char* kOutcomeDeprecatedClient = "deprecated_client";
    static constexpr const char* kOutcomeUnknown = "unknown";
    static constexpr const char* kOutcomeNotPublished = "not_published";
    static constexpr const char* kOutcomeFailed = "failed";

public slots:
    /// Perform the notification check. Called after `moveToThread()`.
    void checkForUpdates(const QString& currentVersion);

signals:
    /// Emitted when the notification check completes (success or failure).
    void updateCheckCompleted(const AppUpdateDisplayResult& result);
};
