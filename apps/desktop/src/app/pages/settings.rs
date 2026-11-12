//! 设置页。
//!
//! 只放现在真的能改的东西：主题、布局、默认阅读模式、工作区位置、模型配置。
//! 模型这一块只负责画界面与取文本：校验、合并、写盘都在 [`crate::app::model`]，
//! 所以「留空表示不修改」这类规则只有一份实现，不会随视图漂移。

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, Theme, button::Button,
    h_flex, input::Input, input::InputContentType, input::InputState, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::shell::WorkspacePage;
use super::super::{PageMode, WorkspaceView};
use crate::app::model;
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
        model_panel(view, cx),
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

/// 模型配置：来源行 + 三个输入框 + 三个动作。
///
/// 三个输入框的初值与刷新由 `WorkspaceView::apply_model_parts` 负责（那需要
/// `&mut Window`），这里只管摆放。
fn model_panel(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let t = theme.clone();
    let busy = view.llm_busy;
    let purpose = view.llm_task;

    let result = match view.llm_result.clone() {
        None => div().into_any_element(),
        Some(Ok(text)) => div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(text)
            .into_any_element(),
        Some(Err(text)) => div()
            .text_xs()
            .text_color(theme.danger)
            .child(text)
            .into_any_element(),
    };

    v_flex()
        .w_full()
        .border_b_1()
        .border_color(theme.border)
        .child(row(
            "来源",
            format!(
                "对话 {} / 后台抽取 {}",
                view.llm_fast.describe(),
                view.llm_advanced.describe()
            ),
            div().into_any_element(),
            &t,
        ))
        .child(purpose_rows(view, cx))
        .child(input_row("用途模型（当前用途）", &view.llm_model, &t))
        .child(provider_row(view, cx))
        .child(input_row("名称", &view.llm_label_input, &t))
        .child(input_row("接口地址", &view.llm_base_url, &t))
        .child(
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_4()
                .items_center()
                .border_b_1()
                .border_color(theme.border)
                .child(div().w(px(120.)).text_sm().child("API Key"))
                .child(
                    div().flex_1().child(
                        // 遮罩在 InputState 上开（`.masked(true)`）；这里的 content_type
                        // 只给无障碍与密码管理器一个语义提示，不改变渲染。
                        Input::new(&view.llm_api_key)
                            .small()
                            .content_type(InputContentType::Password)
                            .mask_toggle(),
                    ),
                ),
        )
        .child(model_list(view, cx))
        .child(
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .items_center()
                .child(
                    Button::new("model-probe")
                        .small()
                        .outline()
                        .label(if busy { "测试中…" } else { "测试连接" })
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| this.probe_model(cx, purpose))),
                )
                .child(
                    Button::new("model-save")
                        .small()
                        .label("保存")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.save_model(window, cx))),
                )
                .child(
                    Button::new("model-clear")
                        .small()
                        .outline()
                        .label("清除配置")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.clear_model(window, cx))),
                )
                .child(div().flex_1())
                .child(result),
        )
        .into_any_element()
}

/// 模型列表：`获取模型` 拉到的 id 做成可点按钮，点一个就填进「用途模型」。
///
/// 不用下拉组件：文本框始终可编辑，所以「优先选列表 / 保留手填 / 随时切换」
/// 是同一个控件天然满足的，不需要显式模式开关。
fn model_list(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let busy = view.llm_busy;

    let mut header = h_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(120.)).text_sm().child("模型列表"))
        .child(
            Button::new("models-fetch")
                .small()
                .outline()
                .label(if busy { "获取中…" } else { "获取模型" })
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.fetch_models(cx))),
        );

    if let Some(error) = &view.llm_models_error {
        header = header.child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.danger)
                .child(format!("{error}（可以手动填写模型名）")),
        );
        return v_flex().w_full().child(header).into_any_element();
    }

    if view.llm_models.is_empty() {
        return v_flex()
            .w_full()
            .child(
                header.child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("还没拉取；也可以在「用途模型」里直接手填"),
                ),
            )
            .into_any_element();
    }

    // 每行 8 个：`/models` 可能有几十个，单行会溢出到窗口外。
    const PER_ROW: usize = 8;
    let mut grid = v_flex().w_full().px_4().pb_3().gap_1();
    if view.llm_models_dropped > 0 {
        grid = grid.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "仅显示前 {} 个，还有 {} 个未显示",
                    view.llm_models.len(),
                    view.llm_models_dropped
                )),
        );
    }
    for chunk in view.llm_models.chunks(PER_ROW) {
        let mut row = h_flex().w_full().gap_1();
        for model in chunk {
            let id = model.clone();
            row = row.child(
                Button::new(SharedString::from(format!("model-pick-{model}")))
                    .small()
                    .outline()
                    .label(model.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_model(id.clone(), window, cx)
                    })),
            );
        }
        grid = grid.child(row);
    }

    v_flex()
        .w_full()
        .child(header)
        .child(grid)
        .into_any_element()
}

