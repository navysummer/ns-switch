//! ChatGPT workspace（组织）名称查询（对齐 cc-switch `services/codex_workspaces.rs`）。
//!
//! 名称不在 id_token 里，需调 `https://chatgpt.com/backend-api/wham/accounts/check`，
//! 返回 `chatgpt_account_id -> 名称`（个人空间名称为 `None`）。

use std::collections::BTreeMap;

const ACCOUNTS_CHECK_URL: &str = "https://chatgpt.com/backend-api/wham/accounts/check";

/// 解析 `wham/accounts/check` 响应体。
pub fn parse_workspace_names(body: &[u8]) -> Result<BTreeMap<String, Option<String>>, String> {
    let v: serde_json::Value =
        serde_json::from_slice(body).map_err(|e| format!("Failed to parse response: {e}"))?;
    let accounts = v
        .get("accounts")
        .and_then(|a| a.as_array())
        .ok_or_else(|| "响应缺少 accounts 数组".to_string())?;
    let mut out = BTreeMap::new();
    for entry in accounts {
        let Some(id) = entry.get("id").and_then(|i| i.as_str()) else {
            continue;
        };
        let name = entry
            .get("name")
            .and_then(|n| n.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.insert(id.to_string(), name);
    }
    Ok(out)
}

/// 从 `~/.codex/auth.json` 读 Codex OAuth 凭据（token + account id）。
pub fn read_codex_oauth(home: &std::path::Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(home.join(".codex").join("auth.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let tokens = v.get("tokens")?;
    let token = tokens
        .get("access_token")
        .and_then(|t| t.as_str())?
        .trim()
        .to_string();
    let account = tokens
        .get("account_id")
        .and_then(|a| a.as_str())
        .unwrap_or_default()
        .to_string();
    if token.is_empty() {
        return None;
    }
    Some((token, account))
}

/// 查询该登录可见的全部 workspace：`chatgpt_account_id -> 名称`。
pub fn fetch_workspace_names(
    token: &str,
    chatgpt_account_id: &str,
) -> Result<BTreeMap<String, Option<String>>, String> {
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "-m",
            "15",
            "-w",
            "\n%{http_code}",
            "-H",
            &format!("Authorization: Bearer {token}"),
            "-H",
            "User-Agent: codex-cli",
            "-H",
            "Accept: application/json",
            "-H",
            &format!("ChatGPT-Account-Id: {chatgpt_account_id}"),
            ACCOUNTS_CHECK_URL,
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
    if !(200..300).contains(&code) {
        return Err(format!("HTTP {code}"));
    }
    parse_workspace_names(body.as_bytes())
}

/// 读本机 Codex 凭据并查询 workspace 名称。
pub fn query_codex_workspaces(home: &std::path::Path) -> Result<BTreeMap<String, Option<String>>, String> {
    let (token, account) =
        read_codex_oauth(home).ok_or_else(|| "未找到 Codex 登录凭据（~/.codex/auth.json）".to_string())?;
    fetch_workspace_names(&token, &account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_named_and_personal_workspaces() {
        let names = parse_workspace_names(
            br#"{"accounts":[
                {"id":"ws-team","structure":"workspace","plan_type":"team","name":" Acme "},
                {"id":"ws-personal","structure":"personal","plan_type":"pro","name":null},
                {"id":"ws-blank","name":""}
            ],"default_account_id":"ws-team","account_ordering":[]}"#,
        )
        .unwrap();
        assert_eq!(names["ws-team"].as_deref(), Some("Acme"));
        assert_eq!(names["ws-personal"], None);
        assert_eq!(names["ws-blank"], None);
        assert!(parse_workspace_names(b"<html>").is_err());
        assert!(parse_workspace_names(b"{}").is_err());
    }

    #[test]
    fn reads_codex_oauth_credentials() {
        let dir = std::env::temp_dir().join(format!(
            "ns-codex-ws-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(dir.join(".codex")).unwrap();
        assert!(read_codex_oauth(&dir).is_none());
        std::fs::write(
            dir.join(".codex/auth.json"),
            r#"{"tokens":{"access_token":"tok-1","account_id":"acc-9"}}"#,
        )
        .unwrap();
        let (tok, acc) = read_codex_oauth(&dir).unwrap();
        assert_eq!(tok, "tok-1");
        assert_eq!(acc, "acc-9");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
