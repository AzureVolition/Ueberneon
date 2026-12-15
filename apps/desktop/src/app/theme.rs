//! 共读工作台的主题色。上方用冷白，对话用青蓝，目录按概念与材料区分。
use gpui_kit::component::{Theme, ThemeColor, ThemeMode};
use gpui_kit::*;

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// 基础层、正文、交互和辅助信息的语义色。
struct Palette {
    /// 夜空下段，同时是纯色兜底的"窗口底"。
    canvas: u32,
    /// 卡片、列表行、输入容器。
    surface: u32,
    /// 次级面（弱底、骨架、表头）。
    surface_secondary: u32,
    /// 列表行悬停。
    surface_hover: u32,
    /// 卡片、浮层。
    raised: u32,
    /// 浮层容器的底（选区操作栏、右键菜单）。比卡片浅一档，因为它压着正文。
    overlay_fill: u32,
    /// 夜空最顶，也是侧栏 / 顶栏 / 状态栏的那一档。比 `canvas` 更暗。
    sky: u32,
    /// 夜空的倒数第二段（渐变 86% 处）。
    sky_low: u32,
    /// 夜空最底（渐变 100%），带一点紫，地平线压在这一段上。
    sky_horizon: u32,
    /// 阅读纸。**独立于画布**，不与 `canvas` 共用。
    paper: u32,
    /// 分割线（`b1`）。
    border: u32,
    /// 阅读纸描边、浮层底框（`b2`）。
    /// 规格 §2 要求 5 档边；纸描边/浮层底框用它。
    #[cfg_attr(not(test), allow(dead_code))]
    border_subtle: u32,
    /// 引用块描边（`b3`）。
    /// 规格 §2 要求 5 档边；引用块用它。
    #[cfg_attr(not(test), allow(dead_code))]
    border_soft: u32,
    /// 大纲选中项、导入虚线、星图连线（`b4`）。
    /// 规格 §2 要求 5 档边；大纲选中/导入虚线用它。
    #[cfg_attr(not(test), allow(dead_code))]
    border_hover: u32,
    /// 控件与浮层的强边（`b5`）。
    border_strong: u32,
    /// 标题（`t1`）。
    text_primary: u32,
    /// 正文（`t2`）。
    /// 规格 §2 要求 6 档文字；列表项/引文用它。
    #[cfg_attr(not(test), allow(dead_code))]
    text_body: u32,
    /// 次要（`t3`）：列表项、引文。
    text_secondary: u32,
    /// 最弱一级（`t4`）：时间戳、提示。
    text_muted: u32,
    /// 占位（`t5`）。
    /// 规格 §2 要求 6 档文字；占位用。
    #[cfg_attr(not(test), allow(dead_code))]
    text_faint: u32,
    /// 不可用（`t6`）。
    /// 规格 §2 要求 6 档文字；不可用控件用。
    #[cfg_attr(not(test), allow(dead_code))]
    text_disabled: u32,
    /// 数据：概念、关系线、进度。**只陈述事实，不表示状态。**
    starlight: u32,
    /// 依据 ≥4 时的浓度。只给 6px 那一档，不下沉到小点。
    starlight_strong: u32,
    /// 选中项的底（霁蓝）。这是"面"，不是"点"。
    selection_fill: u32,
    /// 学习者侧：标记、分数、证据。
    learner: u32,
    /// 学习者侧的浅底：`修改中` 标签、暖色选中。
    learner_soft: u32,
    /// 危险的浅底：`需 OCR` 标签。
    /// 规格 §6.7 的 `需 OCR` 标签底。
    #[cfg_attr(not(test), allow(dead_code))]
    danger_soft: u32,
    /// 霓虹。**全应用只有这一个色**，只给「正在发生的动作」。
    neon: u32,
    /// 白。入调色板是为了记录"它在这里但不可用"——压在霓虹上只有 1.60:1。
    ///
    /// 现在只有契约测试读它（`white_is_in_the_palette_but_unusable_on_neon`），
    /// 生产代码里一处都不该用，所以允许 dead_code。
    #[allow(dead_code)]
    white: u32,
    success: u32,
    warning: u32,
    danger: u32,
}

