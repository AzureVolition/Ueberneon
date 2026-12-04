//! 主工作区顶部的文档标签栏。
//!
//! 标签粒度是文档：概念、材料、学习计划各自独立，切换时恢复各自的页码、子视图
//! 与未保存草稿。标签可以拖动重排；概览固定在最左，不能关闭也不能被拖走。

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::overlay::AnchoredMenu;
use super::{TabDrag, WorkspaceView};
use crate::app::theme::DesignTokens as _;

/// 标签标题的宽度上限：标题再长，标签也只到这里，超出部分以省略号收尾，
/// 完整标题挂在鼠标悬停上（`text_sm` 下约 12 个汉字）。
pub(crate) const TAB_TITLE_MAX_W: f32 = 180.;

/// 共用页签栏在两个窗口里的**唯一**差异。其余部分必须一模一样——
/// "同一条 UI 写两份、修一份漏一份"已经出过一次事（阅读窗口漏了限宽）。
#[derive(Debug, Clone, Copy)]
pub(super) struct TabStripMode {
    /// 菜单里显示"拖到正文区域可拆分为新窗口"（只有主窗口的正文区是拆窗落点）。
    pub tear_off: bool,
    /// 页签可拖动重排（阅读窗口还是只点选，别顺手多给它一个能力）。
    pub drag: bool,
    /// 页签条高度。主窗口与顶栏共用一条 34px 的带子；阅读窗口没有顶栏，
    /// 页签条就顶替顶栏的位置，取 APP_BAR 的高度——两个窗口的上边缘才对得齐。
    pub height: f32,
}

impl TabStripMode {
    pub(super) const MAIN: Self = Self {
        tear_off: true,
        drag: true,
        height: 34.,
    };
    pub(super) const READER: Self = Self {
        tear_off: false,
        drag: false,
        height: crate::app::geometry::APP_BAR,
    };
}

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

/// 一条页签的展示数据。页签栏只认这个，不认 `DocTab`，也不认以后的 `ReaderTab`。
///
/// 参数化到这一层，是为了让"页签从哪张列表来"由**调用方**决定：
/// 主窗口读 `view.tabs`，对话内页签条读那个对话的 `reader.tabs`，
/// 而画出来的东西只有一份实现。
pub(crate) struct TabView {
    pub title: String,
    pub pinned: bool,
}

impl TabView {
    pub(crate) fn from_doc(tab: &crate::app::DocTab) -> Self {
        Self {
            title: tab.title.clone(),
            pinned: tab.kind.pinned(),
        }
    }
}

/// 页签上的动作落到**哪一份列表**上。
///
/// 现在两个变体读的是同一张 `view.tabs`（主窗口与阅读窗口各自持有自己的那份），
/// 差别只在语义；对话内页签条接进来时加一个 `ChatDock`，仍然走这一个 `match`。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TabSink {
    Main,
    Reader,
}

/// 页签栏。两个窗口共用**同一条**（渲染传进来的那份列表与右端的 `⋯`）。
///
/// 两个窗口唯一的区别在菜单里那句"拖到正文区域可拆分为新窗口"——见
/// [`tab_menu_overlay`] 的 `tear_off`：主窗口的正文区是拆窗落点，阅读窗口不是。
pub(super) fn workspace_tabs(
    view: &WorkspaceView,
    mode: TabStripMode,
    sink: TabSink,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    // 列表从哪来由 sink 决定：主窗口读文档页签，阅读宿主读 `ReaderState.tabs`。
    // 画出来的东西只有 `tab_strip` 这一份。
    let (tabs, active) = match sink {
        TabSink::Main => (
            view.tabs.iter().map(TabView::from_doc).collect(),
            view.active_tab,
        ),
        TabSink::Reader => (view.reader.tab_views(), view.reader.active),
    };
    tab_strip(tabs, active, mode, sink, &view.tab_scroll, cx)
}

