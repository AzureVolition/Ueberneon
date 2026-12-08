//! 夜空背景：四段渐变 + 一条地平线 + 它的辉光。
//!
//! 规格见 `docs/design/ui-design-spec.md` §3。分**两层**：
//!
//! 1. [`night_sky`]：夜空，铺满整窗，**最先**画（在所有内容下面）。
//! 2. [`horizon`]：辉光 + 地平线，**最后**画（压在状态栏上面）。
//!
//! ## 为什么用"一叠纯色条"而不是 canvas 渐变
//!
//! 试过四条路，只有最后一条在真窗口里画得出来（2026-12-08，全靠截图才看出来）：
//!
//! | 形状 | 结果 |
//! |---|---|
//! | `canvas(...)` 套在 `.absolute().size_full()` 的 div 里 | 不画 |
//! | `canvas(...).absolute().size_full()` | 不画 |
//! | `canvas(...).absolute().size(<固定像素>)` | 画（但拿不到窗口尺寸） |
//! | **`div().absolute().size_full()`，纯色** | **画** |
//!
//! `canvas` 只有在**绝对像素尺寸**时才画得出来，而窗口尺寸在 render 阶段拿不到
//! （`window.viewport_size()` / `window.bounds()` 在这一帧都还是 0）。所以改成：
//! 用 `flex_1` 把窗口等分成若干条纯色 div，颜色按四段色标插值。
//! 深色渐变上 24 条看不出分层，而且**不依赖任何尺寸数字**。
//!
//! ## 地平线为什么要抬高 4px
//!
//! `base::Root` 会在窗口边缘画圆角边框，最底那几像素被它盖住——2px 的线贴底就是看不见。

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

use crate::app::theme::DesignTokens as _;

/// 夜空的分层数。深色渐变 24 条看不出分层。
const SKY_BANDS: usize = 24;
/// 辉光的分层数。
const GLOW_BANDS: usize = 12;
/// 辉光高度。
const GLOW: f32 = 140.;
/// 地平线本体高度。
const HORIZON: f32 = 2.;
/// 地平线两端淡出分几格、每格多宽。
const FADE_STEPS: usize = 4;
const FADE_STEP_W: f32 = 20.;

/// 四段色标的位置（自上而下）。
const STOPS: [f32; 4] = [0., 0.5, 0.86, 1.];

/// 夜空。根容器的**第一个**孩子。
pub(super) fn night_sky() -> impl IntoElement {
    let bands: Vec<Hsla> = (0..SKY_BANDS)
        .map(|i| {
            // 取每一条的中点位置去插值，避免相邻两条共用一个端点色。
            let t = (i as f32 + 0.5) / SKY_BANDS as f32;
            sky_colour_at(t)
        })
        .collect();

    v_flex()
        .debug_selector(|| "night-sky".to_string())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .children(
            bands
                .into_iter()
                .map(|colour| div().flex_1().w_full().bg(colour)),
        )
}

/// 地平线本体：in-flow 的 2px 条，左淡入 → 中间实心 → 右淡出。
///
/// 用**纯色 div 分段**模拟渐变：`canvas` 在相对尺寸下不出像素（见模块注释），
/// 而纯色 div 一定画得出。淡出段固定 20px 一格，窗口多宽都成立。
pub(super) fn horizon_line(cx: &mut App) -> impl IntoElement {
    let neon = cx.theme().neon();
    h_flex()
        .w_full()
        .h(px(HORIZON))
        .flex_none()
        .children((1..=FADE_STEPS).map(move |step| {
            div()
                .h_full()
                .w(px(FADE_STEP_W))
                .bg(neon.opacity(0.9 * step as f32 / FADE_STEPS as f32))
        }))
        .child(div().h_full().flex_1().bg(neon.opacity(0.9)))
        .children((1..=FADE_STEPS).rev().map(move |step| {
            div()
                .h_full()
                .w(px(FADE_STEP_W))
                .bg(neon.opacity(0.9 * step as f32 / FADE_STEPS as f32))
        }))
}

/// 地平线之上的 140px 辉光：自下而上淡出。
///
/// 绝对定位的**纯色 div** 能画（这是实测过的），只有 `canvas` 不行。
/// 所以辉光也是一叠 div，不是渐变。
pub(super) fn horizon_glow(cx: &mut App) -> impl IntoElement {
    let neon = cx.theme().neon();
    v_flex()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(HORIZON + 4.))
        .h(px(GLOW))
        .children((0..GLOW_BANDS).map(move |i| {
            // 从上往下排：越靠近地平线越亮。
            let t = (i as f32 + 0.5) / GLOW_BANDS as f32;
            div().w_full().flex_1().bg(neon.opacity(0.10 * t))
        }))
}

/// 0–1 的高度比例 → 四段色标插值出来的颜色。
fn sky_colour_at(t: f32) -> Hsla {
    let stops = sky_stops();
    let t = t.clamp(0., 1.);
    for window in 0..3 {
        let (lo, hi) = (STOPS[window], STOPS[window + 1]);
        if t <= hi {
            let local = ((t - lo) / (hi - lo)).clamp(0., 1.);
            return lerp(stops[window], stops[window + 1], local);
        }
    }
    stops[3]
}

fn sky_stops() -> [Hsla; 4] {
    crate::app::theme::sky_stops_static()
}

/// sRGB 线性插值。在两个深色之间插值，用 sRGB 就够，不需要进线性光空间。
fn lerp(from: Hsla, to: Hsla, t: f32) -> Hsla {
    Hsla {
        h: from.h + (to.h - from.h) * t,
        s: from.s + (to.s - from.s) * t,
        l: from.l + (to.l - from.l) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

/// 四段竖向是否首尾相接、盖满 0–100%。
#[cfg(test)]
fn stops_cover_the_window() -> bool {
    STOPS.windows(2).all(|w| w[1] > w[0]) && STOPS[0] == 0. && STOPS[3] == 1.
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob，
    // 于是 `#[test]` 又是内置那个了（`theme.rs` 里同一个坑）。
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn sky_stops_span_the_whole_window() {
        assert!(stops_cover_the_window(), "四段色标没盖满窗口");
    }

    /// 顶亮底暗：夜空是自上而下变亮的，插值方向反了会立刻看出来。
    #[test]
    fn the_sky_gets_lighter_towards_the_horizon() {
        let top = sky_colour_at(0.02).l;
        let bottom = sky_colour_at(0.98).l;
        assert!(bottom > top, "夜空底部应该比顶部亮");
    }

    /// 插值必须落在两个色标之间，不能跑到黑里去。
    #[test]
    fn interpolation_stays_between_the_stops() {
        let stops = sky_stops();
        for i in 0..=20 {
            let t = i as f32 / 20.;
            let c = sky_colour_at(t);
            let lo = stops[0].l.min(stops[3].l);
            let hi = stops[0].l.max(stops[3].l);
            assert!(
                c.l >= lo - 0.01 && c.l <= hi + 0.01,
                "t={t} 的亮度 {} 跑到色标范围 [{lo}, {hi}] 外了",
                c.l
            );
        }
    }
}
