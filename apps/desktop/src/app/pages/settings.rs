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
use super::super::{ModelEditor, ModelTab, PageMode, WorkspaceView};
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

/// 模型配置区：三个页签（Providers / Models / Task Routing）+ 底部保存。
///
/// 只负责画与取字符串：解析、校验、迁移、写盘都在 [`crate::app::model`]。
fn model_panel(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let t = theme.clone();
    let busy = view.llm_busy;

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

    let body = match view.llm_tab {
        ModelTab::Providers => providers_tab(view, cx),
        ModelTab::Models => models_tab(view, cx),
        ModelTab::Routing => routing_tab(view, cx),
    };

    v_flex()
        .w_full()
        .child(row(
            "来源",
            format!(
                "对话 {} ／ 后台抽取 {}",
                view.llm_fast.describe(),
                view.llm_advanced.describe()
            ),
            div().into_any_element(),
            &t,
        ))
        .child(tab_bar(view, cx))
        .child(body)
        .child(
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .items_center()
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
                        .label("清除全部配置")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.clear_model(window, cx))),
                )
                .child(div().flex_1())
                .child(result),
        )
        .into_any_element()
}

fn tab_bar(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let tabs = [
        (ModelTab::Providers, "Providers"),
        (ModelTab::Models, "Models"),
        (ModelTab::Routing, "Task Routing"),
    ];
    let mut bar = h_flex()
        .w_full()
        .px_4()
        .gap_1()
        .border_b_1()
        .border_color(theme.border);
    for (tab, label) in tabs {
        bar = bar.child(
            Button::new(SharedString::from(format!("model-tab-{label}")))
                .small()
                .outline()
                .label(label)
                .toggled(view.llm_tab == tab)
                .on_click(cx.listener(move |this, _, _, cx| this.set_model_tab(tab, cx))),
        );
    }
    bar.into_any_element()
}

/// 状态徽标：有 key 且启用 = Connected，否则说清缺什么。
fn provider_status(provider: &model::Provider, theme: &Theme) -> AnyElement {
    let (text, color) = if !provider.enabled {
        ("Disabled", theme.muted_foreground)
    } else if provider.configured() {
        ("Connected", theme.green)
    } else {
        ("No API Key", theme.warning)
    };
    div()
        .text_xs()
        .text_color(color)
        .child(format!("[{text}]"))
        .into_any_element()
}

fn providers_tab(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let mut block = v_flex().w_full().px_4().py_3().gap_2().child(
        h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("一个 Provider 可以关联多个模型。"),
            )
            .child(
                Button::new("provider-add")
                    .small()
                    .label("＋ 新增 Provider")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_provider_editor(None, window, cx)
                    })),
            ),
    );

    if view.llm_draft.providers.is_empty() {
        block = block.child(
            div()
                .p_4()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("还没有 Provider，点「＋ 新增 Provider」开始。"),
        );
        return block.into_any_element();
    }

    for provider in &view.llm_draft.providers {
        let id = provider.id.clone();
        let edit_id = provider.id.clone();
        block = block.child(
            h_flex()
                .w_full()
                .px_3()
                .py_2()
                .gap_3()
                .items_center()
                .rounded(px(8.))
                .border_1()
                .border_color(theme.border)
                .child(div().text_sm().font_semibold().child(provider.name.clone()))
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{} · {}",
                            provider.protocol.label(),
                            provider.base_url
                        )),
                )
                .child(provider_status(provider, &theme))
                .child(
                    Button::new(SharedString::from(format!("provider-edit-{id}")))
                        .small()
                        .outline()
                        .label("编辑")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_provider_editor(Some(edit_id.clone()), window, cx)
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("provider-del-{id}")))
                        .small()
                        .outline()
                        .label("删除")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_provider_by_id(id.clone(), window, cx)
                        })),
                ),
        );
    }

    block.into_any_element()
}

