//! Integration tests for YAML operations (absorbed from classic-yaml-core)
//!
//! These tests verify cross-component workflows and file I/O operations
//! that involve multiple YAML operations working together.

use classic_shared_core::yaml::{
    YamlError, YamlOperations, clear_global_yaml_cache, invalidate_yaml_cache_entry,
    reset_yaml_cache_stats, yaml_cache_stats,
};
use serial_test::serial;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tempfile::{NamedTempFile, tempdir};
use yaml_rust2::Yaml;

// ============================================================================
// File I/O Workflow Tests
// ============================================================================

mod file_workflows {
    use super::*;

    /// Test complete load-modify-dump-invalidate-reload workflow
    #[test]
    #[serial]
    fn test_load_modify_dump_and_invalidate_workflow() {
        clear_global_yaml_cache();
        reset_yaml_cache_stats();

        let temp_dir = tempdir().expect("Failed to create temp dir");
        let config_path = temp_dir.path().join("config.yaml");
        let sibling_path = temp_dir.path().join("sibling.yaml");

        let ops = YamlOperations::new();

        // Create initial files
        let initial_yaml = r#"
settings:
  debug: false
  level: 1
  name: original
"#;
        fs::write(&config_path, initial_yaml).expect("Failed to write initial file");
        fs::write(&sibling_path, "keep: yes\n").expect("Failed to write sibling file");

        // Load both files into cache
        let yaml = ops
            .load_yaml_file(&config_path)
            .expect("Load should succeed");
        assert_eq!(
            ops.get_setting(&yaml, "settings.debug"),
            Some(Yaml::Boolean(false))
        );
        let _ = ops
            .load_yaml_file(&sibling_path)
            .expect("Sibling load should succeed");
        let _ = ops
            .load_yaml_file(&sibling_path)
            .expect("Second sibling load should hit cache");

        // Modify and serialize
        let modified = ops
            .set_setting(&yaml, "settings.debug", Yaml::Boolean(true))
            .expect("Set should succeed");
        let modified = ops
            .set_setting(&modified, "settings.level", Yaml::Integer(5))
            .expect("Set should succeed");
        let modified = ops
            .set_setting(
                &modified,
                "settings.name",
                Yaml::String("modified".to_string()),
            )
            .expect("Set should succeed");

        let dumped = ops.dump_yaml(&modified).expect("Dump should succeed");
        fs::write(&config_path, dumped).expect("Write should succeed");

        // Evict only the updated file from the process-global cache
        invalidate_yaml_cache_entry(&config_path);

        let stats_after_invalidate = yaml_cache_stats();
        assert_eq!(
            stats_after_invalidate.size, 1,
            "Single-entry invalidation should preserve unrelated entries"
        );
        assert_eq!(
            stats_after_invalidate.hits, 1,
            "Single-entry invalidation should not reset hit counter"
        );
        assert_eq!(
            stats_after_invalidate.misses, 2,
            "Single-entry invalidation should not reset miss counter"
        );

        let reloaded = ops
            .load_yaml_file(&config_path)
            .expect("Reload should succeed");
        assert_eq!(
            ops.get_setting(&reloaded, "settings.debug"),
            Some(Yaml::Boolean(true))
        );
        assert_eq!(
            ops.get_setting(&reloaded, "settings.level"),
            Some(Yaml::Integer(5))
        );
        assert_eq!(
            ops.get_string_value(&reloaded, "settings.name", ""),
            "modified"
        );

        let sibling_reloaded = ops
            .load_yaml_file(&sibling_path)
            .expect("Sibling reload should hit cache");
        assert_eq!(
            ops.get_setting(&sibling_reloaded, "keep"),
            Some(Yaml::String("yes".to_string()))
        );

        let final_stats = yaml_cache_stats();
        assert_eq!(final_stats.hits, 2);
        assert_eq!(final_stats.misses, 3);
        assert_eq!(final_stats.size, 2);
    }

