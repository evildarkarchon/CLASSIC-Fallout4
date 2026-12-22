use crate::{
    AutoscanReportPlacement, CheckRule, ConfigLayout, CrashgenEntryRaw, CrashgenSettingsRules,
    ExpectedValue, Predicate, PreflightAction, PreflightActionKind, PreflightRule, RuleMessages,
    RuleSeverity, RuleTarget, TargetValueType,
};
use std::collections::HashMap;
use yaml_rust2::Yaml;
use yaml_rust2::yaml::Hash;

/// Strictly parse the `Crashgen_Registry` top-level key from a game YAML document.
///
/// Returns a map of crashgen name to raw entry data, including the `"default"` key if present.
/// Every present field, alias, and `settings_rules` subtree is parsed directly from `&Yaml`
/// in one strict pass without JSON translation.
pub(crate) fn parse_crashgen_registry(
    game_data: &Yaml,
) -> Result<HashMap<String, CrashgenEntryRaw>, String> {
    let registry_yaml = &game_data["Crashgen_Registry"];
    if matches!(registry_yaml, Yaml::BadValue) {
        return Ok(HashMap::new());
    }
    let registry = registry_yaml
        .as_hash()
        .ok_or_else(|| "`Crashgen_Registry` must be a mapping".to_string())?;

    let mut result = HashMap::with_capacity(registry.len());
    for (name_yaml, entry_yaml) in registry {
        let name = name_yaml
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| "`Crashgen_Registry` keys must be non-empty strings".to_string())?;
        let entry_path = format!("Crashgen_Registry.{name}");
        let entry_map = entry_yaml
            .as_hash()
            .ok_or_else(|| format!("`{entry_path}` must be a mapping"))?;
        ensure_string_keys(entry_map, &entry_path)?;

        let display_section = parse_optional_string(
            entry_map,
            "display_section",
            &format!("{entry_path}.display_section"),
        )?
        .unwrap_or_default();
        let ignore_keys = parse_optional_string_list(
            entry_map,
            "ignore_keys",
            &format!("{entry_path}.ignore_keys"),
        )?;
        let checks =
            parse_optional_string_list(entry_map, "checks", &format!("{entry_path}.checks"))?;
        let settings_rules_version = parse_optional_u32(
            entry_map,
            "settings_rules_version",
            &format!("{entry_path}.settings_rules_version"),
        )?;
        let settings_rules = match hash_get(entry_map, "settings_rules") {
            Some(rules_yaml) => Some(parse_settings_rules(
                rules_yaml,
                settings_rules_version,
                &format!("{entry_path}.settings_rules"),
            )?),
            None => None,
        };

        result.insert(
            name.to_string(),
            CrashgenEntryRaw {
                display_section,
                ignore_keys,
                checks,
                settings_rules_version,
                settings_rules,
            },
        );
    }

    Ok(result)
}

fn ensure_string_keys(map: &Hash, path: &str) -> Result<(), String> {
    if map.keys().all(|key| key.as_str().is_some()) {
        Ok(())
    } else {
        Err(format!("`{path}` must contain only string keys"))
    }
}

fn hash_get<'a>(map: &'a Hash, key: &str) -> Option<&'a Yaml> {
    map.iter()
        .find_map(|(candidate, value)| (candidate.as_str() == Some(key)).then_some(value))
}

fn parse_required_string(map: &Hash, field: &str, path: &str) -> Result<String, String> {
    let value = hash_get(map, field).ok_or_else(|| format!("`{path}` is required"))?;
    value
        .as_str()
        .map(ToString::to_string)
        .ok_or_else(|| format!("`{path}` must be a string"))
}

fn parse_optional_string(map: &Hash, field: &str, path: &str) -> Result<Option<String>, String> {
    let Some(value) = hash_get(map, field) else {
        return Ok(None);
    };
    value
        .as_str()
        .map(|text| Some(text.to_string()))
        .ok_or_else(|| format!("`{path}` must be a string"))
}

fn parse_optional_string_list(map: &Hash, field: &str, path: &str) -> Result<Vec<String>, String> {
    let Some(value) = hash_get(map, field) else {
        return Ok(Vec::new());
    };
    let items = value
        .as_vec()
        .ok_or_else(|| format!("`{path}` must be a sequence of strings"))?;
    let mut parsed = Vec::with_capacity(items.len());
    for item in items {
        let text = item
            .as_str()
            .ok_or_else(|| format!("`{path}` must contain only strings"))?;
        parsed.push(text.to_string());
    }
    Ok(parsed)
}

