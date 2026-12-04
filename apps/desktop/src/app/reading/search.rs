//! 页级检索与命中跳转，以及网页快照的段落视图。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::super::*;
use crate::app::reader_state::reader_listener;

impl WorkspaceView {
    /// Hybrid search over the **current** material's blocks.
    ///
    /// Scoped on purpose: a hit carries only a page number, so a global search
    /// would show "p.42" for a different book and jump to page 42 of whatever
    /// happens to be open.
    pub(in crate::app) fn run_material_search(&mut self, cx: &mut Context<Self>) {
        let query = self.material_search.read(cx).value().to_string();
        self.active_hit = None;
        // A new query makes the old bands meaningless.
        self.reader.hit_highlight = None;
        if query.trim().is_empty() {
            self.hits.clear();
            cx.notify();
            return;
        }
        let Some(row) = self.reader.active_row(&self.materials) else {
            self.status = "请先选择一份材料".into();
            self.hits.clear();
            cx.notify();
            return;
        };
        let material_id = row.material.id.clone();
        match self.material.search_hits_in(&material_id, &query, 50) {
            Ok(hits) => {
                let mode = hits
                    .first()
                    .map(|h| h.matched_by)
                    .map(|m| match m {
                        ueberneon_material::SearchMode::FullText => "倒排索引",
                        ueberneon_material::SearchMode::Substring => "子串匹配",
                    })
                    .unwrap_or("");
                self.status = if hits.is_empty() {
                    format!("「{}」未命中", query.trim())
                } else {
                    format!("「{}」命中 {} 处（{}）", query.trim(), hits.len(), mode)
                };
                self.hits = hits;
            }
            Err(e) => {
                self.hits.clear();
                self.status = format!("搜索失败: {e}");
            }
        }
        cx.notify();
    }

    /// Jump to the page of a search hit.
    ///
    /// Goes through `open_evidence` rather than poking `page_index` directly:
    /// the hit knows which material it belongs to, and jumping must switch that
    /// too. Setting only the page number is how "search hit in book B" used to
    /// land on page N of book A.
    pub(in crate::app) fn jump_to_hit(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.get(index) else {
            return;
        };
        let Some(page) = hit.page else {
            self.status = "该结果没有页码定位".into();
            cx.notify();
            return;
        };
        let material_id = hit.material_id.clone();
        let chapter = hit
            .section_title
            .clone()
            .unwrap_or_else(|| "（无章节）".into());
        self.active_hit = Some(index);

        // Resolve the hit to the lines it came from *before* opening the page:
        // the block knows its own geometry, the reader does not have to guess.
        let query = self.material_search.read(cx).value().trim().to_string();
        let locator =
            serde_json::from_str::<ueberneon_material::SourceLocator>(&hit.block.locator_json).ok();
        let (highlight, note) = match locator {
            Some(locator) if !locator.lines().is_empty() => {
                let lines = locator.lines();
                let matched = ueberneon_material::matching_lines(lines, &query);
                let rects: Vec<ueberneon_material::Rect> = matched
                    .iter()
                    .filter_map(|ix| lines.get(*ix))
                    .map(|line| line.rect)
                    .collect();
                let note = if rects.is_empty() {
                    // The index matched a block, but not this page's words:
                    // typically an alias, or a hit in another block of the page.
                    Some("本页没有找到原文（可能由别名命中）")
                } else {
                    None
                };
                (
                    Some(HitHighlight {
                        material_id: material_id.clone(),
                        page,
                        rects,
                    }),
                    note,
                )
            }
            _ => (
                None,
                // Materials imported before line geometry existed. We will not
                // search glyphs at paint time to paper over it — the fix is a
                // re-scan, and saying so is more useful than a silent jump.
                Some("该材料没有行级位置信息（重新扫描后可高亮命中）"),
            ),
        };
        self.reader.hit_highlight = highlight;
        self.open_evidence(&material_id, page, cx);
        self.status = match note {
            Some(note) => format!("跳转到第 {page} 页 · {chapter} · {note}"),
            None => format!("跳转到第 {page} 页 · {chapter}"),
        };
        cx.notify();
    }

