#![allow(unused_imports)]

use super::super::*;
use std::fs;
use std::io::Write;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tempfile::{NamedTempFile, tempdir};
use yaml_rust2::Yaml;
#[test]
#[serial_test::serial]
fn test_cache_hit_on_second_load() {
    clear_global_yaml_cache();
    reset_yaml_cache_stats();

    let mut temp_file = NamedTempFile::new().expect("Failed to create temp file");
    writeln!(temp_file, "cached: true").expect("Write failed");
    let file_path = temp_file.path().to_path_buf();

    let ops = YamlOperations::new();

    let _ = ops
        .load_yaml_file(&file_path)
        .expect("First load should succeed");
    let _ = ops
        .load_yaml_file(&file_path)
        .expect("Second load should succeed");

    let stats = yaml_cache_stats();
    assert_eq!(stats.misses, 1, "First unchanged load should miss once");
    assert_eq!(stats.hits, 1, "Second unchanged load should hit once");
    assert_eq!(stats.size, 1, "Exactly one file should be cached");
}

#[test]
#[serial_test::serial]
fn test_cache_invalidation_on_file_modify() {
    // Clear cache before test
    clear_global_yaml_cache();

    let mut temp_file = NamedTempFile::new().expect("Failed to create temp file");
    writeln!(temp_file, "version: 1").expect("Write failed");

    let ops = YamlOperations::new();

    // First load
    let yaml1 = ops
        .load_yaml_file(temp_file.path())
        .expect("Load should succeed");
    assert_eq!(ops.get_setting(&yaml1, "version"), Some(Yaml::Integer(1)));

    // Wait a bit to ensure different mtime
    thread::sleep(Duration::from_millis(50));

    // Modify file
    let file = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(temp_file.path())
        .expect("Open failed");
    let mut writer = std::io::BufWriter::new(file);
    writeln!(writer, "version: 2").expect("Write failed");
    writer.flush().expect("Flush failed");
    drop(writer);

    // Second load should see new content
    let yaml2 = ops
        .load_yaml_file(temp_file.path())
        .expect("Load should succeed");
    assert_eq!(ops.get_setting(&yaml2, "version"), Some(Yaml::Integer(2)));
}

#[test]
#[serial_test::serial]
fn test_clear_global_yaml_cache_function() {
    // Clear cache at start to prevent pollution from other serial tests
    clear_global_yaml_cache();

    // Load a file to populate cache
    let mut temp_file = NamedTempFile::new().expect("Failed to create temp file");
    writeln!(temp_file, "global_clear: true").expect("Write failed");

    let ops = YamlOperations::new();
    let _ = ops
        .load_yaml_file(temp_file.path())
        .expect("Load should succeed");
    assert_eq!(yaml_cache_stats().size, 1);

    // Clear using global function
    clear_global_yaml_cache();

    // Verify cache is empty
    assert_eq!(yaml_cache_stats().size, 0);
}