/// 两档任务各自的「当前 provider · 模型」，以及「在编辑哪一档」。
///
/// 任务行**只驱动用途模型框**，不碰 provider 的三个输入框：否则「刚粘完 key
/// （框里为空 = 不修改）就点了任务档」会把粘好的 key 静默抹掉。
fn purpose_rows(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let mut block = v_flex().w_full();

    for level in model::TaskLevel::ALL {
        let task = view.llm_draft.task(level);
        let current = match task
            .primary
            .as_deref()
            .and_then(|id| view.llm_draft.model(id))
        {
            Some(model) => format!(
                "{} · {}",
                view.llm_draft.provider_name_of(model),
                model.api_name
            ),
            None => "未配置".to_string(),
        };
        let active = view.llm_task == level;
        block = block.child(
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_4()
                .items_center()
                .border_b_1()
                .border_color(theme.border)
                .child(div().w(px(120.)).text_sm().child(level.label()))
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(current),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "level-{}",
                        if active { "fast" } else { "advanced" }
                    )))
                    .small()
                    .outline()
                    .label(if active {
                        "正在编辑"
                    } else {
                        "改这一档"
                    })
                    .toggled(active)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_task(level, window, cx)),
                    ),
                ),
        );
    }

    block.into_any_element()
}

/// provider 选择：按钮行（当前项高亮）+ 新增 / 删除。/// provider 选择：按钮行（当前项高亮）+ 新增 / 删除。
///
/// 不用下拉组件：provider 是个位数，按钮行同时表达「有哪几个」与「当前在编辑哪个」，
/// 也省掉一套 popup 状态机。
fn provider_row(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let mut row = h_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(120.)).text_sm().child("Provider"));

    if view.llm_draft.providers.is_empty() {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("还没有服务，点「+ 新增」开始"),
        );
    }

    for provider in &view.llm_draft.providers {
        let id = provider.id.clone();
        let selected = view.llm_draft.selected_provider.as_deref() == Some(provider.id.as_str());
        row = row.child(
            Button::new(SharedString::from(format!("provider-{}", provider.id)))
                .small()
                .outline()
                .label(provider.name.clone())
                .toggled(selected)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_provider(id.clone(), window, cx)
                })),
        );
    }

    row.child(
        Button::new("provider-add")
            .small()
            .outline()
            .label("+ 新增")
            .on_click(cx.listener(|this, _, window, cx| this.add_provider(window, cx))),
    )
    .child(
        Button::new("provider-delete")
            .small()
            .outline()
            .label("删除")
            .disabled(view.llm_draft.selected_provider.is_none())
            .on_click(cx.listener(|this, _, window, cx| this.delete_provider(window, cx))),
    )
    .into_any_element()
}

fn input_row(label: &'static str, input: &Entity<InputState>, theme: &Theme) -> AnyElement {
    h_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_4()
        .items_center()
        .border_b_1()
        .border_color(theme.border)
        .child(div().w(px(120.)).text_sm().child(label))
        .child(div().flex_1().child(Input::new(input).small()))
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
