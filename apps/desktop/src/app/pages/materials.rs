//! 材料空间页面：材料库 + 阅读器。
//!
//! 阅读器不是 PDF 预览器：左侧可以展开章节大纲，右侧可以展开材料详情或知识
//! 上下文。材料是原文，这里的操作只影响阅读位置、检索与派生的候选，不会改写
//! 原始文件，也不会直接写正式 Wiki。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, button::ButtonVariants as _,
    h_flex, input::Input, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::{MaterialPanel, WorkspaceView};
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn render(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let current = view.current_material.and_then(|ix| view.materials.get(ix));
    let title = current
        .map(|m| m.material.title.clone())
        .unwrap_or_else(|| "未选择材料".to_string());
    let pages = current.map(|m| m.pages).unwrap_or(0);
    // 网页快照没有「页」：判定交给 material_type，不靠 pages == 0 去猜
    // （解析失败的 PDF 也是 0 页，两件事不能混）。
    let is_snapshot = current
        .map(|m| m.material.material_type == "web_snapshot")
        .unwrap_or(false);
    let blocks = current.map(|m| m.blocks).unwrap_or(0);

    let outline = if view.reader_outline {
        Some(outline_panel(view, cx))
    } else {
        None
    };
    let side = match view.material_panel {
        MaterialPanel::None => None,
        MaterialPanel::Detail => Some(detail_panel(view, cx)),
        MaterialPanel::Context => Some(context_panel(view, cx)),
    };

    h_flex()
        .size_full()
        .child(
            div()
                .w(px(264.))
                .h_full()
                .flex_none()
                .child(view.materials_pane(cx)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(toolbar(
                    view,
                    &title,
                    pages,
                    is_snapshot,
                    blocks,
                    &theme,
                    cx,
                ))
                .child(view.material_search_bar(cx))
                .child(
                    h_flex()
                        .flex_1()
                        .min_h(px(0.))
                        .when_some(outline, |this, panel| this.child(panel))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .h_full()
                                .child(view.material_view(cx)),
                        )
                        .when_some(side, |this, panel| this.child(panel)),
                ),
        )
        .into_any_element()
}

/// 阅读窗口里的正文区：材料页签由外壳画，这里只有大纲 + 正文 + 右栏。
///
/// 与 [`render`] 的区别只有一点：**没有材料库栏**。库里选书是主窗口的事，
/// 阅读窗口只负责读已经打开的那几份。
pub(in crate::app) fn render_reader(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let current = view.current_material.and_then(|ix| view.materials.get(ix));
    let title = current
        .map(|m| m.material.title.clone())
        .unwrap_or_else(|| "未打开材料".to_string());
    let pages = current.map(|m| m.pages).unwrap_or(0);
    let is_snapshot = current
        .map(|m| m.material.material_type == "web_snapshot")
        .unwrap_or(false);
    let blocks = current.map(|m| m.blocks).unwrap_or(0);

    let outline = if view.reader_outline {
        Some(outline_panel(view, cx))
    } else {
        None
    };
    let side = match view.material_panel {
        MaterialPanel::None => None,
        MaterialPanel::Detail => Some(detail_panel(view, cx)),
        MaterialPanel::Context => Some(context_panel(view, cx)),
    };

    v_flex()
        .flex_1()
        .min_h(px(0.))
        .w_full()
        .child(toolbar(
            view,
            &title,
            pages,
            is_snapshot,
            blocks,
            &theme,
            cx,
        ))
        .child(view.material_search_bar(cx))
        .child(
            h_flex()
                .flex_1()
                .min_h(px(0.))
                .when_some(outline, |this, panel| this.child(panel))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .h_full()
                        .child(view.material_view(cx)),
                )
                .when_some(side, |this, panel| this.child(panel)),
        )
        .into_any_element()
}

