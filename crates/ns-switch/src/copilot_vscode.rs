//! Copilot CLI 原生供应商注册表 → VS Code 用户配置 `chatLanguageModels.json` 的单向投影。
//!
//! 对齐 cc-switch `src-tauri/src/copilot_vscode.rs` 与 `targets.rs`：
//! - 读取 Copilot CLI 的 `providers.json`（`COPILOT_PROVIDERS_CONFIG` / `COPILOT_HOME` / `~/.copilot`）；
//! - 投影为 VS Code 自定义模型分组（`vendor: customendpoint`，带 `nsSwitchCopilotCli` 归属键）；
//! - 发现 VS Code Stable / Insiders 的默认与命名 profile 目标文件；
//! - 合并写回：保留非本工具拥有的分组、替换本工具拥有的分组、同名冲突报错。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// 分组归属键（替换 cc-switch 的 `ccSwitchCopilotCli`）。
pub const OWNER: &str = "nsSwitchCopilotCli";
const LANGUAGE_MODELS_FILE: &str = "chatLanguageModels.json";
const PROFILE_STORAGE_FILE: &str = "storage.json";

/// Copilot CLI 数据目录（`COPILOT_HOME` 或 `~/.copilot`）。
pub fn copilot_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("COPILOT_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    home_dir().join(".copilot")
}

/// Copilot CLI 供应商文件（`COPILOT_PROVIDERS_CONFIG` 优先）。
pub fn providers_path() -> PathBuf {
    if let Some(p) = std::env::var_os("COPILOT_PROVIDERS_CONFIG").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    copilot_dir().join("providers.json")
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 一个可同步的 VS Code 目标（对应一个 profile 的 `chatLanguageModels.json`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VsCodeTarget {
    /// 稳定标识（目标文件的绝对路径字符串）。
    pub id: String,
    /// 版本：`stable` / `insiders`。
    pub edition: String,
    /// profile 名（默认 profile 为 `Default`）。
    pub profile: String,
    /// 目标文件路径。
    pub path: PathBuf,
    /// 是否默认 profile。
    pub is_default: bool,
}

/// 发现本机所有 VS Code profile 目标（稳定版 + Insiders）。
pub fn discover_vscode_targets() -> Vec<VsCodeTarget> {
    let mut roots: Vec<(String, PathBuf)> = Vec::new();
    if cfg!(target_os = "macos") {
        let support = home_dir().join("Library").join("Application Support");
        roots.push(("stable".into(), support.join("Code").join("User")));
        roots.push(("insiders".into(), support.join("Code - Insiders").join("User")));
    } else if cfg!(target_os = "windows") {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            roots.push(("stable".into(), appdata.join("Code").join("User")));
            roots.push(("insiders".into(), appdata.join("Code - Insiders").join("User")));
        }
    } else {
        let cfg_dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".config"));
        roots.push(("stable".into(), cfg_dir.join("Code").join("User")));
        roots.push(("insiders".into(), cfg_dir.join("Code - Insiders").join("User")));
    }
    discover_in(&roots)
}

/// 在给定 (edition, user_dir) 列表中发现目标（便于测试）。
pub fn discover_in(roots: &[(String, PathBuf)]) -> Vec<VsCodeTarget> {
    let mut out: Vec<VsCodeTarget> = Vec::new();
    for (edition, user_dir) in roots {
        if !user_dir.is_dir() {
            continue;
        }
        let default_path = user_dir.join(LANGUAGE_MODELS_FILE);
        out.push(VsCodeTarget {
            id: default_path.to_string_lossy().to_string(),
            edition: edition.clone(),
            profile: "Default".into(),
            path: default_path,
            is_default: true,
        });
        let storage = user_dir
            .join("globalStorage")
            .join(PROFILE_STORAGE_FILE);
        let Ok(text) = std::fs::read_to_string(&storage) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let Some(profiles) = v.get("userDataProfiles").and_then(|p| p.as_array()) else {
            continue;
        };
        for p in profiles {
            let location = p.get("location").and_then(|l| l.as_str()).unwrap_or("");
            if location.trim().is_empty() {
                continue;
            }
            let name = p
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or(location)
                .to_string();
            // 内建 Agents 窗口 profile 强制使用 user_dir 下的 languageModels 资源。
            let use_default_lm = location.replace('\\', "/") == "builtin/agents"
                || p.get("useDefaultFlags")
                    .and_then(|f| f.get("languageModels"))
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
            let dir = if use_default_lm {
                user_dir.clone()
            } else {
                user_dir.join("profiles").join(location)
            };
            let path = dir.join(LANGUAGE_MODELS_FILE);
            let id = path.to_string_lossy().to_string();
            if out.iter().any(|t| t.id == id) {
                continue;
            }
            out.push(VsCodeTarget {
                id,
                edition: edition.clone(),
                profile: name,
                path,
                is_default: false,
            });
        }
    }
    out.sort_by(|a, b| a.edition.cmp(&b.edition).then(a.profile.cmp(&b.profile)));
    out
}

