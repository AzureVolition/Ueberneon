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
    /// 这条上有没有右上角那个 `⋯`（关闭其他 / 关闭全部）。
    ///
    /// 对话内的条没有：它通常只开一两本书，`×` 已经够用；而给一条 1-3 项的条
    /// 配一套批处理菜单，正是让它和窗口页签条长得一模一样的原因
    /// （用户 2026-12-12：「我怎么感觉这么设计不对」）。
    pub menu: bool,
    /// 这条上画不画**概念**页签。对话内的页签条只画材料：概念有自己那一条
    /// （`apps/desktop/src/app/chat.rs::chat_concept_strip`），
    /// 两个都画一遍就等于「概念混进材料」又回来了（用户 2026-12-12）。
    pub concepts: bool,
}

impl TabStripMode {
    pub(super) const MAIN: Self = Self {
        tear_off: true,
        drag: true,
        height: 34.,
        menu: true,
        concepts: true,
    };
    pub(super) const READER: Self = Self {
        tear_off: false,
        drag: false,
        height: crate::app::geometry::APP_BAR,
        menu: true,
        concepts: true,
    };
    /// 对话内页签条：贴在输入框上沿，比顶栏矮一档。
    pub(super) const DOCK: Self = Self {
        tear_off: false,
        drag: false,
        height: 30.,
        menu: false,
        concepts: false,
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
    /// 概念页签（整篇 md，没有页）。对话内的页签条靠它把概念挡在外面。
    pub concept: bool,
}

impl TabView {
    pub(crate) fn from_doc(tab: &crate::app::DocTab) -> Self {
        Self {
            title: tab.title.clone(),
            pinned: tab.kind.pinned(),
            concept: false,
        }
    }
}

/// 页签上的动作落到**哪一份列表**上。
///
/// 只有窗口级两条：主窗口与阅读窗口，读的都是各自 `WorkspaceView` 的 `view.tabs`。
/// 对话内那条材料条**不在这个枚举里**——它有自己的渲染（`chat_dock_strip`），
/// 只碰那个对话的 `ReaderState`，碰不到任何窗口级状态。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum TabSink {
    Main,
    Reader,
}

