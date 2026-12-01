//! 阅读窗口的外壳。
//!
//! 只装读材料需要的东西：材料页签、正文、大纲、材料详情、页级检索。
//! **没有**左导航、Agent 面板、状态栏——那些留在主窗口。这一层只做布局，
//! 正文与选区仍由 `WorkspaceView` 的阅读状态驱动（`pages::materials::render_reader`）。

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, button::Button, h_flex, v_flex,
};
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
    let menu_at = view.selection_menu;
    let mut root = v_flex()
        .size_full()
        .relative()
        .bg(theme.background)
        .text_color(theme.foreground)
        .child(material_tabs(view, cx))
        .child(super::super::pages::materials::render_reader(view, cx));
    if let Some(at) = menu_at {
        root = root
            // 先铺一层透明挡板：点空白处收起菜单，不必再按一次 Esc。
            .child(div().absolute().inset_0().on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_selection_menu(cx)),
            ))
            .child(selection_menu(view, at, cx));
    }
    root.into_any_element()
}

/// 右键操作栏。动作与常驻选区条同一组，只是出现在指针旁边。
fn selection_menu(
    view: &WorkspaceView,
    at: gpui::Point<gpui::Pixels>,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let has_text = !view.selection_text.trim().is_empty();
    let mut panel = v_flex()
        .absolute()
        .left(at.x)
        .top(at.y)
        .p_1()
        .gap_1()
        .rounded(px(6.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.sidebar)
        .shadow_lg()
        .text_xs()
        // 点菜单本身不该穿透到下面的挡板。
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|_, _, _, cx| cx.stop_propagation()),
        );

    panel = panel.child(
        div()
            .px_2()
            .text_color(theme.muted_foreground)
            .child(if has_text {
                format!("已选 {} 字", view.selection_text.chars().count())
            } else {
                "这一行没有文字".to_string()
            }),
    );
    for (id, label, enabled) in [
        ("menu-copy", "复制", has_text),
        ("menu-formula", "识别公式", has_text),
        ("menu-translate", "翻译", has_text),
        ("menu-search", "按选区搜概念", has_text),
    ] {
        panel = panel.child(
            Button::new(id)
                .xsmall()
                .outline()
                .label(label)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_selection_menu(cx);
                    match id {
                        "menu-copy" => this.copy_selection(cx),
                        "menu-formula" => this.recognize_formula(cx),
                        "menu-translate" => this.translate_selection(cx),
                        _ => this.lookup_selection_in_knowledge(window, cx),
                    }
                })),
        );
    }
    panel.into_any_element()
}