#[test]
#[serial_test::serial]
fn test_invalidate_yaml_cache_entry_evicts_only_target_without_resetting_stats() {
    clear_global_yaml_cache();
    reset_yaml_cache_stats();

    let temp_dir = tempdir().expect("Failed to create temp dir");
    let target_path = temp_dir.path().join("target.yaml");
    let other_path = temp_dir.path().join("other.yaml");
    fs::write(&target_path, "version: 1\n").expect("Write failed");
    fs::write(&other_path, "other: 10\n").expect("Write failed");

    let ops = YamlOperations::new();
    let loaded_target = ops
        .load_yaml_file(&target_path)
        .expect("Target load should succeed");
    assert_eq!(
        ops.get_setting(&loaded_target, "version"),
        Some(Yaml::Integer(1))
    );
    let _ = ops
        .load_yaml_file(&other_path)
        .expect("Other load should succeed");
    let _ = ops
        .load_yaml_file(&other_path)
        .expect("Second other load should hit cache");

    let before = yaml_cache_stats();
    assert_eq!(before.size, 2);
    assert_eq!(before.hits, 1);
    assert_eq!(before.misses, 2);

    // Overwrite without sleeping so mtime may fall in the same filesystem tick.
    fs::write(&target_path, "version: 2\n").expect("Overwrite failed");
    invalidate_yaml_cache_entry(&target_path);

    let after_invalidate = yaml_cache_stats();
    assert_eq!(
        after_invalidate.size, 1,
        "Evicting one path should leave unrelated cached entries intact"
    );
    assert_eq!(
        after_invalidate.hits, 1,
        "Evicting a path must not reset hit counter"
    );
    assert_eq!(
        after_invalidate.misses, 2,
        "Evicting a path must not reset miss counter"
    );

    let other_reloaded = ops
        .load_yaml_file(&other_path)
        .expect("Other reload should hit cache");
    assert_eq!(
        ops.get_setting(&other_reloaded, "other"),
        Some(Yaml::Integer(10))
    );
    assert_eq!(
        yaml_cache_stats().hits,
        2,
        "Unrelated entry should remain a cache hit after target invalidation"
    );
    assert_eq!(yaml_cache_stats().misses, 2);

    let target_reloaded = ops
        .load_yaml_file(&target_path)
        .expect("Target reload should succeed");
    assert_eq!(
        ops.get_setting(&target_reloaded, "version"),
        Some(Yaml::Integer(2)),
        "Invalidated entry should reload fresh bytes even within the same mtime tick"
    );
    let final_stats = yaml_cache_stats();
    assert_eq!(final_stats.hits, 2);
    assert_eq!(final_stats.misses, 3);
    assert_eq!(final_stats.size, 2);
}

#[test]
#[serial_test::serial]
fn test_invalidate_yaml_cache_entry_on_uncached_path_is_noop() {
    clear_global_yaml_cache();
    reset_yaml_cache_stats();

    let temp_dir = tempdir().expect("Failed to create temp dir");
    let cached_path = temp_dir.path().join("cached.yaml");
    let uncached_path = temp_dir.path().join("uncached.yaml");
    fs::write(&cached_path, "cached: true\n").expect("Write failed");

    let ops = YamlOperations::new();
    let _ = ops
        .load_yaml_file(&cached_path)
        .expect("Initial load should succeed");

    invalidate_yaml_cache_entry(&uncached_path);

    let stats = yaml_cache_stats();
    assert_eq!(stats.size, 1);
    assert_eq!(stats.hits, 0);
    assert_eq!(stats.misses, 1);
}

// ============================================================================
// Helper Method Tests
// ============================================================================

#[test]
#[serial_test::serial]
fn test_concurrent_cache_access() {
    // Clear cache before test
    clear_global_yaml_cache();

    let mut temp_file = NamedTempFile::new().expect("Failed to create temp file");
    writeln!(temp_file, "concurrent: true\nvalue: 42").expect("Write failed");
    let path = temp_file.path().to_path_buf();

    let ops = Arc::new(YamlOperations::new());

    // Spawn multiple threads reading the same file
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let ops_clone = ops.clone();
            let path_clone = path.clone();
            thread::spawn(move || ops_clone.load_yaml_file(&path_clone))
        })
        .collect();

    // All threads should succeed
    for handle in handles {
        let result = handle.join().expect("Thread panicked");
        assert!(result.is_ok());
    }
}

#[test]
#[serial_test::serial]
fn test_concurrent_cache_reads() {
    let mut temp_file = NamedTempFile::new().expect("Failed to create temp file");
    writeln!(temp_file, "multi_read: true").expect("Write failed");
    let path = temp_file.path().to_path_buf();

    let ops = Arc::new(YamlOperations::new());

    // First, load to populate cache
    let initial_yaml = ops
        .load_yaml_file(&path)
        .expect("Initial load should succeed");

    // Now spawn multiple threads to read concurrently
    // Note: We don't assert cache state here due to parallel test execution
    // The key test is that concurrent reads work without panics or errors
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let ops_clone = ops.clone();
            let path_clone = path.clone();
            thread::spawn(move || {
                for _ in 0..10 {
                    let result = ops_clone.load_yaml_file(&path_clone);
                    assert!(result.is_ok(), "Concurrent read should succeed");
                }
            })
        })
        .collect();

    // All threads should complete successfully
    for handle in handles {
        handle
            .join()
            .expect("Thread should not panic during concurrent reads");
    }

    // Final load should also succeed and return same content
    let final_yaml = ops
        .load_yaml_file(&path)
        .expect("Final load should succeed");
    assert_eq!(
        ops.get_setting(&initial_yaml, "multi_read"),
        ops.get_setting(&final_yaml, "multi_read"),
        "Content should be consistent across reads"
    );
}

