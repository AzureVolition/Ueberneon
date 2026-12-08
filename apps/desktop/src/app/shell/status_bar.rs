//! 底部状态栏。
//!
//! 只回答「现在能不能用、后台在忙什么、我在哪个上下文里」。它不是第二个
//! 仪表盘，不放大数字，也不堆统计卡片。

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::theme::DesignTokens as _;

use super::WorkspaceView;

pub(super) fn status_bar(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();

    let jobs: Vec<&str> = [
        (view.importing, "导入"),
        (view.planning, "规划"),
        (view.chat_busy(), "思考"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, label)| *label)
    .collect();

    // 「当前」说的是**你正在看的那个东西**，不是你库里恰好排第一的东西。
    // 早先这里是 plan → material → concept 一路兜底，而 `current_material`
    // 在启动时被设成 `Some(0)`，于是在对话页也会显示第一份材料的标题
    // （用户看到过一句莫名其妙的「当前：园林设计」）。
    let context = view.status_context();

    h_flex()
        .w_full()
        .h(crate::app::geometry::status_bar_height())
        .flex_none()
        .px_3()
        .gap_3()
        .text_xs()
        // 透明：地平线的辉光要能从状态栏这层透上来（原型用 rgba(5,8,15,.85) 的
        // 近黑覆盖，这里先不给色，等 S5 重排时再定。
        .text_color(theme.muted_foreground)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                // 霓虹只出现在「正在发生的动作」上：有任务时这 6px 才亮，
                // 空闲时是灰的（原型 §6.10 的 Agent 活动点）。旧版这里是常亮绿点，
                // 等于一个不表示任何事的装饰。
                .child(
                    div()
                        .w(px(6.))
                        .h(px(6.))
                        .rounded_full()
                        .bg(if jobs.is_empty() {
                            theme.text_muted()
                        } else {
                            theme.neon()
                        }),
                )
                .child(div().text_color(theme.muted_foreground).child("本地工作区")),
        )
        // 当前页面由导航的高亮表示，状态栏不再重复一遍。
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
                .child(
                    h_flex()
                        .gap_1()
                        .child(mono(view.rows.len()))
                        .child("个概念"),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(mono(view.materials.len()))
                        .child("份材料"),
                )
                .when_some(context, |this, context| {
                    this.child("·").child(format!("当前：{context}"))
                }),
        )
        .into_any_element()
}

/// 状态栏里的数字：等宽，位数不会跟着内容左右跳。
fn mono(value: usize) -> impl IntoElement {
    div()
        .font_family(crate::app::theme::MONO_FONT)
        .child(value.to_string())
}
