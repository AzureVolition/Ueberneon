//! 选区与选区动作：拖动选区、复制、识别公式、翻译、按选区搜概念。
//!
//! 选区本身与它的动作挂在 `ReaderPane` 上；翻译与"按选区搜概念"要用宿主的
//! 模型配置与知识服务，它们是**宿主的动作**，面板只把选中的字交出去。

use super::super::*;
use crate::app::reader_pane::ReaderPane;

/// `to` 相对 `from` 跨了几页（带符号）。
fn page_delta(from: u32, to: u32) -> i64 {
    to as i64 - from as i64
}

impl ReaderPane {
    pub(in crate::app) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.state.selection = None;
        self.state.sel_anchor = None;
        self.state.sel_layer = None;
        self.state.sel_dragging = false;
        self.state.selection_text.clear();
        self.state.formula_latex = None;
        cx.notify();
    }

    /// 在页内像素点按下。
    ///
    /// * `click_count == 1`：选**最小单位**——拉丁文一个词、中文一个字。
    /// * `click_count >= 2`：选**一句**。
    /// * `shift`：从锚点扩展到点击处，不改粒度。
    ///
    /// 命中拿不到（页边、图里、空白）就清掉旧选区——以前是"什么也不做"，
    /// 于是上一次选的词一直亮着，看起来像"点空白没反应"。
    pub(in crate::app) fn begin_selection(
        &mut self,
        page: u32,
        x: f32,
        y: f32,
        shift: bool,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(rendered) = self.state.reader_pages.iter().find(|p| p.index == page) else {
            return;
        };
        let Some(hit) = reader::hit_test(rendered, x, y) else {
            self.clear_selection(cx);
            return;
        };
        // 锚点落在哪一层，这次选区就属于哪一层。跨层不是"选多了"，
        // 是另一份文本（正文 / 小字 / 页眉页脚）。
        let layer = reader::layer_of(rendered, hit);

        // Shift：从已有锚点延伸到点击处（粒度仍是最小单位）。
        // 与拖动同一道判据：目标行不在锚点那一层就**不动**（冻结），也不换成新选区。
        if shift {
            match (self.state.sel_anchor, self.state.sel_layer) {
                (Some(anchor), Some(active)) if active == layer => {
                    let (unit_start, unit_end) = reader::unit_span(rendered, hit);
                    let candidate = if hit >= anchor { unit_end } else { unit_start };
                    self.state.selection = Some(Selection::new(anchor, candidate, layer));
                    self.state.sel_dragging = true;
                    self.update_selection_text();
                    cx.notify();
                    return;
                }
                // 层不同：保持原选区（旧世界同一道判据，`reader_panel.rs`）。
                (Some(_), Some(_)) => return,
                // 没有锚点（此前没选过东西）：与普通按下一致。
                _ => {}
            }
        }

        // 三击 = 整段；这一栏没有段落证据时退回"句"（宁可选少，不把公式行
        // 当段落边界）。两击 = 句。多击之后不跟着鼠标拖动（浏览器同理），
        // 要扩展就用 Shift。
        if click_count >= 2 {
            let paragraph = if click_count >= 3 {
                reader::paragraph_span(&self.state.reader_pages, hit, layer)
            } else {
                None
            };
            let selection = paragraph
                .unwrap_or_else(|| reader::sentence_span(&self.state.reader_pages, hit, layer));
            self.state.sel_anchor = Some(selection.start);
            self.state.sel_layer = Some(layer);
            self.state.selection = Some(selection);
            self.state.sel_dragging = false;
            self.update_selection_text();
            cx.notify();
            return;
        }

        let (start, end) = reader::unit_span(rendered, hit);
        self.state.sel_anchor = Some(start);
        self.state.sel_layer = Some(layer);
        self.state.selection = Some(Selection { start, end, layer });
        self.state.sel_dragging = true;
        self.update_selection_text();
        cx.notify();
    }

    /// 拖到页内像素点：按最小单位（词/字）扩展，锚点在前面取单位末尾，
    /// 在后面取单位开头——拖出来的永远是完整的单位，不会切半个词。
    ///
    /// **跨层冻结**：指针落到别的层（脚注、页眉页脚）上时，这次移动丢弃，
    /// 选区保持原值。正文与小字是两类内容，不混在同一次选区里（用户 2026-12-03）。
    /// 指针继续走到下一页的正文时，层又匹配，选区接着长。
    pub(in crate::app) fn extend_selection(
        &mut self,
        page: u32,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        if !self.state.sel_dragging {
            return;
        }
        let Some(anchor) = self.state.sel_anchor else {
            return;
        };
        let Some(layer) = self.state.sel_layer else {
            return;
        };
        let Some(rendered) = self.state.reader_pages.iter().find(|p| p.index == page) else {
            return;
        };
        let Some(hit) = reader::hit_test(rendered, x, y) else {
            return;
        };
        if reader::layer_of(rendered, hit) != layer {
            return;
        }
        let (unit_start, unit_end) = reader::unit_span(rendered, hit);
        let candidate = if hit >= anchor { unit_end } else { unit_start };
        // 跨页最多 1 页（D7）：指针跑到更远的页上时，端点夹到相邻页的对应端，
        // 而不是悄悄选过两页——停在哪儿要让用户看得见。
        let candidate = match page_delta(anchor.page, candidate.page) {
            d if d > 1 => self
                .state
                .reader_pages
                .iter()
                .find(|p| p.index == anchor.page + 1)
                // 向下拖：夹到下一页**末尾**。
                .and_then(|p| reader::layer_edge(p, layer, reader::LayerEdge::Last)),
            d if d < -1 => self
                .state
                .reader_pages
                .iter()
                .find(|p| p.index + 1 == anchor.page)
                // 向上拖：夹到上一页**开头**。
                .and_then(|p| reader::layer_edge(p, layer, reader::LayerEdge::First)),
            _ => Some(candidate),
        };
        let Some(candidate) = candidate else {
            return;
        };
        self.state.selection = Some(Selection::new(anchor, candidate, layer));
        self.update_selection_text();
        cx.notify();
    }

    pub(in crate::app) fn finish_selection(&mut self, cx: &mut Context<Self>) {
        // **锚点要留着**：它是 Shift+点的起点。以前这里连锚点一起清了，
        // 于是"单击一个词 → Shift+点另一个词"没有锚点可用，只能重新选一个词。
        self.state.sel_dragging = false;
        if self.state.selection_text.is_empty() {
            self.state.selection = None;
        }
        cx.notify();
    }

    pub(in crate::app) fn update_selection_text(&mut self) {
        self.state.selection_text = match self.state.selection {
            Some(selection) => reader::selected_text(&selection, &self.state.reader_pages),
            None => String::new(),
        };
    }

    /// Copy the current selection to the system clipboard.
    pub(in crate::app) fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if self.state.selection_text.is_empty() {
            self.set_status("先拖选一段文字", cx);
            return;
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            self.state.selection_text.clone(),
        ));
        self.set_status(
            format!("已复制 {} 字", self.state.selection_text.chars().count()),
            cx,
        );
    }

    /// Recognise the current selection as a formula (UniMERNet → LaTeX).
    ///
    /// Blocking ONNX inference runs on GPUI's background executor; the UI stays
    /// responsive and the result lands in `formula_latex`.
    pub(in crate::app) fn recognize_formula(&mut self, cx: &mut Context<Self>) {
        if self.state.recognizing {
            return;
        }
        let Some(selection) = self.state.selection else {
            self.set_status("先拖选公式", cx);
            return;
        };

        // OCR the page that holds the selection's start.
        let Some(page) = self
            .state
            .reader_pages
            .iter()
            .find(|p| p.index == selection.start.page)
        else {
            self.set_status("找不到对应页面", cx);
            return;
        };

        // Selection may span pages; OCR only makes sense on one page's crop.
        let cropped = reader::crop_selection_png(page, &selection, 6.0);
        let Some((png, width, height)) = cropped else {
            self.set_status("选区太小，无法识别", cx);
            return;
        };

        let backends = ueberneon_ocr::discover_models();
        if backends.is_empty() {
            self.set_status(
                "未安装公式模型：把 UniMERNet 模型包放到 ~/.ueberneon/formula-models/",
                cx,
            );
            return;
        }

        self.state.recognizing = true;
        self.state.formula_latex = None;
        self.set_status(format!("正在识别公式（{}×{}）…", width, height), cx);
        cx.notify();

        self.state.ocr_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let backend = ueberneon_ocr::backend_arc()
                        .map_err(|e| anyhow::anyhow!("公式模型加载失败: {e}"))?;
                    let image = image::load_from_memory(&png)
                        .map_err(|e| anyhow::anyhow!("解码选区图像失败: {e}"))?;
                    let rgba = image.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let raw = backend
                        .recognize_rgba(rgba.as_raw(), w, h)
                        .map_err(|e| anyhow::anyhow!("识别失败: {e}"))?;
                    Ok::<String, anyhow::Error>(ueberneon_ocr::cleanup_latex(&raw))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.state.recognizing = false;
                match result {
                    Ok(latex) if !latex.trim().is_empty() => {
                        this.state.formula_latex = Some(latex);
                        this.set_status("公式已识别，可复制 LaTeX", cx);
                    }
                    Ok(_) => this.set_status("模型没有返回内容", cx),
                    Err(e) => this.set_status(format!("{e}"), cx),
                }
                cx.notify();
            });
        }));
    }
}