const PALETTE: Palette = Palette {
    // 夜空（2026-12-08）：上深下浅四段，最底一段带紫。换值必须连中性面一起换——
    // 只换画布会让卡片看起来像浮在另一张纸上。
    sky: 0x111726,
    canvas: 0x111726,
    sky_low: 0x111726,
    sky_horizon: 0x111726,
    surface: 0x191F2E,
    surface_secondary: 0x191F30,
    surface_hover: 0x30394C,
    raised: 0x191F2E,
    overlay_fill: 0x202738,
    // 阅读纸独立于夜空：它是**实心面**，观感上的"亮一档"来自画布是渐变 + 地平线
    // 打光，不是数值比画布大（L* 8.30，比夜空最底的 7.47 只高一点）。
    paper: 0x191F30,
    border: 0x272E3E,
    border_subtle: 0x1E2940,
    border_soft: 0x243049,
    border_hover: 0x2C3A55,
    border_strong: 0x33415F,
    text_primary: 0xF2EFE9,
    text_body: 0xEAE7E1,
    text_secondary: 0xADB5C6,
    text_faint: 0x55627A,
    text_disabled: 0x445069,
    // 规格值 #6F7C92。它在纸上只有 4.20:1——**用户 2026-12-08 拍板接受**，
    // 见 `docs/changes/2026-12-08-ui-redesign.md` D2。别"顺手修好"它。
    text_muted: 0x939FB8,
    starlight: 0x88ADFF,
    starlight_strong: 0xEDF6FF,
    selection_fill: 0x273654,
    learner: 0xF2B56B,
    learner_soft: 0x2A2118,
    danger_soft: 0x2A1A1C,
    neon: 0x73DCFF,
    white: 0xFFFFFF,
    success: 0x57D9A3,
    warning: 0xD9A441,
    danger: 0xFF8A8A,
};

/// 压在霓虹上的墨色。
///
/// 不用 `white`：白 / 霓虹 = 1.60:1，读不了；这个深绿字是 11.78:1。
/// 规格 §6.3 的「交给 Agent」按钮就是它——那个按钮还没做（见变更文档的未做清单），
/// 所以这里只在契约测试里用得上。
#[cfg(test)]
pub(crate) const ON_NEON: u32 = 0x06140F;