fn models_tab(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let busy = view.llm_busy;

    let mut block = v_flex().w_full().px_4().py_3().gap_2().child(
        h_flex()
            .w_full()
            .gap_2()
            .justify_between()
            .items_center()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("模型是独立实体：任务路由从这里挑。标签决定它能被用在哪里。"),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("model-add")
                            .small()
                            .label("＋ 新增 Model")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_model_editor(None, window, cx)
                            })),
                    )
                    .child(
                        Button::new("models-fetch")
                            .small()
                            .outline()
                            .label(if busy {
                                "获取中…"
                            } else {
                                "从服务拉取"
                            })
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.fetch_models(cx))),
                    ),
            ),
    );

    if let Some(error) = &view.llm_models_error {
        block = block.child(
            div()
                .text_xs()
                .text_color(theme.danger)
                .child(format!("拉取失败：{error}（可以直接手填模型 ID）")),
        );
    }
    if !view.llm_models.is_empty() {
        let mut grid = v_flex().w_full().gap_1();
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
        for chunk in view.llm_models.chunks(6) {
            let mut row = h_flex().w_full().gap_1();
            for id in chunk {
                let model_id = id.clone();
                row = row.child(
                    Button::new(SharedString::from(format!("fetched-{id}")))
                        .small()
                        .outline()
                        .label(id.clone())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.add_fetched_model(model_id.clone(), window, cx)
                        })),
                );
            }
            grid = grid.child(row);
        }
        block = block.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("点一个 id 就把它加到当前 Provider 下（能力默认 chat，可再编辑）"),
        );
        block = block.child(grid);
    }

    if view.llm_draft.models.is_empty() {
        block = block.child(
            div()
                .p_4()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("还没有模型。"),
        );
        return block.into_any_element();
    }

    for m in &view.llm_draft.models {
        let id = m.id.clone();
        let edit_id = m.id.clone();
        let mut tags = h_flex().gap_1();
        for cap in &m.capabilities {
            tags = tags.child(
                div()
                    .px_1()
                    .rounded(px(4.))
                    .bg(theme.surface_secondary())
                    .text_xs()
                    .text_color(theme.blue)
                    .child(cap.label()),
            );
        }
        block =
            block.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_0p5()
                            .child(div().text_sm().child(m.label().to_string()))
                            .child(div().text_xs().text_color(theme.muted_foreground).child(
                                format!("{} / {}", view.llm_draft.provider_name_of(m), m.api_name),
                            )),
                    )
                    .child(tags)
                    .child(
                        Button::new(SharedString::from(format!("model-edit-{id}")))
                            .small()
                            .outline()
                            .label("编辑")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_model_editor(Some(edit_id.clone()), window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("model-del-{id}")))
                            .small()
                            .outline()
                            .label("删除")
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.delete_model(id.clone(), cx)
                                }),
                            ),
                    ),
            );
    }

    block.into_any_element()
}

fn model_label(view: &WorkspaceView, id: Option<&String>) -> String {
    id.and_then(|id| view.llm_draft.model(id))
        .map(|m| format!("{} / {}", view.llm_draft.provider_name_of(m), m.api_name))
        .unwrap_or_else(|| "未选择".to_string())
}

fn routing_tab(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let busy = view.llm_busy;
    let mut block = v_flex().w_full().px_4().py_3().gap_3();

    for level in model::TaskLevel::ALL {
        let task = view.llm_draft.task(level);
        let mut card =
            v_flex()
                .w_full()
                .p_3()
                .gap_2()
                .rounded(px(10.))
                .border_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            v_flex()
                                .child(div().text_sm().font_semibold().child(level.level_name()))
                                .child(div().text_xs().text_color(theme.muted_foreground).child(
                                    match level {
                                        model::TaskLevel::Fast => "对话（ask）：要快、便宜",
                                        model::TaskLevel::Advanced => {
                                            "扫描 / 深挖 / 学习计划：要稳、上下文长"
                                        }
                                    },
                                )),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "task-verify-{}",
                                        level.label()
                                    )))
                                    .small()
                                    .outline()
                                    .label("测试连接")
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.verify_task(level, cx)
                                    }))
                                    .into_any_element(),
                                )
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "task-toggle-{}",
                                        level.label()
                                    )))
                                    .small()
                                    .outline()
                                    .label(if task.enabled {
                                        "已启用"
                                    } else {
                                        "已停用"
                                    })
                                    .toggled(task.enabled)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_task_enabled(level, !task.enabled, cx)
                                    })),
                                ),
                        ),
                );

        // 主模型：只列带 chat 的模型
        card = card.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!(
                    "主模型 · 当前 {}",
                    model_label(view, task.primary.as_ref())
                )),
        );
        let chat_models: Vec<(String, String)> = view
            .llm_draft
            .models_with(model::Capability::Chat)
            .into_iter()
            .map(|m| {
                (
                    m.id.clone(),
                    format!("{} / {}", view.llm_draft.provider_name_of(m), m.api_name),
                )
            })
            .collect();
        if chat_models.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(theme.warning)
                    .child("先在 Models 里加一个带 chat 能力的模型"),
            );
        } else {
            let mut row = h_flex().gap_1();
            for (id, label) in chat_models {
                let picked = task.primary.as_deref() == Some(id.as_str());
                let model_id = id.clone();
                row = row.child(
                    Button::new(SharedString::from(format!("task-{}-{id}", level.label())))
                        .small()
                        .outline()
                        .label(label)
                        .toggled(picked)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_task_primary(level, model_id.clone(), cx)
                        })),
                );
            }
            card = card.child(row);
        }

        // 翻译模型：只列带 translation 的模型
        card = card.child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "翻译模型 · 当前 {}",
                            model_label(view, task.translation.as_ref())
                        )),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "translate-toggle-{}",
                        level.label()
                    )))
                    .xsmall()
                    .outline()
                    .label(if task.translation_enabled {
                        "翻译已开"
                    } else {
                        "翻译已关"
                    })
                    .toggled(task.translation_enabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_task_translation_enabled(level, !task.translation_enabled, cx)
                    })),
                ),
        );
        let translation_models: Vec<(String, String)> = view
            .llm_draft
            .models_with(model::Capability::Translation)
            .into_iter()
            .map(|m| {
                (
                    m.id.clone(),
                    format!("{} / {}", view.llm_draft.provider_name_of(m), m.api_name),
                )
            })
            .collect();
        if translation_models.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("没有带 translation 能力的模型（编辑模型勾上 translation 即可）"),
            );
        } else {
            let mut row = h_flex().gap_1();
            for (id, label) in translation_models {
                let picked = task.translation.as_deref() == Some(id.as_str());
                let model_id = id.clone();
                row = row.child(
                    Button::new(SharedString::from(format!(
                        "task-tr-{}-{id}",
                        level.label()
                    )))
                    .small()
                    .outline()
                    .label(label)
                    .toggled(picked)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_task_translation(level, model_id.clone(), cx)
                    })),
                );
            }
            card = card.child(row);
        }

        block = block.child(card);
    }

    block
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("主模型与翻译模型相互独立；改完记得点底部「保存」写盘。"),
        )
        .into_any_element()
}

