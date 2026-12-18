//! 阅读正文的渲染：连续滚动的页槽、页面位图与高亮、选区条、右键操作栏。
//!
//! 全部挂在 `ReaderPane` 上：渲染与它的事件回调改的是**同一份**状态（面板自己的），
//! 所以这里没有"记得先换进宿主状态"这一步——那是换状态那套机制留下的形状。

use super::super::*;
use crate::app::reader_pane::{ReaderEvent, ReaderPane};
use crate::app::reader_state::ReaderHost;
use crate::app::shell::overlay::{context_action, context_height, context_panel};
use gpui_kit::assets::IconName;

use super::geometry::*;

/// Kit 1.0 的虚拟列表滚动后会停止冒泡。把监听层放在列表之后、浮层之前，
/// 让它先看到正文滚轮事件。普通命中框不遮挡下方列表，也不消费滚轮。
pub(in crate::app) fn scroll_observer(
    listener: impl Fn(&gpui::ScrollEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div().absolute().inset_0().on_scroll(listener)
}

impl ReaderPane {
    pub(in crate::app) fn material_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();

        // 怎么读由一个收口点决定（`MaterialService::viewer_kind`）：
        // 这里不再自己判 `material_type`，加新类型只要注册一个 viewer。
        //
        // 材料库是**界面侧的只读快照**：它可能比库旧（材料刚在别处导入），
        // 也可能整行都不在了（已被删）。这时按页签里的标题如实说，不要留一块黑屏。
        let active_kind = self.state.active_kind().map(str::to_string);
        let kind = active_kind.clone();
        let viewer = active_kind
            .as_deref()
            .and_then(|kind| self.state.svc.viewer_kind(kind));
        match viewer {
            Some(ueberneon_material::ViewerKind::Text) => return self.snapshot_view(cx),
            Some(ueberneon_material::ViewerKind::Paged) => {}
            None => {
                // 没有能读它的实现：如实说，并给逃生口（AGENTS.md §2.2）。
                let title = self
                    .state
                    .active_title()
                    .map(str::to_string)
                    .unwrap_or_default();
                if kind.is_none() {
                    return v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(div().text_sm().child(format!("《{title}》不在材料库里")))
                        .child(div().text_xs().text_color(theme.muted_foreground).child(
                            "材料库列表可能是旧的（比如这份材料刚在别处导入，或这一行已被删除）。\n                             切到「材料」页刷新一次，再从对话里点引用进来。",
                        ))
                        .into_any_element();
                }
                let kind = kind.unwrap_or_default();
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

        if let Some(err) = &self.state.pdf_error {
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

        if self.state.active_material_id().is_none() {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(materials_hint(!self.library.is_empty())),
                )
                .into_any_element();
        }

        let zoom = self.state.reader_zoom;
        let total = self.state.reader_metrics.len();
        if total == 0 {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_sm().text_color(theme.muted_foreground).child(
                    if self.state.page_loading {
                        "正在读取页面尺寸…"
                    } else {
                        "这份材料还没有可显示的页面。"
                    },
                ))
                .into_any_element();
        }

        // 阅读区宽度要等第一帧布局完成才知道；先用一个合理回退值，
        // 量到真实宽度后重绘一次。VirtualList 的 item 宽度必须提前给定。
        let measured = self.state.reader_scroll.bounds().size.width;
        // 量到真实宽度就把「还没量到」的标志清掉：窗口改小再改大、或面板折叠再展开时，
        // 中间会有帧量到 0，标志位一旦永久置真就再也不会补一次重绘了。
        if measured > px(10.) {
            self.state.reader_width_pending = false;
        } else if !self.state.reader_width_pending {
            self.state.reader_width_pending = true;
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
        let viewport_h = self.state.reader_scroll.bounds().size.height;
        if viewport_h > px(0.) {
            let offset = (-self.state.reader_scroll.offset().y).max(px(0.)).as_f32();
            let (first, last) = visible_pages(
                &self.state.reader_metrics,
                offset,
                viewport_h.as_f32(),
                zoom,
            );
            self.sync_visible_pages(first, last, cx);
        }

        // item 高度 = 页面高度 + 页间距；宽度取阅读区宽度，页面在 item 内居中。
        //
        // **不要每帧重建**：5405 页就是 40KB 分配 + 虚拟列表里 40KB 深比较，一秒 60 次。
        // 只在 (页数, 阅读区宽度, 缩放) 变了才重算——这三样决定全部条目。
        let sizes_key = (total, width.as_f32().to_bits(), zoom.to_bits());
        let sizes: std::rc::Rc<Vec<gpui_kit::Size<gpui_kit::Pixels>>> =
            match &self.state.reader_item_sizes {
                Some((key, sizes)) if *key == sizes_key => sizes.clone(),
                _ => {
                    let sizes = std::rc::Rc::new(
                        (0..total)
                            .map(|index| {
                                gpui_kit::size(
                                    width,
                                    px(self.state.reader_metrics[index].1 * zoom + READER_PAGE_GAP),
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    self.state.reader_item_sizes = Some((sizes_key, sizes.clone()));
                    sizes
                }
            };

        let list_id = format!("reader-pages-{}", self.state.host_tag());
        // 列表项是在 **prepaint** 阶段生成的——这个闭包天然拿着面板自己的句柄，
        // 于是它读到的就是正在显示的那份状态。旧机制下这里最危险：
        // 那时"换进来"的窗口早就关了，`reader_page_slot` 拿到的是窗口那份空状态，
        // 整块什么都不画（"黑屏、没字、连调试边框都看不到"）。
        let list = gpui_kit::component::v_virtual_list(
            cx.entity(),
            list_id,
            sizes,
            // 只画，不发状态：页码与加载范围已在上面算完了。
            // 这里写任何状态都会被 `measure_item` 的假范围污染。
            move |this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|index| this.reader_page_slot(index, cx))
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&self.state.reader_scroll)
        .w_full()
        .h_full();

        v_flex()
            .size_full()
            .child(
                v_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .relative()
                    .child(list)
                    // 连续滚动时页面范围不变也在滚：记一笔，停手 700ms 后再落库。
                    .child(scroll_observer(cx.listener(
                        |this, event: &gpui::ScrollEvent, _, cx| {
                            // 真的滚起来才收右键栏：它是“针对刚才那一行”的，滚远了就没意义。
                            // 但触摸板两指右键会带出几像素抖动，那种不算滚（见
                            // `close_selection_menu_on_scroll`）。
                            this.close_selection_menu_on_scroll(event, cx);
                            this.schedule_progress_write(cx);
                        },
                    )))
                    // 选区条是**浮层**，不占布局：它挤在 v_flex 里的时候，一拖选就
                    // 把下面 5000 页的滚动内容顶下去，阅读位置被拉跑。
                    .child(self.selection_overlay(cx)),
            )
            .into_any_element()
    }

    /// 选区浮层：底部居中的一张小面板 + （可选）结果卡片。
    ///
    /// 没有选区、也没有结果时不渲染任何东西——阅读时正文上不该常年浮动一条横栏。
    pub(in crate::app) fn selection_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.state.selection_text.chars().count();
        // 扫描页没有文字层：选中和引用都会失效，必须说清楚原因与现状。
        let scanned_page = self
            .state
            .reader_pages
            .iter()
            .find(|p| p.index == self.state.page_index)
            .is_some_and(|p| !crate::reader::page_has_text(p));
        let has_card = self.state.translation.is_some() || self.state.formula_latex.is_some();
        if count == 0 && !has_card && !scanned_page {
            return div().into_any_element();
        }

        div()
            .absolute()
            .bottom(px(12.))
            .left_0()
            .right_0()
            .px_4()
            .flex()
            .justify_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(680.))
                    .gap_1()
                    .child(self.selection_card(cx))
                    .child(self.selection_bar(cx)),
            )
            .into_any_element()
    }

    /// 选区结果（LaTeX / 译文）：单独一张卡片，浮在常驻条上方。
    ///
    /// 以前这两块直接长在常驻条里，于是译文一出、正文就被往下顶一截；
    /// 而且一条横栏里横向排列，译文只能截到 400 字。这里改成浮层卡片，
    /// 正文一动也不动（旧世界是 `position: fixed` 的翻译卡片）。
    fn selection_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let latex = self.state.formula_latex.clone();
        let translation = self.state.translation.clone();
        if latex.is_none() && translation.is_none() {
            return div().into_any_element();
        }

        let mut card = v_flex()
            .w_full()
            .gap_1()
            .p_2()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .shadow_lg()
            .text_xs();

        if let Some(latex) = latex {
            card =
                card.child(
                    h_flex()
                        .gap_2()
                        .items_start()
                        .child(
                            div()
                                .flex_1()
                                .text_color(theme.foreground)
                                .child(format!("LaTeX: {}", truncate(&latex, 800))),
                        )
                        .child(Button::new("copy-latex").xsmall().label("复制").on_click(
                            cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    latex.clone(),
                                ));
                                this.set_status("已复制 LaTeX", cx);
                            }),
                        )),
                );
        }

        if let Some(translation) = translation {
            card = card.child(
                h_flex()
                    .gap_2()
                    .child(div().text_color(theme.muted_foreground).child(format!(
                        "译文（{}） · 原文 {} 字",
                        translation.target,
                        translation.source.chars().count()
                    )))
                    .child(div().flex_1())
                    .child(
                        Button::new("copy-translation")
                            .xsmall()
                            .label("复制")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let text = this
                                    .state
                                    .translation
                                    .as_ref()
                                    .map(|t| t.text.clone())
                                    .unwrap_or_default();
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                                this.set_status("已复制译文", cx);
                            })),
                    )
                    .child(
                        Button::new("close-translation")
                            .xsmall()
                            .outline()
                            .label("关闭")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.translation = None;
                                cx.notify();
                            })),
                    ),
            );
            card = card.child(
                // 卡片限高：长译文不能把整页盖住，超出部分由用户先复制出去。
                div()
                    .max_h(px(220.))
                    .overflow_hidden()
                    .text_color(theme.foreground)
                    .child(translation.text),
            );
        }

        card.into_any_element()
    }

    /// VirtualList 的一项：固定高度、页面水平居中。
    pub(in crate::app) fn reader_page_slot(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let zoom = self.state.reader_zoom;
        let Some((w_pt, h_pt)) = self.state.reader_metrics.get(index).copied() else {
            return div().into_any_element();
        };
        let page_h = h_pt * zoom;
        let child = if let Some(page) = self
            .state
            .reader_pages
            .iter()
            .find(|p| p.index == index as u32)
        {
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
        v_flex()
            .w_full()
            .h(px(page_h + READER_PAGE_GAP))
            .flex_none()
            .items_center()
            .justify_start()
            // 拖动与抬手挂在**这一项的槽**上，不是页覆盖层上：槽的高度是
            // “页 + 页间距”，于是页与页之间那 16px 空隙也有事件——挂在页上的话
            // 指针走到空隙里就收不到事件，跨页拖选会在页边界断一次。
            //
            // 也不挂在更外层的阅读区容器上：虚拟列表的滚动块会挡住它后面的 hitbox
            // （`gpui 0.3.0` `window.rs:1185` `hit_test`），指针在列表内部时容器根本
            // 不算 hovered —— 实测那里收不到任何 move。
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if !this.state.sel_dragging || event.pressed_button != Some(gpui::MouseButton::Left)
                {
                    return;
                }
                // 槽比页高（含页间距）：空隙里取最近的那一页，y 夹进页框。
                let Some((page, x, y)) = page_at(
                    &this.state.page_bounds,
                    &this.state.reader_metrics,
                    this.state.reader_zoom,
                    event.position,
                ) else {
                    return;
                };
                this.extend_selection(page, x, y, cx);
            }))
            // 抬手也挂在这里：在页间空隙松手不能留着 `sel_dragging`。
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_selection(cx)),
            )
            .child(child)
            .into_any_element()
    }

    /// 选区常驻条：原型 §6.4 的那条浮层。
    ///
    /// 形状是**一条横排的胶囊**，不是一整条通栏：通栏会把正文压下去一截，
    /// 而它出现与消失都在选区内完成，不该改变布局。填充用 `overlay_fill`
    /// （比卡片浅一档，因为它压着正文），强调项在分隔线后面。
    pub(in crate::app) fn selection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let count = self.state.selection_text.chars().count();
        // 扫描页没有文字层：选中和引用都会失效，必须说清楚原因与现状。
        let scanned_page = self
            .state
            .reader_pages
            .iter()
            .find(|p| p.index == self.state.page_index)
            .is_some_and(|p| !crate::reader::page_has_text(p));

        h_flex()
            .debug_selector(|| "reader-selection-bar".to_string())
            // 点击操作条时不能同时在下方 PDF 上重新起选。
            .block_mouse_except_scroll()
            .self_start()
            .items_center()
            .gap(px(2.))
            .p(px(crate::app::geometry::SELBAR_PAD))
            .rounded(px(crate::app::geometry::SELBAR_RADIUS))
            .border_1()
            .border_color(theme.border_strong())
            .bg(theme.overlay_fill())
            .shadow_lg()
            .text_xs()
            .child(
                div()
                    .px(px(8.))
                    .text_color(theme.muted_foreground)
                    .child(if count == 0 {
                        "拖动可跨页选择文字".to_string()
                    } else {
                        format!("已选 {count} 字")
                    }),
            )
            .when(scanned_page, |this| {
                this.child(
                    div()
                        .px(px(6.))
                        .text_color(theme.warning)
                        .child("本页没有文字层，无法选中或引用"),
                )
            })
            .when(count > 0, |this| {
                let formula = reader::looks_like_formula(&self.state.selection_text);
                let mut bar = this;
                for (id, label, _) in selection_actions(formula, true) {
                    if id == "quote-selection" {
                        // 分隔线之后是「强调项」：原型把最后一格留给主行动。
                        bar = bar.child(
                            div()
                                .w(px(1.))
                                .h(px(20.))
                                .mx(px(4.))
                                .bg(theme.border_strong()),
                        );
                    }
                    let text = match id {
                        "translate-selection" if self.state.translating => "翻译中…",
                        "formula-ocr" if self.state.recognizing => "识别中…",
                        _ => label,
                    };
                    let mut item =
                        bar_item(&theme, id, text).on_click(cx.listener(move |this, _, _, cx| {
                            this.run_selection_action(id, cx);
                        }));
                    if id == "lookup-selection" {
                        item = item.debug_selector(|| "reader-bar-lookup".to_string());
                    }
                    if id == "quote-selection" {
                        item = item
                            .debug_selector(|| "reader-bar-quote".to_string())
                            .text_color(theme.accent)
                            .font_semibold();
                    }
                    bar = bar.child(item);
                }
                bar.child(
                    bar_item(&theme, "clear-selection", "×")
                        .text_color(theme.muted_foreground)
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
        let rects: Vec<(f32, f32, f32, f32)> = match &self.state.selection {
            Some(selection) => reader::selection_rects(page, selection),
            None => Vec::new(),
        };
        let highlight = theme.selection;

        // Search-hit bands sit *under* the selection: while dragging, the
        // selection must stay the thing you see.
        let hit_rects: Vec<(f32, f32, f32, f32)> = match &self.state.hit_highlight {
            Some(hit) if hit.page == index + 1 => {
                if self.state.active_material_id() == Some(hit.material_id.as_str()) {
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
        let bounds_for_layout = self.state.page_bounds.clone();
        let bounds_for_paint = self.state.page_bounds.clone();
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
                    // 只给测试用：量“出译文前后页面有没有被顶下去”（`debug_selector`
                    // 在非 test-support 构建里是空操作）。
                    .debug_selector(move || format!("reader-page-{index}"))
                    .w(gpui::px(width))
                    .h(gpui::px(height))
                    // 纸的形状：圆角 + 1px 描边 + 一层软投影。
                    // 底色 `paper` 早就有了（`reader_pane.rs`），缺的一直是"这张纸的边缘"。
                    .rounded(px(6.))
                    .border_1()
                    .border_color(theme.border_subtle())
                    // 原型 §3 的纸投影：`0 18px 40px -12px rgba(0,0,0,.45)`。
                    .shadow(vec![gpui::BoxShadow {
                        color: gpui::rgba(0x00000073).into(),
                        offset: gpui::point(px(0.), px(18.)),
                        blur_radius: px(40.),
                        spread_radius: px(-12.),
                        inset: false,
                    }])
                    .overflow_hidden()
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
                                        page_local(&this.state.page_bounds, index, event.position);
                                    // 单击 = 最小单位（拉丁词 / 中文字），双击 = 句，
                                    // 三击 = 整段，Shift+点 = 从锚点扩展。
                                    // 粒度与层都在 `begin_selection` 里定。
                                    this.begin_selection(
                                        index,
                                        x,
                                        y,
                                        event.modifiers.shift,
                                        event.click_count,
                                        cx,
                                    );
                                }),
                            )
                            // 右键唤出操作栏：没有选区就先选中指针所在的那一行，
                            // 这样"右键 → 复制这一行"不用先拖一次。
                            .on_mouse_down(
                                gpui::MouseButton::Right,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    let (x, y) =
                                        page_local(&this.state.page_bounds, index, event.position);
                                    this.open_selection_menu(index, x, y, event.position, cx);
                                }),
                            )
                            .child(canvas),
                    ),
            )
            .into_any_element()
    }
}
/// 布局与贴边夹取使用同一宽度。
const MENU_W: f32 = 176.0;

