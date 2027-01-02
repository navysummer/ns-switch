//! Codex 会话压缩开关与会话占用 —— 对齐 cc-switch `services/codex_session_compression.rs`。
//!
//! 开关写入 `~/.codex/config.toml` 的 `[features] local_thread_store_compression = true`；
//! 关闭时删除该键（回到 Codex 默认关闭）。保注释/键序：按行编辑文本。

use std::path::{Path, PathBuf};

/// 特性键名。
pub const FEATURE_KEY: &str = "local_thread_store_compression";

/// `config.toml` 路径（默认 `~/.codex/config.toml`）。
pub fn codex_config_path() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(".codex")
        .join("config.toml")
}

/// 解析 `[features]` 下某键是否启用（支持 `key = true` 与 `key = { enabled = true }`）。
pub fn feature_enabled(text: &str, key: &str) -> bool {
    let mut in_features = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_features = line == "[features]";
            continue;
        }
        if !in_features || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if k.trim() != key {
            continue;
        }
        let v = v.split('#').next().unwrap_or("").trim();
        if v == "true" {
            return true;
        }
        if v.starts_with('{') {
            return v.contains("enabled") && v.contains("true");
        }
        return false;
    }
    false
}

/// 生成开启/关闭后的 `config.toml` 文本（纯函数，便于测试）。
/// 开启：在已有 `[features]` 节内加 `key = true`（已有该键则替换为 true），无 `[features]` 则追加节；
/// 关闭：删除该键所在行（含 `{ enabled = true }` 写法），保留其他键与注释。
pub fn patch_feature(text: &str, key: &str, enabled: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_features = false;
    let mut saw_features = false;
    let mut inserted = false;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') {
            // 离开 [features] 节前，若开启且尚未插入则插在该节末尾。
            if in_features && enabled && !inserted {
                out.push(format!("{key} = true"));
                inserted = true;
            }
            in_features = trimmed == "[features]";
            if in_features {
                saw_features = true;
            }
            out.push(raw.to_string());
            continue;
        }
        if in_features {
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim() == key {
                    if enabled {
                        out.push(format!("{key} = true"));
                        inserted = true;
                    }
                    // 关闭：删除该行。
                    continue;
                }
            }
        }
        out.push(raw.to_string());
    }
    if in_features && enabled && !inserted {
        out.push(format!("{key} = true"));
    }
    let mut result = out.join("\n");
    if !result.ends_with('\n') {
        result.push('\n');
    }
    if enabled && !saw_features {
        if !result.ends_with("\n\n") && !result.is_empty() {
            result.push('\n');
        }
        result.push_str("[features]\n");
        result.push_str(&format!("{key} = true\n"));
    }
    result
}

/// 读取当前开关状态（文件不存在/解析失败视为关闭）。
pub fn is_enabled(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .map(|t| feature_enabled(&t, FEATURE_KEY))
        .unwrap_or(false)
}

/// 写入开关状态（原子写：临时文件 + rename），返回写入后的状态。
pub fn set_enabled(path: &Path, enabled: bool) -> Result<bool, String> {
    let before = std::fs::read_to_string(path).unwrap_or_default();
    if feature_enabled(&before, FEATURE_KEY) == enabled {
        return Ok(enabled);
    }
    let after = patch_feature(&before, FEATURE_KEY, enabled);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!("toml.tmp-{}", std::process::id()));
    std::fs::write(&tmp, after).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(enabled)
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            total += dir_size(&p);
        } else if let Ok(m) = p.metadata() {
            total += m.len();
        }
    }
    total
}

/// Codex 会话目录占用字节数（`sessions/` + `archived_sessions/`）。
pub fn sessions_disk_usage(codex_dir: &Path) -> u64 {
    dir_size(&codex_dir.join("sessions")) + dir_size(&codex_dir.join("archived_sessions"))
}

/// 人类可读大小。
pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabling_keeps_other_features_and_comments() {
        let before = "# my config\nmodel = \"gpt-5\"\n\n[features]\nweb_search = true # keep\n";
        let after = patch_feature(before, FEATURE_KEY, true);
        assert!(after.starts_with("# my config\nmodel = \"gpt-5\"\n\n[features]\nweb_search = true # keep\n"));
        assert!(feature_enabled(&after, FEATURE_KEY));
        assert!(feature_enabled(&after, "web_search"));
        // 关闭删除键、保留其他。
        let off = patch_feature(&after, FEATURE_KEY, false);
        assert!(!feature_enabled(&off, FEATURE_KEY));
        assert!(feature_enabled(&off, "web_search"));
        assert!(!off.contains(FEATURE_KEY));
    }

    #[test]
    fn enabling_creates_features_table_when_missing() {
        let after = patch_feature("model = \"gpt-5\"\n", FEATURE_KEY, true);
        assert!(after.contains("[features]"));
        assert!(feature_enabled(&after, FEATURE_KEY));
        // 已有 `{ enabled = true }` 写法也能识别并关闭。
        let inline = "[features]\nlocal_thread_store_compression = { enabled = true }\n";
        assert!(feature_enabled(inline, FEATURE_KEY));
        let off = patch_feature(inline, FEATURE_KEY, false);
        assert!(!feature_enabled(&off, FEATURE_KEY));
        // 已有键 false → 开启替换为 true。
        let before = "[features]\nlocal_thread_store_compression = false\n";
        let on = patch_feature(before, FEATURE_KEY, true);
        assert!(feature_enabled(&on, FEATURE_KEY));
        assert_eq!(on.matches(FEATURE_KEY).count(), 1);
    }

    #[test]
    fn set_enabled_roundtrip_and_disk_usage() {
        let base = std::env::temp_dir().join(format!("ns-codex-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let cfg = base.join("config.toml");
        assert!(!is_enabled(&cfg));
        assert!(set_enabled(&cfg, true).unwrap());
        assert!(is_enabled(&cfg));
        assert!(!set_enabled(&cfg, false).unwrap());
        assert!(!is_enabled(&cfg));
        // 会话占用统计。
        std::fs::create_dir_all(base.join("sessions/a")).unwrap();
        std::fs::write(base.join("sessions/a/r.jsonl"), vec![b'x'; 100]).unwrap();
        std::fs::create_dir_all(base.join("archived_sessions")).unwrap();
        std::fs::write(base.join("archived_sessions/x.jsonl.zst"), vec![b'y'; 50]).unwrap();
        assert_eq!(sessions_disk_usage(&base), 150);
        assert_eq!(format_bytes(150), "150 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        let _ = std::fs::remove_dir_all(&base);
    }
}
