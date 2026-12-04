//! 学习计划工作区页面。
//!
//! 与知识空间、材料阅读器同构：左栏是计划列表（连同「一句话目标 → 生成计划」），
//! 中间是「下一步 + 阶段任务」主线，右侧是可收起的上下文栏（知识范围 / 材料 /
//! 临时笔记 / 学习会话）。
//!
//! 为什么任务在中间：计划是项目，只有任务驱动进度；知识范围、材料、笔记、会话
//! 都是参考，不是主对象。旧视图把四块上下文堆在任务树之前，等于让用户每次打开
//! 计划都先读一遍参考资料才看到「我现在该做什么」。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, button::ButtonVariants as _,
    h_flex, input::Input, input::Textarea, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::{
    PlanSub, WorkspaceView, ability_label, plan_status_badge, stage_status_label, stat_chip,
};
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn render(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let (head, body) = match view.open_plan {
        Some(ix) => (
            plan_head(view, ix, &theme, cx),
            mainline(view, ix, &theme, cx),
        ),
        None => (list_head(view, &theme, cx), empty_center(&theme)),
    };

    h_flex()
        .size_full()
        .child(
            div()
                .w(px(264.))
                .h_full()
                .flex_none()
                .child(plan_pane(view, &theme, cx)),
        )
        .child(
            v_flex().flex_1().min_w(px(0.)).h_full().child(head).child(
                h_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .child(div().flex_1().min_w(px(0.)).h_full().child(body))
                    .when(view.plan_context && view.open_plan.is_some(), |this| {
                        this.child(context_rail(view, &theme, cx))
                    }),
            ),
        )
        .into_any_element()
}

// ── 左栏：计划列表 ────────────────────────────────────────────────────────

fn plan_pane(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    v_flex()
        .size_full()
        .bg(theme.sidebar)
        .border_r_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .p_2()
                .gap_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_semibold()
                                .text_color(theme.text_muted())
                                .child(format!("学习计划 · {}", view.plans.len())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(format!("{} 任务", total_tasks(view))),
                        ),
                )
                .child(div().child(Input::new(&view.plan_goal_input).small()))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("plan-generate")
                                .small()
                                .label(if view.planning {
                                    "规划中…"
                                } else {
                                    "生成计划"
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.generate_plan(cx))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child("写一句学习目标，Agent 研究主题后给出阶段与任务"),
                        ),
                ),
        )
        .child(
            v_flex()
                .id("plan-list")
                .flex_1()
                .overflow_y_scroll()
                .p_2()
                .gap_1()
                .when(view.plans.is_empty(), |this| {
                    this.child(
                        div()
                            .p_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("还没有计划。上面输入一个主题，Agent 会研究该领域并生成阶段与任务草案。"),
                    )
                })
                .children(view.plans.iter().enumerate().map(|(ix, row)| {
                    plan_row(view, ix, row, theme, cx)
                })),
        )
        .into_any_element()
}

fn plan_row(
    view: &WorkspaceView,
    ix: usize,
    row: &super::super::PlanRow,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let selected = view.open_plan == Some(ix);
    let (label, color) = plan_status_badge(row.plan.status, cx);
    let progress = row.progress;
    let topic = row.plan.goal.topic.clone();
    let done = progress.is_complete();

    v_flex()
        .id(("plan-row", ix))
        .w_full()
        .px_2()
        .py_2()
        .gap_1()
        .rounded(px(5.))
        .cursor_pointer()
        .when(selected, |this| this.bg(theme.selection_fill()))
        .when(!selected, |this| {
            this.hover(|style| style.bg(theme.surface_hover()))
        })
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_sm()
                        .child(row.plan.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(color)
                        .text_color(theme.background)
                        .child(label),
                ),
        )
        .when(!topic.is_empty() && topic != row.plan.title, |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(topic),
            )
        })
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .h(px(3.))
                        .flex_1()
                        .rounded(px(3.))
                        .bg(theme.muted)
                        .child(
                            div()
                                .h_full()
                                .rounded(px(3.))
                                .bg(if done { theme.green } else { theme.accent })
                                .w(relative(progress.percent() as f32 / 100.)),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child(format!(
                            "{} / {} · {}%",
                            progress.done,
                            progress.total,
                            progress.percent()
                        )),
                ),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_plan(ix, window, cx);
        }))
        .into_any_element()
}

