//! OMO（oh-my-openagent / oh-my-opencode-slim）本地配置读写
//! （对齐 cc-switch `services/omo.rs` 的本地文件管理部分）。
//!
//! - 标准版：优先统一配置 `~/.omo/omo.jsonc` / `omo.json` 的 `[opencode]` 段，
//!   否则回退 `~/.config/opencode/oh-my-openagent.json(c)` 等候选文件；
//! - Slim 版：`~/.config/opencode/oh-my-opencode-slim.json(c)`；
//! - 字段：`agents` / `categories`（Slim 无）/ 其余字段保留。

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// OMO 变体描述。
#[derive(Debug, Clone, Copy)]
pub struct OmoVariant {
    pub name: &'static str,
    pub preferred_filename: &'static str,
    pub candidates: &'static [&'static str],
    pub has_categories: bool,
}

pub const STANDARD: OmoVariant = OmoVariant {
    name: "OMO",
    preferred_filename: "oh-my-openagent.jsonc",
    candidates: &[
        "oh-my-openagent.jsonc",
        "oh-my-openagent.json",
        "oh-my-opencode.jsonc",
        "oh-my-opencode.json",
    ],
    has_categories: true,
};

pub const SLIM: OmoVariant = OmoVariant {
    name: "OMO Slim",
    preferred_filename: "oh-my-opencode-slim.jsonc",
    candidates: &["oh-my-opencode-slim.jsonc", "oh-my-opencode-slim.json"],
    has_categories: false,
};

/// 统一配置候选文件名（仅标准版）。
const UNIFIED_FILENAMES: [&str; 2] = ["omo.jsonc", "omo.json"];
/// 统一配置中的 OpenCode 段键。
const OPENCODE_SECTION: &str = "[opencode]";

/// OMO 本地配置数据（读取结果）。
#[derive(Debug, Clone, PartialEq)]
pub struct OmoLocalFileData {
    pub agents: Option<Value>,
    pub categories: Option<Value>,
    pub other_fields: Option<Value>,
    pub file_path: String,
    pub last_modified: Option<String>,
}

/// 去除 JSONC 注释与尾随逗号（足够覆盖常见 `.jsonc` 配置）。
pub fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        out.push(c);
        i += 1;
    }
    // 去尾随逗号（仅字符串外；粗略按字符处理）。
    let mut cleaned = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    let mut j = 0;
    let mut in_str = false;
    let mut esc = false;
    while j < chars.len() {
        let ch = chars[j];
        if in_str {
            cleaned.push(ch);
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            j += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            cleaned.push(ch);
            j += 1;
            continue;
        }
        if ch == ',' {
            // 看后面第一个非空白字符是否 } 或 ]。
            let mut k = j + 1;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            if k < chars.len() && (chars[k] == '}' || chars[k] == ']') {
                j += 1;
                continue;
            }
        }
        cleaned.push(ch);
        j += 1;
    }
    cleaned
}

/// 解析 JSONC 文本为对象。
fn parse_object(text: &str) -> Result<Map<String, Value>, String> {
    let cleaned = strip_jsonc(text);
    let v: Value = serde_json::from_str(&cleaned)
        .map_err(|e| format!("解析 OMO 配置失败: {e}"))?;
    v.as_object()
        .cloned()
        .ok_or_else(|| "OMO 配置顶层必须是对象".to_string())
}

/// 统一配置目录（`~/.omo`）。
pub fn unified_config_dir(home: &Path) -> PathBuf {
    home.join(".omo")
}