impl WorkspaceView {
    /// 翻译选区：用「任务路由」里配的翻译模型（fast 优先，缺则 advanced）。
    ///
    /// 这是**宿主的动作**：读哪一档模型、有没有配，都是宿主的配置；面板只提供
    /// "选中了哪段字"（`Excerpt` 之外的第二件事：翻译要的是原文，不是引用）。
    /// 结果就地显示在选区条下方（不做覆盖层）：用户刚选完就在看结果，少一次关闭动作。
    pub(crate) fn translate_selection(&mut self, cx: &mut Context<Self>) {
        let source = self
            .reader_pane
            .read(cx)
            .state
            .selection_text
            .trim()
            .to_string();
        if source.is_empty() {
            self.status = "先拖选一段文字".into();
            cx.notify();
            return;
        }

        let loaded = model::load_at(self.llm_path.as_deref());
        self.llm_fast = loaded.fast.clone();
        self.llm_advanced = loaded.advanced.clone();
        let resolution = model::resolve_translation(&loaded.read, &model::EnvView::from_process());
        let Some(config) = resolution.config.clone() else {
            // 没配翻译模型要如实说，而不是静默什么也不做。
            let reason = resolution.describe();
            self.status = reason.clone();
            self.llm_result = Some(Err(reason));
            cx.notify();
            return;
        };

        // 目标语言：按中文字符占比猜一次，用户可以在结果里改回来。
        let han = source
            .chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
            .count();
        let target = if han * 2 >= source.chars().count() {
            "English"
        } else {
            "中文"
        };
        let max_tokens = (source.chars().count() as u32 * 2).clamp(64, 1024);
        let prompt = format!(
            "把下面这段内容翻译成{target}。保持公式、术语与编号不变，只输出译文，不要解释。\n\n{source}"
        );

        {
            let mut pane = self.reader_pane.as_mut(cx);
            pane.state.translating = true;
            pane.state.translation = None;
        }
        self.status = format!("正在翻译（{target}）…");
        cx.notify();

        let target_label = target.to_string();
        self.reader_pane.clone().update(cx, |pane, cx| {
            pane.state.translate_task = Some(cx.spawn(async move |pane, cx| {
                let result = cx
                    .background_spawn(async move {
                        run_with_llm(config, |provider| async move {
                            let request = llm::Request {
                                messages: vec![llm::Message {
                                    role: llm::Role::User,
                                    content: Some(prompt),
                                    ..Default::default()
                                }],
                                tools: Vec::new(),
                                temperature: 0.0,
                                max_tokens,
                            };
                            let stream = provider
                                .stream(&request)
                                .await
                                .map_err(|e| anyhow::anyhow!("模型请求失败: {e}"))?;
                            let report = model::probe_text(stream)
                                .await
                                .map_err(anyhow::Error::msg)?;
                            Ok::<String, anyhow::Error>(report.text)
                        })
                    })
                    .await;
                let _ = pane.update(cx, |pane, cx| {
                    pane.state.translating = false;
                    match result {
                        Ok(text) => {
                            pane.state.translation = Some(Translation {
                                source,
                                target: target_label.clone(),
                                text,
                            });
                            pane.set_status(format!("已翻译成{target_label}"), cx);
                        }
                        Err(e) => pane.record_failure("翻译", e.to_string(), cx),
                    }
                    cx.notify();
                });
            }));
        });
    }