    /// Test concurrent reads alongside explicit single-entry cache invalidations
    #[test]
    #[serial]
    fn test_concurrent_loads_and_cache_invalidations() {
        clear_global_yaml_cache();

        let temp_dir = tempdir().expect("Failed to create temp dir");
        let config_path = temp_dir.path().join("concurrent_invalidate.yaml");
        fs::write(&config_path, "counter: 0\nthread: 0\n").expect("Initial write should succeed");

        let ops = Arc::new(YamlOperations::new());

        let handles: Vec<_> = (0..4)
            .map(|id| {
                let ops_clone = ops.clone();
                let path_clone = config_path.clone();
                thread::spawn(move || {
                    for i in 0..10 {
                        let loaded = ops_clone
                            .load_yaml_file(&path_clone)
                            .expect("Concurrent load should succeed");
                        assert!(ops_clone.get_setting(&loaded, "counter").is_some());
                        if (id + i) % 2 == 0 {
                            invalidate_yaml_cache_entry(&path_clone);
                        }
                    }
                })
            })
            .collect();

        for handle in handles {
            handle.join().expect("Thread should complete");
        }

        let final_yaml = ops
            .load_yaml_file(&config_path)
            .expect("Final file should remain readable");
        assert_eq!(
            ops.get_setting(&final_yaml, "counter"),
            Some(Yaml::Integer(0))
        );
        assert_eq!(
            ops.get_setting(&final_yaml, "thread"),
            Some(Yaml::Integer(0))
        );
    }
}

// ============================================================================
// Cache Integration Tests
// ============================================================================

mod cache_workflows {
    use super::*;

    /// Test cache behavior across multiple operations
    #[test]
    #[serial]
    fn test_cache_records_hit_and_miss_through_public_stats() {
        clear_global_yaml_cache();
        reset_yaml_cache_stats();

        let mut temp_file = NamedTempFile::new().expect("Failed to create temp file");
        writeln!(temp_file, "data: test\ncount: 100").expect("Failed to write");

        let ops = YamlOperations::new();
        let path = temp_file.path();

        let yaml1 = ops.load_yaml_file(path).expect("First load should succeed");
        let yaml2 = ops
            .load_yaml_file(path)
            .expect("Second load should succeed");

        assert_eq!(
            ops.get_string_value(&yaml1, "data", ""),
            ops.get_string_value(&yaml2, "data", "")
        );

        let stats = yaml_cache_stats();
        assert_eq!(stats.misses, 1, "First unchanged read should miss once");
        assert_eq!(stats.hits, 1, "Second unchanged read should hit once");
        assert_eq!(stats.size, 1, "Exactly one YAML file should be cached");
        assert_eq!(stats.capacity, 128, "YAML cache capacity should stay fixed");
    }

    /// Test cache invalidation on file modification
    #[test]
    #[serial]
    fn test_cache_invalidation_on_external_modification() {
        clear_global_yaml_cache();
        reset_yaml_cache_stats();

        let temp_dir = tempdir().expect("Failed to create temp dir");
        let config_path = temp_dir.path().join("invalidation_test.yaml");

        let ops = YamlOperations::new();

        // Create initial file
        fs::write(&config_path, "version: 1").expect("Failed to write");

        // Load to populate cache
        let yaml1 = ops
            .load_yaml_file(&config_path)
            .expect("First load should succeed");
        assert_eq!(ops.get_setting(&yaml1, "version"), Some(Yaml::Integer(1)));

        // Wait a bit to ensure different mtime
        thread::sleep(Duration::from_millis(50));

        // Modify file externally
        fs::write(&config_path, "version: 2").expect("Failed to overwrite");

        // Load again - should detect modification and reload
        let yaml2 = ops
            .load_yaml_file(&config_path)
            .expect("Second load should succeed");
        assert_eq!(
            ops.get_setting(&yaml2, "version"),
            Some(Yaml::Integer(2)),
            "Should see updated content after external modification"
        );

        let stats = yaml_cache_stats();
        assert_eq!(stats.hits, 0, "Stale entries should not count as hits");
        assert_eq!(
            stats.misses, 2,
            "Initial read and stale reload should both miss"
        );
        assert_eq!(
            stats.size, 1,
            "Reload should replace the stale cached entry"
        );
        assert_eq!(stats.capacity, 128, "YAML cache capacity should stay fixed");
    }

