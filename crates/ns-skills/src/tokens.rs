//! 技能仓库访问令牌（对齐 cc-switch `services/skill_repo_tokens.rs`）：
//! 按主机存 GitHub/GitLab 等仓库的访问令牌，仅本机保存（不随云同步）。
//! macOS 存系统钥匙串（`security` CLI），其他平台存 0600 索引文件。

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const INDEX_FILE: &str = "skill-repo-tokens.json";
const KEYCHAIN_SERVICE: &str = "ns-switch-skill-repo";
const MAX_TOKEN_LEN: usize = 1024;

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct TokenIndex {
    #[serde(default)]
    hosts: BTreeMap<String, HostEntry>,
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
struct HostEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
}

/// 给界面看的令牌清单（只有主机，不含令牌）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoTokenList {
    pub hosts: Vec<String>,
    /// 令牌是否保存在系统钥匙串（false = 本机 0600 文件）。
    pub secure_storage: bool,
}

/// 令牌存储：索引文件 + 密钥后端（钥匙串或文件内明文）。
#[derive(Debug, Clone)]
pub struct RepoTokenStore {
    index_path: PathBuf,
    /// true = 令牌存系统钥匙串（macOS）；false = 存索引文件内。
    secure: bool,
}

impl RepoTokenStore {
    /// 默认存储：`~/.ns-switch/skill-repo-tokens.json`（`NS_SWITCH_HOME` 覆盖目录）。
    pub fn default_store() -> Self {
        let dir = match std::env::var_os("NS_SWITCH_HOME").filter(|v| !v.is_empty()) {
            Some(v) => PathBuf::from(v),
            None => std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".ns-switch"),
        };
        // macOS 默认使用钥匙串；测试/无钥匙串环境可用环境变量强制文件存储。
        let force_file = std::env::var_os("NS_SWITCH_NO_KEYCHAIN").is_some();
        Self {
            index_path: dir.join(INDEX_FILE),
            secure: cfg!(target_os = "macos") && !force_file,
        }
    }

    /// 指定索引路径构造（测试用：固定文件存储，不碰真实钥匙串）。
    pub fn with_file_backend(index_path: impl Into<PathBuf>) -> Self {
        Self {
            index_path: index_path.into(),
            secure: false,
        }
    }

    fn load(&self) -> TokenIndex {
        let Ok(text) = std::fs::read_to_string(&self.index_path) else {
            return TokenIndex::default();
        };
        serde_json::from_str::<TokenIndex>(&text).unwrap_or_default()
    }

    fn save(&self, index: &TokenIndex) -> Result<(), String> {
        if let Some(parent) = self.index_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
        }
        let text = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
        let tmp = self.index_path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("写入失败: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &self.index_path).map_err(|e| format!("保存失败: {e}"))
    }

    fn keychain_read(host: &str) -> Result<Option<String>, String> {
        let out = std::process::Command::new("security")
            .args(["find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", host, "-w"])
            .output()
            .map_err(|e| format!("执行 security 失败: {e}"))?;
        if out.status.success() {
            let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
            return Ok((!token.is_empty()).then_some(token));
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        if stderr.contains("could not be found") || stderr.contains("SecKeychainSearchCopyNext") {
            Ok(None)
        } else {
            Err(format!("读取钥匙串失败: {}", stderr.trim()))
        }
    }

    fn keychain_write(host: &str, token: &str) -> Result<(), String> {
        let status = std::process::Command::new("security")
            .args([
                "add-generic-password",
                "-U",
                "-s",
                KEYCHAIN_SERVICE,
                "-a",
                host,
                "-w",
                token,
            ])
            .output()
            .map_err(|e| format!("执行 security 失败: {e}"))?;
        if status.status.success() {
            Ok(())
        } else {
            Err(format!(
                "写入钥匙串失败: {}",
                String::from_utf8_lossy(&status.stderr).trim()
            ))
        }
    }

    fn keychain_delete(host: &str) -> Result<(), String> {
        let out = std::process::Command::new("security")
            .args(["delete-generic-password", "-s", KEYCHAIN_SERVICE, "-a", host])
            .output()
            .map_err(|e| format!("执行 security 失败: {e}"))?;
        if out.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        if stderr.contains("could not be found") || stderr.contains("SecKeychainSearchCopyNext") {
            Ok(())
        } else {
            Err(format!("删除钥匙串条目失败: {}", stderr.trim()))
        }
    }

    /// 列出已登记令牌的主机。
    pub fn list(&self) -> RepoTokenList {
        let index = self.load();
        RepoTokenList {
            hosts: index.hosts.keys().cloned().collect(),
            secure_storage: self.secure,
        }
    }

    /// 读取某主机的令牌。
    pub fn get(&self, host: &str) -> Result<Option<String>, String> {
        let host = normalize_host(host);
        if host.is_empty() {
            return Ok(None);
        }
        if self.secure {
            Self::keychain_read(&host)
        } else {
            Ok(self.load().hosts.get(&host).and_then(|e| e.token.clone()))
        }
    }

    /// 保存某主机的令牌（返回规范化的主机名）。
    pub fn set(&self, host: &str, token: &str) -> Result<String, String> {
        let host = normalize_host(host);
        validate_host(&host)?;
        let token = token.trim();
        if token.is_empty() {
            return Err("令牌不能为空".into());
        }
        if token.len() > MAX_TOKEN_LEN {
            return Err(format!("令牌过长（上限 {MAX_TOKEN_LEN} 字符）"));
        }
        if token.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("令牌不能包含空白或控制字符".into());
        }
        let mut index = self.load();
        if self.secure {
            Self::keychain_write(&host, token)?;
            index.hosts.entry(host.clone()).or_default();
        } else {
            index.hosts.insert(
                host.clone(),
                HostEntry {
                    token: Some(token.to_string()),
                },
            );
        }
        self.save(&index)?;
        Ok(host)
    }

    /// 删除某主机的令牌（条目不存在也算成功；返回规范化主机名）。
    pub fn remove(&self, host: &str) -> Result<String, String> {
        let host = normalize_host(host);
        validate_host(&host)?;
        let mut index = self.load();
        if self.secure {
            Self::keychain_delete(&host)?;
        }
        index.hosts.remove(&host);
        self.save(&index)?;
        Ok(host)
    }
}

