//! 主工作区顶部的文档标签栏。
//!
//! 标签粒度是文档：概念、材料、学习计划各自独立，切换时恢复各自的页码、子视图
//! 与未保存草稿。标签可以拖动重排；概览固定在最左，不能关闭也不能被拖走。

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{TabDrag, WorkspaceView};
use crate::app::theme::DesignTokens as _;

/// 标签标题的宽度上限：标题再长，标签也只到这里，超出部分以省略号收尾，
/// 完整标题挂在鼠标悬停上（`text_sm` 下约 12 个汉字）。
pub(crate) const TAB_TITLE_MAX_W: f32 = 180.;

struct TabDragPreview(String);

impl Render for TabDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .px_2()
            .py_1()
            .rounded(px(5.))
            .bg(theme.sidebar)
            .border_1()
            .border_color(theme.accent)
            .text_sm()
            .child(tab_title(self.0.clone()))
    }
}

pub(super) fn workspace_tabs(
    view: &WorkspaceView,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();

    // 外层不滚：`⋯` 菜单按钮必须一直留在右边缘。只有里面这条标签带横滚，
    // 否则标签一多，菜单就被推到窗口外面去（`the_tab_menu_button_stays_inside_the_window`）。
    h_flex()
        .id("workspace-tabs")
        .w_full()
        .h(px(34.))
        .flex_none()
        .bg(theme.background)
        .border_b_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .id("workspace-tabs-strip")
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .px_1()
                .gap_0p5()
                .overflow_x_scroll()
                // 开/切标签后把它滚进可视区，见 `WorkspaceView::reveal_tab`。
                .track_scroll(&view.tab_scroll)
                .children(
                    view.tabs.iter().enumerate().map(|(ix, tab)| {
                        tab_item(view, ix, tab.title.clone(), tab.kind.pinned(), cx)
                    }),
                ),
        )
        .child(
            h_flex().flex_none().h_full().items_center().px_1().child(
                div()
                    .id("tab-menu-button")
                    .debug_selector(|| "workspace-tabs-menu".to_string())
                    .px_2()
                    .rounded(px(4.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.surface_hover()))
                    .child("⋯")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tab_menu_open = !this.tab_menu_open;
                        cx.notify();
                    })),
            ),
        )
}

/// 标签栏的「关闭其他 / 关闭全部」浮层。
///
/// 挂在这一层而不是标签行里：菜单浮在标签之上，且不参与标签行的布局。
pub(super) fn tab_menu_overlay(
    view: &WorkspaceView,
    window: &Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    if !view.tab_menu_open {
        return div().into_any_element();
    }
    let theme = cx.theme().clone();
    let active = view.active_tab;
    // 浮在点击处，靠边向内翻转（与 `session_menu_overlay` 同一套）：菜单宽 232、高约 96。
    let size = window.viewport_size();
    let x = view.tab_menu_at.x.min(size.width - px(240.)).max(px(4.));
    let y = view.tab_menu_at.y.min(size.height - px(104.)).max(px(4.));

    div()
        .absolute()
        .inset_0()
        .child(
            // 捕获层：点菜单外面就关。放在菜单之前，所以菜单的点击不会被它吃掉。
            div()
                .id("tab-menu-dismiss")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.tab_menu_open = false;
                        cx.notify();
                    }),
                ),
        )
        .child(
            v_flex()
                .id("tab-menu")
                .debug_selector(|| "tab-menu".to_string())
                .absolute()
                .left(x)
                .top(y)
                .w(px(232.))
                .p_1()
                .gap_0p5()
                .rounded(px(6.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .occlude()
                .child(menu_action(
                    "close-others",
                    "关闭其他",
                    theme.surface_hover(),
                    cx.listener(move |this, _, window, cx| {
                        this.tab_menu_open = false;
                        this.close_other_tabs(active, window, cx);
                    }),
                ))
                .child(menu_action(
                    "close-all",
                    "关闭全部",
                    theme.surface_hover(),
                    cx.listener(|this, _, window, cx| {
                        this.tab_menu_open = false;
                        this.close_all_tabs(window, cx);
                    }),
                ))
                .child(
                    div()
                        .px_1p5()
                        .py_1()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .child("拖到正文区域可拆分为新窗口"),
                ),
        )
        .into_any_element()
}

/// 标题文字的显示盒：超过上限就截断；完整内容由调用方挂 tooltip。
fn tab_title(title: String) -> impl IntoElement {
    div()
        .flex_none()
        .max_w(px(TAB_TITLE_MAX_W))
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(title)
}

fn tab_item(
    view: &WorkspaceView,
    ix: usize,
    title: String,
    pinned: bool,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let active = view.active_tab == ix;
    let drag_label = title.clone();

    h_flex()
        .id(("workspace-tab", ix))
        .flex_none()
        .h(px(28.))
        .px_2()
        .gap_1()
        .rounded(px(5.))
        .text_sm()
        .text_color(if active {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .when(active, |this| this.bg(theme.sidebar).font_semibold())
        .when(!active, |this| {
            this.hover(|style| style.bg(theme.surface_hover()))
        })
        .child(
            div()
                .id(("tab-label", ix))
                .flex_none()
                // 测试要量标题的真实宽度：没有选择器只能靠肉眼。
                .debug_selector(move || format!("workspace-tab-label-{ix}"))
                .tooltip({
                    let full = title.clone();
                    move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
                    }
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_tab(ix, window, cx);
                }))
                .on_drag(TabDrag(ix), move |_, _, _, cx| {
                    cx.stop_propagation();
                    let label = drag_label.clone();
                    cx.new(|_| TabDragPreview(label))
                })
                .child(tab_title(title)),
        )
        .when(!pinned, |this| {
            this.child(
                div()
                    .id(("close-tab", ix))
                    .px_1()
                    .rounded(px(3.))
                    .text_xs()
                    .text_color(theme.text_muted())
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.surface_hover()))
                    .child("×")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_tab_at(ix, window, cx);
                    })),
            )
        })
        .on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
            this.move_tab(drag.0, ix, cx);
        }))
        .into_any_element()
}

fn menu_action(
    id: &'static str,
    label: &'static str,
    hover_bg: gpui::Hsla,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .px_1p5()
        .py_1()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .child(label)
        .on_click(on_click)
        .into_any_element()
}
