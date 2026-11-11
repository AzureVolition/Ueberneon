//! 设置页。
//!
//! 只放现在真的能改的东西：主题、布局、默认阅读模式、工作区位置。模型与索引
//! 配置还没有可写的接口，就把当前状态如实显示出来，不做假开关。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, Theme, button::Button, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::shell::WorkspacePage;
use super::super::{PageMode, WorkspaceView};
use crate::app::theme::{self, DesignTokens as _};

pub(in crate::app) fn render(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let t = theme.clone();
    let dark = theme.is_dark();

    let appearance = vec![
        row(
            "主题",
            if dark { "深色" } else { "浅色" },
            h_flex()
                .gap_1()
                .child(
                    Button::new("theme-light")
                        .small()
                        .label("浅色")
                        .when(!dark, |b| b.outline())
                        .on_click(cx.listener(|this, _, _, cx| {
                            theme::apply(cx, false);
                            this.status = "已切换到浅色主题".into();
                            this.persist_ui(cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("theme-dark")
                        .small()
                        .label("深色")
                        .when(dark, |b| b.outline())
                        .on_click(cx.listener(|this, _, _, cx| {
                            theme::apply(cx, true);
                            this.status = "已切换到深色主题".into();
                            this.persist_ui(cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
            &t,
        ),
        row(
            "左侧导航",
            if view.nav_visible { "显示" } else { "隐藏" },
            toggle(
                "toggle-nav-settings",
                view.nav_visible,
                "显示导航",
                "隐藏导航",
                cx,
                |this, cx| this.set_nav_visible(!this.nav_visible, cx),
            ),
            &t,
        ),
        row(
            "Agent 面板",
            if view.agent_visible {
                "显示"
            } else {
                "隐藏"
            },
            toggle(
                "toggle-agent-settings",
                view.agent_visible,
                "显示面板",
                "隐藏面板",
                cx,
                |this, cx| this.set_agent_visible(!this.agent_visible, cx),
            ),
            &t,
        ),
        row(
            "专注模式",
            if view.focus_mode {
                "已开启：只保留主工作区"
            } else {
                "已关闭"
            },
            toggle(
                "toggle-focus-settings",
                view.focus_mode,
                "开启",
                "关闭",
                cx,
                |this, cx| {
                    this.focus_mode = !this.focus_mode;
                    cx.notify();
                },
            ),
            &t,
        ),
        row(
            "默认布局",
            "左导航 232px · Agent 340px · 两栏都显示",
            Button::new("reset-layout")
                .small()
                .outline()
                .label("恢复")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_nav_visible(true, cx);
                    this.set_agent_visible(true, cx);
                    this.focus_mode = false;
                    this.nav_width = 232.0;
                    this.agent_width = 340.0;
                    this.shell_state.update(cx, |state, _| state.clear());
                    this.status = "布局已恢复默认".into();
                    cx.notify();
                }))
                .into_any_element(),
            &t,
        ),
    ];

    let workspace = vec![
        row(
            "位置",
            view.workspace_root.clone(),
            Button::new("open-workspace")
                .small()
                .outline()
                .label("在文件管理器中打开")
                .on_click(cx.listener(|this, _, _, cx| {
                    open_in_file_manager(&this.workspace_root);
                    this.status = "已请求打开工作区目录".into();
                    cx.notify();
                }))
                .into_any_element(),
            &t,
        ),
        row(
            "内容",
            format!(
                "{} 个概念 · {} 份材料 · {} 个学习计划",
                view.rows.len(),
                view.materials.len(),
                view.plans.len()
            ),
            div().into_any_element(),
            &t,
        ),
        row(
            "当前概念",
            view.selected_row()
                .map(|r| r.concept.title.clone())
                .unwrap_or_else(|| "未选择概念".to_string()),
            Button::new("settings-open-knowledge")
                .small()
                .outline()
                .label("打开知识空间")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.go_to(WorkspacePage::Knowledge, window, cx)
                }))
                .into_any_element(),
            &t,
        ),
    ];

    let ai = vec![
        row(
            "模型",
            view.llm_label
                .clone()
                .unwrap_or_else(|| "未配置（可继续阅读与手动整理）".to_string()),
            div().into_any_element(),
            &t,
        ),
        row(
            "提案",
            format!(
                "{} 条待审核 · {} 条关系待确认",
                view.proposals
                    .iter()
                    .filter(|p| p.status == ueberneon_domain::ProposalStatus::Pending)
                    .count(),
                view.pending_relations.len()
            ),
            Button::new("settings-open-proposals")
                .small()
                .outline()
                .label("去审核")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.go_to(WorkspacePage::Proposals, window, cx)
                }))
                .into_any_element(),
            &t,
        ),
    ];

    let reading = vec![row(
        "打开 Wiki 的默认模式",
        match view.page_mode {
            PageMode::Read => "阅读渲染后的 Markdown",
            PageMode::Edit => "直接编辑 Markdown 源码",
        },
        h_flex()
            .gap_1()
            .child(
                Button::new("default-read")
                    .small()
                    .label("阅读")
                    .when(view.page_mode == PageMode::Read, |b| b.outline())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_page_mode(PageMode::Read, cx);
                    })),
            )
            .child(
                Button::new("default-edit")
                    .small()
                    .label("编辑")
                    .when(view.page_mode == PageMode::Edit, |b| b.outline())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_page_mode(PageMode::Edit, cx);
                    })),
            )
            .into_any_element(),
        &t,
    )];

    v_flex()
        .id("settings-scroll")
        .size_full()
        .overflow_y_scroll()
        .p_6()
        .gap_5()
        .child(
            v_flex()
                .gap_1()
                .child(div().text_2xl().font_semibold().child("设置"))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("配置这个本地工作区。"),
                ),
        )
        .child(card(
            "外观",
            "主题与布局只影响界面，不写入知识数据。",
            appearance,
            &t,
        ))
        .child(card(
            "工作区",
            "本地优先：概念、关系与学习证据都在本机 SQLite 与 Markdown 文件里。",
            workspace,
            &t,
        ))
        .child(card(
            "AI 与 Agent",
            "Agent 负责研究与提案；正式知识仍必须经过审批。",
            ai,
            &t,
        ))
        .child(card(
            "阅读",
            "Wiki 页面默认以渲染后的 Markdown 打开；切到编辑才会看到源码。",
            reading,
            &t,
        ))
        .into_any_element()
}

