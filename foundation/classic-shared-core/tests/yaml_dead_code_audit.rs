//! Source-backed contract audit for YAML dead code and retired cache removal.

const OPERATIONS_RS: &str = include_str!("../src/yaml/operations.rs");
const YAML_BENCHMARKS_RS: &str = include_str!("../benches/yaml_benchmarks.rs");

#[test]
fn yaml_dead_api_and_global_cache_stay_removed() {
    assert!(
        OPERATIONS_RS.contains("pub struct YamlOperations;"),
        "classic-shared-core should continue exposing zero-sized YamlOperations"
    );

    for forbidden in [
        "YamlFormatConfig",
        "with_config(",
        "format_config:",
        "test_custom_format_config",
        "cache_enabled",
        "YamlFileCacheScope",
        "load_yaml_file",
        "GLOBAL_YAML_CACHE",
        "file_cache",
    ] {
        assert!(
            !OPERATIONS_RS.contains(forbidden),
            "operations.rs should not reintroduce removed YAML API: {forbidden}"
        );
        assert!(
            !YAML_BENCHMARKS_RS.contains(forbidden),
            "yaml_benchmarks.rs should not depend on removed YAML API: {forbidden}"
        );
    }

    assert!(
        YAML_BENCHMARKS_RS.contains("yaml_operations_benchmarks"),
        "benchmarks should keep the simplified yaml_operations_benchmarks entry point"
    );
}