/// 本应用额外的语义令牌。gpui-kit 的 `ThemeColor` 覆盖了大部分；
/// 这些是它没有对应字段、而页面必须共用的。
pub trait DesignTokens {
    /// 阅读纸底。
    fn paper(&self) -> Hsla;
    /// 正文（`t2`）。列表项、引文用这一档。
    /// 见调色板同名令牌。
    #[cfg_attr(not(test), allow(dead_code))]
    fn text_body(&self) -> Hsla;
    /// 占位（`t5`）。
    /// 见调色板同名令牌。
    #[cfg_attr(not(test), allow(dead_code))]
    fn text_faint(&self) -> Hsla;
    /// 不可用（`t6`）。
    /// 见调色板同名令牌。
    #[cfg_attr(not(test), allow(dead_code))]
    fn text_disabled(&self) -> Hsla;
    /// 阅读纸描边（`b2`）。
    /// 见调色板同名令牌。
    #[cfg_attr(not(test), allow(dead_code))]
    fn border_subtle(&self) -> Hsla;
    /// 引用块描边（`b3`）。
    /// 见调色板同名令牌。
    #[cfg_attr(not(test), allow(dead_code))]
    fn border_soft(&self) -> Hsla;
    /// 大纲选中、导入虚线（`b4`）。
    /// 见调色板同名令牌。
    #[cfg_attr(not(test), allow(dead_code))]
    fn border_hover(&self) -> Hsla;
    /// 学习者侧的浅底：`修改中` 标签、暖色选中。
    /// 见调色板同名令牌。
    #[cfg_attr(not(test), allow(dead_code))]
    fn learner_soft(&self) -> Hsla;
    /// 危险的浅底：`需 OCR` 标签。
    /// 见调色板同名令牌。
    #[cfg_attr(not(test), allow(dead_code))]
    fn danger_soft(&self) -> Hsla;
    /// 悬停背景。比 `surface_secondary` 深一档，用于列表行。
    fn surface_hover(&self) -> Hsla;
    /// 最弱一级文字：时间戳、提示。
    fn text_muted(&self) -> Hsla;
    /// 选中项的底。**选中靠"被填住"，不靠变亮。**
    fn selection_fill(&self) -> Hsla;
    /// 学习者侧的颜色：标记、分数、证据。
    fn learner(&self) -> Hsla;
    /// 霓虹：**只给「正在发生的动作」**。全应用只有一个霓虹色。
    fn neon(&self) -> Hsla;
    fn material_ink(&self) -> Hsla;
    fn ice(&self) -> Hsla;
    /// 浮层容器的底：选区操作栏、右键菜单。
    fn overlay_fill(&self) -> Hsla;
    /// 浮层与控件的强边（`b5` #33415F）。压在自己那层底上的分隔线必须用它，
    /// 用 `border` 会和底几乎同色，看起来像一条黑缝。
    fn border_strong(&self) -> Hsla;
    /// 遮罩：叠在内容之上的那一层黑。不透明度由调用处给。
    fn scrim(&self, opacity: f32) -> Hsla;
}

impl DesignTokens for Theme {
    fn paper(&self) -> Hsla {
        hex(palette(self).paper)
    }

    fn text_body(&self) -> Hsla {
        hex(palette(self).text_body)
    }

    fn text_faint(&self) -> Hsla {
        hex(palette(self).text_faint)
    }

    fn text_disabled(&self) -> Hsla {
        hex(palette(self).text_disabled)
    }

    fn border_subtle(&self) -> Hsla {
        hex(palette(self).border_subtle)
    }

    fn border_soft(&self) -> Hsla {
        hex(palette(self).border_soft)
    }

    fn border_hover(&self) -> Hsla {
        hex(palette(self).border_hover)
    }

    fn learner_soft(&self) -> Hsla {
        hex(palette(self).learner_soft)
    }

    fn danger_soft(&self) -> Hsla {
        hex(palette(self).danger_soft)
    }

    fn surface_hover(&self) -> Hsla {
        hex(palette(self).surface_hover)
    }

    fn text_muted(&self) -> Hsla {
        hex(palette(self).text_muted)
    }

    fn selection_fill(&self) -> Hsla {
        hex(palette(self).selection_fill)
    }

    fn learner(&self) -> Hsla {
        hex(palette(self).learner)
    }

    fn ice(&self) -> Hsla {
        hex(palette(self).starlight_strong)
    }
    fn material_ink(&self) -> Hsla {
        hex(if self.is_dark() { 0x62D9DF } else { 0x006C70 })
    }
    fn neon(&self) -> Hsla {
        hex(palette(self).neon)
    }

    fn overlay_fill(&self) -> Hsla {
        hex(palette(self).overlay_fill)
    }

    fn border_strong(&self) -> Hsla {
        hex(palette(self).border_strong)
    }

    fn scrim(&self, opacity: f32) -> Hsla {
        hex(0x000000).opacity(opacity)
    }
}

/// 把调色板投影到组件主题上。
#[cfg(test)]
fn color_theme(base: ThemeColor) -> ThemeColor {
    project_colors(base, &PALETTE)
}

