//! 云同步协议层（对齐 cc-switch `services/sync_protocol.rs` 的清单语义）。
//!
//! 远端产物：`config.json`（或口令加密的 `config.json.enc`）+ `manifest.json`。
//! 清单记录协议格式/版本、设备名、更新时间与产物元数据（大小 + SHA-256 + 是否加密），
//! 拉取时先校验清单再校验产物摘要，避免拿到半写/被篡改的文件。
//!
//! 兼容：远端没有 `manifest.json`（旧版只推 config）时按旧行为直接拉取。

use serde::{Deserialize, Serialize};
use sha2::Digest;

/// 远端清单文件名。
pub const REMOTE_MANIFEST: &str = "manifest.json";
/// 明文配置文件名。
pub const REMOTE_CONFIG: &str = "config.json";
/// 加密配置文件名。
pub const REMOTE_CONFIG_ENC: &str = "config.json.enc";
/// 协议标识（本产品自有，不与 cc-switch 混用）。
pub const PROTOCOL_FORMAT: &str = "ns-switch-sync";
/// 协议版本。
pub const PROTOCOL_VERSION: u32 = 1;
/// 设备名最大长度。
pub const MAX_DEVICE_NAME_LEN: usize = 64;
/// 清单最大字节数（防异常大文件）。
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
/// 同步产物最大字节数。
pub const MAX_ARTIFACT_BYTES: u64 = 64 * 1024 * 1024;

/// 产物元数据（大小 + 摘要）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactMeta {
    /// 远端文件名（`config.json` / `config.json.enc`）。
    pub name: String,
    /// 字节数。
    pub size: u64,
    /// 内容 SHA-256（小写十六进制）。
    pub sha256: String,
    /// 是否加密产物。
    #[serde(default)]
    pub encrypted: bool,
}

/// 远端清单。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// 协议标识（必须等于 [`PROTOCOL_FORMAT`]）。
    pub format: String,
    /// 协议版本。
    pub version: u32,
    /// 写入设备名（空表示未知）。
    #[serde(default)]
    pub device_name: String,
    /// 更新时间（Unix 毫秒）。
    pub updated_at: i64,
    /// 配置产物元数据。
    pub artifact: ArtifactMeta,
}

/// 计算 SHA-256 十六进制摘要。
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(bytes))
}

