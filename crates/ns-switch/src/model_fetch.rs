//! 供应商模型列表拉取（对齐 cc-switch `services/model_fetch.rs` 核心能力）：
//! 通过 OpenAI 兼容的 `GET <base>/v1/models` 或 Anthropic `/v1/models` 端点
//! 获取供应商可用模型列表（curl 子进程，无 HTTP 依赖）。

/// 获取到的模型信息。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FetchedModel {
    pub id: String,
    pub owned_by: Option<String>,
}

/// 解析模型列表响应：兼容 OpenAI 风格 `data[].id` 与 Codex 远端目录
/// `models[].slug` / `models[].id`，去重并按 id 排序。
pub fn parse_models_response(text: &str) -> Result<Vec<FetchedModel>, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("响应不是合法 JSON: {e}"))?;
    if let Some(err) = v.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .or_else(|| err.as_str())
            .unwrap_or("未知错误");
        return Err(format!("接口返回错误: {msg}"));
    }
    let mut out: Vec<FetchedModel> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(arr) = v.get("data").and_then(|d| d.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|i| i.as_str()) {
                if !id.is_empty() && seen.insert(id.to_string()) {
                    out.push(FetchedModel {
                        id: id.to_string(),
                        owned_by: item
                            .get("owned_by")
                            .and_then(|o| o.as_str())
                            .map(str::to_string),
                    });
                }
            }
        }
    }
    if let Some(arr) = v.get("models").and_then(|d| d.as_array()) {
        for item in arr {
            let id = item
                .get("slug")
                .and_then(|i| i.as_str())
                .or_else(|| item.get("id").and_then(|i| i.as_str()))
                .or_else(|| item.as_str());
            if let Some(id) = id {
                if !id.is_empty() && seen.insert(id.to_string()) {
                    out.push(FetchedModel {
                        id: id.to_string(),
                        owned_by: item
                            .get("owned_by")
                            .and_then(|o| o.as_str())
                            .map(str::to_string),
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// 把供应商端点转换为模型列表 URL。
///
/// 规则：去掉已知端点后缀（`/chat/completions`、`/responses`、`/messages`、
/// `/models`）；路径末段不是版本段（`v1`/`v2`/…）时补 `/v1`；最后拼 `/models`。
pub fn models_url(endpoint: &str) -> String {
    let trimmed = endpoint.trim().trim_end_matches('/');
    let mut base = trimmed.to_string();
    for suffix in ["/chat/completions", "/responses", "/messages", "/models"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.to_string();
            break;
        }
    }
    let last_seg = base.rsplit('/').next().unwrap_or("");
    let is_version_seg = last_seg.len() >= 2
        && last_seg.starts_with('v')
        && last_seg[1..].chars().all(|c| c.is_ascii_digit());
    if !is_version_seg {
        base.push_str("/v1");
    }
    format!("{base}/models")
}

/// 是否应附带 Anthropic 专属头（`x-api-key` + `anthropic-version`）。
fn wants_anthropic(endpoint: &str, api_format: &str) -> bool {
    api_format == "anthropic"
        || endpoint.contains("anthropic.com")
        || endpoint.ends_with("/v1/messages")
        || endpoint.ends_with("/messages")
}

/// 拉取供应商模型列表（`curl -sS -m 15`）。`endpoint` 可为对话端点或 base URL。
pub fn fetch_models(
    endpoint: &str,
    api_key: &str,
    api_format: &str,
) -> Result<Vec<FetchedModel>, String> {
    let endpoint = endpoint.trim();
    if endpoint.is_empty() {
        return Err("请先填写接口地址".into());
    }
    let url = models_url(endpoint);
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-sS", "-m", "15", "-w", "\n%{http_code}"]);
    let anthropic = wants_anthropic(endpoint, api_format);
    if !api_key.trim().is_empty() {
        if anthropic {
            cmd.args(["-H", &format!("x-api-key: {}", api_key.trim())]);
            cmd.args(["-H", "anthropic-version: 2023-06-01"]);
        } else {
            cmd.args(["-H", &format!("Authorization: Bearer {}", api_key.trim())]);
        }
    }
    cmd.arg(&url);
    let out = cmd.output().map_err(|e| format!("执行 curl 失败: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("请求失败: {}", stderr.trim()));
    }
    // 分离末尾 HTTP 状态码行。
    let (body, code) = match stdout.rsplit_once('\n') {
        Some((body, code)) => (body, code.trim()),
        None => (stdout.as_ref(), ""),
    };
    if !code.is_empty() && code != "200" {
        let hint = if code == "401" || code == "403" {
            "（鉴权失败，请检查 API 密钥）"
        } else if code == "404" {
            "（端点不支持 /models）"
        } else {
            ""
        };
        let brief: String = body.chars().take(160).collect();
        return Err(format!("HTTP {code} {hint} {brief}"));
    }
    let models = parse_models_response(body)?;
    if models.is_empty() {
        return Err("接口返回了空的模型列表".into());
    }
    Ok(models)
}

/// Codex OAuth 模型目录地址（非 OpenAI 兼容 `/v1/models`）。
pub const CODEX_OAUTH_MODELS_URL: &str = "https://chatgpt.com/backend-api/codex/models";
/// Codex 客户端版本（对齐 cc-switch：目录门控需 >= 0.169.0）。
pub const CODEX_OAUTH_CLIENT_VERSION: &str = "0.169.0";
/// Codex OAuth 请求 originator。
pub const CODEX_OAUTH_ORIGINATOR: &str = "codex_cli_rs";

/// 解析 Codex OAuth 模型目录响应（`data` / `models` / `items` / 顶层数组 + 对象映射）。
pub fn parse_codex_oauth_models(value: &serde_json::Value) -> Vec<FetchedModel> {
    let entries = value
        .get("data")
        .and_then(|v| v.as_array())
        .or_else(|| value.get("models").and_then(|v| v.as_array()))
        .or_else(|| value.get("items").and_then(|v| v.as_array()))
        .or_else(|| value.as_array());
    let mut models = Vec::new();
    if let Some(entries) = entries {
        for entry in entries {
            push_codex_model_entry(&mut models, entry, None);
        }
    }
    if let Some(model_map) = value.get("models").and_then(|v| v.as_object()) {
        for (key, entry) in model_map {
            push_codex_model_entry(&mut models, entry, Some(key));
        }
    }
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    models
}

fn push_codex_model_entry(
    models: &mut Vec<FetchedModel>,
    entry: &serde_json::Value,
    fallback_id: Option<&str>,
) {
    if let Some(id) = entry
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        models.push(FetchedModel {
            id: id.to_string(),
            owned_by: Some("Codex".into()),
        });
        return;
    }
    let Some(obj) = entry.as_object() else {
        if let Some(id) = fallback_id.map(str::trim).filter(|id| !id.is_empty()) {
            models.push(FetchedModel {
                id: id.to_string(),
                owned_by: Some("Codex".into()),
            });
        }
        return;
    };
    let text_field = |keys: &[&str]| -> Option<String> {
        keys.iter()
            .filter_map(|k| obj.get(*k))
            .filter_map(|v| v.as_str())
            .map(str::trim)
            .find(|s| !s.is_empty())
            .map(str::to_string)
    };
    let Some(id) = text_field(&["slug", "id", "model", "name"]).or_else(|| {
        fallback_id
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
    }) else {
        return;
    };
    let owned_by = text_field(&[
        "owned_by", "ownedBy", "provider", "vendor", "category", "owner",
    ])
    .or_else(|| Some("Codex".into()));
    models.push(FetchedModel { id, owned_by });
}

/// 拉取 Codex OAuth 模型列表（`chatgpt.com/backend-api/codex/models`）。
pub fn fetch_codex_oauth_models(
    token: &str,
    account_id: &str,
) -> Result<Vec<FetchedModel>, String> {
    let url = format!(
        "{CODEX_OAUTH_MODELS_URL}?client_version={CODEX_OAUTH_CLIENT_VERSION}"
    );
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "-m",
            "15",
            "-w",
            "\n%{http_code}",
            "-H",
            &format!("Authorization: Bearer {}", token.trim()),
            "-H",
            &format!("originator: {CODEX_OAUTH_ORIGINATOR}"),
            "-H",
            &format!("version: {CODEX_OAUTH_CLIENT_VERSION}"),
            "-H",
            &format!("chatgpt-account-id: {}", account_id.trim()),
            &url,
        ])
        .output()
        .map_err(|e| format!("执行 curl 失败: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "curl 失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (body, code) = stdout.rsplit_once('\n').unwrap_or((&stdout, ""));
    let code = code.trim().parse::<u16>().unwrap_or(0);
    if code == 401 {
        return Err(format!("未授权（HTTP 401）：{}", truncate_body(body)));
    }
    if !(200..300).contains(&code) {
        return Err(format!("HTTP {code}: {}", truncate_body(body)));
    }
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("解析响应失败: {e}"))?;
    Ok(parse_codex_oauth_models(&v))
}

fn truncate_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.chars().count() <= 512 {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(512).collect();
        s.push_str("...");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_url_handles_common_endpoints() {
        assert_eq!(
            models_url("https://api.anthropic.com"),
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            models_url("https://api.anthropic.com/v1/messages"),
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            models_url("https://api.openai.com/v1/"),
            "https://api.openai.com/v1/models"
        );
        assert_eq!(
            models_url("https://api.openai.com/v1/chat/completions"),
            "https://api.openai.com/v1/models"
        );
        assert_eq!(
            models_url("https://api.openai.com/v1/responses"),
            "https://api.openai.com/v1/models"
        );
        assert_eq!(
            models_url("https://open.bigmodel.cn/api/paas/v4/chat/completions"),
            "https://open.bigmodel.cn/api/paas/v4/models"
        );
        assert_eq!(
            models_url("https://api.example.com/api/v1/models"),
            "https://api.example.com/api/v1/models"
        );
    }

    #[test]
    fn parses_openai_and_codex_model_lists() {
        let openai = r#"{"object":"list","data":[
            {"id":"gpt-5","owned_by":"openai"},
            {"id":"gpt-4o","owned_by":"openai"},
            {"id":"gpt-5","owned_by":"dup"}
        ]}"#;
        let list = parse_models_response(openai).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "gpt-4o");
        assert_eq!(list[1].id, "gpt-5");
        assert_eq!(list[1].owned_by.as_deref(), Some("openai"));

        let codex = r#"{"models":[{"slug":"glm-5.2"},{"id":"glm-4.6"}]}"#;
        let list = parse_models_response(codex).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "glm-4.6");
        assert_eq!(list[1].id, "glm-5.2");

        let err = parse_models_response(r#"{"error":{"message":"invalid api key"}}"#).unwrap_err();
        assert!(err.contains("invalid api key"), "{err}");
    }

    #[test]
    fn parses_codex_oauth_catalog_shapes() {
        let v = serde_json::json!({
            "models": [
                {"slug": "gpt-6.2-astra", "display_name": "GPT-6.2 Astra"},
                {"slug": "gpt-6-sol", "minimal_client_version": "0.155.0"},
                {"slug": "gpt-6.1-sol", "minimal_client_version": "0.153.0"}
            ]
        });
        let list = parse_codex_oauth_models(&v);
        let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["gpt-6-sol", "gpt-6.1-sol", "gpt-6.2-astra"]);
        assert_eq!(list[0].owned_by.as_deref(), Some("Codex"));

        // 顶层数组 + 对象映射
        let v2 = serde_json::json!({"data": ["alpha"], "models": {"beta": {"name": "Beta"}}});
        let list2 = parse_codex_oauth_models(&v2);
        let ids2: Vec<&str> = list2.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids2, vec!["Beta", "alpha"]);
    }

    #[test]
    fn codex_oauth_client_identity_constants() {
        assert_eq!(CODEX_OAUTH_ORIGINATOR, "codex_cli_rs");
        let parts: Vec<u32> = CODEX_OAUTH_CLIENT_VERSION
            .split('.')
            .map(|p| p.parse().unwrap())
            .collect();
        assert!(parts.as_slice() >= [0, 169, 0].as_slice());
    }
}
