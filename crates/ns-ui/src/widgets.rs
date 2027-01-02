//! 通用 GPUI 组件：品牌徽标、按钮、胶囊徽章、状态点（移植自 ns-embed-ide widgets.rs）。

use gpui::{
    Div, ElementId, FontWeight, Hsla, SharedString, Stateful, div, prelude::*, px, rgb,
};

use crate::theme;

pub fn brand_mark(size: f32) -> Div {
    div()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::gold_gradient())
        .border_1()
        .border_color(theme::alpha(0xffebc8, 0.45))
        .text_color(theme::dark_text())
        .font_family(theme::SERIF_FONT)
        .font_weight(FontWeight::BOLD)
        .text_size(px(size * 0.42))
        .shadow(vec![gpui::BoxShadow {
            color: theme::alpha(0xc9a25f, 0.55),
            offset: gpui::point(gpui::px(0.), gpui::px(6.)),
            blur_radius: gpui::px(18.),
            spread_radius: gpui::px(-4.),
        }])
        .child("切")
}

pub fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .h(px(32.))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(theme::action_background())
        .border_1()
        .border_color(theme::alpha(0xffebc8, 0.35))
        .text_color(theme::dark_text())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(13.))
        .shadow(vec![gpui::BoxShadow {
            color: theme::alpha(0xc9a25f, 0.45),
            offset: gpui::point(gpui::px(0.), gpui::px(6.)),
            blur_radius: gpui::px(20.),
            spread_radius: gpui::px(-6.),
        }])
        .cursor_pointer()
        .hover(|style| style.opacity(0.92))
        .active(|style| style.opacity(0.85))
        .child(label)
}

pub fn danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .h(px(32.))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(theme::danger())
        .border_1()
        .border_color(theme::danger_a(0.55))
        .text_color(rgb(0xffffff))
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(13.))
        .cursor_pointer()
        .hover(|style| style.opacity(0.92))
        .active(|style| style.opacity(0.85))
        .child(label)
}

/// 中性描边按钮（cc-switch `neutral`：h 32、px 14、圆角 6、surface 底 + border-strong 描边、13px/500）。
pub fn ghost_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .h(px(32.))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded(px(6.))
        .bg(theme::surface())
        .border_1()
        .border_color(theme::border_strong())
        .text_color(theme::text())
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|style| style.bg(theme::subtle()))
        .child(label)
}

/// 卡片/侧栏胶囊（cc-switch CardChipBadge：高 18、px 6、圆角全、11px/500、软底无描边）。
pub fn pill(label: impl Into<SharedString>, tone: Hsla) -> Div {
    let label: SharedString = label.into();
    div()
        .h(px(18.))
        .px(px(6.))
        .flex()
        .items_center()
        .flex_shrink_0()
        .whitespace_nowrap()
        .rounded_full()
        .bg(tone.opacity(0.14))
        .text_color(tone)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
}

pub fn section_label(label: impl Into<SharedString>) -> Div {
    let label: SharedString = label.into();
    div()
        .text_color(theme::text_faint())
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

pub fn status_dot(color: Hsla, size: f32) -> Div {
    div()
        .size(px(size))
        .rounded_full()
        .bg(color)
        .shadow(vec![gpui::BoxShadow {
            color: color.opacity(0.55),
            offset: gpui::point(px(0.), px(0.)),
            blur_radius: px(8.),
            spread_radius: px(1.),
        }])
}
