//! 视觉层的源码 lint：把"编译过、测试绿、但屏幕上什么都没有"的形状挡在 CI 里。
//!
//! 为什么需要这个（真实事故，2026-12-08）：`night_sky` 用
//! `canvas(...).absolute().size_full()` 画夜空渐变，从上线那天起**一次都没画出来过**。
//! 编译通过、`debug_bounds` 量得到 1920×1080、所有测试全绿，屏幕上却是一块平底色。同类还有一次：页面的 `.bg(theme.background)` 把先画的
//! 夜空整块盖住，代码逐行读没有任何问题。
//!
//! 这类错误 `debug_bounds` 抓不到（布局对、像素没有），所以用两条**文本规则**守住：
//!
//! 1. `canvas` 不得与 `absolute` 同用 —— 绝对定位下 `canvas` 的 paint 闭包拿到的
//!    `bounds` 会算成 0（元素有 bounds，就是不出像素）。要绝对定位就用纯色 div。
//! 2. 页面/画布层的根节点不得铺 `theme.background` —— 它会盖住先画的背景层。
//!
//! 两条都写成**纯函数 + 对真实源码跑**：函数本身有 bug 形状的用例（喂一段坏代码，
//! 必须报出来），真实源码干净则由同一条测试保证。这样 lint 自己不会悄悄失效。

/// `canvas(` 之后多少字符内算"同一个 builder 链"。builder 链一般 5–15 行，
/// 500 字符足够覆盖，也不至于跨到下一个元素。
const CHAIN_WINDOW: usize = 500;

/// 找出「`canvas` 与 `absolute` 同用」的位置（返回 `canvas` 出现的字节偏移）。
pub(crate) fn canvas_with_absolute(src: &str) -> Vec<usize> {
    let cleaned = code_only(src);
    let src = cleaned.as_str();
    let mut hits = Vec::new();
    let mut cursor = 0;
    while let Some(rel) = src[cursor..].find("canvas(") {
        let at = cursor + rel;
        let mut end = (at + CHAIN_WINDOW).min(src.len());
        // 不能切在汉字中间：往前退到最近的 char 边界。
        while end > at && !src.is_char_boundary(end) {
            end -= 1;
        }
        // 只看这条链的起点到链尾：从 canvas( 往后到下一个 `;` 或 `}` 为止。
        let tail = &src[at..end];
        let chain_end = tail
            .find(";\n")
            .or_else(|| tail.find("\n    }"))
            .unwrap_or(tail.len());
        let chain = &tail[..chain_end];
        if chain.contains(".absolute()") {
            hits.push(at);
        }
        cursor = at + "canvas(".len();
    }
    hits
}

