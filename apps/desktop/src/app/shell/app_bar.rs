//! 顶部应用栏：品牌、工作区身份、全局搜索、后台任务、布局开关。
//!
//! 搜索框是全局入口：回车把关键词交给知识空间的概念搜索并跳转过去。
//! 没有结果的搜索会留在原页面并给出提示，而不是假装成功。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, button::Button, button::ButtonVariants as _, h_flex,
    input::Input,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::WorkspaceView;

/// 小号图标按钮。`Button` 的图标字体依赖资源，这里用字符按钮保证离线可用。
pub(super) fn shell_icon_button(id: impl Into<ElementId>, label: &'static str) -> Button {
    Button::new(id).small().outline().label(label)
}

pub(super) fn app_bar(
    view: &WorkspaceView,
    _window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();

    let jobs = [
        (view.importing, "导入中"),
        (view.planning, "规划中"),
        (view.chat_busy(), "思考中"),
    ];
    let running: Vec<&str> = jobs
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, label)| *label)
        .collect();

    h_flex()
        .debug_selector(|| "app-bar".to_string())
        .w_full()
        .h(crate::app::geometry::app_bar_height())
        .flex_none()
        .pr_3()
        // 系统标题栏是透明的，三个红绿灯浮在左上角：左边要给它们让出位置。
        // 这条写在 `pr_3` 旁边、不用 `px_3`——`px_3` 会把左内边距改回 12。
        .pl(px(super::super::TRAFFIC_LIGHTS_W))
        .gap_2()
        // 顶栏透明：夜空与地平线是整窗的背景，顶栏不再自己铺一块色（2026-12-08）。
        // 顶栏只放"现在要用的"：搜索、新对话、导入。
        // 品牌与工作区名挪进侧栏（它们是"我在哪"，不是"我要做什么"）；
        // 布局开关只在命令面板里；设置走侧栏底部——同一个入口不出两个地方。
        .child(
            div()
                .flex_1()
                .max_w(px(420.))
                .min_w(px(160.))
                .child(Input::new(&view.global_search).small()),
        )
        // 后台任务只在忙的时候占位；空闲时整块消失，顶栏就少一个元素。
        .when(!running.is_empty() || !view.failures.is_empty(), |this| {
            this.child(
                h_flex()
                    .flex_none()
                    .text_xs()
                    .text_color(if !view.failures.is_empty() {
                        theme.danger
                    } else {
                        theme.warning
                    })
                    .child(if !view.failures.is_empty() {
                        format!("● {} 个任务失败", view.failures.len())
                    } else {
                        format!("● {}", running.join(" · "))
                    }),
            )
        })
        .child(
            h_flex()
                .ml_auto()
                .gap_1()
                .flex_none()
                .child(
                    Button::new("app-new-chat")
                        .small()
                        .outline()
                        .label("新对话")
                        .on_click(cx.listener(|this, _, window, cx| this.new_chat_tab(window, cx))),
                )
                .child(
                    // 顶栏唯一的主动作：填充星光色，和另外两个描边按钮分开
                    // （原型 §6.3 主操作）。
                    Button::new("app-import")
                        .small()
                        .primary()
                        .label("导入材料")
                        .on_click(cx.listener(|this, _, _, cx| this.pick_and_import(cx))),
                ),
        )
}
