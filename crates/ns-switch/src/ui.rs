//! 版式工具：全局页页头/正文骨架与设置页分节/卡片/行（对齐 cc-switch v7 设计令牌）。
//!
//! - 页头：高 52、左右 24/16、gap 20、图标 20/22 + 标题 18/600 + 副标题 13 fg-3、右侧操作 gap 8。
//! - 设置分节：标题 15/600，标题与卡片间距 12。
//! - 设置卡片：圆角 10、surface 底、描边、行间分隔线。
//! - 设置行：px 16 / py 12、min-h 28、gap 16；标签 13/500、说明 12 fg-2。

use gpui::{Div, FontWeight, IntoElement, SharedString, div, prelude::*, px};
use ns_ui::theme;

/// 全局页页头（cc-switch `AppPageHeader` page 变体：图标 20 + 标题 18/600 + 副标题 13 fg-3）。
///
/// 返回的 div 已包含左侧标题组与中间弹簧，调用方直接 `.child(操作区)` 追加右侧操作。
pub fn page_header(
    title: impl Into<SharedString>,
    icon_id: Option<&'static str>,
    subtitle: Option<SharedString>,
) -> Div {
    let title: SharedString = title.into();
    let mut left = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_w_0()
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text())
                .whitespace_nowrap()
                .child(title),
        );
    if let Some(sub) = subtitle {
        left = left.child(
            div()
                .text_size(px(13.))
                .text_color(theme::text_faint())
                .whitespace_nowrap()
                .child(sub),
        );
    }
    let mut header = div()
        .min_h(px(52.))
        .flex_shrink_0()
        .py(px(8.))
        .pl(px(24.))
        .pr(px(16.))
        .flex()
        .items_center()
        .gap(px(20.))
        .border_b_1()
        .border_color(theme::stroke());
    if let Some(id) = icon_id {
        header = header.child(svg_icon(id, 20.));
    }
    header.child(left).child(div().flex_1().min_w(px(8.)))
}

/// 全局页页头图标（20px 线性 SVG，缺失时回退字形）。
pub fn svg_icon(icon_id: &'static str, size: f32) -> impl IntoElement {
    if crate::assets::icon_svg_path(icon_id).is_some() {
        gpui::svg()
            .path(format!("icons/{icon_id}.svg"))
            .size(px(size))
            .text_color(theme::text())
            .into_any_element()
    } else {
        div()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(size * 0.8))
            .text_color(theme::text())
            .child("◈")
            .into_any_element()
    }
}

/// 设置分节标题（cc-switch `SettingsBlock`：标题 15/600，min-h 28）。
pub fn settings_section(title: impl Into<SharedString>) -> Div {
    let title: SharedString = title.into();
    div()
        .flex()
        .items_center()
        .min_h(px(28.))
        .gap(px(8.))
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text())
                .child(title),
        )
}

/// 设置分节（标题 + 卡片），标题与卡片间距 12。
pub fn settings_block(title: impl Into<SharedString>, card: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(settings_section(title))
        .child(card)
}

/// 设置分节（标题 + 右侧操作 + 卡片）。
pub fn settings_block_action(
    title: impl Into<SharedString>,
    action: impl IntoElement,
    card: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(settings_section(title))
                .child(action),
        )
        .child(card)
}

/// 设置卡片容器（cc-switch `SettingsCard`：圆角 10、surface 底、描边、行间分隔线）。
pub fn settings_card() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(10.))
        .bg(theme::surface())
        .border_1()
        .border_color(theme::stroke())
        .overflow_hidden()
}

/// 卡片内分隔：给第 2 行起的行加顶部细线。
pub fn row_divider(row: Div, first: bool) -> Div {
    if first {
        row
    } else {
        row.border_t_1().border_color(theme::stroke())
    }
}

/// 设置卡片内一行（cc-switch `SettingsRow`：px 16 / py 12、min-h 28、gap 16）。
///
/// 左侧标签 13/500 + 可选说明 12 fg-2；右侧控件组 gap 8。
pub fn settings_row(
    label: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    let label: SharedString = label.into();
    div()
        .px(px(16.))
        .py(px(12.))
        .min_h(px(28.))
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
        .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::text())
                        .child(label),
                )
                .when_some(description, |el, d| {
                    el.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_dim())
                            .child(d),
                    )
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(control),
        )
}

/// 设置行（标签/说明 + 下方整行内容，如输入框、按钮行）。内容与标签间距 10。
pub fn settings_row_stack(
    label: impl Into<SharedString>,
    description: Option<SharedString>,
    body: impl IntoElement,
) -> Div {
    let label: SharedString = label.into();
    div()
        .w_full()
        .px(px(16.))
        .py(px(12.))
        .flex()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex()
        .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::text())
                        .child(label),
                )
                .when_some(description, |el, d| {
                    el.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_dim())
                            .child(d),
                    )
                }),
        )
        .child(body)
}

/// 设置行（自定义标题区元素 + 下方内容），用于标题带徽章/图标等复杂头部。
pub fn settings_row_custom(head: impl IntoElement, body: impl IntoElement) -> Div {
    div()
        .px(px(16.))
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(head)
        .child(body)
}

/// 设置卡片内的小标题行（如列表分区：13/500 标签 + 右侧操作）。
pub fn settings_list_row(head: impl IntoElement, body: impl IntoElement) -> Div {
    div()
        .px(px(16.))
        .py(px(12.))
        .flex()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(head)
        .child(body)
}

/// 设置卡片内的提示/说明文字（12 fg-2）。
pub fn settings_hint(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(theme::text_dim())
        .child(text.into())
}

/// 设置卡片内的一条行内列表项（左侧文本 12 fg-2 + 右侧操作按钮）。
pub fn settings_list_item(text: impl Into<SharedString>, action: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(28.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .text_color(theme::text_dim())
                .child(text.into()),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(action),
        )
}