fn parse_optional_u32(map: &Hash, field: &str, path: &str) -> Result<Option<u32>, String> {
    let Some(value) = hash_get(map, field) else {
        return Ok(None);
    };
    match value {
        Yaml::Integer(number) => u32::try_from(*number)
            .map(Some)
            .map_err(|_| format!("`{path}` must fit an unsigned 32-bit integer")),
        Yaml::String(text) => text
            .trim()
            .parse::<u32>()
            .map(Some)
            .map_err(|_| format!("`{path}` must be an unsigned 32-bit integer")),
        _ => Err(format!("`{path}` must be an integer or numeric string")),
    }
}

fn parse_settings_rules(
    value: &Yaml,
    default_version: Option<u32>,
    path: &str,
) -> Result<CrashgenSettingsRules, String> {
    let root = value
        .as_hash()
        .ok_or_else(|| format!("`{path}` must be a mapping"))?;
    ensure_string_keys(root, path)?;

    let version = parse_optional_u32(root, "version", &format!("{path}.version"))?
        .or(default_version)
        .unwrap_or(1);
    let preflight = parse_rule_sequence(
        root,
        "preflight",
        &format!("{path}.preflight"),
        parse_preflight_rule,
    )?;
    let checks = parse_rule_sequence(root, "checks", &format!("{path}.checks"), parse_check_rule)?;

    Ok(CrashgenSettingsRules {
        version,
        preflight,
        checks,
    })
}

fn parse_rule_sequence<T>(
    root: &Hash,
    field: &str,
    path: &str,
    parse_item: impl Fn(&Yaml, &str) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let Some(value) = hash_get(root, field) else {
        return Ok(Vec::new());
    };
    let items = value
        .as_vec()
        .ok_or_else(|| format!("`{path}` must be a sequence"))?;
    let mut parsed = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        parsed.push(parse_item(item, &format!("{path}[{index}]"))?);
    }
    Ok(parsed)
}

fn parse_preflight_rule(value: &Yaml, path: &str) -> Result<PreflightRule, String> {
    let rule = value
        .as_hash()
        .ok_or_else(|| format!("`{path}` must be a mapping"))?;
    ensure_string_keys(rule, path)?;

    let id = parse_required_string(rule, "id", &format!("{path}.id"))?;
    let when = parse_optional_predicate(rule, &format!("{path}.when"))?;

    let action_path = format!("{path}.action");
    let action_value =
        hash_get(rule, "action").ok_or_else(|| format!("`{action_path}` is required"))?;
    let action_map = action_value
        .as_hash()
        .ok_or_else(|| format!("`{action_path}` must be a mapping"))?;
    ensure_string_keys(action_map, &action_path)?;

    let kind = parse_optional_enum(
        action_map,
        "kind",
        &format!("{action_path}.kind"),
        PreflightActionKind::parse,
        PreflightActionKind::Notice,
        "action kind",
    )?;
    let bucket = parse_autoscan_report_placement(action_map, &action_path)?;
    let severity = parse_optional_enum(
        action_map,
        "severity",
        &format!("{action_path}.severity"),
        RuleSeverity::parse,
        RuleSeverity::Info,
        "severity",
    )?;
    let message = parse_required_string(action_map, "message", &format!("{action_path}.message"))?;
    let fix = parse_optional_string(action_map, "fix", &format!("{action_path}.fix"))?;

    Ok(PreflightRule {
        id,
        when,
        action: PreflightAction {
            kind,
            bucket,
            severity,
            message,
            fix,
        },
    })
}

