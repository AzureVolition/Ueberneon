//! 设计令牌：全应用唯一的颜色来源。
//!
//! UI 规范要求语义令牌而不是散落的十六进制值。gpui-kit 的 `ThemeColor`
//! 已经有一组语义字段（background / surface / border / …），这里把规范里的
//! 调色板投影到它上面；规范里有、主题里没有的几个（surface-secondary、
//! surface-hover、text-muted）通过 [`DesignTokens`] 暴露，避免各页面自己
//! 再定义一套颜色。
//!
//! **只有一个主题。** 浅色在 2026-12-04 被删掉：这个应用是深色环境里的阅读器，
//! 两套调色板只会让"这个色该取哪一份"变成每次都要回答的问题。
//!
//! 装主题必须分两步：`Theme::change` 会先加载注册主题、把颜色覆盖回默认值，
//! 颜色只能在第二步写。见 [`apply`]。

use gpui_kit::component::{Theme, ThemeColor, ThemeMode};
use gpui_kit::*;

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// 调色板。只有一份（深色），没有第二套。
struct Palette {
    background: u32,
    surface: u32,
    surface_secondary: u32,
    surface_hover: u32,
    border: u32,
    text_primary: u32,
    text_secondary: u32,
    text_muted: u32,
    accent: u32,
    accent_hover: u32,
    accent_soft: u32,
    success: u32,
    warning: u32,
    danger: u32,
    info: u32,
}

const PALETTE: Palette = Palette {
    background: 0x20231F,
    surface: 0x292D28,
    surface_secondary: 0x30352F,
    surface_hover: 0x373D36,
    border: 0x41473F,
    text_primary: 0xE6E8E2,
    text_secondary: 0xA4AA9F,
    text_muted: 0x81887D,
    accent: 0x91AD9E,
    accent_hover: 0xA8C0B1,
    accent_soft: 0x35443A,
    success: 0x7FB393,
    warning: 0xD3AD70,
    danger: 0xD47E76,
    info: 0x8AA9C4,
};

fn palette() -> &'static Palette {
    &PALETTE
}

/// 本应用额外的语义令牌。gpui-kit 的 `ThemeColor` 已经覆盖了大部分；
/// 这三个是规范明确要求、但组件主题没有对应字段的。
pub trait DesignTokens {
    /// 次级面板背景（侧栏里的筛选项、代码块底色）。
    fn surface_secondary(&self) -> Hsla;
    /// 悬停背景。比 `surface_secondary` 深一档，用于列表行。
    fn surface_hover(&self) -> Hsla;
    /// 最弱一级文字：时间戳、提示。
    fn text_muted(&self) -> Hsla;
    /// 品牌色的浅底，用于选中行与 Agent 气泡。
    fn accent_soft(&self) -> Hsla;
}

impl DesignTokens for Theme {
    fn surface_secondary(&self) -> Hsla {
        hex(PALETTE.surface_secondary)
    }

    fn surface_hover(&self) -> Hsla {
        hex(PALETTE.surface_hover)
    }

    fn text_muted(&self) -> Hsla {
        hex(PALETTE.text_muted)
    }

    fn accent_soft(&self) -> Hsla {
        hex(PALETTE.accent_soft)
    }
}

