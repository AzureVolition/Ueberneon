//! 材料空间页面：材料库 + 阅读器。
//!
//! 阅读器不是 PDF 预览器：左侧可以展开章节大纲，右侧可以展开材料详情或知识
//! 上下文。材料是原文，这里的操作只影响阅读位置、检索与派生的候选，不会改写
//! 原始文件，也不会直接写正式 Wiki。

use crate::app::reader_pane::ReaderPane;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, button::Button, button::ButtonVariants as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::WorkspaceView;
use crate::app::theme::DesignTokens as _;

pub(in crate::app) fn render(
    view: &mut WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();

    if view.saved_wiki.is_some() {
        return view.saved_wiki_view(cx);
    }
    // 三栏：分组树在左（搬进外壳的导航栏），中间封面墙，右侧详情常驻。
    // 详情不再靠开关唤出——选材料时它每分钟都要看（2026-12-04 原型）。
    h_flex()
        .size_full()
        .child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(library_header(view, &theme, cx))
                .child(view.library_grid(cx)),
        )
        .child(detail_panel(view, cx))
        .into_any_element()
}

/// 库页顶部：当前在哪个分组、几份材料、怎么进阅读窗口。
fn library_header(
    view: &WorkspaceView,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let scope = match &view.material_filter {
        crate::app::MaterialFilter::All => "全部材料".to_string(),
        crate::app::MaterialFilter::Unfiled => "未分组".to_string(),
        crate::app::MaterialFilter::Folder(id) => view
            .material_folders
            .iter()
            .find(|f| &f.id == id)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "分组已删除".to_string()),
    };
    let count = view.visible_material_count();
    h_flex()
        .w_full()
        .min_h(px(36.))
        .flex_none()
        .px_3()
        .py_1()
        .gap_3()
        .items_center()
        .border_b_1()
        .border_color(theme.border)
        .child(
            Button::new("show-directory")
                .debug_selector(|| "show-directory".to_string())
                .small()
                .ghost()
                .label("目录")
                .tooltip(if view.focus_mode {
                    "退出专注并展开目录"
                } else if view.nav_visible {
                    "收起目录"
                } else {
                    "展开目录"
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.focus_mode {
                        this.focus_mode = false;
                        this.set_nav_visible(true, cx);
                        cx.notify();
                    } else {
                        this.set_nav_visible(!this.nav_visible, cx);
                    }
                })),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_semibold()
                .child(format!("{scope} · {count} 份")),
        )
        .when(view.viewport_width >= 1150., |row| {
            row.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("单击选中看详情，双击在阅读窗口打开"),
            )
        })
        .child(div().flex_1())
        .child(
            Button::new("wiki-library")
                .debug_selector(|| "wiki-library".into())
                .xsmall()
                .outline()
                .label("已保存 Wiki")
                .on_click(cx.listener(|this, _, _, cx| this.show_wiki_library(cx))),
        )
        .child(
            Button::new("library-open-import")
                .debug_selector(|| "library-open-import".to_string())
                .xsmall()
                .outline()
                .label("选择文件…")
                .on_click(cx.listener(|this, _, window, cx| this.open_material_picker(window, cx))),
        )
        .into_any_element()
}

impl ReaderPane {
    pub(in crate::app) fn toolbar(
        &self,
        title: &str,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bar = h_flex()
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
            );

        // 页码与缩放搬到了窗口底部的状态栏（`shell/reader.rs`）：它们回答"我在哪、
        // 看多大"，和后台任务一样是状态，不是命令。工具栏只留"看什么、怎么摆"。
        bar.child(
            Button::new("toggle-outline")
                .debug_selector(|| "reader-toolbar-outline".to_string())
                .xsmall()
                .outline()
                .label(if self.state.reader_outline {
                    "隐藏大纲"
                } else {
                    "大纲"
                })
                .on_click(cx.listener(|pane, _, _, cx| {
                    pane.state.reader_outline = !pane.state.reader_outline;
                    cx.notify();
                })),
        )
        .into_any_element()
    }
}

/// 大纲每一行的高度（`py_1` + `text_xs` 的实际高度，给虚拟列表用）。
///
/// 固定高度是大纲能虚拟化的前提：条目多的时候（带章节树的书动辄上千条），
///「每帧为每条建一个元素」会吃掉整整 3ms —— 那是掉帧的直接来源。
const OUTLINE_ROW_H: f32 = 24.0;

