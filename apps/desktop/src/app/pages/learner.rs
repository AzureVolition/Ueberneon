//! 学习者空间页面。
//!
//! 与知识空间并列，而不是它的副本：左边是概念列表（带掌握状态），右边是
//! 选中概念的五项能力、证据录入与证据历史。未评估显示为「未评估」，不画成 0。

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::{WorkspaceView, learner_status_label, stat_chip, status_badge};
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn render(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let overview = view.learner_overview.clone().unwrap_or_default();

    v_flex()
        .size_full()
        .child(
            v_flex()
                .flex_none()
                .px_6()
                .pt_5()
                .pb_3()
                .gap_2()
                .border_b_1()
                .border_color(theme.border)
                .child(div().text_2xl().font_semibold().child("学习者空间"))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("你理解了什么，以及你实际能做什么。"),
                )
                .child(
                    h_flex()
                        .pt_1()
                        .gap_4()
                        .text_xs()
                        .child(stat_chip("已评估", overview.assessed, theme.green))
                        .child(stat_chip(
                            "未评估",
                            overview.unassessed,
                            theme.muted_foreground,
                        ))
                        .child(stat_chip("有薄弱项", overview.weak, theme.yellow))
                        .child(stat_chip("超过 30 天未复习", overview.stale, theme.blue))
                        .child(
                            div()
                                .ml_auto()
                                .text_color(theme.text_muted())
                                .child("未评估 ≠ 薄弱：前者是没有证据，后者是有证据表明弱"),
                        ),
                ),
        )
        .child(
            h_flex()
                .flex_1()
                .min_h(px(0.))
                .child(
                    v_flex()
                        .w(px(264.))
                        .h_full()
                        .flex_none()
                        .border_r_1()
                        .border_color(theme.border)
                        .bg(theme.sidebar)
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .text_size(px(10.))
                                .font_semibold()
                                .text_color(theme.text_muted())
                                .child(format!("概念 · {}", view.rows.len())),
                        )
                        .child(
                            v_flex()
                                .id("learner-concepts")
                                .flex_1()
                                .overflow_y_scroll()
                                .px_2()
                                .pb_2()
                                .children(view.rows.iter().enumerate().map(|(ix, row)| {
                                    let selected = view.selected == Some(ix);
                                    let badge = status_badge(row.status, cx);
                                    h_flex()
                                        .id(("learner-concept", ix))
                                        .w_full()
                                        .px_2()
                                        .py_2()
                                        .gap_2()
                                        .justify_between()
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .text_sm()
                                        .when(selected, |this| this.bg(theme.selection_fill()))
                                        .when(!selected, |this| {
                                            this.hover(|style| style.bg(theme.surface_hover()))
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.))
                                                .child(row.concept.title.clone()),
                                        )
                                        .child(match badge {
                                            Some((label, color)) => div()
                                                .text_xs()
                                                .px_1p5()
                                                .rounded(px(4.))
                                                .bg(color)
                                                .text_color(theme.background)
                                                .child(label)
                                                .into_any_element(),
                                            None => div()
                                                .text_xs()
                                                .text_color(theme.text_muted())
                                                .child(learner_status_label(row.status))
                                                .into_any_element(),
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.select(ix, window, cx);
                                            this.reload_learner(cx);
                                            cx.notify();
                                        }))
                                }))
                                .when(view.rows.is_empty(), |this| {
                                    this.child(
                                        div()
                                            .p_2()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child("还没有概念。先在知识空间创建概念或从材料中提取候选。"),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .h_full()
                        .child(view.learner_view(cx)),
                ),
        )
        .into_any_element()
}
