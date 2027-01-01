//! 自定义图标库：用户导入的 SVG 图标存放在 `~/.ns-switch/custom-icons/`。
//!
//! 供应商 `icon` 字段以 `custom:<id>` 引用；GPUI `AssetSource` 在
//! `icons/custom/<id>.svg` 路径下读取该目录中的文件（带路径穿越校验）。

use std::path::PathBuf;

/// 自定义图标目录。
pub fn custom_icon_dir() -> PathBuf {
    ns_store::default_data_dir().join("custom-icons")
}

/// 自定义图标条目（id 即文件名主干）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomIcon {
    pub id: String,
}

/// 名称 → 安全 id：仅保留字母/数字/`-`/`_`/非 ASCII（中文等），其余替换为 `-`，限长 64。
pub fn sanitize_id(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch == ' ' {
            out.push('-');
        }
    }
    out = out.trim_matches('-').to_string();
    out.chars().take(64).collect()
}

/// 校验 id 合法（防止路径穿越）。
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= 64
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// 列出已导入的自定义图标（按 id 排序）。
pub fn list_custom_icons() -> Vec<CustomIcon> {
    let dir = custom_icon_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("svg") {
                return None;
            }
            let stem = p.file_stem()?.to_string_lossy().to_string();
            is_valid_id(&stem).then_some(stem)
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids.into_iter().map(|id| CustomIcon { id }).collect()
}

/// 读取自定义图标 SVG 字节（非法 id 返回 None）。
pub fn read_svg(id: &str) -> Option<Vec<u8>> {
    if !is_valid_id(id) {
        return None;
    }
    std::fs::read(custom_icon_dir().join(format!("{id}.svg"))).ok()
}

/// 导入 SVG 文件：校验内容含 `<svg`，写入 `<dir>/<id>.svg`，返回 id。
pub fn import_svg(source_path: &str, name: &str) -> Result<String, String> {
    let src = source_path.trim();
    if src.is_empty() {
        return Err("请填写 SVG 文件路径".into());
    }
    let path = if let Some(rest) = src.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(rest))
            .unwrap_or_else(|| PathBuf::from(src))
    } else {
        PathBuf::from(src)
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("读取文件失败: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    if !text.contains("<svg") {
        return Err("文件不是有效的 SVG（缺少 <svg> 标签）".into());
    }
    let base = if name.trim().is_empty() {
        path.file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        name.trim().to_string()
    };
    let id = sanitize_id(&base);
    if id.is_empty() {
        return Err("图标名称无效（需包含字母、数字或中文）".into());
    }
    let dir = custom_icon_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dst = dir.join(format!("{id}.svg"));
    let tmp = dir.join(format!("{id}.svg.tmp"));
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())?;
    Ok(id)
}

/// 删除自定义图标。
pub fn remove_custom_icon(id: &str) -> Result<(), String> {
    if !is_valid_id(id) {
        return Err("非法图标 id".into());
    }
    let p = custom_icon_dir().join(format!("{id}.svg"));
    if p.exists() {
        std::fs::remove_file(&p).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_and_validate_ids() {
        assert_eq!(sanitize_id("My Icon / v2"), "My-Icon--v2");
        assert_eq!(sanitize_id(" 品牌图标 "), "品牌图标");
        assert!(is_valid_id("abc-1_2"));
        assert!(is_valid_id("品牌"));
        assert!(!is_valid_id("../evil"));
        assert!(!is_valid_id("a/b"));
        assert!(!is_valid_id(""));
        assert!(!is_valid_id(&"x".repeat(65)));
    }

    #[test]
    fn import_list_remove_roundtrip() {
        let dir = std::env::temp_dir().join(format!("ns-custom-icons-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        unsafe {
            std::env::set_var("NS_SWITCH_HOME", &dir);
        }
        let src = dir.join("in.svg");
        std::fs::write(&src, "<svg viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"8\"/></svg>").unwrap();
        let id = import_svg(src.to_str().unwrap(), "test icon").unwrap();
        assert_eq!(id, "test-icon");
        let list = list_custom_icons();
        assert!(list.iter().any(|c| c.id == "test-icon"));
        assert!(read_svg("test-icon").unwrap().starts_with(b"<svg"));
        assert!(import_svg(src.to_str().unwrap(), "").unwrap() == "in");
        // 非 SVG 拒绝。
        let bad = dir.join("bad.svg");
        std::fs::write(&bad, "not svg").unwrap();
        assert!(import_svg(bad.to_str().unwrap(), "bad").is_err());
        remove_custom_icon("test-icon").unwrap();
        assert!(!list_custom_icons().iter().any(|c| c.id == "test-icon"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