// ── 页头 ──────────────────────────────────────────────────────────────────

fn list_head(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    _cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    use ueberneon_domain::PlanStatus as P;
    let active = view
        .plans
        .iter()
        .filter(|r| matches!(r.plan.status, P::Active | P::Ready | P::Planning))
        .count();
    let drafts = view
        .plans
        .iter()
        .filter(|r| r.plan.status == P::Draft)
        .count();
    let done_plans = view
        .plans
        .iter()
        .filter(|r| r.plan.status == P::Completed)
        .count();
    let done_tasks: usize = view.plans.iter().map(|r| r.progress.done).sum();

    v_flex()
        .flex_none()
        .px_6()
        .pt_5()
        .pb_3()
        .gap_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().text_2xl().font_semibold().child("学习计划"))
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("目标拆成阶段与任务；任务是唯一驱动进度的东西。"),
        )
        .child(
            h_flex()
                .pt_1()
                .gap_4()
                .text_xs()
                .child(stat_chip("进行中", active, theme.green))
                .child(stat_chip("草稿", drafts, theme.muted_foreground))
                .child(stat_chip("已完成", done_plans, theme.blue))
                .child(stat_chip("已完成任务", done_tasks, theme.blue))
                .child(
                    div()
                        .ml_auto()
                        .text_color(theme.text_muted())
                        .child("计划不会自动启动：启动之后才计入学习进度"),
                ),
        )
        .into_any_element()
}

fn plan_head(
    view: &WorkspaceView,
    index: usize,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(row) = view.plans.get(index) else {
        return div()
            .px_4()
            .py_2()
            .text_xs()
            .child("计划不存在")
            .into_any_element();
    };
    let plan = &row.plan;
    let (label, color) = plan_status_badge(plan.status, cx);
    let status = plan.status;
    let progress = row.progress;

    h_flex()
        .flex_none()
        .px_4()
        .py_2()
        .gap_2()
        .border_b_1()
        .border_color(theme.border)
        .child(div().text_base().font_semibold().child(plan.title.clone()))
        .child(
            div()
                .text_xs()
                .px_1p5()
                .rounded(px(4.))
                .bg(color)
                .text_color(theme.background)
                .child(label),
        )
        .child(status_actions(view, status, cx))
        .child(
            div()
                .ml_auto()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "{} / {} 任务 · {}%",
                    progress.done,
                    progress.total,
                    progress.percent()
                )),
        )
        .child(
            Button::new("plan-context-toggle")
                .small()
                .label(if view.plan_context {
                    "隐藏上下文"
                } else {
                    "上下文"
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.plan_context = !this.plan_context;
                    this.persist_ui(cx);
                    cx.notify();
                })),
        )
        .into_any_element()
}

/// 计划的生老病死：启动 → 暂停 / 继续 → 归档 → 删除（两次点击）。
///
/// 全部挂在页头一行里，因为「这个计划现在是什么状态」和「我能把它怎么样」
/// 是同一个问题。
fn status_actions(
    view: &WorkspaceView,
    status: ueberneon_domain::PlanStatus,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    use ueberneon_domain::PlanStatus as P;

    let mut actions = h_flex().gap_1();

    if matches!(status, P::Draft | P::Planning | P::Ready) {
        actions = actions.child(
            Button::new("plan-activate")
                .small()
                .label("启动")
                .on_click(cx.listener(|this, _, _, cx| this.activate_plan(cx))),
        );
    }
    if status == P::Active {
        actions = actions.child(
            Button::new("plan-pause")
                .small()
                .label("暂停")
                .on_click(cx.listener(|this, _, _, cx| this.set_plan_status(P::Paused, cx))),
        );
    }
    if status == P::Paused {
        actions = actions.child(
            Button::new("plan-resume")
                .small()
                .label("继续")
                .on_click(cx.listener(|this, _, _, cx| this.set_plan_status(P::Active, cx))),
        );
    }
    if status != P::Archived {
        actions = actions.child(
            Button::new("plan-archive")
                .small()
                .label("归档")
                .on_click(cx.listener(|this, _, _, cx| this.set_plan_status(P::Archived, cx))),
        );
    }
    actions = if view.plan_delete_armed {
        actions
            .child(
                Button::new("plan-delete-confirm")
                    .small()
                    .label("确认删除")
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_plan_delete(cx))),
            )
            .child(
                Button::new("plan-delete-cancel")
                    .small()
                    .label("取消")
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_plan_delete(cx))),
            )
    } else {
        actions.child(
            Button::new("plan-delete")
                .small()
                .label("删除")
                .on_click(cx.listener(|this, _, _, cx| this.request_plan_delete(cx))),
        )
    };
    actions.into_any_element()
}

