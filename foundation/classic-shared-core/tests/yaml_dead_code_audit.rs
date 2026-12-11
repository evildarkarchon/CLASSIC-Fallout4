//! Source-backed contract audit for Phase 2 YAML dead code removal.

const LIB_RS: &str = include_str!("../src/yaml/operations.rs");
const INTEGRATION_TESTS_RS: &str = include_str!("yaml_operations_integration_tests.rs");
const YAML_BENCHMARKS_RS: &str = include_str!("../benches/yaml_benchmarks.rs");

#[test]
fn yaml_format_configuration_dead_api_stays_removed() {
    assert!(
        LIB_RS.contains("pub struct YamlOperations;"),
        "classic-shared-core should continue exposing zero-sized YamlOperations"
    );

    for forbidden in [
        "YamlFormatConfig",
        "with_config(",
        "format_config:",
        "test_custom_format_config",
        "cache_enabled",
        "YamlFileCacheScope",
    ] {
        assert!(
            !LIB_RS.contains(forbidden),
            "operations.rs should not reintroduce removed YAML API: {forbidden}"
        );
    }

    assert!(
        !INTEGRATION_TESTS_RS.contains("YamlFormatConfig"),
        "integration tests should not depend on removed YamlFormatConfig"
    );
    assert!(
        !YAML_BENCHMARKS_RS.contains("YamlFormatConfig"),
        "benchmarks should not depend on removed YamlFormatConfig"
    );
    assert!(
        YAML_BENCHMARKS_RS.contains("yaml_operations_benchmarks"),
        "benchmarks should keep the simplified yaml_operations_benchmarks entry point"
    );
}
