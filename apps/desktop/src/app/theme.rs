//! 设计令牌：全应用唯一的颜色来源。
//!
//! 规格见 `docs/changes/2026-12-04-ui-design-system.md` §5。三条硬规则先写在这里，
//! 改色前先读一遍：
//!
//! 1. **亮度不表示选择。** 选中 = `selection_fill` 铺满 + 2px 环；焦点环 2px + 2px
//!    offset。调色板里没有"更亮的那个蓝"这种东西。
//! 2. **白色不做点。** 不存在 `#FFFFFF` 量值；最亮的量值是 `starlight_strong`，
//!    而且它说的是"这里有 4 处以上依据"，不是说"我选中了它"。
//! 3. **链接不用蓝。** 蓝被 `starlight`（数据）占了；正文里的链接一律
//!    `text_primary` + 下划线，否则用户会把概念星当成可点的外链。
//!
//! 另外：
//!
//! - **只有一个主题。** 浅色在 2026-12-04 被删掉：这个应用是深色环境里的阅读器，
//!   两套调色板只让"这个色取哪一份"变成每次都要回答的问题。
//! - **阅读纸是独立令牌**（`paper` / `reading_text`）：它和界面底色不是一回事，
//!   界面是夜空，正文是纸。
//! - **换底色要连带换中性面。** 画布偏蓝（`#0F141C`）时，面板、卡片、边框都得
//!   跟着偏蓝，否则那些偏白的点会读成灰。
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
    /// 窗口底。
    canvas: u32,
    /// 侧栏、状态栏。
    surface: u32,
    /// 次级面（弱底、骨架、表头）。
    surface_secondary: u32,
    /// 列表行悬停。
    surface_hover: u32,
    /// 卡片、浮层。
    raised: u32,
    /// 顶栏。比画布更暗：上方是夜空。
    sky: u32,
    /// 阅读纸。**独立于画布**，不与 `canvas` 共用。
    paper: u32,
    /// 分割线。
    border: u32,
    /// 需要勾轮廓时的边（选中框、输入框边界）。
    border_strong: u32,
    /// 正文。
    text_primary: u32,
    /// 次要。
    text_secondary: u32,
    /// 最弱一级：时间戳、提示。
    text_muted: u32,
    /// 数据：概念、关系线、进度。**只陈述事实，不表示状态。**
    starlight: u32,
    /// 依据 ≥4 时的浓度。只给 6px 那一档，不下沉到小点。
    starlight_strong: u32,
    /// 选中项的底（霁蓝）。这是"面"，不是"点"。
    selection_fill: u32,
    /// 学习者侧：标记、分数、证据。
    learner: u32,
    success: u32,
    warning: u32,
    danger: u32,
}

const PALETTE: Palette = Palette {
    // 夜蓝（2026-12-05）：底色比旧的一档更亮、更蓝一点，中性面按同一色相重排。
    // 换值必须连中性面一起换——只换画布会让面板看起来像浮在另一张纸上。
    canvas: 0x0F141C,
    surface: 0x151B25,
    surface_secondary: 0x11161E,
    surface_hover: 0x1F2734,
    raised: 0x1D2531,
    sky: 0x090C12,
    // 阅读纸要比画布**亮一档**（L* 11.0 vs 6.2）：纸是"被照亮的那张面"，
    // 和画布同色时阅读区就不像纸，而像一块空白（用户 2026-12-05）。
    paper: 0x171E28,
    border: 0x2A3543,
    border_strong: 0x3A4757,
    text_primary: 0xE9EDF4,
    text_secondary: 0xA6B1C0,
    text_muted: 0x7F8B9B,
    starlight: 0x7FB0E8,
    starlight_strong: 0x5C9CFF,
    selection_fill: 0x3C4654,
    learner: 0xE9B268,
    success: 0x57B98A,
    warning: 0xD9A441,
    danger: 0xE8615F,
};

/// 本应用额外的语义令牌。gpui-kit 的 `ThemeColor` 覆盖了大部分；
/// 这些是它没有对应字段、而页面必须共用的。
pub trait DesignTokens {
    /// 画布底。
    fn canvas(&self) -> Hsla;
    /// 阅读纸底。
    fn paper(&self) -> Hsla;
    /// 次级面板背景（侧栏里的筛选项、代码块底色）。
    fn surface_secondary(&self) -> Hsla;
    /// 悬停背景。比 `surface_secondary` 深一档，用于列表行。
    fn surface_hover(&self) -> Hsla;
    /// 最弱一级文字：时间戳、提示。
    fn text_muted(&self) -> Hsla;
    /// 选中项的底。**选中靠"被填住"，不靠变亮。**
    fn selection_fill(&self) -> Hsla;
    /// 学习者侧的颜色：标记、分数、证据。
    fn learner(&self) -> Hsla;
    /// 遮罩：叠在内容之上的那一层黑。不透明度由调用处给。
    fn scrim(&self, opacity: f32) -> Hsla;
}