fn parse_check_rule(value: &Yaml, path: &str) -> Result<CheckRule, String> {
    let rule = value
        .as_hash()
        .ok_or_else(|| format!("`{path}` must be a mapping"))?;
    ensure_string_keys(rule, path)?;

    let id = parse_required_string(rule, "id", &format!("{path}.id"))?;

    let target_path = format!("{path}.target");
    let target_value =
        hash_get(rule, "target").ok_or_else(|| format!("`{target_path}` is required"))?;
    let target_map = target_value
        .as_hash()
        .ok_or_else(|| format!("`{target_path}` must be a mapping"))?;
    ensure_string_keys(target_map, &target_path)?;

    let section = parse_required_string(target_map, "section", &format!("{target_path}.section"))?;
    let key = parse_required_string(target_map, "key", &format!("{target_path}.key"))?;
    let value_type = parse_target_value_type(target_map, &target_path)?;

    let when = parse_optional_predicate(rule, &format!("{path}.when"))?;

    let expect_path = format!("{path}.expect");
    let expect_value =
        hash_get(rule, "expect").ok_or_else(|| format!("`{expect_path}` is required"))?;
    let expect = parse_expected_value(expect_value, &expect_path)?;

    let messages_path = format!("{path}.messages");
    let messages_value =
        hash_get(rule, "messages").ok_or_else(|| format!("`{messages_path}` is required"))?;
    let messages_map = messages_value
        .as_hash()
        .ok_or_else(|| format!("`{messages_path}` must be a mapping"))?;
    ensure_string_keys(messages_map, &messages_path)?;

    let fail = parse_required_string(messages_map, "fail", &format!("{messages_path}.fail"))?;
    let fix = parse_optional_string(messages_map, "fix", &format!("{messages_path}.fix"))?;
    let pass = parse_optional_string(messages_map, "pass", &format!("{messages_path}.pass"))?;

    let severity = parse_optional_enum(
        rule,
        "severity",
        &format!("{path}.severity"),
        RuleSeverity::parse,
        RuleSeverity::Warning,
        "severity",
    )?;

    Ok(CheckRule {
        id,
        target: RuleTarget {
            section,
            key,
            value_type,
        },
        when,
        expect,
        messages: RuleMessages { fail, fix, pass },
        severity,
    })
}

fn parse_optional_predicate(rule: &Hash, path: &str) -> Result<Predicate, String> {
    match hash_get(rule, "when") {
        Some(value) => parse_predicate(value, path),
        None => Ok(Predicate::Always),
    }
}

fn parse_predicate(value: &Yaml, path: &str) -> Result<Predicate, String> {
    let map = value
        .as_hash()
        .ok_or_else(|| format!("`{path}` must be a mapping"))?;
    ensure_string_keys(map, path)?;

    if map.is_empty() {
        return Err(format!("`{path}` must contain a predicate operator"));
    }
    if map.len() > 1 {
        return Err(format!(
            "`{path}` must contain exactly one predicate operator"
        ));
    }

    let (key_yaml, operand) = map.iter().next().expect("map is non-empty");
    let operator = key_yaml
        .as_str()
        .expect("ensure_string_keys verified all keys are strings");

    match operator {
        "all" => {
            let items = operand
                .as_vec()
                .ok_or_else(|| format!("`{path}.all` must be a sequence"))?;
            let mut parsed = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                parsed.push(parse_predicate(item, &format!("{path}.all[{index}]"))?);
            }
            Ok(Predicate::All(parsed))
        }
        "any" => {
            let items = operand
                .as_vec()
                .ok_or_else(|| format!("`{path}.any` must be a sequence"))?;
            let mut parsed = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                parsed.push(parse_predicate(item, &format!("{path}.any[{index}]"))?);
            }
            Ok(Predicate::Any(parsed))
        }
        "not" => parse_predicate(operand, &format!("{path}.not"))
            .map(|predicate| Predicate::Not(Box::new(predicate))),
        "plugin_any" => {
            let items = operand
                .as_vec()
                .ok_or_else(|| format!("`{path}.plugin_any` must be a sequence"))?;
            let mut plugins = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                let text = item
                    .as_str()
                    .ok_or_else(|| format!("`{path}.plugin_any[{index}]` must be a string"))?;
                plugins.push(text.to_lowercase());
            }
            Ok(Predicate::PluginAny(plugins))
        }
        "config_layout_is" => {
            let text = operand
                .as_str()
                .ok_or_else(|| format!("`{path}.config_layout_is` must be a string"))?;
            ConfigLayout::parse(text)
                .map(Predicate::ConfigLayoutIs)
                .ok_or_else(|| {
                    format!("`{path}.config_layout_is` has invalid config layout `{text}`")
                })
        }
        "crashgen_version_lt" => {
            let text = operand
                .as_str()
                .ok_or_else(|| format!("`{path}.crashgen_version_lt` must be a version string"))?;
            parse_version_tuple(text, &format!("{path}.crashgen_version_lt"))
                .map(Predicate::CrashgenVersionLt)
        }
        other => Err(format!(
            "`{path}` contains unrecognized predicate `{other}`"
        )),
    }
}

