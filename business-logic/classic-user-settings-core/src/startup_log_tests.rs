//! Vocabulary conformance and field checks for startup log entry types.

use super::*;
use classic_vocabulary::{Vocabulary, assert_vocabulary_conformance, from_token};

#[test]
fn startup_log_level_satisfies_vocabulary_contract_and_frozen_tokens() {
    assert_vocabulary_conformance::<StartupLogLevel>();

    assert_eq!(StartupLogLevel::Info.as_str(), "info");
    assert_eq!(StartupLogLevel::Warning.as_str(), "warning");
    assert_eq!(
        from_token::<StartupLogLevel>("info"),
        Some(StartupLogLevel::Info)
    );
    assert_eq!(
        from_token::<StartupLogLevel>("warning"),
        Some(StartupLogLevel::Warning)
    );
    assert_eq!(from_token::<StartupLogLevel>("error"), None);
}
