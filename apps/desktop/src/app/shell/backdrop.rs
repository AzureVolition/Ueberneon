//! 夜空背景：四段渐变 + 一条地平线 + 它的辉光。
//!
//! 规格见 `docs/design/ui-design-spec.md` §3。三件事按 z 序叠：
//! 夜空（铺满）→ 辉光（底部 140px）→ 地平线（底部 2px）。
//!
//! 为什么不用一个渐变画完：GPUI 的 `Background` 只有**两个**色标
//! （`linear_gradient(angle, from, to)`）。四段只能拆成三段相邻的渐变叠起来。
//! 这三段是同一根竖直渐变线上的相邻两段，接缝看不出来。
//!
//! 这里画的是**背景**，不是内容：整个元素 `absolute` + `inset_0`，不参与布局、
//! 不接收指针。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

use crate::app::theme::DesignTokens as _;

/// 地平线本体高度。
const HORIZON: f32 = 2.;
/// 地平线之上的辉光高度。
const GLOW: f32 = 140.;
/// 地平线两端淡出的比例：左 28% 升到满强度，右 72% 开始回落。
const HORIZON_FADE: f32 = 0.28;

/// 夜空从哪一段切到哪一段：`(起色下标, 止色下标, 起高度比例, 止高度比例)`。
///
/// 四段的比例是 0 / 50 / 86 / 100%。**别用 `stop * 3` 去算下标**：86% 不是
/// 四等分点，算出来会落到地平线那一段上，于是下半屏整块偏紫。
const SEGMENTS: [(usize, usize, f32, f32); 3] =
    [(0, 1, 0., 0.5), (1, 2, 0.5, 0.86), (2, 3, 0.86, 1.)];

/// 夜空背景。作为根容器的第一个孩子放进去，`absolute` 铺满。
pub(super) fn night_sky() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, _, window, cx| {
            let sky = cx.theme().sky_stops();
            let neon = cx.theme().neon();

            let x = bounds.origin.x;
            let y = bounds.origin.y;
            let w = bounds.size.width;
            let h = bounds.size.height;

            // ── 夜空：三段拼四段 ──
            for (from, to, lo, hi) in SEGMENTS {
                window.paint_quad(gpui::fill(
                    gpui::Bounds {
                        origin: gpui::point(x, y + h * lo),
                        size: gpui::size(w, h * (hi - lo)),
                    },
                    gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(sky[from], 0.),
                        gpui::linear_color_stop(sky[to], 1.),
                    ),
                ));
            }

            // ── 辉光：自下而上淡出，压在夜空最底那一段上 ──
            let glow = h.min(px(GLOW));
            window.paint_quad(gpui::fill(
                gpui::Bounds {
                    origin: gpui::point(x, y + h - glow),
                    size: gpui::size(w, glow),
                },
                gpui::linear_gradient(
                    0.,
                    gpui::linear_color_stop(neon.opacity(0.10), 0.),
                    gpui::linear_color_stop(neon.opacity(0.0), 1.),
                ),
            ));

            // ── 地平线：左淡入 → 中间实心 → 右淡出 ──
            let line_y = y + h - px(HORIZON);
            let left = w * HORIZON_FADE;
            let right = w * (1. - HORIZON_FADE);
            window.paint_quad(gpui::fill(
                gpui::Bounds {
                    origin: gpui::point(x, line_y),
                    size: gpui::size(left, px(HORIZON)),
                },
                gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(neon.opacity(0.0), 0.),
                    gpui::linear_color_stop(neon.opacity(0.9), 1.),
                ),
            ));
            window.paint_quad(gpui::fill(
                gpui::Bounds {
                    origin: gpui::point(x + left, line_y),
                    size: gpui::size(right - left, px(HORIZON)),
                },
                neon.opacity(0.9),
            ));
            window.paint_quad(gpui::fill(
                gpui::Bounds {
                    origin: gpui::point(x + right, line_y),
                    size: gpui::size(w - right, px(HORIZON)),
                },
                gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(neon.opacity(0.9), 0.),
                    gpui::linear_color_stop(neon.opacity(0.0), 1.),
                ),
            ));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// 四段竖向是否首尾相接、盖满 0–100%。
///
/// 拆成纯数据是为了让"接缝"能被测：少一段或者比例写错，这条就红。
#[cfg(test)]
fn segments_cover_the_window() -> bool {
    let mut cursor = 0.;
    for (_, _, lo, hi) in SEGMENTS {
        if (lo - cursor).abs() > f32::EPSILON || hi <= lo {
            return false;
        }
        cursor = hi;
    }
    (cursor - 1.).abs() < f32::EPSILON
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 把 GPUI 的 `test` 过程宏带进了作用域；显式导入优先于 glob，
    // 于是 `#[test]` 又是内置那个了（`theme.rs` 里同一个坑）。
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn sky_gradient_has_no_gaps() {
        assert!(segments_cover_the_window(), "四段夜空没盖满窗口");
    }

    /// 每一段的起止色必须是不相同的两个下标，否则那一段是平的。
    #[test]
    fn every_sky_segment_changes_colour() {
        for (from, to, _, _) in SEGMENTS {
            assert_ne!(from, to, "有一段用了同一个色，看不出渐变");
        }
    }
}