fn parse_expected_value(value: &Yaml, path: &str) -> Result<ExpectedValue, String> {
    let map = value
        .as_hash()
        .ok_or_else(|| format!("`{path}` must be a mapping"))?;
    ensure_string_keys(map, path)?;

    let any = hash_get(map, "any");
    let equals = hash_get(map, "equals");
    if any.is_some() && equals.is_some() {
        return Err(format!("`{path}` cannot specify both `any` and `equals`"));
    }

    if let Some(any_value) = any {
        return match any_value {
            Yaml::Boolean(true) => Ok(ExpectedValue::Any),
            _ => Err(format!("`{path}.any` must be true")),
        };
    }

    let equals_value = equals.ok_or_else(|| format!("`{path}.equals` is required"))?;
    match equals_value {
        Yaml::Boolean(flag) => Ok(ExpectedValue::Bool(*flag)),
        Yaml::Integer(number) => Ok(ExpectedValue::Int(*number)),
        Yaml::String(text) => Ok(ExpectedValue::String(text.clone())),
        _ => Err(format!(
            "`{path}.equals` must be a boolean, integer, or string"
        )),
    }
}

fn parse_autoscan_report_placement(
    action_map: &Hash,
    action_path: &str,
) -> Result<AutoscanReportPlacement, String> {
    let placement = parse_optional_parsed_string(
        action_map,
        "placement",
        &format!("{action_path}.placement"),
        AutoscanReportPlacement::parse,
        "Autoscan Report placement",
    )?;
    let bucket = parse_optional_parsed_string(
        action_map,
        "bucket",
        &format!("{action_path}.bucket"),
        AutoscanReportPlacement::parse,
        "Autoscan Report placement",
    )?;

    Ok(placement
        .or(bucket)
        .unwrap_or(AutoscanReportPlacement::Settings))
}

fn parse_target_value_type(
    target_map: &Hash,
    target_path: &str,
) -> Result<TargetValueType, String> {
    let target_type = parse_optional_parsed_string(
        target_map,
        "type",
        &format!("{target_path}.type"),
        TargetValueType::parse,
        "target value type",
    )?;
    let value_type = parse_optional_parsed_string(
        target_map,
        "value_type",
        &format!("{target_path}.value_type"),
        TargetValueType::parse,
        "target value type",
    )?;

    Ok(target_type.or(value_type).unwrap_or(TargetValueType::Bool))
}

fn parse_optional_enum<T: Copy>(
    map: &Hash,
    field: &str,
    path: &str,
    parse: impl Fn(&str) -> Option<T>,
    default: T,
    kind_label: &str,
) -> Result<T, String> {
    Ok(parse_optional_parsed_string(map, field, path, parse, kind_label)?.unwrap_or(default))
}

fn parse_optional_parsed_string<T>(
    map: &Hash,
    field: &str,
    path: &str,
    parse: impl Fn(&str) -> Option<T>,
    kind_label: &str,
) -> Result<Option<T>, String> {
    let Some(value) = hash_get(map, field) else {
        return Ok(None);
    };
    let text = value
        .as_str()
        .ok_or_else(|| format!("`{path}` must be a string"))?;
    parse(text)
        .map(Some)
        .ok_or_else(|| format!("`{path}` has invalid {kind_label} `{text}`"))
}

fn parse_version_tuple(value: &str, path: &str) -> Result<(u32, u32, u32), String> {
    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() != 3 {
        return Err(format!(
            "`{path}` must be a MAJOR.MINOR.PATCH version string"
        ));
    }
    let major = parts[0]
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("`{path}` must be a MAJOR.MINOR.PATCH version string"))?;
    let minor = parts[1]
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("`{path}` must be a MAJOR.MINOR.PATCH version string"))?;
    let patch = parts[2]
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("`{path}` must be a MAJOR.MINOR.PATCH version string"))?;
    Ok((major, minor, patch))
}

#[cfg(test)]
#[path = "crashgen_registry_yaml_tests.rs"]
mod tests;
