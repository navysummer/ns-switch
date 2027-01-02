//! Claude 多账号授权中心（对齐 cc-switch `services/claude_account` 的核心能力）：
//! 收录 Claude Code 当前登录凭据到本机账号表，支持一键切换（写回 live 凭据）
//! 与按账号查询 OAuth 订阅额度。账号表仅本机保存（`~/.ns-switch/claude_accounts.json`，0600）。
//!
//! 凭据来源：
//! - 优先环境变量 `NS_SWITCH_CLAUDE_CREDS_FILE` 指定的文件（测试/自定义）；
//! - 否则读 `~/.claude/.credentials.json`；
//! - macOS 上文件不存在时回退系统钥匙串 `Claude Code-credentials`（`security` CLI）。
//!
//! 切换写回：写 `~/.claude/.credentials.json`（0600）；macOS 同时写系统钥匙串，
//! 保证 Claude Code 读到的就是目标账号。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ns_usage::Usage;

const STORE_FILENAME: &str = "claude_accounts.json";
const KEYCHAIN_SERVICE: &str = "Claude Code-credentials";

/// 一个被收录的 Claude 账号。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct ClaudeAccount {
    /// 账号标识（`accountUuid:orgUuid`，缺失时用邮箱或凭据摘要）。
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub org_name: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    /// 凭据文件原文（JSON 字符串）。
    pub raw: String,
    /// 收录时间（Unix 秒）。
    #[serde(default)]
    pub added_at: i64,
    /// 最近切换时间（Unix 秒）。
    #[serde(default)]
    pub last_used_at: Option<i64>,
    /// 最近一次额度查询摘要（如「5h 12% · 周 30%」）。
    #[serde(default)]
    pub quota_summary: Option<String>,
}

/// 账号表。
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ClaudeAccountsStore {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub accounts: BTreeMap<String, ClaudeAccount>,
    #[serde(default)]
    pub current: Option<String>,
}

/// 账号表路径：`NS_SWITCH_HOME` 优先，否则 `~/.ns-switch/claude_accounts.json`。
pub fn store_path() -> PathBuf {
    let dir = match std::env::var_os("NS_SWITCH_HOME").filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => home_dir().join(".ns-switch"),
    };
    dir.join(STORE_FILENAME)
}