/// 页签栏的**唯一**实现。列表与选中项都由调用方给。
fn tab_strip(
    tabs: Vec<TabView>,
    active: usize,
    mode: TabStripMode,
    sink: TabSink,
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<WorkspaceView>,
) -> impl IntoElement {
    let theme = cx.theme().clone();

    // 外层不滚：`⋯` 菜单按钮必须一直留在右边缘。只有里面这条标签带横滚，
    // 否则标签一多，菜单就被推到窗口外面去（`the_tab_menu_button_stays_inside_the_window`）。
    h_flex()
        .id("workspace-tabs")
        .w_full()
        .h(px(mode.height))
        .flex_none()
        .bg(theme.title_bar)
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
                .track_scroll(scroll)
                .children(tabs.iter().enumerate().map(|(ix, tab)| {
                    tab_item(
                        ix,
                        tab.title.clone(),
                        tab.pinned,
                        ix == active,
                        mode,
                        sink,
                        cx,
                    )
                })),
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
                    .on_click(cx.listener(|this, _, window, cx| {
                        // 菜单浮在点击处：位置只能在这一刻拿到。
                        this.tab_menu_at = window.mouse_position();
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
    mode: TabStripMode,
    sink: TabSink,
    window: &Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    if !view.tab_menu_open {
        return div().into_any_element();
    }
    let theme = cx.theme().clone();
    let active = view.active_tab;

    AnchoredMenu::new(
        "tab-menu",
        "tab-menu-dismiss",
        view.tab_menu_at,
        // 宽 232、高约 96：只用于靠边翻转。
        px(232.),
        px(96.),
    )
    .build(
        window,
        cx,
        cx.listener(|this, _, _, cx| {
            this.tab_menu_open = false;
            cx.notify();
        }),
        || {
            v_flex()
                .child(menu_action(
                    "close-others",
                    "关闭其他",
                    theme.surface_hover(),
                    cx.listener(move |this, _, window, cx| {
                        this.tab_menu_open = false;
                        match sink {
                            TabSink::Main => this.close_other_tabs(active, window, cx),
                            TabSink::Reader => this.close_other_reader_tabs(active, cx),
                        }
                    }),
                ))
                .child(menu_action(
                    "close-all",
                    "关闭全部",
                    theme.surface_hover(),
                    cx.listener(move |this, _, window, cx| {
                        this.tab_menu_open = false;
                        match sink {
                            TabSink::Main => this.close_all_tabs(window, cx),
                            TabSink::Reader => this.close_all_reader_tabs(window, cx),
                        }
                    }),
                ))
                .when(mode.tear_off, |this| {
                    this.child(
                        div()
                            .px_1p5()
                            .py_1()
                            .text_xs()
                            .text_color(theme.text_muted())
                            .child("拖到正文区域可拆分为新窗口"),
                    )
                })
                .into_any_element()
        },
    )
}

/// 标题文字的显示盒：超过上限就截断；完整内容由调用方挂 tooltip。
fn tab_title(title: String) -> impl IntoElement {
    crate::app::theme::ellipsis_line()
        .flex_none()
        .max_w(px(TAB_TITLE_MAX_W))
        .child(title)
}

fn tab_item(
    ix: usize,
    title: String,
    pinned: bool,
    active: bool,
    mode: TabStripMode,
    sink: TabSink,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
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
                .tooltip(crate::app::theme::title_tooltip(title.clone()))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| match sink {
                    TabSink::Main => this.activate_tab(ix, window, cx),
                    TabSink::Reader => this.activate_reader_tab(ix, cx),
                }))
                .when(mode.drag, |this| {
                    this.on_drag(TabDrag(ix), move |_, _, _, cx| {
                        cx.stop_propagation();
                        let label = drag_label.clone();
                        cx.new(|_| TabDragPreview(label))
                    })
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
                    .on_click(cx.listener(move |this, _, window, cx| match sink {
                        TabSink::Main => this.close_tab_at(ix, window, cx),
                        TabSink::Reader => this.close_reader_tab(ix, window, cx),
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
