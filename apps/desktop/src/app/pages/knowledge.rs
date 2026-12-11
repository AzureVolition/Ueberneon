//! 知识空间页面。
//!
//! 左侧是概念浏览器，中间是选中概念的 Wiki 正文，右侧是可折叠的属性检查器
//! （前置知识、前置链、学习证据）。候选知识与关系审核作为同一空间的子页，
//! 它们都属于「知识」，只是置信度不同。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, Theme, button::Button,
    button::ButtonVariants as _, h_flex, input::Input, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::{PageMode, WorkspaceView};
use crate::app::shell::overlay::AnchoredMenu;
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn render(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    // 第一级：项目列表。项目 = 磁盘上一个真实目录（`docs/decisions/0012`）。
    if view.current_project_row().is_none() {
        return project_list(view, &theme, cx);
    }
    let title = view
        .selected_row()
        .map(|r| match &r.page {
            Some(p) => format!("{} · v{}", p.title, p.version),
            None => r.concept.title.clone(),
        })
        .unwrap_or_else(|| "未选择概念".to_string());

    // 「有没有打开的概念」决定正文区是文档还是空态（关掉最后一个页签 → 空态）。
    let has_open = view
        .knowledge_active
        .as_deref()
        .is_some_and(|id| view.rows.iter().any(|row| row.concept.id == id));

    let body: AnyElement = {
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(div().text_sm().font_semibold().child(title))
                    // 只在「修改中」时挂标记；已保存是默认状态，不标。
                    // 定稿不再是单独的动作：点「保存」= 写盘 + 定稿（2026-12-10）。
                    //
                    // 「保存」有两个意思，这里分开：头部的**保存**写盘、行菜单的**定稿**
                    // 改状态。只写盘不会定稿——「已保存」是人确认过那句话
                    // （`docs/decisions/0009`），所以定稿按钮就贴着徽标，不用翻菜单。
                    .when_some(
                        view.selected_row()
                            .map(|r| r.concept.status)
                            .filter(|s| *s == ueberneon_domain::ConceptStatus::Editing),
                        |this, _| {
                            this.child(
                                div()
                                    .text_xs()
                                    .px_1p5()
                                    .rounded(px(4.))
                                    .bg(theme.text_muted())
                                    .text_color(theme.background)
                                    .child("修改中"),
                            )
                        },
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "依据 {}",
                                view.selected_row().map(|r| r.evidence_count).unwrap_or(0)
                            )),
                    )
                    .when(view.page_dirty(cx), |this| {
                        this.child(div().text_xs().text_color(theme.warning).child("未保存"))
                    })
                    .child(h_flex().ml_auto().gap_1().when(
                        view.page_dirty(cx) || view.page_mode == PageMode::Edit,
                        |this| {
                            this.child(
                                Button::new("knowledge-save")
                                    .debug_selector(|| "knowledge-save".to_string())
                                    .small()
                                    .label("保存")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_page(cx);
                                    })),
                            )
                        },
                    )),
            )
            // 摘要：一行，写进正文的 frontmatter（md 是权威，搜索用的是它的派生列）。
            .child(
                h_flex()
                    .px_4()
                    .py_1()
                    .gap_2()
                    .items_center()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(div().text_xs().text_color(theme.text_muted()).child("摘要"))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .debug_selector(|| "concept-description".to_string())
                            .child(Input::new(&view.concept_description).small()),
                    ),
            )
            .child(view.page_body_view(cx))
            .when(!view.selected_evidence.is_empty(), |this| {
                this.child(evidence_section(view, cx, &theme))
            })
            .into_any_element()
    };

    h_flex()
        .size_full()
        .child(
            div()
                .w(px(264.))
                .h_full()
                .flex_none()
                .child(view.knowledge_pane(cx)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(knowledge_tab_strip(view, cx))
                .when(!has_open, |this| {
                    this.child(knowledge_empty_state(view, &theme))
                })
                .when(has_open, |this| {
                    this.child(address_row(view, &theme, cx))
                        .child(div().flex_1().min_h(px(0.)).child(body))
                }),
        )
        .into_any_element()
}

