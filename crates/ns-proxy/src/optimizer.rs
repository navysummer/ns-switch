//! 请求优化器（对齐 cc-switch `thinking_optimizer.rs` + `cache_injector.rs`）。
//!
//! - Thinking 优化：按模型自动跳过 / 设置 adaptive / 注入 legacy thinking 参数；
//! - Cache 注入：在 tools 末尾、system 末尾、最新可缓存消息、较早 user 锚点注入
//!   `cache_control: {"type": "ephemeral"}` 断点（总数上限 4，保留调用方已有断点）。

use ns_store::OptimizerConfig;
use serde_json::{json, Value};

/// 对 Anthropic Messages 请求体应用优化器（`enabled=false` 时不做任何修改）。
pub fn apply(body: &mut Value, cfg: &OptimizerConfig) {
    if !cfg.enabled {
        return;
    }
    if cfg.thinking_optimizer {
        optimize_thinking(body);
    }
    if cfg.cache_injection {
        inject_cache(body);
    }
}

/// 按模型分发 thinking 配置：haiku 跳过 / adaptive 模型 / legacy 注入。
pub fn optimize_thinking(body: &mut Value) {
    let Some(model) = body.get("model").and_then(|m| m.as_str()) else {
        return;
    };
    let model = model.to_lowercase();
    if model.contains("haiku") {
        return;
    }
    if uses_adaptive_thinking(&model) {
        body["thinking"] = json!({"type": "adaptive"});
        body["output_config"] = json!({"effort": "max"});
        append_beta(body, "context-1m-2025-08-07");
        return;
    }
    let max_tokens = body
        .get("max_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(16384);
    let budget_target = max_tokens.saturating_sub(1);
    let thinking_type = body
        .get("thinking")
        .and_then(|t| t.get("type"))
        .and_then(|t| t.as_str())
        .map(str::to_string);
    match thinking_type.as_deref() {
        None | Some("disabled") => {
            body["thinking"] = json!({
                "type": "enabled",
                "budget_tokens": budget_target
            });
            append_beta(body, "interleaved-thinking-2025-05-14");
        }
        Some("enabled") => {
            let current_budget = body
                .get("thinking")
                .and_then(|t| t.get("budget_tokens"))
                .and_then(|b| b.as_u64())
                .unwrap_or(0);
            if current_budget < budget_target {
                body["thinking"]["budget_tokens"] = json!(budget_target);
            }
            append_beta(body, "interleaved-thinking-2025-05-14");
        }
        _ => {
            append_beta(body, "interleaved-thinking-2025-05-14");
        }
    }
}

/// 是否使用 adaptive thinking 的模型。
pub fn uses_adaptive_thinking(model: &str) -> bool {
    let normalized = normalize_model_name(model);
    [
        "fable-5",
        "mythos-5",
        "mythos-preview",
        "sonnet-5",
        "opus-5",
        "opus-4-8",
        "opus-4-7",
        "opus-4-6",
        "sonnet-4-6",
    ]
    .iter()
    .any(|needle| normalized.contains(needle))
}

fn normalize_model_name(model: &str) -> String {
    model.trim().to_ascii_lowercase().replace(['.', '_'], "-")
}

fn append_beta(body: &mut Value, beta: &str) {
    match body.get_mut("anthropic_beta") {
        Some(Value::Array(arr)) => {
            if arr.iter().any(|v| v.as_str() == Some(beta)) {
                return;
            }
            arr.push(json!(beta));
        }
        _ => {
            body["anthropic_beta"] = json!([beta]);
        }
    }
}

/// 在请求体关键位置注入 cache_control 断点（总上限 4，保留调用方已有断点）。
pub fn inject_cache(body: &mut Value) {
    let existing = count_existing(body);
    let mut budget = 4usize.saturating_sub(existing);
    if budget == 0 {
        return;
    }
    // (a) tools 末尾。
    if budget > 0 {
        if let Some(tools) = body.get_mut("tools").and_then(|t| t.as_array_mut()) {
            if let Some(last) = tools.last_mut() {
                if last.get("cache_control").is_none() {
                    if let Some(o) = last.as_object_mut() {
                        o.insert("cache_control".into(), make_cache_control());
                    }
                    budget -= 1;
                }
            }
        }
    }
    // (b) system 末尾（字符串 system → 数组）。
    if budget > 0 {
        if let Some(text) = body
            .get("system")
            .and_then(|s| s.as_str())
            .map(str::to_string)
        {
            body["system"] = json!([{"type": "text", "text": text}]);
        }
        if let Some(system) = body.get_mut("system").and_then(|s| s.as_array_mut()) {
            if let Some(last) = system.last_mut() {
                if last.get("cache_control").is_none() {
                    if let Some(o) = last.as_object_mut() {
                        o.insert("cache_control".into(), make_cache_control());
                    }
                    budget -= 1;
                }
            }
        }
    }
    // (c) 最新可缓存消息 + (d) 较早 user 锚点。
    if budget > 0 {
        if let Some(messages) = body.get_mut("messages").and_then(|m| m.as_array_mut()) {
            for message in messages.iter_mut().rev() {
                if inject_message_breakpoint(message) {
                    budget -= 1;
                    break;
                }
            }
            if budget > 0 && messages.len() >= 4 {
                let mut user_count = 0;
                for message in messages.iter_mut().rev() {
                    if message.get("role").and_then(Value::as_str) != Some("user") {
                        continue;
                    }
                    user_count += 1;
                    if user_count == 2 {
                        inject_message_breakpoint(message);
                        break;
                    }
                }
            }
        }
    }
}

fn inject_message_breakpoint(message: &mut Value) -> bool {
    let Some(content) = message.get_mut("content").and_then(Value::as_array_mut) else {
        return false;
    };
    let Some(block) = content.iter_mut().rev().find(|block| {
        !matches!(
            block.get("type").and_then(Value::as_str),
            Some("thinking" | "redacted_thinking")
        )
    }) else {
        return false;
    };
    if block.get("cache_control").is_some() {
        return false;
    }
    let Some(object) = block.as_object_mut() else {
        return false;
    };
    object.insert("cache_control".into(), make_cache_control());
    true
}

fn make_cache_control() -> Value {
    json!({"type": "ephemeral"})
}

fn count_existing(body: &Value) -> usize {
    let mut count = 0;
    if let Some(tools) = body.get("tools").and_then(|t| t.as_array()) {
        count += tools
            .iter()
            .filter(|t| t.get("cache_control").is_some())
            .count();
    }
    if let Some(system) = body.get("system").and_then(|s| s.as_array()) {
        count += system
            .iter()
            .filter(|b| b.get("cache_control").is_some())
            .count();
    }
    if let Some(messages) = body.get("messages").and_then(|m| m.as_array()) {
        for msg in messages {
            if let Some(content) = msg.get("content").and_then(|c| c.as_array()) {
                count += content
                    .iter()
                    .filter(|b| b.get("cache_control").is_some())
                    .count();
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn disabled_is_noop() {
        let mut body = json!({"model": "claude-opus-4-6", "messages": []});
        let before = body.clone();
        apply(&mut body, &OptimizerConfig::default());
        assert_eq!(body, before);
    }

    #[test]
    fn thinking_optimizer_paths() {
        let cfg = OptimizerConfig {
            enabled: true,
            thinking_optimizer: true,
            cache_injection: false,
        };
        // haiku 跳过。
        let mut body = json!({"model": "claude-haiku-4-5", "max_tokens": 4096});
        apply(&mut body, &cfg);
        assert!(body.get("thinking").is_none());
        // adaptive 模型。
        let mut body = json!({"model": "claude-opus-4-6", "max_tokens": 4096});
        apply(&mut body, &cfg);
        assert_eq!(body["thinking"]["type"], "adaptive");
        assert_eq!(body["output_config"]["effort"], "max");
        assert_eq!(body["anthropic_beta"][0], "context-1m-2025-08-07");
        // legacy 模型注入 enabled + budget。
        let mut body = json!({"model": "claude-sonnet-4-5", "max_tokens": 8000});
        apply(&mut body, &cfg);
        assert_eq!(body["thinking"]["type"], "enabled");
        assert_eq!(body["thinking"]["budget_tokens"], 7999);
        assert_eq!(body["anthropic_beta"][0], "interleaved-thinking-2025-05-14");
        // 已有 enabled budget 小于目标则提升。
        let mut body = json!({
            "model": "claude-sonnet-4-5",
            "max_tokens": 8000,
            "thinking": {"type": "enabled", "budget_tokens": 100}
        });
        apply(&mut body, &cfg);
        assert_eq!(body["thinking"]["budget_tokens"], 7999);
    }

    #[test]
    fn cache_injection_caps_at_four_and_keeps_existing() {
        let cfg = OptimizerConfig {
            enabled: true,
            thinking_optimizer: false,
            cache_injection: true,
        };
        let mut body = json!({
            "model": "claude-sonnet-4-5",
            "system": "sys",
            "tools": [{"name": "t1"}, {"name": "t2"}],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "a"}]},
                {"role": "assistant", "content": [{"type": "text", "text": "b"}]},
                {"role": "user", "content": [{"type": "text", "text": "c"}]},
                {"role": "assistant", "content": [{"type": "text", "text": "d"}]},
                {"role": "user", "content": [{"type": "text", "text": "e"}]}
            ]
        });
        apply(&mut body, &cfg);
        assert_eq!(count_existing(&body), 4);
        // system 字符串转数组并带 cache_control。
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
        assert!(body["tools"][1].get("cache_control").is_some());
        // 已有 4 个断点时不新增。
        let before = body.clone();
        apply(&mut body, &cfg);
        assert_eq!(body, before);
        assert_eq!(count_existing(&body), 4);
    }
}