fn card(
    title: &'static str,
    hint: &'static str,
    rows: Vec<AnyElement>,
    theme: &Theme,
) -> AnyElement {
    v_flex()
        .w_full()
        .max_w(px(880.))
        .gap_2()
        .child(div().text_base().font_semibold().child(title))
        .child(div().text_xs().text_color(theme.text_muted()).child(hint))
        .child(
            v_flex()
                .w_full()
                .rounded(px(8.))
                .bg(theme.sidebar)
                .border_1()
                .border_color(theme.border)
                .children(rows),
        )
        .into_any_element()
}

fn row(
    label: &'static str,
    value: impl Into<SharedString>,
    action: AnyElement,
    theme: &Theme,
) -> AnyElement {
    h_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_4()
        .justify_between()
        .border_b_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .gap_0p5()
                .min_w(px(120.))
                .child(div().text_sm().child(label))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(value.into()),
                ),
        )
        .child(action)
        .into_any_element()
}

fn toggle(
    id: &'static str,
    on: bool,
    on_label: &'static str,
    off_label: &'static str,
    cx: &mut Context<WorkspaceView>,
    handler: impl Fn(&mut WorkspaceView, &mut Context<WorkspaceView>) + 'static,
) -> AnyElement {
    // 按钮写的是「点了会发生什么」：当前显示 → 隐藏。
    Button::new(id)
        .small()
        .outline()
        .label(if on { off_label } else { on_label })
        .on_click(cx.listener(move |this, _, _, cx| {
            handler(this, cx);
            cx.notify();
        }))
        .into_any_element()
}

fn open_in_file_manager(path: &str) {
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(target_os = "macos"))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(path).spawn();
}