/// OpenCode 配置目录（`OPENCODE_CONFIG_DIR` 覆盖，否则 `~/.config/opencode`）。
pub fn opencode_config_dir(home: &Path) -> PathBuf {
    if let Some(dir) = std::env::var_os("OPENCODE_CONFIG_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    home.join(".config").join("opencode")
}

/// 定位 OMO 配置文件（返回 `(路径, 是否统一配置)`）。
///
/// 统一配置仅对标准版生效；不存在任何候选文件时返回默认 legacy 路径。
pub fn resolve_config_path(variant: &OmoVariant, home: &Path) -> (PathBuf, bool) {
    if variant.has_categories {
        let unified = unified_config_dir(home);
        for name in UNIFIED_FILENAMES {
            let p = unified.join(name);
            if p.exists() {
                return (p, true);
            }
        }
    }
    let legacy = opencode_config_dir(home);
    for name in variant.candidates {
        let p = legacy.join(name);
        if p.exists() {
            return (p, false);
        }
    }
    (legacy.join(variant.preferred_filename), false)
}

/// 从解析后的根对象提取配置段（统一配置取 `[opencode]` 键；legacy 取根）。
fn section_from_root(mut root: Map<String, Value>, unified: bool) -> Map<String, Value> {
    if !unified {
        return root;
    }
    match root.remove(OPENCODE_SECTION) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// 把配置段合并回根对象（统一配置写回 `[opencode]` 键）。
fn root_with_section(root: Map<String, Value>, section: Map<String, Value>, unified: bool) -> Map<String, Value> {
    if !unified {
        return section;
    }
    let mut root = root;
    root.insert(OPENCODE_SECTION.to_string(), Value::Object(section));
    root
}

fn read_last_modified(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let ts = meta.modified().ok()?;
    let secs = ts
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(secs.to_string())
}

/// 读取指定路径的 OMO 本地配置（文件不存在返回 Ok(None)）。
pub fn read_local_at(
    path: &Path,
    variant: &OmoVariant,
    unified: bool,
) -> Result<Option<OmoLocalFileData>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败: {e}"))?;
    let root = parse_object(&text)?;
    let section = section_from_root(root, unified);
    let mut other = Map::new();
    for (k, v) in &section {
        if k != "agents" && k != "categories" {
            other.insert(k.clone(), v.clone());
        }
    }
    Ok(Some(OmoLocalFileData {
        agents: section.get("agents").cloned(),
        categories: if variant.has_categories {
            section.get("categories").cloned()
        } else {
            None
        },
        other_fields: if other.is_empty() {
            None
        } else {
            Some(Value::Object(other))
        },
        file_path: path.to_string_lossy().to_string(),
        last_modified: read_last_modified(path),
    }))
}

/// 写入指定路径的 OMO 本地配置（保留其他未知字段，原子写）。
pub fn write_local_at(
    path: &Path,
    variant: &OmoVariant,
    unified: bool,
    agents: Option<&Value>,
    categories: Option<&Value>,
    other_fields: Option<&Value>,
) -> Result<(), String> {
    let mut root = if path.exists() {
        let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败: {e}"))?;
        parse_object(&text)?
    } else {
        Map::new()
    };
    let mut section = section_from_root(root.clone(), unified);
    // 已知键重建。
    if let Some(v) = agents {
        section.insert("agents".to_string(), v.clone());
    } else {
        section.remove("agents");
    }
    if variant.has_categories {
        if let Some(v) = categories {
            section.insert("categories".to_string(), v.clone());
        } else {
            section.remove("categories");
        }
    }
    if let Some(Value::Object(map)) = other_fields {
        for (k, v) in map {
            if k != "agents" && k != "categories" {
                section.insert(k.clone(), v.clone());
            }
        }
    }
    root = root_with_section(root, section, unified);
    let out = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| format!("序列化失败: {e}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.tmp-{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("omo"),
        std::process::id()
    ));
    std::fs::write(&tmp, out).map_err(|e| format!("写入失败: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("重命名失败: {e}"))
}

/// 读取当前 home 下的 OMO 本地配置。
pub fn read_local(home: &Path, variant: &OmoVariant) -> Result<Option<OmoLocalFileData>, String> {
    let (path, unified) = resolve_config_path(variant, home);
    read_local_at(&path, variant, unified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_jsonc_removes_comments_and_trailing_commas() {
        let src = r#"{
            // line comment
            "agents": { "a": 1, }, /* block */
            "url": "https://x//y",
        }"#;
        let cleaned = strip_jsonc(src);
        let v: Value = serde_json::from_str(&cleaned).unwrap();
        assert_eq!(v["url"], "https://x//y");
        assert_eq!(v["agents"]["a"], 1);
    }

    #[test]
    fn read_write_roundtrip_preserves_unknown_fields() {
        let dir = std::env::temp_dir().join(format!("ns-omo-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("oh-my-openagent.jsonc");
        std::fs::write(
            &path,
            r#"{
              // comment
              "agents": {"planner": {"model": "m1"}},
              "customFlag": true,
            }"#,
        )
        .unwrap();
        let data = read_local_at(&path, &STANDARD, false).unwrap().unwrap();
        assert!(data.agents.is_some());
        assert!(data.categories.is_none());
        assert_eq!(
            data.other_fields.as_ref().unwrap()["customFlag"],
            Value::Bool(true)
        );
        let agents = serde_json::json!({"planner": {"model": "m2"}});
        let cats = serde_json::json!({"quick": {"model": "m2"}});
        write_local_at(&path, &STANDARD, false, Some(&agents), Some(&cats), None).unwrap();
        let back = read_local_at(&path, &STANDARD, false).unwrap().unwrap();
        assert_eq!(back.agents.unwrap()["planner"]["model"], "m2");
        assert_eq!(back.categories.unwrap()["quick"]["model"], "m2");
        assert_eq!(
            back.other_fields.unwrap()["customFlag"],
            Value::Bool(true),
            "未知字段应保留"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unified_config_uses_opencode_section() {
        let dir = std::env::temp_dir().join(format!("ns-omo-unified-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let unified_dir = unified_config_dir(&dir);
        std::fs::create_dir_all(&unified_dir).unwrap();
        let path = unified_dir.join("omo.jsonc");
        std::fs::write(
            &path,
            r#"{"[opencode]": {"agents": {"a": 1}}, "otherTop": 2}"#,
        )
        .unwrap();
        let (resolved, unified) = resolve_config_path(&STANDARD, &dir);
        assert_eq!(resolved, path);
        assert!(unified);
        let data = read_local_at(&resolved, &STANDARD, unified).unwrap().unwrap();
        assert_eq!(data.agents.unwrap()["a"], 1);
        write_local_at(
            &resolved,
            &STANDARD,
            unified,
            Some(&serde_json::json!({"a": 2})),
            None,
            None,
        )
        .unwrap();
        let root = parse_object(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["[opencode]"]["agents"]["a"], 2);
        assert_eq!(root["otherTop"], 2, "统一配置其它段应保留");
        // Slim 不走统一配置。
        let (slim_path, slim_unified) = resolve_config_path(&SLIM, &dir);
        assert!(!slim_unified);
        assert!(slim_path.ends_with("oh-my-opencode-slim.jsonc"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
