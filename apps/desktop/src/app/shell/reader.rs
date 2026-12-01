//! 阅读窗口的外壳。
//!
//! 只装读材料需要的东西：材料页签、正文、大纲、材料详情、页级检索。
//! **没有**左导航、Agent 面板、状态栏——那些留在主窗口。这一层只做布局，
//! 正文与选区仍由 `WorkspaceView` 的阅读状态驱动（`pages::materials::render_reader`）。

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::super::theme::DesignTokens as _;
use super::super::{TabKind, WorkspaceView};

/// 材料页签条。这个窗口里只会出现材料页签，所以它就是全部导航。
fn material_tabs(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let tabs: Vec<(usize, String)> = view
        .tabs
        .iter()
        .enumerate()
        .filter(|(_, t)| matches!(t.kind, TabKind::Material { .. }))
        .map(|(ix, t)| (ix, t.title.clone()))
        .collect();

    let mut strip = h_flex()
        .id("reader-tabs")
        .w_full()
        .min_h(px(34.))
        .flex_none()
        .px_2()
        .gap_1()
        .items_center()
        .border_b_1()
        .border_color(theme.border)
        .bg(theme.sidebar);

    if tabs.is_empty() {
        strip = strip.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("没有打开的材料。在主窗口材料库里双击一份材料。"),
        );
    }

    for (ix, title) in tabs {
        let active = ix == view.active_tab;
        strip = strip.child(
            h_flex()
                .id(("reader-tab", ix))
                .px_2()
                .py_1()
                .gap_1()
                .rounded(px(4.))
                .text_sm()
                .cursor_pointer()
                .when(active, |this| this.bg(theme.background))
                .hover(|this| this.bg(theme.surface_hover()))
                .child(div().child(title))
                .child(
                    div()
                        .id(("reader-tab-close", ix))
                        .px_1()
                        .text_xs()
                        .text_color(theme.text_muted())
                        .hover(|this| this.text_color(theme.foreground))
                        .child("×")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab_at(ix, window, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_tab(ix, window, cx);
                })),
        );
    }

    // 状态不占一条状态栏：贴在页签条右端，有话说才出现。
    strip
        .child(div().flex_1())
        .when(!view.status.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted())
                    .child(view.status.clone()),
            )
        })
        .into_any_element()
}

pub(crate) fn render(
    view: &mut WorkspaceView,
    _window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    v_flex()
        .size_full()
        .bg(theme.background)
        .text_color(theme.foreground)
        .child(material_tabs(view, cx))
        .child(super::super::pages::materials::render_reader(view, cx))
        .into_any_element()
}
