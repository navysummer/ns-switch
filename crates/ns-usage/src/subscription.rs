//! 官方订阅配额查询（Claude / Codex OAuth）—— 对齐 cc-switch `src-tauri/src/services/subscription.rs`。
//!
//! 纯 `curl` 子进程，无 HTTP 依赖；解析返回多档配额（5 小时 / 7 天 / 模型周限额），
//! `tiers_to_usage` 取最高利用率档位折算为单条 `Usage`（保留该档的重置时间与周期时长供 pace 计算）。

use crate::{Usage, parse_rfc3339_secs};

/// 单个配额档位。
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaTierLine {
    /// 档位名（`five_hour` / `seven_day` / `seven_day_opus` / `1_day` 等）。
    pub name: String,
    /// 利用率百分比（0–100）。
    pub utilization: f64,
    /// 重置时间（Unix 秒）。
    pub resets_at: Option<i64>,
    /// 周期时长（秒）。
    pub window_secs: Option<i64>,
}

const FIVE_HOURS: i64 = 5 * 3600;
const SEVEN_DAYS: i64 = 7 * 86400;

fn num(v: &serde_json::Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64())
}

fn parse_reset(v: &serde_json::Value, key: &str) -> Option<i64> {
    let r = v.get(key)?;
    if let Some(n) = r.as_i64() {
        return Some(n);
    }
    r.as_str().and_then(parse_rfc3339_secs)
}

