//! Pi 原生提示词资源 —— 对齐 cc-switch `PiNativePromptResources.tsx`。
//!
//! 目录（`PI_CODING_AGENT_DIR` 优先，否则 `~/.pi/agent`）：
//! - `SYSTEM.md`：覆盖默认系统提示词；
//! - `APPEND_SYSTEM.md`：追加到默认系统提示词末尾；
//! - `prompts/<slug>.md`：提示词模板（可选 frontmatter `description: ...`）。

use std::path::{Path, PathBuf};

/// 原生系统提示词文件类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PiSystemFile {
    /// `SYSTEM.md`（覆盖）
    System,
    /// `APPEND_SYSTEM.md`（追加）
    Append,
}

impl PiSystemFile {
    pub fn filename(self) -> &'static str {
        match self {
            Self::System => "SYSTEM.md",
            Self::Append => "APPEND_SYSTEM.md",
        }
    }
}

/// 提示词模板。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiPromptTemplate {
    pub slug: String,
    pub description: String,
    pub body: String,
}

/// Pi agent 配置目录（`PI_CODING_AGENT_DIR` 优先，否则 `<home>/.pi/agent`）。
pub fn agent_dir(home: &Path) -> PathBuf {
    if let Some(dir) = std::env::var_os("PI_CODING_AGENT_DIR") {
        let dir = PathBuf::from(dir);
        if !dir.as_os_str().is_empty() {
            return dir;
        }
    }
    home.join(".pi").join("agent")
}

/// 系统提示词文件路径。
pub fn system_file_path(home: &Path, kind: PiSystemFile) -> PathBuf {
    agent_dir(home).join(kind.filename())
}

/// 读取系统提示词文件（不存在返回空串）。
pub fn read_system_file(home: &Path, kind: PiSystemFile) -> String {
    std::fs::read_to_string(system_file_path(home, kind)).unwrap_or_default()
}

/// 写入系统提示词文件（自动建目录）。
pub fn write_system_file(home: &Path, kind: PiSystemFile, content: &str) -> Result<PathBuf, String> {
    let path = system_file_path(home, kind);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(path)
}

/// 模板 slug 校验：1–64 个字符，仅小写字母/数字/`-`/`_`。
pub fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// 解析模板文本（可选 `---\ndescription: ...\n---\n` frontmatter）。
pub fn parse_template(text: &str) -> (String, String) {
    let normalized = text.replace("\r\n", "\n");
    if let Some(rest) = normalized.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---\n") {
            let front = &rest[..end];
            let body = &rest[end + 5..];
            let mut description = String::new();
            for line in front.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("description") {
                        description = v.trim().trim_matches('"').trim_matches('\'').to_string();
                    }
                }
            }
            return (description, body.to_string());
        }
    }
    (String::new(), normalized)
}

/// 渲染模板文本（带 description 时输出 frontmatter）。
pub fn render_template(description: &str, body: &str) -> String {
    let desc = description.trim();
    if desc.is_empty() {
        body.to_string()
    } else {
        format!("---\ndescription: {desc}\n---\n{body}")
    }
}

/// 列出 `prompts/` 下全部模板（按 slug 排序）。
pub fn list_templates(home: &Path) -> Vec<PiPromptTemplate> {
    let dir = agent_dir(home).join("prompts");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Some(slug) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !is_valid_slug(slug) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let (description, body) = parse_template(&text);
        out.push(PiPromptTemplate {
            slug: slug.to_string(),
            description,
            body,
        });
    }
    out.sort_by(|a, b| a.slug.cmp(&b.slug));
    out
}

/// 保存（新建或覆盖）模板。
pub fn save_template(
    home: &Path,
    slug: &str,
    description: &str,
    body: &str,
) -> Result<PathBuf, String> {
    if !is_valid_slug(slug) {
        return Err("模板名只能包含小写字母、数字、- 与 _（1–64 字符）".into());
    }
    let dir = agent_dir(home).join("prompts");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{slug}.md"));
    std::fs::write(&path, render_template(description, body)).map_err(|e| e.to_string())?;
    Ok(path)
}

/// 删除模板。
pub fn delete_template(home: &Path, slug: &str) -> Result<(), String> {
    if !is_valid_slug(slug) {
        return Err("非法模板名".into());
    }
    let path = agent_dir(home).join("prompts").join(format!("{slug}.md"));
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_and_frontmatter_roundtrip() {
        assert!(is_valid_slug("code-review"));
        assert!(is_valid_slug("a_b1"));
        assert!(!is_valid_slug(""));
        assert!(!is_valid_slug("Upper"));
        assert!(!is_valid_slug("a b"));
        assert!(!is_valid_slug(&"a".repeat(65)));
        assert!(parse_template("plain body").0.is_empty());
        let rendered = render_template("Review code", "body line");
        assert!(rendered.starts_with("---\ndescription: Review code\n---\n"));
        let (desc, body) = parse_template(&rendered);
        assert_eq!(desc, "Review code");
        assert_eq!(body, "body line");
    }

    #[test]
    fn templates_and_system_files_roundtrip() {
        let base = std::env::temp_dir().join(format!("ns-pi-prompts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // 使用独立目录（HOME 隔离，不触发 PI_CODING_AGENT_DIR 覆盖场景）。
        assert_eq!(read_system_file(&base, PiSystemFile::System), "");
        let p = write_system_file(&base, PiSystemFile::System, "you are pi").unwrap();
        assert!(p.ends_with(".pi/agent/SYSTEM.md"));
        assert_eq!(read_system_file(&base, PiSystemFile::System), "you are pi");
        write_system_file(&base, PiSystemFile::Append, "extra").unwrap();
        assert_eq!(read_system_file(&base, PiSystemFile::Append), "extra");
        // 模板 CRUD。
        save_template(&base, "review", "代码审查", "请审查以下代码").unwrap();
        save_template(&base, "explain", "", "解释代码").unwrap();
        let list = list_templates(&base);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].slug, "explain");
        assert!(list[0].description.is_empty());
        assert_eq!(list[1].slug, "review");
        assert_eq!(list[1].description, "代码审查");
        assert_eq!(list[1].body, "请审查以下代码");
        assert!(save_template(&base, "Bad Slug", "", "x").is_err());
        delete_template(&base, "review").unwrap();
        assert_eq!(list_templates(&base).len(), 1);
        assert!(delete_template(&base, "../x").is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
