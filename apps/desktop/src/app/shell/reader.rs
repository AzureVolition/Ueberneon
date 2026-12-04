//! 阅读窗口的外壳。
//!
//! 只装读材料需要的东西：材料页签、正文、大纲、材料详情、页级检索。
//! **没有**左导航、Agent 面板、状态栏——那些留在主窗口。这一层只做布局，
//! 正文与选区仍由 `WorkspaceView` 的阅读状态驱动（`pages::materials::render_reader`）。

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, button::Button, v_flex,
};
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
    let menu_at = view.selection_menu;
    // 外壳的底色跟主窗口一致（画布），纸张交给内容区自己铺——
    // 否则页签条（外壳）会浮在一块纸色的底上，两个窗口的边框对不上。
    let mut root = v_flex()
        .size_full()
        .relative()
        .bg(theme.background)
        .text_color(theme.foreground)
        .child(material_tabs(view, cx))
        .child(super::super::pages::materials::render_reader(view, cx))
        // `⋯` 的菜单挂在这一层：页签栏用的是主窗口那一条，浮层也得有人画。
        // 阅读窗口没有拆窗落点，所以那句"拖到正文区域"的提示隐去。
        .child(super::tabs::tab_menu_overlay(
            view,
            super::tabs::TabStripMode::READER,
            window,
            cx,
        ));
    if let Some(at) = menu_at {
        let origin = menu_origin(at, window.viewport_size());
        root = root
            // 先铺一层透明挡板：点空白处收起菜单，不必再按一次 Esc。
            .child(div().absolute().inset_0().on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_selection_menu_from_backdrop(cx)),
            ))
            .child(selection_menu(view, origin, cx));
    }
    root.into_any_element()
}

/// 菜单尺寸的保守估计（条目与内边距固定），只用于贴边夹取。
const MENU_W: f32 = 176.0;
const MENU_H: f32 = 168.0;
/// 菜单与指针的间距：**不压住你右键点到的那个词**。
const MENU_GAP: f32 = 12.0;
const VIEWPORT_MARGIN: f32 = 8.0;

/// 指针 → 菜单左上角。
///
/// 两个约束：① 从指针右下各 12px 起算；② 贴边时整体向内收，不能有一半在窗口外。
/// 以前是 `.left(at.x).top(at.y)`——菜单左上角就是指针本身，把你正在看的那行
/// 整个盖住，且靠近窗口右/下边时会被裁掉一半。
///
/// 夹取用的是窗口视口而不是阅读区的实际边界：阅读区里还有大纲/详情侧栏，
/// 所以贴侧栏右侧时可能压到侧栏一点点。旧世界同样按视口夹取
/// （旧世界 `reader_panel.rs`），这里保持一致；
/// 等布局能把阅读区 bounds 报出来再收紧。
fn menu_origin(
    at: gpui::Point<gpui::Pixels>,
    viewport: gpui::Size<gpui::Pixels>,
) -> gpui::Point<gpui::Pixels> {
    let max_x = (viewport.width.as_f32() - MENU_W - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN);
    let max_y = (viewport.height.as_f32() - MENU_H - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN);
    gpui::point(
        gpui::px((at.x.as_f32() + MENU_GAP).clamp(VIEWPORT_MARGIN, max_x)),
        gpui::px((at.y.as_f32() + MENU_GAP).clamp(VIEWPORT_MARGIN, max_y)),
    )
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

#[cfg(test)]
mod tests {
    // 不要写 `use super::*;`：`reader.rs` 顶部有 `use gpui_kit::*;`，那个 glob
    // 里带一个叫 `test` 的宏，被带进来之后 `#[test]` 会递归展开到爆
    // （报错：recursion limit reached while expanding `#[test]`）。只引名字。
    use super::{MENU_H, MENU_W, VIEWPORT_MARGIN, menu_origin};

    fn origin(at: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
        let p = menu_origin(
            gpui::point(gpui::px(at.0), gpui::px(at.1)),
            gpui::size(gpui::px(viewport.0), gpui::px(viewport.1)),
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
        assert!(y + MENU_H <= 800.0 - VIEWPORT_MARGIN + 0.01, "y={y}");
    }

    /// 窗口比菜单还小时，夹到左上内边距，不能算出负数坐标。
    #[test]
    fn menu_survives_a_window_smaller_than_itself() {
        let (x, y) = origin((500.0, 400.0), (120.0, 100.0));
        assert_eq!((x, y), (VIEWPORT_MARGIN, VIEWPORT_MARGIN));
    }
}
