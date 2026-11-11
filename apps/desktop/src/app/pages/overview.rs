//! 概览页。
//!
//! 它不是统计仪表盘，只回答四个问题：上次在做什么、最近发生了什么、有什么
//! 需要处理、下一步可以做什么。所有内容都来自真实状态；没有数据时给出去处，
//! 而不是画一张空卡片。

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, button::Button, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::shell::WorkspacePage;
use super::super::{CenterPane, WorkspaceView};
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn render(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let pending_proposals = view
        .proposals
        .iter()
        .filter(|p| p.status == ueberneon_domain::ProposalStatus::Pending)
        .count();
    let unassessed = view
        .learner_overview
        .as_ref()
        .map(|o| o.unassessed)
        .unwrap_or(0);

    // 「继续学习」优先当前打开的计划，否则第一个未完成的计划。
    let plan_ix = view.open_plan.or_else(|| {
        view.plans
            .iter()
            .position(|p| p.plan.status == ueberneon_domain::PlanStatus::Active)
            .or(if view.plans.is_empty() { None } else { Some(0) })
    });

    let mut page = v_flex()
        .id("overview-scroll")
        .size_full()
        .overflow_y_scroll()
        .p_6()
        .gap_5()
        .child(
            v_flex()
                .gap_1()
                .child(div().text_2xl().font_semibold().child("概览"))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("你的知识与学习，在同一处生长。"),
                ),
        );

    // ── 继续学习 ──
    page = page.child(section("继续学习", cx));
    match plan_ix.and_then(|ix| view.plans.get(ix).map(|row| (ix, row))) {
        Some((ix, row)) => {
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
            let percent = row.progress.percent();
            page = page.child(
                v_flex()
                    .w_full()
                    .p_4()
                    .gap_2()
                    .rounded(px(8.))
                    .bg(theme.sidebar)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_3()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_semibold()
                                            .child(row.plan.title.clone()),
                                    )
                                    .child(
                                        div().text_sm().text_color(theme.muted_foreground).child(
                                            stage.map_or_else(
                                                || "尚未进入具体阶段".to_string(),
                                                |s| format!("当前阶段 · {s}"),
                                            ),
                                        ),
                                    )
                                    .when_some(task, |this, task| {
                                        this.child(
                                            div()
                                                .text_sm()
                                                .text_color(theme.muted_foreground)
                                                .child(format!("当前任务 · {task}")),
                                        )
                                    }),
                            )
                            .child(Button::new("overview-continue").label("继续学习").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.open_plan = Some(ix);
                                    this.reload_plan_detail(ix, cx);
                                    this.go_to(WorkspacePage::Learning, cx);
                                }),
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .h(px(5.))
                                    .w_full()
                                    .rounded(px(5.))
                                    .bg(theme.muted)
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded(px(5.))
                                            .bg(theme.accent)
                                            .w(relative(percent as f32 / 100.)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted())
                                    .child(format!(
                                        "{}% · 完成 {} / {} 个任务",
                                        percent, row.progress.done, row.progress.total
                                    )),
                            ),
                    ),
            );
        }
        None => {
            page = page.child(empty_card(
                "还没有学习计划",
                "从一个具体目标开始：Agent 会研究主题、拆解前置知识，并给出可确认的阶段与任务。",
                None,
                cx,
            ));
        }
    }

    // ── 最近活动 / 需要处理 ──
    let mut recent = v_flex().gap_1();
    for row in view.rows.iter().take(3) {
        let title = row.concept.title.clone();
        let concept_id = row.concept.id.clone();
        let ix = view
            .rows
            .iter()
            .position(|r| r.concept.id == concept_id)
            .unwrap_or(0);
        recent = recent.child(row_button(
            format!("更新 · {title}"),
            "知识概念".to_string(),
            false,
            move |this, window, cx| {
                this.select(ix, window, cx);
                this.go_to(WorkspacePage::Knowledge, cx);
            },
            cx,
        ));
    }
    if view.rows.is_empty() {
        recent = recent.child(muted_line(
            "还没有知识概念。可以在知识空间新建，或从材料中提取候选。",
        ));
    }

    let mut attention = v_flex().gap_1();
    if pending_proposals > 0 {
        attention = attention.child(row_button(
            format!("{pending_proposals} 条提案待审核"),
            "Agent 想把改动写进正式 Wiki".to_string(),
            true,
            |this, _window, cx| this.go_to(WorkspacePage::Proposals, cx),
            cx,
        ));
    }
    if !view.pending_relations.is_empty() {
        let n = view.pending_relations.len();
        attention = attention.child(row_button(
            format!("{n} 条关系待确认"),
            "未确认的关系不进入前置知识链".to_string(),
            true,
            |this, _window, _cx| this.show_center(CenterPane::Relations),
            cx,
        ));
    }
    if unassessed > 0 {
        attention = attention.child(row_button(
            format!("{unassessed} 个概念尚无学习证据"),
            "未评估 ≠ 掌握，也不等于薄弱".to_string(),
            false,
            |this, _window, cx| this.go_to(WorkspacePage::Learner, cx),
            cx,
        ));
    }
    if !view.failures.is_empty() {
        let n = view.failures.len();
        let latest = view
            .failures
            .first()
            .map(|f| format!("{} · {}", f.scope, f.message))
            .unwrap_or_default();
        attention = attention.child(row_button(
            format!("{n} 个后台任务失败"),
            latest,
            true,
            |this, _window, cx| {
                this.agent_tab = super::super::shell::AgentPanelTab::Activity;
                this.go_to(WorkspacePage::Agent, cx);
            },
            cx,
        ));
    }
    if view.importing {
        attention = attention.child(row_button(
            "材料正在导入".to_string(),
            "解析与索引在后台进行".to_string(),
            false,
            |this, _window, cx| this.go_to(WorkspacePage::Materials, cx),
            cx,
        ));
    }
    if pending_proposals == 0
        && view.pending_relations.is_empty()
        && unassessed == 0
        && !view.importing
        && view.failures.is_empty()
    {
        attention = attention.child(muted_line("没有需要你处理的事情。"));
    }

    page = page.child(
        h_flex()
            .w_full()
            .gap_4()
            .items_start()
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_2()
                    .child(section("最近活动", cx))
                    .child(
                        v_flex()
                            .w_full()
                            .rounded(px(8.))
                            .bg(theme.sidebar)
                            .border_1()
                            .border_color(theme.border)
                            .p_2()
                            .child(recent),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(0.))
                    .gap_2()
                    .child(section("需要处理", cx))
                    .child(
                        v_flex()
                            .w_full()
                            .rounded(px(8.))
                            .bg(theme.sidebar)
                            .border_1()
                            .border_color(theme.border)
                            .p_2()
                            .child(attention),
                    ),
            ),
    );

    // ── 最近打开 ──
    page = page.child(section("最近打开", cx));
    let mut opened = v_flex().gap_1();
    if let Some(row) = view.selected_row() {
        let title = row.concept.title.clone();
        let ix = view.selected.unwrap_or(0);
        opened = opened.child(row_button(
            format!("◇  {title}"),
            "知识概念".to_string(),
            false,
            move |this, window, cx| {
                this.select(ix, window, cx);
                this.go_to(WorkspacePage::Knowledge, cx);
            },
            cx,
        ));
    }
    if let Some(ix) = view.current_material {
        if let Some(m) = view.materials.get(ix) {
            let title = m.material.title.clone();
            opened = opened.child(row_button(
                format!("▤  {title}"),
                "材料".to_string(),
                false,
                move |this, _window, cx| {
                    this.current_material = Some(ix);
                    this.show_center(CenterPane::Material);
                    this.load_current_page(cx);
                },
                cx,
            ));
        }
    }
    if let Some(ix) = view.open_plan {
        if let Some(p) = view.plans.get(ix) {
            let title = p.plan.title.clone();
            opened = opened.child(row_button(
                format!("◷  {title}"),
                "学习计划".to_string(),
                false,
                move |this, _window, cx| {
                    this.open_plan = Some(ix);
                    this.reload_plan_detail(ix, cx);
                    this.go_to(WorkspacePage::Learning, cx);
                },
                cx,
            ));
        }
    }
    if view.rows.is_empty() && view.materials.is_empty() && view.plans.is_empty() {
        opened = opened.child(muted_line("新工作区：先导入一本书，或定义一个学习目标。"));
    }
    page = page.child(
        v_flex()
            .w_full()
            .rounded(px(8.))
            .bg(theme.sidebar)
            .border_1()
            .border_color(theme.border)
            .p_2()
            .child(opened),
    );

    page = page.child(
        h_flex()
            .pt_2()
            .gap_2()
            .child(
                Button::new("overview-import")
                    .label("导入材料")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.go_to(WorkspacePage::Materials, cx);
                    })),
            )
            .child(
                Button::new("overview-new-plan")
                    .outline()
                    .label("新建学习计划")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.go_to(WorkspacePage::Learning, cx);
                    })),
            ),
    );

    page.into_any_element()
}