fn toolbar(
    view: &WorkspaceView,
    title: &str,
    pages: u32,
    is_snapshot: bool,
    blocks: i64,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let page_label = if is_snapshot {
        format!("{blocks} 段")
    } else if pages == 0 {
        "0 / 0".to_string()
    } else {
        format!("{} / {}", view.page_index + 1, pages)
    };
    let mut bar = h_flex()
        .w_full()
        .min_h(px(36.))
        .flex_none()
        .px_3()
        .py_1()
        .gap_2()
        .flex_wrap()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(theme.muted_foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted())
                .child(page_label),
        );

    // 网页快照没有页、没有缩放：这些按钮在它上面全是假的，干脆不画。
    if !is_snapshot {
        bar = bar
            .child(div().w(px(56.)).child(Input::new(&view.page_jump).xsmall()))
            .child(
                Button::new("material-prev")
                    .xsmall()
                    .outline()
                    .label("◀")
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(-1, cx))),
            )
            .child(
                Button::new("material-next")
                    .xsmall()
                    .outline()
                    .label("▶")
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(1, cx))),
            )
            .child(
                Button::new("zoom-out")
                    .xsmall()
                    .outline()
                    .label("−")
                    .on_click(cx.listener(|this, _, _, cx| this.set_reader_zoom(-0.25, cx))),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{:.0}%", view.reader_zoom * 100.0)),
            )
            .child(
                Button::new("zoom-in")
                    .xsmall()
                    .outline()
                    .label("+")
                    .on_click(cx.listener(|this, _, _, cx| this.set_reader_zoom(0.25, cx))),
            );
    }

    bar.child(
        Button::new("toggle-outline")
            .xsmall()
            .outline()
            .label(if view.reader_outline {
                "隐藏大纲"
            } else {
                "大纲"
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.reader_outline = !this.reader_outline;
                cx.notify();
            })),
    )
    .child(
        Button::new("toggle-detail")
            .xsmall()
            .outline()
            .label("详情")
            .when(view.material_panel == MaterialPanel::Detail, |b| {
                b.primary()
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.material_panel = if this.material_panel == MaterialPanel::Detail {
                    MaterialPanel::None
                } else {
                    MaterialPanel::Detail
                };
                cx.notify();
            })),
    )
    .child(
        Button::new("toggle-context")
            .xsmall()
            .outline()
            .label("知识上下文")
            .when(view.material_panel == MaterialPanel::Context, |b| {
                b.primary()
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.material_panel = if this.material_panel == MaterialPanel::Context {
                    MaterialPanel::None
                } else {
                    MaterialPanel::Context
                };
                if this.material_panel == MaterialPanel::Context {
                    this.reload_candidates(cx);
                }
                cx.notify();
            })),
    )
    .child(
        Button::new("material-import")
            .xsmall()
            .label("导入")
            .on_click(cx.listener(|this, _, _, cx| this.open_import_dialog(cx))),
    )
    // 老派生层没有行字符区间，引用只能跳页：给一条从原件重跑的出路。
    .child(
        Button::new("material-reparse")
            .xsmall()
            .label("重新解析")
            .on_click(cx.listener(|this, _, _, cx| this.reparse_current_material(cx))),
    )
    .into_any_element()
}

fn outline_panel(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let current_page = view.page_index + 1;

    v_flex()
        .w(px(200.))
        .h_full()
        .flex_none()
        .bg(theme.sidebar)
        .border_r_1()
        .border_color(theme.border)
        .child(
            div()
                .px_3()
                .py_2()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child("目录"),
        )
        .child(
            v_flex()
                .id("outline-scroll")
                .flex_1()
                .overflow_y_scroll()
                .px_2()
                .pb_2()
                .when(view.outline.is_empty(), |this| {
                    this.child(
                        div()
                            .p_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("这份材料没有解析出章节，也没有 PDF 书签。"),
                    )
                })
                .children(outline_rows(view).into_iter().enumerate().map(|(ix, row)| {
                    let active = row.page == Some(current_page);
                    let title = row.title.clone();
                    h_flex()
                        .id(("outline-item", ix))
                        .w_full()
                        .px_2()
                        .py_1()
                        .gap_1()
                        .justify_between()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_xs()
                        .when(active, |this| this.bg(theme.accent_soft()))
                        .when(!active, |this| {
                            this.hover(|style| style.bg(theme.surface_hover()))
                        })
                        .child(
                            div()
                                .id(("outline-toggle", ix))
                                .w(px(12.))
                                .occlude()
                                .cursor_pointer()
                                .text_color(theme.text_muted())
                                .when(row.has_children, |this| {
                                    this.child(if row.collapsed { "▸" } else { "▾" })
                                })
                                .when(!row.has_children, |this| this.child(" "))
                                .when(row.has_children, |this| {
                                    this.on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(id) = this
                                            .current_material
                                            .and_then(|ix| this.materials.get(ix))
                                            .map(|m| m.material.id.clone())
                                        {
                                            let set = this.outline_collapsed.entry(id).or_default();
                                            if !set.insert(title.clone()) {
                                                set.remove(&title);
                                            }
                                            this.persist_ui(cx);
                                        }
                                        cx.notify();
                                    }))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .pl(px(row.indent))
                                .child(row.title),
                        )
                        .when_some(row.page, |this, page| {
                            this.child(div().text_color(theme.text_muted()).child(page.to_string()))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(page) = row.page {
                                this.jump_to_page(page.saturating_sub(1), cx);
                            }
                        }))
                })),
        )
        .into_any_element()
}

