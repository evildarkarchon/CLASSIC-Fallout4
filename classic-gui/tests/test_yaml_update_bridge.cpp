// Qt Test coverage for the deepened ADR-0018 `classic::update` CXX bridge
// surface consumed by `classic-gui`, plus the `classic::config::load_help_popup_main`
// round-trip check.
//
// Running requires the full MSVC + vcpkg + Qt 6 environment via
// `pwsh -ExecutionPolicy Bypass -File classic-gui/build_gui.ps1 -Test`.

#include <QtTest/QtTest>

#include "classic_cxx_bridge/config.h"
#include "classic_cxx_bridge/update.h"
#include "rust/cxx.h"

#include <QDir>
#include <QFile>
#include <QStringList>
#include <QTemporaryDir>
#include <optional>
#include <string>

namespace {

class ScopedEnvVar {
public:
    ScopedEnvVar(const char* name, const QByteArray& value)
        : m_name(name)
    {
        if (qEnvironmentVariableIsSet(m_name)) {
            m_previous = qgetenv(m_name);
        }
        qputenv(m_name, value);
    }

    ~ScopedEnvVar()
    {
        if (m_previous.has_value()) {
            qputenv(m_name, *m_previous);
        } else {
            qunsetenv(m_name);
        }
    }

    ScopedEnvVar(const ScopedEnvVar&) = delete;
    ScopedEnvVar& operator=(const ScopedEnvVar&) = delete;

private:
    const char* m_name;
    std::optional<QByteArray> m_previous;
};

QString toQString(const rust::String& value)
{
    return QString::fromUtf8(value.data(), static_cast<qsizetype>(value.size()));
}

} // namespace

class YamlUpdateBridgeTests : public QObject {
    Q_OBJECT

private slots:
    // Verifies `classic::update::check_app_updates` rejects empty versions
    // offline with frozen Vocabulary Tokens and core-owned Display Content.
    void check_app_updates_empty_version_projects_failed_tokens();

    // Verifies `classic::update::check_yaml_data_updates` short-circuits when
    // disabled using explicit Installation Root, frozen tokens, and empty approval.
    void check_yaml_data_updates_disabled_short_circuits_with_explicit_root();

    // Verifies `classic::update::check_yaml_data_updates` rejects an empty
    // Installation Root offline with frozen failure tokens.
    void check_yaml_data_updates_empty_root_fails_without_network();

    // Verifies `classic::update::apply_yaml_data_updates` honors disabled gating
    // and rejects malformed approvals via paired `YamlApprovedFileDto` entries.
    void apply_yaml_data_updates_disabled_and_malformed_approval();

    // Verifies synchronous `rollback_yaml_data_updates` and
    // `yaml_data_rollback_confirmation` round-trip across the CXX bridge.
    void rollback_yaml_data_updates_and_confirmation_round_trip();

    // Verifies `classic::config::load_help_popup_main` returns trimmed prose for a
    // valid Installation Root and throws `rust::Error` for an empty or missing root.
    void config_load_help_popup_main_round_trips_across_cxx_bridge();
};

void YamlUpdateBridgeTests::check_app_updates_empty_version_projects_failed_tokens()
{
    const auto dto = classic::update::check_app_updates(rust::Str(""));

    QCOMPARE(toQString(dto.outcome), QStringLiteral("failed"));
    QCOMPARE(toQString(dto.severity), QStringLiteral("failure"));
    QVERIFY(!toQString(dto.label).isEmpty());
    QVERIFY(!toQString(dto.headline).isEmpty());
    QVERIFY(toQString(dto.cta_url).isEmpty());
    QVERIFY(!dto.is_actionable);
}

void YamlUpdateBridgeTests::check_yaml_data_updates_disabled_short_circuits_with_explicit_root()
{
    QTemporaryDir installRoot;
    QVERIFY(installRoot.isValid());
    const QByteArray rootUtf8 = installRoot.path().toUtf8();

    const auto dto = classic::update::check_yaml_data_updates(
        rust::Str(rootUtf8.constData(), static_cast<std::size_t>(rootUtf8.size())), /*enabled=*/false);

    QCOMPARE(toQString(dto.outcome), QStringLiteral("disabled"));
    QCOMPARE(toQString(dto.severity), QStringLiteral("notice"));
    QVERIFY(!toQString(dto.headline).isEmpty());
    QVERIFY(!dto.detail_lines.empty());
    QVERIFY(dto.compatible_files.empty());
    QVERIFY(dto.incompatible_files.empty());
    QVERIFY(toQString(dto.upgrade_notice).isEmpty());
    QVERIFY(!dto.can_apply);
    QVERIFY(toQString(dto.approval.release_tag).isEmpty());
    QVERIFY(dto.approval.files.empty());
    QVERIFY(toQString(dto.apply_confirmation.title).isEmpty());
}

void YamlUpdateBridgeTests::check_yaml_data_updates_empty_root_fails_without_network()
{
    const auto dto = classic::update::check_yaml_data_updates(rust::Str(""), /*enabled=*/true);

    QCOMPARE(toQString(dto.outcome), QStringLiteral("failed"));
    QCOMPARE(toQString(dto.severity), QStringLiteral("failure"));
    QVERIFY(!toQString(dto.headline).isEmpty());
    QVERIFY(!dto.can_apply);
}

