//! 静态资源（品牌 SVG 图标）：供 GPUI `svg()` 元素加载。
//!
//! 图标为 24×24 描边 SVG（不透明黑色），由 GPUI 渲染为 alpha 蒙版后按
//! `text_color` 着色（与 lucide 图标一致的着色方式）。

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// 品牌图标资源表：`(路径, SVG 字节)`。
const ICON_ASSETS: &[(&str, &[u8])] = &[
    ("icons/anthropic.svg", include_bytes!("../assets/icons/anthropic.svg")),
    ("icons/openai.svg", include_bytes!("../assets/icons/openai.svg")),
    ("icons/google.svg", include_bytes!("../assets/icons/google.svg")),
    ("icons/grok.svg", include_bytes!("../assets/icons/grok.svg")),
    ("icons/copilot.svg", include_bytes!("../assets/icons/copilot.svg")),
    ("icons/api.svg", include_bytes!("../assets/icons/api.svg")),
    ("icons/router.svg", include_bytes!("../assets/icons/router.svg")),
    ("icons/cloud.svg", include_bytes!("../assets/icons/cloud.svg")),
    ("icons/code.svg", include_bytes!("../assets/icons/code.svg")),
    ("icons/sub.svg", include_bytes!("../assets/icons/sub.svg")),
    ("icons/flow.svg", include_bytes!("../assets/icons/flow.svg")),
    ("icons/local.svg", include_bytes!("../assets/icons/local.svg")),
    ("icons/mini.svg", include_bytes!("../assets/icons/mini.svg")),
    ("icons/kimi.svg", include_bytes!("../assets/icons/kimi.svg")),
    ("icons/pi.svg", include_bytes!("../assets/icons/pi.svg")),
    ("icons/hermes.svg", include_bytes!("../assets/icons/hermes.svg")),
    ("icons/claw.svg", include_bytes!("../assets/icons/claw.svg")),
    ("icons/omp.svg", include_bytes!("../assets/icons/omp.svg")),
    ("icons/stepcode.svg", include_bytes!("../assets/icons/stepcode.svg")),
    ("icons/workbuddy.svg", include_bytes!("../assets/icons/workbuddy.svg")),
    ("icons/codebuddy.svg", include_bytes!("../assets/icons/codebuddy.svg")),
    ("icons/zcode.svg", include_bytes!("../assets/icons/zcode.svg")),
    ("icons/qoder.svg", include_bytes!("../assets/icons/qoder.svg")),
    ("icons/dsh.svg", include_bytes!("../assets/icons/dsh.svg")),
    ("icons/ui-server.svg", include_bytes!("../assets/icons/ui-server.svg")),
    ("icons/ui-puzzle.svg", include_bytes!("../assets/icons/ui-puzzle.svg")),
    ("icons/ui-book.svg", include_bytes!("../assets/icons/ui-book.svg")),
    ("icons/ui-history.svg", include_bytes!("../assets/icons/ui-history.svg")),
    ("icons/ui-key.svg", include_bytes!("../assets/icons/ui-key.svg")),
    ("icons/ui-chart.svg", include_bytes!("../assets/icons/ui-chart.svg")),
    ("icons/ui-grid.svg", include_bytes!("../assets/icons/ui-grid.svg")),
    ("icons/ui-settings.svg", include_bytes!("../assets/icons/ui-settings.svg")),
    ("icons/ui-route.svg", include_bytes!("../assets/icons/ui-route.svg")),
    ("icons/ui-wrench.svg", include_bytes!("../assets/icons/ui-wrench.svg")),
    ("icons/ui-folder.svg", include_bytes!("../assets/icons/ui-folder.svg")),
    ("icons/ui-layers.svg", include_bytes!("../assets/icons/ui-layers.svg")),
    ("icons/ui-file.svg", include_bytes!("../assets/icons/ui-file.svg")),
    ("icons/ui-search.svg", include_bytes!("../assets/icons/ui-search.svg")),
    ("icons/ui-plus.svg", include_bytes!("../assets/icons/ui-plus.svg")),
    ("icons/ui-sparkle.svg", include_bytes!("../assets/icons/ui-sparkle.svg")),
    ("icons/ui-back.svg", include_bytes!("../assets/icons/ui-back.svg")),
    ("icons/ui-globe.svg", include_bytes!("../assets/icons/ui-globe.svg")),
    ("icons/ui-info.svg", include_bytes!("../assets/icons/ui-info.svg")),
];

/// 品牌图标资源（`AssetSource` 实现）。
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(id) = path
            .strip_prefix("icons/custom/")
            .and_then(|p| p.strip_suffix(".svg"))
        {
            // 自定义图标：从 `~/.ns-switch/custom-icons/` 读取（带 id 合法性校验）。
            return Ok(crate::custom_icons::read_svg(id).map(Cow::Owned));
        }
        Ok(ICON_ASSETS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICON_ASSETS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

/// 图标 id → SVG 资源路径（未知返回 None，调用方回退字形）。
pub fn icon_svg_path(icon_id: &str) -> Option<String> {
    let id = icon_id.trim();
    if id.is_empty() {
        return None;
    }
    if let Some(custom) = id.strip_prefix("custom:") {
        let custom = custom.trim();
        if !crate::custom_icons::is_valid_id(custom) {
            return None;
        }
        return Some(format!("icons/custom/{custom}.svg"));
    }
    ICON_ASSETS
        .iter()
        .find(|(p, _)| p.strip_prefix("icons/") == Some(&format!("{id}.svg")))
        .map(|(p, _)| (*p).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_assets_cover_all_brand_icons() {
        for (id, _, _) in ns_presets::ICONS {
            let path = icon_svg_path(id).unwrap_or_else(|| panic!("缺少图标资源: {id}"));
            let bytes = Assets.load(&path).unwrap().expect("asset 可加载");
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("<svg"), "{id} 不是 SVG");
            assert!(text.contains("viewBox=\"0 0 24 24\""), "{id} viewBox 不符");
        }
        assert!(icon_svg_path("unknown-brand").is_none());
        assert!(icon_svg_path("").is_none());
        assert!(Assets.load("icons/nope.svg").unwrap().is_none());
        assert!(!Assets.list("icons/").unwrap().is_empty());
    }
}