/// 覆盖层：新增/编辑 Provider 与 Model。
///
/// 视觉上是 modal（遮罩 + 居中卡片），实现上挂在 `render_shell` 的 relative 容器里——
/// 用 OS 级 dialog 需要窗口根是 `Root`，而 ui_tests 的窗口没有（见变更文档 §5.3）。
pub(in crate::app) fn editor_overlay(
    view: &WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(editor) = view.llm_editor else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();
    let t = theme.clone();

    let title = match (editor, &view.llm_edit_id) {
        (ModelEditor::Provider, None) => "新增 Provider",
        (ModelEditor::Provider, Some(_)) => "编辑 Provider",
        (ModelEditor::Model, None) => "新增 Model",
        (ModelEditor::Model, Some(_)) => "编辑 Model",
    };

    let fields = match editor {
        ModelEditor::Provider => v_flex()
            .w_full()
            .gap_2()
            .child(input_row("名称", &view.llm_label_input, &t))
            .child(input_row("接口地址", &view.llm_base_url, &t))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(div().w(px(96.)).text_xs().child("API Key"))
                    .child(
                        div().flex_1().child(
                            Input::new(&view.llm_api_key)
                                .small()
                                .content_type(InputContentType::Password)
                                .mask_toggle(),
                        ),
                    ),
            )
            .into_any_element(),
        ModelEditor::Model => {
            let mut body = v_flex().w_full().gap_2();
            body = body.child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .items_center()
                    .child(div().w(px(96.)).text_xs().child("Provider"))
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(
                                view.llm_draft
                                    .selected()
                                    .map(|p| p.name.clone())
                                    .unwrap_or_else(|| "先在 Providers 里选一个".to_string()),
                            ),
                    ),
            );
            body = body
                .child(input_row("模型 ID", &view.llm_model_api, &t))
                .child(input_row("显示名", &view.llm_model_display, &t));
            let mut caps = h_flex().gap_1();
            for cap in model::Capability::ALL {
                let picked = view.llm_model_caps.contains(&cap);
                caps = caps.child(
                    Button::new(SharedString::from(format!("cap-{}", cap.label())))
                        .small()
                        .outline()
                        .label(cap.label())
                        .toggled(picked)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.toggle_capability(cap, cx)),
                        ),
                );
            }
            body.child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(div().w(px(96.)).text_xs().child("能力"))
                    .child(caps),
            )
            .into_any_element()
        }
    };

    div()
        .id("model-editor-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .justify_center()
        .items_center()
        .bg(gpui::rgba(0x00000066))
        .occlude()
        .on_click(cx.listener(|this, _, _, cx| this.close_model_editor(cx)))
        .child(
            div()
                .id("model-editor-card")
                .w(px(520.))
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .rounded(px(12.))
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                // 卡片自己吃掉点击，避免点输入框就把遮罩关掉。
                .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .child(div().text_base().font_semibold().child(title.to_string()))
                .child(fields)
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .justify_end()
                        .child(
                            Button::new("editor-cancel")
                                .small()
                                .outline()
                                .label("取消")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.close_model_editor(cx)),
                                ),
                        )
                        .child(Button::new("editor-commit").small().label("确定").on_click(
                            cx.listener(|this, _, window, cx| this.commit_editor(window, cx)),
                        )),
                ),
        )
        .into_any_element()
}

fn input_row(label: &'static str, input: &Entity<InputState>, theme: &Theme) -> AnyElement {
    h_flex()
        .w_full()
        .gap_3()
        .items_center()
        .border_b_1()
        .border_color(theme.border)
        .pb_1()
        .child(div().w(px(96.)).text_xs().child(label))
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
