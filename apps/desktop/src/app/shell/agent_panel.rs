//! 右侧 Agent 面板。
//!
//! Agent 是工作区的常驻参与者，不是漂浮的聊天窗。面板顶部始终显示它当前拿到
//! 的上下文（学习计划、材料、概念），用户能看见 Agent 在「看什么」；对话、分析、
//! 提案、活动四个页签共用这一份上下文。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{AgentPanelTab, WorkspacePage, WorkspaceView};
use crate::app::theme::DesignTokens as _;

pub(super) fn agent_panel(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let busy = view.chat_busy() || view.scanning || view.planning || view.deepening;
    let status = if busy { "工作中" } else { "就绪" };

    let content = match view.agent_tab {
        AgentPanelTab::Chat => view.chat_view(cx),
        AgentPanelTab::Analysis => analysis(view, cx),
        AgentPanelTab::Proposals => proposals(view, cx),
        AgentPanelTab::Activity => activity(view, cx),
    };

    v_flex()
        .size_full()
        .min_w(px(0.))
        .bg(theme.sidebar)
        .border_l_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .h(px(44.))
                .flex_none()
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(theme.border)
                .child(div().text_sm().font_semibold().child("✳ Agent"))
                .child(
                    div()
                        .text_xs()
                        .text_color(if busy { theme.warning } else { theme.success })
                        .child(format!("● {status}")),
                )
                .child(
                    h_flex().ml_auto().gap_1().child(
                        Button::new("agent-collapse")
                            .small()
                            .outline()
                            .label("×")
                            .tooltip("收起 Agent 面板")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_agent_visible(false, cx);
                            })),
                    ),
                ),
        )
        .child(tabs(view, cx))
        .child(context_box(view, cx))
        .child(div().flex_1().min_h(px(0.)).child(content))
        .into_any_element()
}

fn tabs(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    h_flex()
        .w_full()
        .flex_none()
        .px_2()
        .py_1()
        .gap_0p5()
        .border_b_1()
        .border_color(theme.border)
        .children(
            [
                AgentPanelTab::Chat,
                AgentPanelTab::Analysis,
                AgentPanelTab::Proposals,
                AgentPanelTab::Activity,
            ]
            .into_iter()
            .map(|tab| {
                let active = view.agent_tab == tab;
                div()
                    .id(ElementId::Name(format!("agent-tab-{}", tab.label()).into()))
                    .px_2()
                    .py_1()
                    .rounded(px(4.))
                    .text_xs()
                    .cursor_pointer()
                    .text_color(if active {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .when(active, |this| {
                        this.bg(theme.selection_fill()).font_semibold()
                    })
                    .when(!active, |this| {
                        this.hover(|style| style.bg(theme.surface_hover()))
                    })
                    .child(tab.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.agent_tab = tab;
                        cx.notify();
                    }))
            }),
        )
        .into_any_element()
}

/// 当前上下文。空槽位不隐藏，用户需要知道 Agent「没有」拿到什么。
fn context_box(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let plan = view
        .open_plan
        .and_then(|ix| view.plans.get(ix))
        .map(|p| p.plan.title.clone());
    let stage = view
        .plan_stages
        .iter()
        .find(|b| b.stage.status == ueberneon_domain::StageStatus::Active)
        .map(|b| b.stage.title.clone());
    let task = view
        .plan_stages
        .iter()
        .flat_map(|b| b.tasks.iter())
        .find(|t| t.status != ueberneon_domain::TaskStatus::Completed)
        .map(|t| t.title.clone());
    let material = view
        .current_material
        .and_then(|ix| view.materials.get(ix))
        .map(|m| m.material.title.clone());
    let concept = view.selected_row().map(|r| r.concept.title.clone());

    v_flex()
        .flex_none()
        .mx_3()
        .my_2()
        .p_2()
        .gap_1()
        .rounded(px(6.))
        .bg(theme.surface_secondary())
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child("当前上下文"),
        )
        .child(context_line("学习计划", plan, theme.muted_foreground))
        .child(context_line("当前阶段", stage, theme.muted_foreground))
        .child(context_line("当前任务", task, theme.muted_foreground))
        .child(context_line("材料", material, theme.muted_foreground))
        .child(context_line("概念", concept, theme.muted_foreground))
        .when_some(view.chat().and_then(|c| c.preset.clone()), |this, text| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.accent)
                    .child(format!("选区 · {}", truncate(&text, 40))),
            )
        })
        .into_any_element()
}

fn context_line(label: &'static str, value: Option<String>, color: gpui::Hsla) -> AnyElement {
    h_flex()
        .gap_2()
        .text_xs()
        .child(div().w(px(56.)).text_color(color).child(label))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_color(if value.is_some() {
                    color
                } else {
                    color.opacity(0.6)
                })
                .child(value.unwrap_or_else(|| "—".to_string())),
        )
        .into_any_element()
}