fn empty_center(theme: &gpui_kit::component::Theme) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("从左侧选择一个计划，或先用一句话目标生成一个。"),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted())
                .child("计划是草案，启动后才开始计数；学习过程中的笔记与会话都记在计划上。"),
        )
        .into_any_element()
}

// ── 中间：下一步 + 阶段任务 ────────────────────────────────────────────────

fn mainline(
    view: &WorkspaceView,
    index: usize,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(row) = view.plans.get(index) else {
        return empty_center(theme);
    };
    let plan = &row.plan;

    v_flex()
        .id("plan-main")
        .size_full()
        .overflow_y_scroll()
        .p_4()
        .gap_3()
        .when_some(plan.description.clone(), |this, desc| {
            this.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(desc),
            )
        })
        .child(next_up(view, theme, cx))
        .children(
            view.plan_stages
                .iter()
                .map(|block| stage_block(block, view, theme, cx)),
        )
        .when(view.plan_stages.is_empty(), |this| {
            this.child(
                div()
                    .p_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("这个计划还没有阶段。生成计划时 Agent 会填充阶段与任务。"),
            )
        })
        .when(!plan.goal.outcomes.is_empty(), |this| {
            this.child(outcomes(plan, theme))
        })
        .into_any_element()
}

/// 依赖已满足、还没做完的任务。这是用户唯一需要现在回答的问题。
fn next_up(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let tasks = &view.plan_next;

    v_flex()
        .gap_2()
        .p_3()
        .rounded(px(6.))
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .gap_2()
                .child(div().text_sm().font_semibold().child("下一步"))
                .child(
                    div()
                        .ml_auto()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} 个可执行任务", tasks.len())),
                ),
        )
        .when(tasks.is_empty(), |this| {
            this.child(
                div().text_xs().text_color(theme.muted_foreground).child(
                    "没有可执行任务：要么所有任务都完成了，要么剩下的都卡在未完成的前置上。",
                ),
            )
        })
        .children(tasks.iter().take(3).map(|task| {
            let task_id = task.id.clone();
            h_flex()
                .gap_2()
                .py_1()
                .text_xs()
                .child(div().flex_1().min_w(px(0.)).child(task.title.clone()))
                .child(
                    div()
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(theme.muted)
                        .child(task.task_type.label()),
                )
                .when_some(task.estimated_minutes, |this, minutes| {
                    this.child(
                        div()
                            .text_color(theme.text_muted())
                            .child(format!("{minutes} 分钟")),
                    )
                })
                .child(
                    Button::new(format!("plan-next-start-{task_id}"))
                        .xsmall()
                        .label("开始")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.start_session_on(Some(task_id.clone()), cx);
                        })),
                )
        }))
        .into_any_element()
}

fn stage_block(
    block: &super::super::StageBlock,
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let stage = &block.stage;
    let progress = block.progress;

    v_flex()
        .gap_2()
        .p_3()
        .rounded(px(6.))
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .gap_2()
                .child(div().text_sm().font_semibold().child(format!(
                    "{}. {}",
                    stage.order + 1,
                    stage.title
                )))
                .child(
                    div()
                        .text_xs()
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(theme.muted)
                        .child(stage_status_label(stage.status)),
                )
                .child(
                    div()
                        .ml_auto()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} / {}", progress.done, progress.total)),
                ),
        )
        .when(!stage.objective.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(stage.objective.clone()),
            )
        })
        .children(
            block
                .tasks
                .iter()
                .map(|task| task_row(task, view, theme, cx)),
        )
        .into_any_element()
}