/// 去掉行注释后的源码。
///
/// 必须先去注释：模块文档里正在讲"这个形状是错的"，照着文本一搜就自己把自己判红。
fn code_only(src: &str) -> String {
    src.lines()
        .map(|line| match line.find("//") {
            Some(ix) => &line[..ix],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 封面选中态是否"填 + 描边"，而不是只换描边颜色。
///
/// 形状：`selected` 分支里必须同时出现一层半透明填色和 2px 描边。
/// 事故（2026-12-08 用户）：选中只把 1px 描边换成星光蓝，**白色封面上几乎看不见**。
fn selection_fills_and_rings(src: &str) -> bool {
    let cleaned = code_only(src);
    // 只看"选中才画"的那一段：从 `.when(selected` 到链尾。
    let Some(at) = cleaned.find(".when(selected") else {
        return false;
    };
    let tail = &cleaned[at..];
    let end = tail
        .find(
            ";
",
        )
        .unwrap_or(tail.len());
    let chain = &tail[..end];
    chain.contains(".bg(") && chain.contains(".border_2()")
}

/// 同一条 builder 链上的豁免标记。浮层卡片（下拉框、菜单）**必须**有不透明底，
/// 否则会透出下面的正文——那种地方写这一句，让 lint 放行。
const ALLOW: &str = "visual-lint: allow";

/// 找出"铺了 `theme.background` 且没有豁免标记"的行号（1 起）。
///
/// 背景层被盖住这个形状只能靠线索判断：页面根节点铺底色 = bug，
/// 浮层卡片铺底色 = 必须。所以规则是"要么别写，要么写下为什么"。
pub(crate) fn background_paint_lines(src: &str) -> Vec<usize> {
    src.lines()
        .enumerate()
        .filter(|(_, line)| line.contains(".bg(theme.background)") && !line.contains(ALLOW))
        .map(|(ix, _)| ix + 1)
        .collect()
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob。
    use std::prelude::v1::test;

    use super::*;

    /// 事故原文的形状必须被认出来。
    #[test]
    fn a_canvas_that_is_absolutely_positioned_is_reported() {
        let bad = r#"
            let sky = canvas(
                |_, _, _| {},
                |bounds, _, window, cx| { window.paint_quad(..); },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
        "#;
        assert_eq!(
            canvas_with_absolute(bad).len(),
            1,
            "绝对定位的 canvas 应该报错"
        );
    }

    /// 显式像素尺寸、且不绝对定位的 canvas 是正常写法（阅读器选区高亮就是它）。
    #[test]
    fn a_plain_canvas_is_fine() {
        let good = r#"
            let canvas = canvas(
                move |bounds, _, _| { bounds_for_layout.borrow_mut().insert(index, bounds); },
                move |_, _, window, _| { window.paint_quad(..); },
            );
            v_flex().child(canvas)
        "#;
        assert!(
            canvas_with_absolute(good).is_empty(),
            "普通 canvas 不该被误报"
        );
    }

    /// 纯色 div 的绝对定位没问题——夜空与地平线现在就是这么画的。
    #[test]
    fn an_absolutely_positioned_div_is_fine() {
        let good = r#"
            div().absolute().top_0().left_0().size_full().bg(theme.background)
        "#;
        assert!(canvas_with_absolute(good).is_empty());
    }

    /// 只换描边色 = 白色封面上看不见，必须填一层 + 2px 环。
    #[test]
    fn a_selection_that_only_recolours_the_border_is_reported() {
        let bad = r#"
            .border_color(if selected { theme.accent } else { theme.border })
        "#;
        assert!(!selection_fills_and_rings(bad), "只换描边色应该被判为不够");

        let good = r#"
            .when(selected, |this| {
                this.child(div().absolute().inset_0().bg(theme.accent.opacity(0.16)).border_2())
            })
        "#;
        assert!(selection_fills_and_rings(good));
    }

    #[test]
    fn a_page_background_is_reported() {
        assert_eq!(
            background_paint_lines("v_flex().bg(theme.background)"),
            vec![1]
        );
        assert!(background_paint_lines("v_flex().bg(theme.surface)").is_empty());
    }

    /// 浮层卡片要能写豁免，否则规则会把"必须不透明"的地方也判成错。
    #[test]
    fn an_explicit_allow_marker_lets_a_popover_through() {
        let popover = "div().bg(theme.background) // visual-lint: allow —— 浮层要挡住正文";
        assert!(background_paint_lines(popover).is_empty());
    }

    // ── 对真实源码跑：这两条是真正的门 ──

    const SHELL: &str = include_str!("shell/mod.rs");
    const BACKDROP: &str = include_str!("shell/backdrop.rs");
    const VIEW: &str = include_str!("reading/view.rs");
    const READER_PANE: &str = include_str!("reader_pane.rs");
    const CHAT: &str = include_str!("chat.rs");
    const KNOWLEDGE: &str = include_str!("knowledge.rs");
    const MATERIALS: &str = include_str!("pages/materials.rs");
    const LEARNING: &str = include_str!("pages/learning.rs");
    const SETTINGS: &str = include_str!("pages/settings.rs");

    #[test]
    fn no_canvas_is_absolutely_positioned() {
        for (name, src) in [
            ("shell/mod.rs", SHELL),
            ("shell/backdrop.rs", BACKDROP),
            ("reading/view.rs", VIEW),
            ("reader_pane.rs", READER_PANE),
            ("chat.rs", CHAT),
        ] {
            let hits = canvas_with_absolute(src);
            assert!(
                hits.is_empty(),
                "{name} 里有 {} 处 `canvas` 与 `absolute` 同用（偏移 {:?}）。\
                 绝对定位下 canvas 的 bounds 会算成 0，画不出来——用纯色 div，\
                 或者给它显式像素尺寸并放进 in-flow 容器。",
                hits.len(),
                hits
            );
        }
    }

    #[test]
    fn page_roots_do_not_paint_a_background() {
        for (name, src) in [
            ("chat.rs", CHAT),
            ("knowledge.rs", KNOWLEDGE),
            ("pages/materials.rs", MATERIALS),
            ("pages/learning.rs", LEARNING),
            ("pages/settings.rs", SETTINGS),
        ] {
            let lines = background_paint_lines(src);
            assert!(
                lines.is_empty(),
                "{name} 第 {lines:?} 行铺了 `theme.background`：它会盖住先画的夜空层。\
                 页面要透明，让整窗的背景透上来；浮层卡片确实需要不透明底时，\
                 在那一行末尾写 `// visual-lint: allow` 并说明理由。"
            );
        }
    }

    /// 封面选中态必须是「填 + 环」（用户 2026-12-08：白封面上看不见）。
    #[test]
    fn library_selection_fills_and_rings() {
        let library = include_str!("library.rs");
        assert!(
            selection_fills_and_rings(library),
            "材料库封面选中态只有描边颜色变化：白色封面上看不见。\
             选中要「整块被填住 + 一圈描边」（规格 §5 规则 2）。"
        );
    }

    #[test]
    fn chat_toolbar_owns_the_only_tab_divider() {
        let chat = code_only(CHAT);
        let toolbar = chat
            .split_once("fn chat_body(")
            .unwrap()
            .1
            .split_once("self.workspace_tabs(cx)")
            .unwrap()
            .0;
        assert_eq!(toolbar.matches(".border_b_1()").count(), 1);

        let tabs = code_only(include_str!("shell/tabs.rs"));
        let strip = tabs
            .split_once("fn tab_strip(")
            .unwrap()
            .1
            .split_once(".child(")
            .unwrap()
            .0;
        assert_eq!(strip.matches(".border_b_1()").count(), 1);
        let compact: String = strip.split_whitespace().collect();
        assert!(
            compact
                .split_once(".when(sink==TabSink::Reader,")
                .and_then(|(_, body)| body.split_once('}'))
                .is_some_and(|(reader, _)| reader.contains(".border_b_1()")),
            "仅阅读窗口需要页签底边，对话工具栏已有整行分隔线"
        );
    }

    #[test]
    fn both_windows_use_a_single_solid_canvas() {
        for src in [SHELL, include_str!("shell/reader.rs")] {
            assert!(src.contains(".bg(theme.background)"));
            assert!(!src.contains("backdrop::night_sky") && !src.contains("backdrop::horizon"));
        }
        assert!(!BACKDROP.contains("linear_gradient"));
    }
}

#[test]
fn context_menus_share_panel_and_icon_rows() {
    fn shared(src: &str, panel: &str) -> bool {
        let code = code_only(src);
        code.contains(panel) && code.contains("context_action(") && !code.contains("Button::new(")
    }
    assert!(!shared(
        "AnchoredMenu::context(); Button::new(id)",
        "AnchoredMenu::context("
    ));
    for (src, start) in [
        (include_str!("pages/knowledge.rs"), "fn row_menu_overlay("),
        (
            include_str!("shell/navigation.rs"),
            "fn session_menu_overlay(",
        ),
    ] {
        let body = src
            .split_once(start)
            .unwrap()
            .1
            .split("\n}")
            .next()
            .unwrap();
        assert!(shared(body, "AnchoredMenu::context("), "{start}");
    }
    let reader = include_str!("reading/view.rs")
        .split_once("fn selection_menu_overlay(")
        .unwrap()
        .1
        .split("\n    }")
        .next()
        .unwrap();
    assert!(shared(reader, "context_panel("));
    let overlay = code_only(include_str!("shell/overlay.rs"));
    assert!(overlay.contains("Some(title) => context_panel("));
    assert!(overlay.contains(".border_b_1()") && overlay.contains(".path(icon.path())"));
}

#[test]
fn library_file_action_belongs_only_to_the_library_header() {
    let header = include_str!("pages/materials.rs");
    assert_eq!(header.matches(".label(\"选择文件…\")").count(), 1);
    for source in [
        include_str!("shell/app_bar.rs"),
        include_str!("library.rs"),
        include_str!("shell/import_dialog.rs"),
    ] {
        for stale in [
            "app-import",
            "pick-pdf",
            "import-pdf",
            "import-pick",
            "show-directory",
            "open_material_picker(",
            "选择文件…\")",
        ] {
            assert!(!source.contains(stale), "重复的目录或文件入口 {stale}");
        }
    }
}

#[test]
fn picker_list_and_footer_have_separate_layout_regions() {
    let source = include_str!("folder_picker.rs");
    let list = source
        .split_once("fn entries(")
        .unwrap()
        .1
        .split_once("fn footer(")
        .unwrap()
        .0;
    assert!(list.contains(".overflow_y_scroll()") && list.contains(".min_h(px(0.))"));
    assert!(!list.contains("picker-footer"));
    let panel = source.split_once("let panel = v_flex()").unwrap().1;
    assert!(
        panel.contains(".child(entries(view, picker, cx))")
            && panel.contains(".child(footer(view, picker, width, cx))")
    );
}

#[test]
fn picker_confirm_uses_local_colors_only_when_enabled() {
    let source = include_str!("folder_picker.rs");
    let choose = source
        .split_once("Button::new(\"picker-choose\")")
        .unwrap()
        .1
        .split_once(".on_click(")
        .unwrap()
        .0;
    let compact: String = choose.split_whitespace().collect();
    let (before, branch) = compact
        .split_once(".when(picker.selected.is_some(),|button|{")
        .expect("局部按钮样式必须受选中状态控制");
    let (enabled, after) = branch.split_once("})").unwrap();
    assert!(before.contains(".primary()"));
    for style in [
        ".custom(picker_confirm_style(cx))",
        ".bg(theme.button_primary)",
    ] {
        assert!(enabled.contains(style), "启用时缺少 {style}");
        assert!(
            !before.contains(style) && !after.contains(style),
            "禁用时不能覆盖 {style}"
        );
    }
    assert!(after.contains(".disabled(picker.selected.is_none())"));
}

#[test]
fn section_titles_show_full_text_without_delayed_overlays() {
    let section = include_str!("dialogue.rs")
        .split_once("for section in parts {")
        .unwrap()
        .1
        .split_once("if expanded &&")
        .unwrap()
        .0;
    assert!(
        !section.contains(".tooltip("),
        "分节标题上不应延迟弹出同名提示"
    );
    assert!(!section.contains("truncate("));
    assert!(section.contains(".text_color(theme.foreground)"));
    for state in [".hover(", ".active(", ".bg("] {
        assert!(!section.contains(state), "标题颜色不应随交互而变化 {state}");
    }
    assert!(section.contains(".text_size(") && section.contains(".font_weight("));
}

#[test]
fn answer_rows_omit_concept_shortcuts() {
    let row = include_str!("chat.rs")
        .split_once("fn message_row(")
        .unwrap()
        .1
        .split_once("fn open_source(")
        .unwrap()
        .0;
    for shortcut in ["打开概念目录", "查看相关概念", "related-{}"] {
        assert!(
            !row.contains(shortcut),
            "回答下方不应显示概念快捷按钮 {shortcut}"
        );
    }
}