/// 菜单与指针的间距：**不压住你右键点到的那个词**。
const MENU_GAP: f32 = 12.0;
const VIEWPORT_MARGIN: f32 = 8.0;

/// 指针 → 菜单左上角。
///
/// 两个约束：① 从指针右下各 12px 起算；② 贴边时整体向内收，不能有一半在窗口外。
/// 以前是 `.left(at.x).top(at.y)`——菜单左上角就是指针本身，把你正在看的那行
/// 整个盖住，且靠近窗口右/下边时会被裁掉一半。
///
/// 优先按阅读面板夹取，首帧尚未取得面板边界时用窗口尺寸。
fn menu_origin(
    at: gpui::Point<gpui::Pixels>,
    viewport: gpui::Size<gpui::Pixels>,
    rows: usize,
) -> gpui::Point<gpui::Pixels> {
    let max_x = (viewport.width.as_f32() - MENU_W - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN);
    let max_y = (viewport.height.as_f32() - context_height(rows).as_f32() - VIEWPORT_MARGIN)
        .max(VIEWPORT_MARGIN);
    gpui::point(
        gpui::px((at.x.as_f32() + MENU_GAP).clamp(VIEWPORT_MARGIN, max_x)),
        gpui::px((at.y.as_f32() + MENU_GAP).clamp(VIEWPORT_MARGIN, max_y)),
    )
}