fn task_row(
    task: &ueberneon_domain::LearningTask,
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let done = task.status.is_done();
    let task_id = task.id.clone();
    let focus = view
        .active_session
        .as_ref()
        .is_some_and(|s| s.task_id.as_deref() == Some(task.id.as_str()));

    h_flex()
        .gap_2()
        .py_1()
        .text_xs()
        .child(
            Button::new(format!("plan-task-toggle-{}", task.id))
                .xsmall()
                .label(if done { "✓" } else { "○" })
                .when(done, |this| this.primary())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_task(&task_id, !done, cx);
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .when(done, |this| this.text_color(theme.text_muted()))
                .child(task.title.clone()),
        )
        .when(focus, |this| {
            this.child(
                div()
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(theme.green)
                    .text_color(theme.background)
                    .child("进行中"),
            )
        })
        .child(
            div()
                .px_1p5()
                .rounded(px(4.))
                .bg(theme.muted)
                .child(task.task_type.label()),
        )
        .when_some(task.estimated_minutes, |this, minutes| {
            this.child(
                div()
                    .text_color(theme.text_muted())
                    .child(format!("{minutes} 分钟")),
            )
        })
        .when(!task.depends_on.is_empty(), |this| {
            this.child(
                div()
                    .text_color(theme.text_muted())
                    .child(format!("前置 {} 项", task.depends_on.len())),
            )
        })
        .when(!done && !focus, |this| {
            let task_id = task.id.clone();
            this.child(
                Button::new(format!("plan-task-start-{}", task.id))
                    .xsmall()
                    .label("开始")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.start_session_on(Some(task_id.clone()), cx);
                    })),
            )
        })
        .when(focus, |this| {
            this.child(
                Button::new(format!("plan-task-end-{}", task.id))
                    .xsmall()
                    .label("结束")
                    .on_click(cx.listener(|this, _, _, cx| this.end_active_session(cx))),
            )
        })
        .into_any_element()
}

/// 目标的学习成果：计划为什么存在，放在任务之后作为参照。
fn outcomes(
    plan: &ueberneon_domain::LearningPlan,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    v_flex()
        .gap_1()
        .p_3()
        .rounded(px(6.))
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(theme.text_muted())
                .child("学习成果"),
        )
        .children(plan.goal.outcomes.iter().map(|o| {
            h_flex()
                .gap_2()
                .text_xs()
                .child(div().text_color(theme.text_muted()).child("·"))
                .child(div().flex_1().min_w(px(0.)).child(o.description.clone()))
                .when_some(o.target_ability, |this, ability| {
                    this.child(
                        div()
                            .px_1p5()
                            .rounded(px(4.))
                            .bg(theme.muted)
                            .child(ability_label(ability)),
                    )
                })
        }))
        .into_any_element()
}

// ── 右栏：上下文 ──────────────────────────────────────────────────────────

fn context_rail(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    v_flex()
        .w(px(300.))
        .h_full()
        .flex_none()
        .bg(theme.sidebar)
        .border_l_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .h(px(34.))
                .flex_none()
                .px_2()
                .gap_1()
                .border_b_1()
                .border_color(theme.border)
                .children(PlanSub::ALL.map(|sub| context_tab(view, sub, theme, cx))),
        )
        .child(
            v_flex()
                .id("plan-context")
                .flex_1()
                .overflow_y_scroll()
                .pb_3()
                .child(match view.plan_sub {
                    PlanSub::Knowledge => knowledge_panel(view, theme, cx),
                    PlanSub::Materials => materials_panel(view, theme, cx),
                    PlanSub::Notes => notes_panel(view, theme, cx),
                    PlanSub::Sessions => sessions_panel(view, theme, cx),
                }),
        )
        .into_any_element()
}

