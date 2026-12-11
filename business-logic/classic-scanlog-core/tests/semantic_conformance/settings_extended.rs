//! Public validator observations without host settings.
use super::{RunnerResult, invalid, text};
use classic_shared_core::yaml::validators::{
    CoercedValue, SettingType, coerce_setting_value, validate_setting_value,
};
use serde_json::{Value, json};

/// Exercise public scalar validators and retain exact coerced values.
pub(super) fn execute(fixture: &Value) -> RunnerResult<Value> {
    let mut results = Vec::new();
    for item in fixture["cases"]
        .as_array()
        .ok_or_else(|| invalid("missing validation cases"))?
    {
        let value = text(&item["value"])?;
        let kind = match text(&item["type"])?.as_str() {
            "int" => SettingType::Int,
            "float" => SettingType::Float,
            "bool" => SettingType::Bool,
            "path" => SettingType::Path,
            "string" => SettingType::String,
            _ => return Err(invalid("unsupported setting type").into()),
        };
        let valid = validate_setting_value(&value, kind);
        let (value, error) = match coerce_setting_value(&value, kind) {
            Ok(value) => (
                match value {
                    CoercedValue::Int(v) => json!(v),
                    // Receipt JSON excludes floating numbers; retain the numeric kind explicitly.
                    CoercedValue::Float(v) => json!({"float":format!("{v:e}")}),
                    CoercedValue::Bool(v) => json!(v),
                    CoercedValue::Path(v) | CoercedValue::String(v) => json!(v),
                },
                None,
            ),
            Err(error) => (Value::Null, Some(error)),
        };
        results.push(json!({"valid":valid,"value":value,"error":error}));
    }
    Ok(json!({"results":results}))
}
