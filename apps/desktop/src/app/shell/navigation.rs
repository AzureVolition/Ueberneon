//! 左侧主导航。
//!
//! 规范要求「知识」和「学习者」在视觉上同等重要，因此两者放在同一组、同样
//! 的字号与缩进，不做主次区分。分组标题只是路标，不是可点击项。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{WorkspacePage, WorkspaceView};
use crate::app::theme::DesignTokens as _;

struct NavItem {
    page: WorkspacePage,
    icon: &'static str,
}

pub(super) fn navigation(
    view: &WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let pending_proposals = view
        .proposals
        .iter()
        .filter(|p| p.status == ueberneon_domain::ProposalStatus::Pending)
        .count();

    v_flex()
        .size_full()
        .bg(theme.sidebar)
        .border_r_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .px_3()
                .pt_3()
                .pb_2()
                .gap_0p5()
                .child(div().text_sm().font_semibold().child("UeberNeon"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child("个人知识工作台"),
                ),
        )
        .child(
            // 新建对话放在分组之上：它是「开始一件事」，不是某个空间里的条目。
            v_flex().px_2().pb_2().child(
                Button::new("nav-new-chat")
                    .small()
                    .label("＋ 新建对话")
                    .on_click(cx.listener(|this, _, window, cx| this.new_chat_tab(window, cx))),
            ),
        )
        .child(
            v_flex()
                .id("nav-scroll")
                .flex_1()
                .overflow_y_scroll()
                .px_2()
                .pb_3()
                .children(nav_tree(view, pending_proposals, cx)),
        )
        .into_any_element()
}

/// 分组 + 条目。单独拉出来是因为 `children` 需要一次性拿到所有节点。
fn nav_tree(
    view: &WorkspaceView,
    pending_proposals: usize,
    cx: &mut Context<WorkspaceView>,
) -> Vec<AnyElement> {
    let groups: [(&str, &[NavItem]); 6] = [
        (
            "工作区",
            &[NavItem {
                page: WorkspacePage::Overview,
                icon: "◈",
            }],
        ),
        (
            "知识",
            &[
                NavItem {
                    page: WorkspacePage::Knowledge,
                    icon: "◇",
                },
                NavItem {
                    page: WorkspacePage::Learner,
                    icon: "◎",
                },
            ],
        ),
        (
            "资源",
            &[NavItem {
                page: WorkspacePage::Materials,
                icon: "▤",
            }],
        ),
        (
            "学习",
            &[NavItem {
                page: WorkspacePage::Learning,
                icon: "◷",
            }],
        ),
        (
            "智能体",
            &[NavItem {
                page: WorkspacePage::Agent,
                icon: "✳",
            }],
        ),
        (
            "系统",
            &[
                NavItem {
                    page: WorkspacePage::Proposals,
                    icon: "⇄",
                },
                NavItem {
                    page: WorkspacePage::Settings,
                    icon: "⚙",
                },
            ],
        ),
    ];

    let mut out = Vec::new();
    for (label, items) in groups {
        out.push(
            div()
                .px_2()
                .pt_3()
                .pb_1()
                .text_size(px(10.))
                .font_semibold()
                .text_color(cx.theme().text_muted())
                .child(label)
                .into_any_element(),
        );
        for item in items {
            let badge = match item.page {
                WorkspacePage::Proposals if pending_proposals > 0 => Some(pending_proposals),
                _ => None,
            };
            out.push(nav_item(view, item.page, item.icon, badge, cx).into_any_element());
        }
    }
    out
}

fn nav_item(
    view: &WorkspaceView,
    page: WorkspacePage,
    icon: &'static str,
    badge: Option<usize>,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let selected = view.page == page;

    h_flex()
        .id(ElementId::Name(format!("nav-{}", page.id()).into()))
        .w_full()
        .h(px(32.))
        .px_2()
        .gap_2()
        .rounded(px(5.))
        .cursor_pointer()
        .text_sm()
        .text_color(if selected {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .when(selected, |this| {
            this.bg(theme.accent_soft()).font_semibold()
        })
        .when(!selected, |this| {
            this.hover(|style| style.bg(theme.surface_hover()))
        })
        .child(
            div()
                .w(px(16.))
                .flex_none()
                .text_center()
                .text_color(if selected {
                    theme.accent
                } else {
                    theme.text_muted()
                })
                .child(icon),
        )
        .child(div().flex_1().min_w(px(0.)).child(page.label()))
        .when_some(badge, |this, count| {
            this.child(
                div()
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(theme.surface_secondary())
                    .text_xs()
                    .text_color(theme.warning)
                    .child(count.to_string()),
            )
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.go_to(page, window, cx);
        }))
}