    /// Test cache clear/reset helpers provide deterministic isolation
    #[test]
    #[serial]
    fn test_cache_clear_and_reset_helpers_isolate_state() {
        clear_global_yaml_cache();
        reset_yaml_cache_stats();

        let temp_dir = tempdir().expect("Failed to create temp dir");
        let config_path = temp_dir.path().join("isolation_test.yaml");

        let ops = YamlOperations::new();

        fs::write(&config_path, "value: 1").expect("Failed to write");

        let _ = ops
            .load_yaml_file(&config_path)
            .expect("First load should succeed");
        let _ = ops
            .load_yaml_file(&config_path)
            .expect("Second load should succeed");

        let stats_before_clear = yaml_cache_stats();
        assert_eq!(stats_before_clear.misses, 1);
        assert_eq!(stats_before_clear.hits, 1);
        assert_eq!(stats_before_clear.size, 1);

        clear_global_yaml_cache();
        let stats_after_clear = yaml_cache_stats();
        assert_eq!(
            stats_after_clear.size, 0,
            "Clearing should drop cached entries"
        );
        assert_eq!(
            stats_after_clear.hits, 1,
            "Clearing should not reset counters"
        );
        assert_eq!(
            stats_after_clear.misses, 1,
            "Clearing should not reset counters"
        );

        reset_yaml_cache_stats();
        let stats_after_reset = yaml_cache_stats();
        assert_eq!(stats_after_reset.hits, 0, "Reset should clear hit counter");
        assert_eq!(
            stats_after_reset.misses, 0,
            "Reset should clear miss counter"
        );
        assert_eq!(
            stats_after_reset.size, 0,
            "Reset should preserve the cleared cache state"
        );
        assert_eq!(
            stats_after_reset.capacity, 128,
            "Capacity should remain observable"
        );
    }

    /// Test bounded cache behavior without asserting a specific victim key
    #[test]
    #[serial]
    fn test_cache_capacity_is_enforced_without_internal_eviction_assertions() {
        clear_global_yaml_cache();
        reset_yaml_cache_stats();

        let temp_dir = tempdir().expect("Failed to create temp dir");
        let ops = YamlOperations::new();

        for index in 0..129 {
            let path = temp_dir.path().join(format!("bounded-{index}.yaml"));
            fs::write(&path, format!("index: {index}\n")).expect("Failed to write test file");
            let yaml = ops.load_yaml_file(&path).expect("Load should succeed");
            assert_eq!(ops.get_setting(&yaml, "index"), Some(Yaml::Integer(index)));
        }

        let stats = yaml_cache_stats();
        assert_eq!(
            stats.capacity, 128,
            "Capacity should expose the fixed bound"
        );
        assert!(
            stats.size <= stats.capacity,
            "Bounded eviction should keep size within capacity"
        );
        assert_eq!(
            stats.misses, 129,
            "Each first-time file load should miss once"
        );
    }
}

// ============================================================================
// Settings Batch Workflow Tests
// ============================================================================

mod settings_workflows {
    use super::*;

