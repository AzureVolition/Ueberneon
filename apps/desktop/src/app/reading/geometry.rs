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

/// 页图在内存里留多远：可见页 ±这个数，再远的解压后位图就该还回去。
///
/// 1 页 A4 @1.5x ≈ 1.13M px ≈ 4.5MB（BGRA）。GPUI 的资产缓存只进不出，
/// 不主动还就是「越读越吃内存」——这是阅读器最贵的一笔常驻。
pub(in crate::app) const PAGE_IMAGE_KEEP: u32 = 24;

/// 哪些页的位图可以还给资产缓存：离当前页超过 [`PAGE_IMAGE_KEEP`] 的。
///
/// 抽成纯函数是为了让「保留窗口」能被测——真正释放时调的 `remove_asset`
/// 在无头环境里观察不到。
pub(in crate::app) fn pages_to_release(pages: &[u32], current: u32) -> Vec<u32> {
    pages
        .iter()
        .copied()
        .filter(|page| page.abs_diff(current) > PAGE_IMAGE_KEEP)
        .collect()
}

/// 视口覆盖的页范围（两端闭，0 起）。
///
/// 阅读器里「我在第几页、该加载哪几页」必须从**滚动偏移 + 视口高度**算，而不是
/// 问虚拟列表「这一帧你画了哪些项」。后者会把 `measure_item` 的单元素区间当可视范围
/// （gpui-base `virtual_list.rs:459`、`:325`），于是页码与加载范围都变成假的。
///
/// `offset` 是内容坐标里视口顶部的位置（非负），`viewport_h` 必须 > 0——没有布局时
/// 调用方不该调它，也不该用它下判断。
pub(in crate::app) fn visible_pages(
    metrics: &[(f32, f32)],
    offset: f32,
    viewport_h: f32,
    zoom: f32,
) -> (usize, usize) {
    if metrics.is_empty() {
        return (0, 0);
    }
    let viewport_h = viewport_h.max(1.0);
    let bottom = offset + viewport_h;
    let mut acc = 0.0;
    let mut first: Option<usize> = None;
    let mut last = 0usize;
    for (index, (_, height_pt)) in metrics.iter().enumerate() {
        let page_h = height_pt * zoom;
        // 页底落在视口顶部之下 → 这一页露出来了。
        if first.is_none() && acc + page_h > offset {
            first = Some(index);
        }
        // 页顶落在视口底部之上 → 这一页还在可视范围里。
        if acc < bottom {
            last = index;
        }
        acc += page_h + READER_PAGE_GAP;
    }
    // 滚到内容之外（或整本书比视口短）：退到最后一页。
    let first = first.unwrap_or(metrics.len() - 1);
    (first, last.max(first))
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

/// 窗口坐标 → (哪一页, 页内像素 x, y)。
///
/// 鼠标事件挂在**每一项的页槽**上（不是页覆盖层、也不是更外层的阅读区容器），
/// 槽高 = 页高 + 页间距，于是页与页之间那 `READER_PAGE_GAP` 的空隙也有事件，
/// 但空隙不属于任何一页——这里把它分派给最近的那页。
///
/// 规则：
/// * 指在某页框内 → 就是那页；
/// * 在页间空隙 → **最近**的那页，y 夹到页框内。x 一律**不夹**：点在页面左右留白
///   之外时 `hit_test` 本来就会返回 `None`，选区停住即可；夹了反而会把边界外的
///   鼠标位置悄悄改成一个合法的列坐标。
///
/// 空隙必须映射到“最近页”，否则“从本页底部拖到下一页”会在空隙里断一次：
/// 选区不会重置，但也不动，手感像掉帧。
pub(in crate::app) fn page_at(
    map: &std::rc::Rc<
        std::cell::RefCell<std::collections::HashMap<u32, gpui::Bounds<gpui::Pixels>>>,
    >,
    metrics: &[(f32, f32)],
    zoom: f32,
    position: gpui::Point<gpui::Pixels>,
) -> Option<(u32, f32, f32)> {
    let map = map.borrow();
    if map.is_empty() {
        return None;
    }
    // 页框高度**不能**从 prepaint 记下的 bounds 取：那里只有原点是真的
    // （canvas 元素在流式布局里高度是 0，实测 200×0）。高度与宽度一律按
    // 版式尺寸 × 缩放算——与 `reader_page_slot` 给 item 定的尺寸同源。
    let size_of = |page: u32| -> (f32, f32) {
        metrics
            .get(page as usize)
            .map(|(w, h)| (w * zoom, h * zoom))
            .unwrap_or((0.0, 0.0))
    };
    let local = |page: u32, origin: gpui::Point<gpui::Pixels>| {
        let (w, h) = size_of(page);
        let y = position
            .y
            .clamp(origin.y, origin.y + gpui::px(h))
            .max(origin.y);
        let _ = w;
        (
            page,
            f32::from(position.x - origin.x),
            f32::from(y - origin.y),
        )
    };
    // ① 指在某页框内：就是那页。
    if let Some((&page, bounds)) = map.iter().find(|(page, bounds)| {
        let page = **page;
        let (w, h) = size_of(page);
        let x = f32::from(position.x - bounds.origin.x);
        let y = f32::from(position.y - bounds.origin.y);
        x >= 0.0 && x <= w && y >= 0.0 && y <= h
    }) {
        return Some(local(page, bounds.origin));
    }
    // ② 页间空隙：按垂直距离取最近的一页（同距取页码小的，保证确定性）。
    map.iter()
        .map(|(&page, bounds)| {
            let (_, h) = size_of(page);
            let top = bounds.origin.y;
            let bottom = top + gpui::px(h);
            let dy = if position.y < top {
                top - position.y
            } else if position.y > bottom {
                position.y - bottom
            } else {
                gpui::px(0.)
            };
            (dy, page, bounds)
        })
        .min_by(|a, b| {
            a.0.as_f32()
                .partial_cmp(&b.0.as_f32())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        })
        .map(|(_, page, bounds)| local(page, bounds.origin))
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

    /// 可视页范围只看滚动偏移与视口高度——这是「我在第几页」的唯一依据。
    ///
    /// 它必须与 `page_for_offset` 同源：偏移落在某一页里，`visible_pages` 的第一页也必须是那一页。
    #[test]
    fn visible_pages_follows_offset_and_viewport() {
        // 10 页，每页 100pt，间距 16pt：页顶依次是 0, 116, 232, 348...
        let metrics: Vec<(f32, f32)> = (0..10).map(|_| (600.0, 100.0)).collect();

        // 视口 250pt 从页顶开始：0..100、100..200 全露，200..250 露一半 → 0..=2
        assert_eq!(visible_pages(&metrics, 0.0, 250.0, 1.0), (0, 2));
        // 往下滚 150：页 1（100..200）盖住 150 → 首页 1；视口到 400，页 3（348..448）还在里面
        assert_eq!(visible_pages(&metrics, 150.0, 250.0, 1.0), (1, 3));
        // 视口比一页还矮，且正好落在一页中间 → 只露那一页
        assert_eq!(visible_pages(&metrics, 130.0, 50.0, 1.0), (1, 1));
        // 空书与越界偏移
        assert_eq!(visible_pages(&[], 0.0, 500.0, 1.0), (0, 0));
        assert_eq!(visible_pages(&metrics, 99_999.0, 500.0, 1.0), (9, 9));
        // 视口高 0（还没布局）不许算出多页：调用方会先拦下，这里也不能 panic。
        let (first, last) = visible_pages(&metrics, 0.0, 0.0, 1.0);
        assert!(first <= last, "{first}..{last} 不能是倒的");

        /// 保留窗口的边界：±`PAGE_IMAGE_KEEP` 留，再远就还。
        #[test]
        fn page_images_are_released_outside_the_window() {
            assert_eq!(pages_to_release(&[0, 24, 25, 30], 0), vec![25, 30]);
            assert_eq!(pages_to_release(&[24, 26], 25), Vec::<u32>::new());
            // 往前翻也一样：离得远就是远，不分方向。
            assert_eq!(pages_to_release(&[1, 50], 26), vec![1, 50]);
            // 空输入不 panic。
            assert_eq!(pages_to_release(&[], 0), Vec::<u32>::new());
        }

        // 与 page_for_offset 同源：每一个页顶偏移都该落在同一页
        for page in 0..metrics.len() as u32 {
            let offset = reader_offset_for(&metrics, page, 0.0, 1.0).as_f32();
            let (back, _) = page_for_offset(&metrics, offset, 1.0);
            assert_eq!(back, page);
            assert_eq!(visible_pages(&metrics, offset, 120.0, 1.0).0, page as usize);
        }
    }
}

#[cfg(test)]
mod page_at_tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::prelude::v1::test;
    use std::rc::Rc;

    /// 三页竖排：页 0 在 0..100，页 1 在 116..216，页 2 在 232..332（间隔 16）。
    fn metrics() -> Vec<(f32, f32)> {
        vec![(200.0, 100.0); 3]
    }

    fn map() -> Rc<RefCell<HashMap<u32, gpui::Bounds<gpui::Pixels>>>> {
        let mut m = HashMap::new();
        for page in 0..3u32 {
            let top = page as f32 * 116.0;
            m.insert(
                page,
                gpui::Bounds {
                    origin: gpui::point(gpui::px(10.), gpui::px(top)),
                    size: gpui::size(gpui::px(200.), gpui::px(100.)),
                },
            );
        }
        Rc::new(RefCell::new(m))
    }

    /// 指在页里：就是那页，页内坐标等于窗口坐标减页原点。
    #[test]
    fn a_point_inside_a_page_maps_to_that_page() {
        let (page, x, y) = page_at(
            &map(),
            &metrics(),
            1.0,
            gpui::point(gpui::px(30.), gpui::px(150.)),
        )
        .unwrap();
        assert_eq!(page, 1);
        assert_eq!((x, y), (20.0, 34.0));
    }

    /// 指针在页间空隙里：按**最近页**报，y 夹到页框内。
    ///
    /// 两个方向都要对——向下拖时指针从页 0 的底部进入空隙，应当仍然报页 0、
    /// y 夹在页底；向上拖时从页 1 顶部进入空隙，应当报页 1、y 夹在页顶。
    /// 反了的话，跨页拖选会在越过页边界那一瞬跳到另一页的端点。
    #[test]
    fn a_point_in_the_gap_maps_to_the_nearest_page() {
        // 页 0 底 100，页 1 顶 116：y=105 离页 0 近。
        let (page, _, y) = page_at(
            &map(),
            &metrics(),
            1.0,
            gpui::point(gpui::px(30.), gpui::px(105.)),
        )
        .unwrap();
        assert_eq!(page, 0);
        assert_eq!(y, 100.0, "夹到页底");

        // y=112 离页 1 近。
        let (page, _, y) = page_at(
            &map(),
            &metrics(),
            1.0,
            gpui::point(gpui::px(30.), gpui::px(112.)),
        )
        .unwrap();
        assert_eq!(page, 1);
        assert_eq!(y, 0.0, "夹到页顶");

        // 页 1 底 216 / 页 2 顶 232，同理。
        let (page, _, y) = page_at(
            &map(),
            &metrics(),
            1.0,
            gpui::point(gpui::px(30.), gpui::px(230.)),
        )
        .unwrap();
        assert_eq!(page, 2);
        assert_eq!(y, 0.0);
    }

    /// 左右留白：x 不夹（页内 x 为负），交给 `hit_test` 返回 `None`。
    #[test]
    fn a_point_beside_a_page_keeps_x_outside() {
        let (page, x, _) = page_at(
            &map(),
            &metrics(),
            1.0,
            gpui::point(gpui::px(1.), gpui::px(150.)),
        )
        .unwrap();
        assert_eq!(page, 1);
        assert!(x < 0.0, "x 不该被夹进页面：{x}");
    }

    /// 一页都没画（还没布局）时返回 `None`，调用方直接忽略这次移动。
    #[test]
    fn no_painted_page_yields_nothing() {
        let empty: Rc<RefCell<HashMap<u32, gpui::Bounds<gpui::Pixels>>>> = Rc::default();
        assert!(
            page_at(
                &empty,
                &metrics(),
                1.0,
                gpui::point(gpui::px(30.), gpui::px(30.))
            )
            .is_none()
        );
    }
}