/// 规范化设备名：去空白、截断到 [`MAX_DEVICE_NAME_LEN`] 字符，空则 `None`。
pub fn normalize_device_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::new();
    for ch in trimmed.chars() {
        if ch.is_control() {
            continue;
        }
        if out.chars().count() >= MAX_DEVICE_NAME_LEN {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 探测本机设备名（环境变量 → `hostname` 命令 → 用户名兜底）。
pub fn detect_device_name() -> String {
    for key in ["NS_SWITCH_DEVICE_NAME", "HOSTNAME", "COMPUTERNAME"] {
        if let Ok(v) = std::env::var(key) {
            if let Some(name) = normalize_device_name(&v) {
                return name;
            }
        }
    }
    if let Ok(out) = std::process::Command::new("hostname").output() {
        if out.status.success() {
            if let Some(name) = normalize_device_name(&String::from_utf8_lossy(&out.stdout)) {
                return name;
            }
        }
    }
    "unknown".to_string()
}

/// 当前 Unix 毫秒时间戳。
pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 构造清单。
pub fn build_manifest(bytes: &[u8], encrypted: bool, device_name: &str, updated_at: i64) -> Manifest {
    Manifest {
        format: PROTOCOL_FORMAT.to_string(),
        version: PROTOCOL_VERSION,
        device_name: normalize_device_name(device_name).unwrap_or_default(),
        updated_at,
        artifact: ArtifactMeta {
            name: if encrypted {
                REMOTE_CONFIG_ENC.to_string()
            } else {
                REMOTE_CONFIG.to_string()
            },
            size: bytes.len() as u64,
            sha256: sha256_hex(bytes),
            encrypted,
        },
    }
}

/// 校验清单：格式/版本/产物名/大小。
pub fn validate_manifest(m: &Manifest) -> Result<(), String> {
    if m.format != PROTOCOL_FORMAT {
        return Err(format!("远端清单格式不支持: {}", m.format));
    }
    if m.version == 0 || m.version > PROTOCOL_VERSION {
        return Err(format!(
            "远端清单协议版本不支持: v{}（本机支持 v{}）",
            m.version, PROTOCOL_VERSION
        ));
    }
    if m.artifact.name != REMOTE_CONFIG && m.artifact.name != REMOTE_CONFIG_ENC {
        return Err(format!("远端清单产物名不支持: {}", m.artifact.name));
    }
    if m.artifact.size > MAX_ARTIFACT_BYTES {
        return Err(format!(
            "远端产物过大: {} 字节（上限 {}）",
            m.artifact.size, MAX_ARTIFACT_BYTES
        ));
    }
    if m.artifact.encrypted && m.artifact.name != REMOTE_CONFIG_ENC {
        return Err("远端清单加密标记与产物名不一致".to_string());
    }
    if !m.artifact.encrypted && m.artifact.name != REMOTE_CONFIG {
        return Err("远端清单未加密标记与产物名不一致".to_string());
    }
    Ok(())
}

/// 校验产物内容与清单一致（大小 + SHA-256）。
pub fn verify_artifact(bytes: &[u8], meta: &ArtifactMeta) -> Result<(), String> {
    if bytes.len() as u64 != meta.size {
        return Err(format!(
            "远端产物大小不一致（清单 {}，实际 {}）",
            meta.size,
            bytes.len()
        ));
    }
    let digest = sha256_hex(bytes);
    if !digest.eq_ignore_ascii_case(&meta.sha256) {
        return Err(format!(
            "远端产物摘要不一致（清单 {}，实际 {}）",
            meta.sha256, digest
        ));
    }
    Ok(())
}

/// 解析清单（带大小上限校验）。
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, String> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(format!("远端清单过大: {} 字节", bytes.len()));
    }
    let m: Manifest =
        serde_json::from_slice(bytes).map_err(|e| format!("远端清单解析失败: {e}"))?;
    validate_manifest(&m)?;
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_roundtrip_and_validation() {
        let bytes = br#"{"providers":{}}"#;
        let m = build_manifest(bytes, false, "  my-mac  ", 123);
        assert_eq!(m.format, PROTOCOL_FORMAT);
        assert_eq!(m.artifact.name, REMOTE_CONFIG);
        assert_eq!(m.device_name, "my-mac");
        let text = serde_json::to_vec(&m).unwrap();
        let parsed = parse_manifest(&text).unwrap();
        assert_eq!(parsed, m);
        verify_artifact(bytes, &parsed.artifact).unwrap();
        assert!(verify_artifact(b"{}", &parsed.artifact).is_err());

        let enc = build_manifest(b"cipher", true, "", 5);
        assert_eq!(enc.artifact.name, REMOTE_CONFIG_ENC);
        assert!(enc.artifact.encrypted);
        assert!(parse_manifest(&serde_json::to_vec(&enc).unwrap()).is_ok());
    }

    #[test]
    fn rejects_bad_format_version_and_name() {
        let mut m = build_manifest(b"x", false, "d", 1);
        m.format = "other".into();
        assert!(validate_manifest(&m).is_err());

        let mut m = build_manifest(b"x", false, "d", 1);
        m.version = 99;
        assert!(validate_manifest(&m).is_err());

        let mut m = build_manifest(b"x", false, "d", 1);
        m.artifact.name = "evil.json".into();
        assert!(validate_manifest(&m).is_err());

        let mut m = build_manifest(b"x", false, "d", 1);
        m.artifact.encrypted = true;
        assert!(validate_manifest(&m).is_err());

        let mut m = build_manifest(b"x", false, "d", 1);
        m.artifact.size = MAX_ARTIFACT_BYTES + 1;
        assert!(validate_manifest(&m).is_err());
    }

    #[test]
    fn normalizes_device_name() {
        assert_eq!(normalize_device_name("  "), None);
        let long = "a".repeat(200);
        assert_eq!(normalize_device_name(&long).unwrap().chars().count(), MAX_DEVICE_NAME_LEN);
        assert_eq!(normalize_device_name(" a\tb ").unwrap(), "ab");
    }
}