fn section(label: &'static str, _cx: &mut Context<WorkspaceView>) -> AnyElement {
    div()
        .pt_1()
        .text_base()
        .font_semibold()
        .child(label)
        .into_any_element()
}

fn muted_line(text: &'static str) -> AnyElement {
    div()
        .px_2()
        .py_2()
        .text_sm()
        .text_color(gpui::rgb(0x74766F))
        .child(text)
        .into_any_element()
}

fn empty_card(
    title: &'static str,
    body: &'static str,
    action: Option<(&'static str, WorkspacePage)>,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let mut card = v_flex()
        .w_full()
        .p_4()
        .gap_2()
        .rounded(px(8.))
        .bg(theme.sidebar)
        .border_1()
        .border_color(theme.border)
        .child(div().text_base().font_semibold().child(title))
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(body),
        );
    if let Some((label, page)) = action {
        card = card.child(
            Button::new("empty-card-action")
                .outline()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.go_to(page, cx))),
        );
    }
    card.into_any_element()
}

/// 一行可点击的记录。闭包接收视图、窗口和上下文，具体跳转由调用方决定。
fn row_button(
    title: String,
    meta: String,
    attention: bool,
    on_click: impl Fn(&mut WorkspaceView, &mut Window, &mut Context<WorkspaceView>) + 'static,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    h_flex()
        .id(ElementId::Name(title.clone().into()))
        .w_full()
        .px_2()
        .py_2()
        .gap_3()
        .justify_between()
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|style| style.bg(theme.surface_hover()))
        .child(
            v_flex()
                .min_w(px(0.))
                .gap_0p5()
                .child(div().text_sm().child(title))
                .child(
                    div()
                        .text_xs()
                        .text_color(if attention {
                            theme.warning
                        } else {
                            theme.text_muted()
                        })
                        .child(meta),
                ),
        )
        .child(div().text_xs().text_color(theme.text_muted()).child("›"))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
        }))
        .into_any_element()
}
