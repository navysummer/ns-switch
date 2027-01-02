//! GitHub Copilot 官方配额查询 —— 对齐 cc-switch `commands/provider.rs` 的 Copilot 分支
//! （`GET https://api.github.com/copilot_internal/user` → `quota_snapshots.premium_interactions`）。

use crate::Usage;

/// 读取 GitHub Copilot OAuth token（`~/.config/github-copilot/hosts.json` 的 `github.com.oauth_token`）。
pub fn read_copilot_token(home: &std::path::Path) -> Option<String> {
    let p = home
        .join(".config")
        .join("github-copilot")
        .join("hosts.json");
    let text = std::fs::read_to_string(p).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("github.com")
        .and_then(|g| g.get("oauth_token"))
        .and_then(|t| t.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn date_to_unix_secs(date: &str) -> Option<i64> {
    let mut it = date.trim().split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86400)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// 解析 Copilot 用量响应体（`quota_snapshots.premium_interactions`）。
pub fn copilot_usage_to_usage(body: &serde_json::Value) -> Usage {
    let premium = body
        .get("quota_snapshots")
        .and_then(|s| s.get("premium_interactions"));
    let entitlement = premium
        .and_then(|p| p.get("entitlement"))
        .and_then(|v| v.as_f64());
    let remaining = premium
        .and_then(|p| p.get("remaining"))
        .and_then(|v| v.as_f64());
    let reset_at = body
        .get("quota_reset_date")
        .and_then(|v| v.as_str())
        .and_then(date_to_unix_secs);
    let plan = body
        .get("copilot_plan")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match (entitlement, remaining) {
        (Some(total), Some(remain)) => Usage {
            total: Some(total),
            remaining: Some(remain),
            used: Some((total - remain).max(0.0)),
            reset_at,
            unit: "premium".into(),
            currency: None,
            source: format!("Copilot 官方配额（{plan}）"),
            window_secs: None,
        },
        _ => Usage {
            source: format!("Copilot 配额响应缺少 premium_interactions（plan: {plan}）"),
            ..Default::default()
        },
    }
}

/// 查询 GitHub Copilot 官方配额（curl 子进程）。
pub fn query_copilot_usage(token: &str) -> anyhow::Result<Usage> {
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "-m",
            "15",
            "-w",
            "\n%{http_code}",
            "-H",
            &format!("Authorization: token {token}"),
            "-H",
            "Accept: application/json",
            "-H",
            "User-Agent: GitHubCopilotChat/0.26.7",
            "-H",
            "Editor-Version: vscode/1.99.3",
            "-H",
            "X-GitHub-Api-Version: 2022-11-28",
            "https://api.github.com/copilot_internal/user",
        ])
        .output()
        .map_err(|e| anyhow::anyhow!("curl 启动失败: {e}"))?;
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
        anyhow::bail!("认证失败（HTTP {code}），请重新登录 Copilot");
    }
    if code == 0 || !(200..300).contains(&code) {
        anyhow::bail!("HTTP {code}: {}", body.chars().take(200).collect::<String>());
    }
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| anyhow::anyhow!("解析响应失败: {e}"))?;
    Ok(copilot_usage_to_usage(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_copilot_quota_response() {
        let body = serde_json::json!({
            "copilot_plan": "individual",
            "quota_reset_date": "2027-01-01",
            "quota_snapshots": {
                "premium_interactions": {"entitlement": 300, "remaining": 120}
            }
        });
        let u = copilot_usage_to_usage(&body);
        assert_eq!(u.total, Some(300.0));
        assert_eq!(u.remaining, Some(120.0));
        assert_eq!(u.used, Some(180.0));
        assert_eq!(u.unit, "premium");
        assert!(u.source.contains("individual"));
        assert_eq!(u.reset_at, Some(1798761600)); // 2027-01-01T00:00:00Z
        // 缺少快照 → 返回提示性 Usage。
        let empty = copilot_usage_to_usage(&serde_json::json!({"copilot_plan": "free"}));
        assert!(empty.total.is_none());
        assert!(empty.source.contains("free"));
    }

    #[test]
    fn reads_copilot_token_file() {
        let base = std::env::temp_dir().join(format!("ns-usage-copilot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join(".config/github-copilot")).unwrap();
        std::fs::write(
            base.join(".config/github-copilot/hosts.json"),
            r#"{"github.com":{"oauth_token":"gho_test_token","user":"me"}}"#,
        )
        .unwrap();
        assert_eq!(read_copilot_token(&base).as_deref(), Some("gho_test_token"));
        let _ = std::fs::remove_dir_all(&base);
        assert!(read_copilot_token(&base).is_none());
    }
}