/// 文档头那一行：下划线页签（阅读 / 编辑）+ 真实地址 + 「改」。
///
/// 地址是**磁盘上的真实路径**（项目根 + 相对路径），改地址就是移动文件。
/// 这一行取代了原来的面包屑 + 「详情」按钮（`docs/changes/2026-12-09-knowledge-path-tabs.md`）。
fn address_row(view: &WorkspaceView, theme: &Theme, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let mode = view.page_mode;
    let address = view
        .selected_row()
        .and_then(|row| row.page.as_ref())
        .map(|page| {
            let root = view
                .current_project_row()
                .map(|project| shorten_home(&project.root_path))
                .unwrap_or_default();
            format!("{root}/{}", page.path)
        })
        .unwrap_or_default();
    let concept_id = view.selected_row().map(|row| row.concept.id.clone());

    h_flex()
        .debug_selector(|| "knowledge-address-row".to_string())
        .w_full()
        .h(px(34.))
        .flex_none()
        .px_3()
        .gap_3()
        .border_b_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .gap_3()
                .child(
                    div()
                        .id("knowledge-read")
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .text_sm()
                        .cursor_pointer()
                        .text_color(if mode == PageMode::Read {
                            theme.foreground
                        } else {
                            theme.text_muted()
                        })
                        .border_b_2()
                        .border_color(if mode == PageMode::Read {
                            theme.neon()
                        } else {
                            theme.border
                        })
                        .child("阅读")
                        .on_click(
                            cx.listener(|this, _, _, cx| this.set_page_mode(PageMode::Read, cx)),
                        ),
                )
                .child(
                    div()
                        .id("knowledge-edit")
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .text_sm()
                        .cursor_pointer()
                        .text_color(if mode == PageMode::Edit {
                            theme.foreground
                        } else {
                            theme.text_muted()
                        })
                        .border_b_2()
                        .border_color(if mode == PageMode::Edit {
                            theme.neon()
                        } else {
                            theme.border
                        })
                        .child("编辑")
                        .on_click(
                            cx.listener(|this, _, _, cx| this.set_page_mode(PageMode::Edit, cx)),
                        ),
                ),
        )
        .child(
            h_flex()
                .ml_auto()
                .min_w(px(0.))
                .gap_2()
                .child(
                    div()
                        .debug_selector(|| "knowledge-address".to_string())
                        .min_w(px(0.))
                        .truncate()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child(address),
                )
                .child(
                    Button::new("knowledge-move")
                        .small()
                        .label("改")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let Some(id) = concept_id.clone() else {
                                return;
                            };
                            let current = this
                                .selected_row()
                                .and_then(|row| row.page.as_ref())
                                .and_then(|page| {
                                    std::path::Path::new(&page.path)
                                        .parent()
                                        .map(|dir| dir.to_string_lossy().to_string())
                                })
                                .unwrap_or_default();
                            this.concept_path
                                .update(cx, |state, cx| state.set_value(&current, window, cx));
                            this.knowledge_dialog =
                                Some(crate::app::KnowledgeDialog::MoveConcept { concept_id: id });
                            cx.notify();
                        })),
                ),
        )
        .into_any_element()
}

fn evidence_section(
    view: &WorkspaceView,
    cx: &mut Context<WorkspaceView>,
    theme: &Theme,
) -> AnyElement {
    v_flex()
        .flex_none()
        .border_t_1()
        .border_color(theme.border)
        .p_3()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("依据 · {}", view.selected_evidence.len())),
        )
        .children(view.selected_evidence.iter().enumerate().map(|(ix, ev)| {
            let label = match ev.page {
                Some(page) => format!("{} · p.{page}", ev.material_title),
                None => ev.material_title.clone(),
            };
            let snippet = ev
                .content
                .clone()
                .unwrap_or_else(|| "页级依据（原文未解析）".to_string());
            let material_id = ev.material_id.clone();
            let page = ev.page;
            h_flex()
                .id(("concept-evidence", ix))
                .w_full()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|style| style.bg(theme.surface_hover()))
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.accent)
                        .child(format!("[{}]", ix + 1)),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(160.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_xs()
                        .child(snippet),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    match page {
                        // 有页码就落到那一页
                        Some(page) => this.open_material_at(&material_id, page, cx),
                        // 没页码（非 PDF / 原文未解析）就只打开材料，不假装是第 1 页
                        None => {
                            if let Some(ix) = this
                                .materials
                                .iter()
                                .position(|m| m.material.id == material_id)
                            {
                                this.open_material(ix, window, cx);
                            }
                        }
                    }
                }))
        }))
        .into_any_element()
}