pub(in crate::app) fn outline_panel(pane: &ReaderPane, cx: &mut Context<ReaderPane>) -> AnyElement {
    let theme = cx.theme().clone();
    // 排查「大纲滚不动」：只报几何，不改行为。`PKOS_FRAME_TRACE=1` 时每 60 帧一行。
    if std::env::var_os("PKOS_FRAME_TRACE").is_some() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        if N.fetch_add(1, Ordering::Relaxed) % 60 == 0 {
            let bounds = pane.state.outline_scroll.bounds();
            let max = pane.state.outline_scroll.max_offset();
            let off = pane.state.outline_scroll.offset();
            eprintln!(
                "[outline] bounds={}x{} offset={:?} max_offset={:?}",
                bounds.size.width.as_f32(),
                bounds.size.height.as_f32(),
                (off.x.as_f32(), off.y.as_f32()),
                (max.x.as_f32(), max.y.as_f32()),
            );
        }
    }
    let current_page = pane.state.page_index + 1;
    // 行数据一帧只算一次；虚拟列表只建视口里的那几行。
    let rows: std::rc::Rc<Vec<OutlineRow>> = std::rc::Rc::new(outline_rows(pane));
    let sizes: std::rc::Rc<Vec<gpui_kit::Size<gpui_kit::Pixels>>> = std::rc::Rc::new(
        (0..rows.len())
            .map(|_| gpui_kit::size(px(184.), px(OUTLINE_ROW_H)))
            .collect(),
    );
    let rows_for_list = rows.clone();
    let active_ix = outline_active_index(&rows, current_page);

    v_flex()
        .w(px(200.))
        .h_full()
        .flex_none()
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
                .flex_1()
                .min_h(px(0.))
                .px_2()
                .pb_2()
                .when(rows.is_empty(), |this| {
                    this.child(
                        div()
                            .p_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("这份材料没有解析出章节，也没有 PDF 书签。"),
                    )
                })
                .when(!rows.is_empty(), |this| {
                    let theme = theme.clone();
                    this.child(
                        gpui_kit::component::v_virtual_list(
                            cx.entity(),
                            "outline-rows",
                            sizes,
                            move |_view, range: std::ops::Range<usize>, _window, cx| {
                                range
                                    .filter_map(|ix| {
                                        let row = rows_for_list.get(ix)?;
                                        let active = active_ix == Some(ix);
                                        let title = row.title.clone();
                                        let row_page = row.page;
                                        let row_collapsed_now = row.collapsed;
                                        Some(
                                            h_flex()
                                                .id(("outline-item", ix))
                                                .w_full()
                                                .h(px(OUTLINE_ROW_H))
                                                .px_2()
                                                .gap_1()
                                                .items_center()
                                                .justify_between()
                                                .rounded(px(4.))
                                                .cursor_pointer()
                                                .text_xs()
                                                // 选中标识：底色 + 左侧竖条，一眼看得出现在读的是哪一章。
                                                .when(active, |this| {
                                                    this.bg(theme.selection_fill())
                                                        .border_l_2()
                                                        .border_color(theme.accent)
                                                })
                                                .when(!active, |this| {
                                                    this.hover(|style| {
                                                        style.bg(theme.surface_hover())
                                                    })
                                                })
                                                .child(
                                                    div()
                                                        .id(("outline-toggle", ix))
                                                        .w(px(12.))
                                                        .occlude()
                                                        .cursor_pointer()
                                                        .text_color(theme.text_muted())
                                                        .when(row.has_children, |this| {
                                                            this.child(if row.collapsed {
                                                                "▸"
                                                            } else {
                                                                "▾"
                                                            })
                                                        })
                                                        .when(!row.has_children, |this| {
                                                            this.child(" ")
                                                        })
                                                        .when(row.has_children, |this| {
                                                            this.on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    // 折叠覆盖按**正在读的这本**记。
                                                                    if let Some(id) = this
                                                                        .state
                                                                        .active_material_id()
                                                                        .map(str::to_string)
                                                                    {
                                                                        // 记成「用户显式选择」：true = 折叠，false = 展开。
                                                                        // 默认值不写进来，否则改一次默认规则就得手动清 ui.json。
                                                                        let overrides = this
                                                                            .state
                                                                            .outline_overrides
                                                                            .entry(id)
                                                                            .or_default();
                                                                        let now = overrides
                                                                            .get(&title)
                                                                            .copied()
                                                                            .unwrap_or(
                                                                                row_collapsed_now,
                                                                            );
                                                                        overrides.insert(
                                                                            title.clone(),
                                                                            !now,
                                                                        );
                                                                        this.persist_prefs(cx);
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            ))
                                                        }),
                                                )
                                                .child(
                                                    // 固定行高下，换行会溢到下一行上——看起来就是文字重影。
                                                    // 所以章节名单行截断，完整标题在悬停提示里。
                                                    crate::app::theme::ellipsis_line()
                                                        .flex_1()
                                                        .pl(px(row.indent))
                                                        .child(row.title.clone()),
                                                )
                                                .when_some(row.page, |this, page| {
                                                    this.child(
                                                        div()
                                                            .text_color(theme.text_muted())
                                                            .child(page.to_string()),
                                                    )
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Some(page) = row_page {
                                                        if let Some(why) = this.jump_to_page(
                                                            page.saturating_sub(1),
                                                            cx,
                                                        ) {
                                                            this.set_status(why, cx);
                                                        }
                                                    }
                                                }))
                                                .into_any_element(),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            },
                        )
                        .track_scroll(&pane.state.outline_scroll)
                        .w_full()
                        .h_full(),
                    )
                }),
        )
        .into_any_element()
}

