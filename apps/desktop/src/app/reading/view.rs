//! 阅读正文的渲染：连续滚动的页槽、页面位图与高亮、选区条。
//!
//! 子模块能访问 `WorkspaceView` 的私有字段（可见性范围是定义模块及其后代），
//! 所以这里只换文件、不换数据归属。

use super::super::*;
use super::geometry::*;

impl WorkspaceView {
    pub(in crate::app) fn material_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();

        // 怎么读由一个收口点决定（`MaterialService::viewer_kind`）：
        // 这里不再自己判 `material_type`，加新类型只要注册一个 viewer。
        let viewer = self
            .current_material
            .and_then(|ix| self.materials.get(ix))
            .and_then(|row| self.material.viewer_kind(&row.material.material_type));
        match viewer {
            Some(ueberneon_material::ViewerKind::Text) => return self.snapshot_view(cx),
            Some(ueberneon_material::ViewerKind::Paged) => {}
            None => {
                // 没有能读它的实现：如实说，并给逃生口（AGENTS.md §2.2）。
                let title = self
                    .current_material
                    .and_then(|ix| self.materials.get(ix))
                    .map(|row| row.material.title.clone())
                    .unwrap_or_default();
                let kind = self
                    .current_material
                    .and_then(|ix| self.materials.get(ix))
                    .map(|row| row.material.material_type.clone())
                    .unwrap_or_default();
                return v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .child(format!("《{title}》暂时不能在这里读")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "类型 \"{kind}\" 还没有阅读实现。原件仍在本地，可以用外部程序打开。"
                            )),
                    )
                    .into_any_element();
            }
        }

        if let Some(err) = &self.pdf_error {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .child(div().text_sm().child("材料渲染失败"))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(err.clone()),
                )
                .into_any_element();
        }

        if self.current_material.is_none() {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(materials_hint(!self.materials.is_empty())),
                )
                .into_any_element();
        }

        let zoom = self.reader_zoom;
        let total = self.reader_metrics.len();
        if total == 0 {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_sm().text_color(theme.muted_foreground).child(
                    if self.page_loading {
                        "正在读取页面尺寸…"
                    } else {
                        "这份材料还没有可显示的页面。"
                    },
                ))
                .into_any_element();
        }

        // 阅读区宽度要等第一帧布局完成才知道；先用一个合理回退值，
        // 量到真实宽度后重绘一次。VirtualList 的 item 宽度必须提前给定。
        let measured = self.reader_scroll.bounds().size.width;
        // 量到真实宽度就把「还没量到」的标志清掉：窗口改小再改大、或面板折叠再展开时，
        // 中间会有帧量到 0，标志位一旦永久置真就再也不会补一次重绘了。
        if measured > px(10.) {
            self.reader_width_pending = false;
        } else if !self.reader_width_pending {
            self.reader_width_pending = true;
            cx.spawn(async move |this, cx| {
                cx.background_spawn(async {}).await;
                let _ = this.update(cx, |_this, cx| {
                    // 只补一次重绘；量不到宽度就一直用回退值，避免无限重绘。
                    cx.notify();
                });
            })
            .detach();
        }
        let width = if measured > px(10.) {
            measured
        } else {
            px(760.)
        };

        // 可视页范围只从滚动偏移与上一帧视口高度算——**不问虚拟列表这一帧画了哪些项**。
        // 布局 pass 会先用单元素区间 `0..1` 问尺寸（gpui-base `virtual_list.rs:459`、`:325`），
        // 拿那个当可视范围就会把页码写成 1、把 reader_pages 换成第 1–2 页，正在看的页成灰块。
        //
        // 视口高度为 0（还没布局）时什么都不判：没有布局就没有可视范围。
        let viewport_h = self.reader_scroll.bounds().size.height;
        if viewport_h > px(0.) {
            let offset = (-self.reader_scroll.offset().y).max(px(0.)).as_f32();
            let (first, last) =
                visible_pages(&self.reader_metrics, offset, viewport_h.as_f32(), zoom);
            self.sync_visible_pages(first, last, cx);
        }

        // item 高度 = 页面高度 + 页间距；宽度取阅读区宽度，页面在 item 内居中。
        //
        // **不要每帧重建**：5405 页就是 40KB 分配 + 虚拟列表里 40KB 深比较，一秒 60 次。
        // 只在 (页数, 阅读区宽度, 缩放) 变了才重算——这三样决定全部条目。
        let sizes_key = (total, width.as_f32().to_bits(), zoom.to_bits());
        let sizes: std::rc::Rc<Vec<gpui_kit::Size<gpui_kit::Pixels>>> =
            match &self.reader_item_sizes {
                Some((key, sizes)) if *key == sizes_key => sizes.clone(),
                _ => {
                    let sizes = std::rc::Rc::new(
                        (0..total)
                            .map(|index| {
                                gpui_kit::size(
                                    width,
                                    px(self.reader_metrics[index].1 * zoom + READER_PAGE_GAP),
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    self.reader_item_sizes = Some((sizes_key, sizes.clone()));
                    sizes
                }
            };

        let list = gpui_kit::component::v_virtual_list(
            cx.entity(),
            "reader-pages",
            sizes,
            // 只画，不发状态：页码与加载范围已在上面算完了。
            // 这里写任何状态都会被 `measure_item` 的假范围污染。
            move |this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|index| this.reader_page_slot(index, cx))
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&self.reader_scroll)
        .w_full()
        .h_full();

        v_flex()
            .size_full()
            .child(self.selection_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .relative()
                    .child(list)
                    // 连续滚动时页面范围不变也在滚：记一笔，停手 700ms 后再落库。
                    // 监听挂在容器上，滚轮事件照样能到达。
                    .on_scroll(cx.listener(|this, _event: &gpui::ScrollEvent, _, cx| {
                        // 一滚就收起右键栏：它是“针对刚才那一行”的，滚远了就没有意义，
                        // 而浮在页面上会盖住新位置的字。旧世界同样在滚动时关掉（`close_action_bar`）。
                        this.close_selection_menu(cx);
                        this.schedule_progress_write(cx);
                    })),
            )
            .into_any_element()
    }

    /// VirtualList 的一项：固定高度、页面水平居中。
    pub(in crate::app) fn reader_page_slot(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let zoom = self.reader_zoom;
        let Some((w_pt, h_pt)) = self.reader_metrics.get(index).copied() else {
            return div().into_any_element();
        };
        let page_h = h_pt * zoom;
        let child = if let Some(page) = self.reader_pages.iter().find(|p| p.index == index as u32) {
            self.page_element(page, cx)
        } else {
            div()
                .w(px(w_pt * zoom))
                .h(px(page_h))
                .flex_none()
                .rounded(px(2.))
                .bg(theme.muted)
                .into_any_element()
        };
        div()
            .w_full()
            .h(px(page_h + READER_PAGE_GAP))
            .flex_none()
            .flex()
            .justify_center()
            .items_start()
            .child(child)
            .into_any_element()
    }

    /// Selection toolbar: what is selected, and what you can do with it.
    pub(in crate::app) fn selection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let count = self.selection_text.chars().count();
        // 扫描页没有文字层：选中和引用都会失效，必须说清楚原因与现状。
        let scanned_page = self
            .reader_pages
            .iter()
            .find(|p| p.index == self.page_index)
            .is_some_and(|p| p.chars.is_empty());

        h_flex()
            .w_full()
            .px_3()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(if count == 0 {
                        "拖动可跨页选择文字".to_string()
                    } else {
                        format!("已选 {count} 字：{}", truncate(&self.selection_text, 60))
                    }),
            )
            .when(scanned_page, |this| {
                this.child(div().text_color(theme.warning).child(
                    "本页没有文字层（扫描页），无法选中或引用；页面 OCR 未配置或未识别出文字。",
                ))
            })
            .when_some(self.formula_latex.clone(), |this, latex| {
                this.child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_color(theme.foreground)
                                .child(format!("LaTeX: {}", truncate(&latex, 80))),
                        )
                        .child(Button::new("copy-latex").xsmall().label("复制").on_click(
                            cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    latex.clone(),
                                ));
                                this.status = "已复制 LaTeX".into();
                                cx.notify();
                            }),
                        )),
                )
            })
            .when_some(self.translation.clone(), |this, translation| {
                this.child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .py_1()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().text_color(theme.muted_foreground).child(format!(
                                    "译文（{}） · 原文 {} 字",
                                    translation.target,
                                    translation.source.chars().count()
                                )))
                                .child(
                                    Button::new("copy-translation")
                                        .xsmall()
                                        .label("复制")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                this.translation
                                                    .as_ref()
                                                    .map(|t| t.text.clone())
                                                    .unwrap_or_default(),
                                            ));
                                            this.status = "已复制译文".into();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("close-translation")
                                        .xsmall()
                                        .outline()
                                        .label("关闭")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.translation = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .text_color(theme.foreground)
                                .child(truncate(&translation.text, 400)),
                        ),
                )
            })
            .when(count > 0, |this| {
                this.child(div().ml_auto())
                    .child(
                        Button::new("copy-selection")
                            .small()
                            .label("复制")
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selection(cx))),
                    )
                    .when(reader::looks_like_formula(&self.selection_text), |this| {
                        this.child(
                            Button::new("formula-ocr")
                                .small()
                                .label(if self.recognizing {
                                    "识别中…"
                                } else {
                                    "识别公式"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.recognize_formula(cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("translate-selection")
                            .small()
                            .outline()
                            .label(if self.translating {
                                "翻译中…"
                            } else {
                                "翻译"
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.translate_selection(cx))),
                    )
                    .child(
                        Button::new("lookup-selection")
                            .small()
                            .outline()
                            .label("在知识中查找")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.lookup_selection_in_knowledge(window, cx)
                            })),
                    )
                    .child(
                        Button::new("clear-selection")
                            .small()
                            .label("清除")
                            .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
                    )
            })
    }

    /// One page: bitmap plus a selection overlay that also owns the mouse.
    pub(in crate::app) fn page_element(
        &self,
        page: &reader::RenderedPage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let index = page.index;
        let width = page.width;
        let height = page.height;
        let image = page.image_source();

        // Selection geometry for this page, computed once per render.
        let rects: Vec<(f32, f32, f32, f32)> = match &self.selection {
            Some(selection) => reader::selection_rects(page, selection),
            None => Vec::new(),
        };
        let highlight = theme.selection;

        // Search-hit bands sit *under* the selection: while dragging, the
        // selection must stay the thing you see.
        let hit_rects: Vec<(f32, f32, f32, f32)> = match &self.hit_highlight {
            Some(hit) if hit.page == index + 1 => {
                let current = self
                    .current_material
                    .and_then(|ix| self.materials.get(ix))
                    .map(|row| row.material.id.as_str());
                if current == Some(hit.material_id.as_str()) {
                    let scale = page.scale;
                    hit.rects
                        .iter()
                        .map(|rect| {
                            (
                                rect.x * scale,
                                rect.y * scale,
                                rect.width * scale,
                                rect.height * scale,
                            )
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        let hit_color = theme.yellow.opacity(0.35);

        // Capture the element's layout bounds during prepaint so mouse handlers
        // can turn window coordinates into page-local ones.
        let bounds_for_layout = self.page_bounds.clone();
        let bounds_for_paint = self.page_bounds.clone();
        let canvas = canvas(
            move |bounds, _, _| {
                bounds_for_layout.borrow_mut().insert(index, bounds);
            },
            move |_, _, window, _| {
                let (ox, oy) = page_origin(&bounds_for_paint, index);
                for (x, y, w, h) in &hit_rects {
                    window.paint_quad(gpui::fill(
                        gpui::Bounds {
                            origin: gpui::point(gpui::px(*x) + ox, gpui::px(*y) + oy),
                            size: gpui::size(gpui::px(*w), gpui::px(*h)),
                        },
                        hit_color,
                    ));
                }
                for (x, y, w, h) in &rects {
                    window.paint_quad(gpui::fill(
                        gpui::Bounds {
                            origin: gpui::point(gpui::px(*x) + ox, gpui::px(*y) + oy),
                            size: gpui::size(gpui::px(*w), gpui::px(*h)),
                        },
                        highlight,
                    ));
                }
            },
        );

        v_flex()
            .child(
                div()
                    .relative()
                    .w(gpui::px(width))
                    .h(gpui::px(height))
                    .child(
                        img(image)
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(gpui::px(width))
                            .h(gpui::px(height)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(gpui::px(width))
                            .h(gpui::px(height))
                            .cursor_text()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    let (x, y) =
                                        page_local(&this.page_bounds, index, event.position);
                                    this.begin_selection(index, x, y, cx);
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                move |this, event: &gpui::MouseMoveEvent, _, cx| {
                                    if this.sel_anchor.is_none() {
                                        return;
                                    }
                                    if event.pressed_button != Some(gpui::MouseButton::Left) {
                                        return;
                                    }
                                    let (x, y) =
                                        page_local(&this.page_bounds, index, event.position);
                                    this.extend_selection(index, x, y, cx);
                                },
                            ))
                            .on_mouse_up(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.finish_selection(cx);
                                }),
                            )
                            // 右键唤出操作栏：没有选区就先选中指针所在的那一行，
                            // 这样"右键 → 复制这一行"不用先拖一次。
                            .on_mouse_down(
                                gpui::MouseButton::Right,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    let (x, y) =
                                        page_local(&this.page_bounds, index, event.position);
                                    this.open_selection_menu(index, x, y, event.position, cx);
                                }),
                            )
                            .child(canvas),
                    ),
            )
            .into_any_element()
    }
}