#[test]
#[serial_test::serial]
fn test_cache_stats_function() {
    clear_global_yaml_cache();
    reset_yaml_cache_stats();

    let stats = yaml_cache_stats();
    assert_eq!(stats.hits, 0);
    assert_eq!(stats.misses, 0);
    assert_eq!(stats.hit_rate, 0.0);
    assert_eq!(stats.size, 0);

    let serialized = serde_json::to_value(&stats).expect("Cache stats should serialize");
    let object = serialized
        .as_object()
        .expect("Serialized cache stats should be an object");

    assert_eq!(object.len(), 5, "Cache stats should expose five fields");
    assert!(object.contains_key("hits"));
    assert!(object.contains_key("misses"));
    assert!(object.contains_key("hit_rate"));
    assert!(object.contains_key("size"));
    assert!(object.contains_key("capacity"));
    assert!(!object.contains_key("total_bytes"));
}

#[test]
#[serial_test::serial]
fn test_cache_stats_after_operations() {
    clear_global_yaml_cache();
    reset_yaml_cache_stats();

    let mut temp_file = NamedTempFile::new().expect("Failed to create temp file");
    writeln!(temp_file, "stats_test: true").expect("Write failed");

    let ops = YamlOperations::new();

    let _ = ops
        .load_yaml_file(temp_file.path())
        .expect("First load should succeed");
    let _ = ops
        .load_yaml_file(temp_file.path())
        .expect("Second load should succeed");

    let stats = yaml_cache_stats();
    assert_eq!(stats.misses, 1, "Initial read should miss once");
    assert_eq!(stats.hits, 1, "Second unchanged read should hit once");
    assert_eq!(stats.size, 1, "One file should remain cached");
    assert_eq!(
        stats.hit_rate, 0.5,
        "Hit rate should reflect one hit in two reads"
    );

    let serialized = serde_json::to_value(&stats).expect("Cache stats should serialize");
    assert_eq!(serialized["capacity"].as_u64(), Some(128));
}

#[test]
#[serial_test::serial]
fn test_reset_cache_stats_function() {
    clear_global_yaml_cache();
    reset_yaml_cache_stats();

    // Generate some hits/misses
    let mut temp_file = NamedTempFile::new().expect("Failed to create temp file");
    writeln!(temp_file, "reset_test: yes").expect("Write failed");

    let ops = YamlOperations::new();
    let _ = ops.load_yaml_file(temp_file.path()).unwrap();
    let _ = ops.load_yaml_file(temp_file.path()).unwrap();

    let stats = yaml_cache_stats();
    assert!(stats.hits > 0 || stats.misses > 0);

    // Reset
    reset_yaml_cache_stats();

    let stats = yaml_cache_stats();
    assert_eq!(stats.hits, 0);
    assert_eq!(stats.misses, 0);
    assert_eq!(stats.hit_rate, 0.0);
    assert_eq!(
        stats.size, 1,
        "Resetting counters should not clear cache entries"
    );
}

#[test]
#[serial_test::serial]
fn test_cache_size_is_bounded_without_assuming_evicted_key() {
    clear_global_yaml_cache();
    reset_yaml_cache_stats();

    let temp_dir = tempdir().expect("Failed to create temp dir");
    let ops = YamlOperations::new();

    for index in 0..129 {
        let path = temp_dir.path().join(format!("cache-{index}.yaml"));
        fs::write(&path, format!("index: {index}\n")).expect("Failed to write test YAML");
        let _ = ops.load_yaml_file(&path).expect("Load should succeed");
    }

    let stats = yaml_cache_stats();
    let serialized = serde_json::to_value(&stats).expect("Cache stats should serialize");

    assert_eq!(serialized["capacity"].as_u64(), Some(128));
    assert!(
        stats.size <= 128,
        "Bounded cache should never report more entries than capacity"
    );
}