/// 用户主目录（`HOME`）。
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 读取账号表（不存在/损坏返回空表）。
pub fn load_store(path: &Path) -> ClaudeAccountsStore {
    let Ok(text) = std::fs::read_to_string(path) else {
        return ClaudeAccountsStore::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// 原子保存账号表（0600）。
pub fn save_store(path: &Path, store: &ClaudeAccountsStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let text = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("写入失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("保存失败: {e}"))
}

/// live 凭据文件路径（环境变量覆盖优先）。
pub fn live_creds_path(home: &Path) -> PathBuf {
    if let Some(p) = std::env::var_os("NS_SWITCH_CLAUDE_CREDS_FILE").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    home.join(".claude").join(".credentials.json")
}

fn keychain_account() -> String {
    let user = std::env::var("USER").unwrap_or_default();
    let valid = !user.is_empty()
        && user
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if valid {
        user
    } else {
        "claude-code-user".into()
    }
}

fn keychain_read() -> Option<String> {
    let out = std::process::Command::new("security")
        .args(["find-generic-password", "-s", KEYCHAIN_SERVICE, "-w"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!raw.is_empty()).then_some(raw)
}

fn keychain_write(raw: &str) -> Result<(), String> {
    let account = keychain_account();
    let out = std::process::Command::new("security")
        .args([
            "add-generic-password",
            "-U",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            &account,
            "-w",
            raw,
        ])
        .output()
        .map_err(|e| format!("执行 security 失败: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "写入钥匙串失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// 读取 Claude Code 当前 live 凭据原文。
pub fn read_live_creds(home: &Path) -> Result<String, String> {
    let path = live_creds_path(home);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if !text.trim().is_empty() {
            return Ok(text);
        }
    }
    if std::env::var_os("NS_SWITCH_CLAUDE_CREDS_FILE").is_none() {
        #[cfg(target_os = "macos")]
        {
            if let Some(raw) = keychain_read() {
                return Ok(raw);
            }
        }
    }
    Err(format!(
        "未找到 Claude Code 登录凭据（{}）",
        path.display()
    ))
}

/// 写回 live 凭据（文件 0600；macOS 同时写系统钥匙串）。
pub fn write_live_creds(home: &Path, raw: &str) -> Result<(), String> {
    let path = live_creds_path(home);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    std::fs::write(&path, raw).map_err(|e| format!("写入凭据失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(target_os = "macos")]
    {
        if std::env::var_os("NS_SWITCH_CLAUDE_CREDS_FILE").is_none() {
            keychain_write(raw)?;
        }
    }
    Ok(())
}

/// 从凭据原文提取 OAuth access token。
pub fn extract_access_token(raw: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let t = v
        .get("claudeAiOauth")
        .and_then(|o| o.get("accessToken"))
        .or_else(|| v.get("accessToken"))
        .and_then(|t| t.as_str())?
        .trim()
        .to_string();
    (!t.is_empty()).then_some(t)
}

/// 从 `~/.claude.json` 的 `oauthAccount` 读账号身份（邮箱/组织/套餐/账号 key）。
pub fn read_profile_identity(home: &Path) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let Ok(text) = std::fs::read_to_string(home.join(".claude.json")) else {
        return (None, None, None, None);
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (None, None, None, None);
    };
    let Some(acc) = v.get("oauthAccount") else {
        return (None, None, None, None);
    };
    let text_of = |k: &str| {
        acc.get(k)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let account_uuid = text_of("accountUuid");
    let org_uuid = text_of("organizationUuid");
    let key = account_uuid.map(|a| format!("{a}:{}", org_uuid.unwrap_or_default()));
    (
        key,
        text_of("emailAddress"),
        text_of("organizationName"),
        text_of("planDisplayName"),
    )
}

/// 本地稳定摘要（FNV-1a 64 位双哈希，hex）。
fn digest_hex(s: &str) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for b in s.bytes() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 ^= (b as u64).rotate_left(3);
        h2 = h2.wrapping_mul(0x100000001b3);
    }
    format!("{h1:016x}{h2:016x}")
}

/// 从凭据原文 + profile 推断账号 id。
fn derive_account_id(raw: &str, profile_key: Option<&str>, email: Option<&str>) -> String {
    if let Some(k) = profile_key {
        return k.to_string();
    }
    if let Some(e) = email {
        return format!("email:{}", e.to_lowercase());
    }
    format!("creds:{}", digest_hex(raw))
}

/// 收录当前 live 登录到账号表（已存在则更新凭据与身份）。
pub fn import_current(home: &Path, path: &Path) -> Result<ClaudeAccount, String> {
    let raw = read_live_creds(home)?;
    let (profile_key, email, org_name, plan) = read_profile_identity(home);
    let id = derive_account_id(&raw, profile_key.as_deref(), email.as_deref());
    let mut store = load_store(path);
    let added_at = store
        .accounts
        .get(&id)
        .map(|a| a.added_at)
        .filter(|t| *t > 0)
        .unwrap_or_else(now_secs);
    let account = ClaudeAccount {
        id: id.clone(),
        email,
        org_name,
        plan,
        raw,
        added_at,
        last_used_at: Some(now_secs()),
        quota_summary: store.accounts.get(&id).and_then(|a| a.quota_summary.clone()),
    };
    store.accounts.insert(id.clone(), account.clone());
    store.version = 1;
    store.current = Some(id);
    save_store(path, &store)?;
    Ok(account)
}

/// 切换到指定账号：写回 live 凭据并更新当前标记。
pub fn switch_to(id: &str, home: &Path, path: &Path) -> Result<String, String> {
    let mut store = load_store(path);
    let Some(account) = store.accounts.get(id).cloned() else {
        return Err(format!("找不到账号：{id}"));
    };
    write_live_creds(home, &account.raw)?;
    let now = now_secs();
    if let Some(a) = store.accounts.get_mut(id) {
        a.last_used_at = Some(now);
    }
    store.current = Some(id.to_string());
    save_store(path, &store)?;
    Ok(account
        .email
        .or(account.org_name)
        .unwrap_or_else(|| id.to_string()))
}

/// 从账号表删除账号（只删本机副本，不动 live 登录）。
pub fn remove(id: &str, path: &Path) -> Result<String, String> {
    let mut store = load_store(path);
    let Some(removed) = store.accounts.remove(id) else {
        return Err(format!("找不到账号：{id}"));
    };
    if store.current.as_deref() == Some(id) {
        store.current = None;
    }
    save_store(path, &store)?;
    Ok(removed.email.unwrap_or_else(|| id.to_string()))
}

/// 查询指定账号的订阅额度（用账号副本里的 access token），并缓存摘要到账号表。
pub fn query_account_quota(id: &str, path: &Path) -> Result<Usage, String> {
    let mut store = load_store(path);
    let Some(account) = store.accounts.get(id).cloned() else {
        return Err(format!("找不到账号：{id}"));
    };
    let token = extract_access_token(&account.raw)
        .ok_or_else(|| "凭据中缺少 accessToken".to_string())?;
    let tiers = ns_usage::query_claude_usage(&token).map_err(|e| format!("{e}"))?;
    let summary = tiers
        .iter()
        .map(|t| {
            let label = match t.name.as_str() {
                "five_hour" => "5h",
                "seven_day" => "周",
                "seven_day_opus" => "周 Opus",
                "seven_day_sonnet" => "周 Sonnet",
                "1_day" => "1 天",
                other => other,
            };
            format!("{label} {:.0}%", t.utilization.clamp(0.0, 100.0))
        })
        .collect::<Vec<_>>()
        .join(" · ");
    if let Some(a) = store.accounts.get_mut(id) {
        a.quota_summary = Some(summary);
    }
    save_store(path, &store)?;
    Ok(ns_usage::tiers_to_usage(&tiers, "Claude 订阅配额（OAuth）"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ns-claude-accounts-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn creds(access: &str) -> String {
        serde_json::json!({
            "claudeAiOauth": {
                "accessToken": access,
                "refreshToken": "r",
                "expiresAt": 0,
                "subscriptionType": "pro"
            }
        })
        .to_string()
    }

    #[test]
    fn import_switch_and_remove_roundtrip() {
        let dir = tmp_dir("roundtrip");
        let home = dir.join("home");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let creds_file = home.join(".claude/.credentials.json");
        let store_path = dir.join("store/claude_accounts.json");
        // 用环境变量避免碰真实钥匙串（当前线程隔离由测试锁保证见下）
        let _guard = crate::claude_accounts::TEST_ENV_LOCK.lock().unwrap();
        // SAFETY: 测试串行（TEST_ENV_LOCK）期间读写环境变量。
        unsafe {
            std::env::set_var("NS_SWITCH_CLAUDE_CREDS_FILE", &creds_file);
            std::env::set_var("NS_SWITCH_HOME", dir.join("store"));
        }

        // 账号 A 收录
        std::fs::write(&creds_file, creds("tok-a")).unwrap();
        std::fs::write(
            home.join(".claude.json"),
            r#"{"oauthAccount":{"accountUuid":"acc-a","organizationUuid":"org-1","emailAddress":"a@example.com","organizationName":"Acme","planDisplayName":"Pro"}}"#,
        )
        .unwrap();
        let a = import_current(&home, &store_path).unwrap();
        assert_eq!(a.id, "acc-a:org-1");
        assert_eq!(a.email.as_deref(), Some("a@example.com"));
        assert_eq!(a.plan.as_deref(), Some("Pro"));
        assert_eq!(extract_access_token(&a.raw).as_deref(), Some("tok-a"));

        // 账号 B 收录
        std::fs::write(&creds_file, creds("tok-b")).unwrap();
        std::fs::write(
            home.join(".claude.json"),
            r#"{"oauthAccount":{"accountUuid":"acc-b","organizationUuid":"","emailAddress":"b@example.com"}}"#,
        )
        .unwrap();
        let b = import_current(&home, &store_path).unwrap();
        assert_eq!(b.id, "acc-b:");
        let store = load_store(&store_path);
        assert_eq!(store.accounts.len(), 2);
        assert_eq!(store.current.as_deref(), Some("acc-b:"));

        // 切回 A：live 凭据变回 tok-a
        let name = switch_to("acc-a:org-1", &home, &store_path).unwrap();
        assert_eq!(name, "a@example.com");
        let live = read_live_creds(&home).unwrap();
        assert_eq!(extract_access_token(&live).as_deref(), Some("tok-a"));
        assert_eq!(
            load_store(&store_path).current.as_deref(),
            Some("acc-a:org-1")
        );

        // 删除 A（仅删副本，live 不动）
        remove("acc-a:org-1", &store_path).unwrap();
        let store = load_store(&store_path);
        assert_eq!(store.accounts.len(), 1);
        assert_eq!(store.current, None);
        assert_eq!(
            extract_access_token(&read_live_creds(&home).unwrap()).as_deref(),
            Some("tok-a")
        );
        // 删除不存在的账号报错
        assert!(remove("missing", &store_path).is_err());
        // 切换不存在账号报错
        assert!(switch_to("missing", &home, &store_path).is_err());

        // SAFETY: 同上。
        unsafe {
            std::env::remove_var("NS_SWITCH_CLAUDE_CREDS_FILE");
            std::env::remove_var("NS_SWITCH_HOME");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_identity_and_token_parsing() {
        let dir = tmp_dir("parse");
        std::fs::write(
            dir.join(".claude.json"),
            r#"{"oauthAccount":{"accountUuid":"u1","organizationUuid":"o1","emailAddress":"x@y.z","planDisplayName":"Ultra"}}"#,
        )
        .unwrap();
        let (key, email, org, plan) = read_profile_identity(&dir);
        assert_eq!(key.as_deref(), Some("u1:o1"));
        assert_eq!(email.as_deref(), Some("x@y.z"));
        assert_eq!(org, None);
        assert_eq!(plan.as_deref(), Some("Ultra"));

        assert_eq!(extract_access_token(&creds("abc")).as_deref(), Some("abc"));
        assert_eq!(
            extract_access_token(r#"{"accessToken":"plain"}"#).as_deref(),
            Some("plain")
        );
        assert_eq!(extract_access_token(r#"{"claudeAiOauth":{}}"#), None);
        assert_eq!(extract_access_token("not json"), None);
        // 缺 profile 时按邮箱/摘要派生 id
        assert_eq!(
            derive_account_id("x", None, Some("A@B.com")),
            "email:a@b.com"
        );
        assert!(derive_account_id("raw", None, None).starts_with("creds:"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
