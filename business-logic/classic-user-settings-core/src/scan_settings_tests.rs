//! Unit tests for `GameVersionSelection` Vocabulary conformance and scan-setting limits.

use super::*;
use classic_vocabulary::{Vocabulary, assert_vocabulary_conformance, from_token};

#[test]
fn game_version_selection_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<GameVersionSelection>();
}

#[test]
fn game_version_selection_variants_tokens_and_labels_are_canonical() {
    assert_eq!(
        GameVersionSelection::VARIANTS,
        &[
            GameVersionSelection::Auto,
            GameVersionSelection::Original,
            GameVersionSelection::NextGen,
            GameVersionSelection::AnniversaryEdition,
            GameVersionSelection::Vr,
        ]
    );
    assert_eq!(
        GameVersionSelection::VARIANTS
            .iter()
            .copied()
            .map(Vocabulary::as_str)
            .collect::<Vec<_>>(),
        vec!["auto", "Original", "NextGen", "AnniversaryEdition", "VR"]
    );
    assert_eq!(
        GameVersionSelection::VARIANTS
            .iter()
            .copied()
            .map(Vocabulary::label)
            .collect::<Vec<_>>(),
        vec!["Auto", "Original", "NextGen", "AnniversaryEdition", "VR"]
    );
    for &variant in GameVersionSelection::VARIANTS {
        assert_eq!(
            from_token::<GameVersionSelection>(variant.as_str()),
            Some(variant)
        );
        assert_eq!(
            GameVersionSelection::parse_canonical(variant.as_str()),
            Some(variant)
        );
    }
}

#[test]
fn game_version_selection_parse_preserves_legacy_aliases_without_exposing_them_as_variants() {
    assert_eq!(
        GameVersionSelection::parse("Auto"),
        Some(GameVersionSelection::Auto)
    );
    assert_eq!(
        GameVersionSelection::parse("AE"),
        Some(GameVersionSelection::AnniversaryEdition)
    );
    assert_eq!(GameVersionSelection::parse_canonical("AE"), None);
    assert_eq!(GameVersionSelection::parse_canonical("Auto"), None);
    assert_eq!(GameVersionSelection::parse("Unknown"), None);
}

#[test]
fn max_concurrent_scans_max_matches_documented_limit() {
    assert_eq!(MAX_CONCURRENT_SCANS_MAX, 32);
}
