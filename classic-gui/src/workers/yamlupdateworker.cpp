#include "yamlupdateworker.h"

#include "core/rust_qt_bridge.h"

#include "classic_cxx_bridge/update.h"
#include "rust/cxx.h"

#include <exception>

namespace {

QStringList toQStringList(const rust::Vec<rust::String>& values)
{
    QStringList out;
    out.reserve(static_cast<qsizetype>(values.size()));
    for (const auto& value : values) {
        out.push_back(classic::toQString(value));
    }
    return out;
}

YamlOperationConfirmation toConfirmation(const classic::update::YamlOperationConfirmationDto& dto)
{
    YamlOperationConfirmation confirmation;
    confirmation.title = classic::toQString(dto.title);
    confirmation.summary = classic::toQString(dto.summary);
    confirmation.detailLines = toQStringList(dto.detail_lines);
    return confirmation;
}

YamlDataUpdateApproval toApproval(const classic::update::YamlDataUpdateApprovalDto& dto)
{
    YamlDataUpdateApproval approval;
    approval.releaseTag = classic::toQString(dto.release_tag);
    approval.files.reserve(static_cast<qsizetype>(dto.files.size()));
    for (const auto& file : dto.files) {
        approval.files.push_back(YamlApprovedFile{classic::toQString(file.name), classic::toQString(file.sha256)});
    }
    return approval;
}

classic::update::YamlDataUpdateApprovalDto toApprovalDto(const YamlDataUpdateApproval& approval)
{
    classic::update::YamlDataUpdateApprovalDto dto{};
    dto.release_tag = classic::toRustString(approval.releaseTag);
    dto.files.reserve(static_cast<std::size_t>(approval.files.size()));
    for (const auto& file : approval.files) {
        classic::update::YamlApprovedFileDto entry{};
        entry.name = classic::toRustString(file.name);
        entry.sha256 = classic::toRustString(file.sha256);
        dto.files.push_back(std::move(entry));
    }
    return dto;
}

} // namespace

YamlUpdateWorker::YamlUpdateWorker(QObject* parent)
    : QObject(parent)
{
    qRegisterMetaType<YamlApprovedFile>("YamlApprovedFile");
    qRegisterMetaType<YamlDataUpdateApproval>("YamlDataUpdateApproval");
    qRegisterMetaType<YamlOperationConfirmation>("YamlOperationConfirmation");
    qRegisterMetaType<YamlCheckResult>("YamlCheckResult");
    qRegisterMetaType<YamlApplyResult>("YamlApplyResult");
    qRegisterMetaType<YamlRollbackResult>("YamlRollbackResult");
}

YamlOperationConfirmation YamlUpdateWorker::rollbackConfirmation()
{
    return toConfirmation(classic::update::yaml_data_rollback_confirmation());
}

void YamlUpdateWorker::doCheck(const QString& installationRoot, bool enabled)
{
    YamlCheckResult result;
    try {
        const QByteArray rootUtf8 = installationRoot.toUtf8();
        const auto dto = classic::update::check_yaml_data_updates(
            rust::Str(rootUtf8.constData(), static_cast<std::size_t>(rootUtf8.size())), enabled);

        result.outcome = classic::toQString(dto.outcome);
        result.severity = classic::toQString(dto.severity);
        result.headline = classic::toQString(dto.headline);
        result.detailLines = toQStringList(dto.detail_lines);
        result.compatibleFiles = toQStringList(dto.compatible_files);
        result.incompatibleFiles = toQStringList(dto.incompatible_files);
        result.upgradeNotice = classic::toQString(dto.upgrade_notice);
        result.canApply = dto.can_apply;
        result.approval = toApproval(dto.approval);
        result.applyConfirmation = toConfirmation(dto.apply_confirmation);
    } catch (const rust::Error& e) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QString::fromUtf8(e.what());
    } catch (const std::exception& e) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QString::fromUtf8(e.what());
    } catch (...) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QStringLiteral("Unknown error");
    }

    emit checkFinished(result);
}

void YamlUpdateWorker::doApply(const QString& installationRoot, bool enabled, const YamlDataUpdateApproval& approval)
{
    YamlApplyResult result;
    try {
        const QByteArray rootUtf8 = installationRoot.toUtf8();
        const auto approvalDto = toApprovalDto(approval);
        const auto dto = classic::update::apply_yaml_data_updates(
            rust::Str(rootUtf8.constData(), static_cast<std::size_t>(rootUtf8.size())), enabled, approvalDto);

        result.outcome = classic::toQString(dto.outcome);
        result.severity = classic::toQString(dto.severity);
        result.headline = classic::toQString(dto.headline);
        result.detailLines = toQStringList(dto.detail_lines);
        result.installedLines = toQStringList(dto.installed_lines);
        result.failedLines = toQStringList(dto.failed_lines);
        result.requiresRecheck = dto.requires_recheck;
    } catch (const rust::Error& e) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QString::fromUtf8(e.what());
    } catch (const std::exception& e) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QString::fromUtf8(e.what());
    } catch (...) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QStringLiteral("Unknown error");
    }

    emit applyFinished(result);
}

void YamlUpdateWorker::doRollback()
{
    YamlRollbackResult result;
    try {
        const auto dto = classic::update::rollback_yaml_data_updates();

        result.outcome = classic::toQString(dto.outcome);
        result.severity = classic::toQString(dto.severity);
        result.headline = classic::toQString(dto.headline);
        result.detailLines = toQStringList(dto.detail_lines);
    } catch (const rust::Error& e) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QString::fromUtf8(e.what());
    } catch (const std::exception& e) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QString::fromUtf8(e.what());
    } catch (...) {
        result.outcome = QStringLiteral("failed");
        result.severity = QStringLiteral("failure");
        result.headline = QStringLiteral("Unknown error");
    }

    emit rollbackFinished(result);
}