fn context_tab(
    view: &WorkspaceView,
    sub: PlanSub,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let active = view.plan_sub == sub;
    let count = match sub {
        PlanSub::Knowledge => view.plan_knowledge.len(),
        PlanSub::Materials => view.plan_resources.len(),
        PlanSub::Notes => view.working_notes.len(),
        PlanSub::Sessions => view.sessions.len(),
    };
    div()
        .id(sub.id())
        .px_2()
        .py_1()
        .rounded(px(4.))
        .text_xs()
        .cursor_pointer()
        .when(active, |this| {
            this.bg(theme.selection_fill()).font_semibold()
        })
        .when(!active, |this| {
            this.hover(|style| style.bg(theme.surface_hover()))
        })
        .child(if count == 0 {
            sub.label().to_string()
        } else {
            format!("{} ({count})", sub.label())
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.plan_sub = sub;
            this.persist_ui(cx);
            cx.notify();
        }))
        .into_any_element()
}

fn rail_section(
    label: &'static str,
    count: usize,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    h_flex()
        .px_3()
        .pt_3()
        .pb_1()
        .gap_2()
        .child(
            div()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child(label),
        )
        .child(
            div()
                .ml_auto()
                .text_xs()
                .text_color(theme.text_muted())
                .child(count.to_string()),
        )
        .into_any_element()
}

fn muted_hint(text: impl Into<SharedString>, theme: &gpui_kit::component::Theme) -> AnyElement {
    div()
        .px_3()
        .py_1()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text.into())
        .into_any_element()
}

/// 知识范围：计划引用全局 Wiki 的概念，不持有副本。
fn knowledge_panel(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    use ueberneon_domain::{PlanKnowledgeRole as R, PlanKnowledgeStatus as S};

    let selected = view
        .selected_row()
        .map(|r| r.concept.title.clone())
        .unwrap_or_else(|| "（未选择）".into());

    let mut panel = v_flex().child(rail_section("知识范围", view.plan_knowledge.len(), theme));

    if view.plan_knowledge.is_empty() {
        panel = panel.child(muted_hint(
            "还没有关联概念。把左栏选中的概念加进来，学习时逐条推进状态。",
            theme,
        ));
    }

    panel
        .children(view.plan_knowledge.iter().map(|row| {
            let (role_label, role_color) = match row.role {
                R::Target => ("目标", theme.blue),
                R::Prerequisite => ("前置", theme.yellow),
                R::Supporting => ("支撑", theme.muted_foreground),
                R::Optional => ("可选", theme.muted_foreground),
            };
            let (status_label, status_color) = match row.status {
                S::NotStarted => ("未开始", theme.muted_foreground),
                S::Learning => ("学习中", theme.blue),
                S::Understood => ("已理解", theme.green),
                S::Verified => ("已验证", theme.green),
            };
            let pk_id = row.id.clone();
            let remove_id = row.id.clone();
            let promote_id = row.id.clone();

            v_flex()
                .px_3()
                .py_1()
                .gap_1()
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_xs()
                                .font_semibold()
                                .child(row.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .px_1p5()
                                .rounded(px(4.))
                                .bg(role_color)
                                .text_color(theme.background)
                                .child(role_label),
                        )
                        .child(
                            div()
                                .text_xs()
                                .px_1p5()
                                .rounded(px(4.))
                                .bg(status_color)
                                .text_color(theme.background)
                                .child(status_label),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new(format!("plan-pknow-advance-{pk_id}"))
                                .xsmall()
                                .label(row.status.next().label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.advance_plan_knowledge(pk_id.clone(), cx);
                                })),
                        )
                        .child(
                            Button::new(format!("plan-pknow-remove-{remove_id}"))
                                .xsmall()
                                .label("移除")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_plan_knowledge(remove_id.clone(), cx);
                                })),
                        )
                        .when(row.candidate_id.is_some(), |this| {
                            this.child(
                                Button::new(format!("plan-pknow-promote-{promote_id}"))
                                    .xsmall()
                                    .label("晋升为概念")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.promote_plan_candidate(promote_id.clone(), cx);
                                    })),
                            )
                        }),
                )
        }))
        .child(
            div().px_3().py_2().child(
                Button::new("plan-pknow-add")
                    .xsmall()
                    .label(format!("加入「{selected}」"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.add_selected_concept_to_plan(cx);
                    })),
            ),
        )
        .into_any_element()
}