    /// 用选区第一行去知识空间搜概念。找不到就如实说找不到，不假装跳转成功。
    ///
    /// 同样是宿主的动作：搜索框、结果列表、跳页都在知识页上。
    pub(crate) fn lookup_selection_in_knowledge(
        &mut self,
        selection: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query: String = selection
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(24)
            .collect();
        if query.is_empty() {
            self.status = "先拖选一段文字".into();
            cx.notify();
            return;
        }
        self.search
            .update(cx, |state, cx| state.set_value(&query, window, cx));
        self.reload(window, cx);
        self.go_to(WorkspacePage::Knowledge, window, cx);
        self.status = if self.rows.is_empty() {
            format!("没有找到与「{query}」相关的概念")
        } else {
            format!("按选区搜索：{query}（{} 个结果）", self.rows.len())
        };
        cx.notify();
    }
}

impl ReaderPane {
    /// 菜单刚开出来的这段时间不响应“关掉”。
    ///
    /// 触摸板两指轻点右键时，同一串事件里可能补一个左键按下（会打到挡板上），
    /// 或者带出几像素的滚动。没有这道门，菜单会“从指针右下出来、瞬间消失”。
    const MENU_GRACE: std::time::Duration = std::time::Duration::from_millis(150);

    /// 滚动要真的动了这么多像素，才算“用户在滚”，才收菜单。
    const MENU_SCROLL_CLOSE_PX: f32 = 24.0;