/// 解析 Claude OAuth 用量接口（`/api/oauth/usage`）响应体。
pub fn parse_claude_usage(body: &serde_json::Value) -> Vec<QuotaTierLine> {
    let mut tiers: Vec<QuotaTierLine> = Vec::new();
    // 旧顶层窗口。
    let known: [(&str, i64); 4] = [
        ("five_hour", FIVE_HOURS),
        ("seven_day", SEVEN_DAYS),
        ("seven_day_opus", SEVEN_DAYS),
        ("seven_day_sonnet", SEVEN_DAYS),
    ];
    for (name, window) in known {
        let Some(w) = body.get(name) else { continue };
        let util = num(w, "utilization").or_else(|| num(w, "percent"));
        let Some(util) = util else { continue };
        tiers.push(QuotaTierLine {
            name: name.to_string(),
            utilization: util,
            resets_at: parse_reset(w, "resets_at"),
            window_secs: Some(window),
        });
    }
    // 新版 `limits[]`（按模型周限额；`percent` 字段）。
    if let Some(limits) = body.get("limits").and_then(|v| v.as_array()) {
        for limit in limits {
            let util = num(limit, "percent").or_else(|| num(limit, "utilization"));
            let Some(util) = util else { continue };
            let kind = limit.get("kind").and_then(|v| v.as_str()).unwrap_or("limit");
            let model = limit
                .get("scope")
                .and_then(|s| s.get("model"))
                .and_then(|m| m.get("display_name"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let name = if model.is_empty() {
                kind.to_string()
            } else {
                format!("{kind}_{}", model.to_lowercase().replace([' ', '.'], "_"))
            };
            if tiers.iter().any(|t| t.name == name) {
                continue;
            }
            let window = if kind.contains("week") { SEVEN_DAYS } else { FIVE_HOURS };
            tiers.push(QuotaTierLine {
                name,
                utilization: util,
                resets_at: parse_reset(limit, "resets_at"),
                window_secs: Some(window),
            });
        }
    }
    tiers
}

fn codex_tier_name(secs: i64) -> String {
    match secs {
        18000 => "five_hour".into(),
        604800 => "seven_day".into(),
        86400 => "1_day".into(),
        other => format!("{other}_secs"),
    }
}

/// 解析 Codex 用量接口（`chatgpt.com/backend-api/wham/usage`）响应体。
pub fn parse_codex_usage(body: &serde_json::Value) -> Vec<QuotaTierLine> {
    let mut tiers = Vec::new();
    let Some(rate_limit) = body.get("rate_limit") else {
        return tiers;
    };
    for key in ["primary_window", "secondary_window"] {
        let Some(w) = rate_limit.get(key) else { continue };
        let Some(used) = num(w, "used_percent") else { continue };
        let window = w.get("limit_window_seconds").and_then(|v| v.as_i64());
        // 未开始计时的窗口（已用 0 且窗口走过不足 60 秒）不返回重置时间。
        let mut resets_at = w.get("reset_at").and_then(|v| v.as_i64());
        if used == 0.0 {
            let after = w.get("reset_after_seconds").and_then(|v| v.as_i64());
            match (window, after) {
                (Some(win), Some(after)) if after > 0 && win - after >= 60 => {}
                _ => resets_at = None,
            }
        }
        let name = window
            .map(codex_tier_name)
            .unwrap_or_else(|| "unknown".into());
        tiers.push(QuotaTierLine {
            name,
            utilization: used,
            resets_at,
            window_secs: window,
        });
    }
    tiers
}

/// 读取 Claude OAuth access token（`~/.claude/.credentials.json` 的 `claudeAiOauth.accessToken`）。
pub fn read_claude_oauth_token(home: &std::path::Path) -> Option<String> {
    let p = home.join(".claude").join(".credentials.json");
    let text = std::fs::read_to_string(p).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("claudeAiOauth")
        .and_then(|o| o.get("accessToken"))
        .or_else(|| v.get("accessToken"))
        .and_then(|t| t.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 读取 Codex OAuth 凭据（`~/.codex/auth.json` → `tokens.access_token` + `tokens.account_id`）。
pub fn read_codex_oauth_creds(home: &std::path::Path) -> Option<(String, Option<String>)> {
    let p = home.join(".codex").join("auth.json");
    let text = std::fs::read_to_string(p).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let tokens = v.get("tokens")?;
    let token = tokens.get("access_token")?.as_str()?.trim().to_string();
    if token.is_empty() {
        return None;
    }
    let account = tokens
        .get("account_id")
        .and_then(|a| a.as_str())
        .map(|s| s.to_string());
    Some((token, account))
}

fn curl_get_json(url: &str, headers: &[(&str, &str)]) -> anyhow::Result<serde_json::Value> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-sS", "-m", "15", "-w", "\n%{http_code}", "-H", "Accept: application/json"]);
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.arg(url);
    let out = cmd.output().map_err(|e| anyhow::anyhow!("curl 启动失败: {e}"))?;
    if !out.status.success() {
        anyhow::bail!("curl 失败: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = match text.rfind('\n') {
        Some(i) => (&text[..i], text[i + 1..].trim()),
        None => (text.as_ref(), ""),
    };
    let code: u16 = code.parse().unwrap_or(0);
    if code == 401 || code == 403 {
        anyhow::bail!("认证失败（HTTP {code}），请重新登录");
    }
    if code == 0 || !(200..300).contains(&code) {
        anyhow::bail!("HTTP {code}: {}", body.chars().take(200).collect::<String>());
    }
    serde_json::from_str(body).map_err(|e| anyhow::anyhow!("解析响应失败: {e}"))
}

/// 查询 Claude 订阅配额（GET `/api/oauth/usage`）。
pub fn query_claude_usage(token: &str) -> anyhow::Result<Vec<QuotaTierLine>> {
    let auth = format!("Bearer {token}");
    let body = curl_get_json(
        "https://api.anthropic.com/api/oauth/usage",
        &[("Authorization", &auth), ("anthropic-beta", "oauth-2025-04-20")],
    )?;
    Ok(parse_claude_usage(&body))
}

/// 查询 Codex 订阅配额（GET `chatgpt.com/backend-api/wham/usage`）。
pub fn query_codex_usage(token: &str, account_id: Option<&str>) -> anyhow::Result<Vec<QuotaTierLine>> {
    let auth = format!("Bearer {token}");
    let mut headers: Vec<(&str, &str)> = vec![("Authorization", &auth), ("User-Agent", "codex-cli")];
    if let Some(id) = account_id {
        headers.push(("ChatGPT-Account-Id", id));
    }
    let body = curl_get_json("https://chatgpt.com/backend-api/wham/usage", &headers)?;
    Ok(parse_codex_usage(&body))
}

/// 多档配额折算为单条 `Usage`：取利用率最高档，保留该档重置时间与周期时长。
pub fn tiers_to_usage(tiers: &[QuotaTierLine], source: &str) -> Usage {
    let max_tier = tiers
        .iter()
        .max_by(|a, b| a.utilization.partial_cmp(&b.utilization).unwrap_or(std::cmp::Ordering::Equal));
    match max_tier {
        Some(t) => {
            let util = t.utilization.clamp(0.0, 100.0);
            Usage {
                total: Some(100.0),
                used: Some(util),
                remaining: Some((100.0 - util).max(0.0)),
                reset_at: t.resets_at,
                unit: "%".into(),
                currency: None,
                source: source.to_string(),
                window_secs: t.window_secs,
            }
        }
        None => Usage {
            source: format!("{source}：无可用配额档位"),
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_usage_windows_and_limits() {
        let body = serde_json::json!({
            "five_hour": {"utilization": 42.0, "resets_at": "2026-12-31T12:00:00Z"},
            "seven_day": {"utilization": 71.5, "resets_at": null},
            "limits": [
                {"kind": "weekly", "percent": 30.0, "resets_at": "2027-01-05T00:00:00Z",
                 "scope": {"model": {"display_name": "Opus 4.5"}}}
            ]
        });
        let tiers = parse_claude_usage(&body);
        assert_eq!(tiers.len(), 3, "{tiers:?}");
        let five = tiers.iter().find(|t| t.name == "five_hour").unwrap();
        assert_eq!(five.utilization, 42.0);
        assert_eq!(five.window_secs, Some(18000));
        assert!(five.resets_at.is_some());
        let seven = tiers.iter().find(|t| t.name == "seven_day").unwrap();
        assert_eq!(seven.utilization, 71.5);
        assert!(seven.resets_at.is_none());
        let opus = tiers.iter().find(|t| t.name.contains("opus")).unwrap();
        assert_eq!(opus.utilization, 30.0);
        assert_eq!(opus.window_secs, Some(604800));
        // 最高利用率档 → 71.5，且无重置时间。
        let u = tiers_to_usage(&tiers, "Claude 订阅配额");
        assert_eq!(u.used, Some(71.5));
        assert_eq!(u.remaining, Some(28.5));
        assert!(u.reset_at.is_none());
        assert_eq!(u.unit, "%");
    }

    #[test]
    fn parses_codex_usage_windows() {
        let body = serde_json::json!({
            "rate_limit": {
                "primary_window": {"used_percent": 25.0, "limit_window_seconds": 18000,
                                   "reset_at": 1900000000, "reset_after_seconds": 3600},
                "secondary_window": {"used_percent": 0.0, "limit_window_seconds": 604800,
                                     "reset_at": 1900500000, "reset_after_seconds": 604800}
            }
        });
        let tiers = parse_codex_usage(&body);
        assert_eq!(tiers.len(), 2);
        let p = &tiers[0];
        assert_eq!(p.name, "five_hour");
        assert_eq!(p.utilization, 25.0);
        assert_eq!(p.resets_at, Some(1900000000));
        assert_eq!(p.window_secs, Some(18000));
        // 0% 且窗口尚未开始 → 不返回重置时间。
        assert_eq!(tiers[1].name, "seven_day");
        assert!(tiers[1].resets_at.is_none());
        let u = tiers_to_usage(&tiers, "Codex 订阅配额");
        assert_eq!(u.used, Some(25.0));
        assert_eq!(u.reset_at, Some(1900000000));
        assert_eq!(u.window_secs, Some(18000));
    }

    #[test]
    fn reads_oauth_credentials_files() {
        let base = std::env::temp_dir().join(format!("ns-usage-cred-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join(".claude")).unwrap();
        std::fs::create_dir_all(base.join(".codex")).unwrap();
        std::fs::write(
            base.join(".claude/.credentials.json"),
            r#"{"claudeAiOauth":{"accessToken":"tok-claude"}}"#,
        )
        .unwrap();
        std::fs::write(
            base.join(".codex/auth.json"),
            r#"{"tokens":{"access_token":"tok-codex","account_id":"acct-1"}}"#,
        )
        .unwrap();
        assert_eq!(read_claude_oauth_token(&base).as_deref(), Some("tok-claude"));
        let (tok, acct) = read_codex_oauth_creds(&base).unwrap();
        assert_eq!(tok, "tok-codex");
        assert_eq!(acct.as_deref(), Some("acct-1"));
        let _ = std::fs::remove_dir_all(&base);
        assert!(read_claude_oauth_token(&base).is_none());
    }
}
