//! WorkBuddy 会话用量扫描（对照 cc-switch `services/session_usage_workbuddy.rs`）。
//!
//! 日志位置：`<data dir>/projects/<cwd>/<sessionId>.jsonl`（国内版 `~/.workbuddy`、
//! 国际版 `~/.workbuddy-ai`），子代理文件在 `<sessionId>/subagents/*.jsonl` 计入父会话。
//!
//! 一次模型请求的用量记在该请求最后一个事件的 `providerData.rawUsage` 上（assistant
//! `message` 或 `function_call`），按事件 `id` 去重。`rawUsage` 是 OpenAI 口径：
//! `prompt_tokens` 已含缓存命中，入库时扣除缓存读写得到「新输入」；`credit` 是积分不是
//! 美元，不计入费用。无 `rawUsage` 时回退 agents SDK 的 `providerData.usage`。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{DailyCount, ModelStats, RequestDetail};

/// 从 WorkBuddy 事件里提取的用量。
#[derive(Debug, Default, Clone, PartialEq)]
pub struct WbUsage {
    pub model: Option<String>,
    pub fresh_input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl WbUsage {
    fn is_empty(&self) -> bool {
        self.fresh_input == 0 && self.output == 0 && self.cache_read == 0 && self.cache_write == 0
    }
}

fn count(v: Option<&Value>, key: &str) -> u64 {
    v.and_then(|v| v.get(key))
        .and_then(|x| x.as_u64().or_else(|| x.as_i64().map(|n| n.max(0) as u64)))
        .unwrap_or(0)
}

fn strip_custom_prefix(model: &str) -> &str {
    match model.split_once(':') {
        Some((prefix, id)) if prefix.starts_with("custom-") && !id.trim().is_empty() => id.trim(),
        _ => model,
    }
}

fn role(record: &Value) -> &str {
    record
        .get("role")
        .and_then(Value::as_str)
        .or_else(|| {
            record
                .get("message")
                .and_then(|m| m.get("role"))
                .and_then(Value::as_str)
        })
        .unwrap_or("")
}

fn kind(record: &Value) -> &str {
    record.get("type").and_then(Value::as_str).unwrap_or("")
}

/// 从一条事件记录里提取用量（无用量字段返回 `None`）。
pub fn assistant_usage(record: &Value) -> Option<WbUsage> {
    if role(record) == "user" {
        return None;
    }
    let data = record.get("providerData");
    let model = data
        .and_then(|d| d.get("model").or_else(|| d.get("requestModelId")))
        .and_then(Value::as_str)
        .map(|m| strip_custom_prefix(m.trim()))
        .filter(|m| !m.is_empty())
        .map(str::to_string);
    let raw = data.and_then(|d| d.get("rawUsage"));
    if raw.is_some_and(Value::is_object) {
        let details = raw.and_then(|r| r.get("prompt_tokens_details"));
        let cache_read = [
            count(raw, "prompt_cache_hit_tokens"),
            count(raw, "cache_read_input_tokens"),
            count(raw, "cached_tokens"),
            count(details, "cached_tokens"),
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        let cache_write =
            count(raw, "cache_creation_input_tokens").max(count(raw, "prompt_cache_write_tokens"));
        return Some(WbUsage {
            model,
            fresh_input: count(raw, "prompt_tokens")
                .saturating_sub(cache_read)
                .saturating_sub(cache_write),
            output: count(raw, "completion_tokens"),
            cache_read,
            cache_write,
        });
    }
    // 回退 agents SDK usage（同样含缓存输入），只认 assistant message。
    if kind(record) != "message" || role(record) != "assistant" {
        return None;
    }
    let usage = data.and_then(|d| d.get("usage"))?;
    let cache_read = usage
        .get("inputTokensDetails")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|d| count(Some(d), "cached_tokens"))
        .sum::<u64>();
    Some(WbUsage {
        model,
        fresh_input: count(Some(usage), "inputTokens").saturating_sub(cache_read),
        output: count(Some(usage), "outputTokens"),
        cache_read,
        cache_write: 0,
    })
}

/// 纯函数：解析一段 WorkBuddy 会话 JSONL（`tool` 用于明细来源标记）。
pub fn parse_workbuddy_usage(
    text: &str,
    tool: &str,
) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    let mut seen_ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(usage) = assistant_usage(&record) else {
            continue;
        };
        if usage.is_empty() {
            continue;
        }
        // 同一请求的 rawUsage 可能出现在多条事件里：按事件 id 去重。
        if let Some(id) = record.get("id").and_then(Value::as_str) {
            if !seen_ids.insert(id.to_string()) {
                continue;
            }
        }
        let model = usage.model.clone().unwrap_or_else(|| "unknown".into());
        let ts_ms = record
            .get("timestamp")
            .and_then(Value::as_i64)
            .filter(|t| *t > 0)
            .map(|t| t as u64)
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += usage.fresh_input;
        e.output_tokens += usage.output;
        e.cache_read_tokens += usage.cache_read;
        details.push(RequestDetail {
            ts_ms,
            tool: tool.to_string(),
            model: model.clone(),
            input_tokens: usage.fresh_input,
            output_tokens: usage.output,
        });
        if ts_ms > 0 {
            let date = crate::session::date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += usage.fresh_input;
            d.output_tokens += usage.output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 纯函数：解析 CodeBuddy 会话 JSONL（仅 assistant message / function_call，
/// 按 `providerData.messageId + stepSeq` 去重，缺失时回退事件 id）。
pub fn parse_codebuddy_usage(
    text: &str,
    tool: &str,
) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let mut by_model: BTreeMap<String, ModelStats> = BTreeMap::new();
    let mut details = Vec::new();
    let mut daily: BTreeMap<String, DailyCount> = BTreeMap::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = kind(&record);
        let ok_kind = (kind == "message" && role(&record) == "assistant") || kind == "function_call";
        if !ok_kind {
            continue;
        }
        let Some(provider) = record.get("providerData") else {
            continue;
        };
        let Some(usage) = assistant_usage(&record) else {
            continue;
        };
        if usage.is_empty() {
            continue;
        }
        let session = record
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let request_id = match (
            provider.get("messageId").and_then(Value::as_str),
            provider.get("stepSeq").and_then(Value::as_i64),
        ) {
            (Some(m), Some(step)) => format!("{session}:{m}:{step}"),
            _ => match record.get("id").and_then(Value::as_str) {
                Some(id) => format!("{session}:{id}"),
                None => continue,
            },
        };
        if !seen.insert(request_id) {
            continue;
        }
        let model = usage.model.clone().unwrap_or_else(|| "unknown".into());
        let ts_ms = record
            .get("timestamp")
            .and_then(Value::as_i64)
            .filter(|t| *t > 0)
            .map(|t| t as u64)
            .unwrap_or(0);
        let e = by_model.entry(model.clone()).or_insert_with(|| ModelStats {
            model: model.clone(),
            ..Default::default()
        });
        e.requests += 1;
        e.input_tokens += usage.fresh_input;
        e.output_tokens += usage.output;
        e.cache_read_tokens += usage.cache_read;
        details.push(RequestDetail {
            ts_ms,
            tool: tool.to_string(),
            model: model.clone(),
            input_tokens: usage.fresh_input,
            output_tokens: usage.output,
        });
        if ts_ms > 0 {
            let date = crate::session::date_str(ts_ms);
            let d = daily.entry(date.clone()).or_insert_with(|| DailyCount {
                date,
                ..Default::default()
            });
            d.requests += 1;
            d.input_tokens += usage.fresh_input;
            d.output_tokens += usage.output;
        }
    }
    let mut stats: Vec<ModelStats> = by_model.into_values().collect();
    for st in &mut stats {
        st.cost_usd = crate::pricing::cost(
            &st.model,
            st.input_tokens,
            st.output_tokens,
            st.cache_read_tokens,
        );
    }
    (stats, details, daily.into_values().collect())
}