/// 选区能做的动作：常驻条与右键菜单**共用这一份清单**。
///
/// 以前两处各写一遍（连「已选 N 字」都两份，同一件事还起了两个名字：
/// 「查知识」/「按选区搜概念」）。改一个动作要记得改两处，正是评审点出来的
/// Duplicated Code。现在清单只有一个来源，两种外形各自渲染。
fn selection_actions(
    formula: bool,
    can_quote: bool,
) -> Vec<(&'static str, &'static str, IconName)> {
    let mut out = vec![
        ("copy-selection", "复制", IconName::Copy),
        ("translate-selection", "翻译", IconName::Languages),
        ("lookup-selection", "查知识", IconName::BookSearch),
    ];
    if formula {
        out.push(("formula-ocr", "识别公式", IconName::Radical));
    }
    if can_quote {
        out.push(("quote-selection", "引用", IconName::MessageSquareQuote));
    }
    out
}

/// 选区条上的一格：**纯文字**，只有悬停时才浮出一块底色。
///
/// 不能用 `Button`：组件库的按钮自带底色/描边，一排下来就是"一堆方块"，
/// 而原型这里是一行安静的菜单项（§6.4 的 `.selbar button`）。
fn bar_item(
    theme: &gpui_kit::component::Theme,
    id: &'static str,
    label: &'static str,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .h(px(crate::app::geometry::SELBAR_ITEM_H))
        .px(px(crate::app::geometry::SELBAR_ITEM_PAD))
        .flex()
        .items_center()
        .rounded(px(crate::app::geometry::SELBAR_ITEM_RADIUS))
        .cursor_pointer()
        .text_color(theme.foreground)
        .hover(|style| style.bg(theme.selection_fill()))
        .child(label)
}