fn detail_panel(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let Some(m) = view.reader_pane.read(cx).state.active_row(&view.materials) else {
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

    let id = material.id.clone();
    let separate = id.clone();
    let original = id.clone();
    let sections = view.material.sections(&id).unwrap_or_default();
    let levels = crate::app::reading::load::section_levels(&sections);
    let has_sections = !sections.is_empty();
    let body = side_shell("材料详情", cx)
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
        .child(
            h_flex()
                .gap_1()
                .px_2()
                .py_1()
                .child(
                    Button::new("library-in-chat")
                        .small()
                        .label("在对话中阅读")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.read_from_library(&id, None, window, cx)
                        })),
                )
                .child(
                    Button::new("library-independent")
                        .small()
                        .label("独立阅读")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_in_reader_window(&separate, None, cx)
                        })),
                ),
        )
        .child(
            div().px_2().child(
                Button::new("library-original")
                    .small()
                    .ghost()
                    .debug_selector(|| "library-original".to_owned())
                    .label("用外部程序打开原件 ↗")
                    .on_click(cx.listener(move |this, _, _, cx| this.open_original(&original, cx))),
            ),
        )
        .child(side_section("章节目录", &theme))
        .child(
            v_flex()
                .id("library-chapters")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_2()
                .when(!has_sections, |el| {
                    el.child(
                        div()
                            .p_2()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child("暂无章节，可在阅读器中查看书签。"),
                    )
                })
                .children(sections.into_iter().zip(levels).map(|(s, level)| {
                    let id = material.id.clone();
                    let page = s.start_page.map(|n| n.saturating_sub(1));
                    let title = s.title.unwrap_or_else(|| format!("第 {} 节", s.order + 1));
                    h_flex()
                        .id(SharedString::from(format!("library-section-{}", s.id)))
                        .flex_none()
                        .w_full()
                        .pl(rems(level.min(6) as f32 * 0.6))
                        .py_1()
                        .cursor_pointer()
                        .text_sm()
                        .hover(|el| el.bg(theme.surface_hover()))
                        .tooltip(crate::app::theme::title_tooltip(title.clone()))
                        .child(
                            crate::app::theme::ellipsis_line()
                                .flex_1()
                                .min_w_0()
                                .child(title),
                        )
                        .when_some(s.start_page, |el, n| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.material_ink())
                                    .child(n.to_string()),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.read_from_library(&id, page, window, cx)
                        }))
                })),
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
                    has_sections,
                    if !has_sections {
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
        );

    body.into_any_element()
}

fn side_shell(title: &'static str, cx: &mut Context<WorkspaceView>) -> gpui::Div {
    let theme = cx.theme().clone();
    v_flex()
        .w(px(252.))
        .h_full()
        .flex_none()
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
pub(in crate::app) struct OutlineRow {
    pub(in crate::app) title: String,
    pub(in crate::app) page: Option<u32>,
    pub(in crate::app) indent: f32,
    pub(in crate::app) has_children: bool,
    pub(in crate::app) collapsed: bool,
}

/// 「你在这儿」：大纲里最后一个 `page <= current_page` 的条目。
///
/// 条目记的是章节**起始页**，正在读的那页极少正好等于起始页——所以要取「不晚于当前页的
/// 最后一条」，而不是相等匹配（相等匹配几乎永远不高亮任何一行）。
pub(in crate::app) fn outline_active_index(
    rows: &[OutlineRow],
    current_page: u32,
) -> Option<usize> {
    rows.iter()
        .rposition(|row| row.page.is_some_and(|page| page <= current_page))
}

fn outline_rows(pane: &ReaderPane) -> Vec<OutlineRow> {
    // 默认每次现算，再叠上用户亲手点过的条目（覆盖优先）。
    // 默认值不进持久化，所以改规则立刻生效，也不会和旧记录打架。
    let overrides = pane
        .state
        .active_material_id()
        .and_then(|id| pane.state.outline_overrides.get(id))
        .cloned()
        .unwrap_or_default();
    let collapsed = crate::app::collapsed_titles(
        &pane.state.outline,
        Some(pane.state.page_index.saturating_add(1)),
        &overrides,
    );
    let mut rows = Vec::new();
    let mut skip_level: Option<u32> = None;
    for (ix, entry) in pane.state.outline.iter().enumerate() {
        if let Some(level) = skip_level {
            if entry.level > level {
                continue;
            }
            skip_level = None;
        }
        let has_children = pane
            .state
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