fn detail_panel(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let Some(m) = view.current_material.and_then(|ix| view.materials.get(ix)) else {
        return side_shell("材料详情", cx)
            .child(
                div()
                    .p_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("先在左侧选择一份材料。"),
            )
            .into_any_element();
    };
    let material = &m.material;

    let mut body = side_shell("材料详情", cx)
        .child(
            v_flex()
                .p_3()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(material.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{} · {} 页 · {} 块",
                            material.material_type.to_uppercase(),
                            m.pages,
                            m.blocks
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child(format!(
                            "导入 {}",
                            material
                                .created_at
                                .with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M")
                        )),
                ),
        )
        .child(side_section("处理状态", &theme))
        .child(
            v_flex()
                .px_3()
                .gap_1()
                .child(status_line(
                    "文本与版面",
                    m.pages > 0,
                    if m.pages > 0 { "完成" } else { "未完成" },
                    &theme,
                ))
                .child(status_line(
                    "章节结构",
                    !view.outline.is_empty(),
                    if view.outline.is_empty() {
                        "无目录"
                    } else {
                        "已解析"
                    },
                    &theme,
                ))
                .child(status_line(
                    "全文索引",
                    m.blocks > 0,
                    if m.blocks > 0 {
                        "可检索"
                    } else {
                        "无内容块"
                    },
                    &theme,
                )),
        )
        .child(side_section("目录", &theme));

    if view.outline.is_empty() {
        body = body.child(
            div()
                .px_3()
                .text_xs()
                .text_color(theme.text_muted())
                .child("没有目录"),
        );
    } else {
        body =
            body.child(
                v_flex()
                    .px_2()
                    .children(outline_rows(view).into_iter().take(30).enumerate().map(
                        |(ix, row)| {
                            let page = row.page;
                            h_flex()
                                .id(("detail-section", ix))
                                .w_full()
                                .px_2()
                                .py_1()
                                .gap_2()
                                .justify_between()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_xs()
                                .hover(|style| style.bg(theme.surface_hover()))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .pl(px(row.indent))
                                        .child(row.title),
                                )
                                .when_some(page, |this, page| {
                                    this.child(
                                        div()
                                            .text_color(theme.text_muted())
                                            .child(page.to_string()),
                                    )
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(page) = page {
                                        this.jump_to_page(page.saturating_sub(1), cx);
                                    }
                                }))
                        },
                    )),
            );
    }

    body.child(side_section("相关知识", &theme))
        .child(
            v_flex()
                .px_3()
                .pb_3()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} 个候选概念", view.candidates.len())),
                )
                .children(view.candidates.iter().take(8).map(|c| {
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(div().text_color(theme.muted_foreground).child("·"))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(c.candidate.title.clone()),
                        )
                }))
                .when(view.candidates.is_empty(), |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child("还没有候选。让 Agent 扫描这份材料。"),
                    )
                }),
        )
        .into_any_element()
}

