//! 模型能力登记表（对齐 cc-switch `model_capabilities.rs`）：
//! 解析模型是否接受图像输入（显式声明优先，其次确认仅文本模型登记表，未知一律 fail-open），
//! 供整流器 / 模型目录生成使用。

use serde_json::Value;

/// 图像输入能力。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageInputCapability {
    Supported,
    Unsupported,
    Unknown,
}

/// 显式声明优先，其次（启用登记表时）确认仅文本模型登记表，否则 Unknown。
pub fn resolve_image_input_capability(
    model: &str,
    declared_support: Option<bool>,
    use_confirmed_registry: bool,
) -> ImageInputCapability {
    match declared_support {
        Some(true) => ImageInputCapability::Supported,
        Some(false) => ImageInputCapability::Unsupported,
        None if use_confirmed_registry && is_confirmed_text_only_model(model) => {
            ImageInputCapability::Unsupported
        }
        None => ImageInputCapability::Unknown,
    }
}

/// 从供应商 settings（`modelCatalog.models` / `modelCatalog` / `models`）解析模型声明的图像能力。
pub fn image_input_capability_from_settings(
    settings: &Value,
    model: &str,
    use_confirmed_registry: bool,
) -> ImageInputCapability {
    resolve_image_input_capability(
        model,
        declared_model_image_support(settings, model),
        use_confirmed_registry,
    )
}

/// 供应商配置是否证明模型仅接受文本输入。
pub fn is_text_only_model_from_settings(
    settings: &Value,
    model: &str,
    use_confirmed_registry: bool,
) -> bool {
    declared_model_text_only(settings, model)
        .unwrap_or_else(|| use_confirmed_registry && is_confirmed_text_only_model(model))
}

/// 把模型目录行的显式模态列表转为能力表示（缺省时回落登记表）。
pub fn image_input_capability_from_modalities(
    model: &str,
    modalities: Option<&[String]>,
) -> ImageInputCapability {
    let declared = modalities.map(|items| {
        items
            .iter()
            .any(|item| item.trim().eq_ignore_ascii_case("image"))
    });
    resolve_image_input_capability(model, declared, true)
}

/// 确认仅接受文本输入的模型登记表（精确匹配，未知 fail-open）。
pub fn is_confirmed_text_only_model(model: &str) -> bool {
    let normalized = normalize_model_id(model);
    let tail = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    const CONFIRMED_TAILS: &[&str] = &[
        "ark-code-latest",
        "deepseek-chat",
        "deepseek-reasoner",
        "deepseek-v4-flash-0731",
        "glm-5.1",
        "glm-5.2",
        "glm-5.3",
        "kat-coder",
        "kat-coder-pro",
        "kat-coder-pro v1",
        "kat-coder-pro v2",
        "kat-coder-pro-v1",
        "kat-coder-pro-v2",
        "ling-2.5-1t",
        "ling-2.6-1t",
        "longcat-2.0",
        "longcat-flash-chat",
        "minimax-m2.7",
        "minimax-m2.7-highspeed",
        "mimo-v2.5-pro",
        "qwen3-coder-480b",
        "qwen3-coder-480b-a35b-instruct",
        "qwen3-coder-flash",
        "qwen3-coder-next",
        "qwen3-coder-plus",
        "step-3.5-flash",
        "step-3.5-flash-2603",
        "us.deepseek.r1-v1",
    ];
    CONFIRMED_TAILS.contains(&tail)
}

