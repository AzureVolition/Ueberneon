//! 顶部应用栏：品牌、工作区身份、全局搜索、后台任务、布局开关。
//!
//! 搜索框是全局入口：回车把关键词交给知识空间的概念搜索并跳转过去。
//! 没有结果的搜索会留在原页面并给出提示，而不是假装成功。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, h_flex, input::Input, v_flex,
};
use gpui_kit::*;

use super::{WorkspacePage, WorkspaceView};
use crate::app::theme::{self, DesignTokens as _};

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
    let workspace = std::path::Path::new(&view.workspace_root)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "本地工作区".to_string());

    let jobs = [
        (view.importing, "导入中"),
        (view.scanning, "分析中"),
        (view.planning, "规划中"),
        (view.chat_busy(), "思考中"),
        (view.deepening, "整理中"),
    ];
    let running: Vec<&str> = jobs
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, label)| *label)
        .collect();

    h_flex()
        .w_full()
        .h(px(46.))
        .flex_none()
        .px_3()
        .gap_3()
        .bg(theme.sidebar)
        .border_b_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .gap_2()
                .flex_none()
                .child(div().text_color(theme.accent).child("◈"))
                .child(
                    v_flex()
                        .gap_0()
                        .child(div().text_sm().font_semibold().child("UeberNeon")),
                )
                .child(
                    div()
                        .ml_2()
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(theme.surface_secondary())
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(workspace),
                ),
        )
        .child(
            div()
                .flex_1()
                .max_w(px(420.))
                .min_w(px(160.))
                .child(Input::new(&view.global_search).small()),
        )
        .child(
            shell_icon_button("command-palette", "⌘K")
                .tooltip("命令面板")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_palette(window, cx);
                })),
        )
        .child(
            h_flex()
                .gap_1()
                .flex_none()
                .text_xs()
                .text_color(if !view.failures.is_empty() {
                    theme.danger
                } else if running.is_empty() {
                    theme.text_muted()
                } else {
                    theme.warning
                })
                .child(if !view.failures.is_empty() {
                    format!("● {} 个任务失败", view.failures.len())
                } else if running.is_empty() {
                    "● 空闲".to_string()
                } else {
                    format!("● {}", running.join(" · "))
                }),
        )
        .child(
            h_flex()
                .ml_auto()
                .gap_1()
                .flex_none()
                .child(
                    shell_icon_button("toggle-theme", if theme.is_dark() { "☀" } else { "◐" })
                        .tooltip("切换浅色 / 深色")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let dark = theme::toggle(cx);
                            this.status = if dark {
                                "已切换到深色主题".into()
                            } else {
                                "已切换到浅色主题".into()
                            };
                            this.persist_ui(cx);
                            cx.notify();
                        })),
                )
                .child(
                    shell_icon_button("toggle-nav", if view.nav_visible { "◧" } else { "▢" })
                        .tooltip(if view.nav_visible {
                            "隐藏导航"
                        } else {
                            "显示导航"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_nav_visible(!this.nav_visible, cx);
                        })),
                )
                .child(
                    shell_icon_button("toggle-agent", "✳")
                        .tooltip(if view.agent_visible {
                            "隐藏 Agent"
                        } else {
                            "显示 Agent"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_agent_visible(!this.agent_visible, cx);
                        })),
                )
                .child(
                    shell_icon_button("focus-mode", "⛶")
                        .tooltip("专注模式")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.focus_mode = !this.focus_mode;
                            cx.notify();
                        })),
                )
                .child(
                    shell_icon_button("app-settings", "⚙")
                        .tooltip("设置")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.go_to(WorkspacePage::Settings, window, cx)
                        })),
                ),
        )
}