    /// 右键：没有选区就把指针所在的那一行选上，然后在指针处唤出操作栏。
    ///
    /// 「先拖选再右键」是两次动作；读的时候想抄一行，右键一次就够。
    pub(in crate::app) fn open_selection_menu(
        &mut self,
        page_index: u32,
        x: f32,
        y: f32,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.state.selection_text.trim().is_empty() {
            self.select_line_at(page_index, x, y, cx);
        }
        self.state.selection_menu = Some(at);
        self.state.selection_menu_scroll = 0.0;
        self.state.selection_menu_opened_at = Some(std::time::Instant::now());
        if menu_trace_enabled() {
            eprintln!(
                "[menu] open at ({:.0}, {:.0})",
                at.x.as_f32(),
                at.y.as_f32()
            );
        }
        cx.notify();
    }

    pub(in crate::app) fn close_selection_menu(&mut self, cx: &mut Context<Self>) {
        if self.state.selection_menu.take().is_some() {
            if menu_trace_enabled() {
                eprintln!("[menu] close: explicit");
            }
            self.state.selection_menu_scroll = 0.0;
            self.state.selection_menu_opened_at = None;
            cx.notify();
        }
    }

    /// 点挡板收起菜单。刚开出来的那一瞬间不响应（见 `MENU_GRACE`）。
    pub(in crate::app) fn close_selection_menu_from_backdrop(&mut self, cx: &mut Context<Self>) {
        if self.menu_is_fresh() {
            if menu_trace_enabled() {
                eprintln!("[menu] ignore backdrop click: still in grace period");
            }
            return;
        }
        if menu_trace_enabled() && self.state.selection_menu.is_some() {
            eprintln!("[menu] close: backdrop click");
        }
        self.close_selection_menu(cx);
    }

