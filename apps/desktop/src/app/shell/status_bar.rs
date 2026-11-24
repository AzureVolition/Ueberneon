//! 底部状态栏。
//!
//! 只回答「现在能不能用、后台在忙什么、我在哪个上下文里」。它不是第二个
//! 仪表盘，不放大数字，也不堆统计卡片。

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::WorkspaceView;

pub(super) fn status_bar(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();

    let jobs: Vec<&str> = [
        (view.importing, "导入"),
        (view.scanning, "分析"),
        (view.planning, "规划"),
        (view.chat_busy(), "思考"),
        (view.deepening, "整理"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, label)| *label)
    .collect();

    let context = view
        .open_plan
        .and_then(|ix| view.plans.get(ix))
        .map(|p| p.plan.title.clone())
        .or_else(|| {
            view.current_material
                .and_then(|ix| view.materials.get(ix))
                .map(|m| m.material.title.clone())
        })
        .or_else(|| view.selected_row().map(|r| r.concept.title.clone()));

    h_flex()
        .w_full()
        .h(px(28.))
        .flex_none()
        .px_3()
        .gap_3()
        .text_xs()
        .bg(theme.sidebar)
        .border_t_1()
        .border_color(theme.border)
        .text_color(theme.muted_foreground)
        .child(
            h_flex()
                .gap_1()
                .text_color(theme.success)
                .child("●")
                .child(div().text_color(theme.muted_foreground).child("本地工作区")),
        )
        .child("·")
        .child(div().child(view.page.label()))
        .child("·")
        .child(if jobs.is_empty() {
            "无后台任务".to_string()
        } else {
            format!("{} 进行中", jobs.join("、"))
        })
        .when(!view.failures.is_empty(), |this| {
            this.child("·")
                .text_color(theme.danger)
                .child(format!("⚠ {} 个后台任务失败", view.failures.len()))
        })
        .when(!view.status.is_empty(), |this| {
            this.child("·").child(view.status.clone())
        })
        .child(
            h_flex()
                .ml_auto()
                .gap_3()
                .child(format!("{} 个概念", view.rows.len()))
                .child(format!("{} 份材料", view.materials.len()))
                .when_some(context, |this, context| {
                    this.child("·").child(format!("当前：{context}"))
                }),
        )
        .into_any_element()
}
