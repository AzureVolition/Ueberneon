//! 阅读窗口的外壳。
//!
//! 只装读材料需要的东西：材料页签 + **阅读面板**。正文、大纲、页级检索、底栏、
//! 右键浮层全在 `ReaderPane` 里——对话内阅读器嵌的也是同一个实体，所以这里
//! 没有第二份实现，也没有"渲染前先把状态换进来"这一步。
//!
//! **没有**左导航与 Agent 面板——那些留在主窗口。

use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::*;

use super::super::WorkspaceView;
use super::super::theme::DesignTokens as _;

/// 这个窗口的页签栏：**就是主窗口那一条**（`tabs::workspace_tabs`）。
///
/// 以前这里自己画了一条（裸 `div().child(title)`），于是主窗口 2026-11-25 那次
/// 「标题限宽 + 省略号 + 悬停看全名 + 溢出可用性」的修复全漏了：长书名把页签撑爆、
/// `×` 被挤出窗口。同一份 UI 写两遍，修一份漏一份——现在只留一份。
fn material_tabs(view: &WorkspaceView, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let theme = cx.theme().clone();
    // 透明标题栏：三个红绿灯浮在左上角，页签栏要给它们让出位置。
    let mut strip = v_flex()
        .w_full()
        .flex_none()
        .pl(px(super::super::TRAFFIC_LIGHTS_W));
    strip = strip.child(super::tabs::workspace_tabs(
        view,
        super::tabs::TabStripMode::READER,
        super::tabs::TabSink::Reader,
        cx,
    ));
    // 页签全关之后主窗口那条只剩 `⋯`：这个窗口要告诉用户去哪儿开材料。
    if view.reader_pane().read(cx).state.tabs.is_empty() {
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
    // 外壳的底色跟主窗口一致（画布），纸张交给面板自己铺——
    // 否则页签条（外壳）会浮在一块纸色的底上，两个窗口的边框对不上。
    v_flex()
        .size_full()
        .relative()
        // 兜底底色：与主窗口同一套（夜空画不出来时不会闪白）。
        .bg(theme.background)
        .text_color(theme.foreground)
        // 夜空与主窗口同一份实现，不各写一遍。
        .child(super::backdrop::night_sky())
        .child(material_tabs(view, cx))
        // 正文、大纲、检索、底栏、右键浮层都在面板里（同一个实体，两个宿主共用）。
        .child(view.reader_pane().clone())
        // `⋯` 的菜单挂在这一层：页签栏用的是主窗口那一条，浮层也得有人画。
        // 阅读窗口没有拆窗落点，所以那句"拖到正文区域"的提示隐去。
        .child(super::tabs::tab_menu_overlay(
            view,
            super::tabs::TabStripMode::READER,
            super::tabs::TabSink::Reader,
            window,
            cx,
        ))
        // 地平线压在最上面（状态栏之下用 in-flow，跟主窗口一致）。
        .child(super::backdrop::horizon_glow(cx))
        .child(super::backdrop::horizon_line(cx))
        .into_any_element()
}