fn context_panel(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let concept = view.selected_row().map(|r| r.concept.clone());
    let prereqs = concept
        .as_ref()
        .map(|c| view.knowledge.get_prerequisites(&c.id).unwrap_or_default())
        .unwrap_or_default();
    let learner_state = view
        .learner_overview
        .as_ref()
        .and_then(|overview| {
            concept.as_ref().and_then(|c| {
                overview
                    .rows
                    .iter()
                    .find(|r| r.concept_id == c.id)
                    .map(|r| r.status)
            })
        })
        .unwrap_or(ueberneon_domain::LearnerStatus::Unknown);

    let mut body = side_shell("知识上下文", cx);

    if let Some(concept) = &concept {
        let status = super::super::learner_status_label(learner_state);
        body = body
            .child(side_section("当前概念", &theme))
            .child(
                v_flex()
                    .px_3()
                    .gap_1()
                    .child(div().text_sm().font_semibold().child(concept.title.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("学习状态 · {status}")),
                    )
                    .child(
                        Button::new("context-open-concept")
                            .xsmall()
                            .outline()
                            .label("打开知识概念 →")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go_to(
                                    super::super::shell::WorkspacePage::Knowledge,
                                    window,
                                    cx,
                                )
                            })),
                    ),
            )
            .child(side_section("前置知识", &theme));
        if prereqs.is_empty() {
            body = body.child(
                div()
                    .px_3()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child("暂无前置知识"),
            );
        } else {
            body = body.child(v_flex().px_3().gap_1().children(prereqs.iter().map(|c| {
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("· {}", c.title))
            })));
        }
    } else {
        body = body.child(
            div()
                .p_3()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("先在知识空间选中一个概念，这里会显示它的学习状态与前置知识。"),
        );
    }

    body.child(side_section("本材料的 Agent 动作", &theme))
        .child(
            v_flex()
                .px_3()
                .pb_3()
                .gap_1()
                .child(
                    Button::new("context-explain")
                        .xsmall()
                        .outline()
                        .label(if view.selection_text.trim().is_empty() {
                            "先选中一段文字"
                        } else {
                            "解释选中内容"
                        })
                        .on_click(
                            cx.listener(|this, _, window, cx| this.explain_selection(window, cx)),
                        ),
                )
                .child(
                    Button::new("context-scan")
                        .xsmall()
                        .outline()
                        .label(if view.scanning {
                            "扫描中…"
                        } else {
                            "扫描全书找候选"
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.start_scan(cx))),
                )
                .child(
                    Button::new("context-relations")
                        .xsmall()
                        .outline()
                        .label(format!("关系审核 ({})", view.pending_relations.len()))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_center(super::super::CenterPane::Relations, window, cx);
                            cx.notify();
                        })),
                )
                .when(view.candidates.is_empty(), |this| {
                    this.child(
                        div()
                            .pt_1()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child("还没有候选知识。扫描只生成候选，不写正式 Wiki。"),
                    )
                })
                .children(view.candidates.iter().take(6).map(|c| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("· {}", c.candidate.title))
                })),
        )
        .into_any_element()
}

fn side_shell(title: &'static str, cx: &mut Context<WorkspaceView>) -> gpui::Div {
    let theme = cx.theme().clone();
    v_flex()
        .w(px(280.))
        .h_full()
        .flex_none()
        .bg(theme.sidebar)
        .border_l_1()
        .border_color(theme.border)
        .child(
            div()
                .px_3()
                .py_2()
                .text_size(px(10.))
                .font_semibold()
                .text_color(theme.text_muted())
                .child(title),
        )
}

fn side_section(label: &'static str, theme: &gpui_kit::component::Theme) -> AnyElement {
    div()
        .px_3()
        .pt_3()
        .pb_1()
        .text_size(px(10.))
        .font_semibold()
        .text_color(theme.text_muted())
        .child(label)
        .into_any_element()
}

fn status_line(
    label: &'static str,
    ok: bool,
    value: &'static str,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    h_flex()
        .justify_between()
        .text_xs()
        .child(div().text_color(theme.muted_foreground).child(label))
        .child(
            div()
                .text_color(if ok { theme.success } else { theme.warning })
                .child(value),
        )
        .into_any_element()
}

/// 目录的可视行：折叠节点的子树不进入列表。
struct OutlineRow {
    title: String,
    page: Option<u32>,
    indent: f32,
    has_children: bool,
    collapsed: bool,
}

fn outline_rows(view: &WorkspaceView) -> Vec<OutlineRow> {
    let collapsed: std::collections::HashSet<String> = view
        .current_material
        .and_then(|ix| view.materials.get(ix))
        .and_then(|m| view.outline_collapsed.get(&m.material.id))
        .cloned()
        .unwrap_or_default();
    let mut rows = Vec::new();
    let mut skip_level: Option<u32> = None;
    for (ix, entry) in view.outline.iter().enumerate() {
        if let Some(level) = skip_level {
            if entry.level > level {
                continue;
            }
            skip_level = None;
        }
        let has_children = view
            .outline
            .get(ix + 1)
            .is_some_and(|next| next.level > entry.level);
        let is_collapsed = collapsed.contains(&entry.title);
        rows.push(OutlineRow {
            title: entry.title.clone(),
            page: entry.page,
            indent: (entry.level.min(4) as f32) * 8.0,
            has_children,
            collapsed: is_collapsed,
        });
        if is_collapsed && has_children {
            skip_level = Some(entry.level);
        }
    }
    rows
}