/// 规范化主机：去首尾空白与协议前缀、小写、去尾点。
pub fn normalize_host(host: &str) -> String {
    let h = host.trim().to_ascii_lowercase();
    let h = h.split_once("://").map(|(_, r)| r).unwrap_or(&h);
    let h = h.split('/').next().unwrap_or(h);
    h.trim_end_matches('.').to_string()
}

fn validate_host(host: &str) -> Result<(), String> {
    if host.is_empty() {
        return Err("主机不能为空".into());
    }
    if host.len() > 253
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
    {
        return Err(format!("主机名不合法：{host}"));
    }
    Ok(())
}

/// 从仓库 URL 提取主机名（仅 https URL）。
pub fn host_of_url(repo_url: &str) -> Option<String> {
    let rest = repo_url.trim().strip_prefix("https://")?;
    let authority = rest.split('/').next()?;
    let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let host = host_port.split(':').next()?;
    let host = normalize_host(host);
    validate_host(&host).ok()?;
    Some(host)
}

/// 把令牌注入 https 仓库 URL（`https://x-access-token:<token>@host/...`）。
pub fn authed_url(repo_url: &str, token: &str) -> String {
    let token = token.trim();
    if token.is_empty() {
        return repo_url.to_string();
    }
    let url = repo_url.trim();
    if let Some(rest) = url.strip_prefix("https://") {
        if rest.contains('@') {
            return url.to_string();
        }
        return format!("https://x-access-token:{token}@{rest}");
    }
    url.to_string()
}

/// 按仓库 URL 主机查令牌（无登记返回 None；钥匙串读取失败也返回 None 不阻塞公开仓库）。
pub fn token_for_url(store: &RepoTokenStore, repo_url: &str) -> Option<String> {
    let host = host_of_url(repo_url)?;
    store.get(&host).ok().flatten()
}

/// 供 git 子进程使用：写临时 askpass 脚本？不需要——用 URL 注入即可。
/// 这里提供清理辅助（保留接口用于测试）。
pub fn write_private_file(path: &Path, content: &[u8]) -> Result<(), String> {
    let mut f = std::fs::File::create(path).map_err(|e| format!("创建文件失败: {e}"))?;
    f.write_all(content).map_err(|e| format!("写入失败: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> (RepoTokenStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "ns-skill-tokens-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = RepoTokenStore::with_file_backend(dir.join("skill-repo-tokens.json"));
        (store, dir)
    }

    #[test]
    fn set_list_get_remove_roundtrip() {
        let (store, dir) = temp_store("roundtrip");
        assert!(store.list().hosts.is_empty());
        let host = store.set("https://GitHub.com/", "ghp_token123").unwrap();
        assert_eq!(host, "github.com");
        assert_eq!(store.list().hosts, vec!["github.com".to_string()]);
        assert_eq!(store.get("github.com").unwrap().as_deref(), Some("ghp_token123"));
        // 覆盖写
        store.set("github.com", "ghp_new").unwrap();
        assert_eq!(store.get("github.com").unwrap().as_deref(), Some("ghp_new"));
        // 另一个主机
        store.set("gitlab.example.com:8443", "glpat-1").unwrap();
        assert_eq!(store.list().hosts.len(), 2);
        // 删除
        store.remove("github.com").unwrap();
        assert_eq!(store.list().hosts, vec!["gitlab.example.com:8443".to_string()]);
        assert_eq!(store.get("github.com").unwrap(), None);
        // 删除不存在的主机也成功
        store.remove("github.com").unwrap();
        // 持久化文件存在
        assert!(dir.join("skill-repo-tokens.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_host_and_token() {
        let (store, dir) = temp_store("invalid");
        assert!(store.set("", "t").is_err());
        assert!(store.set("bad host!", "t").is_err());
        assert!(store.set("github.com", "").is_err());
        assert!(store.set("github.com", "has space").is_err());
        assert!(store.set("github.com", &"x".repeat(MAX_TOKEN_LEN + 1)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn url_host_and_authed_url() {
        assert_eq!(
            host_of_url("https://github.com/owner/repo"),
            Some("github.com".into())
        );
        assert_eq!(
            host_of_url("https://user@github.com/owner/repo"),
            Some("github.com".into())
        );
        assert_eq!(host_of_url("git@github.com:owner/repo.git"), None);
        assert_eq!(host_of_url("http://github.com/a/b"), None);
        assert_eq!(
            authed_url("https://github.com/o/r", "tok"),
            "https://x-access-token:tok@github.com/o/r"
        );
        assert_eq!(
            authed_url("https://github.com/o/r", ""),
            "https://github.com/o/r"
        );
        assert_eq!(
            authed_url("https://user@github.com/o/r", "tok"),
            "https://user@github.com/o/r"
        );
    }

    #[test]
    fn token_for_url_looks_up_by_host() {
        let (store, dir) = temp_store("lookup");
        store.set("github.com", "tok-1").unwrap();
        assert_eq!(
            token_for_url(&store, "https://github.com/o/r").as_deref(),
            Some("tok-1")
        );
        assert_eq!(token_for_url(&store, "https://gitlab.com/o/r"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