impl DesignTokens for Theme {
    fn canvas(&self) -> Hsla {
        hex(PALETTE.canvas)
    }

    fn paper(&self) -> Hsla {
        hex(PALETTE.paper)
    }

    fn surface_secondary(&self) -> Hsla {
        hex(PALETTE.surface_secondary)
    }

    fn surface_hover(&self) -> Hsla {
        hex(PALETTE.surface_hover)
    }

    fn text_muted(&self) -> Hsla {
        hex(PALETTE.text_muted)
    }

    fn selection_fill(&self) -> Hsla {
        hex(PALETTE.selection_fill)
    }

    fn learner(&self) -> Hsla {
        hex(PALETTE.learner)
    }

    fn scrim(&self, opacity: f32) -> Hsla {
        hex(0x000000).opacity(opacity)
    }
}

/// 把调色板投影到组件主题上。
fn color_theme(base: ThemeColor) -> ThemeColor {
    let p = &PALETTE;
    let mut c = base;

    // 数据色。组件的"主色"就是它——主按钮、进度条、开关、焦点环。
    let starlight = hex(p.starlight);
    let starlight_strong = hex(p.starlight_strong);
    // 压在数据色上的字：用画布色。深字压亮蓝 = 8.6:1。
    let on_starlight = hex(p.canvas);
    let selection_fill = hex(p.selection_fill);
    let success = hex(p.success);
    let warning = hex(p.warning);
    let danger = hex(p.danger);

    c.background = hex(p.canvas);
    c.foreground = hex(p.text_primary);
    c.popover = hex(p.raised);
    c.popover_foreground = hex(p.text_primary);
    c.border = hex(p.border);
    c.input = hex(p.border_strong);
    // 焦点环用数据色：2px + 2px offset 由使用处给，这里只给颜色。
    c.ring = starlight;
    // 光标跟正文，不跟主色：一个满亮的蓝光标在深色正文里像霓虹灯管。
    c.caret = hex(p.text_primary);
    // 选区高亮必须**半透明**：它直接盖在 PDF 位图上，不透明色块会把选中的字整个吃掉。
    // 颜色跟"选中"走（霁蓝），不跟数据色走；45% 在白纸上还能看清字。
    c.selection = selection_fill.opacity(0.45);
    c.muted = hex(p.surface_secondary);
    c.muted_foreground = hex(p.text_secondary);
    c.accent = starlight;
    c.accent_foreground = on_starlight;
    c.primary = starlight;
    c.primary_foreground = on_starlight;
    // 悬停往"更浓"走，不往"更亮"走——亮度已经归依据数了。
    c.primary_hover = starlight_strong;
    c.primary_active = starlight_strong;
    c.secondary = hex(p.surface_secondary);
    c.secondary_foreground = hex(p.text_primary);
    c.secondary_hover = hex(p.surface_hover);
    c.secondary_active = hex(p.surface_hover);
    c.success = success;
    c.success_foreground = on_starlight;
    c.warning = warning;
    c.warning_foreground = on_starlight;
    c.danger = danger;
    c.danger_foreground = on_starlight;
    // info 也归数据色：它是"说明性信息"，不是状态。
    c.info = starlight;
    c.info_foreground = on_starlight;
    c.link = starlight;
    c.link_hover = starlight_strong;

    // 侧栏 / 状态栏 / 顶栏是**同一圈夜空**：比画布再暗一档，把内容推到前景。
    // 反过来（侧栏比内容亮）也行，但那样相邻两块会读成两种材料（用户 2026-12-05：
    // "侧边栏和对话背景不一样"）。侧栏与对话区之间靠 1px 边框分界。
    c.sidebar = hex(p.sky);
    c.sidebar_foreground = hex(p.text_primary);
    c.sidebar_border = hex(p.border);
    c.sidebar_accent = selection_fill;
    c.sidebar_accent_foreground = hex(p.text_primary);
    c.sidebar_primary = starlight;
    c.sidebar_primary_foreground = on_starlight;
    c.title_bar = hex(p.sky);
    c.title_bar_border = hex(p.border);
    c.status_bar = hex(p.sky);
    c.status_bar_border = hex(p.border);
    c.tab_bar = hex(p.canvas);
    c.tab_active = hex(p.surface);
    c.tab_active_foreground = hex(p.text_primary);
    c.tab_foreground = hex(p.text_secondary);
    c.tab = hex(p.canvas);
    c.list = hex(p.surface);
    c.list_hover = hex(p.surface_hover);
    // 选中 = 一整块被填住 + 1px 边。不是"更亮的一行"。
    c.list_active = selection_fill;
    c.list_active_border = starlight;
    c.list_even = hex(p.surface_secondary);
    c.list_head = hex(p.surface_secondary);
    c.table = hex(p.surface);
    c.table_hover = hex(p.surface_hover);
    c.table_active = selection_fill;
    c.table_active_border = starlight;
    c.table_head = hex(p.surface_secondary);
    c.table_head_foreground = hex(p.text_secondary);
    c.table_row_border = hex(p.border);
    c.scrollbar = hex(p.canvas);
    c.scrollbar_thumb = hex(p.border);
    c.scrollbar_thumb_hover = hex(p.border_strong);
    c.progress_bar = starlight;
    c.switch = starlight;
    c.switch_thumb = on_starlight;
    c.slider_bar = starlight;
    c.slider_thumb = starlight;

    c.green = success;
    c.green_light = success;
    c.yellow = warning;
    c.yellow_light = warning;
    c.red = danger;
    c.red_light = danger;
    c.blue = starlight;
    c.blue_light = starlight;

    c.button = hex(p.surface);
    c.button_hover = hex(p.surface_hover);
    c.button_active = hex(p.surface_hover);
    c.button_foreground = hex(p.text_primary);
    c.button_primary = starlight;
    c.button_primary_hover = starlight_strong;
    c.button_primary_active = starlight_strong;
    c.button_primary_foreground = on_starlight;
    c.button_secondary = hex(p.surface_secondary);
    c.button_secondary_hover = hex(p.surface_hover);
    c.button_secondary_active = hex(p.surface_hover);
    c.button_secondary_foreground = hex(p.text_primary);
    c.button_danger = danger;
    c.button_danger_hover = danger;
    c.button_danger_active = danger;
    c.button_danger_foreground = on_starlight;
    c.button_success = success;
    c.button_success_foreground = on_starlight;
    c.button_warning = warning;
    c.button_warning_foreground = on_starlight;
    c.button_info = starlight;
    c.button_info_foreground = on_starlight;
    c.group_box = hex(p.raised);
    c.group_box_foreground = hex(p.text_primary);
    c.description_list_label = hex(p.surface_secondary);
    c.description_list_label_foreground = hex(p.text_secondary);
    c.skeleton = hex(p.surface_secondary);
    c.overlay = hex(0x000000);

    c
}

