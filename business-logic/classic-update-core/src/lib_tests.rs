use super::*;

#[test]
fn test_version_constant() {
    #[allow(clippy::len_zero)]
    {
        assert!(VERSION.len() > 0);
    }
    assert!(VERSION.contains('.'));
    assert!(
        semver::Version::parse(VERSION).is_ok(),
        "VERSION '{VERSION}' should be valid semver"
    );
}

#[test]
fn test_re_exports_public_update_types() {
    let err = UpdateError::NotFound("test".to_string());
    assert!(err.to_string().contains("not found"));

    fn returns_result() -> Result<String> {
        Ok("success".to_string())
    }
    fn returns_error() -> Result<String> {
        Err(UpdateError::Timeout)
    }
    assert!(returns_result().is_ok());
    assert!(returns_error().is_err());

    let _: error::Result<()> = Ok(());
    let _ = UpdateOverrides::default();
    let _ = yaml_rollback_confirmation();
    let _ = Classification::UpToDate.display_label();
    let _ = AppUpdateOutcome::Failed.display_label();
    let _ = YamlCheckOutcome::Disabled.display_label();
    let _ = YamlApplyOutcome::NoChanges.display_label();
    let _ = YamlRollbackOutcome::NoPreviousVersion.display_label();
    let _ = UpdateDisplaySeverity::Info.display_label();
}
