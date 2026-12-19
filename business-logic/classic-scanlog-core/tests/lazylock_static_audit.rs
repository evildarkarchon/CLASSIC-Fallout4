//! Contract audit for the Phase 7 LazyLock migration sweep.

const PARSER_RS: &str = include_str!("../src/parser.rs");
const VERSION_RS: &str = include_str!("../src/version.rs");
const PLUGIN_ANALYZER_RS: &str = include_str!("../src/plugin_analyzer.rs");
const CRASH_LOG_DOCUMENT_RS: &str = include_str!("../src/crash_log_document.rs");
const FORMID_ANALYZER_RS: &str = include_str!("../src/formid_analyzer.rs");
const FORMID_RS: &str = include_str!("../src/formid.rs");

fn assert_uses_std_lazylock(file_name: &str, source: &str) {
    assert!(
        source.contains("LazyLock"),
        "{file_name} should use std::sync::LazyLock after the Phase 7 sweep"
    );
    assert!(
        !source.contains("once_cell::sync::Lazy"),
        "{file_name} should no longer import once_cell::sync::Lazy"
    );
}

#[test]
fn scanlog_lazy_statics_use_std_lazylock() {
    for (file_name, source) in [
        ("parser.rs", PARSER_RS),
        ("version.rs", VERSION_RS),
        ("plugin_analyzer.rs", PLUGIN_ANALYZER_RS),
        ("crash_log_document.rs", CRASH_LOG_DOCUMENT_RS),
        ("formid_analyzer.rs", FORMID_ANALYZER_RS),
        ("formid.rs", FORMID_RS),
    ] {
        assert_uses_std_lazylock(file_name, source);
    }
}