/// 扫描 CodeBuddy 会话用量（`~/.codebuddy/projects`）。
pub fn scan_codebuddy_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let root = home.join(".codebuddy").join("projects");
    let mut stats: Vec<ModelStats> = Vec::new();
    let mut details: Vec<RequestDetail> = Vec::new();
    let mut daily: Vec<DailyCount> = Vec::new();
    for (path, _parent) in usage_files(&root) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let (s, d, dl) = parse_codebuddy_usage(&text, "codebuddy");
        for st in s {
            if let Some(e) = stats.iter_mut().find(|e| e.model == st.model) {
                e.requests += st.requests;
                e.input_tokens += st.input_tokens;
                e.output_tokens += st.output_tokens;
                e.cache_read_tokens += st.cache_read_tokens;
                e.cost_usd = crate::pricing::cost(
                    &e.model,
                    e.input_tokens,
                    e.output_tokens,
                    e.cache_read_tokens,
                );
            } else {
                stats.push(st);
            }
        }
        details.extend(d);
        for x in dl {
            if let Some(e) = daily.iter_mut().find(|e| e.date == x.date) {
                e.requests += x.requests;
                e.input_tokens += x.input_tokens;
                e.output_tokens += x.output_tokens;
            } else {
                daily.push(x);
            }
        }
    }
    daily.sort_by(|a, b| a.date.cmp(&b.date));
    (stats, details, daily)
}

