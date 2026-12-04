//! 阅读窗口的外壳。
//!
//! 只装读材料需要的东西：材料页签、正文、大纲、材料详情、页级检索，以及一条
//! 30px 的底栏（页码 / 进度 / 缩放）。**没有**左导航与 Agent 面板——那些留在主窗口。
//! 这一层只做布局，
//! 正文与选区仍由 `WorkspaceView` 的阅读状态驱动（`pages::materials::render_reader`）。

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

use super::super::theme::DesignTokens as _;
use super::super::{TabKind, WorkspaceView};

/// 这个窗口的页签栏：**就是主窗口那一条**（`tabs::workspace_tabs`）。
///
/// 以前这里自己画了一条（裸 `div().child(title)`），于是主窗口 2026-11-25 那次
/// 「标题限宽 + 省略号 + 悬停看全名 + 溢出可用性」的修复全漏了：长书名把页签撑爆、
/// `×` 被挤出窗口。同一份 UI 写两遍，修一份漏一份——现在只留一份。
fn material_tabs(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    let mut strip = v_flex().w_full().flex_none();
    strip = strip.child(super::tabs::workspace_tabs(
        view,
        super::tabs::TabStripMode::READER,
        super::tabs::TabSink::Reader,
        cx,
    ));
    // 页签全关之后主窗口那条只剩 `⋯`：这个窗口要告诉用户去哪儿开材料。
    if view
        .tabs
        .iter()
        .all(|t| !matches!(t.kind, TabKind::Material { .. }))
    {
        strip = strip.child(
            div()
                .px_3()
                .py_2()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("没有打开的材料。在主窗口材料库里双击一份材料。"),
        );
    }
    // 状态不占一条状态栏：贴在页签栏下面，有话说才出现。
    if !view.status.is_empty() {
        strip = strip.child(
            div()
                .px_3()
                .pb_1()
                .text_xs()
                .text_color(theme.text_muted())
                .child(view.status.clone()),
        );
    }
    strip.into_any_element()
}

pub(crate) fn render(
    view: &mut WorkspaceView,
    window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let theme = cx.theme().clone();
    // 外壳的底色跟主窗口一致（画布），纸张交给内容区自己铺——
    // 否则页签条（外壳）会浮在一块纸色的底上，两个窗口的边框对不上。
    let mut root = v_flex()
        .size_full()
        .relative()
        .bg(theme.background)
        .text_color(theme.foreground)
        .child(material_tabs(view, cx))
        .child(super::super::pages::materials::render_reader(view, cx))
        .child(status_bar(view, cx))
        // `⋯` 的菜单挂在这一层：页签栏用的是主窗口那一条，浮层也得有人画。
        // 阅读窗口没有拆窗落点，所以那句"拖到正文区域"的提示隐去。
        .child(super::tabs::tab_menu_overlay(
            view,
            super::tabs::TabStripMode::READER,
            super::tabs::TabSink::Reader,
            window,
            cx,
        ));
    // 右键操作栏：实现在阅读面板里（一份），挂点在这里（窗口根 = 窗口坐标；
    // 挂进面板容器会被面板原点整体偏移）。
    root = root.child(view.selection_menu_overlay(window, cx));
    root.into_any_element()
}

/// 阅读窗口的底栏：页码、进度、缩放。
///
/// 这三样回答的是"我在哪、看多大"——状态，不是命令。它们原来挤在工具栏里，
/// 和「大纲 / 详情 / 重新解析」混在一起，工具栏就变成了两种东西的杂货铺。
///
/// 30px，与主窗口状态栏同高同色：两个窗口的上边缘和下边缘各自对齐。
fn status_bar(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    use gpui_kit::component::{Sizable as _, button::Button};

    let theme = cx.theme().clone();
    let current = view.current_material.and_then(|ix| view.materials.get(ix));
    let pages = current.map(|m| m.pages).unwrap_or(0);
    let is_snapshot = current.map(|m| view.material.viewer_kind(&m.material.material_type))
        == Some(Some(ueberneon_material::ViewerKind::Text));
    let blocks = current.map(|m| m.blocks).unwrap_or(0);

    let mut bar = h_flex()
        .w_full()
        .h(crate::app::geometry::status_bar_height())
        .flex_none()
        .px_3()
        .gap_2()
        .bg(theme.sidebar)
        .border_t_1()
        .border_color(theme.border)
        .text_xs()
        .text_color(theme.muted_foreground);

    if is_snapshot {
        bar = bar.child(format!("{blocks} 段"));
    } else {
        let progress = if pages == 0 {
            0.0
        } else {
            ((view.reader.page_index + 1) as f32 / pages as f32).clamp(0.0, 1.0)
        };
        bar = bar
            .child(
                Button::new("reader-prev")
                    .xsmall()
                    .outline()
                    .label("◀")
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(-1, cx))),
            )
            .child(format!(
                "第 {}/{} 页",
                (view.reader.page_index + 1).min(pages),
                pages
            ))
            .child(
                Button::new("reader-next")
                    .xsmall()
                    .outline()
                    .label("▶")
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(1, cx))),
            )
            // 进度：一条 2px 的线加一个点。深度不靠文字重复一遍。
            .child(
                div()
                    .flex_1()
                    .min_w(px(80.))
                    .h(px(2.))
                    .rounded(px(2.))
                    .bg(theme.border)
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h(px(2.))
                            .rounded(px(2.))
                            .bg(theme.primary)
                            .w(gpui::relative(progress)),
                    ),
            )
            .child(
                Button::new("reader-zoom-out")
                    .xsmall()
                    .outline()
                    .label("−")
                    .on_click(cx.listener(|this, _, _, cx| this.set_reader_zoom(-0.25, cx))),
            )
            .child(format!("{:.0}%", view.reader.reader_zoom * 100.0))
            .child(
                Button::new("reader-zoom-in")
                    .xsmall()
                    .outline()
                    .label("+")
                    .on_click(cx.listener(|this, _, _, cx| this.set_reader_zoom(0.25, cx))),
            );
    }

    bar.into_any_element()
}