/// 行级菜单的**顶层浮层**。
///
/// 挂在 `render_shell` 的 relative 根容器上（与设置页的 modal 同一套做法），而不是
/// 挂在列表行里：行在 `overflow_y_scroll` 容器内，绝对定位会被裁剪、也会被后面的行盖住。
///
/// 另外铺一层全窗透明捕获层：点菜单外任意处即关闭——菜单开着时也应该能"点外面就消失"。
pub(in crate::app) fn row_menu_overlay(
    view: &WorkspaceView,
    window: &gpui::Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(id) = view.row_menu.clone() else {
        return div().into_any_element();
    };
    let Some(ix) = view.rows.iter().position(|r| r.concept.id == id) else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();
    let evidence = view.rows[ix].evidence_count;
    let title = view.rows[ix].concept.title.clone();

    AnchoredMenu::new(
        "row-menu",
        "row-menu-dismiss",
        view.row_menu_at,
        // 宽 200、高约 96：只用于靠边翻转。
        px(200.),
        px(96.),
    )
    .build(
        window,
        cx,
        cx.listener(|this, _, _, cx| {
            this.row_menu = None;
            cx.notify();
        }),
        || {
            v_flex()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{title} · 依据 {evidence}")),
                )
                // 一个动作：保存 = 写盘 + 定稿（用户 2026-12-10）。
                // 行菜单里也是同一个动作，作用在**被点的那一行**上。
                .child(
                    Button::new("save-concept-menu")
                        .debug_selector(|| "save-concept-menu".to_string())
                        .small()
                        .label("保存（写盘并定稿）")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.row_menu = None;
                            this.save_page(cx);
                        })),
                )
                .into_any_element()
        },
    )
}

/// 左栏「＋」的菜单：新建概念 / 新建分组，两者都落在**当前选中的分组**下面。
///
/// 以前这两个入口是两个按钮（一个在顶上、一个吊在列表最底下），
/// 用户 2026-12-10 要求合成一个 ＋，落点跟着左栏选中的分组走。
pub(in crate::app) fn new_menu_overlay(
    view: &WorkspaceView,
    window: &gpui::Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(at) = view.new_menu_at else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();
    let group = view.current_group.clone().unwrap_or_default();
    let where_to = if group.is_empty() {
        "项目根".to_string()
    } else {
        group.clone()
    };

    AnchoredMenu::new(
        "new-menu",
        "new-menu-dismiss",
        at,
        // 宽 220、高约 110：只用于靠边翻转。
        px(220.),
        px(110.),
    )
    .build(
        window,
        cx,
        cx.listener(|this, _, _, cx| {
            this.new_menu_at = None;
            cx.notify();
        }),
        || {
            v_flex()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("建在「{where_to}」下面")),
                )
                .child(
                    Button::new("new-concept-menu")
                        .debug_selector(|| "new-concept-menu".to_string())
                        .small()
                        .label("新建概念")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.new_menu_at = None;
                            this.open_new_concept_dialog(window, cx);
                        })),
                )
                .child(
                    Button::new("new-group-menu")
                        .debug_selector(|| "new-group-menu".to_string())
                        .small()
                        .label("新建分组")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.new_menu_at = None;
                            this.open_new_group_dialog(window, cx);
                        })),
                )
                .into_any_element()
        },
    )
}

