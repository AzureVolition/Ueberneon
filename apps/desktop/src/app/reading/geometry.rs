//! 阅读几何：页槽间距、页码步进、页码与滚动偏移互为逆、页面坐标换算。

use super::super::*;

/// 阅读器页面之间的间距与上下留白。滚动偏移用同一组常量计算，避免视觉与
/// 计算漂移。
pub(in crate::app) const READER_PAGE_GAP: f32 = 16.0;

pub(in crate::app) const READER_PAGE_PAD: f32 = 0.0;

/// 缩放后要把视口放到「第 page 页、页内 fraction 处」时，内容坐标该滚到哪。
/// 与 `material_view` 使用的 `READER_PAGE_GAP` / `READER_PAGE_PAD` 必须一致。
/// 前后翻一页，两端夹住。`pages` 为 0 时返回 0（调用方已提前返回）。
///
/// 抽成纯函数是为了让「连击翻页的边界」能被测——样本 PDF 只有 1 页，
/// UI 层没法用它验证多页连击。
pub(in crate::app) fn stepped_page(base: u32, delta: i64, pages: u32) -> u32 {
    (base as i64 + delta).clamp(0, pages.saturating_sub(1) as i64) as u32
}

/// `reader_offset_for` 的逆：滚动偏移 → (第几页, 页内比例)。
///
/// 与 `reader_offset_for` 互为逆函数，这一点由 `page_offset_roundtrip` 守住。
/// 它是纯函数（不碰 UI、不读字段），所以「跳页算得对不对」能被单元测试锁住，
/// 而不再依赖「跑一遍看看」。
pub(in crate::app) fn page_for_offset(
    metrics: &[(f32, f32)],
    offset: f32,
    zoom: f32,
) -> (u32, f32) {
    let mut acc = 0.0;
    for (index, (_, height_pt)) in metrics.iter().enumerate() {
        let page_h = height_pt * zoom;
        if offset < acc + page_h {
            return (
                index as u32,
                ((offset - acc) / page_h.max(1.0)).clamp(0.0, 1.0),
            );
        }
        acc += page_h + READER_PAGE_GAP;
    }
    (metrics.len().saturating_sub(1) as u32, 0.0)
}

pub(in crate::app) fn reader_offset_for(
    metrics: &[(f32, f32)],
    page: u32,
    fraction: f32,
    zoom: f32,
) -> gpui::Pixels {
    let page = page.min(metrics.len().saturating_sub(1) as u32) as usize;
    let mut offset = READER_PAGE_PAD;
    for (_, height_pt) in metrics.iter().take(page) {
        offset += height_pt * zoom + READER_PAGE_GAP;
    }
    if let Some((_, height_pt)) = metrics.get(page) {
        offset += height_pt * zoom * fraction.clamp(0.0, 1.0);
    }
    px(offset)
}

/// Bounds origin of a loaded page, in window coordinates.
pub(in crate::app) fn page_origin(
    map: &std::rc::Rc<
        std::cell::RefCell<std::collections::HashMap<u32, gpui::Bounds<gpui::Pixels>>>,
    >,
    page: u32,
) -> (gpui::Pixels, gpui::Pixels) {
    map.borrow()
        .get(&page)
        .map(|b| (b.origin.x, b.origin.y))
        .unwrap_or((gpui::px(0.), gpui::px(0.)))
}

/// Window position → page-local pixels.
pub(in crate::app) fn page_local(
    map: &std::rc::Rc<
        std::cell::RefCell<std::collections::HashMap<u32, gpui::Bounds<gpui::Pixels>>>,
    >,
    page: u32,
    position: gpui::Point<gpui::Pixels>,
) -> (f32, f32) {
    let (ox, oy) = page_origin(map, page);
    (f32::from(position.x - ox), f32::from(position.y - oy))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    /// 跳页的数学必须能被单元测试锁住：`reader_offset_for` 与 `page_for_offset` 互为逆。
    ///
    /// 这条测试是「跳转算得对不对」的唯一机械保证——UI 层的异步时序没法在单测里复现，
    /// 但「算出来的偏移能不能读回同一页」可以。
    #[test]
    fn page_offset_roundtrip() {
        // 178 页，页高不等，覆盖三种缩放。
        let metrics: Vec<(f32, f32)> = (0..178)
            .map(|i| (600.0, 700.0 + (i % 7) as f32 * 13.0))
            .collect();
        for zoom in [0.75_f32, 1.0, 1.5] {
            for page in 0..metrics.len() as u32 {
                let offset = reader_offset_for(&metrics, page, 0.0, zoom).as_f32();
                let (back, fraction) = page_for_offset(&metrics, offset, zoom);
                assert_eq!(
                    back, page,
                    "zoom {zoom} page {page} -> offset {offset} -> page {back}"
                );
                assert!(
                    fraction.abs() < 1e-4,
                    "页顶的页内比例应为 0，得到 {fraction}"
                );
            }
            for fraction in [0.25_f32, 0.5, 0.99] {
                let offset = reader_offset_for(&metrics, 42, fraction, zoom).as_f32();
                let (back, back_fraction) = page_for_offset(&metrics, offset, zoom);
                assert_eq!(back, 42);
                assert!(
                    (back_fraction - fraction).abs() < 1e-3,
                    "zoom {zoom} fraction {fraction} 回来变成 {back_fraction}"
                );
            }
        }
    }

    /// 连击翻页的边界：两端夹住，单页书不动。
    ///
    /// `turn_page` 以 `requested_page`（上一次请求的目标）为基准，这条测的是它调用的
    /// 纯函数——样本 PDF 只有 1 页，多页连击只能在函数层断言。
    #[test]
    fn page_steps_clamp_at_both_ends() {
        // 连击三下：0 -> 1 -> 2 -> 3，起点是「请求的目标」而不是旧可见页。
        assert_eq!(stepped_page(0, 1, 10), 1);
        assert_eq!(stepped_page(1, 1, 10), 2);
        assert_eq!(stepped_page(2, 1, 10), 3);
        // 两端夹住。
        assert_eq!(stepped_page(0, -1, 10), 0);
        assert_eq!(stepped_page(9, 1, 10), 9);
        // 单页书：两个方向都不动。
        assert_eq!(stepped_page(0, 1, 1), 0);
        assert_eq!(stepped_page(0, -1, 1), 0);
    }

    /// 缩放恢复的偏移量要和渲染用的间距、留白一致。
    #[test]
    fn zoom_offset_accounts_for_gaps_and_page_fraction() {
        let metrics = vec![(600.0, 200.0), (600.0, 300.0)];
        let offset = reader_offset_for(&metrics, 1, 0.5, 2.0).as_f32();
        // (200*2 + 16) + 300*2*0.5 = 716
        assert!((offset - 716.0).abs() < 0.01, "got {offset}");
        assert_eq!(reader_offset_for(&metrics, 0, 0.0, 2.0).as_f32(), 0.0);
    }
}