fn invalid(msg: impl Into<String>) -> String {
    msg.into()
}

fn positive(model: &Value, key: &str, limit: &str) -> Option<u64> {
    model
        .get(key)
        .or_else(|| model.pointer(&format!("/capabilities/limits/{limit}")))
        .and_then(|value| {
            value.as_u64().or_else(|| {
                let number = value.as_f64()?;
                (number.fract() == 0.0 && (1.0..=u32::MAX as f64).contains(&number))
                    .then_some(number as u64)
            })
        })
        .filter(|n| *n > 0)
}

/// 按 API 类型补全 VS Code 端点后缀（避免 VS Code 自动加 `/v1`）。
pub fn endpoint(provider: &Value, api: &str) -> Result<String, String> {
    let base = provider["baseUrl"].as_str().unwrap_or_default();
    let mut url = parse_http_url(base)
        .ok_or_else(|| invalid("CLI 接口地址必须是 HTTP(S) 地址"))?;
    let path = url_path(&url);
    let path = path.trim_end_matches('/').to_string();
    let suffix = match api {
        "responses" => "/responses",
        "messages" => "/messages",
        _ => "/chat/completions",
    };
    let new_path = if path.ends_with(suffix) {
        path
    } else {
        let version_path = match provider["type"].as_str() {
            Some("azure") if path.ends_with("/openai") => "/v1",
            Some("azure") if !path.ends_with("/openai/v1") => "/openai/v1",
            _ if api == "messages" && !path.ends_with("/v1") => "/v1",
            _ => "",
        };
        format!("{path}{version_path}{suffix}")
    };
    set_url_path(&mut url, &new_path);
    Ok(url)
}

/// 极简 URL 解析：只支持 http(s)://host[:port][/path][?query]。
fn parse_http_url(raw: &str) -> Option<String> {
    let rest = raw
        .strip_prefix("http://")
        .map(|r| ("http://", r))
        .or_else(|| raw.strip_prefix("https://").map(|r| ("https://", r)))?;
    let (scheme, after) = rest;
    let (host_part, _) = after.split_once('?').unwrap_or((after, ""));
    let host = host_part.split('/').next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    let path = &host_part[host.len()..];
    Some(format!("{scheme}{host}{path}"))
}

fn url_path(url: &str) -> &str {
    let after_scheme = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    match after_scheme.find('/') {
        Some(i) => &after_scheme[i..],
        None => "",
    }
}

fn set_url_path(url: &mut String, new_path: &str) {
    let scheme_len = if url.starts_with("https://") {
        8
    } else if url.starts_with("http://") {
        7
    } else {
        0
    };
    let after = &url[scheme_len..];
    let host_len = after.find('/').unwrap_or(after.len());
    let base = url[..scheme_len + host_len].to_string();
    *url = format!("{base}{new_path}");
}