/// 右键操作栏。动作与常驻选区条同一组，只是出现在指针旁边。
impl ReaderPane {
    pub(in crate::app) fn selection_menu_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(at) = self.state.selection_menu else {
            return div().into_any_element();
        };
        let text = &self.state.selection_text;
        let enabled = !text.trim().is_empty();
        let actions = selection_actions(reader::looks_like_formula(text), self.caps().quote);
        // 菜单在面板里画，坐标与夹取都换成面板自己的：夹到窗口的话，靠窗口底边
        // 唤出的菜单会伸进页签条/输入区底下（它们画得更晚，把菜单盖住）。
        let (local, viewport) = match *self.pane_bounds.borrow() {
            Some(pane) => (at - pane.origin, pane.size),
            None => (at, window.viewport_size()),
        };
        let origin = menu_origin(local, viewport, actions.len());
        let margin = px(2. * VIEWPORT_MARGIN);
        let available = size(
            (viewport.width - margin).max(px(0.)),
            (viewport.height - margin).max(px(0.)),
        );
        let overflow =
            available.width < px(MENU_W) || available.height < context_height(actions.len());
        let theme = cx.theme().clone();
        let title = if enabled {
            format!("已选 {} 字", text.chars().count())
        } else {
            "这一行没有文字".to_string()
        };
        // 小面板只滚动菜单，不压缩操作行，也不把滚动传给正文。
        let mut panel = context_panel(&theme, title, px(MENU_W))
            .id("reader-context-menu")
            .when(overflow, |panel| {
                panel
                    .max_w(available.width)
                    .max_h(available.height)
                    .overflow_scroll()
                    .occlude()
            })
            .debug_selector(|| "reader-context-menu".into())
            .absolute()
            .left(origin.x)
            .top(origin.y)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            );
        for (id, label, icon) in actions {
            let quote = id == "quote-selection";
            panel = panel.child(
                context_action(
                    &theme,
                    id,
                    icon,
                    if quote { "引用到对话" } else { label },
                    enabled,
                )
                .min_w(px(130.))
                .debug_selector(move || {
                    if quote {
                        "reader-menu-quote".into()
                    } else {
                        format!("reader-menu-{id}")
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_selection_menu(cx);
                    this.run_selection_action(id, cx);
                })),
            );
        }
        div()
            .absolute()
            .inset_0()
            .child(
                // 先铺一层透明挡板：点空白处收起菜单，不必再按一次 Esc。
                div().absolute().inset_0().on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.close_selection_menu_from_backdrop(cx)),
                ),
            )
            .child(panel)
            .into_any_element()
    }

    /// 「引用到对话」：面板只交出一条 `Excerpt`（纯事实），变成引用是 AI 层的事。
    pub(in crate::app) fn quote_selection(&mut self, cx: &mut Context<Self>) {
        let ReaderHost::Chat(session) = self.state.host.clone() else {
            // 独立窗口没有对话可进。
            self.set_status("引用到对话只在对话内阅读器里可用", cx);
            return;
        };
        let Some(excerpt) = self.state.selection_excerpt() else {
            self.set_status("先选中一段原文，再引用", cx);
            return;
        };
        let Some(material_id) = self.state.active_material_id().map(str::to_string) else {
            return;
        };
        let title = self.state.active_title().unwrap_or("材料").to_string();
        cx.emit(ReaderEvent::Quote {
            session,
            material_id,
            title,
            excerpt,
        });
    }

    /// 翻译读的是宿主的模型配置（哪一档、有没有配）：面板只把选中的字交出去。
    ///
    /// 走事件而不是直接回调宿主：宿主落地时会写面板的 `translating` / `translation`，
    /// 同步回调就是重入（面板此刻正被监听器借着）。
    fn translate_through_host(&mut self, cx: &mut Context<Self>) {
        let source = self.state.selection_text.clone();
        if source.trim().is_empty() {
            self.set_status("先拖选一段文字", cx);
            return;
        }
        cx.emit(ReaderEvent::Translate { source });
    }

    /// 执行一个选区动作。id 来自 [`selection_actions`]，两种外形共用。
    fn run_selection_action(&mut self, id: &'static str, cx: &mut Context<Self>) {
        match id {
            "copy-selection" => self.copy_selection(cx),
            "translate-selection" => self.translate_through_host(cx),
            "lookup-selection" => self.lookup_through_host(cx),
            "formula-ocr" => self.recognize_formula(cx),
            "quote-selection" => self.quote_selection(cx),
            _ => {}
        }
    }

    /// 按选区搜概念：`search` / `rows` / 跳页都是知识页的，宿主做。
    fn lookup_through_host(&mut self, cx: &mut Context<Self>) {
        let query = self.state.selection_text.clone();
        if query.trim().is_empty() {
            self.set_status("先拖选一段文字", cx);
            return;
        }
        cx.emit(ReaderEvent::Lookup { query });
    }
}