/// 收集 WorkBuddy 用量文件：`projects/*/*.jsonl` + `projects/*/<sid>/subagents/*.jsonl`。
fn usage_files(projects: &Path) -> Vec<(PathBuf, Option<String>)> {
    let mut files = Vec::new();
    let Ok(rd) = std::fs::read_dir(projects) else {
        return files;
    };
    for project in rd.flatten() {
        let Ok(entries) = std::fs::read_dir(project.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                files.push((path, None));
                continue;
            }
            // 子代理目录：<sessionId>/subagents/*.jsonl
            let Some(parent_id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
            else {
                continue;
            };
            let Ok(sub) = std::fs::read_dir(path.join("subagents")) else {
                continue;
            };
            for s in sub.flatten() {
                let sp = s.path();
                if sp.is_file() && sp.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    files.push((sp, Some(parent_id.clone())));
                }
            }
        }
    }
    files
}

/// 扫描 WorkBuddy 会话用量（`~/.workbuddy` 与 `~/.workbuddy-ai`）。
pub fn scan_workbuddy_usage(home: &Path) -> (Vec<ModelStats>, Vec<RequestDetail>, Vec<DailyCount>) {
    let roots: Vec<PathBuf> = [home.join(".workbuddy"), home.join(".workbuddy-ai")]
        .into_iter()
        .filter(|d| d.is_dir())
        .map(|d| d.join("projects"))
        .collect();
    let mut stats: Vec<ModelStats> = Vec::new();
    let mut details: Vec<RequestDetail> = Vec::new();
    let mut daily: Vec<DailyCount> = Vec::new();
    for root in roots {
        for (path, _parent) in usage_files(&root) {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let (s, d, dl) = parse_workbuddy_usage(&text, "workbuddy");
            for st in s {
                if let Some(e) = stats.iter_mut().find(|e| e.model == st.model) {
                    e.requests += st.requests;
                    e.input_tokens += st.input_tokens;
                    e.output_tokens += st.output_tokens;
                    e.cache_read_tokens += st.cache_read_tokens;
                    e.cost_usd = crate::pricing::cost(
                        &e.model,
                        e.input_tokens,
                        e.output_tokens,
                        e.cache_read_tokens,
                    );
                } else {
                    stats.push(st);
                }
            }
            details.extend(d);
            for x in dl {
                if let Some(e) = daily.iter_mut().find(|e| e.date == x.date) {
                    e.requests += x.requests;
                    e.input_tokens += x.input_tokens;
                    e.output_tokens += x.output_tokens;
                } else {
                    daily.push(x);
                }
            }
        }
    }
    daily.sort_by(|a, b| a.date.cmp(&b.date));
    (stats, details, daily)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_raw_usage_with_cache_and_dedups_by_event_id() {
        let jsonl = r#"{"id":"u1","type":"message","role":"user","timestamp":1792764360000,"content":"hi"}
{"id":"a1","type":"message","role":"assistant","timestamp":1792764364000,"providerData":{"model":"glm-test","requestModelId":"fast-model","rawUsage":{"prompt_tokens":1200,"completion_tokens":34,"prompt_cache_hit_tokens":1000,"prompt_cache_miss_tokens":200,"completion_thinking_tokens":5,"prompt_tokens_details":{"cached_tokens":1000}}},"sessionId":"wb-1"}
{"id":"a1","type":"function_call","timestamp":1792764364000,"providerData":{"model":"glm-test","rawUsage":{"prompt_tokens":1200,"completion_tokens":34,"prompt_cache_hit_tokens":1000}}}
{"id":"a2","type":"message","role":"assistant","timestamp":1792764370000,"providerData":{"requestModelId":"custom-local:deepseek-flash","rawUsage":{"prompt_tokens":10,"completion_tokens":2}}}
"#;
        let (stats, details, daily) = parse_workbuddy_usage(jsonl, "workbuddy");
        assert_eq!(stats.len(), 2);
        let glm = stats.iter().find(|s| s.model == "glm-test").unwrap();
        assert_eq!(glm.requests, 1);
        assert_eq!(glm.input_tokens, 200);
        assert_eq!(glm.output_tokens, 34);
        assert_eq!(glm.cache_read_tokens, 1000);
        let ds = stats.iter().find(|s| s.model == "deepseek-flash").unwrap();
        assert_eq!(ds.requests, 1);
        assert_eq!(ds.input_tokens, 10);
        assert_eq!(details.len(), 2);
        assert_eq!(details[0].tool, "workbuddy");
        assert_eq!(daily.len(), 1);
    }

    #[test]
    fn parses_codebuddy_steps_and_dedups_by_message_step() {
        let jsonl = r#"{"id":"a1","type":"message","role":"assistant","sessionId":"cb-1","timestamp":1792764364000,"providerData":{"messageId":"m1","stepSeq":1,"model":"hunyuan","rawUsage":{"prompt_tokens":300,"completion_tokens":20,"prompt_cache_hit_tokens":100}}}
{"id":"a2","type":"function_call","sessionId":"cb-1","timestamp":1792764364500,"providerData":{"messageId":"m1","stepSeq":1,"model":"hunyuan","rawUsage":{"prompt_tokens":300,"completion_tokens":20,"prompt_cache_hit_tokens":100}}}
{"id":"a3","type":"function_call","sessionId":"cb-1","timestamp":1792764365000,"providerData":{"messageId":"m1","stepSeq":2,"model":"hunyuan","rawUsage":{"prompt_tokens":400,"completion_tokens":30}}}
{"id":"u1","type":"message","role":"user","sessionId":"cb-1","providerData":{"model":"hunyuan","rawUsage":{"prompt_tokens":999,"completion_tokens":1}}}
"#;
        let (stats, details, _) = parse_codebuddy_usage(jsonl, "codebuddy");
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].requests, 2);
        assert_eq!(stats[0].input_tokens, 200 + 400);
        assert_eq!(stats[0].output_tokens, 50);
        assert_eq!(stats[0].cache_read_tokens, 100);
        assert_eq!(details.len(), 2);
        assert_eq!(details[0].tool, "codebuddy");
    }

    #[test]
    fn falls_back_to_agents_sdk_usage_without_raw_usage() {
        let jsonl = r#"{"id":"m1","type":"message","role":"assistant","timestamp":1792764364000,"providerData":{"model":"m","usage":{"inputTokens":500,"outputTokens":60,"inputTokensDetails":[{"cached_tokens":120}]}}}
{"id":"m2","type":"message","role":"user","providerData":{"model":"m","usage":{"inputTokens":999,"outputTokens":1}}}
"#;
        let (stats, details, _) = parse_workbuddy_usage(jsonl, "workbuddy");
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].input_tokens, 380);
        assert_eq!(stats[0].output_tokens, 60);
        assert_eq!(stats[0].cache_read_tokens, 120);
        assert_eq!(details.len(), 1);
    }

    #[test]
    fn scan_reads_projects_and_subagent_files() {
        let home = std::env::temp_dir().join(format!(
            "ns-usage-wb-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let proj = home.join(".workbuddy").join("projects").join("p1");
        std::fs::create_dir_all(proj.join("s1").join("subagents")).unwrap();
        std::fs::write(
            proj.join("s1.jsonl"),
            r#"{"id":"a1","type":"message","role":"assistant","timestamp":1792764364000,"providerData":{"model":"m1","rawUsage":{"prompt_tokens":100,"completion_tokens":10}}}"#,
        )
        .unwrap();
        std::fs::write(
            proj.join("s1").join("subagents").join("sub.jsonl"),
            r#"{"id":"a2","type":"message","role":"assistant","timestamp":1792764365000,"providerData":{"model":"m1","rawUsage":{"prompt_tokens":50,"completion_tokens":5}}}"#,
        )
        .unwrap();
        let (stats, details, _) = scan_workbuddy_usage(&home);
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].requests, 2);
        assert_eq!(stats[0].input_tokens, 150);
        assert_eq!(details.len(), 2);
        let _ = std::fs::remove_dir_all(&home);
    }
}
