//! Pi 原生供应商成员与全局默认引用（对齐 cc-switch `services/pi_state.rs`）。
//!
//! 只读：读取 `~/.pi/agent/models.json` 的 `providers` 键（启用的供应商）与
//! `~/.pi/agent/settings.json` 的 `defaultProvider` / `defaultModel`。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Pi 当前状态（只读展示用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PiCurrentState {
    /// 原生 models.json 中声明的供应商 id 列表（按文件顺序）。
    pub enabled_provider_ids: Vec<String>,
    /// 全局默认供应商（settings.json `defaultProvider`）。
    pub default_provider_id: Option<String>,
    /// 全局默认模型（settings.json `defaultModel`）。
    pub default_model: Option<String>,
}

/// Pi 配置目录（`PI_CODING_AGENT_DIR` 覆盖优先，否则 `~/.pi/agent`）。
pub fn pi_agent_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PI_CODING_AGENT_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".pi").join("agent")
}

pub fn pi_models_path() -> PathBuf {
    pi_agent_dir().join("models.json")
}

pub fn pi_settings_path() -> PathBuf {
    pi_agent_dir().join("settings.json")
}

/// 解析 models.json 文本 → 供应商 id 列表（保序）。
pub fn parse_provider_ids(models_json: &str) -> Vec<String> {
    serde_json::from_str::<serde_json::Value>(models_json)
        .ok()
        .and_then(|v| {
            v.get("providers")
                .and_then(|p| p.as_object())
                .map(|o| o.keys().cloned().collect())
        })
        .unwrap_or_default()
}

/// 解析 settings.json 文本 → (defaultProvider, defaultModel)。
///
/// 非法 JSON（如 `[]`）不报错，返回 `(None, None)`（不隐藏供应商成员）。
pub fn parse_defaults(settings_json: &str) -> (Option<String>, Option<String>) {
    match serde_json::from_str::<serde_json::Value>(settings_json) {
        Ok(v) => (
            v.get("defaultProvider")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string()),
            v.get("defaultModel")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string()),
        ),
        Err(_) => (None, None),
    }
}

/// 读取 Pi 当前状态（文件缺失/非法时优雅降级）。
pub fn current_state() -> PiCurrentState {
    let enabled_provider_ids = std::fs::read_to_string(pi_models_path())
        .map(|t| parse_provider_ids(&t))
        .unwrap_or_default();
    let (default_provider_id, default_model) = std::fs::read_to_string(pi_settings_path())
        .map(|t| parse_defaults(&t))
        .unwrap_or((None, None));
    PiCurrentState {
        enabled_provider_ids,
        default_provider_id,
        default_model,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_provider_ids_in_order() {
        let ids = parse_provider_ids(
            r#"{"providers":{"managed":{"name":"M"},"native-oauth":{"oauth":"x"},"anthropic":{}}}"#,
        );
        assert_eq!(ids, vec!["managed", "native-oauth", "anthropic"]);
        assert!(parse_provider_ids("{}").is_empty());
        assert!(parse_provider_ids("not json").is_empty());
    }

    #[test]
    fn parses_defaults_and_tolerates_invalid() {
        assert_eq!(
            parse_defaults(r#"{"defaultProvider":"p1","defaultModel":"m1"}"#),
            (Some("p1".into()), Some("m1".into()))
        );
        assert_eq!(parse_defaults("[]"), (None, None));
        assert_eq!(parse_defaults("{}"), (None, None));
    }
}