#[cfg(test)]
mod tests {
    // 不要写 `use super::*;`：`reader.rs` 顶部有 `use gpui_kit::*;`，那个 glob
    // 里带一个叫 `test` 的宏，被带进来之后 `#[test]` 会递归展开到爆
    // （报错：recursion limit reached while expanding `#[test]`）。只引名字。
    use super::{MENU_W, VIEWPORT_MARGIN, context_height, menu_origin, selection_actions};

    fn origin(at: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
        let p = menu_origin(
            gpui::point(gpui::px(at.0), gpui::px(at.1)),
            gpui::size(gpui::px(viewport.0), gpui::px(viewport.1)),
            5,
        );
        (p.x.as_f32(), p.y.as_f32())
    }

    /// 菜单不能从指针处起算——那正好压住你右键点到的那个词。
    #[test]
    fn menu_sits_below_and_right_of_the_pointer() {
        let (x, y) = origin((100.0, 200.0), (1200.0, 800.0));
        assert_eq!((x, y), (112.0, 212.0));
    }

    /// 贴着窗口右下角右键：菜单要整体向内收，不能有一半在窗口外。
    #[test]
    fn menu_is_clamped_inside_the_viewport() {
        let (x, y) = origin((1195.0, 795.0), (1200.0, 800.0));
        assert!(x + MENU_W <= 1200.0 - VIEWPORT_MARGIN + 0.01, "x={x}");
        assert!(
            y + context_height(5).as_f32() <= 800.0 - VIEWPORT_MARGIN + 0.01,
            "y={y}"
        );
    }

    #[test]
    fn menu_clamps_to_the_visible_actions() {
        for formula in [true, false] {
            for quote in [true, false] {
                let actions = selection_actions(formula, quote);
                assert_eq!(actions.iter().any(|a| a.0 == "formula-ocr"), formula);
                assert_eq!(actions.iter().any(|a| a.0 == "quote-selection"), quote);
                let origin = menu_origin(
                    gpui::point(gpui::px(599.), gpui::px(399.)),
                    gpui::size(gpui::px(600.), gpui::px(400.)),
                    actions.len(),
                );
                assert_eq!(
                    origin.y.as_f32(),
                    400. - VIEWPORT_MARGIN - 48. - 35. * actions.len() as f32
                );
            }
        }
    }

    /// 窗口比菜单还小时，夹到左上内边距，不能算出负数坐标。
    #[test]
    fn menu_survives_a_window_smaller_than_itself() {
        let (x, y) = origin((500.0, 400.0), (120.0, 100.0));
        assert_eq!((x, y), (VIEWPORT_MARGIN, VIEWPORT_MARGIN));
    }
}