/// 把 Copilot CLI 的 `providers.json` 文档投影为 VS Code 自定义模型分组列表。
pub fn project(document: &Value) -> Result<Vec<Value>, String> {
    let Some(obj) = document.as_object() else {
        return Err(invalid("providers.json 必须是 JSON 对象"));
    };
    let providers = obj
        .get("providers")
        .and_then(|p| p.as_array())
        .ok_or_else(|| invalid("providers.json 缺少 providers 数组"))?;
    let empty = Vec::new();
    let models = obj
        .get("models")
        .and_then(|m| m.as_array())
        .unwrap_or(&empty);
    let mut groups = Vec::new();
    for provider in providers {
        let name = provider["name"].as_str().unwrap_or_default();
        let selected: Vec<&Value> = models
            .iter()
            .filter(|m| m["provider"] == name)
            .collect();
        if selected.is_empty() {
            continue;
        }
        for (key, known) in [
            ("type", &["openai", "azure", "anthropic"][..]),
            ("wireApi", &["completions", "responses"]),
            ("transport", &["http"]),
        ] {
            let Some(value) = provider.get(key) else {
                continue;
            };
            if !value.as_str().is_some_and(|v| known.contains(&v)) {
                let value = value.as_str().unwrap_or_default();
                return Err(format!(
                    "「{name}」的 {key}={value} 暂不能同步到 VS Code Copilot，请先调整 CLI 配置"
                ));
            }
        }
        if provider["hasBearerTokenProvider"] == true {
            return Err(format!(
                "「{name}」的 hasBearerTokenProvider 暂不能同步到 VS Code Copilot"
            ));
        }
        if provider
            .pointer("/azure/apiVersion")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        {
            return Err(format!(
                "「{name}」的 azure.apiVersion 暂不能同步到 VS Code Copilot"
            ));
        }
        let api = if provider["type"] == "anthropic" {
            "messages"
        } else if provider["wireApi"] == "responses" {
            "responses"
        } else {
            "chat-completions"
        };
        let url = endpoint(provider, api)?;
        let bearer = provider["bearerToken"].as_str().filter(|s| !s.is_empty());
        let api_key = provider["apiKey"].as_str().filter(|s| !s.is_empty());
        let mut auth_headers: Vec<(&str, String)> = Vec::new();
        if api == "messages" {
            if let Some(key) = api_key {
                auth_headers.push(("x-api-key", key.to_owned()));
            }
            if let Some(token) = bearer {
                auth_headers.push(("Authorization", format!("Bearer {token}")));
            }
        } else if let Some(token) = bearer {
            auth_headers.push(("Authorization", format!("Bearer {token}")));
        } else if let Some(key) = api_key {
            if provider["type"] == "azure" {
                auth_headers.push(("api-key", key.to_owned()));
            } else {
                auth_headers.push(("Authorization", format!("Bearer {key}")));
            }
        }
        if auth_headers.iter().any(|(_, v)| {
            v.contains("${input:") || v.contains("${apiKey}")
        }) {
            return Err(format!(
                "「{name}」的凭据使用了 VS Code secret 引用，暂不能同步"
            ));
        }
        let mut headers = provider["headers"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        if headers
            .values()
            .any(|v| v.as_str().is_some_and(|s| s.contains("${apiKey}")))
        {
            return Err(format!(
                "「{name}」的 headers 含 ${{apiKey}} 占位符，暂不能同步"
            ));
        }
        for (header, value) in auth_headers {
            if !headers
                .keys()
                .any(|custom| custom.eq_ignore_ascii_case(header))
            {
                headers.insert(header.into(), json!(value));
            }
        }
        let mut wire_ids: Vec<String> = Vec::new();
        let mut projected: Vec<Value> = Vec::new();
        for model in selected {
            let id = model["wireModel"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| model["id"].as_str())
                .unwrap_or_default()
                .to_string();
            if wire_ids.contains(&id) {
                return Err(format!("「{name}」存在重复 wireModel"));
            }
            wire_ids.push(id.clone());
            if model.get("systemMessage").is_some() {
                return Err(format!("「{name}」的 systemMessage 暂不能同步"));
            }
            let supports = &model["capabilities"]["supports"];
            let mut item = json!({
                "id": id,
                "name": model["name"].as_str().unwrap_or(model["id"].as_str().unwrap_or(&id)),
                "url": url,
                "apiType": api,
                "toolCalling": supports["tool_calls"].as_bool().or_else(|| supports["toolCalls"].as_bool()).unwrap_or(true),
                "vision": supports["vision"].as_bool().unwrap_or(false),
                "requestHeaders": headers,
            });
            for (key, limit, output) in [
                ("maxPromptTokens", "max_prompt_tokens", "maxInputTokens"),
                (
                    "maxContextWindowTokens",
                    "max_context_window_tokens",
                    "contextWindow",
                ),
                ("maxOutputTokens", "max_output_tokens", "maxOutputTokens"),
            ] {
                if let Some(value) = positive(model, key, limit) {
                    item[output] = json!(value);
                }
            }
            if item.get("maxOutputTokens").is_none() {
                let output = item["contextWindow"]
                    .as_u64()
                    .map(|context| 8192.min((context / 4).max(1)))
                    .unwrap_or(8192);
                item["maxOutputTokens"] = json!(output);
            }
            if item.get("maxInputTokens").is_none() && item.get("contextWindow").is_none() {
                item["maxInputTokens"] = json!(128_000);
            }
            if let (Some(context), Some(output)) = (
                item["contextWindow"].as_u64(),
                item["maxOutputTokens"].as_u64(),
            ) {
                if output >= context {
                    return Err(format!("「{name}」的 maxOutputTokens >= contextWindow"));
                }
            }
            for field in ["thinking", "streaming"] {
                if let Some(value) = supports[field].as_bool() {
                    item[field] = json!(value);
                }
            }
            if let Some(efforts) = supports["reasoning_effort"].as_array() {
                item["supportsReasoningEffort"] = json!(efforts);
            }
            if let Some(value) = supports.get("adaptive_thinking") {
                item["adaptiveThinking"] = json!(
                    value == true
                        || matches!(
                            value.as_str(),
                            Some("optional" | "required" | "adaptive_only")
                        )
                );
            }
            projected.push(item);
        }
        let mut group = Map::new();
        group.insert("name".into(), json!(format!("Copilot CLI · {name}")));
        group.insert("vendor".into(), json!("customendpoint"));
        group.insert("models".into(), Value::Array(projected));
        group.insert(OWNER.into(), json!(name));
        groups.push(Value::Object(group));
    }
    Ok(groups)
}

fn owned(group: &Value) -> bool {
    group["vendor"] == "customendpoint"
        && group.get(OWNER).and_then(Value::as_str).is_some()
}

/// 去掉 JSONC 注释（`//` 行注释与 `/* */` 块注释，忽略字符串内内容）。
pub fn strip_jsonc_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut in_string = false;
    let mut escape = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            out.push(c as char);
            if escape {
                escape = false;
            } else if c == b'\\' {
                escape = true;
            } else if c == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'/' {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                continue;
            }
        }
        // 保持 UTF-8 多字节字符完整：按字符拷贝。
        let ch = input[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// 去掉对象/数组末尾多余的逗号（JSONC 容错）。
fn strip_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escape = false;
    for (i, &c) in chars.iter().enumerate() {
        if in_string {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            continue;
        }
        if c == ',' {
            let next = chars[i + 1..].iter().find(|ch| !ch.is_whitespace());
            if matches!(next, Some(']') | Some('}')) {
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// 解析 VS Code `chatLanguageModels.json`（JSONC 数组，允许空/缺失）。
pub fn parse_language_models(source: &str) -> Result<Vec<Value>, String> {
    let cleaned = strip_trailing_commas(&strip_jsonc_comments(source));
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let v: Value = serde_json::from_str(trimmed)
        .map_err(|e| invalid(format!("VS Code 模型配置必须是有效的 JSONC 数组：{e}")))?;
    v.as_array()
        .cloned()
        .ok_or_else(|| invalid("VS Code 模型配置必须是 JSONC 数组"))
}

/// 合并分组：保留非本工具分组，替换本工具分组，同名未拥有分组报错。
pub fn merge_groups(existing: &[Value], groups: &[Value]) -> Result<Vec<Value>, String> {
    for group in existing {
        if !owned(group) && groups.iter().any(|next| next["name"] == group["name"]) {
            return Err(invalid(
                "VS Code 中已有同名的非联动分组，请先重命名",
            ));
        }
    }
    let mut merged: Vec<Value> = existing.iter().filter(|g| !owned(g)).cloned().collect();
    merged.extend(groups.iter().cloned());
    Ok(merged)
}

/// 同步一组分组到某目标文件；返回是否有改动。
pub fn sync_target(path: &Path, groups: &[Value]) -> Result<bool, String> {
    let before = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("读取 {} 失败: {e}", path.display())),
    };
    let source = before
        .as_deref()
        .map(|t| t.trim_start_matches('\u{feff}'))
        .unwrap_or("[]");
    let existing = parse_language_models(source)?;
    let merged = merge_groups(&existing, groups)?;
    let rendered = serde_json::to_string_pretty(&Value::Array(merged))
        .map_err(|e| e.to_string())?
        + "\n";
    if before.as_deref() == Some(rendered.as_str()) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &rendered).map_err(|e| format!("写入临时文件失败: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("替换 {} 失败: {e}", path.display()))?;
    Ok(true)
}

/// 读取 Copilot CLI 供应商文档并投影（文件缺失返回空分组）。
pub fn load_projected() -> Result<Vec<Value>, String> {
    let path = providers_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取 {} 失败: {e}", path.display())),
    };
    let doc: Value = serde_json::from_str(&text)
        .map_err(|e| invalid(format!("providers.json 解析失败：{e}")))?;
    project(&doc)
}

/// 同步到所选目标（`targets` 为空 = 全部已发现目标）。
/// 返回（已同步数量，错误列表）。
pub fn sync_to_targets(targets: &[String]) -> (usize, Vec<String>) {
    let groups = match load_projected() {
        Ok(g) => g,
        Err(e) => return (0, vec![e]),
    };
    let discovered = discover_vscode_targets();
    let selected: Vec<VsCodeTarget> = discovered
        .into_iter()
        .filter(|t| targets.is_empty() || targets.iter().any(|id| id == &t.id))
        .collect();
    let mut synced = 0usize;
    let mut errors = Vec::new();
    for t in selected {
        match sync_target(&t.path, &groups) {
            Ok(_) => synced += 1,
            Err(e) => errors.push(format!("{}: {e}", t.path.display())),
        }
    }
    (synced, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_doc() -> Value {
        json!({
            "providers": [
                {"name": "byok", "type": "openai", "baseUrl": "https://api.example.com/v1", "apiKey": "k1"},
                {"name": "claude-relay", "type": "anthropic", "baseUrl": "https://relay.example.com", "bearerToken": "b1", "headers": {"X-Test": "1"}}
            ],
            "models": [
                {"id": "m1", "provider": "byok", "name": "Model One",
                 "capabilities": {"limits": {"max_context_window_tokens": 200000, "max_output_tokens": 8192}, "supports": {"tool_calls": true, "vision": true}}},
                {"id": "m2", "provider": "claude-relay", "name": "Claude Relay", "wireModel": "claude-sonnet-4"}
            ]
        })
    }

    #[test]
    fn endpoint_appends_api_suffix() {
        let openai = json!({"type": "openai", "baseUrl": "https://api.example.com/v1"});
        assert_eq!(
            endpoint(&openai, "chat-completions").unwrap(),
            "https://api.example.com/v1/chat/completions"
        );
        let already = json!({"baseUrl": "https://api.example.com/v1/chat/completions"});
        assert_eq!(
            endpoint(&already, "chat-completions").unwrap(),
            "https://api.example.com/v1/chat/completions"
        );
        let anthropic = json!({"type": "anthropic", "baseUrl": "https://relay.example.com"});
        assert_eq!(
            endpoint(&anthropic, "messages").unwrap(),
            "https://relay.example.com/v1/messages"
        );
        let resp = json!({"baseUrl": "https://api.example.com", "wireApi": "responses"});
        assert_eq!(
            endpoint(&resp, "responses").unwrap(),
            "https://api.example.com/responses"
        );
        assert!(endpoint(&json!({"baseUrl": "ftp://x"}), "chat-completions").is_err());
    }

    #[test]
    fn projects_providers_and_models() {
        let groups = project(&sample_doc()).unwrap();
        assert_eq!(groups.len(), 2, "{groups:?}");
        let g0 = &groups[0];
        assert_eq!(g0["name"], "Copilot CLI · byok");
        assert_eq!(g0["vendor"], "customendpoint");
        assert_eq!(g0[OWNER], "byok");
        let m0 = &g0["models"][0];
        assert_eq!(m0["id"], "m1");
        assert_eq!(m0["url"], "https://api.example.com/v1/chat/completions");
        assert_eq!(m0["apiType"], "chat-completions");
        assert_eq!(m0["contextWindow"], 200000);
        assert_eq!(m0["maxOutputTokens"], 8192);
        assert_eq!(m0["vision"], true);
        assert_eq!(m0["requestHeaders"]["Authorization"], "Bearer k1");
        let g1 = &groups[1];
        let m1 = &g1["models"][0];
        assert_eq!(m1["id"], "claude-sonnet-4");
        assert_eq!(m1["apiType"], "messages");
        assert_eq!(m1["url"], "https://relay.example.com/v1/messages");
        assert_eq!(m1["requestHeaders"]["Authorization"], "Bearer b1");
        assert_eq!(m1["requestHeaders"]["X-Test"], "1");
        assert_eq!(m1["maxInputTokens"], 128000);
        assert_eq!(m1["maxOutputTokens"], 8192);
    }

    #[test]
    fn rejects_unsupported_provider_fields() {
        let doc = json!({
            "providers": [{"name": "p", "type": "ollama", "baseUrl": "https://x"}],
            "models": [{"id": "m", "provider": "p"}]
        });
        assert!(project(&doc).unwrap_err().contains("type=ollama"));
        let dup = json!({
            "providers": [{"name": "p", "baseUrl": "https://x"}],
            "models": [
                {"id": "same", "provider": "p"},
                {"id": "same", "provider": "p"}
            ]
        });
        assert!(project(&dup).unwrap_err().contains("重复"));
    }

    #[test]
    fn parses_jsonc_and_merges_preserving_unowned() {
        let source = r#"[
          // 用户自建分组
          {"name":"user-group","vendor":"customendpoint","models":[]},
          {"name":"Copilot CLI · byok","vendor":"customendpoint","nsSwitchCopilotCli":"byok","models":[]},
        ]"#;
        let existing = parse_language_models(source).unwrap();
        assert_eq!(existing.len(), 2);
        let groups = project(&sample_doc()).unwrap();
        let merged = merge_groups(&existing, &groups).unwrap();
        assert_eq!(merged.len(), 3, "{merged:?}");
        assert_eq!(merged[0]["name"], "user-group");
        assert_eq!(merged[1]["name"], "Copilot CLI · byok");
        // 同名未拥有分组报错
        let conflict = vec![json!({"name":"Copilot CLI · byok","vendor":"other","models":[]})];
        assert!(merge_groups(&conflict, &groups).unwrap_err().contains("同名"));
    }

    #[test]
    fn sync_target_writes_atomically_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!(
            "ns-copilot-vscode-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chatLanguageModels.json");
        std::fs::write(&path, "[\n  // 注释\n  {\"name\":\"keep\",\"vendor\":\"other\",\"models\":[]},\n]\n")
            .unwrap();
        let groups = project(&sample_doc()).unwrap();
        assert!(sync_target(&path, &groups).unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        let parsed: Value = serde_json::from_str(&text).unwrap();
        let arr = parsed.as_array().unwrap();
        assert_eq!(arr.len(), 3, "{arr:?}");
        assert_eq!(arr[0]["name"], "keep");
        // 再同步无改动
        assert!(!sync_target(&path, &groups).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn discovers_default_and_named_profiles() {
        let base = std::env::temp_dir().join(format!(
            "ns-copilot-vscode-discover-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let user_dir = base.join("Code").join("User");
        std::fs::create_dir_all(user_dir.join("globalStorage")).unwrap();
        std::fs::write(
            user_dir.join("globalStorage").join("storage.json"),
            r#"{"userDataProfiles":[
                {"location":"p1","name":"Work","useDefaultFlags":{"languageModels":false}},
                {"location":"builtin/agents","name":"Agents"}
            ]}"#,
        )
        .unwrap();
        let targets = discover_in(&[("stable".into(), user_dir.clone())]);
        // builtin/agents 与默认 profile 共用同一文件（按路径去重）。
        assert_eq!(targets.len(), 2, "{targets:?}");
        let default = targets.iter().find(|t| t.is_default).unwrap();
        assert_eq!(default.path, user_dir.join("chatLanguageModels.json"));
        let work = targets.iter().find(|t| t.profile == "Work").unwrap();
        assert_eq!(
            work.path,
            user_dir.join("profiles").join("p1").join("chatLanguageModels.json")
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