/// 知识页自己的页签条：开着哪些概念。
///
/// 这是**知识页内部**的页签，不是窗口页签（窗口那条在知识页不画，
/// `docs/decisions/0012`）。关掉最后一个页签，正文区回到空态。
fn knowledge_tab_strip(view: &mut WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let open: Vec<(String, String)> = view
        .knowledge_tabs
        .iter()
        .map(|id| {
            let title = view
                .rows
                .iter()
                .find(|row| row.concept.id == *id)
                .map(|row| row.concept.title.clone())
                .unwrap_or_else(|| "（已删除）".to_string());
            (id.clone(), title)
        })
        .collect();

    h_flex()
        .debug_selector(|| "knowledge-tabs".to_string())
        .w_full()
        .h(px(32.))
        .flex_none()
        .items_end()
        .gap(px(2.))
        .px_2()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .id("knowledge-back")
                .debug_selector(|| "knowledge-back".to_string())
                .h(px(25.))
                .px_2()
                .mr_2()
                .text_sm()
                .text_color(theme.text_muted())
                .cursor_pointer()
                .child("‹ 项目")
                .on_click(cx.listener(|this, _, _, cx| this.leave_project(cx))),
        )
        // 把当前概念送到阅读窗口（整篇 md、可预览可编辑；状态仍只在知识页改）。
        .when_some(
            view.knowledge_active
                .as_deref()
                .filter(|id| view.rows.iter().any(|row| row.concept.id == *id))
                .map(str::to_string),
            |this, id| {
                let title = view
                    .rows
                    .iter()
                    .find(|row| row.concept.id == id)
                    .map(|row| row.concept.title.clone())
                    .unwrap_or_else(|| "概念".to_string());
                this.child(
                    Button::new("concept-open-in-reader")
                        .debug_selector(|| "concept-open-in-reader".to_string())
                        .xsmall()
                        .ghost()
                        .label("在阅读窗口打开")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_concept_in_reader(&id, &title, cx);
                        })),
                )
            },
        )
        .children(open.into_iter().enumerate().map(|(ix, (id, title))| {
            let active = view.knowledge_active.as_deref() == Some(id.as_str());
            let close_id = id.clone();
            let open_id = id.clone();
            h_flex()
                .id(("kn-tab", ix))
                .h(px(25.))
                .px_2()
                .gap_1()
                .rounded_t(px(6.))
                .text_sm()
                .cursor_pointer()
                .when(active, |this| this.bg(theme.muted))
                .text_color(if active {
                    theme.foreground
                } else {
                    theme.text_muted()
                })
                .child(div().child(title))
                .child(
                    div()
                        .id(("kn-tab-close", ix))
                        .text_xs()
                        .text_color(theme.text_muted())
                        .cursor_pointer()
                        .child("×")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_concept_tab(&close_id, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    // 切页签之前先收好当前这份的草稿。
                    this.stash_knowledge_draft(cx);
                    if let Some(ix) = this.rows.iter().position(|row| row.concept.id == open_id) {
                        this.open_concept_tab(&open_id, ix, window, cx);
                    }
                }))
        }))
        .into_any_element()
}

/// 没有打开任何概念时的正文区。
pub(in crate::app) fn knowledge_empty_state(_view: &WorkspaceView, theme: &Theme) -> AnyElement {
    v_flex()
        .debug_selector(|| "knowledge-empty".to_string())
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(theme.text_muted())
                .child("没有打开的概念"),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted())
                .child("从左边挑一个，或点 ＋ 新建一个"),
        )
        .into_any_element()
}

