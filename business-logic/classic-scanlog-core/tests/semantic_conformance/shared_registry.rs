//! Input-only shared string operations transport.

use super::{RunnerResult, invalid, strings};
use classic_shared_core::strings_core::{StringOperation, StringProcessor};
use serde_json::{Value, json};

/// Observe public operations without receiving authored expected values.
pub(super) fn execute(family: &str, fixture: &Value) -> RunnerResult<Value> {
    if family != "string-operations" {
        return Err(invalid("unsupported shared string family").into());
    }
    let request = &fixture["request"];
    let processor = StringProcessor::new();
    let values = strings(&request["values"])?;
    let refs: Vec<_> = values.iter().map(String::as_str).collect();
    let interned: Vec<_> = values.iter().map(|value| processor.intern(value)).collect();
    let normalized: Vec<_> = values
        .iter()
        .map(|value| processor.normalize_string(value))
        .collect();
    for value in &values {
        if processor.common_prefix(&[value.as_str(), value.as_str()]) != *value
            || processor.split_lines(value) != value.lines().map(str::to_owned).collect::<Vec<_>>()
        {
            return Err(invalid("string helper disagrees with input text").into());
        }
    }
    let distinct = values
        .iter()
        .collect::<std::collections::HashSet<_>>()
        .len();
    if processor.join_lines(&values, "|") != values.join("|") || processor.pool_stats() != distinct
    {
        return Err(invalid("string pool or ordered join disagrees with input").into());
    }
    // ThreadedRodeo intentionally retains entries after the legacy clear
    // request; verify that contract instead of assuming mutable storage.
    processor.clear_pool();
    if processor.pool_stats() != distinct {
        return Err(invalid("append-only pool changed after clear request").into());
    }
    Ok(json!({"interned": interned, "normalized": normalized,
        "batch": processor.process_batch(&refs, StringOperation::Normalize)}))
}