/// 把调色板投影到组件主题上。
fn color_theme(base: ThemeColor) -> ThemeColor {
    let p = palette();
    let mut c = base;

    let accent = hex(p.accent);
    let accent_fg = hex(p.background);
    let success = hex(p.success);
    let warning = hex(p.warning);
    let danger = hex(p.danger);
    let info = hex(p.info);

    c.background = hex(p.background);
    c.foreground = hex(p.text_primary);
    c.popover = hex(p.surface);
    c.popover_foreground = hex(p.text_primary);
    c.border = hex(p.border);
    c.input = hex(p.border);
    c.ring = accent;
    c.caret = accent;
    // 选区高亮必须**半透明**：它直接盖在 PDF 位图上，不透明色块会把选中的字整个吃掉。
    // 旧世界用的是 `rgba(98,177,255,0.38)`（旧世界 `style.css`）。
    // 这里跟品牌色走，取 28%：白底上能看出范围，黑字仍然清楚。
    c.selection = accent.opacity(0.28);
    c.muted = hex(p.surface_secondary);
    c.muted_foreground = hex(p.text_secondary);
    c.accent = accent;
    c.accent_foreground = accent_fg;
    c.primary = accent;
    c.primary_foreground = accent_fg;
    c.primary_hover = hex(p.accent_hover);
    c.primary_active = hex(p.accent_hover);
    c.secondary = hex(p.surface_secondary);
    c.secondary_foreground = hex(p.text_primary);
    c.secondary_hover = hex(p.surface_hover);
    c.secondary_active = hex(p.surface_hover);
    c.success = success;
    c.success_foreground = accent_fg;
    c.warning = warning;
    c.warning_foreground = accent_fg;
    c.danger = danger;
    c.danger_foreground = accent_fg;
    c.info = info;
    c.info_foreground = accent_fg;
    c.link = accent;
    c.link_hover = hex(p.accent_hover);

    c.sidebar = hex(p.surface);
    c.sidebar_foreground = hex(p.text_primary);
    c.sidebar_border = hex(p.border);
    c.sidebar_accent = hex(p.accent_soft);
    c.sidebar_accent_foreground = accent;
    c.sidebar_primary = accent;
    c.sidebar_primary_foreground = accent_fg;
    c.title_bar = hex(p.surface);
    c.title_bar_border = hex(p.border);
    c.status_bar = hex(p.surface);
    c.status_bar_border = hex(p.border);
    c.tab_bar = hex(p.background);
    c.tab_active = hex(p.surface);
    c.tab_active_foreground = hex(p.text_primary);
    c.tab_foreground = hex(p.text_secondary);
    c.tab = hex(p.surface);
    c.list = hex(p.surface);
    c.list_hover = hex(p.surface_hover);
    c.list_active = hex(p.accent_soft);
    c.list_active_border = accent;
    c.list_even = hex(p.surface_secondary);
    c.list_head = hex(p.surface_secondary);
    c.table = hex(p.surface);
    c.table_hover = hex(p.surface_hover);
    c.table_active = hex(p.accent_soft);
    c.table_active_border = accent;
    c.table_head = hex(p.surface_secondary);
    c.table_head_foreground = hex(p.text_secondary);
    c.table_row_border = hex(p.border);
    c.scrollbar = hex(p.background);
    c.scrollbar_thumb = hex(p.border);
    c.scrollbar_thumb_hover = hex(p.text_muted);
    c.progress_bar = accent;
    c.switch = accent;
    c.switch_thumb = accent_fg;
    c.slider_bar = accent;
    c.slider_thumb = accent;

    c.green = success;
    c.green_light = success;
    c.yellow = warning;
    c.yellow_light = warning;
    c.red = danger;
    c.red_light = danger;
    c.blue = info;
    c.blue_light = info;

    c.button = hex(p.surface);
    c.button_hover = hex(p.surface_hover);
    c.button_active = hex(p.surface_hover);
    c.button_foreground = hex(p.text_primary);
    c.button_primary = accent;
    c.button_primary_hover = hex(p.accent_hover);
    c.button_primary_active = hex(p.accent_hover);
    c.button_primary_foreground = accent_fg;
    c.button_secondary = hex(p.surface_secondary);
    c.button_secondary_hover = hex(p.surface_hover);
    c.button_secondary_active = hex(p.surface_hover);
    c.button_secondary_foreground = hex(p.text_primary);
    c.button_danger = danger;
    c.button_danger_hover = danger;
    c.button_danger_active = danger;
    c.button_danger_foreground = accent_fg;
    c.button_success = success;
    c.button_success_foreground = accent_fg;
    c.button_warning = warning;
    c.button_warning_foreground = accent_fg;
    c.button_info = info;
    c.button_info_foreground = accent_fg;
    c.group_box = hex(p.surface);
    c.group_box_foreground = hex(p.text_primary);
    c.description_list_label = hex(p.surface_secondary);
    c.description_list_label_foreground = hex(p.text_secondary);
    c.skeleton = hex(p.surface_secondary);
    c.overlay = hex(0x000000);

    c
}

/// 应用主题。先换模式，再写颜色——`Theme::change` 会把颜色覆盖回默认值。
pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let base = (*ThemeColor::dark()).clone();
    Theme::update(cx, |theme| {
        theme.colors = color_theme(base);
        theme.radius = px(6.);
        theme.radius_lg = px(8.);
        theme.shadow = false;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` proc macro into scope; an explicit
    // import outranks the glob so `#[test]` means the built-in one again.
    use std::prelude::v1::test;

    #[test]
    fn palettes_match_the_specified_tokens() {
        assert_eq!(PALETTE.background, 0x20231F);
        assert_eq!(PALETTE.accent, 0x91AD9E);
    }

    #[test]
    fn every_token_is_projected_onto_the_component_theme() {
        let c = color_theme((*ThemeColor::dark()).clone());
        assert_eq!(c.background, hex(PALETTE.background));
        assert_eq!(c.foreground, hex(PALETTE.text_primary));
        assert_eq!(c.border, hex(PALETTE.border));
        assert_eq!(c.sidebar, hex(PALETTE.surface));
        assert_eq!(c.list_hover, hex(PALETTE.surface_hover));
        assert_eq!(c.muted_foreground, hex(PALETTE.text_secondary));
        assert_eq!(c.accent, hex(PALETTE.accent));
    }

    /// 选区高亮必须半透明。
    ///
    /// 它直接盖在 PDF 位图上（`app/reading/view.rs` 的 `paint_quad`），
    /// 一旦回到不透明色块，选中的字就被完全盖住——这是用户报过的“挡字”。
    #[test]
    fn selection_highlight_stays_translucent() {
        let alpha = color_theme((*ThemeColor::dark()).clone()).selection.a;
        assert!(
            alpha > 0.1 && alpha < 0.6,
            "选区 alpha={alpha}，半透明才能看清被选中的字"
        );
    }
}

/// 单行省略的文字盒：不换行，超宽以 `…` 收尾。
///
/// 页签标题、材料库卡片标题、大纲条目都长这样。别各写一遍——"同一条 UI 写两份、
/// 修一份漏一份"已经出过一次事（阅读窗口的页签漏了限宽）。
pub(crate) fn ellipsis_line() -> gpui_kit::Div {
    use gpui_kit::*;
    div()
        .min_w(px(0.))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
}

/// 悬停看全名用的提示框：长文本**按 360px 上限换行**。
///
/// `Tooltip::new(text)` 会让弹层按整行排——一本长书名就拉出一条横跨屏幕的框
/// （用户报的"悬停看到的书名的框太长了"）。这里用自定义内容把宽度兜住。
pub(crate) fn title_tooltip(
    text: String,
) -> impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) -> gpui_kit::AnyView + 'static {
    move |window, cx| {
        let shown = text.clone();
        gpui_kit::component::tooltip::Tooltip::element(move |_window, _cx| {
            use gpui_kit::*;
            div()
                .max_w(px(360.))
                .whitespace_normal()
                .child(shown.clone())
        })
        .build(window, cx)
    }
}
