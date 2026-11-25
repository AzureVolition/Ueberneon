//! 主工作区顶部的文档标签栏。
//!
//! 标签粒度是文档：概念、材料、学习计划各自独立，切换时恢复各自的页码、子视图
//! 与未保存草稿。标签可以拖动重排；概览固定在最左，不能关闭也不能被拖走。

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{TabDrag, WorkspaceView};
use crate::app::theme::DesignTokens as _;

/// 标签标题的宽度上限：书名再长，标签也只到这里，超出部分以省略号收尾，
/// 完整标题挂在鼠标悬停上（`text_sm` 下约 12 个汉字）。
pub(crate) const TAB_TITLE_MAX_W: f32 = 180.;

struct TabDragPreview(String);

impl Render for TabDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .px_2()
            .py_1()
            .rounded(px(5.))
            .bg(theme.sidebar)
            .border_1()
            .border_color(theme.accent)
            .text_sm()
            .child(tab_title(self.0.clone()))
    }
}

pub(super) fn workspace_tabs(
    view: &WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();

    h_flex()
        .id("workspace-tabs")
        .w_full()
        .h(px(34.))
        .flex_none()
        .px_1()
        .gap_0p5()
        .bg(theme.background)
        .border_b_1()
        .border_color(theme.border)
        .overflow_x_scroll()
        .children(
            view.tabs
                .iter()
                .enumerate()
                .map(|(ix, tab)| tab_item(view, ix, tab.title.clone(), tab.kind.pinned(), cx)),
        )
        .child(
            div()
                .id("tab-menu-button")
                .ml_auto()
                .px_2()
                .flex_none()
                .text_xs()
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .hover(|style| style.bg(theme.surface_hover()))
                .child("⋯")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tab_menu_open = !this.tab_menu_open;
                    cx.notify();
                })),
        )
        .when(view.tab_menu_open, |this| {
            let active = view.active_tab;
            this.child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .px_2()
                    .text_xs()
                    .child(menu_action(
                        "close-others",
                        "关闭其他",
                        cx.listener(move |this, _, window, cx| {
                            this.close_other_tabs(active, window, cx);
                        }),
                    ))
                    .child(menu_action(
                        "close-all",
                        "关闭全部",
                        cx.listener(|this, _, window, cx| {
                            this.close_all_tabs(window, cx);
                        }),
                    ))
                    .child(
                        div()
                            .text_color(theme.text_muted())
                            .child("拖到正文区域可拆分为新窗口"),
                    ),
            )
        })
        .child(
            h_flex()
                .px_2()
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted())
                .child(match view.page {
                    super::WorkspacePage::Knowledge => "双 Wiki · 知识为世界建模，学习者为掌握建模",
                    super::WorkspacePage::Learner => "未评估 ≠ 0：没有证据不等于能力弱",
                    super::WorkspacePage::Proposals => "Agent 只会提案，正式知识必须由你批准",
                    super::WorkspacePage::Materials => "材料是原文，不是 Wiki 页面",
                    _ => "",
                }),
        )
}

/// 标题文字的显示盒：超过上限就截断；完整内容由调用方挂 tooltip。
fn tab_title(title: String) -> impl IntoElement {
    div()
        .flex_none()
        .max_w(px(TAB_TITLE_MAX_W))
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(title)
}

fn tab_item(
    view: &WorkspaceView,
    ix: usize,
    title: String,
    pinned: bool,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let active = view.active_tab == ix;
    let drag_label = title.clone();

    h_flex()
        .id(("workspace-tab", ix))
        .flex_none()
        .h(px(28.))
        .px_2()
        .gap_1()
        .rounded(px(5.))
        .text_sm()
        .text_color(if active {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .when(active, |this| this.bg(theme.sidebar).font_semibold())
        .when(!active, |this| {
            this.hover(|style| style.bg(theme.surface_hover()))
        })
        .child(
            div()
                .id(("tab-label", ix))
                .flex_none()
                // 测试要量标题的真实宽度：没有选择器只能靠肉眼。
                .debug_selector(move || format!("workspace-tab-label-{ix}"))
                .tooltip({
                    let full = title.clone();
                    move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
                    }
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_tab(ix, window, cx);
                }))
                .on_drag(TabDrag(ix), move |_, _, _, cx| {
                    cx.stop_propagation();
                    let label = drag_label.clone();
                    cx.new(|_| TabDragPreview(label))
                })
                .child(tab_title(title)),
        )
        .when(!pinned, |this| {
            this.child(
                div()
                    .id(("close-tab", ix))
                    .px_1()
                    .rounded(px(3.))
                    .text_xs()
                    .text_color(theme.text_muted())
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.surface_hover()))
                    .child("×")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_tab_at(ix, window, cx);
                    })),
            )
        })
        .on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
            this.move_tab(drag.0, ix, cx);
        }))
        .into_any_element()
}

fn menu_action(
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .px_1p5()
        .py_1()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|style| style.bg(gpui::rgba(0x00000011)))
        .child(label)
        .on_click(on_click)
        .into_any_element()
}