/// 材料：已引用 / 已导入的资源，以及合法来源检索。
fn materials_panel(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let searching = view.plan_material_searching;

    let mut panel = v_flex().child(rail_section("学习材料", view.plan_resources.len(), theme));

    if view.plan_resources.is_empty() {
        panel = panel.child(muted_hint(
            "还没有材料。下面搜索，或让 Agent 生成计划时推荐。",
            theme,
        ));
    }

    panel
        .children(view.plan_resources.iter().map(|r| {
            let (status, color) = match r.acquisition_status.as_str() {
                "imported" => ("已导入", theme.green),
                "discovered" => ("待获取", theme.yellow),
                "requires_authorization" => ("需授权", theme.yellow),
                "unavailable" => ("不可得", theme.muted_foreground),
                _ => ("发现", theme.muted_foreground),
            };
            h_flex()
                .px_3()
                .py_1()
                .gap_1()
                .text_xs()
                .child(div().flex_1().min_w(px(0.)).child(r.title.clone()))
                .child(
                    div()
                        .px_1p5()
                        .rounded(px(4.))
                        .bg(color)
                        .text_color(theme.background)
                        .child(status),
                )
                .into_any_element()
        }))
        .child(
            v_flex()
                .px_3()
                .py_2()
                .gap_1()
                .child(Input::new(&view.plan_material_query).small())
                .child(
                    Button::new("plan-material-search")
                        .xsmall()
                        .label(if searching {
                            "搜索中…"
                        } else {
                            "搜索开放材料"
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.search_plan_materials(cx))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child("来源：OpenStax（开放许可）、Project Gutenberg（公版）"),
                ),
        )
        .children(view.plan_material_results.iter().map(|candidate| {
            let key = format!("{}:{}", candidate.provider, candidate.id);
            let key_dl = key.clone();
            let key_rec = key.clone();
            let license = candidate.license.clone().unwrap_or_default();
            let downloading = view.plan_material_downloading.as_deref() == Some(key.as_str());
            v_flex()
                .mx_3()
                .my_1()
                .p_2()
                .gap_1()
                .rounded(px(6.))
                .bg(theme.muted)
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .child(candidate.title.clone()),
                )
                .child(div().text_xs().text_color(theme.text_muted()).child(
                    if license.is_empty() {
                        candidate.provider.clone()
                    } else {
                        format!("{} · {license}", candidate.provider)
                    },
                ))
                .child(
                    h_flex()
                        .gap_1()
                        .when(candidate.download_url.is_some(), |this| {
                            this.child(
                                Button::new(format!("plan-download-{key_dl}"))
                                    .xsmall()
                                    .label(if downloading {
                                        "下载中…"
                                    } else {
                                        "下载并导入"
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.download_plan_candidate(key_dl.clone(), cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new(format!("plan-recommend-{key_rec}"))
                                .xsmall()
                                .label("加入清单")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.recommend_plan_candidate(key_rec.clone(), cx);
                                })),
                        ),
                )
                .into_any_element()
        }))
        .into_any_element()
}

/// 临时笔记：学习时的疑问与不成熟的理解，不是结构化知识。
fn notes_panel(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let editing = view.editing_note_id.is_some();

    let mut panel = v_flex().child(rail_section("临时笔记", view.working_notes.len(), theme));

    if view.working_notes.is_empty() && !editing {
        panel = panel.child(muted_hint(
            "还没有笔记。学习时的疑问、不成熟的理解随手记在这里。",
            theme,
        ));
    }

    panel
        .children(view.working_notes.iter().map(|note| {
            let note_id = note.id.clone();
            let delete_id = note.id.clone();
            let title = note.title.clone().unwrap_or_else(|| "（无标题）".into());
            v_flex()
                .mx_3()
                .my_1()
                .p_2()
                .gap_1()
                .rounded(px(6.))
                .bg(theme.muted)
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().text_xs().font_semibold().child(title))
                        .child(
                            div()
                                .ml_auto()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(
                                    note.updated_at
                                        .with_timezone(&chrono::Local)
                                        .format("%m-%d %H:%M")
                                        .to_string(),
                                ),
                        ),
                )
                .child(div().text_xs().child(note.content.clone()))
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new(format!("plan-note-edit-{note_id}"))
                                .xsmall()
                                .label("编辑")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_edit_note(note_id.clone(), window, cx);
                                })),
                        )
                        .child(
                            Button::new(format!("plan-note-delete-{delete_id}"))
                                .xsmall()
                                .label("删除")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.delete_working_note(delete_id.clone(), cx);
                                })),
                        ),
                )
                .into_any_element()
        }))
        .child(
            v_flex()
                .px_3()
                .py_2()
                .gap_1()
                .child(Input::new(&view.note_title_input).small())
                .child(Textarea::new(&view.note_content_input).h(px(72.)))
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new("plan-note-save")
                                .xsmall()
                                .label(if editing {
                                    "更新笔记"
                                } else {
                                    "保存笔记"
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_working_note(window, cx);
                                })),
                        )
                        .when(editing, |this| {
                            this.child(
                                Button::new("plan-note-cancel")
                                    .xsmall()
                                    .label("取消")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.cancel_edit_note(window, cx);
                                    })),
                            )
                        }),
                ),
        )
        .into_any_element()
}