/// 知识页第一级：项目列表。
///
/// 每张卡就是磁盘上的一个目录：名字、真实路径、多少个概念。路径是给人看的，
/// 所以原样显示（只把 `/Users/xxx` 缩成 `~`），不做 slug 化——它和 Finder 里的一模一样。
fn project_list(
    view: &mut WorkspaceView,
    theme: &Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let cards: Vec<AnyElement> = view
        .projects
        .iter()
        .enumerate()
        .map(|(ix, project)| {
            let id = project.id.clone();
            let outside = !project.root_path.starts_with(&view.workspace_root);
            h_flex()
                .id(("project-card", ix))
                .debug_selector({
                    let ix = ix;
                    move || format!("project-card-{ix}")
                })
                .flex_1()
                .min_w(px(220.))
                .p_3()
                .gap_2()
                .rounded(px(14.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted)
                .cursor_pointer()
                .hover(|style| style.border_color(theme.border_strong()))
                .child(
                    v_flex()
                        .gap_1()
                        .min_w(px(0.))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().text_sm().font_semibold().child(project.name.clone()))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if outside {
                                            theme.neon()
                                        } else {
                                            theme.text_muted()
                                        })
                                        .child(if outside { "外部目录" } else { "库内" }),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted())
                                .child(shorten_home(&project.root_path)),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.enter_project(&id, window, cx);
                }))
                .into_any_element()
        })
        .collect();

    v_flex()
        .debug_selector(|| "project-list".to_string())
        .size_full()
        .child(
            h_flex()
                .px_4()
                .py_2()
                .gap_2()
                .border_b_1()
                .border_color(theme.border)
                .child(div().text_sm().font_semibold().child("项目"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child(format!(
                            "{} 个 · 概念都在真实目录里",
                            view.projects.len()
                        )),
                )
                .child(
                    h_flex()
                        .ml_auto()
                        .gap_1()
                        .child(
                            Button::new("knowledge-new-project")
                                .small()
                                .label("＋ 新建项目")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_new_project_dialog(window, cx);
                                })),
                        ),
                ),
        )
        .child(
            div()
                .id("project-scroll")
                .flex_1()
                .overflow_y_scroll()
                .p_4()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_3()
                        .when(cards.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_sm()
                                    .text_color(theme.text_muted())
                                    .child("还没有项目。点右上角「＋ 新建项目」——目录可以是空的，也可以指向已有的 md 笔记。"),
                            )
                        })
                        .children(cards),
                ),
        )
        .into_any_element()
}

/// `/Users/xxx/a` → `~/a`。只为了好读，地址里仍然是绝对路径。
fn shorten_home(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && path.starts_with(&home) => {
            format!("~{}", &path[home.len()..])
        }
        _ => path.to_string(),
    }
}