fn settings_model_lists(settings: &Value) -> Vec<&Value> {
    [
        settings
            .get("modelCatalog")
            .and_then(|catalog| catalog.get("models")),
        settings.get("modelCatalog"),
        settings.get("models"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn declared_model_image_support(settings: &Value, model: &str) -> Option<bool> {
    settings_model_lists(settings)
        .into_iter()
        .find_map(|value| declared_model_image_support_in_value(value, model))
}

fn declared_model_text_only(settings: &Value, model: &str) -> Option<bool> {
    settings_model_lists(settings)
        .into_iter()
        .find_map(|value| declared_model_text_only_in_value(value, model))
}

fn declared_model_text_only_in_value(value: &Value, model: &str) -> Option<bool> {
    if let Some(models) = value.as_array() {
        return models.iter().find_map(|entry| {
            model_entry_matches(entry, None, model).then(|| explicit_text_only(entry))?
        });
    }
    let object = value.as_object()?;
    object.iter().find_map(|(key, entry)| {
        model_entry_matches(entry, Some(key), model).then(|| explicit_text_only(entry))?
    })
}

fn declared_model_image_support_in_value(value: &Value, model: &str) -> Option<bool> {
    if let Some(models) = value.as_array() {
        return models.iter().find_map(|entry| {
            model_entry_matches(entry, None, model).then(|| explicit_image_support(entry))?
        });
    }
    let object = value.as_object()?;
    object.iter().find_map(|(key, entry)| {
        model_entry_matches(entry, Some(key), model).then(|| explicit_image_support(entry))?
    })
}

fn explicit_image_support(entry: &Value) -> Option<bool> {
    if let Some(value) = entry
        .get("supportsImage")
        .or_else(|| entry.get("supports_image"))
        .or_else(|| entry.get("vision"))
        .and_then(Value::as_bool)
    {
        return Some(value);
    }
    [
        entry.get("input"),
        entry.pointer("/modalities/input"),
        entry.get("input_modalities"),
        entry.get("inputModalities"),
    ]
    .into_iter()
    .flatten()
    .find_map(input_modalities_support_image)
}

fn explicit_text_only(entry: &Value) -> Option<bool> {
    [
        entry.get("input"),
        entry.pointer("/modalities/input"),
        entry.get("input_modalities"),
        entry.get("inputModalities"),
    ]
    .into_iter()
    .flatten()
    .find_map(|value| {
        let modalities = value.as_array()?;
        Some(
            !modalities.is_empty()
                && modalities.iter().all(|item| {
                    item.as_str()
                        .map(str::trim)
                        .is_some_and(|item| item.eq_ignore_ascii_case("text"))
                }),
        )
    })
    .or_else(|| {
        entry
            .get("supportsImage")
            .or_else(|| entry.get("supports_image"))
            .or_else(|| entry.get("vision"))
            .and_then(Value::as_bool)
            .map(|_| false)
    })
}

fn input_modalities_support_image(value: &Value) -> Option<bool> {
    let modalities = value.as_array()?;
    Some(modalities.iter().any(|item| {
        item.as_str()
            .map(str::trim)
            .is_some_and(|item| item.eq_ignore_ascii_case("image"))
    }))
}

fn model_entry_matches(entry: &Value, key: Option<&str>, model: &str) -> bool {
    key.is_some_and(|key| model_ids_match(key, model))
        || ["model", "id", "name"]
            .into_iter()
            .filter_map(|field| entry.get(field).and_then(Value::as_str))
            .any(|candidate| model_ids_match(candidate, model))
}

fn model_ids_match(candidate: &str, model: &str) -> bool {
    let candidate = normalize_model_id(candidate);
    let model = normalize_model_id(model);
    if candidate.is_empty() || model.is_empty() {
        return false;
    }
    if candidate == model {
        return true;
    }
    let candidate_tail = candidate.rsplit('/').next().unwrap_or(candidate.as_str());
    let model_tail = model.rsplit('/').next().unwrap_or(model.as_str());
    candidate_tail == model_tail || candidate == model_tail || candidate_tail == model
}

/// 规范化模型 id：去空白、去 `models/` 前缀、小写、去 `[1m]` 上下文标记。
fn normalize_model_id(value: &str) -> String {
    let mut normalized = value
        .trim()
        .trim_start_matches("models/")
        .trim()
        .to_ascii_lowercase();
    if let Some(stripped) = normalized.strip_suffix("[1m]") {
        normalized = stripped.trim().to_string();
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_models_fail_open() {
        for model in ["gpt-5.4", "gpt-5.5", "custom-alias"] {
            assert_eq!(
                resolve_image_input_capability(model, None, true),
                ImageInputCapability::Unknown,
                "{model} must fail open"
            );
        }
    }

    #[test]
    fn confirmed_text_only_registry_normalizes_namespaces_and_markers() {
        assert!(is_confirmed_text_only_model("deepseek/deepseek-chat"));
        assert!(!is_confirmed_text_only_model("deepseek/deepseek-v4-flash"));
        assert!(!is_confirmed_text_only_model("deepseek/deepseek-v4-pro"));
        assert!(is_confirmed_text_only_model(
            "deepseek/deepseek-v4-flash-0731"
        ));
        assert!(is_confirmed_text_only_model("GLM-5.2[1M]"));
        assert!(is_confirmed_text_only_model("GLM-5.3[1M]"));
        assert!(is_confirmed_text_only_model("qwen/qwen3-coder-plus"));
        assert!(is_confirmed_text_only_model(
            "Qwen/Qwen3-Coder-480B-A35B-Instruct"
        ));
        assert!(is_confirmed_text_only_model("MiniMax-M2.7-Highspeed"));
        assert!(is_confirmed_text_only_model("step-3.5-flash-2603"));
        assert!(!is_confirmed_text_only_model("glm-5.2v"));
        assert!(!is_confirmed_text_only_model("glm-5.3v"));
    }

    #[test]
    fn unconfirmed_family_suffixes_fail_open() {
        for model in [
            "deepseek-v4-flash-vision",
            "minimax-m2.7-vision",
            "qwen3-coder-ultra",
            "qwen3-coder-vl",
            "step-3.5-flash-vision",
        ] {
            assert!(!is_confirmed_text_only_model(model));
        }
    }

    #[test]
    fn explicit_capability_overrides_registry() {
        assert_eq!(
            resolve_image_input_capability("qwen3-coder-plus", Some(true), true),
            ImageInputCapability::Supported
        );
        assert_eq!(
            resolve_image_input_capability("gpt-5.4", Some(false), true),
            ImageInputCapability::Unsupported
        );
    }

    #[test]
    fn provider_settings_support_multiple_capability_shapes() {
        let settings = json!({
            "modelCatalog": {
                "models": [
                    { "model": "vision", "modalities": { "input": ["text", "image"] } },
                    { "model": "text", "inputModalities": ["text"] }
                ]
            }
        });
        assert_eq!(
            image_input_capability_from_settings(&settings, "vision", true),
            ImageInputCapability::Supported
        );
        assert_eq!(
            image_input_capability_from_settings(&settings, "text", true),
            ImageInputCapability::Unsupported
        );
        assert!(is_text_only_model_from_settings(&settings, "text", false));
        assert!(!is_text_only_model_from_settings(&settings, "vision", true));
        // object 形态（键为模型 id）
        let obj_settings = json!({
            "models": {
                "vendor/text-only": { "supportsImage": false },
                "vendor/multi": { "vision": true }
            }
        });
        assert_eq!(
            image_input_capability_from_settings(&obj_settings, "text-only", true),
            ImageInputCapability::Unsupported
        );
        assert_eq!(
            image_input_capability_from_settings(&obj_settings, "vendor/multi", true),
            ImageInputCapability::Supported
        );
    }

    #[test]
    fn modalities_helper_maps_explicit_and_fallback() {
        let text = vec!["text".to_string()];
        let multi = vec!["text".to_string(), "image".to_string()];
        assert_eq!(
            image_input_capability_from_modalities("custom-model", Some(&text)),
            ImageInputCapability::Unsupported
        );
        assert_eq!(
            image_input_capability_from_modalities("custom-model", Some(&multi)),
            ImageInputCapability::Supported
        );
        // 未提供模态：回落登记表
        assert_eq!(
            image_input_capability_from_modalities("glm-5.2", None),
            ImageInputCapability::Unsupported
        );
        assert_eq!(
            image_input_capability_from_modalities("gpt-5.4", None),
            ImageInputCapability::Unknown
        );
    }
}
