//! Agent 工作区。
//!
//! 与右侧常驻面板的分工：面板服务当前任务，工作区展示 Agent 在整份工作区里
//! 做过什么、能做什么。任务状态全部来自真实的后台标志，尚未有任务记录表，
//! 所以这里不编造历史。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, h_flex, v_flex,
};
use gpui_kit::*;

use super::super::CenterPane;
use super::super::WorkspaceView;
use super::super::shell::{AgentPanelTab, WorkspacePage};
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn agent_workspace(
    view: &WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();

    h_flex()
        .size_full()
        .child(
            v_flex()
                .id("agent-workspace-scroll")
                .w(px(320.))
                .flex_none()
                .h_full()
                .overflow_y_scroll()
                .p_4()
                .gap_3()
                .border_r_1()
                .border_color(theme.border)
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_2xl().font_semibold().child("Agent 工作区"))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("研究、分析、提取与学习支持。"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .font_semibold()
                        .text_color(theme.text_muted())
                        .child("当前任务"),
                )
                .child(task_rows(view, cx))
                .child(
                    div()
                        .pt_2()
                        .text_size(px(10.))
                        .font_semibold()
                        .text_color(theme.text_muted())
                        .child("能力"),
                )
                .child(capability(
                    "⌕  研究",
                    "查找并比较权威来源，识别知识缺口。",
                    &theme,
                ))
                .child(capability(
                    "◇  知识",
                    "提取概念、发现关系、比较定义。",
                    &theme,
                ))
                .child(capability(
                    "◷  学习",
                    "生成计划、检查前置、评估证据。",
                    &theme,
                ))
                .child(capability("↻  维护", "发现重复概念与缺失引用。", &theme))
                .child(
                    Button::new("agent-open-panel")
                        .outline()
                        .label("在侧栏中打开对话")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_agent_visible(true, cx);
                            this.agent_tab = AgentPanelTab::Chat;
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(view.chat_view(cx)),
        )
        .into_any_element()
}

fn task_rows(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let jobs = [
        ("材料导入", view.importing, "解析、OCR、公式识别与索引"),
        ("知识扫描", view.scanning, "提取候选概念与关系"),
        ("按章深化", view.deepening, "为当前章节生成结构化知识"),
        ("计划生成", view.planning, "研究主题并拆解学习路径"),
        ("对话请求", view.chat_busy(), "结合上下文回答当前问题"),
    ];

    v_flex()
        .w_full()
        .rounded(px(8.))
        .bg(theme.sidebar)
        .border_1()
        .border_color(theme.border)
        .p_1()
        .children(jobs.into_iter().map(|(label, running, hint)| {
            h_flex()
                .w_full()
                .px_2()
                .py_2()
                .gap_2()
                .justify_between()
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(div().text_sm().child(label))
                        .child(div().text_xs().text_color(theme.text_muted()).child(hint)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(if running {
                            theme.warning
                        } else {
                            theme.text_muted()
                        })
                        .child(if running { "运行中" } else { "空闲" }),
                )
        }))
        .child(
            h_flex()
                .px_2()
                .pt_2()
                .gap_1()
                .child(
                    Button::new("agent-ws-candidates")
                        .small()
                        .outline()
                        .label(format!("候选知识 {}", view.candidates.len()))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_center(CenterPane::Candidates, window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("agent-ws-relations")
                        .small()
                        .outline()
                        .label(format!("关系审核 {}", view.pending_relations.len()))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_center(CenterPane::Relations, window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("agent-ws-proposals")
                        .small()
                        .outline()
                        .label("提案")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.go_to(WorkspacePage::Proposals, window, cx)
                        })),
                ),
        )
        .into_any_element()
}

fn capability(
    title: &'static str,
    hint: &'static str,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    h_flex()
        .w_full()
        .p_2()
        .gap_2()
        .rounded(px(6.))
        .bg(theme.sidebar)
        .border_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .gap_0p5()
                .child(div().text_sm().font_semibold().child(title))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(hint),
                ),
        )
        .into_any_element()
}