    /// 滚动了：把这一帧的滚动量**累加**起来，累计超过 `MENU_SCROLL_CLOSE_PX` 才收菜单。
    ///
    /// 以前是“来一个 scroll 事件就收”。触摸板两指右键会带出几像素的抖动，
    /// 于是菜单刚画出来就被自己关掉（用户报的“瞬间消失”）。
    ///
    /// 累加的是事件里的 delta，不是 `reader_scroll.offset()` 的差值——
    /// 那个偏移在虚拟列表下是内容坐标系里的数，实测能读到 -431151 这种值
    /// （单页材料也一样），拿它当基准是不可靠的。
    pub(in crate::app) fn close_selection_menu_on_scroll(
        &mut self,
        event: &gpui::ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        if self.state.selection_menu.is_none() {
            return;
        }
        self.state.selection_menu_scroll += scroll_amount(event);
        let close = scroll_worth_closing(self.state.selection_menu_scroll, self.menu_is_fresh());
        if menu_trace_enabled() {
            eprintln!(
                "[menu] scroll accumulated={:.1} close={close} phase={:?}",
                self.state.selection_menu_scroll, event.touch_phase
            );
        }
        if close {
            self.close_selection_menu(cx);
        }
    }

    fn menu_is_fresh(&self) -> bool {
        self.state
            .selection_menu_opened_at
            .is_some_and(|at| at.elapsed() < Self::MENU_GRACE)
    }
}

/// 这一帧滚了多少像素（取两个方向里大的那个）。
fn scroll_amount(event: &gpui::ScrollEvent) -> f32 {
    let delta = event.delta.pixel_delta(gpui::px(16.));
    delta.x.as_f32().abs().max(delta.y.as_f32().abs())
}

/// 累计滚动量够不够收菜单。刚开出来的宽限期内一律不收。
fn scroll_worth_closing(accumulated: f32, fresh: bool) -> bool {
    !fresh && accumulated >= ReaderPane::MENU_SCROLL_CLOSE_PX
}

/// `PKOS_MENU_TRACE=1` 时打印菜单开合的原因（排查“瞬间消失”这类问题用）。
fn menu_trace_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PKOS_MENU_TRACE").is_some())
}

impl ReaderPane {
    /// 把指针所在的那一行整行选中。
    ///
    /// 行与词都来自同一份排版几何（`layout`），所以"选中的就是看到的那一行"；
    /// 点在空白处什么也不做——编造一个选区比不响应更糟。
    pub(in crate::app) fn select_line_at(
        &mut self,
        page_index: u32,
        x: f32,
        y: f32,
        _cx: &mut Context<Self>,
    ) {
        let Some(page) = self
            .state
            .reader_pages
            .iter()
            .find(|p| p.index == page_index)
        else {
            return;
        };
        let Some(hit) = crate::reader::hit_test(page, x, y) else {
            return;
        };
        let words = crate::reader::line_word_count(page, hit);
        self.state.selection = Some(Selection {
            start: Pos {
                word: 0,
                ch: 0,
                ..hit
            },
            end: Pos {
                word: words,
                ch: 0,
                ..hit
            },
            layer: crate::reader::layer_of(page, hit),
        });
        self.update_selection_text();
    }
}

#[cfg(test)]
mod tests {
    use super::{scroll_amount, scroll_worth_closing};

    fn scroll(dx: f32, dy: f32) -> gpui::ScrollEvent {
        gpui::ScrollEvent {
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(dx), gpui::px(dy))),
            ..Default::default()
        }
    }

    /// 触摸板两指右键带出的几像素抖动不算滚。
    #[test]
    fn a_few_pixels_of_jitter_do_not_close_the_menu() {
        assert_eq!(scroll_amount(&scroll(0.0, 5.0)), 5.0, "取绝对值");
        assert!(!scroll_worth_closing(5.0, false));
        assert!(!scroll_worth_closing(23.0, false));
    }

    /// 零输入（布局回正）累加不起来，所以关不掉菜单。
    #[test]
    fn a_layout_correction_alone_does_not_close_the_menu() {
        assert_eq!(scroll_amount(&scroll(0.0, 0.0)), 0.0);
        assert!(!scroll_worth_closing(0.0, false));
    }

    /// 真的滚起来了：累计够一个轮齿就收。
    #[test]
    fn a_real_scroll_closes_the_menu() {
        assert!(scroll_worth_closing(24.0, false));
        assert!(scroll_worth_closing(120.0, false));
    }

    /// 宽限期内累积再多也不收：那几毫秒里的事件都不是用户在滚。
    #[test]
    fn the_grace_period_wins_over_accumulated_scroll() {
        assert!(!scroll_worth_closing(500.0, true));
    }
}