/// 阅读正文用的衬线字体。
///
/// UI 一律无衬线，**读书的地方用衬线**：知识页正文与阅读纸是"读文章"，
/// 不是填表单。中文优先宋体，缺字体时退回系统衬线。
pub(crate) const READING_FONT: &str = "Songti SC";

/// 应用主题。先换模式，再写颜色——`Theme::change` 会把颜色覆盖回默认值。
pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let base = (*ThemeColor::dark()).clone();
    Theme::update(cx, |theme| {
        theme.colors = color_theme(base);
        theme.radius = px(super::geometry::RADIUS_CONTROL);
        theme.radius_lg = px(super::geometry::RADIUS_CARD);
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
        assert_eq!(PALETTE.canvas, 0x0F141C);
        assert_eq!(PALETTE.sky, 0x090C12);
        assert_eq!(PALETTE.surface, 0x151B25);
        assert_eq!(PALETTE.surface_secondary, 0x11161E);
        assert_eq!(PALETTE.surface_hover, 0x1F2734);
        assert_eq!(PALETTE.raised, 0x1D2531);
        assert_eq!(PALETTE.paper, 0x171E28);
        assert_eq!(PALETTE.border, 0x2A3543);
        assert_eq!(PALETTE.border_strong, 0x3A4757);
        assert_eq!(PALETTE.text_primary, 0xE9EDF4);
        assert_eq!(PALETTE.text_secondary, 0xA6B1C0);
        assert_eq!(PALETTE.text_muted, 0x7F8B9B);
        assert_eq!(PALETTE.starlight, 0x7FB0E8);
        assert_eq!(PALETTE.starlight_strong, 0x5C9CFF);
        assert_eq!(PALETTE.selection_fill, 0x3C4654);
        assert_eq!(PALETTE.learner, 0xE9B268);
    }

    /// 正文与弱文字在画布上要读得清：这是换底色的**硬下限**。
    ///
    /// 目标（`docs/changes/2026-12-04-chat-reader-dock.md` §9.2）：正文 ≥ 12、
    /// 最弱一级 ≥ 4.5。换底色时这条会挡住"好看但读不清"的值——对比度是实算的，
    /// 不是看着差不多就行。
    #[test]
    fn palette_keeps_readable_contrast() {
        fn channel(c: u32) -> f32 {
            let c = c as f32 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        fn luminance(hex: u32) -> f32 {
            0.2126 * channel((hex >> 16) & 0xFF)
                + 0.7152 * channel((hex >> 8) & 0xFF)
                + 0.0722 * channel(hex & 0xFF)
        }
        fn contrast(a: u32, b: u32) -> f32 {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        }

        let body = contrast(PALETTE.text_primary, PALETTE.canvas);
        assert!(body >= 12.0, "正文/画布只有 {body:.1}，下限 12");
        let muted = contrast(PALETTE.text_muted, PALETTE.canvas);
        assert!(muted >= 4.5, "最弱一级文字/画布只有 {muted:.1}，下限 4.5");
        // 阅读纸上也一样：纸比画布亮，正文不能塌下来。
        let on_paper = contrast(PALETTE.text_primary, PALETTE.paper);
        assert!(on_paper >= 12.0, "正文/纸只有 {on_paper:.1}，下限 12");
        // 纸比画布亮，正文与**弱文字**都要在纸上读得清（页码、提示都直接印在纸上）。
        let muted_on_paper = contrast(PALETTE.text_muted, PALETTE.paper);
        assert!(
            muted_on_paper >= 4.5,
            "最弱一级文字/纸只有 {muted_on_paper:.1}，下限 4.5"
        );
        // 侧栏与状态栏用的是最暗的那一层（`sky`）：弱文字在上面同样要过 4.5。
        let muted_on_sidebar = contrast(PALETTE.text_muted, PALETTE.sky);
        assert!(
            muted_on_sidebar >= 4.5,
            "最弱一级文字/侧栏只有 {muted_on_sidebar:.1}，下限 4.5"
        );
    }

    /// 调色板里不许出现白色：最亮只到 `starlight_strong`。
    ///
    /// 白色一旦进来，它就会同时被当成"依据最多"和"我选中的"——两条信息挤在一个
    /// 通道里，谁也读不准。这条是那条规矩的机械版本，别删。
    #[test]
    fn no_white_in_the_palette() {
        let all = [
            PALETTE.canvas,
            PALETTE.surface,
            PALETTE.surface_secondary,
            PALETTE.surface_hover,
            PALETTE.raised,
            PALETTE.sky,
            PALETTE.paper,
            PALETTE.border,
            PALETTE.border_strong,
            PALETTE.text_primary,
            PALETTE.text_secondary,
            PALETTE.text_muted,
            PALETTE.starlight,
            PALETTE.starlight_strong,
            PALETTE.selection_fill,
            PALETTE.learner,
        ];
        assert!(!all.contains(&0xFFFFFF), "调色板里不允许 #FFFFFF");
        // 最亮的那几个也不能逼近白色（三个通道全 ≥ 0xF0）。
        for value in all {
            let approaches_white =
                (value >> 16) & 0xFF >= 0xF0 && (value >> 8) & 0xFF >= 0xF0 && value & 0xFF >= 0xF0;
            assert!(!approaches_white, "{value:#08X} 已经逼近白色");
        }
    }

    #[test]
    fn every_token_is_projected_onto_the_component_theme() {
        let c = color_theme((*ThemeColor::dark()).clone());
        assert_eq!(c.background, hex(PALETTE.canvas));
        assert_eq!(c.foreground, hex(PALETTE.text_primary));
        assert_eq!(c.border, hex(PALETTE.border));
        // 侧栏与顶栏同一圈夜空（内容在前景），不是 `surface`。
        assert_eq!(c.sidebar, hex(PALETTE.sky));
        assert_eq!(c.status_bar, hex(PALETTE.sky));
        assert_eq!(c.title_bar, hex(PALETTE.sky));
        assert_eq!(c.group_box, hex(PALETTE.raised));
        assert_eq!(c.list_hover, hex(PALETTE.surface_hover));
        assert_eq!(c.muted_foreground, hex(PALETTE.text_secondary));
        // 选中走填充，不走进数据色。
        assert_eq!(c.list_active, hex(PALETTE.selection_fill));
        assert_eq!(c.accent, hex(PALETTE.starlight));
        assert_eq!(c.button_primary, hex(PALETTE.starlight));
        assert_eq!(c.progress_bar, hex(PALETTE.starlight));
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