/// 学习会话：开始 / 结束一次，历史带任务名。
fn sessions_panel(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let running = view.active_session.is_some();
    let focus = view
        .active_session
        .as_ref()
        .and_then(|s| s.task_id.clone())
        .and_then(|id| task_title(view, &id));

    let mut panel = v_flex().child(rail_section("学习会话", view.sessions.len(), theme));

    panel = panel.child(
        v_flex()
            .px_3()
            .py_1()
            .gap_1()
            .child(if running {
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .px_1p5()
                            .rounded(px(4.))
                            .bg(theme.green)
                            .text_color(theme.background)
                            .child("进行中"),
                    )
                    .when_some(focus.clone(), |this, title| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(title),
                        )
                    })
                    .into_any_element()
            } else {
                muted_hint("没有进行中的会话", theme)
            })
            .child(if running {
                Button::new("plan-session-end")
                    .xsmall()
                    .label("结束会话")
                    .on_click(cx.listener(|this, _, _, cx| this.end_active_session(cx)))
                    .into_any_element()
            } else {
                Button::new("plan-session-start")
                    .xsmall()
                    .label("开始会话")
                    .on_click(cx.listener(|this, _, _, cx| this.start_session(cx)))
                    .into_any_element()
            }),
    );

    if view.sessions.is_empty() {
        panel = panel.child(muted_hint(
            "还没有学习记录。开始一次会话，或从任务行的「开始」进入。",
            theme,
        ));
    }

    panel
        .children(view.sessions.iter().map(|session| {
            let start = session
                .started_at
                .with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string();
            let end = session
                .ended_at
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_else(|| "进行中".into());
            let task = session
                .task_id
                .as_deref()
                .and_then(|id| task_title(view, id))
                .unwrap_or_else(|| "（未绑定任务）".into());
            v_flex()
                .px_3()
                .py_1()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(
                            div()
                                .text_color(theme.text_muted())
                                .child(format!("{start} → {end}")),
                        )
                        .child(div().flex_1().min_w(px(0.)).child(task)),
                )
                .when_some(session.summary.clone(), |this, summary| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(summary),
                    )
                })
                .into_any_element()
        }))
        .into_any_element()
}

// ── 小工具 ────────────────────────────────────────────────────────────────

fn total_tasks(view: &WorkspaceView) -> usize {
    view.plans.iter().map(|r| r.progress.total).sum()
}

/// 任务标题。会话只存 id，渲染时才解析——任务改名后历史跟着变。
fn task_title(view: &WorkspaceView, task_id: &str) -> Option<String> {
    view.plan_stages
        .iter()
        .flat_map(|block| block.tasks.iter())
        .chain(view.plan_next.iter())
        .find(|t| t.id == task_id)
        .map(|t| t.title.clone())
}