fn project_colors(base: ThemeColor, p: &Palette) -> ThemeColor {
    let mut c = base;

    // 数据色。组件的"主色"就是它——主按钮、进度条、开关、焦点环。
    let starlight = hex(p.starlight);
    let starlight_strong = hex(p.starlight_strong);
    // 压在数据色上的字：用画布色。深字压亮蓝 = 10.4:1。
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
/// 不是填表单。字体文件打包在 `assets/fonts/`（见 `app/fonts.rs`），
/// 所以这里写的是**打包进来的**家族名，不依赖系统装了什么。
pub(crate) const READING_FONT: &str = crate::app::fonts::SERIF;

/// 数字、页码、快捷键用的等宽字体。
///
/// 规格 §4 要的 JetBrains Mono 现在打进了 `assets/fonts/`，所以这里直接写家族名，
/// 不再回落系统等宽。
pub(crate) const MONO_FONT: &str = crate::app::fonts::MONO;

/// 应用主题。先换模式，再写颜色——`Theme::change` 会把颜色覆盖回默认值。
const LIGHT: Palette = Palette {
    canvas: 0xFBF6E9,
    sky: 0xFBF6E9,
    paper: 0xFBF6E9,
    surface: 0xF1EBDF,
    surface_secondary: 0xF5EFE3,
    surface_hover: 0xE7E3DB,
    raised: 0xFFFAF0,
    overlay_fill: 0xFFFAF0,
    border: 0xD8D4CB,
    border_soft: 0xD8D4CB,
    border_subtle: 0xE4DFD3,
    border_strong: 0xABA89F,
    border_hover: 0x888476,
    text_primary: 0x272933,
    text_body: 0x303138,
    text_secondary: 0x655F5A,
    text_muted: 0x666360,
    text_faint: 0x746E69,
    text_disabled: 0x898680,
    starlight: 0x2457BB,
    starlight_strong: 0x143E92,
    selection_fill: 0xDFE7F4,
    neon: 0x006882,
    danger: 0xAD3737,
    danger_soft: 0xF9E6E3,
    success: 0x237155,
    warning: 0x875710,
    learner: 0x895919,
    learner_soft: 0xF3E8D9,
    ..PALETTE
};

fn palette(theme: &Theme) -> &'static Palette {
    if theme.is_dark() { &PALETTE } else { &LIGHT }
}

pub fn apply(cx: &mut App) {
    apply_mode(true, cx);
}

