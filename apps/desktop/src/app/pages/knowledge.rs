//! 知识空间页面。
//!
//! 左侧是概念浏览器，中间是选中概念的 Wiki 正文，右侧是可折叠的属性检查器
//! （前置知识、前置链、学习证据）。候选知识与关系审核作为同一空间的子页，
//! 它们都属于「知识」，只是置信度不同。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, Theme, button::Button, h_flex, v_flex,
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
                    // 只在「修改中」时挂一个标记；已保存是默认状态，不标。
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
                    .when(view.dirty, |this| {
                        this.child(div().text_xs().text_color(theme.warning).child("未保存"))
                    })
                    .child(
                        h_flex()
                            .ml_auto()
                            .gap_1()
                            .child(
                                Button::new("knowledge-read")
                                    .small()
                                    .label("阅读")
                                    .when(view.page_mode == PageMode::Read, |b| b.outline())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_page_mode(PageMode::Read, cx)
                                    })),
                            )
                            .child(
                                Button::new("knowledge-edit")
                                    .small()
                                    .label("编辑")
                                    .when(view.page_mode == PageMode::Edit, |b| b.outline())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_page_mode(PageMode::Edit, cx)
                                    })),
                            )
                            .when(view.dirty || view.page_mode == PageMode::Edit, |this| {
                                this.child(
                                    Button::new("knowledge-save")
                                        .small()
                                        .label("保存")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_page(cx);
                                        })),
                                )
                            }),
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
                    this.child(
                        // 面包屑：领域路径 / 概念名。wiki 的第一眼应该知道"我在树的哪个位置"。
                        h_flex()
                            .w_full()
                            .h(px(34.))
                            .flex_none()
                            .px_4()
                            .gap_2()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(breadcrumb(view, &theme))
                            .child(
                                h_flex().ml_auto().gap_1().child(
                                    Button::new("knowledge-inspector")
                                        .small()
                                        .label("详情")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.knowledge_inspector = !this.knowledge_inspector;
                                            cx.notify();
                                        })),
                                ),
                            ),
                    )
                    .child(div().flex_1().min_h(px(0.)).child(body))
                }),
        )
        .when(
            view.viewport_width >= 1100.0 || view.knowledge_inspector,
            |this| {
                this.child(
                    // 右栏默认常驻：链接到这里 / 需要先学 / 依据。wiki 的一半是这些边，
                    // 藏在开关后面等于没有。窄窗口（< 1100px）自动收起，顶栏的「详情」还能叫回来。
                    div()
                        .w(px(280.))
                        .h_full()
                        .flex_none()
                        .child(view.attributes_pane(cx)),
                )
            },
        )
        .into_any_element()
}

/// 面包屑：`math › algebra › Galois 群`，外加「修改中」标记。
///
/// 领域是概念的一个字段（多级路径），不是独立的表——所以这里按 `/` 切开就地显示，
/// 点不动（没有"领域页"这回事），只是告诉你在树的哪儿。
fn breadcrumb(view: &WorkspaceView, theme: &Theme) -> AnyElement {
    let Some(row) = view.selected_row() else {
        return div()
            .text_xs()
            .text_color(theme.text_muted())
            .child("未选择概念")
            .into_any_element();
    };
    let mut out = h_flex().gap_1().items_center();
    // 面包屑 = 文件所在目录的各级 + 标题。分组就是目录（`wiki_pages.path`）。
    let domain = crate::app::knowledge::group_of(row);
    for part in domain
        .split('/')
        .filter(|p| !p.is_empty() && *p != "未分类")
    {
        out = out.child(
            div()
                .text_xs()
                .text_color(theme.text_muted())
                .child(part.to_string()),
        );
        out = out.child(div().text_xs().text_color(theme.text_muted()).child("›"));
    }
    out.child(
        div()
            .text_sm()
            .font_semibold()
            .child(row.concept.title.clone()),
    )
    .when(
        row.concept.status == ueberneon_domain::ConceptStatus::Editing,
        |this| {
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
                // 保存不看依据：依据是属性，不是闸门（`docs/decisions/0009`）。
                .child(
                    Button::new("promote-concept-menu")
                        .small()
                        .label("保存")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.promote_concept_at(ix, cx);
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
