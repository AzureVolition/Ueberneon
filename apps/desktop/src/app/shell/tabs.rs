//! 主工作区顶部的标签栏。
//!
//! Phase 1 的标签粒度是「工作区」：概览、知识空间、材料……每个空间保留自己的
//! 子视图状态（例如知识空间正在看候选知识还是关系审核）。文档级标签等阅读器
//! 重做时再接。概览是常驻标签，不提供关闭按钮。

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{WorkspacePage, WorkspaceView};
use crate::app::theme::DesignTokens as _;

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
        .children(view.tabs.iter().copied().map(|page| {
            let active = view.page == page;
            h_flex()
                .id(ElementId::Name(
                    format!("workspace-tab-{}", page.id()).into(),
                ))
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
                        .id(ElementId::Name(format!("tab-label-{}", page.id()).into()))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.go_to(page, cx);
                        }))
                        .child(page.label()),
                )
                .when(!page.pinned(), |this| {
                    this.child(
                        div()
                            .id(ElementId::Name(format!("close-tab-{}", page.id()).into()))
                            .px_1()
                            .rounded(px(3.))
                            .text_xs()
                            .text_color(theme.text_muted())
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.surface_hover()))
                            .child("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_tab(page, cx);
                            })),
                    )
                })
        }))
        .child(
            h_flex()
                .ml_auto()
                .px_2()
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted())
                .child(match view.page {
                    WorkspacePage::Knowledge => "双 Wiki · 知识为世界建模，学习者为掌握建模",
                    WorkspacePage::Learner => "未评估 ≠ 0：没有证据不等于能力弱",
                    WorkspacePage::Proposals => "Agent 只会提案，正式知识必须由你批准",
                    WorkspacePage::Materials => "材料是原文，不是 Wiki 页面",
                    _ => "",
                }),
        )
}
