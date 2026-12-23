use super::*;
use std::path::PathBuf;

#[test]
fn connection_allocator_preserves_caller_order_deduplicates_and_clamps_low_budgets() {
    let adaptive = ConnectionAllocator::calculate_max_connections();
    assert!(
        (8..=64).contains(&adaptive),
        "adaptive budget must stay within 8..=64, got {adaptive}"
    );

    assert!(ConnectionAllocator::derive_allocation(8, &[]).is_empty());

    let paths = vec![
        PathBuf::from("z.db"),
        PathBuf::from("a.db"),
        PathBuf::from("m.db"),
        PathBuf::from("z.db"),
        PathBuf::from("a.db"),
    ];
    assert_eq!(
        ConnectionAllocator::derive_allocation(8, &paths),
        vec![
            (PathBuf::from("z.db"), 3),
            (PathBuf::from("a.db"), 3),
            (PathBuf::from("m.db"), 2),
        ]
    );

    let clamped = ConnectionAllocator::derive_allocation(
        2,
        &[
            PathBuf::from("third.db"),
            PathBuf::from("first.db"),
            PathBuf::from("second.db"),
        ],
    );
    assert_eq!(
        clamped,
        vec![
            (PathBuf::from("third.db"), 1),
            (PathBuf::from("first.db"), 1),
            (PathBuf::from("second.db"), 1),
        ]
    );
}

#[test]
fn bounded_fifo_cache_evicts_oldest_in_order_handles_updates_and_clears() {
    let mut cache = BoundedFifoCache::new(3);
    let k1 = LookupKey::new("000001", "Mod.esp");
    let k2 = LookupKey::new("000002", "Mod.esp");
    let k3 = LookupKey::new("000003", "Mod.esp");
    let k4 = LookupKey::new("000004", "Mod.esp");

    cache.insert(k1.clone(), Some("Hit 1".to_string()));
    cache.insert(k2.clone(), None);
    cache.insert(k3.clone(), Some("Hit 3".to_string()));
    assert_eq!(cache.entries.len(), 3);
    assert_eq!(cache.order.len(), 3);

    // Updating an existing key (with differing plugin case) must not duplicate its ring slot.
    cache.insert(LookupKey::new("000002", "MOD.ESP"), Some("Hit 2".to_string()));
    assert_eq!(cache.entries.len(), 3);
    assert_eq!(cache.order.len(), 3);
    assert_eq!(cache.get(&k2), Some(&Some("Hit 2".to_string())));

    // Inserting a 4th distinct key evicts only the oldest key (k1).
    cache.insert(k4.clone(), None);
    assert_eq!(cache.entries.len(), 3);
    assert_eq!(cache.order.len(), 3);
    assert_eq!(cache.get(&k1), None);
    assert_eq!(cache.get(&k2), Some(&Some("Hit 2".to_string())));
    assert_eq!(cache.get(&k3), Some(&Some("Hit 3".to_string())));
    assert_eq!(cache.get(&k4), Some(&None));

    // clear() removes both hits and negative misses and empties the FIFO ring.
    cache.clear();
    assert!(cache.entries.is_empty());
    assert!(cache.order.is_empty());

    // Zero-capacity cache stores nothing.
    let mut zero = BoundedFifoCache::new(0);
    zero.insert(k1, Some("Ignored".to_string()));
    assert!(zero.entries.is_empty());
    assert!(zero.order.is_empty());
}

#[test]
fn stable_bucket_selection_and_padding_cover_five_reachable_buckets() {
    assert_eq!(StableBatchBucket::for_len(0), None);
    for (len, expected_bucket, expected_len) in [
        (1, StableBatchBucket::B8, 8),
        (8, StableBatchBucket::B8, 8),
        (9, StableBatchBucket::B16, 16),
        (16, StableBatchBucket::B16, 16),
        (17, StableBatchBucket::B32, 32),
        (32, StableBatchBucket::B32, 32),
        (33, StableBatchBucket::B64, 64),
        (64, StableBatchBucket::B64, 64),
        (65, StableBatchBucket::B128, 128),
        (128, StableBatchBucket::B128, 128),
        (129, StableBatchBucket::B128, 128),
    ] {
        let bucket =
            StableBatchBucket::for_len(len).expect("non-zero length should select a stable bucket");
        assert_eq!(bucket, expected_bucket);
        assert_eq!(bucket.len(), expected_len);
    }

    let mut seen_slots = HashSet::new();
    for bucket in [
        StableBatchBucket::B8,
        StableBatchBucket::B16,
        StableBatchBucket::B32,
        StableBatchBucket::B64,
        StableBatchBucket::B128,
    ] {
        for case_insensitive in [false, true] {
            let slot = bucket.template_slot(case_insensitive);
            assert!(slot < BATCH_TEMPLATE_SLOTS);
            assert!(seen_slots.insert(slot), "duplicate template slot {slot}");
        }
    }
    assert_eq!(seen_slots.len(), BATCH_TEMPLATE_SLOTS);

    let empty: Vec<(&str, &str)> = Vec::new();
    assert!(SqliteEngine::pad_batch_to_bucket(&empty, StableBatchBucket::B8).is_empty());

    let partial = vec![("0001", "A.esp"), ("0002", "B.esp"), ("0003", "C.esp")];
    let padded = SqliteEngine::pad_batch_to_bucket(&partial, StableBatchBucket::B8);
    assert_eq!(padded.len(), 8);
    assert_eq!(&padded[..3], &partial[..]);
    assert!(padded[3..].iter().all(|pair| *pair == ("0003", "C.esp")));

    // Already at or above bucket length returns unchanged pairs.
    let full_bucket: Vec<(&str, &str)> = (0..8).map(|_| ("0001", "A.esp")).collect();
    assert_eq!(
        SqliteEngine::pad_batch_to_bucket(&full_bucket, StableBatchBucket::B8),
        full_bucket
    );
}

#[test]
fn validate_table_identifier_accepts_safe_identifiers_and_rejects_unsafe_ones() {
    for valid in ["Fallout4", "Skyrim", "_table_1", "a"] {
        assert!(
            SqliteEngine::validate_table_identifier(valid).is_ok(),
            "expected {valid:?} to be accepted"
        );
    }

    for invalid in ["", "1Fallout4", "Fallout 4", "Fallout-4", "x; DROP TABLE y--"] {
        assert!(
            matches!(
                SqliteEngine::validate_table_identifier(invalid),
                Err(SqliteEngineError::InvalidTableIdentifier(ref got)) if got == invalid
            ),
            "expected {invalid:?} to be rejected"
        );
    }
}

#[test]
fn union_all_query_construction_handles_empty_exact_and_nocase_variants() {
    assert!(SqliteEngine::build_union_all_query("Fallout4", 0, false).is_empty());

    let single_exact = SqliteEngine::build_union_all_query("Fallout4", 1, false);
    assert_eq!(
        single_exact,
        "SELECT formid, plugin, entry FROM Fallout4 WHERE formid=? AND plugin=?"
    );

    let multi_nocase = SqliteEngine::build_union_all_query("Skyrim", 3, true);
    assert_eq!(multi_nocase.matches(" UNION ALL ").count(), 2);
    assert_eq!(
        multi_nocase
            .matches("SELECT formid, plugin, entry FROM Skyrim WHERE formid=? AND plugin=? COLLATE nocase")
            .count(),
        3
    );
}