void YamlUpdateBridgeTests::apply_yaml_data_updates_disabled_and_malformed_approval()
{
    QTemporaryDir installRoot;
    QVERIFY(installRoot.isValid());
    const QByteArray rootUtf8 = installRoot.path().toUtf8();
    const rust::Str rootStr(rootUtf8.constData(), static_cast<std::size_t>(rootUtf8.size()));

    classic::update::YamlDataUpdateApprovalDto validApproval{};
    validApproval.release_tag = "yaml-data-v-test";
    classic::update::YamlApprovedFileDto fileEntry{};
    fileEntry.name = "CLASSIC Main.yaml";
    fileEntry.sha256 = std::string(64, 'a');
    validApproval.files.push_back(std::move(fileEntry));

    const auto disabledDto = classic::update::apply_yaml_data_updates(rootStr, /*enabled=*/false, validApproval);

    QCOMPARE(toQString(disabledDto.outcome), QStringLiteral("disabled"));
    QCOMPARE(toQString(disabledDto.severity), QStringLiteral("notice"));
    QVERIFY(!toQString(disabledDto.headline).isEmpty());
    QVERIFY(disabledDto.installed_lines.empty());
    QVERIFY(disabledDto.failed_lines.empty());
    QVERIFY(!disabledDto.requires_recheck);

    classic::update::YamlDataUpdateApprovalDto malformedApproval{};
    const auto malformedDto = classic::update::apply_yaml_data_updates(rootStr, /*enabled=*/true, malformedApproval);

    QCOMPARE(toQString(malformedDto.outcome), QStringLiteral("failed"));
    QCOMPARE(toQString(malformedDto.severity), QStringLiteral("failure"));
    QVERIFY(!toQString(malformedDto.headline).isEmpty());
    QVERIFY(!malformedDto.requires_recheck);
}

void YamlUpdateBridgeTests::rollback_yaml_data_updates_and_confirmation_round_trip()
{
    const auto confirmation = classic::update::yaml_data_rollback_confirmation();
    QVERIFY(!toQString(confirmation.title).isEmpty());
    QVERIFY(!toQString(confirmation.summary).isEmpty());
    QVERIFY(!confirmation.detail_lines.empty());

    QTemporaryDir cacheDir;
    QVERIFY(cacheDir.isValid());
    const QByteArray cachePath = cacheDir.path().toUtf8();
    const ScopedEnvVar localAppData("LOCALAPPDATA", cachePath);
    const ScopedEnvVar xdgCacheHome("XDG_CACHE_HOME", cachePath);

    const auto rollback = classic::update::rollback_yaml_data_updates();

    QCOMPARE(toQString(rollback.outcome), QStringLiteral("no_previous_version"));
    QCOMPARE(toQString(rollback.severity), QStringLiteral("info"));
    QVERIFY(!toQString(rollback.headline).isEmpty());

    QStringList details;
    for (const auto& line : rollback.detail_lines) {
        details.push_back(toQString(line));
    }
    const QString joined = details.join(QLatin1Char('\n'));
    QVERIFY2(joined.contains(QStringLiteral("CLASSIC Main.yaml")),
             "First-party rollback detail_lines must include CLASSIC Main.yaml");
    QVERIFY2(joined.contains(QStringLiteral("CLASSIC Fallout4.yaml")),
             "First-party rollback detail_lines must include CLASSIC Fallout4.yaml");
}

void YamlUpdateBridgeTests::config_load_help_popup_main_round_trips_across_cxx_bridge()
{
    QTemporaryDir cacheDir;
    QVERIFY(cacheDir.isValid());
    const QByteArray cachePath = cacheDir.path().toUtf8();
    const ScopedEnvVar localAppData("LOCALAPPDATA", cachePath);
    const ScopedEnvVar xdgCacheHome("XDG_CACHE_HOME", cachePath);

    QTemporaryDir installRoot;
    QVERIFY(installRoot.isValid());
    const QString databasesDir = installRoot.filePath(QStringLiteral("CLASSIC Data/databases"));
    QVERIFY(QDir().mkpath(databasesDir));

    QFile mainYaml(QDir(databasesDir).filePath(QStringLiteral("CLASSIC Main.yaml")));
    QVERIFY(mainYaml.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text));
    mainYaml.write("schema_version: \"2.2\"\n"
                   "CLASSIC_Info:\n"
                   "  version: v9.2.0\n"
                   "CLASSIC_Interface:\n"
                   "  help_popup_main: \"  GUI Help Line 1\\n  GUI Help Line 2  \\n\"\n");
    mainYaml.close();

    const QByteArray rootUtf8 = installRoot.path().toUtf8();
    const auto helpText = classic::config::load_help_popup_main(
        rust::Str(rootUtf8.constData(), static_cast<std::size_t>(rootUtf8.size())));
    QCOMPARE(toQString(helpText), QStringLiteral("GUI Help Line 1\n  GUI Help Line 2"));

    bool emptyThrew = false;
    try {
        (void)classic::config::load_help_popup_main(rust::Str(""));
    } catch (const rust::Error& error) {
        emptyThrew = !std::string(error.what()).empty();
    }
    QVERIFY2(emptyThrew, "Empty Installation Root must throw a non-empty rust::Error");

    QTemporaryDir missingRoot;
    QVERIFY(missingRoot.isValid());
    const QByteArray missingUtf8 = missingRoot.path().toUtf8();
    bool missingThrew = false;
    try {
        (void)classic::config::load_help_popup_main(
            rust::Str(missingUtf8.constData(), static_cast<std::size_t>(missingUtf8.size())));
    } catch (const rust::Error& error) {
        missingThrew = !std::string(error.what()).empty();
    }
    QVERIFY2(missingThrew, "Missing Installation Root must throw a non-empty rust::Error");
}

#include "test_suite_registry.h"
CLASSIC_GUI_REGISTER_QT_TEST("classic-gui-test-yaml-update-bridge", YamlUpdateBridgeTests)
#include "test_yaml_update_bridge.moc"
