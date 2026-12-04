//! 页级检索与命中跳转，以及网页快照的段落视图。
//!
//! 检索属于**这一份阅读**：输入框、命中列表、当前高亮都在面板上，所以两个宿主
//! 各有各的检索，谁也不覆盖谁。

use super::super::*;
use crate::app::reader_pane::{HitJump, ReaderPane};

impl ReaderPane {
    /// Hybrid search over the **current** material's blocks.
    ///
    /// Scoped on purpose: a hit carries only a page number, so a global search
    /// would show "p.42" for a different book and jump to page 42 of whatever
    /// happens to be open.
    /// 返回状态栏该说的那句话。**不自己写状态栏**：面板的方法也可能被宿主直接调
    /// （那时宿主正被借用，回调它就会重入），谁调谁负责把那句话放到界面上。
    pub(in crate::app) fn run_material_search(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let query = self.material_search.read(cx).value().to_string();
        self.active_hit = None;
        // A new query makes the old bands meaningless.
        self.state.hit_highlight = None;
        if query.trim().is_empty() {
            self.hits.clear();
            cx.notify();
            return None;
        }
        let Some(material_id) = self.state.active_material_id().map(str::to_string) else {
            self.hits.clear();
            cx.notify();
            return Some("请先选择一份材料".into());
        };
        if !self.library.contains_key(&material_id) {
            self.hits.clear();
            cx.notify();
            return Some("请先选择一份材料".into());
        }
        let status = match self.state.svc.search_hits_in(&material_id, &query, 50) {
            Ok(hits) => {
                let mode = hits
                    .first()
                    .map(|h| h.matched_by)
                    .map(|m| match m {
                        ueberneon_material::SearchMode::FullText => "倒排索引",
                        ueberneon_material::SearchMode::Substring => "子串匹配",
                    })
                    .unwrap_or("");
                let status = if hits.is_empty() {
                    format!("「{}」未命中", query.trim())
                } else {
                    format!("「{}」命中 {} 处（{}）", query.trim(), hits.len(), mode)
                };
                self.hits = hits;
                status
            }
            Err(e) => {
                self.hits.clear();
                format!("搜索失败: {e}")
            }
        };
        cx.notify();
        Some(status)
    }

    /// Jump to the page of a search hit.
    ///
    /// Goes through `open_evidence` rather than poking `page_index` directly:
    /// the hit knows which material it belongs to, and jumping must switch that
    /// too. Setting only the page number is how "search hit in book B" used to
    /// land on page N of book A.
    /// 点到一条命中：同一本就地跳，另一本就请宿主去开。
    ///
    /// 两条路都由**调用方**落地：面板只报告"发生了什么"，因为开另一本属于宿主
    /// （材料库选中项、文档页签、对话收起），而面板不能回调宿主。
    pub(in crate::app) fn jump_to_hit(&mut self, index: usize, cx: &mut Context<Self>) -> HitJump {
        let Some(hit) = self.hits.get(index) else {
            return HitJump::Done(None);
        };
        let Some(page) = hit.page else {
            return HitJump::Done(Some("该结果没有页码定位".into()));
        };
        let same_book = self.state.active_material_id() == Some(hit.material_id.as_str());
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
        let status = match note {
            Some(note) => format!("跳转到第 {page} 页 · {chapter} · {note}"),
            None => format!("跳转到第 {page} 页 · {chapter}"),
        };
        self.state.hit_highlight = highlight;
        if same_book {
            if let Some(why) = self.jump_to_page(page.saturating_sub(1), cx) {
                return HitJump::Done(Some(why.to_string()));
            }
            cx.notify();
            return HitJump::Done(Some(status));
        }
        HitJump::OpenMaterial {
            material_id,
            page,
            status,
        }
    }

    pub(in crate::app) fn material_search_bar(&self, cx: &mut Context<Self>) -> AnyElement {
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
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let outcome = this.jump_to_hit(ix, cx);
                                    outcome.apply(this, cx);
                                }))
                        })),
                )
            })
            .into_any_element()
    }

    /// The reader: a small stack of pages you can drag-select across.
    /// 网页快照的阅读视图：按原文顺序列段落，段号在左。
    ///
    /// 这是**派生文本**，不是排版还原（`HtmlParser` 只留文字与段落顺序）。
    /// 原件永远是权威：`materials/originals/<id>/original.html`。
    pub(in crate::app) fn snapshot_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(material_id) = self.state.active_material_id().map(str::to_string) else {
            return div().into_any_element();
        };
        let title = self
            .state
            .active_title()
            .map(str::to_string)
            .unwrap_or_default();
        if self.state.snapshot_blocks_material.as_deref() != Some(material_id.as_str()) {
            self.state.snapshot_blocks = self.state.svc.blocks(&material_id).unwrap_or_default();
            self.state.snapshot_blocks_material = Some(material_id.clone());
        }

        let mut list = v_flex().w_full().px_4().py_3().gap_1();
        if self.state.snapshot_blocks.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(theme.warning)
                    .child("这份快照没有解析到正文：页面可能需要登录，或由脚本渲染。"),
            );
        }
        for block in &self.state.snapshot_blocks {
            let text = block.content.clone().unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            let is_heading = block.block_type == "heading";
            let block_id = block.id.clone();
            let focused = self.state.snapshot_focus.as_deref() == Some(block.id.as_str());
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.snapshot_focus = Some(block_id.clone());
                        cx.notify();
                    }))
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