/// 知识页的弹框：新建概念 / 新建项目。
///
/// 覆盖层挂在窗口根上（和导入对话框一样），不是页面内部——否则会被滚动容器裁掉。
pub(in crate::app) fn dialog_overlay(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let Some(dialog) = view.knowledge_dialog.clone() else {
        return div().into_any_element();
    };
    let theme = cx.theme().clone();

    let body: AnyElement = match dialog {
        crate::app::KnowledgeDialog::NewConcept => {
            let project_root = view
                .current_project_row()
                .map(|project| shorten_home(&project.root_path))
                .unwrap_or_default();
            v_flex()
                .gap_2()
                .child(div().text_sm().font_semibold().child("新建概念"))
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_xs().text_color(theme.text_muted()).child("名称"))
                        .child(Input::new(&view.new_concept).small()),
                )
                .child(
                    div()
                        .debug_selector(|| "kn-dialog-target".to_string())
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child(match view.current_group.clone() {
                            Some(group) => format!("会落在 {project_root}/{group}/<名称>.md"),
                            None => format!("会落在 {project_root}/<名称>.md（左栏选中的是项目根）"),
                        }),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            Button::new("kn-dialog-cancel")
                                .debug_selector(|| "kn-dialog-cancel".to_string())
                                .small()
                                .outline()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.knowledge_dialog = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("kn-dialog-create")
                                .debug_selector(|| "kn-dialog-create".to_string())
                                .small()
                                .primary()
                                .label("创建")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_concept_in_project(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        }
        crate::app::KnowledgeDialog::MoveConcept { concept_id } => v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("改地址"))
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child("新的分组（相对项目根；不存在就建）"),
                    )
                    .child(Input::new(&view.concept_path).small()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("改地址 = 把文件搬到新目录，概念身份不变。"),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("kn-dialog-cancel")
                            .debug_selector(|| "kn-dialog-cancel".to_string())
                            .small()
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.knowledge_dialog = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("kn-dialog-create")
                            .debug_selector(|| "kn-dialog-create".to_string())
                            .small()
                            .primary()
                            .label("移动")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.move_concept_from_dialog(&concept_id, window, cx);
                            })),
                    ),
            )
            .into_any_element(),
        crate::app::KnowledgeDialog::NewGroup => v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("新建分组"))
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(theme.text_muted()).child("名称"))
                    .child(Input::new(&view.new_group).small()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child(match view.current_group.clone() {
                        Some(parent) => format!("会建在「{parent}」下面"),
                        None => "会建在项目根下面".to_string(),
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("分组就是目录：会立刻出现在左栏，哪怕里面还没有概念。"),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("kn-dialog-cancel")
                            .debug_selector(|| "kn-dialog-cancel".to_string())
                            .small()
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.knowledge_dialog = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("kn-dialog-create")
                            .debug_selector(|| "kn-dialog-create".to_string())
                            .small()
                            .primary()
                            .label("创建")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.create_group_from_dialog(window, cx);
                            })),
                    ),
            )
            .into_any_element(),
        crate::app::KnowledgeDialog::RestoreSwap { title, disk_changed, .. } => v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("上次有未保存的修改"))
            .child(div().text_xs().text_color(theme.text_muted()).child(format!(
                "「{title}」旁边还留着上次的编辑草稿（.swp）。恢复会把它放回编辑器，不会直接写盘——你仍需要点「保存」。"
            )))
            .when(disk_changed, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.warning)
                        .child("注意：磁盘上的文件在那之后也被改过（外部编辑器？）。恢复会以草稿为准。"),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("kn-swap-discard")
                            .debug_selector(|| "kn-swap-discard".to_string())
                            .small()
                            .outline()
                            .label("丢弃")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.discard_swap(cx);
                            })),
                    )
                    .child(
                        Button::new("kn-swap-restore")
                            .debug_selector(|| "kn-swap-restore".to_string())
                            .small()
                            .primary()
                            .label("恢复")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.restore_swap(window, cx);
                            })),
                    ),
            )
            .into_any_element(),
        crate::app::KnowledgeDialog::NewProject => v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child("新建项目"))
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(theme.text_muted()).child("名称"))
                    .child(Input::new(&view.project_name).small()),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child("真实目录（选一个文件夹；不存在会新建，已有的 md 会被收进来）"),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .child(Input::new(&view.project_root).small()),
                            )
                            .child(
                                Button::new("kn-dialog-pick")
                                    .debug_selector(|| "kn-dialog-pick".to_string())
                                    .small()
                                    .outline()
                                    .label("选择文件夹…")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_picker(
                                            crate::app::folder_picker::PickerTarget::ProjectRoot,
                                            None,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("项目 = 磁盘上的一个目录；应用不改名、不搬动、不删里面的文件。"),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("kn-dialog-cancel")
                            .debug_selector(|| "kn-dialog-cancel".to_string())
                            .small()
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.knowledge_dialog = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("kn-dialog-create")
                            .debug_selector(|| "kn-dialog-create".to_string())
                            .small()
                            .primary()
                            .label("创建")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.create_project_from_dialog(window, cx);
                            })),
                    ),
            )
            .into_any_element(),
    };

    // 盖住整窗：**两层都要 `.occlude()`**。
    //
    // 少了它，点击会穿过浮层落到下面的页面——按钮画着、按着没反应
    // （2026-12-10 用户报的"创建按钮没有反应"）。照抄导入对话框那套外壳：
    // 满屏捕获层收"点外面关闭"，面板自己 `.occlude()` + 吃掉点击。
    div()
        .id("knowledge-dialog")
        .debug_selector(|| "knowledge-dialog".to_string())
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.scrim(0.45))
        .occlude()
        .on_click(cx.listener(|this, _, _, cx| {
            this.knowledge_dialog = None;
            cx.notify();
        }))
        .child(
            div()
                .id("knowledge-dialog-card")
                .debug_selector(|| "knowledge-dialog-card".to_string())
                .occlude()
                .on_click(|_, _, _| {})
                .w(px(420.))
                .p_4()
                .rounded(px(14.))
                .border_1()
                .border_color(theme.border_strong())
                .bg(theme.overlay_fill())
                .child(body)
                .when_some(view.knowledge_error.clone(), |this, error| {
                    this.child(div().pt_2().text_xs().text_color(theme.danger).child(error))
                }),
        )
        .into_any_element()
}