    /// Test updating multiple settings in a workflow
    #[test]
    #[serial]
    fn test_settings_update_workflow() {
        let ops = YamlOperations::new();

        let initial_yaml = r#"
settings:
  debug: false
  level: 1
  name: default
"#;

        let yaml = ops.parse_yaml(initial_yaml).expect("Parse should succeed");

        // Update multiple settings
        let updates = vec![
            ("settings.debug", Yaml::Boolean(true)),
            ("settings.level", Yaml::Integer(5)),
            ("settings.name", Yaml::String("updated".to_string())),
            ("settings.new_key", Yaml::String("new_value".to_string())),
        ];

        let updated = ops
            .set_settings_batch(&yaml, &updates)
            .expect("Batch update should succeed");

        // Verify all updates
        assert_eq!(
            ops.get_setting(&updated, "settings.debug"),
            Some(Yaml::Boolean(true))
        );
        assert_eq!(
            ops.get_setting(&updated, "settings.level"),
            Some(Yaml::Integer(5))
        );
        assert_eq!(
            ops.get_setting(&updated, "settings.name"),
            Some(Yaml::String("updated".to_string()))
        );
        assert_eq!(
            ops.get_setting(&updated, "settings.new_key"),
            Some(Yaml::String("new_value".to_string()))
        );
    }
}

// ============================================================================
// Error Recovery Tests
// ============================================================================

mod error_recovery {
    use super::*;

    /// Test graceful handling of malformed YAML
    #[test]
    #[serial]
    fn test_malformed_yaml_handling() {
        let ops = YamlOperations::new();

        let malformed_cases = [
            "{ invalid: yaml: content: }}}",
            "key: [unclosed",
            "  - indentation\n- error",
        ];

        for (i, malformed) in malformed_cases.iter().enumerate() {
            let result = ops.parse_yaml(malformed);
            assert!(
                result.is_err(),
                "Case {} should fail to parse: {}",
                i,
                malformed
            );
            match result {
                Err(YamlError::ParseError(_)) => (),
                Err(e) => panic!("Case {} should be ParseError, got {:?}", i, e),
                Ok(_) => panic!("Case {} should not parse successfully", i),
            }
        }
    }

    /// Test handling of file not found
    #[test]
    #[serial]
    fn test_file_not_found_handling() {
        let ops = YamlOperations::new();
        let result = ops.load_yaml_file(Path::new("/nonexistent/path/file.yaml"));

        assert!(result.is_err());
        match result {
            Err(YamlError::IoError(_)) => (),
            Err(e) => panic!("Should be IoError, got {:?}", e),
            Ok(_) => panic!("Should not succeed"),
        }
    }
}

// ============================================================================
// Thread Safety Tests
// ============================================================================

mod thread_safety {
    use super::*;

    /// Test concurrent file operations from multiple threads
    #[test]
    #[serial]
    fn test_concurrent_file_operations() {
        clear_global_yaml_cache();

        let temp_dir = tempdir().expect("Failed to create temp dir");

        // Create test files
        for i in 0..4 {
            let path = temp_dir.path().join(format!("file{}.yaml", i));
            fs::write(&path, format!("id: {}\ndata: test", i)).expect("Failed to write");
        }

        let ops = Arc::new(YamlOperations::new());
        let temp_path = temp_dir.path().to_path_buf();

        let handles: Vec<_> = (0..4)
            .map(|thread_id| {
                let ops_clone = ops.clone();
                let path = temp_path.clone();
                thread::spawn(move || {
                    for iteration in 0..10 {
                        // Each thread reads all files
                        for file_id in 0..4 {
                            let file_path = path.join(format!("file{}.yaml", file_id));
                            match ops_clone.load_yaml_file(&file_path) {
                                Ok(loaded_yaml) => {
                                    let _ = ops_clone.get_setting(&loaded_yaml, "id");
                                }
                                Err(e) => {
                                    panic!(
                                        "Thread {} iteration {} failed on file {}: {:?}",
                                        thread_id, iteration, file_id, e
                                    );
                                }
                            }
                        }
                    }
                })
            })
            .collect();

        for handle in handles {
            handle.join().expect("Thread should complete without panic");
        }
    }
}