pub(crate) fn apply_mode(dark: bool, cx: &mut App) {
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    // 界面文字用打包的无衬线；组件库的等宽用打包的 JetBrains Mono。
    // （阅读正文不走 Theme，它直接读 `READING_FONT`。）
    Theme::update(cx, |theme| {
        theme.font_family = crate::app::fonts::SANS.into();
        theme.mono_font_family = crate::app::fonts::MONO.into();
    });
    let base = if dark {
        ThemeColor::dark()
    } else {
        ThemeColor::light()
    };
    Theme::update(cx, |theme| {
        theme.colors = project_colors((*base).clone(), if dark { &PALETTE } else { &LIGHT });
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
        // 逐项对着 `docs/design/ui-design-spec.md` §2 核。
        assert_eq!(PALETTE.sky, 0x111726);
        assert_eq!(PALETTE.canvas, 0x111726);
        assert_eq!(PALETTE.sky_low, 0x111726);
        assert_eq!(PALETTE.sky_horizon, 0x111726);
        assert_eq!(PALETTE.surface, 0x191F2E);
        assert_eq!(PALETTE.surface_secondary, 0x191F30);
        assert_eq!(PALETTE.surface_hover, 0x30394C);
        assert_eq!(PALETTE.raised, 0x191F2E);
        assert_eq!(PALETTE.overlay_fill, 0x202738);
        assert_eq!(PALETTE.paper, 0x191F30);
        // 5 档边、6 档文字：规格 §2 逐项。
        assert_eq!(PALETTE.border, 0x272E3E);
        assert_eq!(PALETTE.border_subtle, 0x1E2940);
        assert_eq!(PALETTE.border_soft, 0x243049);
        assert_eq!(PALETTE.border_hover, 0x2C3A55);
        assert_eq!(PALETTE.border_strong, 0x33415F);
        assert_eq!(PALETTE.text_primary, 0xF2EFE9);
        assert_eq!(PALETTE.text_body, 0xEAE7E1);
        assert_eq!(PALETTE.text_secondary, 0xADB5C6);
        assert_eq!(PALETTE.text_muted, 0x939FB8);
        assert_eq!(PALETTE.text_faint, 0x55627A);
        assert_eq!(PALETTE.text_disabled, 0x445069);
        assert_eq!(PALETTE.learner_soft, 0x2A2118);
        assert_eq!(PALETTE.danger_soft, 0x2A1A1C);
        assert_eq!(PALETTE.starlight, 0x88ADFF);
        assert_eq!(PALETTE.starlight_strong, 0xEDF6FF);
        assert_eq!(PALETTE.selection_fill, 0x273654);
        assert_eq!(PALETTE.learner, 0xF2B56B);
        assert_eq!(PALETTE.neon, 0x73DCFF);
        assert_eq!(PALETTE.white, 0xFFFFFF);
        assert_eq!(ON_NEON, 0x06140F);
    }

    /// 对比度硬下限，按 2026-12-08 的新结构重写。
    ///
    /// 旧的一条（正文/画布 ≥12、弱文字 ≥4.5）是单色画布时代的，**已作废**：
    /// 画布现在是四段渐变，"对哪个色算"不再只有一个答案。这里改成对
    /// **最暗那段**（`sky`）与**纸**分别算，阈值取自新规格的实测值。
    ///
    /// 已知降级（用户 2026-12-08 拍板，见 change doc D2）：
    /// 弱文字在纸上只有 4.20，低于旧下限 4.5。**不要把它当 bug 修。**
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

        // 正文：最暗的夜空与纸上都要过 12。实测 18.4 / 16.2。
        let body = contrast(PALETTE.text_primary, PALETTE.sky);
        assert!(body >= 12.0, "正文/夜空最暗段只有 {body:.1}，下限 12");
        let on_paper = contrast(PALETTE.text_primary, PALETTE.paper);
        assert!(on_paper >= 12.0, "正文/纸只有 {on_paper:.1}，下限 12");

        // 弱文字：夜空两段都要过 4.5；纸上 4.0（已知降级，实测 4.20）。
        let muted_sky = contrast(PALETTE.text_muted, PALETTE.sky);
        assert!(
            muted_sky >= 4.5,
            "弱文字/夜空最暗段只有 {muted_sky:.2}，下限 4.5"
        );
        let muted_horizon = contrast(PALETTE.text_muted, PALETTE.sky_horizon);
        assert!(
            muted_horizon >= 4.0,
            "弱文字/夜空最亮段只有 {muted_horizon:.2}，下限 4.0"
        );
        let muted_paper = contrast(PALETTE.text_muted, PALETTE.paper);
        assert!(
            muted_paper >= 4.0,
            "弱文字/纸只有 {muted_paper:.2}，下限 4.0"
        );

        // 数据色与学习者色压在夜空上：星点、分数都要看得见。实测均 >8。
        let star = contrast(PALETTE.starlight, PALETTE.sky);
        assert!(star >= 7.0, "星光/夜空只有 {star:.1}，下限 7");
        let learner = contrast(PALETTE.learner, PALETTE.sky);
        assert!(learner >= 7.0, "暖光/夜空只有 {learner:.1}，下限 7");
    }

    /// 白在调色板里，但不可用。
    ///
    /// 2026-12-08 推翻了"调色板里没有白色"：`white` 进来了，代价是它只能证明
    /// 自己不该被拿来画字。霓虹太亮，白 / 霓虹 = 1.60:1；深字 `ON_NEON` = 11.78:1。
    /// 这条测试就是那条规矩的机械版本，别删。
    #[test]
    fn white_is_in_the_palette_but_unusable_on_neon() {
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

        assert_eq!(PALETTE.white, 0xFFFFFF, "白色要在调色板里");
        let white_on_neon = contrast(PALETTE.white, PALETTE.neon);
        assert!(
            white_on_neon < 3.0,
            "白/霓虹 = {white_on_neon:.2}，它本来就不该能读——如果这条过了，说明霓虹被调暗了"
        );
        let ink_on_neon = contrast(ON_NEON, PALETTE.neon);
        assert!(
            ink_on_neon >= 10.0,
            "深字/霓虹只有 {ink_on_neon:.2}，下限 10"
        );

        // 白不得被投影到任何"字色"上——它只躺在调色板里。
        let c = color_theme((*ThemeColor::dark()).clone());
        for (name, value) in [
            ("foreground", c.foreground),
            ("button_primary_foreground", c.button_primary_foreground),
            ("primary_foreground", c.primary_foreground),
        ] {
            assert_ne!(value, hex(PALETTE.white), "{name} 投影成了白色");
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
        // 链接用星光蓝（2026-12-08 推翻了旧规矩：蓝归数据色，但「可点的」也是蓝）。
        assert_eq!(c.link, hex(PALETTE.starlight));
        // 主按钮上压的是画布色（深字），不是白。
        assert_eq!(c.button_primary_foreground, hex(PALETTE.canvas));
    }

    /// 阅读纸必须是**独立令牌**：不能和夜空四段里的任何一段同值。
    ///
    /// 同值了会发生什么：纸看起来"就是画布"，正文区不再像被照亮的一张面，
    /// 而是"一块空白"——2026-12-05 用户报过一模一样的问题。
    #[test]
    fn paper_is_its_own_token() {
        let sky = [
            PALETTE.sky,
            PALETTE.canvas,
            PALETTE.sky_low,
            PALETTE.sky_horizon,
        ];
        assert!(
            !sky.contains(&PALETTE.paper),
            "阅读纸 {:#08X} 和夜空某一段同值了——纸要独立于画布",
            PALETTE.paper
        );
        assert_ne!(PALETTE.paper, PALETTE.surface, "纸也不该等于卡片面");
    }

    /// 星点只有三档，且 0 依据也要占一格（空槽，不是没画）。
    #[test]
    fn star_dots_have_three_sizes_and_an_empty_slot() {
        assert_eq!(star_size(0), 4.);
        assert_eq!(star_size(1), 4.);
        assert_eq!(star_size(2), 4.);
        assert_eq!(star_size(3), 7.);
        assert_eq!(star_size(4), 7.);
        assert_eq!(star_size(5), 10.);
        assert_eq!(star_size(40), 10.);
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

/// 星点直径：**由依据数决定，与选中无关**。
///
/// 三档见 `docs/design/ui-design-spec.md` §6.6：1–2 处 4px、3–4 处 7px、≥5 处 10px。
/// 0 处仍然画 4px，但换成空心——「无证据」是空槽，跟「有 1 处依据」必须能分开。
pub(crate) fn star_size(evidence: usize) -> f32 {
    match evidence {
        0..=2 => 4.,
        3..=4 => 7.,
        _ => 10.,
    }
}

/// 列表里概念名前面那个点。亮的是「依据多」，不是「被选中」。
pub(crate) fn star_dot(evidence: usize) -> gpui::Div {
    let diameter = star_size(evidence);
    let dot = div()
        .w(px(diameter))
        .h(px(diameter))
        .flex_none()
        .rounded_full();
    if evidence == 0 {
        dot.border_1().border_color(hex(PALETTE.text_muted))
    } else if evidence < 3 {
        dot.bg(hex(PALETTE.text_muted))
    } else if evidence < 5 {
        dot.bg(hex(PALETTE.starlight))
    } else {
        dot.bg(hex(PALETTE.starlight_strong))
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
