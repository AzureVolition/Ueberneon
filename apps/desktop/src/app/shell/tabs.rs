//! 主工作区顶部的文档标签栏。
//!
//! 标签粒度是文档：概念、材料、学习计划各自独立，切换时恢复各自的页码、子视图
//! 与未保存草稿。标签可以拖动重排；概览固定在最左，不能关闭也不能被拖走。

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::WorkspaceView;
use crate::app::theme::DesignTokens as _;

/// 拖拽时携带的来源索引。只用于同一次拖动，不做跨窗口拖拽。
#[derive(Clone)]
struct TabDrag(usize);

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
            .child(self.0.clone())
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
            h_flex()
                .ml_auto()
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
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_tab(ix, window, cx);
                }))
                .on_drag(TabDrag(ix), move |_, _, _, cx| {
                    cx.stop_propagation();
                    let label = drag_label.clone();
                    cx.new(|_| TabDragPreview(label))
                })
                .child(title),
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