impl TabSink {
    /// 页签元素的 debug 前缀。**三条页签条同时活在树里**（主窗口、阅读窗口、
    /// 对话内），共用 `workspace-tab-label-{ix}` 的话，测试分不清量到的是哪一条。
    fn key(&self) -> &'static str {
        match self {
            TabSink::Main => "main",
            TabSink::Reader => "reader",
        }
    }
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
    let (tabs, active) = match &sink {
        TabSink::Main => (
            view.tabs.iter().map(TabView::from_doc).collect(),
            view.active_tab,
        ),
        TabSink::Reader => {
            let pane = view.reader_pane.read(cx);
            (pane.state.tab_views(), pane.state.active)
        }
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
    // 菜单按钮的 selector 带 sink 前缀：三条页签条同时活在树里，`debug_bounds`
    // 按 selector 取单值，重复的 key 会互相覆盖——共用 `workspace-tabs-menu`
    // 的话，"对话条上有没有 `⋯`"这件事根本量不出来（审查 B1）。
    let menu_key = sink.key();

    // 外层不滚：`⋯` 菜单按钮必须一直留在右边缘。只有里面这条标签带横滚，
    // 否则标签一多，菜单就被推到窗口外面去（`the_tab_menu_button_stays_inside_the_window`）。
    h_flex()
        .id("workspace-tabs")
        // 同样带 sink 前缀：三条条同时活在树里，同名 selector 会互相覆盖。
        .debug_selector(move || format!("{menu_key}-tab-strip"))
        .w_full()
        .h(px(mode.height))
        .flex_none()
        // 页签条透明：它是夜空的一部分，不是又一块深色板（原型里根本没有页签条，
        // 我们保留功能但不给它单独的底色）。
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
                // `ix` 是**原列表的下标**，过滤不改它：点击/关闭都按真实下标回落，
                // 概念被挡在外面之后，材料页签的 `ix` 不会错位。
                .children(
                    tabs.iter()
                        .enumerate()
                        .filter(|(_, tab)| mode.concepts || !tab.concept)
                        .map(|(ix, tab)| {
                            tab_item(
                                ix,
                                tab.title.clone(),
                                tab.pinned,
                                ix == active,
                                mode,
                                sink.clone(),
                                cx,
                            )
                        }),
                ),
        )
        .when(mode.menu, |this| {
            this.child(
                h_flex().flex_none().h_full().items_center().px_1().child(
                    div()
                        .id("tab-menu-button")
                        .debug_selector(move || format!("{menu_key}-tabs-menu"))
                        .px_2()
                        .rounded(px(4.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .cursor_pointer()
                        .hover(|style| style.bg(theme.surface_hover()))
                        .child("⋯")
                        .on_click(cx.listener({
                            let sink = sink.clone();
                            move |this, _, window, cx| {
                                // 菜单浮在点击处：位置只能在这一刻拿到。
                                // **sink 也记在这一刻**：菜单是挂在窗口根上的一层，
                                // 它得知道自己是哪条页签条弹出来的（见 `tab_menu_sink`）。
                                this.tab_menu_at = window.mouse_position();
                                this.tab_menu_sink = Some(sink.clone());
                                this.tab_menu_open = !this.tab_menu_open;
                                cx.notify();
                            }
                        })),
                ),
            )
        })
}

/// 标签栏的「关闭其他 / 关闭全部」浮层。
///
/// 挂在这一层而不是标签行里：菜单浮在标签之上，且不参与标签行的布局。
pub(super) fn tab_menu_overlay(
    view: &WorkspaceView,
    mode: TabStripMode,
    window: &Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    if !view.tab_menu_open {
        return div().into_any_element();
    }
    let theme = cx.theme().clone();
    // **只有窗口级两条有菜单**：对话内的页签条不画 `⋯`（`TabStripMode::DOCK.menu
    // == false`），所以这里只有两个分支——没有"对话"那一个。
    let sink = view.tab_menu_sink();
    let active = match &sink {
        TabSink::Main => view.active_tab,
        TabSink::Reader => view.reader_pane.read(cx).state.active,
    };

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
                    cx.listener({
                        let sink = sink.clone();
                        move |this, _, window, cx| {
                            this.tab_menu_open = false;
                            match &sink {
                                TabSink::Main => this.close_other_tabs(active, window, cx),
                                TabSink::Reader => this.close_other_reader_tabs(active, cx),
                            }
                        }
                    }),
                ))
                .child(menu_action(
                    "close-all",
                    "关闭全部",
                    theme.surface_hover(),
                    cx.listener({
                        let sink = sink.clone();
                        move |this, _, window, cx| {
                            this.tab_menu_open = false;
                            match &sink {
                                TabSink::Main => this.close_all_tabs(window, cx),
                                TabSink::Reader => this.close_all_reader_tabs(window, cx),
                            }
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
    let sink_key = sink.key();

    h_flex()
        .id(("workspace-tab", ix))
        .debug_selector(move || format!("{sink_key}-tab-{ix}"))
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
        .when(active, |this| {
            this.relative()
                .font_semibold()
                .text_color(theme.ice())
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(super::backdrop::glint(
                            div().w_3().h_px().bg(theme.ice()),
                            format!("active-{sink_key}-{ix}"),
                            theme.ice(),
                            610,
                            1850,
                            theme.is_dark(),
                        )),
                )
        })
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
                .on_click(cx.listener({
                    let sink = sink.clone();
                    move |this, _, window, cx| match &sink {
                        TabSink::Main => this.activate_tab(ix, window, cx),
                        TabSink::Reader => this.activate_reader_tab(ix, cx),
                    }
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
                    .on_click(cx.listener({
                        let sink = sink.clone();
                        move |this, _, window, cx| match &sink {
                            TabSink::Main => this.close_tab_at(ix, window, cx),
                            TabSink::Reader => this.close_reader_tab(ix, window, cx),
                        }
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

/// 对话内材料条：**这个对话的阅读面板**开着哪几本书。
///
/// 它和窗口级那条（`workspace_tabs`）是两回事，所以**各写一份**：
///
/// - 数据只读那个对话的 `ReaderState`（`chat_tabs[session].reader_pane`），
///   不碰 `view.tabs` / `view.active_tab` / `tab_menu_open`；
/// - 没有 `⋯`：这里通常只开一两本书，`×` 就够；那个批处理菜单是窗口级那条的活；
/// - 「打开材料」也不在这条上——它属于输入区（`chat_composer`），回答的是
///   "这一次要把什么带上去"，和"翻哪一本"是两件事。
///
/// 曾经它和窗口那条共用 `tab_strip` + 一个窗口级的 `tab_menu_open`，
/// 于是在这里点「关闭全部」会跑去关主窗口的页签（用户 2026-12-12）。
/// 拆成两份之后，那种事在类型上就不可能发生。
pub(crate) fn chat_dock_strip(
    view: &WorkspaceView,
    session: &str,
    collapsed: bool,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    // **只列材料**：面板的 `tabs` 里也有概念页签（阅读区要靠它渲染），
    // 但概念有自己那一条（`chat_concept_strip`），不该出现在材料条上。
    // 以前"概念混进材料条"就是这么来的（用户 2026-12-12）。
    let (rows, active) = view
        .chat_tabs
        .get(session)
        .map(|chat| {
            let pane = chat.reader_pane.read(cx);
            let rows: Vec<TabView> = pane
                .state
                .tab_views()
                .into_iter()
                .filter(|tab| !tab.concept)
                .collect();
            // `active` 是 `state.tabs` 的下标，过滤后要换算成**材料条里的**下标：
            // 当前打开的是概念时，材料条上没有选中项（给了也不许选错一条）。
            let active = pane
                .state
                .tabs
                .iter()
                .take(pane.state.active + 1)
                .filter(|tab| !tab.is_concept())
                .count()
                .checked_sub(1)
                .unwrap_or(rows.len());
            (rows, active)
        })
        .unwrap_or_default();
    let strip = chat_tab_row(rows, active, session, theme.clone(), cx);
    let session_owned = session.to_string();
    h_flex()
        .w_full()
        .flex_none()
        .debug_selector(|| "chat-dock-strip".to_string())
        .border_t_1()
        .border_color(theme.border)
        .child(div().flex_1().min_w_0().child(strip))
        // 收起态没有「可收起的东西」：这条页签条本身已经是阅读器的全部。
        .when(!collapsed, |this| {
            this.child(
                h_flex().flex_none().items_center().px_1().gap_1().child(
                    div()
                        .id("chat-dock-collapse")
                        .debug_selector(|| "chat-dock-collapse".to_string())
                        .px_2()
                        .rounded(px(4.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .cursor_pointer()
                        .hover(|style| style.bg(theme.surface_hover()))
                        .child("▾")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(chat) = this.chat_tabs.get_mut(&session_owned) {
                                chat.reader_collapsed = true;
                            }
                            cx.notify();
                        })),
                ),
            )
        })
        .into_any_element()
}

/// 对话内材料条的页签行：**只有点选与关闭**，不碰任何窗口级状态。
fn chat_tab_row(
    rows: Vec<TabView>,
    active: usize,
    session: &str,
    theme: gpui_kit::component::Theme,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    h_flex()
        .id("chat-dock-tabs")
        .debug_selector(|| "chat-tab-strip".to_string())
        .w_full()
        .h(px(TabStripMode::DOCK.height))
        .items_center()
        .px_1()
        .gap_0p5()
        .overflow_x_scroll()
        .children(rows.iter().enumerate().map(|(ix, tab)| {
            let is_active = ix == active;
            let session_for_click = session.to_string();
            let session_for_close = session.to_string();
            h_flex()
                .id(("chat-dock-tab", ix))
                .debug_selector(move || format!("chat-dock-tab-{ix}"))
                .flex_none()
                .h(px(24.))
                .px_2()
                .gap_1()
                .rounded(px(5.))
                .text_xs()
                .text_color(if is_active {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .when(is_active, |this| this.bg(theme.muted))
                .when(!is_active, |this| {
                    this.hover(|style| style.bg(theme.surface_hover()))
                })
                .child(tab_title(tab.title.clone()))
                .child(
                    div()
                        .id(("chat-dock-tab-close", ix))
                        .debug_selector(move || format!("chat-dock-tab-close-{ix}"))
                        .px_1()
                        .rounded(px(3.))
                        .text_color(theme.text_muted())
                        .cursor_pointer()
                        .hover(|style| style.bg(theme.surface_hover()))
                        .child("×")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_chat_reader_tab(&session_for_close, ix, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.activate_chat_reader_tab(&session_for_click, ix, cx);
                }))
                .into_any_element()
        }))
        .into_any_element()
}