    pub(in crate::app) fn material_search_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let has_hits = !self.hits.is_empty();

        v_flex()
            .w_full()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(
                        div()
                            .w(px(220.))
                            .child(Input::new(&self.material_search).small()),
                    )
                    .when(has_hits, |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("{} 处命中，点击跳页", self.hits.len())),
                        )
                    }),
            )
            .when(has_hits, |this| {
                this.child(
                    v_flex()
                        .id("hit-list")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .py_1()
                        .children(self.hits.iter().enumerate().map(|(ix, hit)| {
                            let active = self.active_hit == Some(ix);
                            let page = hit
                                .page
                                .map(|p| p.to_string())
                                .unwrap_or_else(|| "?".into());
                            let chapter = hit
                                .section_title
                                .clone()
                                .unwrap_or_else(|| "（无章节）".into());
                            h_flex()
                                .id(("hit", ix))
                                .w_full()
                                .px_3()
                                .py_1()
                                .gap_2()
                                .text_xs()
                                .cursor_pointer()
                                .when(active, |this| this.bg(theme.muted))
                                .child(
                                    div()
                                        .w(px(48.))
                                        .flex_shrink_0()
                                        .text_color(theme.muted_foreground)
                                        .child(format!("p.{page}")),
                                )
                                .child(div().flex_1().overflow_hidden().child(hit.snippet.clone()))
                                .child(
                                    div()
                                        .w(px(120.))
                                        .flex_shrink_0()
                                        .text_color(theme.muted_foreground)
                                        .child(chapter),
                                )
                                .on_click(reader_listener(
                                    self.reader.host.clone(),
                                    cx,
                                    move |this, _, _, cx| {
                                        this.jump_to_hit(ix, cx);
                                    },
                                ))
                        })),
                )
            })
    }

    /// The reader: a small stack of pages you can drag-select across.
    /// 网页快照的阅读视图：按原文顺序列段落，段号在左。
    ///
    /// 这是**派生文本**，不是排版还原（`HtmlParser` 只留文字与段落顺序）。
    /// 原件永远是权威：`materials/originals/<id>/original.html`。
    pub(in crate::app) fn snapshot_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(material_id) = self.reader.active_material_id().map(str::to_string) else {
            return div().into_any_element();
        };
        let title = self
            .reader
            .active_title()
            .map(str::to_string)
            .unwrap_or_default();
        if self.reader.snapshot_blocks_material.as_deref() != Some(material_id.as_str()) {
            self.reader.snapshot_blocks = self.material.blocks(&material_id).unwrap_or_default();
            self.reader.snapshot_blocks_material = Some(material_id.clone());
        }

        let mut list = v_flex().w_full().px_4().py_3().gap_1();
        if self.reader.snapshot_blocks.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(theme.warning)
                    .child("这份快照没有解析到正文：页面可能需要登录，或由脚本渲染。"),
            );
        }
        for block in &self.reader.snapshot_blocks {
            let text = block.content.clone().unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            let is_heading = block.block_type == "heading";
            let block_id = block.id.clone();
            let focused = self.reader.snapshot_focus.as_deref() == Some(block.id.as_str());
            list = list.child(
                h_flex()
                    .id(SharedString::from(format!("snapshot-block-{block_id}")))
                    .w_full()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded(px(4.))
                    .items_start()
                    .when(focused, |this| this.bg(theme.selection_fill()))
                    .on_click(reader_listener(
                        self.reader.host.clone(),
                        cx,
                        move |this, _, _, cx| {
                            this.reader.snapshot_focus = Some(block_id.clone());
                            cx.notify();
                        },
                    ))
                    .child(
                        div()
                            .w(px(28.))
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{}", block.block_order + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_sm()
                            .when(is_heading, |this| this.font_semibold())
                            .child(text),
                    ),
            );
        }

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(div().text_xs().font_semibold().child(title))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("快照正文（派生文本，不含排版）"),
                    ),
            )
            .child(
                div()
                    .id("snapshot-blocks")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(list),
            )
            .into_any_element()
    }
}