fn analysis(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let material = view.current_material.and_then(|ix| view.materials.get(ix));
    let title = material
        .map(|m| m.material.title.clone())
        .unwrap_or_else(|| "未选择材料".to_string());
    let pages = material.map(|m| m.pages).unwrap_or(0);

    v_flex()
        .id("agent-analysis")
        .size_full()
        .overflow_y_scroll()
        .p_3()
        .gap_3()
        .child(
            div()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child("材料分析"),
        )
        .child(
            v_flex()
                .gap_1()
                .child(div().text_sm().font_semibold().child(title))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{pages} 页 · {} 个候选概念 · {} 条待确认关系",
                            view.candidates.len(),
                            view.pending_relations.len()
                        )),
                ),
        )
        .child(
            h_flex()
                .gap_1()
                .flex_wrap()
                .child(
                    Button::new("agent-scan")
                        .small()
                        .outline()
                        .label(if view.scanning {
                            "扫描中…"
                        } else {
                            "扫描全书"
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.start_scan(cx))),
                )
                .child(
                    Button::new("agent-candidates")
                        .small()
                        .outline()
                        .label("候选知识")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_center(super::super::CenterPane::Candidates, window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("agent-relations")
                        .small()
                        .outline()
                        .label("关系审核")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_center(super::super::CenterPane::Relations, window, cx);
                            cx.notify();
                        })),
                ),
        )
        .when(view.current_material.is_none(), |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("先在材料空间选择一份材料，Agent 才能分析它。"),
            )
        })
        .into_any_element()
}

fn proposals(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let pending: Vec<_> = view
        .proposals
        .iter()
        .filter(|p| p.status == ueberneon_domain::ProposalStatus::Pending)
        .collect();

    v_flex()
        .id("agent-proposals")
        .size_full()
        .overflow_y_scroll()
        .p_3()
        .gap_2()
        .child(
            div()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child(format!("待审核 · {}", pending.len())),
        )
        .when(pending.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("没有待审核的提案。Agent 的改动不会自动写进正式 Wiki。"),
            )
        })
        .children(pending.into_iter().map(|p| {
            h_flex()
                .id(ElementId::Name(p.id.clone().into()))
                .w_full()
                .p_2()
                .gap_2()
                .rounded(px(5.))
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .cursor_pointer()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(0.))
                        .gap_0p5()
                        .child(
                            div().text_xs().child(
                                p.page_title
                                    .clone()
                                    .unwrap_or_else(|| p.proposal_type.clone()),
                            ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(format!("类型：{}", p.proposal_type)),
                        ),
                )
                .child(div().text_xs().text_color(theme.text_muted()).child("›"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.go_to(WorkspacePage::Proposals, window, cx);
                }))
        }))
        .into_any_element()
}

fn activity(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let jobs = [
        ("材料导入", view.importing),
        ("知识扫描", view.scanning),
        ("按章深化", view.deepening),
        ("计划生成", view.planning),
        ("对话请求", view.chat_busy()),
    ];

    v_flex()
        .id("agent-activity")
        .size_full()
        .overflow_y_scroll()
        .p_3()
        .gap_2()
        .child(
            div()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child("后台任务"),
        )
        .children(jobs.into_iter().map(|(label, running)| {
            h_flex()
                .w_full()
                .py_1()
                .justify_between()
                .text_xs()
                .child(div().text_color(theme.muted_foreground).child(label))
                .child(
                    div()
                        .text_color(if running {
                            theme.warning
                        } else {
                            theme.text_muted()
                        })
                        .child(if running { "进行中" } else { "空闲" }),
                )
        }))
        .child(
            div()
                .pt_2()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child("最近状态"),
        )
        .child(div().text_xs().text_color(theme.muted_foreground).child(
            if view.status.is_empty() {
                "暂无活动记录".to_string()
            } else {
                view.status.clone()
            },
        ))
        .child(
            h_flex()
                .pt_2()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.))
                        .font_semibold()
                        .text_color(theme.text_muted())
                        .child(format!("失败记录 · {}", view.failures.len())),
                )
                .when(!view.failures.is_empty(), |this| {
                    this.child(
                        Button::new("clear-failures")
                            .small()
                            .outline()
                            .label("清除")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_failures();
                                cx.notify();
                            })),
                    )
                }),
        )
        .when(view.failures.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("没有失败记录。失败的任务会留在这里，而不是一闪而过。"),
            )
        })
        .children(view.failures.iter().map(|failure| {
            v_flex()
                .w_full()
                .p_2()
                .gap_0p5()
                .rounded(px(5.))
                .bg(theme.background)
                .border_1()
                .border_color(theme.danger)
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(theme.danger)
                                .child(failure.scope),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(failure.at.format("%m-%d %H:%M:%S").to_string()),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(failure.message.clone()),
                )
        }))
        .into_any_element()
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}
