//! 工作区的界面测试。
//!
//! 原先挤在 `app/mod.rs` 末尾（约 2900 行），把实现文件和测试混在一起。搬出来之后
//! `mod.rs` 只留一行 `#[cfg(test)] mod ui_tests;`。
//!
//! 这里是 `app` 的子模块，所以 `use super::*;` 就能拿到被测的私有类型与私有方法。

use super::*;
use crate::app::services::math_module_root;

// `app.rs` does `use gpui_kit::*;`, which brings gpui's own `test` proc macro
// into scope and shadows the built-in `#[test]` — writing `#[test]` then
// expands gpui's macro, which emits `#[test]`, which expands again. An
// explicit import outranks a glob, so `#[test]` means the real one again.
use std::prelude::v1::test;

const SAMPLE_PDF: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/sample-cjk.pdf"
);

/// 4 页、带书签目录。单页样张测不出「布局 pass 来问尺寸」那条路径：
/// 它只有一页时，假可视范围 `0..1` 与真实可视范围恰好重合，引擎就恰巧不振荡。
const OUTLINE_PDF: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/sample-outline.pdf"
);

type Ui = (
    gpui::TestAppContext,
    gpui::WindowHandle<WorkspaceView>,
    PathBuf,
);

/// A real `WorkspaceView` over a throwaway workspace, in a test window.
///
/// GPUI's `TestAppContext` supplies a mock platform, so no display is needed.
/// 网页快照在材料页走段落视图，不进 PDF 管线（那里只会说「没有可显示的页面」）。
#[test]
fn a_web_snapshot_is_read_as_paragraphs_not_as_pdf_pages() {
    let (mut cx, handle, _root) = ui("web-snapshot-read");
    handle
        .update(&mut cx, |view, _window, cx| {
            let report = view
                .material
                .import_web_snapshot(
                    b"<html><body><h1>Vector space</h1>\
                      <p>A vector space is a set closed under addition.</p></body></html>",
                    "https://example.com/vector-space",
                    Some("Vector space - example"),
                )
                .expect("网页快照导入应当成功");
            view.reload_materials(cx);

            let ix = view
                .materials
                .iter()
                .position(|m| m.material.id == report.material.id)
                .expect("新材料要出现在材料库里");
            view.current_material = Some(ix);
            assert_eq!(view.materials[ix].material.material_type, "web_snapshot");
            assert_eq!(view.materials[ix].pages, 0, "网页没有「页」");

            let _ = view.snapshot_view(cx);
            assert!(
                view.pdf_error.is_none(),
                "网页快照不该被当成 PDF 渲染：{:?}",
                view.pdf_error
            );
            assert!(
                view.snapshot_blocks.len() >= 2,
                "标题与段落都要在：{:?}",
                view.snapshot_blocks.len()
            );
            let text: String = view
                .snapshot_blocks
                .iter()
                .filter_map(|b| b.content.clone())
                .collect::<Vec<_>>()
                .join(" ");
            assert!(text.contains("Vector space"), "{text}");
            assert!(text.contains("closed under addition"), "{text}");
        })
        .unwrap();
}

fn ui(label: &str) -> Ui {
    let mut cx = gpui::TestAppContext::single();
    let dir = std::env::temp_dir().join(format!(
        "ueberneon-ui-{label}-{}",
        ueberneon_storage::Store::next_id("t")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    cx.update(gpui_kit::init);
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let services = Services::at(ws, None).unwrap();
    let handle = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
    (cx, handle, dir)
}

/// Paint one frame of the workspace.
///
/// In tests the window's root *is* the `WorkspaceView`, so a plain
/// `window.draw` runs its `render` — which is what actually exercises the
/// Markdown text view.
fn paint(handle: gpui::WindowHandle<WorkspaceView>, cx: &mut gpui::TestAppContext) {
    gpui::VisualTestContext::from_window(handle.into(), cx)
        .update(|window, cx| window.draw(cx).clear(cx));
}

/// 一帧布局**不许**改写读者状态。
///
/// 这条锁的是「打开目录 → 页面变灰」的形状。`VirtualList::request_layout` 会先调
/// `measure_item`，而它用**单元素区间 `0..1`** 去回调我们的渲染闭包（gpui-base
/// `virtual_list.rs:459`、`:325`）。回调一旦把每次调用都当可视范围，就会写页码、
/// 发加载请求；完成时 `reader_pages` 被整批换成第 1–2 页，正在看的页退化成灰块。
///
/// 为什么是源码守卫而不是行为断言：把这件事写成行为断言时，测试**不会红，会挂住**。
/// 布局 pass 把 `page_index` 写成 1、prepaint 再写回真实页，两者不等 → `cx.defer_in`
/// 排帧 → 下一帧重复 → `flush_effects → draw` 永不收敛（2026-12-01 实测，`sample()`
/// 采样落在 `flush_effects`→`window.draw`）。这本身就是这条 bug 更重的一副面孔：
/// 阅读器任何一帧都不会收敛。等 S2 把回调改成纯函数之后，行为断言才写得出来。
#[test]
fn layout_pass_must_not_touch_reader_state() {
    let src = include_str!("reading/view.rs");
    let callback = src
        .split("v_virtual_list(")
        .nth(1)
        .expect("正文用虚拟列表画页")
        .split(".track_scroll(")
        .next()
        .expect("虚拟列表带 track_scroll");
    // 触发词拆开拼再查，否则断言会命中自己的注释与消息文本。
    for forbidden in [
        ["this.", "page_index"].concat(),
        ["load_page", "_range("].concat(),
        ["load_current", "_page("].concat(),
        ["defer", "_in("].concat(),
        ["record", "_progress("].concat(),
        ["persist", "_ui("].concat(),
    ] {
        assert!(
            !callback.contains(&forbidden),
            "渲染回调必须只画不发状态：出现了 `{forbidden}`。\n\
             布局 pass（measure_item）会用 0..1 调它，写进去的页码与加载范围都是假的。"
        );
    }
}

/// 一个只有几何的假页：测试只关心 `index`，不关心位图内容。
fn fake_page(index: u32) -> crate::reader::RenderedPage {
    crate::reader::RenderedPage {
        index,
        image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
        scale: 1.5,
        width: 918.0,
        height: 1188.0,
        layout: std::sync::Arc::new(ueberneon_pdf::layout::page_layout(&[], 612.0, 792.0)),
    }
}

/// 一帧布局**不许**改写读者状态。
///
/// 这条锁的是「打开目录 → 页面变灰」。`VirtualList::request_layout` 会先调
/// `measure_item`，而它用**单元素区间 `0..1`** 去回调渲染闭包（gpui-base
/// `virtual_list.rs:459`、`:325`）。闭包一旦把每次调用都当可视范围，页码就会被写成 1、
/// `reader_pages` 被换成第 1–2 页，正在看的那页退化成灰块。
///
/// 更重的形态是振荡：布局写 0、prepaint 写回真实页，两者不等就排下一帧，永不收敛。
/// 所以这条既要「状态没被动」，也要「一帧能收敛」——它必须跑完而不是挂住。
///
/// 不用真的开阅读窗口：`render` 只看 `chrome`（`app/mod.rs:1987-1992`），把主窗口的
/// chrome 切成 Reader 就足以让真实布局走到 `material_view`，且不用泵异步任务。
#[test]
fn layout_pass_does_not_reset_the_reader() {
    let (mut cx, handle, dir) = ui("layout-pass");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let material_id = handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            assert_eq!(view.materials.len(), 1, "样张该导入成一份材料");
            assert_eq!(view.materials[0].pages, 4, "样张是 4 页");
            let id = view.materials[0].material.id.clone();

            // 造一个「稳定停在阅读第 3 页页顶」的现场。偏移必须与页码一致，
            // 否则测的不是真实现场：真实阅读时两者都来自同一个滚动位置。
            // 用 `scroll_to_item` 而不是直接 `set_offset`——虚拟列表在下一次 prepaint
            // 里才会把偏移夹进自己的内容范围，直推句柄会被它覆盖回去。
            let zoom = 1.5_f32;
            view.chrome = ViewChrome::Reader;
            view.current_material = Some(0);
            view.page_task = None;
            view.page_loading = false;
            view.reader_loading_range = None;
            view.reader_zoom = zoom;
            view.reader_metrics = vec![(612.0, 792.0); 4];
            view.reader_metrics_material = Some(id.clone());
            view.reader_pages_material = Some(id.clone());
            view.reader_pages = (1..=3).map(fake_page).collect();
            view.page_index = 2;
            // 贴顶到第 3 页：每页 792*1.5 + 16 间距，两页的累计高度。
            let offset = 2.0 * (792.0 * view.reader_zoom + 16.0);
            view.reader_scroll
                .base_handle()
                .set_offset(gpui::point(px(0.), px(-offset)));
            id
        })
        .unwrap();

    // 第一帧量出视口尺寸并把 `scroll_to_item(2)` 落到偏移上（此时 bounds 还是 0，
    // 视口高为 0 → 什么也不判断）；第二帧才是真实布局下的可视范围。
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    handle
        .update(&mut cx, |view, _window, _cx| {
            let loaded: Vec<u32> = view.reader_pages.iter().map(|p| p.index).collect();
            let mut problems = Vec::new();
            if view.reader_pages_material.as_deref() != Some(material_id.as_str()) {
                problems.push("材料没换，加载范围却被重设了".to_string());
            }
            if loaded != vec![1, 2, 3] {
                problems.push(format!("已加载的页被换掉了：{loaded:?}"));
            }
            if view.page_index != 2 {
                problems.push(format!("页码被改写：{}", view.page_index));
            }
            if view.reader_loading_range == Some((0, 1)) {
                problems.push("布局 pass 请求了第 1-2 页".to_string());
            }
            if view.reader_metrics.len() != 4 {
                problems.push(format!("页面尺寸被清了：{}", view.reader_metrics.len()));
            }
            assert!(
                problems.is_empty(),
                "一帧布局改写了读者状态（打开目录就会变灰）：{problems:?}"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 跳转落地要把**目标页**落库，不能写跳转前的位置。
///
/// 旧行为：`jump_to_page` 末尾直接 `record_progress`，而那时滚动偏移还是旧的，
/// `reader_top_anchor()` 读到的是跳转前的页——于是「点目录跳过去，重启回到旧页」。
#[test]
fn jumping_persists_the_target_page() {
    let (mut cx, handle, dir) = ui("jump-progress");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let (id, target) = handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.current_material = Some(0);
            let target = 3u32;
            view.jump_to_page(target, cx);
            (id, target)
        })
        .unwrap();
    // 等加载与滚动落位。
    for _ in 0..6 {
        cx.run_until_parked();
    }

    handle
        .update(&mut cx, |view, _window, _cx| {
            let saved = view.material.progress(&id).unwrap();
            assert_eq!(
                saved.map(|p| p.page_index),
                Some(target),
                "跳转落地后库里的进度应该是目标页"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 大纲必须是树：层级来自章节的 `parent_id` 链，不能一律 0。
///
/// `sample-outline.pdf` 的书签是三级结构（第1章 → 1.1 → 第2章 → 2.1），
/// 导进库后 `document_sections` 带 `parent_id`。大纲若把层级写死 0，
/// 「有没有子节点」永远为假，展开/收起箭头根本不出现——这是用户报的「不是树」。
#[test]
fn the_outline_keeps_the_section_tree_depth() {
    let (mut cx, handle, dir) = ui("outline-tree");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            view.current_material = Some(0);
            view.page_task = None;
            view.page_loading = false;
            view.load_current_page(cx);
        })
        .unwrap();
    for _ in 0..8 {
        cx.run_until_parked();
    }
    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(
                view.outline.len() >= 3,
                "样张有 4 条书签，大纲不该是空的：{:?}",
                view.outline.len()
            );
            assert!(
                view.outline.iter().any(|entry| entry.level > 0),
                "子章节的 level 必须大于 0（否则大纲不成树）：{:?}",
                view.outline
                    .iter()
                    .map(|e| (e.title.clone(), e.level))
                    .collect::<Vec<_>>()
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 用户点过的条目**覆盖**默认折叠，双向都算。
///
/// 默认 = `(目录, 当前页)` 的纯函数；用户改动另存一层。混在一起的话，
/// 改一次默认规则就会和旧记录打架（旧默认值冒充用户意图）。
#[test]
fn user_collapse_choices_override_the_default() {
    let mut outline = Vec::new();
    for chapter in 0..3u32 {
        let base = chapter * 20 + 1;
        outline.push(OutlineEntry {
            title: format!("第 {} 章", chapter + 1),
            page: Some(base),
            level: 0,
        });
        outline.push(OutlineEntry {
            title: format!("{}.1", chapter + 1),
            page: Some(base + 5),
            level: 1,
        });
    }
    // 默认：只展开当前页（第 2 章）那一支。
    let defaults = default_collapsed(&outline, Some(25));
    assert!(!defaults.contains("第 2 章"));

    // 用户把当前那支折起来 → 覆盖默认。
    let overrides = std::collections::HashMap::from([("第 2 章".to_string(), true)]);
    let merged = collapsed_titles(&outline, Some(25), &overrides);
    assert!(merged.contains("第 2 章"), "用户明确折叠要生效");

    // 用户把别的支展开 → 也覆盖默认。
    let overrides = std::collections::HashMap::from([("第 1 章".to_string(), false)]);
    let merged = collapsed_titles(&outline, Some(25), &overrides);
    assert!(!merged.contains("第 1 章"), "用户明确展开要生效");
}

/// 选中标识取「不晚于当前页的最后一条」，不是相等匹配。
///
/// 条目记章节起始页，正在读的那页极少正好等于某条起始页；相等匹配的话
/// 大多数位置一条都不高亮，用户看不出「我在哪一章」。
#[test]
fn the_outline_marks_the_branch_you_are_reading() {
    let rows: Vec<crate::app::pages::materials::OutlineRow> = [
        ("第 1 章", Some(1)),
        ("1.1", Some(10)),
        ("1.2", Some(40)),
        ("第 2 章", Some(80)),
        ("2.1", Some(90)),
    ]
    .into_iter()
    .map(|(title, page)| crate::app::pages::materials::OutlineRow {
        title: title.to_string(),
        page,
        indent: 0.0,
        has_children: false,
        collapsed: false,
    })
    .collect();

    let active = |page: u32| {
        crate::app::pages::materials::outline_active_index(&rows, page)
            .map(|ix| rows[ix].title.clone())
    };
    assert_eq!(active(1), Some("第 1 章".into()));
    assert_eq!(
        active(30),
        Some("1.1".into()),
        "落在 1.1 的范围内就高亮 1.1"
    );
    assert_eq!(active(79), Some("1.2".into()));
    assert_eq!(active(95), Some("2.1".into()));
    assert_eq!(active(9999), Some("2.1".into()), "读到末尾仍停在最后一条");
}

/// 大纲必须虚拟化：条目数上千时也只建视口那几行。
///
/// 带章节树的书（`sections` 转 `outline` 全是 level 0，一条都不折叠）动辄上千条，
/// 每帧为每条建一个 `h_flex` 就是 3ms——落到 `[frame] render avg` 上能看见。
/// 这条是源码守卫：`outline_panel` 里不许再出现「对全部行 `.children(...)`」的写法。
#[test]
fn the_outline_virtualizes_its_rows() {
    let src = include_str!("pages/materials.rs");
    let panel = src
        .split("fn outline_panel(")
        .nth(1)
        .expect("outline_panel 存在")
        .split("fn outline_rows(")
        .next()
        .expect("outline_rows 在它后面");
    assert!(
        panel.contains("v_virtual_list("),
        "大纲要交给虚拟列表：条目上千时每帧全建一遍会吃掉 3ms"
    );
    assert!(
        !panel.contains(".children(outline_rows("),
        "不许再把整份目录一次性塞进普通容器"
    );
}

/// 冷页先出低清档，停手 200ms 后同一页换成高清档。
///
/// 两条断言各管一件事：
///  1. 第一眼拿到的是低清（`s10`，612×792），**不是空灰块**；
///  2. 定时器到点后**同一页**变成高清（`s15`，918×1188），显示尺寸不变。
/// 把 `low_stage_scale` 改成恒 `None`（不做两段式），第一条立刻红；
/// 把 `schedule_highres_swap` 去掉，第二条红。只测档位计算的话两条都测不到。
#[test]
fn low_res_shows_before_high_res() {
    let (mut cx, handle, _dir) = ui("two-stage");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            view.current_material = Some(0);
            view.reader_zoom = 1.5;
            view.load_page_range(0, 0, false, None, cx);
        })
        .unwrap();
    for _ in 0..12 {
        cx.run_until_parked();
    }

    let first = handle
        .update(&mut cx, |view, _window, _cx| {
            let page = view
                .reader_pages
                .iter()
                .find(|p| p.index == 0)
                .expect("第一页要上屏");
            (page.raster().width, page.raster().height, page.width)
        })
        .unwrap();
    assert_eq!(
        (first.0, first.1),
        (612, 792),
        "冷页第一眼必须是低清档（1.0x），不是空灰块也不是高清"
    );

    // 停手 200ms：定时器到点，补渲高清并原地换位图。
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    for _ in 0..12 {
        cx.run_until_parked();
    }

    let after = handle
        .update(&mut cx, |view, _window, _cx| {
            let page = view
                .reader_pages
                .iter()
                .find(|p| p.index == 0)
                .expect("换档不能把页撤下去");
            (page.raster().width, page.raster().height, page.width)
        })
        .unwrap();
    assert_eq!(
        (after.0, after.1),
        (918, 1188),
        "停手后必须换成高清档（1.5x）"
    );
    assert_eq!(after.2, first.2, "换的是位图，不是显示尺寸");
}

/// 当前窗口之后的几页要提前渲进磁盘缓存——滚动时只剩读文件 + 解码。
///
/// 判据用 `load_cached_page`：它只在磁盘缓存命中时返回 `Some`。加载完 0..=1 之后，
/// 第 3 页（index 2）应当已经躺在缓存里，而第 4 页（index 3）不该被预热到
/// （`PREFETCH_PAGES = 4`，从 hi=1 往后数是 2..=5，这里只在不越界时断言）。
#[test]
fn pages_ahead_are_warmed_into_the_disk_cache() {
    let (mut cx, handle, dir) = ui("prefetch");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let (id, source) = handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            view.current_material = Some(0);
            let id = view.materials[0].material.id.clone();
            let source = view.material.original_file(&id).unwrap().unwrap();
            // 只请求第一页：0 与 1 在这一批里渲染，2 及以后该由预热补上。
            view.load_page_range(0, 0, false, None, cx);
            (id, source)
        })
        .unwrap();
    for _ in 0..12 {
        cx.run_until_parked();
    }

    let doc = ueberneon_pdf::open(&source).unwrap();
    let root = handle
        .update(&mut cx, |view, _window, _cx| view.workspace_root.clone())
        .unwrap();
    let warmed = reader::load_cached_page(&doc, 2, 1.5, &root, &id, &source);
    assert!(
        warmed.is_some(),
        "第 3 页应当已被预热进磁盘缓存（滚动过去才能立刻出图）"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 扫描页 OCR 不许待在「渲染一页」里。
///
/// 它是一条独立的阶段（`ocr_focus_page`，页都上屏之后才跑）：OCR 慢只该让选区晚点能拖，
/// 不该让页面晚点出现。这条守的是「有人图方便把它塞回 render_one」——
/// 一旦塞回去，扫描书的每一页都要等 ONNX。
#[test]
fn scanned_page_ocr_is_not_in_the_render_path() {
    let src = include_str!("reading/load.rs");
    let render_one = src
        .split("fn render_one(")
        .nth(1)
        .expect("PageSource::render_one 存在")
        .split("fn ocr_focus_page(")
        .next()
        .expect("ocr_focus_page 是独立函数");
    for forbidden in [
        ["ocr_page", "_chars("].concat(),
        ["page_text", "_with_doc("].concat(),
    ] {
        assert!(
            !render_one.contains(&forbidden),
            "渲染一页里出现了 `{forbidden}`：扫描页会从「选区晚点能拖」退化成「页面晚点出现」。"
        );
    }
}

/// 全命中缓存的那一批加载必须自己收尾：`page_loading` 要放下来。
///
/// 这一条锁的是 S4 拆两段时差点留下的坑：阶段一没有缺页就直接 `return`，
/// 标志位永远停在 true，于是 `sync_visible_pages` 被自己的闸门挡住——
/// 滚动到没缓存的页就一直是灰的，而且不会有任何报错。
#[test]
fn a_fully_cached_load_clears_the_loading_flag() {
    let (mut cx, handle, dir) = ui("cached-load-flag");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    // 先真正加载一次，把 0..=1 两页写进磁盘缓存。
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            view.current_material = Some(0);
            view.load_page_range(0, 1, false, None, cx);
        })
        .unwrap();
    for _ in 0..8 {
        cx.run_until_parked();
    }

    handle
        .update(&mut cx, |view, _window, cx| {
            assert!(
                !view.page_loading,
                "预热那一批都没收尾的话，后面测的就不是全命中"
            );
            // 再请求同一个范围：此时两页都在磁盘缓存里，阶段一应当是零缺页。
            view.load_page_range(0, 1, false, None, cx);
            assert!(view.page_loading, "请求发出后标志应当为真");
        })
        .unwrap();
    for _ in 0..8 {
        cx.run_until_parked();
    }
    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(
                !view.page_loading,
                "全命中缓存的那一批没有收尾：page_loading 卡在 true，之后再也加载不了新页"
            );
            assert!(
                view.reader_loading_range.is_none(),
                "同上：reader_loading_range 也该清掉"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 开/关大纲（阅读区宽度变化）不能把正在看的页弄丢。
///
/// 这是用户报的那一手动作本身：虚拟列表会因宽度变化全量重算，旧代码借那个时机
/// 拿 `measure_item` 的假范围改写状态，页就全灰了。
#[test]
fn toggling_the_outline_keeps_the_page() {
    let (mut cx, handle, dir) = ui("outline-toggle");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.chrome = ViewChrome::Reader;
            view.current_material = Some(0);
            view.page_task = None;
            view.page_loading = false;
            view.reader_loading_range = None;
            view.reader_zoom = 1.5;
            view.reader_metrics = vec![(612.0, 792.0); 4];
            view.reader_metrics_material = Some(id.clone());
            view.reader_pages_material = Some(id.clone());
            view.reader_pages = (1..=3).map(fake_page).collect();
            view.page_index = 2;
            // 贴顶到第 3 页：每页 792*1.5 + 16 间距，两页的累计高度。
            let offset = 2.0 * (792.0 * view.reader_zoom + 16.0);
            view.reader_scroll
                .base_handle()
                .set_offset(gpui::point(px(0.), px(-offset)));
        })
        .unwrap();
    for _ in 0..3 {
        paint(handle, &mut cx);
    }

    // 反复开/关大纲：每次都是一次宽度变化 + 重新布局。
    for round in 0..3 {
        handle
            .update(&mut cx, |view, _window, cx| {
                view.reader_outline = round % 2 == 0;
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);
        handle
            .update(&mut cx, |view, _window, _cx| {
                let loaded: Vec<u32> = view.reader_pages.iter().map(|p| p.index).collect();
                assert_eq!(
                    loaded,
                    vec![1, 2, 3],
                    "第 {round} 次开/关大纲把已加载的页换掉了"
                );
                assert_eq!(view.page_index, 2, "第 {round} 次开/关大纲把页码改了");
            })
            .unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn folder_row_fixture(
    id: &str,
    parent: Option<&str>,
    name: &str,
    sort_order: i64,
) -> ueberneon_domain::MaterialFolder {
    ueberneon_domain::MaterialFolder {
        id: id.to_string(),
        parent_id: parent.map(|p| p.to_string()),
        name: name.to_string(),
        sort_order,
        created_at: chrono::Utc::now(),
    }
}

/// 点左侧导航的「材料」只该进材料库，不该弹出一个阅读窗口。
///
/// 回归：阅读搬进独立窗口后，`go_to(Materials)` 里那句"顺手打开当前/第一份材料"
/// 变成了"点导航就开窗"。
#[test]
fn opening_the_materials_page_does_not_pop_a_reader_window() {
    let (mut cx, handle, dir) = ui("materials-nav");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            view.go_to(WorkspacePage::Materials, window, cx);
            assert!(
                view.reader_window.is_none(),
                "点「材料」不该弹阅读窗口；阅读要双击材料才进"
            );
            assert_eq!(view.page, WorkspacePage::Materials);
            assert!(
                view.tabs
                    .iter()
                    .any(|t| matches!(t.kind, TabKind::Material { material_id: None })),
                "要停在材料库那一页上"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 左右分工不能含糊：库页只给知识上下文，阅读窗口只给材料详情。
///
/// 这条是产品口径（`docs/decisions/0007-reading-window.md`）。曾经的形状是两边都画
/// `detail_panel`，于是「目录」同时出现在库页右栏和阅读器大纲里——两处维护同一件事。
#[test]
fn library_shows_context_only_and_the_reader_shows_detail_only() {
    use crate::app::pages::materials::{library_side, reader_side};
    assert_eq!(
        library_side(MaterialPanel::Detail),
        None,
        "库页不画材料详情"
    );
    assert_eq!(
        library_side(MaterialPanel::Context),
        Some(MaterialPanel::Context)
    );
    assert_eq!(
        reader_side(MaterialPanel::Detail),
        Some(MaterialPanel::Detail)
    );
    assert_eq!(
        reader_side(MaterialPanel::Context),
        None,
        "阅读窗口不画知识上下文"
    );

    // 详情面板里不许再有「目录」段：阅读窗口本来就有大纲，重复一次就会走样。
    let src = include_str!("pages/materials.rs");
    let body = src
        .split("fn detail_panel(")
        .nth(1)
        .expect("detail_panel 存在")
        .split("\nfn ")
        .next()
        .expect("函数体以下一个函数声明结束");
    assert!(
        !body.contains("side_section(\"目录\""),
        "材料详情不该重复大纲的目录段（大纲在阅读窗口里）"
    );
}

/// 阅读进度落库、不落界面偏好：两个窗口同时开也不会互相覆盖。
#[test]
fn reading_position_lands_in_the_library_not_in_ui_prefs() {
    let (mut cx, handle, dir) = ui("progress");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.current_material = Some(0);
            view.reader_zoom = 1.5;
            view.jump_to_page(0, cx);
            let saved = view.material.progress(&id).unwrap();
            assert_eq!(
                saved.map(|p| p.page_index),
                Some(0),
                "读到第 1 页要在库里留一行（0 = 第一页，不是「没读过」）"
            );
            view.persist_ui(cx);
        })
        .unwrap();

    let prefs = prefs::load(dir.to_str().unwrap());
    assert!(
        prefs.positions.is_empty(),
        "页码搬进表以后，偏好文件不该再留一份（两个窗口会互相覆盖）"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 主窗口的材料页是「库」：打开材料只送去阅读窗口，不在这里加阅读标签。
#[test]
fn the_main_window_library_does_not_grow_reader_tabs() {
    let (mut cx, handle, dir) = ui("library-page");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            let before = view.tabs.len();
            view.open_material(0, window, cx);
            assert!(
                view.reader_window.is_some(),
                "阅读要进阅读窗口，不是填进主窗口"
            );
            assert_eq!(view.tabs.len(), before, "主窗口不该多出材料页签");
            assert_eq!(view.page, WorkspacePage::Materials);
            assert!(view.materials[0].pages > 0, "封面墙要按真实页数画进度");
        })
        .unwrap();
    // 主窗口画一帧：库页（树 + 封面墙 + 详情）不该 panic。
    paint(handle, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 右键：没有选区就整行选中，然后唤出操作栏；再点空白处收起。
///
/// 「先拖选再右键」是两次动作——读的时候想抄一行，右键一次就该够。
#[test]
fn right_click_selects_the_line_under_the_pointer_and_opens_the_menu() {
    let (mut cx, handle, dir) = ui("right-click-menu");
    handle
        .update(&mut cx, |view, _window, cx| {
            // 造三行文字：abc / def / ghi（每字符 8pt 宽、行高 12pt）。
            let mut chars = Vec::new();
            for (row, text) in ["abc", "def", "ghi"].iter().enumerate() {
                for (col, ch) in text.chars().enumerate() {
                    let x = 4.0 + col as f64 * 8.0;
                    let top = 10.0 + row as f64 * 12.0;
                    chars.push(ueberneon_pdf::TextChar {
                        ch,
                        left: x,
                        right: x + 8.0,
                        top: 300.0 - top,
                        bottom: 300.0 - top - 10.0,
                        font_size: 10.0,
                    });
                }
            }
            let layout = ueberneon_pdf::layout::page_layout(&chars, 100.0, 300.0);
            view.reader_pages = vec![crate::reader::RenderedPage {
                index: 0,
                image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
                scale: 1.0,
                width: 100.0,
                height: 300.0,
                layout: std::sync::Arc::new(layout),
            }];
            view.selection = None;
            view.selection_text.clear();

            // 点在第二行的中间字符上：整行选中，不是单个字。
            view.open_selection_menu(0, 15.0, 27.0, gpui::point(px(10.), px(26.)), cx);
            assert!(view.selection_menu.is_some(), "右键要唤出操作栏");
            assert_eq!(view.selection_text.trim(), "def", "选中要扩到整行");

            // 已经有选区时不再重选：右键是"对这段做什么"，不是"换一段"。
            view.selection_text = "abc".into();
            view.selection = None;
            view.open_selection_menu(0, 15.0, 27.0, gpui::point(px(10.), px(26.)), cx);
            assert_eq!(view.selection_text, "abc", "已有选区时不覆盖");

            view.close_selection_menu(cx);
            assert!(view.selection_menu.is_none(), "点空白要收起");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 点空白处要清掉选区。
///
/// 用户实测"点击空白处这个词还是被选中的"：`begin_selection` 命中不到时
/// 直接 return，旧选区一直亮着。现在命中不到就清。
#[test]
fn clicking_blank_page_area_clears_the_selection() {
    let (mut cx, handle, dir) = ui("blank-clears-selection");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.chrome = ViewChrome::Reader;
            view.current_material = Some(0);
            view.page_task = None;
            view.page_loading = false;
            view.reader_loading_range = None;
            view.reader_zoom = 1.0;
            view.reader_metrics = vec![(612.0, 792.0)];
            view.reader_metrics_material = Some(id.clone());
            view.reader_pages_material = Some(id);
            // 一行文字：y 10..20、x 10..58。
            let mut chars = Vec::new();
            for (col, ch) in "hello".chars().enumerate() {
                let x = 10.0 + col as f64 * 8.0;
                chars.push(ueberneon_pdf::TextChar {
                    ch,
                    left: x,
                    right: x + 8.0,
                    top: 290.0,
                    bottom: 280.0,
                    font_size: 10.0,
                });
            }
            view.reader_pages = vec![crate::reader::RenderedPage {
                index: 0,
                image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1"),
                scale: 1.0,
                width: 612.0,
                height: 300.0,
                layout: std::sync::Arc::new(ueberneon_pdf::layout::page_layout(
                    &chars, 612.0, 300.0,
                )),
            }];
            view.page_index = 1;

            // 先点在文字上：有选区。
            view.begin_selection(0, 20.0, 15.0, false, 1, cx);
            assert!(view.selection.is_some(), "先要有选区");
            assert_eq!(view.selection_text, "hello");

            // 再点文字下方很远的地方（y=250）：命中不到 → 清掉。
            view.begin_selection(0, 20.0, 250.0, false, 1, cx);
            assert!(view.selection.is_none(), "点空白要清选区");
            assert!(view.selection_text.is_empty(), "文字也要清");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 手势阶梯（视图层）：单击选一个单位、双击选一句、Shift+点从锚点扩展。
///
/// 这条锁的是"谁决定粒度"：粒度在 `reader::unit_span` / `reader::sentence_span`，
/// 视图只把 `click_count` 与 `modifiers.shift` 传下去。把这三条串起来，
/// 免得以后改手势时把某一路忘了。
#[test]
fn click_count_and_shift_choose_the_selection_grain() {
    let (mut cx, handle, dir) = ui("gesture-grain");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.chrome = ViewChrome::Reader;
            view.current_material = Some(0);
            view.page_task = None;
            view.page_loading = false;
            view.reader_loading_range = None;
            view.reader_zoom = 1.0;
            view.reader_metrics = vec![(612.0, 792.0)];
            view.reader_metrics_material = Some(id.clone());
            view.reader_pages_material = Some(id);

            // "First one. Second two." 一行，行高 10pt。
            let text = "First one. Second two.";
            let mut chars = Vec::new();
            let mut x = 10.0;
            for ch in text.chars() {
                let w = if ch == ' ' { 4.0 } else { 6.0 };
                chars.push(ueberneon_pdf::TextChar {
                    ch,
                    left: x,
                    right: x + w,
                    top: 290.0,
                    bottom: 280.0,
                    font_size: 10.0,
                });
                x += w;
            }
            view.reader_pages = vec![crate::reader::RenderedPage {
                index: 0,
                image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1"),
                scale: 1.0,
                width: 612.0,
                height: 300.0,
                layout: std::sync::Arc::new(ueberneon_pdf::layout::page_layout(
                    &chars, 612.0, 300.0,
                )),
            }];
            view.page_index = 1;

            // 单击：一个词。
            view.begin_selection(0, 12.0, 15.0, false, 1, cx);
            assert_eq!(view.selection_text, "First", "单击选一个词");

            // 双击：整句（句末点跟着，第二句不进来）。
            view.begin_selection(0, 12.0, 15.0, false, 2, cx);
            assert_eq!(view.selection_text, "First one.", "双击选一句");
            assert!(view.sel_anchor.is_some(), "双击后要留锚点给 Shift 扩展");

            // 双击之后拖鼠标不该改选区（浏览器同理）。
            view.extend_selection(0, 60.0, 15.0, cx);
            assert_eq!(view.selection_text, "First one.", "多击后不被拖动改掉");

            // 走一遍真实流程：单击 → 抬起 → Shift+点。
            // `finish_selection`（抬起）以前会把锚点一起清掉，Shift+点没有起点可用。
            view.begin_selection(0, 12.0, 15.0, false, 1, cx);
            view.finish_selection(cx);
            assert!(view.sel_anchor.is_some(), "抬手之后锚点要留着给 Shift");

            // Shift+点第二句：从锚点扩展到那里。
            view.begin_selection(0, 90.0, 15.0, true, 1, cx);
            assert_eq!(
                view.selection_text, "First one. Second",
                "Shift+点从锚点扩展，实得 {:?}",
                view.selection_text
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 出译文不许把正文往下顶。
///
/// 以前选区条是 `v_flex` 里的第一个子元素、和页面列表并列占高度：一按「翻译」，
/// 条子长出来一截，下面几千页的滚动内容整体下移，正在读的那一行跑掉。
/// 现在它是浮层（`absolute`），页面的布局位置必须一动不动。
///
/// 这条必须量真实布局而不是看状态：`translation` 字段在两个版本里都存在，
/// 状态断言在 bug 形状下照样全绿。所以把 chrome 切成 Reader 画真帧，
/// 用 `debug_bounds("reader-page-0")` 对比出译文前后的页面原点。
///
/// 反向验过（2026-12-03）：把 `selection_card(cx)` 放回 `v_flex` 里当普通子元素，
/// 这条立刻红——页面原点从 y=103 变成 y=184，正是用户报的"正文被顶下去"。
#[test]
fn translation_does_not_push_the_page_down() {
    let (mut cx, handle, dir) = ui("overlay-no-shift");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.chrome = ViewChrome::Reader;
            view.current_material = Some(0);
            view.page_task = None;
            view.page_loading = false;
            view.reader_loading_range = None;
            view.reader_zoom = 1.0;
            view.reader_metrics = vec![(612.0, 792.0)];
            view.reader_metrics_material = Some(id.clone());
            view.reader_pages_material = Some(id);
            view.reader_pages = vec![fake_page(0)];
            view.page_index = 1;
            view.selection_text = "一段被翻译的正文".into();
        })
        .unwrap();
    // 第一帧量视口，第二帧才有真实布局。
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    let before = page_origin(handle, &mut cx);

    handle
        .update(&mut cx, |view, _window, cx| {
            view.translation = Some(Translation {
                source: "一段被翻译的正文".into(),
                target: "English".into(),
                // 故意长到需要换行：条子长得越多，布局位移越明显。
                text: "A paragraph that is being translated. ".repeat(12),
            });
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);

    let after = page_origin(handle, &mut cx);
    assert_eq!(
        before, after,
        "译文卡片是浮层，页面原点不该移动（前 {before:?} / 后 {after:?}）"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 第一页在窗口里的原点（`reader-page-0` 的 debug bounds）。
fn page_origin(
    handle: gpui::WindowHandle<WorkspaceView>,
    cx: &mut gpui::TestAppContext,
) -> (f32, f32) {
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), cx);
    let bounds = visual
        .debug_bounds("reader-page-0")
        .expect("页面元素要带 debug_selector");
    (f32::from(bounds.origin.x), f32::from(bounds.origin.y))
}

/// 阅读窗口是单例：第二次打开只是加页签，不会开出第二个窗口。
#[test]
fn the_reader_window_is_a_singleton_with_material_tabs_only() {
    let (mut cx, handle, dir) = ui("reader-window");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let (first_id, first_window) = handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
            let handle = view.reader_window.expect("阅读窗口要开起来");
            (id, handle.window_id())
        })
        .unwrap();

    // 再打开一次：句柄不变，页签不重复。
    let second_window = handle
        .update(&mut cx, |view, _window, cx| {
            view.open_in_reader_window(&first_id, None, cx);
            view.reader_window.expect("窗口仍在").window_id()
        })
        .unwrap();
    assert_eq!(first_window, second_window, "阅读窗口必须是单例");

    // 阅读窗口里只有材料页签，没有概览与对话。
    let reader = handle
        .update(&mut cx, |view, _window, _cx| view.reader_window.unwrap())
        .unwrap();
    reader
        .update(&mut cx, |view, _window, cx| {
            assert_eq!(view.chrome, ViewChrome::Reader);
            assert_eq!(view.tabs.len(), 1, "同一份材料只开一个页签");
            assert!(matches!(
                view.tabs[0].kind,
                TabKind::Material {
                    material_id: Some(_)
                }
            ));
            assert!(view.current_material.is_some(), "页签要真的落到那份材料上");
            cx.notify();
        })
        .unwrap();
    paint(reader, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 导入完就写封面，不用等用户点开材料；库里那一行能直接画缩略图。
#[test]
fn importing_a_pdf_writes_a_cover_right_away() {
    let (mut cx, handle, dir) = ui("material-cover");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| view.reload_materials(cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, _window, _cx| {
            let id = view.materials[0].material.id.clone();
            let source = view.material.original_file(&id).unwrap().unwrap();
            let png = reader::load_cover(&view.workspace_root, &id, &source)
                .expect("导入后封面必须已经落盘");
            let (w, h) = png_size(&png).expect("封面是 PNG");
            assert!(w > 0 && h > 0);
            // 固定宽度渲染，高宽比来自原页面：封面不该被压成方形。
            assert!(
                (h as f32 / w as f32) > 1.0,
                "信纸/ A4 都是竖版，封面高宽比应大于 1：{w}x{h}"
            );
            assert!(
                view.covers.get(&id).cloned().flatten().is_some(),
                "库里那一行要能直接画缩略图"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 没有「页」的材料（网页快照）不该反复排队渲染封面，也不该让界面报错。
#[test]
fn materials_without_pages_get_no_cover_and_are_not_retried() {
    let (mut cx, handle, dir) = ui("material-cover-snapshot");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.material
                .import_web_snapshot(
                    "<html><body><p>only one paragraph</p></body></html>".as_bytes(),
                    "https://example.com/only",
                    Some("只有一段话"),
                )
                .unwrap();
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            assert!(
                view.cover_failed.contains(&id),
                "没有页就没有封面，且要记下来别每帧重试"
            );
            assert!(
                view.covers.get(&id).cloned().flatten().is_none(),
                "占位块，不假装有封面"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 分组树是严格先序：子分组紧跟父分组，折叠的节点不带子行。
#[test]
fn folder_rows_are_preorder_and_collapsing_hides_children() {
    let folders = vec![
        folder_row_fixture("a", None, "代数", 0),
        folder_row_fixture("a1", Some("a"), "线性", 0),
        folder_row_fixture("b", None, "几何", 1),
    ];
    let mut items = std::collections::HashMap::new();
    items.insert("m1".to_string(), Some("a1".to_string()));
    items.insert("m2".to_string(), Some("a".to_string()));
    items.insert("m3".to_string(), None);

    let open = folder_rows(&folders, &items, &std::collections::HashSet::new());
    let ids: Vec<&str> = open.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["a", "a1", "b"], "先序，子分组紧跟父");
    assert_eq!(open[0].direct, 1, "直接放在代数里的只有 m2");
    assert_eq!(open[0].total, 2, "总数要含子分组里的材料");
    assert_eq!(open[1].total, 1);
    assert!(open[0].has_children && !open[2].has_children);

    let collapsed: std::collections::HashSet<String> = ["a".to_string()].into_iter().collect();
    let closed = folder_rows(&folders, &items, &collapsed);
    assert_eq!(
        closed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        vec!["a", "b"],
        "折叠只改显示"
    );
    assert_eq!(closed[0].total, 2, "折叠不该改变总数");
}

/// 选中父分组时子分组里的材料算「在这个分组里」，兄弟分组的不算。
#[test]
fn filtering_by_folder_takes_the_whole_subtree_only() {
    let folders = vec![
        folder_row_fixture("a", None, "代数", 0),
        folder_row_fixture("a1", Some("a"), "线性", 0),
        folder_row_fixture("b", None, "几何", 0),
    ];
    let mut items = std::collections::HashMap::new();
    items.insert("in-child".to_string(), Some("a1".to_string()));
    items.insert("in-self".to_string(), Some("a".to_string()));
    items.insert("sibling".to_string(), Some("b".to_string()));
    items.insert("unfiled".to_string(), None);

    let subtree = MaterialFilter::Folder("a".to_string());
    assert!(material_passes_filter(
        &subtree, "in-child", &folders, &items
    ));
    assert!(material_passes_filter(
        &subtree, "in-self", &folders, &items
    ));
    assert!(!material_passes_filter(
        &subtree, "sibling", &folders, &items
    ));
    assert!(!material_passes_filter(
        &subtree, "unfiled", &folders, &items
    ));

    assert!(material_passes_filter(
        &MaterialFilter::Unfiled,
        "unfiled",
        &folders,
        &items
    ));
    assert!(!material_passes_filter(
        &MaterialFilter::Unfiled,
        "in-self",
        &folders,
        &items
    ));
    assert!(material_passes_filter(
        &MaterialFilter::All,
        "unfiled",
        &folders,
        &items
    ));
}

/// 拖进分组、再拖回未分组：位置跟着变，材料行本身不动。
#[test]
fn filing_a_material_moves_it_between_groups() {
    use ueberneon_storage::store::MaterialVersionInput;
    let (mut cx, handle, root) = ui("folder-file");
    handle
        .update(&mut cx, |view, _window, cx| {
            let store = view.material.store();
            store
                .create_material(
                    "mat-folder",
                    "线性代数",
                    "pdf",
                    MaterialVersionInput {
                        original_path: "materials/originals/mat-folder/original.pdf",
                        file_name: "x.pdf",
                        mime_type: Some("application/pdf"),
                        file_size: 1,
                        sha256: "abc",
                    },
                )
                .unwrap();
            view.reload_materials(cx);
            view.reload_material_folders(cx);
            let folder = view.material.create_folder(None, "代数").unwrap();

            view.file_material("mat-folder", Some(&folder.id), cx);
            assert_eq!(
                view.material_folder_items
                    .get("mat-folder")
                    .cloned()
                    .flatten(),
                Some(folder.id.clone()),
                "拖进分组后关系要立刻可见"
            );
            assert_eq!(
                view.material_folders
                    .iter()
                    .find(|f| f.id == folder.id)
                    .map(|f| f.name.clone()),
                Some("代数".to_string())
            );

            view.file_material("mat-folder", None, cx);
            assert_eq!(
                view.material_folder_items
                    .get("mat-folder")
                    .cloned()
                    .flatten(),
                None,
                "拖回未分组后关系要清掉"
            );
            assert!(
                view.materials.iter().any(|m| m.material.id == "mat-folder"),
                "移动分组不该让材料从库里消失"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// 删分组要两次：第一次只警告并说清后果，第二次才真的删，材料退回未分组。
#[test]
fn deleting_a_folder_needs_a_second_click_and_keeps_the_material() {
    use ueberneon_storage::store::MaterialVersionInput;
    let (mut cx, handle, root) = ui("folder-delete");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.material
                .store()
                .create_material(
                    "mat-del",
                    "线性代数",
                    "pdf",
                    MaterialVersionInput {
                        original_path: "materials/originals/mat-del/original.pdf",
                        file_name: "x.pdf",
                        mime_type: Some("application/pdf"),
                        file_size: 1,
                        sha256: "abc",
                    },
                )
                .unwrap();
            view.reload_materials(cx);
            view.reload_material_folders(cx);
            let folder = view.material.create_folder(None, "代数").unwrap();
            view.file_material("mat-del", Some(&folder.id), cx);
            view.material_filter = MaterialFilter::Folder(folder.id.clone());

            view.delete_folder_step(&folder.id, cx);
            assert!(
                view.material_folders.iter().any(|f| f.id == folder.id),
                "第一次点击只警告，不删"
            );
            assert!(view.status.contains("再点一次"), "状态栏要说清下一步");

            view.delete_folder_step(&folder.id, cx);
            assert!(view.material_folders.is_empty(), "第二次才真的删");
            assert_eq!(
                view.material_filter,
                MaterialFilter::All,
                "悬空过滤退回全部"
            );
            assert!(
                view.materials.iter().any(|m| m.material.id == "mat-del"),
                "材料留在库里"
            );
            assert_eq!(
                view.material_folder_items.get("mat-del").cloned().flatten(),
                None,
                "材料退回未分组"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// 标签标题有宽度上限：标题再长，标签也不越过 `TAB_TITLE_MAX_W`。
///
/// 量的是标题元素的真实宽度（`debug_selector`）——把上限去掉，这条必红。
/// 注意标签序：默认工作区是「概览 / 新对话」两张，长标题那张排在最后。
#[test]
fn long_tab_titles_stop_at_the_width_cap() {
    use crate::app::shell::tabs::TAB_TITLE_MAX_W;

    let (mut cx, handle, dir) = ui("tab-cap-long");
    let title = "线性代数与它的几何直观（第三版）第 3 章：向量空间与线性映射的进一步讨论";
    let ix = handle
        .update(&mut cx, |view, _window, cx| {
            view.tabs
                .push(DocTab::new(TabKind::Knowledge { concept_id: None }, title));
            cx.notify();
            view.tabs.len() - 1
        })
        .unwrap();
    paint(handle, &mut cx);

    let selector: &'static str = Box::leak(format!("workspace-tab-label-{ix}").into_boxed_str());
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let bounds = visual
        .debug_bounds(selector)
        .expect("标题元素要带 debug_selector");
    let width = f32::from(bounds.size.width);
    // 上限真的兜住了：既不许越界，也不许被压成看不出字的一条。
    assert!(
        (width - TAB_TITLE_MAX_W).abs() <= 1.0,
        "长标题宽 {width:.1}px，应该停在上限 {TAB_TITLE_MAX_W}px"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 短标题不被撑满到上限：「概览」该多少宽就多少宽。
#[test]
fn short_tab_titles_keep_their_own_width() {
    use crate::app::shell::tabs::TAB_TITLE_MAX_W;

    let (mut cx, handle, dir) = ui("tab-cap-short");
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let bounds = visual
        .debug_bounds("workspace-tab-label-0")
        .expect("标题元素要带 debug_selector");
    let width = f32::from(bounds.size.width);
    assert!(
        width < TAB_TITLE_MAX_W * 0.5,
        "「概览」不该被撑到 {width:.1}px（上限 {TAB_TITLE_MAX_W}px）"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 标签多到溢出时，`⋯` 菜单按钮仍要留在窗口里：它不该跟着标签一起被推出去。
#[test]
fn the_tab_menu_button_stays_inside_the_window() {
    let (mut cx, handle, dir) = ui("tab-menu-visible");
    handle
        .update(&mut cx, |view, _window, cx| {
            for i in 0..12 {
                view.tabs.push(DocTab::new(
                    TabKind::Knowledge {
                        concept_id: Some(format!("c-{i}")),
                    },
                    format!("一本很长的书名第 {i} 卷：副标题也很长很长很长"),
                ));
            }
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let viewport = visual.update(|window, _| window.viewport_size());
    let bounds = visual
        .debug_bounds("workspace-tabs-menu")
        .expect("菜单按钮要带 debug_selector");
    assert!(
        bounds.right() <= viewport.width && bounds.left() >= gpui::px(0.),
        "菜单按钮在窗口外：{bounds:?}，窗口宽 {}",
        viewport.width
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 标签菜单浮在**点击处**：真的去点 `⋯`，再看菜单落在哪。
///
/// 不能手工塞 `tab_menu_at`——那样「点击时忘了记位置」这种 bug 照样是绿的。
#[test]
fn the_tab_menu_opens_at_the_click_point() {
    let (mut cx, handle, dir) = ui("tab-menu-anchor");
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let button = visual
        .debug_bounds("workspace-tabs-menu")
        .expect("菜单按钮要带 debug_selector");
    let click = button.center();
    visual.simulate_click(click, gpui::Modifiers::default());
    visual.update(|window, cx| window.draw(cx).clear(cx));

    let menu = visual
        .debug_bounds("tab-menu")
        .expect("点了 ⋯ 之后菜单该出现");
    let top = f32::from(menu.top());
    assert!(
        (top - f32::from(click.y)).abs() <= 2.0,
        "菜单该浮在点击处 y={:.1}，实际 y={top:.1}",
        f32::from(click.y)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 进设置页回填：手改过 `llm.json`（或另一个窗口保存过）之后，离开再进来，
/// 输入框显示的就是文件里的值；key 框永远不回填明文。
///
/// 注入临时路径，避免读到开发机上真实存在的 `~/.ueberneon/llm.json`。
#[test]
fn entering_settings_refills_both_purposes() {
    let (mut cx, handle, root) = ui("model-form");
    let path = root.join("llm.json");
    let mut provider =
        model::Provider::new("OpenAI", "https://api.example.com/v1", "sk-file-abcdef");
    provider.id = "p-file".into();
    let mut draft = model::Draft {
        providers: vec![provider],
        selected_provider: Some("p-file".into()),
        ..Default::default()
    };
    let chat = draft.add_model("p-file", "gpt-4o-mini");
    chat.id = "m-chat".into();
    let extract = draft.add_model("p-file", "qwen-max");
    extract.id = "m-extract".into();
    let mut fast = model::TaskRoute::new_enabled();
    fast.primary = Some("m-chat".into());
    draft.set_task(model::TaskLevel::Fast, fast);
    let mut advanced = model::TaskRoute::new_enabled();
    advanced.primary = Some("m-extract".into());
    draft.set_task(model::TaskLevel::Advanced, advanced);
    model::save_draft(&path, &draft).unwrap();

    handle
        .update(&mut cx, |view, window, cx| {
            view.llm_path = Some(path.clone());
            view.refresh_model_form(window, cx);
        })
        .unwrap();

    handle
        .update(&mut cx, |view, _, cx| {
            let form = view.model_form(cx);
            assert_eq!(form.base_url, "https://api.example.com/v1");
            assert_eq!(form.model, "gpt-4o-mini", "默认编辑对话那一档");
            assert_eq!(form.api_key, "", "key 框不能回填明文");

            assert_eq!(view.llm_fast.config.as_ref().unwrap().model, "gpt-4o-mini");
            assert_eq!(view.llm_advanced.config.as_ref().unwrap().model, "qwen-max");
            assert!(
                view.llm_fast.describe().contains("文件"),
                "{}",
                view.llm_fast.describe()
            );
        })
        .unwrap();
}

/// 改动即保存：编辑器一提交，文件里就有；没有「保存」按钮。
#[test]
fn changes_are_persisted_immediately() {
    let (mut cx, handle, root) = ui("model-save");
    let path = root.join("llm.json");

    handle
        .update(&mut cx, |view, window, cx| {
            view.llm_path = Some(path.clone());
            view.refresh_model_form(window, cx);

            view.open_provider_editor(None, window, cx);
            view.llm_label_input
                .update(cx, |state, cx| state.set_value("OpenAI", window, cx));
            view.llm_base_url.update(cx, |state, cx| {
                state.set_value("https://api.example.com/v1", window, cx)
            });
            view.llm_api_key
                .update(cx, |state, cx| state.set_value("sk-new-123456", window, cx));
            view.commit_editor(window, cx);

            view.open_model_editor(None, window, cx);
            view.llm_model_api
                .update(cx, |state, cx| state.set_value("qwen-max", window, cx));
            view.commit_editor(window, cx);
            let model_id = view
                .llm_draft
                .models
                .iter()
                .find(|m| m.api_name == "qwen-max")
                .unwrap()
                .id
                .clone();
            view.pick_option(
                SelectTarget::Task(model::TaskLevel::Fast),
                model_id,
                window,
                cx,
            );
        })
        .unwrap();

    let saved = model::resolve_task(
        &model::read_settings(&path),
        model::TaskLevel::Fast,
        &model::EnvView::default(),
    )
    .config
    .expect("每次改动都该已经落盘");
    assert_eq!(saved.model, "qwen-max");
    assert_eq!(saved.api_key, "sk-new-123456");
}

/// bug 回归：编辑完取消，不得把输入写到另一个 provider 上。
#[test]
fn cancelling_an_editor_does_not_touch_another_provider() {
    let (mut cx, handle, root) = ui("editor-cancel");
    let path = root.join("llm.json");

    handle
        .update(&mut cx, |view, window, cx| {
            view.llm_path = Some(path.clone());
            view.refresh_model_form(window, cx);
            view.open_provider_editor(None, window, cx);
            view.llm_label_input
                .update(cx, |state, cx| state.set_value("A", window, cx));
            view.llm_base_url.update(cx, |state, cx| {
                state.set_value("https://a.example/v1", window, cx)
            });
            view.llm_api_key
                .update(cx, |state, cx| state.set_value("sk-a-1234567", window, cx));
            view.commit_editor(window, cx);

            // 打开新增、填一半、取消
            view.open_provider_editor(None, window, cx);
            view.llm_base_url.update(cx, |state, cx| {
                state.set_value("https://half-typed.example/v1", window, cx)
            });
            view.close_model_editor(cx);

            view.persist(window, cx);
        })
        .unwrap();

    let settings = match model::read_settings(&path) {
        model::SettingsRead::Loaded { settings, .. } => settings,
        other => panic!("expected Loaded, got {other:?}"),
    };
    assert_eq!(settings.providers.len(), 1, "取消不该新增 provider");
    assert_eq!(settings.providers[0].base_url, "https://a.example/v1");
}

/// 新增 / 删除 provider 与切换任务档后，草稿与磁盘要一致；删掉最后一个等于清除配置。
#[test]
fn provider_crud_and_task_switch_keep_the_draft_consistent() {
    let (mut cx, handle, root) = ui("provider-crud");
    let path = root.join("llm.json");

    handle
        .update(&mut cx, |view, window, cx| {
            view.llm_path = Some(path.clone());
            view.refresh_model_form(window, cx);
            assert!(view.llm_draft.providers.is_empty());

            view.open_provider_editor(None, window, cx);
            view.llm_base_url.update(cx, |state, cx| {
                state.set_value("https://api.example.com/v1", window, cx)
            });
            view.llm_api_key.update(cx, |state, cx| {
                state.set_value("sk-crud-123456", window, cx)
            });
            view.commit_editor(window, cx);
            assert_eq!(view.llm_draft.providers.len(), 1);

            for (api, level) in [
                ("gpt-4o-mini", model::TaskLevel::Fast),
                ("qwen-max", model::TaskLevel::Advanced),
            ] {
                view.open_model_editor(None, window, cx);
                view.llm_model_api
                    .update(cx, |state, cx| state.set_value(api, window, cx));
                view.commit_editor(window, cx);
                let model_id = view
                    .llm_draft
                    .models
                    .iter()
                    .find(|m| m.api_name == api)
                    .unwrap()
                    .id
                    .clone();
                view.pick_option(SelectTarget::Task(level), model_id, window, cx);
            }
        })
        .unwrap();

    let read = model::read_settings(&path);
    let fast = model::resolve_task(&read, model::TaskLevel::Fast, &model::EnvView::default());
    let advanced = model::resolve_task(
        &read,
        model::TaskLevel::Advanced,
        &model::EnvView::default(),
    );
    assert_eq!(fast.config.unwrap().model, "gpt-4o-mini");
    assert_eq!(advanced.config.unwrap().model, "qwen-max");

    // 删掉唯一的 provider = 清除全部配置（删文件），而不是留一个空壳。
    handle
        .update(&mut cx, |view, window, cx| {
            let id = view.llm_draft.providers[0].id.clone();
            view.delete_provider_by_id(id, window, cx);
        })
        .unwrap();
    assert_eq!(model::read_settings(&path), model::SettingsRead::Missing);
}

/// 覆盖层：打开 provider 编辑器 → 填写 → 确定 → 保存，文件里多一个 provider。
#[test]
fn provider_editor_round_trips() {
    let (mut cx, handle, root) = ui("provider-editor");
    let path = root.join("llm.json");

    handle
        .update(&mut cx, |view, window, cx| {
            view.llm_path = Some(path.clone());
            view.refresh_model_form(window, cx);
            view.open_provider_editor(None, window, cx);
            assert_eq!(view.llm_editor, Some(ModelEditor::Provider));

            view.llm_label_input
                .update(cx, |state, cx| state.set_value("OpenAI", window, cx));
            view.llm_base_url.update(cx, |state, cx| {
                state.set_value("https://api.openai.com/v1", window, cx)
            });
            view.llm_api_key.update(cx, |state, cx| {
                state.set_value("sk-editor-123456", window, cx)
            });
            view.commit_editor(window, cx);
            assert_eq!(view.llm_editor, None, "确定后覆盖层要关掉");
            assert_eq!(view.llm_draft.providers.len(), 1);

            // 给它一个模型并指到对话档，才能通过保存校验。
            view.open_model_editor(None, window, cx);
            view.llm_model_api
                .update(cx, |state, cx| state.set_value("gpt-4o-mini", window, cx));
            view.commit_editor(window, cx);
            assert_eq!(view.llm_draft.models.len(), 1);

            let model_id = view.llm_draft.models[0].id.clone();
            let mut task = view.llm_draft.task(model::TaskLevel::Fast);
            task.primary = Some(model_id);
            view.llm_draft.set_task(model::TaskLevel::Fast, task);
            view.persist(window, cx);
        })
        .unwrap();

    let read = model::read_settings(&path);
    let fast = model::resolve_task(&read, model::TaskLevel::Fast, &model::EnvView::default());
    let cfg = fast.config.expect("保存后对话档应当可用");
    assert_eq!(cfg.model, "gpt-4o-mini");
    assert_eq!(cfg.api_key, "sk-editor-123456");
}

/// 任务路由：关掉某一档后，该档的动作报「已停用」，另一档不受影响。
#[test]
fn task_switch_persists_and_survives_reload() {
    let (mut cx, handle, root) = ui("task-switch");
    let path = root.join("llm.json");

    handle
        .update(&mut cx, |view, window, cx| {
            view.llm_path = Some(path.clone());
            let mut provider = model::Provider::new("X", "https://x.example/v1", "sk-task-123456");
            provider.id = "p-x".into();
            view.llm_draft = model::Draft {
                providers: vec![provider],
                selected_provider: Some("p-x".into()),
                ..Default::default()
            };
            let model = view.llm_draft.add_model("p-x", "m-1");
            model.id = "m-1".into();
            for level in [model::TaskLevel::Fast, model::TaskLevel::Advanced] {
                let mut task = view.llm_draft.task(level);
                task.primary = Some("m-1".into());
                view.llm_draft.set_task(level, task);
            }
            view.set_task_enabled(model::TaskLevel::Advanced, false, window, cx);
        })
        .unwrap();

    let read = model::read_settings(&path);
    assert!(
        model::resolve_task(&read, model::TaskLevel::Fast, &model::EnvView::default())
            .config
            .is_some()
    );
    assert!(matches!(
        model::resolve_task(
            &read,
            model::TaskLevel::Advanced,
            &model::EnvView::default()
        )
        .problem,
        Some(model::ConfigProblem::TaskDisabled { .. })
    ));
}

/// 没配翻译模型时要如实报，而不是静默什么也不做。
#[test]
fn translation_without_a_translation_model_reports_it() {
    let (mut cx, handle, root) = ui("translate-missing");
    let path = root.join("llm.json");
    let mut draft = model::Draft::default();
    let provider = model::Provider::new("X", "https://x.example/v1", "sk-translate-123456");
    draft.providers.push(provider.clone());
    draft.selected_provider = Some(provider.id.clone());
    let model = draft.add_model(&provider.id, "m-1");
    // 只有 chat，没有 translation
    let model_id = model.id.clone();
    let mut task = model::TaskRoute::new_enabled();
    task.primary = Some(model_id.clone());
    draft.set_task(model::TaskLevel::Fast, task.clone());
    draft.set_task(model::TaskLevel::Advanced, task);
    model::save_draft(&path, &draft).unwrap();

    handle
        .update(&mut cx, |view, _, cx| {
            view.llm_path = Some(path.clone());
            view.selection_text = "Hello world".into();
            view.translate_selection(cx);
            assert!(!view.translating, "没配置就不该发请求");
            assert!(
                view.status.contains("翻译模型"),
                "状态栏要说清原因：{}",
                view.status
            );
        })
        .unwrap();
}

/// 快捷键必须真的能打开面板：绑定、动作分发、视图处理三段都通。
#[test]
fn cmd_k_opens_and_closes_the_command_palette() {
    let (mut cx, handle, dir) = ui("palette-key");
    handle
        .update(&mut cx, |view, window, cx| {
            cx.bind_keys([KeyBinding::new("cmd-k", ToggleCommandPalette, None)]);
            window.focus(&view.global_search.read(cx).focus_handle(cx), cx);
        })
        .unwrap();
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    visual.simulate_keystrokes("cmd-k");
    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(view.palette_open, "cmd-k must open the command palette");
        })
        .unwrap();

    visual.simulate_keystrokes("cmd-k");
    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(!view.palette_open, "cmd-k toggles the palette closed");
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 命令面板的命令必须落到真实动作；关闭面板是执行的前置条件。
#[test]
fn palette_commands_are_real_actions() {
    use crate::app::shell::command_palette::PaletteCmd;

    let (mut cx, handle, dir) = ui("palette");
    handle
        .update(&mut cx, |view, window, cx| {
            view.open_palette(window, cx);
            assert!(view.palette_open);
            assert_eq!(view.palette_selected, 0);

            view.run_palette(PaletteCmd::Page(WorkspacePage::Learner), window, cx);
            assert!(!view.palette_open, "running a command closes the palette");
            assert_eq!(view.page, WorkspacePage::Learner);

            view.run_palette(PaletteCmd::ToggleAgent, window, cx);
            assert!(!view.agent_visible);

            view.open_palette(window, cx);
            view.run_palette(PaletteCmd::Page(WorkspacePage::Materials), window, cx);
            assert_eq!(view.page, WorkspacePage::Materials);

            // 页码/缩放输入不应越界。
            view.set_reader_zoom(0.25, cx);
            assert!((view.reader_zoom - 1.75).abs() < 0.001);
            for _ in 0..8 {
                view.set_reader_zoom(0.25, cx);
            }
            assert!((view.reader_zoom - 2.5).abs() < 0.001);
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 栏宽按当前可见的栏位顺序取，不能把 Agent 宽度记成主工作区宽度。
#[test]
fn panel_widths_follow_visible_columns() {
    let (mut cx, handle, dir) = ui("widths");

    handle
        .update(&mut cx, |view, _window, cx| {
            view.capture_widths(&[px(250.), px(800.), px(360.)]);
            assert_eq!(view.nav_width, 250.0);
            assert_eq!(view.agent_width, 360.0);

            view.agent_visible = false;
            view.capture_widths(&[px(270.), px(900.)]);
            assert_eq!(view.nav_width, 270.0);
            assert_eq!(view.agent_width, 360.0, "hidden column keeps its width");

            view.nav_visible = false;
            view.agent_visible = true;
            view.capture_widths(&[px(900.), px(390.)]);
            assert_eq!(view.agent_width, 390.0);
            assert_eq!(view.nav_width, 270.0);

            view.persist_ui(cx);
        })
        .unwrap();

    let prefs = prefs::load(dir.to_str().unwrap());
    assert_eq!(prefs.nav_width, 270.0);
    assert_eq!(prefs.agent_width, 390.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 跳到第 7 页就显示第 7 页——「现在第几页」是**视口顶上的那页**。
///
/// 以前取可视范围的中点：跳页后只要上一页还露着一点（偏移差一个像素就会），
/// 中点就落到上一页，于是「跳到第 7 页显示 6」。
#[test]
fn jumping_to_a_page_shows_that_page() {
    let (mut cx, handle, dir) = ui("jump-page-top");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.chrome = ViewChrome::Reader;
            view.current_material = Some(0);
            view.reader_zoom = 1.5;
            view.reader_metrics = vec![(612.0, 792.0); 4];
            view.reader_metrics_material = Some(id.clone());
            view.reader_pages_material = Some(id);
            view.reader_pages = (0..4).map(fake_page).collect();
            // 目标 0 起 2 = 第 3 页（样张 4 页，够跳）。
            view.jump_to_page(2, cx);
        })
        .unwrap();
    for _ in 0..6 {
        paint(handle, &mut cx);
        cx.run_until_parked();
    }
    handle
        .update(&mut cx, |view, _window, _cx| {
            assert_eq!(
                view.page_index, 2,
                "跳到第 3 页就该显示第 3 页（0 起 2），不能退回上一页"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 库页显示的「读到第几页」必须来自库，而不是某个窗口的内存副本。
///
/// `reading_positions` 现在只是「reload 时从库刷新的只读快照」：库里改了，界面必须跟着变。
/// 以前它是「谁写谁更新」的副本，别的窗口永远看不到。
#[test]
fn the_library_refreshes_progress_from_the_database() {
    let (mut cx, handle, dir) = ui("progress-snapshot");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            // 库里写成第 3 页，内存快照故意留成 0（模拟另一个窗口写的库）。
            view.material.set_progress(&id, 2, 1.5, 0.0).unwrap();
            view.reading_positions.insert(id.clone(), 0);
            view.reload_materials(cx);
            assert_eq!(
                view.reading_positions.get(&id).copied(),
                Some(2),
                "reload 必须从库刷新快照，否则库页会显示旧页"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开材料时以**库**为准，不信内存里那份 `reading_positions`。
///
/// 每个窗口各持一份内存副本：阅读窗口写进库的进度，主窗口那份看不到。
/// 所以「关掉阅读器再打开」会退回启动时的旧页（用户报的「新打开就是第一页」）。
#[test]
fn opening_a_material_uses_the_saved_progress_not_the_memory_copy() {
    let (mut cx, handle, dir) = ui("saved-page");
    let pdf = PathBuf::from(OUTLINE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            // 库里有第 3 页；内存副本里是 0（模拟「另一个窗口写的库」）。
            view.material.set_progress(&id, 2, 1.5, 0.0).unwrap();
            view.reading_positions.insert(id.clone(), 0);
            view.current_material = Some(0);

            assert_eq!(view.saved_page(&id), 2, "起始页要以库为准（内存副本是 0）");
            view.open_in_reader_window(&id, None, cx);
            let reader = view.reader_window.expect("阅读窗口要开起来");
            // `page_index` 要等加载+渲染才更新，这里断言**跳转请求**是否指向库里的页。
            reader
                .update(cx, |reader, _window, _cx| {
                    assert_eq!(
                        reader.requested_page,
                        Some(2),
                        "打开时应当请求跳到库里的第 3 页，而不是内存副本的 0"
                    );
                })
                .unwrap();
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 长目录默认只展开当前页所在的那一支；短目录保持全展开。
///
/// 折叠是为了好找，不是为了把「你在这儿」藏起来——所以当前那一支必须留着展开。
#[test]
fn long_outlines_only_expand_the_current_branch_by_default() {
    let mut outline = Vec::new();
    for chapter in 0..3u32 {
        let base = chapter * 20 + 1;
        outline.push(OutlineEntry {
            title: format!("第 {} 章", chapter + 1),
            page: Some(base),
            level: 0,
        });
        for section in 1..=4 {
            outline.push(OutlineEntry {
                title: format!("{}.{}", chapter + 1, section),
                page: Some(base + section * 4),
                level: 1,
            });
        }
    }
    let collapsed = default_collapsed(&outline, Some(25));
    assert!(collapsed.contains("第 1 章"));
    assert!(!collapsed.contains("第 2 章"), "当前那一支必须留着展开");
    assert!(collapsed.contains("第 3 章"));

    let short = &outline[..6];
    assert!(default_collapsed(short, Some(5)).is_empty());
}

/// 失败不能只写状态栏：记录要留在活动页签里，并且能清掉。
#[test]
fn failures_are_recorded_newest_first_and_clearable() {
    let (mut cx, handle, dir) = ui("failures");

    handle
        .update(&mut cx, |view, _window, _cx| {
            view.record_failure("知识扫描", "网络超时");
            assert_eq!(view.failures.len(), 1);
            assert_eq!(view.failures[0].scope, "知识扫描");
            assert!(view.status.contains("知识扫描失败"));

            view.record_failure("材料导入", "磁盘已满");
            assert_eq!(view.failures.len(), 2);
            assert_eq!(view.failures[0].scope, "材料导入", "newest first");
            assert_eq!(view.failures[1].scope, "知识扫描");

            // 只保留最近 20 条，长时间运行不会无限增长。
            for i in 0..30 {
                view.record_failure("Agent 对话", format!("第 {i} 次失败"));
            }
            assert_eq!(view.failures.len(), 20);

            view.clear_failures();
            assert!(view.failures.is_empty());
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 在测试工作区里种一个带阶段与任务的计划，返回 (计划 id, 任务 id)。
fn seed_plan(view: &WorkspaceView) -> (String, Vec<String>) {
    use ueberneon_domain::{PlanStatus, TaskType};

    let store = view.material.store();
    let goal = ueberneon_storage::learning::goal_from_parts(
        "线性代数",
        None,
        vec![(
            "能解释线性映射".into(),
            Some(ueberneon_domain::Ability::Explain),
        )],
        Default::default(),
    );
    let plan = store
        .create_plan(
            "线性代数系统学习",
            Some("从基础到特征值"),
            &goal,
            PlanStatus::Active,
        )
        .unwrap();
    let stage = store
        .add_stage(&plan.id, "基础", "掌握向量空间", None)
        .unwrap();
    let read = store
        .add_task(
            &plan.id,
            Some(&stage.id),
            "读第 1 章",
            TaskType::Read,
            None,
            Some(30),
        )
        .unwrap();
    let exercise = store
        .add_task(
            &plan.id,
            Some(&stage.id),
            "做练习",
            TaskType::Exercise,
            None,
            Some(45),
        )
        .unwrap();
    (plan.id, vec![read.id, exercise.id])
}

/// 打开就在对话里（2026-11-24 用户拍板）。
#[test]
fn the_app_lands_on_a_chat_tab() {
    let (mut cx, handle, dir) = ui("landing-chat");
    handle
        .update(&mut cx, |view, _window, _cx| {
            assert_eq!(view.page, WorkspacePage::Chat, "默认落在对话");
            assert_eq!(view.center, CenterPane::Chat);
            assert!(view.active_chat.is_some(), "要有一个激活的会话");
            assert!(
                view.tabs
                    .iter()
                    .any(|t| matches!(t.kind, TabKind::Chat { .. })),
                "标签栏里要有一个对话页签"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一个页签一个对话：新建出来的对话不继承上一个的消息，切回去还在。
#[test]
fn each_chat_tab_keeps_its_own_messages() {
    let (mut cx, handle, dir) = ui("chat-tabs");
    handle
        .update(&mut cx, |view, window, cx| {
            let first = view.active_chat.clone().expect("启动就有一个对话");
            // 会话要有内容才谈得上"各留各的"：落库 + 写一条，再重读。
            assert!(view.persist_chat(&first, "第一个对话", cx));
            view.material
                .store()
                .append_message(&first, "user", "第一个对话", None)
                .unwrap();
            view.reload_chat(&first);

            view.new_chat_tab(window, cx);
            let second = view.active_chat.clone().expect("新对话已激活");
            assert_ne!(first, second, "第一个已经有内容了，新建要另开一段");
            assert!(
                view.chat().expect("新对话状态").messages.is_empty(),
                "新对话不能继承上一个对话的消息"
            );
            assert_eq!(view.page, WorkspacePage::Chat);
            assert!(matches!(
                view.tabs[view.active_tab].kind,
                TabKind::Chat { .. }
            ));

            // 切回第一个：它的消息还在，且激活会话跟着页签走。
            let pos = view
                .tabs
                .iter()
                .position(
                    |t| matches!(&t.kind, TabKind::Chat { session_id } if session_id == &first),
                )
                .expect("第一个对话页签还在");
            view.activate_tab(pos, window, cx);
            assert_eq!(view.active_chat.as_deref(), Some(first.as_str()));
            assert_eq!(
                view.chat().expect("第一个对话状态").messages.len(),
                1,
                "切回来消息还在"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 对话里的「从这里分叉」锚在提问那条消息上：从第二轮分叉，前两轮都带走。
#[test]
fn forking_at_the_second_round_brings_both_rounds() {
    let (mut cx, handle, dir) = ui("chat-fork-round");
    handle
        .update(&mut cx, |view, window, cx| {
            let source = view.active_chat.clone().expect("启动就有一个对话");
            assert!(
                view.persist_chat(&source, "第一问", cx),
                "写消息前会话要落库"
            );
            let store = view.material.store_arc();
            for (q, a) in [
                ("第一问", "第一答"),
                ("第二问", "第二答"),
                ("第三问", "第三答"),
            ] {
                store.append_message(&source, "user", q, None).unwrap();
                store.append_message(&source, "assistant", a, None).unwrap();
            }
            view.reload_chat(&source);
            let second_round = view.chat().unwrap().messages[2].id.clone();
            assert_eq!(view.chat().unwrap().messages[2].content, "第二问");

            view.fork_chat_at(&source, Some(&second_round), window, cx);
            let fork = view.active_chat.clone().expect("分叉完切到新对话");
            let copied = view.chat().unwrap().messages.clone();
            assert_eq!(copied.len(), 4, "两轮四行，第三轮不进分支");
            assert_eq!(copied.last().unwrap().content, "第二答");
            assert_ne!(fork, source, "分支是另一个会话");
            assert_eq!(view.session_messages(&source).len(), 6, "原对话不动");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 删整个会话：页签关掉、列表里没有它、激活对话落到还开着的那个；
/// 删到最后一个就落空态（`active_chat` 清空），**不自动新建**。
#[test]
fn deleting_a_conversation_closes_its_tab_and_falls_back() {
    let (mut cx, handle, dir) = ui("chat-delete-session");
    handle
        .update(&mut cx, |view, window, cx| {
            let first = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.persist_chat(&first, "问", cx), "写消息前会话要落库");
            let store = view.material.store_arc();
            store.append_message(&first, "user", "问", None).unwrap();
            store
                .append_message(&first, "assistant", "答", None)
                .unwrap();
            view.new_chat_tab(window, cx);
            let second = view.active_chat.clone().expect("第二个对话");
            assert_ne!(first, second);

            view.delete_chat_session(&first, window, cx);
            assert!(
                view.tabs.iter().all(
                    |t| !matches!(&t.kind, TabKind::Chat { session_id } if session_id == &first)
                ),
                "删掉的会话不该还留着页签"
            );
            assert!(
                view.chat_sessions.iter().all(|s| s.id != first),
                "会话列表里也不该有它"
            );
            assert!(store.messages(&first).unwrap().is_empty(), "消息一起走");
            assert_eq!(
                view.active_chat.as_deref(),
                Some(second.as_str()),
                "落到还开着的那个对话"
            );
            assert!(view.status.contains("已删除对话"), "{}", view.status);

            view.delete_chat_session(&second, window, cx);
            assert!(view.active_chat.is_none(), "一个对话都不剩就落空态");
            assert!(
                view.tabs
                    .iter()
                    .all(|t| !matches!(t.kind, TabKind::Chat { .. })),
                "对话页签都关了，也不自动新建"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 对话菜单：点「⋯」开、再点收起；删除要两次点击，第一次只上膛。
#[test]
fn the_chat_menu_arms_delete_before_deleting() {
    let (mut cx, handle, dir) = ui("chat-menu");
    handle
        .update(&mut cx, |view, window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.persist_chat(&session, "问", cx), "写消息前会话要落库");
            let store = view.material.store_arc();
            store.append_message(&session, "user", "问", None).unwrap();
            store
                .append_message(&session, "assistant", "答", None)
                .unwrap();
            view.reload_chat_sessions();

            view.open_chat_menu(&session, window, cx);
            assert_eq!(
                view.chat_menu.as_deref(),
                Some(session.as_str()),
                "菜单记着开在哪一条会话上"
            );
            view.open_chat_menu(&session, window, cx);
            assert!(view.chat_menu.is_none(), "同一行再点一次就收起");

            // 第一次点「删除对话」只是上膛：库与列表都不动。
            view.open_chat_menu(&session, window, cx);
            view.chat_delete_armed = Some(session.clone());
            assert_eq!(store.messages(&session).unwrap().len(), 2, "上膛不删东西");
            assert!(view.chat_sessions.iter().any(|s| s.id == session));

            // 第二次才真删，删完菜单与上膛一起解除。
            view.delete_chat_session(&session, window, cx);
            assert!(view.chat_delete_armed.is_none(), "删完解除上膛");
            assert!(view.chat_menu.is_none(), "删完关菜单");
            assert!(store.messages(&session).unwrap().is_empty());
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// fork：新会话 + 新页签，内容只到锚定的那一轮，原对话一字不动。
#[test]
fn forking_a_chat_opens_a_new_tab_with_the_copy() {
    let (mut cx, handle, dir) = ui("chat-fork");
    handle
        .update(&mut cx, |view, window, cx| {
            let source = view.active_chat.clone().expect("启动就有一个对话");
            assert!(
                view.persist_chat(&source, "第一问", cx),
                "写消息前会话要落库"
            );
            let store = view.material.store_arc();
            store
                .append_message(&source, "user", "第一问", None)
                .unwrap();
            store
                .append_message(&source, "assistant", "第一答", None)
                .unwrap();
            store
                .append_message(&source, "user", "第二问", None)
                .unwrap();
            store
                .append_message(&source, "assistant", "第二答", None)
                .unwrap();
            view.reload_chat(&source);
            let anchor = view.chat().unwrap().messages[0].id.clone();
            assert!(!anchor.is_empty(), "对话行要带库里的 id");

            view.fork_chat_at(&source, Some(&anchor), window, cx);
            let fork = view.active_chat.clone().expect("分叉完切到新对话");
            assert_ne!(fork, source, "分支是另一个会话");
            assert_eq!(view.chat().unwrap().messages.len(), 2, "只到第一轮");
            assert!(
                view.tabs.iter().any(
                    |t| matches!(&t.kind, TabKind::Chat { session_id } if session_id == &fork)
                ),
                "新对话要有自己的页签"
            );
            assert_eq!(
                view.session_messages(&source).len(),
                4,
                "原对话一字不动，分叉不是剪切"
            );
            assert!(view.status.contains("分叉"), "{}", view.status);
            assert!(
                view.chat_sessions.iter().any(|s| s.id == fork),
                "分支也要出现在会话列表里"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 新建对话只是草稿：库里不多一行、列表里也不多一条。
#[test]
fn a_new_chat_stays_a_draft_until_the_first_question() {
    let (mut cx, handle, dir) = ui("chat-draft");
    handle
        .update(&mut cx, |view, window, cx| {
            let first = view.active_chat.clone().expect("启动就有一个对话");
            assert!(!view.chat().unwrap().persisted, "启动那个对话是草稿");
            assert!(
                view.material
                    .store()
                    .list_agent_sessions(10)
                    .unwrap()
                    .is_empty(),
                "草稿不落库"
            );

            // 再点一次「新建对话」：还是那个空草稿，不新开、不落库。
            view.new_chat_tab(window, cx);
            view.new_chat_tab(window, cx);
            assert_eq!(view.active_chat.as_deref(), Some(first.as_str()));
            assert!(
                view.material
                    .store()
                    .list_agent_sessions(10)
                    .unwrap()
                    .is_empty(),
                "点几次都不该在库里留行"
            );
            assert!(
                view.tabs
                    .iter()
                    .filter(|t| matches!(t.kind, TabKind::Chat { .. }))
                    .count()
                    == 1,
                "只有一个对话页签"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 落库那一刻列表就有它——不等回答。
#[test]
fn persisting_a_draft_shows_it_in_the_list_at_once() {
    let (mut cx, handle, dir) = ui("chat-draft-persist");
    handle
        .update(&mut cx, |view, window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.chat_sessions.is_empty(), "草稿不在列表里");

            assert!(view.persist_chat(&session, "向量空间", cx));
            assert!(
                view.chat_sessions.iter().any(|s| s.id == session),
                "落库后列表立刻有它，不用等回答"
            );
            assert_eq!(
                view.chat_sessions
                    .iter()
                    .find(|s| s.id == session)
                    .map(|s| s.title.as_str()),
                Some("向量空间"),
                "标题就是这句提问"
            );
            assert!(view.chat().unwrap().persisted);
            // 幂等：再落一次不多行、不改标题。
            assert!(view.persist_chat(&session, "别的标题", cx));
            assert_eq!(view.chat_sessions.len(), 1);
            assert_eq!(view.chat_sessions[0].title, "向量空间");
            let _ = window;
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 库里已有的空对话：点「新建对话」要跳回它，而不是再开一个。
#[test]
fn new_chat_jumps_to_the_existing_empty_conversation() {
    let (mut cx, handle, dir) = ui("chat-reuse-empty");
    handle
        .update(&mut cx, |view, window, cx| {
            // 当前这个对话先有内容，否则它自己被当成那个"空对话"。
            let current = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.persist_chat(&current, "有内容的", cx));
            view.material
                .store()
                .append_message(&current, "user", "问", None)
                .unwrap();
            view.reload_chat(&current);

            // 库里留一个空会话：上次开了没问就走开的那种。
            let blank = ueberneon_storage::Store::next_id("session");
            view.material
                .store()
                .create_session(&blank, "上次那个空的")
                .unwrap();
            view.reload_chat_sessions();

            let tabs_before = view.tabs.len();
            view.new_chat_tab(window, cx);
            assert_eq!(
                view.active_chat.as_deref(),
                Some(blank.as_str()),
                "跳回库里那个空对话"
            );
            assert_eq!(view.tabs.len(), tabs_before + 1, "只开它的页签");
            assert!(
                view.chat().unwrap().messages.is_empty(),
                "空对话里当然没有消息"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 发出去之后输入框要空：`clear_question` 是那条路径上唯一的清空点。
#[test]
fn clearing_the_box_empties_the_input() {
    let (mut cx, handle, dir) = ui("chat-clear");
    handle
        .update(&mut cx, |view, window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            view.chat_mut().unwrap().input.update(cx, |state, cx| {
                state.set_value("向量空间的定义是什么", window, cx)
            });
            assert_eq!(
                view.chat().unwrap().input.read(cx).value().as_str(),
                "向量空间的定义是什么"
            );

            view.clear_question(window, cx);
            assert!(
                view.chat().unwrap().input.read(cx).value().is_empty(),
                "发出去的内容不该还留在框里"
            );
            assert_eq!(view.active_chat.as_deref(), Some(session.as_str()));
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 会话列表：开过的对话列得出，点一下就回到那一段（已有页签就切过去）。
#[test]
fn the_session_list_opens_an_existing_conversation() {
    let (mut cx, handle, dir) = ui("chat-session-list");
    handle
        .update(&mut cx, |view, window, cx| {
            let first = view.active_chat.clone().expect("启动就有一个对话");
            // 两个会话都得落库、且第一个要有内容，才谈得上"列表里有两个"
            // ——两个空会话按 D3 会被合成一个。
            assert!(view.persist_chat(&first, "第一个", cx));
            view.material
                .store()
                .append_message(&first, "user", "第一问", None)
                .unwrap();
            view.reload_chat(&first);
            view.new_chat_tab(window, cx);
            let second = view.active_chat.clone().expect("第二个对话");
            assert_ne!(first, second);
            assert!(view.persist_chat(&second, "第二个", cx));
            view.reload_chat_sessions();
            assert!(
                view.chat_sessions.iter().any(|s| s.id == first)
                    && view.chat_sessions.iter().any(|s| s.id == second),
                "两个会话都要在列表里"
            );

            // 点第一条 → 切回它，不新开页签。
            let tabs_before = view.tabs.len();
            view.open_chat_session(&first, window, cx);
            assert_eq!(view.active_chat.as_deref(), Some(first.as_str()));
            assert_eq!(view.tabs.len(), tabs_before, "已有页签就切过去");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 测试用的公式渲染器：不装 MathJax，也能验"落地才换图"这条。
struct BlankMath;

impl ueberneon_math::MathRenderer for BlankMath {
    fn label(&self) -> String {
        "test".to_string()
    }
    fn available(&self) -> bool {
        true
    }
    fn render(
        &mut self,
        tex: &str,
        display: bool,
        _size_px: f32,
        _color: &str,
    ) -> Option<ueberneon_math::Formula> {
        Some(ueberneon_math::Formula {
            svg: format!("<svg data-display=\"{display}\">{tex}</svg>"),
            width_px: 10.0,
            height_px: 10.0,
        })
    }
}

/// 公式只在回答落地后换图：流式期间保留 LaTeX 原文（同步子进程不能按帧调用）。
#[test]
fn markdown_keeps_math_source_until_the_answer_lands() {
    let (mut cx, handle, dir) = ui("chat-math");
    handle
        .update(&mut cx, |view, _window, _cx| {
            // 流式：不跑公式，原样交出去（markdown 语法照常留给 TextView）。
            let (streaming, images) =
                view.chat_markdown("live", "答案是 $x^2$ 与 **粗体**", false, "#ffffff");
            assert_eq!(streaming, "答案是 $x^2$ 与 **粗体**", "流式不替换公式");
            assert!(images.is_empty());

            // 落地：公式换成 math:// 图引用。
            view.math = std::sync::Arc::new(std::sync::Mutex::new(
                Box::new(BlankMath) as Box<dyn ueberneon_math::MathRenderer>
            ));
            let (done, images) = view.chat_markdown("turn-a", "答案是 $x^2$", true, "#ffffff");
            assert!(
                done.contains("![](math://"),
                "落地后公式要变成图引用：{done}"
            );
            assert!(!done.contains("$x^2$"), "公式源码不该留在正文里：{done}");
            assert_eq!(images.len(), 1, "图要进 image_source 的字典");

            // 没有 `$` 的文本连切分都不做。
            let (plain, images) = view.chat_markdown("turn-b", "就是一句话", true, "#ffffff");
            assert_eq!(plain, "就是一句话");
            assert!(images.is_empty());
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一轮一个过程块：思考与工具调用按顺序进 steps，默认收起、点开能画。
#[test]
fn chat_history_groups_a_round_into_one_process() {
    let (mut cx, handle, dir) = ui("chat-process");
    let mut answer_id = String::new();
    handle
        .update(&mut cx, |view, _window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.persist_chat(&session, "问", cx));
            let store = view.material.store_arc();
            store.append_message(&session, "request", "{}", None).unwrap();
            store.append_message(&session, "user", "问", None).unwrap();
            // 工具回合：先思考，再调用工具。
            store
                .append_traced_message(
                    &session,
                    "assistant",
                    "",
                    None,
                    Some("先搜一下"),
                    Some(
                        r#"[{"id":"c1","name":"WebSearch","arguments":"{\"query\":\"向量空间\"}","diff":"","added":0,"removed":0}]"#,
                    ),
                    None,
                    None,
                )
                .unwrap();
            store
                .append_traced_message(
                    &session, "tool", "3 条结果", None, None, None, Some("c1"),
                    Some("WebSearch"),
                )
                .unwrap();
            // 最终回答（带着它自己的思考）。
            store
                .append_traced_message(
                    &session,
                    "assistant",
                    "答案",
                    None,
                    Some("再想一下"),
                    None,
                    None,
                    None,
                )
                .unwrap();
            view.reload_chat(&session);

            let messages = view.chat().unwrap().messages.clone();
            assert_eq!(messages.len(), 2, "一条提问 + 一条回答，工具回合不单独成条");
            assert_eq!(messages[1].role, "assistant");
            assert_eq!(
                messages[1].process,
                vec![
                    ProcessStep::Thinking("先搜一下".into()),
                    ProcessStep::Tool {
                        name: "WebSearch".into(),
                        summary: "向量空间".into(),
                        status: None,
                    },
                    ProcessStep::Thinking("再想一下".into()),
                ],
                "过程顺序 = 库里的顺序"
            );
            assert_eq!(process_counts(&messages[1].process), (2, 1));
            assert!(
                view.chat_process_open.is_empty(),
                "默认收起：展开状态只在内存里，且从空开始"
            );
            answer_id = messages[1].id.clone();
        })
        .unwrap();
    // 收起状态要能画。
    paint(handle, &mut cx);
    handle
        .update(&mut cx, |view, _window, cx| {
            view.toggle_process(&answer_id, cx);
            assert!(view.chat_process_open.contains(&answer_id));
        })
        .unwrap();
    // 展开状态也要能画。
    paint(handle, &mut cx);
    handle
        .update(&mut cx, |view, _window, cx| {
            view.toggle_process(&answer_id, cx);
            assert!(!view.chat_process_open.contains(&answer_id), "再点一次收起");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一次工具调用的流式片段，测试用。
fn live_tool(name: &str, status: ToolCallStatus) -> StreamSegment {
    StreamSegment::ToolCall(ueberneon_agent_loop::model::ToolCallRecord {
        id: format!("c-{name}"),
        tool_name: name.to_string(),
        args: serde_json::json!({}),
        result: None,
        status,
        approval_reason: None,
        resolved_book: None,
    })
}

/// 思考/输入/工具这些"记录"要把 markdown 与公式关在围栏里。
#[test]
fn fenced_markdown_neutralises_thinking_syntax() {
    let text = "先写 $$ 再说\n- 列表符号\n*强调*";
    let fenced = fenced_markdown(text);
    assert!(fenced.starts_with("```\n"), "要围起来：{fenced}");
    assert!(fenced.ends_with("\n```"), "要闭合：{fenced}");
    assert!(fenced.contains("$$"), "内容原样保留");
    // 正文里有三个反引号时，围栏要更长，否则会被提前闭合。
    let risky = "看这段\n```rust\nfn main() {}\n```";
    let fenced = fenced_markdown(risky);
    assert!(
        fenced.starts_with("````\n"),
        "围栏要比正文里最长的反引号串更长：{fenced}"
    );
}

/// 上下文按 message 排：一条 assistant 的思考/工具/正文拆成子条目。
#[test]
fn context_entries_list_one_block_per_message() {
    let record = |role: &str, content: &str, reasoning: Option<&str>, calls: Option<&str>| {
        ueberneon_storage::store::ChatMessageRecord {
            id: format!("msg-{role}-{}", content.len()),
            role: role.to_string(),
            content: content.to_string(),
            citations_json: "[]".to_string(),
            reasoning: reasoning.map(str::to_string),
            tool_calls_json: calls.map(str::to_string),
            tool_call_id: None,
            tool_name: None,
            created_at: chrono::Utc::now(),
        }
    };
    let messages = vec![
        record("request", "{}", None, None),
        record("user", "向量空间是什么", None, None),
        record(
            "assistant",
            "",
            Some("先搜一下"),
            Some(
                r#"[{"id":"c1","name":"WebSearch","arguments":"{}","diff":"","added":0,"removed":0}]"#,
            ),
        ),
        record("tool", "3 条结果", None, None),
        record("assistant", "向量空间是…", None, None),
    ];
    let entries = context_entries(&messages);
    let labels: Vec<&str> = entries.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "你",
            "思考 · 4 字",
            "工具调用 · WebSearch",
            "工具返回 · 工具",
            "Agent"
        ],
        "一条 assistant 的思考/工具/正文各自成条；request 不进列表"
    );
    assert_eq!(entries[0].preview, "向量空间是什么");
    assert!(entries[1].body.starts_with("```"), "思考要围栏");
    assert!(entries[2].body.starts_with("```"), "工具参数要围栏");
    assert_eq!(entries[4].body, "向量空间是…", "正文不围栏");
    assert!(entries[4].with_math, "只有正文跑公式");
    // 子条目的 key 带后缀，和别的消息、彼此的展开状态都不串。
    assert!(entries[1].key.ends_with("-think"), "{}", entries[1].key);
    assert!(entries[2].key.ends_with("-tool-0"), "{}", entries[2].key);
    let unique: std::collections::HashSet<&str> = entries.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(unique.len(), entries.len(), "每条一个唯一 key");
}

/// 预览只露一行、最多 60 字。
#[test]
fn context_entries_preview_is_one_short_line() {
    let long = format!("第一行\n{}", "很长的正文".repeat(40));
    let messages = vec![ueberneon_storage::store::ChatMessageRecord {
        id: "msg-1".into(),
        role: "user".into(),
        content: long,
        citations_json: "[]".into(),
        reasoning: None,
        tool_calls_json: None,
        tool_call_id: None,
        tool_name: None,
        created_at: chrono::Utc::now(),
    }];
    let entries = context_entries(&messages);
    assert_eq!(entries[0].preview, "第一行");
    let one_line = entries[0].preview.clone();
    assert!(!one_line.contains('\n'), "预览不能带换行");

    let wide = "宽".repeat(200);
    assert!(preview_line(&wide).chars().count() <= 60);
}

/// 记录类内容围栏且不跑公式；回答正文才跑公式。
#[test]
fn context_entries_fence_records_and_keep_answers_rich() {
    let messages = vec![
        ueberneon_storage::store::ChatMessageRecord {
            id: "msg-a".into(),
            role: "assistant".into(),
            content: String::new(),
            citations_json: "[]".into(),
            reasoning: Some("先写 $$ 再说".into()),
            tool_calls_json: None,
            tool_call_id: None,
            tool_name: None,
            created_at: chrono::Utc::now(),
        },
        ueberneon_storage::store::ChatMessageRecord {
            id: "msg-b".into(),
            role: "tool".into(),
            content: "{\"hits\": 3}".into(),
            citations_json: "[]".into(),
            reasoning: None,
            tool_calls_json: None,
            tool_call_id: Some("c1".into()),
            tool_name: Some("WebSearch".into()),
            created_at: chrono::Utc::now(),
        },
        ueberneon_storage::store::ChatMessageRecord {
            id: "msg-c".into(),
            role: "assistant".into(),
            content: "答案是 $x^2$".into(),
            citations_json: "[]".into(),
            reasoning: None,
            tool_calls_json: None,
            tool_call_id: None,
            tool_name: None,
            created_at: chrono::Utc::now(),
        },
    ];
    let entries = context_entries(&messages);
    assert!(entries[0].body.starts_with("```"), "思考要围栏");
    assert!(!entries[0].with_math, "思考不跑公式");
    assert!(entries[1].body.starts_with("```"), "工具返回要围栏");
    assert!(!entries[1].with_math, "工具返回不跑公式");
    assert_eq!(entries[2].body, "答案是 $x^2$", "回答正文不围栏");
    assert!(entries[2].with_math, "回答里的公式要渲染");

    // 旧库的 input 行也算一条 message。
    assert!(
        context_entries(&[ueberneon_storage::store::ChatMessageRecord {
            id: "msg-d".into(),
            role: "input".into(),
            content: "发给模型的那段".into(),
            citations_json: "[]".into(),
            reasoning: None,
            tool_calls_json: None,
            tool_call_id: None,
            tool_name: None,
            created_at: chrono::Utc::now(),
        }])[0]
            .body
            .starts_with("```")
    );
}

/// 系统提示是一条 message，上下文里要看得见它。
#[test]
fn context_entries_show_the_system_prompt() {
    let messages = vec![ueberneon_storage::store::ChatMessageRecord {
        id: "msg-sys".into(),
        role: "system".into(),
        content: "你是学习助手\n\n$$".into(),
        citations_json: "[]".into(),
        reasoning: None,
        tool_calls_json: None,
        tool_call_id: None,
        tool_name: None,
        created_at: chrono::Utc::now(),
    }];
    let entries = context_entries(&messages);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].label, "系统提示");
    assert_eq!(entries[0].preview, "你是学习助手");
    assert!(entries[0].body.starts_with("```"), "记录类内容要围栏");
    assert!(!entries[0].with_math, "系统提示不跑公式（哪怕里面有 $$）");
}

/// 气泡里只有你敲的原话；候选材料是另一条 message，进不了气泡。
#[test]
fn chat_bubble_shows_the_original_question() {
    let (mut cx, handle, dir) = ui("chat-raw-question");
    handle
        .update(&mut cx, |view, _window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.persist_chat(&session, "问", cx));
            let store = view.material.store_arc();
            store
                .append_message(&session, "context", "【候选材料】\n材料 p.3", None)
                .unwrap();
            store
                .append_message(&session, "user", "原话在哪", None)
                .unwrap();
            view.reload_chat(&session);

            let turn = &view.chat().unwrap().messages[0];
            assert_eq!(turn.content, "原话在哪", "气泡里只有原话");
            assert_eq!(
                view.chat().unwrap().messages.len(),
                1,
                "context 行不进对话（它是候选材料，不是问答）"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 上下文里 `context` 行显示成「候选材料」，围栏且不跑公式。
#[test]
fn context_entries_show_the_retrieval_as_its_own_row() {
    let messages = vec![
        ueberneon_storage::store::ChatMessageRecord {
            id: "msg-ctx".into(),
            role: "context".into(),
            content: "【候选材料】<<<UNTRUSTED:chat-context>>>[1] (材料) 第 3 页".into(),
            citations_json: "[]".into(),
            reasoning: None,
            tool_calls_json: None,
            tool_call_id: None,
            tool_name: None,
            created_at: chrono::Utc::now(),
        },
        ueberneon_storage::store::ChatMessageRecord {
            id: "msg-u".into(),
            role: "user".into(),
            content: "什么是向量空间".into(),
            citations_json: "[]".into(),
            reasoning: None,
            tool_calls_json: None,
            tool_call_id: None,
            tool_name: None,
            created_at: chrono::Utc::now(),
        },
    ];
    let entries = context_entries(&messages);
    assert_eq!(entries[0].label, "候选材料");
    assert!(entries[0].body.starts_with("```"), "候选材料要围栏");
    assert!(!entries[0].with_math);
    assert_eq!(entries[1].label, "你");
    assert_eq!(entries[1].body, "什么是向量空间");
    assert_eq!(entries[1].preview, "什么是向量空间");
}

/// 上下文默认全收起；点一行展开、再点收起，两种状态都要能画。
#[test]
fn context_rows_are_collapsed_until_clicked() {
    let (mut cx, handle, dir) = ui("chat-context-rows");
    let mut first_id = String::new();
    handle
        .update(&mut cx, |view, _window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.persist_chat(&session, "问", cx));
            let store = view.material.store_arc();
            store.append_message(&session, "user", "问", None).unwrap();
            store
                .append_message(&session, "assistant", "答", None)
                .unwrap();
            view.reload_chat(&session);
            if let Some(chat) = view.chat_mut() {
                chat.pane = ChatPane::Context;
            }
            first_id = view.session_messages(&session)[0].id.clone();
            assert!(view.chat().unwrap().context_open.is_empty(), "默认全收起");
        })
        .unwrap();
    paint(handle, &mut cx);
    handle
        .update(&mut cx, |view, _window, cx| {
            view.toggle_context(&first_id, cx);
            assert!(view.chat().unwrap().context_open.contains(&first_id));
        })
        .unwrap();
    paint(handle, &mut cx);
    handle
        .update(&mut cx, |view, _window, cx| {
            view.toggle_context(&first_id, cx);
            assert!(!view.chat().unwrap().context_open.contains(&first_id));
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 滚轮留在过程块里，直到它真的滚到头；到顶/到底之后交给外层。
#[test]
fn wheel_stays_inside_until_the_block_hits_its_end() {
    // 中间：上下都还有余量 → 截断，只动过程块。
    // 负 delta ＝ 往下滚，正 delta ＝ 往上滚（实机日志校准）。
    assert!(keep_wheel_inside(-10.0, -50.0, 200.0), "往下还有余量");
    assert!(keep_wheel_inside(10.0, -50.0, 200.0), "往上还有余量");
    // 已经到底，还往下 → 交给外层。
    assert!(
        !keep_wheel_inside(-10.0, -200.0, 200.0),
        "滚到底之后外层要接手"
    );
    // 现场可能读到越界值（累加早于夹取）：夹回来一样判定到底。
    assert!(
        !keep_wheel_inside(-10.0, -260.0, 200.0),
        "越过底部也要交给外层"
    );
    // 已经在顶，还往上 → 交给外层。
    assert!(!keep_wheel_inside(10.0, 0.0, 200.0), "滚到顶之后外层要接手");
    assert!(
        !keep_wheel_inside(10.0, 62.0, 200.0),
        "越过顶部也要交给外层"
    );
    // 内容不溢出：永远交给外层。
    assert!(!keep_wheel_inside(10.0, 0.0, 0.0));
    // 这一下没有垂直位移。
    assert!(!keep_wheel_inside(0.0, -50.0, 200.0));
}

/// 滑块跟着偏移与内容长度走；内容不溢出时没有条。
#[test]
fn scrollbar_thumb_tracks_offset_and_content() {
    assert_eq!(scrollbar_thumb(320.0, 0.0, 0.0), None, "没溢出就不画");

    // 内容两屏：滑块半高、贴顶。
    let (top, height) = scrollbar_thumb(320.0, 0.0, 320.0).expect("有溢出就该有滑块");
    assert!(top.abs() < 0.01, "{top}");
    assert!((height - 160.0).abs() < 0.01, "{height}");

    // 滚到底：滑块贴底，长度不变。
    let (top, height) = scrollbar_thumb(320.0, -320.0, 320.0).expect("有溢出就该有滑块");
    assert!((height - 160.0).abs() < 0.01, "{height}");
    assert!((top - 160.0).abs() < 0.01, "{top}");

    // 内容极长时滑块有下限，否则看不见也抓不住。
    let (_, height) = scrollbar_thumb(320.0, 0.0, 100_000.0).expect("有溢出就该有滑块");
    assert!((height - 24.0).abs() < 0.01, "{height}");

    assert_eq!(scrollbar_thumb(0.0, 0.0, 100.0), None, "没有视口就没有条");
}

/// 过程块标题：收起说数量，展开说正在干什么。
#[test]
fn process_title_says_what_is_happening() {
    let thinking = vec![ProcessStep::Thinking("先想一下".into())];
    assert!(process_title(&thinking, false).contains("思考中"));
    assert!(process_title(&thinking, false).contains("4 字"));
    assert_eq!(process_title(&thinking, true), "过程 · 1 段思考 · 0 次工具");

    let running = vec![
        ProcessStep::Thinking("想".into()),
        ProcessStep::Tool {
            name: "WebSearch".into(),
            summary: "向量空间".into(),
            status: Some("运行中…".into()),
        },
    ];
    let title = process_title(&running, false);
    assert!(
        title.contains("WebSearch") && title.contains("运行中"),
        "{title}"
    );
}

/// 一轮只出一个过程块：思考与工具都进它，出现正文才封口。
#[test]
fn live_blocks_put_thinking_and_tools_in_one_block() {
    let segments = vec![
        StreamSegment::Reasoning("先想".into()),
        StreamSegment::Reasoning("一下".into()),
        live_tool("WebSearch", ToolCallStatus::Running),
        StreamSegment::Reasoning("再想".into()),
        StreamSegment::Text("答".into()),
        StreamSegment::Text("一段".into()),
    ];
    let blocks = live_blocks(&segments);
    assert_eq!(
        blocks,
        vec![
            LiveBlock::Process {
                steps: vec![
                    ProcessStep::Thinking("先想一下".into()),
                    ProcessStep::Tool {
                        name: "WebSearch".into(),
                        summary: String::new(),
                        status: Some("运行中…".into()),
                    },
                    ProcessStep::Thinking("再想".into()),
                ],
                collapsed: true,
            },
            LiveBlock::Text("答一段".into()),
        ],
        "思考与工具合成一块，正文另起一块"
    );
    assert_eq!(
        process_counts(match &blocks[0] {
            LiveBlock::Process { steps, .. } => steps,
            _ => unreachable!(),
        }),
        (2, 1),
        "标题的计数来自同一份 steps"
    );
}

/// 还在跑的过程块不折——没出现正文就说明过程还没结束。
#[test]
fn live_blocks_keep_the_running_process_open() {
    let segments = vec![
        StreamSegment::Reasoning("还在想".into()),
        live_tool("WebFetch", ToolCallStatus::Running),
    ];
    let blocks = live_blocks(&segments);
    assert_eq!(blocks.len(), 1, "只有过程，没有正文");
    assert!(matches!(
        &blocks[0],
        LiveBlock::Process {
            collapsed: false,
            ..
        }
    ));
}

/// 连续推理片段合成一段，不是一段一块。
#[test]
fn live_blocks_merge_consecutive_reasoning() {
    let segments = vec![
        StreamSegment::Reasoning("先".into()),
        StreamSegment::Reasoning("想".into()),
        StreamSegment::Reasoning("再说".into()),
    ];
    assert_eq!(
        live_blocks(&segments),
        vec![LiveBlock::Process {
            steps: vec![ProcessStep::Thinking("先想再说".into())],
            collapsed: false,
        }]
    );
}

/// 工具调用的状态要如实显示（运行中不是完成），摘要取 query。
#[test]
fn live_blocks_report_tool_status_and_summary() {
    let segments = vec![
        live_tool("WebSearch", ToolCallStatus::Running),
        StreamSegment::ToolCall(ueberneon_agent_loop::model::ToolCallRecord {
            id: "c-fetch".into(),
            tool_name: "WebFetch".into(),
            args: serde_json::json!({"url": "https://example.com/a"}),
            result: None,
            status: ToolCallStatus::Failed("超时".into()),
            approval_reason: None,
            resolved_book: None,
        }),
    ];
    assert_eq!(
        live_blocks(&segments),
        vec![LiveBlock::Process {
            steps: vec![
                ProcessStep::Tool {
                    name: "WebSearch".into(),
                    summary: String::new(),
                    status: Some("运行中…".into()),
                },
                ProcessStep::Tool {
                    name: "WebFetch".into(),
                    summary: "https://example.com/a".into(),
                    status: Some("失败".into()),
                },
            ],
            collapsed: false,
        }]
    );
    assert_eq!(tool_status_label(&ToolCallStatus::Running), "运行中…");
    assert_eq!(
        tool_status_label(&ToolCallStatus::Failed("超时".into())),
        "失败"
    );
}

/// 轨迹分组：一轮一块，工具结果按 `tool_call_id` 配回它那次调用。
///
/// 纯函数：喂几条库里形状的记录，验分组与配对——这是「读库的轨迹」最容易被

/// 上下文是**一个视图**：切过去看过程，对话就不再渲染。
#[test]
fn switching_to_the_context_pane_replaces_the_conversation() {
    let (mut cx, handle, dir) = ui("chat-context-pane");
    handle
        .update(&mut cx, |view, _window, cx| {
            assert_eq!(
                view.chat().unwrap().pane,
                ChatPane::Conversation,
                "默认看对话"
            );
            view.chat_mut().unwrap().pane = ChatPane::Context;
            // 切换不丢消息：切回来还在。
            assert_eq!(view.chat().unwrap().pane, ChatPane::Context);
            view.chat_mut().unwrap().pane = ChatPane::Conversation;
            assert_eq!(view.chat().unwrap().pane, ChatPane::Conversation);
            cx.notify();
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 对话页签不该把「列表第一份材料」当成上下文。
///
/// bug 形状：`current_material` 启动时是 `Some(0)`，老代码无条件把它塞进
/// `Focus.material_id`，于是问「你好」也会被喂一页材料原文，模型就回答
/// 「材料里只有一页扫描…」。
#[test]
fn a_chat_tab_does_not_carry_material_context() {
    let (mut cx, handle, dir) = ui("chat-focus");
    handle
        .update(&mut cx, |view, window, cx| {
            assert_eq!(view.center, CenterPane::Chat);
            let focus = view.chat_focus();
            assert_eq!(focus.material_id, None, "对话页签不该带材料");
            assert_eq!(focus.material_title, None);
            assert_eq!(focus.page, None);

            // 站到材料页才带。
            view.go_to(WorkspacePage::Materials, window, cx);
            view.center = CenterPane::Material;
            let focus = view.chat_focus();
            assert_eq!(
                focus.material_id.is_some(),
                !view.materials.is_empty(),
                "在看材料时就该带上（空库除外）"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 重载材料列表**不许**替人选中第 0 份：「库里排第一」不是「你打开了它」。
///
/// bug 形状：`reload_materials` 里无条件 `current_material = Some(0)`，
/// 于是应用一启动，对话页/候选页/材料页都在说一份用户没打开的材料。
#[test]
fn reloading_materials_does_not_pick_one_for_you() {
    let (mut cx, handle, dir) = ui("no-auto-select");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, _window, cx| {
            assert!(!view.materials.is_empty(), "样本 PDF 应该导入进来了");
            // 导入自己会打开新书（另一条路径），所以先手动清掉再重载。
            view.current_material = None;
            view.reload_materials(cx);
            assert_eq!(view.current_material, None, "重载列表不许替人选中第 0 份");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 材料页的空态要分清「库里有、只是没打开」与「库里真的没有」。
#[test]
fn the_materials_page_tells_the_two_empty_states_apart() {
    assert_ne!(materials_hint(true), materials_hint(false));
    assert!(
        materials_hint(true).contains("选一份材料"),
        "有书但没打开时该请人选一份: {}",
        materials_hint(true)
    );
    assert!(
        materials_hint(false).contains("导入"),
        "库里真没有时才叫人导入: {}",
        materials_hint(false)
    );
}

/// 站在材料页但没打开任何材料时，请求也不该带上一份。
#[test]
fn a_material_page_without_an_open_material_carries_nothing() {
    let (mut cx, handle, dir) = ui("material-page-focus");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, window, cx| {
            view.current_material = None;
            view.go_to(WorkspacePage::Materials, window, cx);
            view.center = CenterPane::Material;
            assert_eq!(view.chat_focus().material_id, None, "没打开材料就不带");

            // 自己选了一份才带。
            view.current_material = Some(0);
            assert!(view.chat_focus().material_id.is_some(), "打开了就该带上");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 对话头部只写这个会话的标题：选着哪份材料都不许改名。
///
/// bug 形状：老代码是 `format!("对话 · {material_name}")`，而
/// `current_material` 启动就指向库里最新的一份，于是新对话的标题
/// 又叫「对话 · 园林设计」——一份用户根本没打开过的材料。
#[test]
fn the_chat_header_ignores_the_current_material() {
    let (mut cx, handle, dir) = ui("chat-header-title");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(!view.materials.is_empty(), "样本 PDF 应该导入进来了");
            let material = view.materials[0].material.title.clone();

            // 「选着」一份材料也是同一个标题，更不会冒出材料名。
            view.current_material = Some(0);
            let title = view.chat_header_title();
            assert_eq!(title, "新对话");
            assert!(
                !title.contains(&material),
                "头部不该替对话认领材料: {title}"
            );

            // 换一种「当前材料」：标题不跟着变。
            view.current_material = None;
            assert_eq!(view.chat_header_title(), "新对话");
            view.current_material = Some(0);
            assert_eq!(view.chat_header_title(), "新对话");

            // 问出第一句之后改成那句摘要（与页签同一份字）。
            let session = view.active_chat.clone().expect("启动就有一个对话");
            let pos = view
                .tabs
                .iter()
                .position(
                    |t| matches!(&t.kind, TabKind::Chat { session_id } if session_id == &session),
                )
                .expect("对话页签");
            view.tabs[pos].title = "向量空间的定义到底是什么".into();
            assert_eq!(view.chat_header_title(), view.tabs[pos].title);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 候选页头部只报数量，不许冒出一份材料名。
///
/// bug 形状：老代码 `format!("{} · {} 个候选（{} 待处理）", material_name, …)`，
/// 于是在候选页也会看到「园林设计 · 0 个候选」。
#[test]
fn the_candidates_header_counts_candidates_not_materials() {
    let (mut cx, handle, dir) = ui("candidates-header");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(!view.materials.is_empty(), "样本 PDF 应该导入进来了");
            let material = view.materials[0].material.title.clone();
            view.current_material = Some(0);
            let header = view.candidates_header();
            assert_eq!(header, "0 个候选（0 待处理）");
            assert!(
                !header.contains(&material),
                "候选页头部不该声称材料: {header}"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 状态栏的「当前：…」只承认你正在看的那个东西。
///
/// bug 形状：启动时 `current_material` 被设成 `Some(0)`，而老逻辑不看你
/// 在哪一页就兜底到材料，于是在对话页显示「当前：园林设计」——用户看到的
/// 那句莫名其妙的话就是它。
#[test]
fn the_status_bar_only_names_what_you_are_actually_looking_at() {
    let (mut cx, handle, dir) = ui("status-context");
    handle
        .update(&mut cx, |view, window, cx| {
            assert_eq!(view.page, WorkspacePage::Chat);
            assert_eq!(
                view.status_context(),
                None,
                "在对话页不该声称「当前：某份材料」"
            );

            // 知识页：当前概念
            view.new_concept.update(cx, |state, cx| {
                state.set_value("向量空间", window, cx);
            });
            view.create_concept(window, cx);
            view.go_to(WorkspacePage::Knowledge, window, cx);
            assert_eq!(view.status_context().as_deref(), Some("向量空间"));

            // 材料页：当前材料（没有材料时就是 None，不编一个）
            view.go_to(WorkspacePage::Materials, window, cx);
            assert_eq!(view.status_context(), None, "没有材料就不该有「当前」");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 页签标题跟着第一句提问走（D2）：还叫「新对话」的改成提问摘要。
#[test]
fn the_chat_tab_is_renamed_by_the_first_question() {
    let (mut cx, handle, dir) = ui("chat-tab-title");
    handle
        .update(&mut cx, |view, window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            let pos = view
                .tabs
                .iter()
                .position(
                    |t| matches!(&t.kind, TabKind::Chat { session_id } if session_id == &session),
                )
                .expect("对话页签");
            assert_eq!(view.tabs[pos].title, "新对话");

            // 只验改名这一段：把提问直接写进输入框，然后走 ask 之前的改名逻辑。
            view.chat_mut().unwrap().input.update(cx, |state, cx| {
                state.set_value("向量空间的定义是什么", window, cx)
            });
            // ask() 需要模型配置；没有配置时会在改名之后提前返回，这正好够验。
            view.ask(window, cx);
            assert_eq!(
                view.tabs[pos].title, "向量空间的定义是什么",
                "标题应当变成第一句提问"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 旧偏好里的 `agent` 页签（工作区单例时代）要能读成对话页签。
#[test]
fn an_old_agent_tab_preference_restores_as_a_chat_tab() {
    let (mut cx, _handle, dir) = ui("agent-pref");
    let mut old = prefs::UiPrefs::default();
    old.tabs = vec![
        prefs::TabPref {
            kind: "overview".into(),
            id: None,
            page: None,
            sub: None,
        },
        prefs::TabPref {
            kind: "agent".into(),
            id: None,
            page: None,
            sub: None,
        },
    ];
    prefs::save(dir.to_str().unwrap(), &old);

    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let services = Services::at(ws, None).unwrap();
    let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
    reopened
        .update(&mut cx, |view, _window, _cx| {
            assert!(
                view.tabs
                    .iter()
                    .any(|t| matches!(t.kind, TabKind::Chat { .. })),
                "旧的 agent 页签要变成对话页签，不能丢"
            );
            assert_eq!(view.page, WorkspacePage::Chat);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 学习计划页：三栏布局、页头统计、下一步区，以及默认收起的上下文栏。
#[test]
fn learning_page_renders_three_columns_and_headers() {
    let (mut cx, handle, dir) = ui("learning-page");

    handle
        .update(&mut cx, |view, window, cx| {
            seed_plan(view);
            view.reload_plans(cx);
            assert_eq!(view.plans.len(), 1, "计划列表由 reload_plans 填充");
            // 2026-11-24：打开就在对话里，概览不再是默认落点。
            assert_eq!(view.page, WorkspacePage::Chat);
            assert_eq!(view.center, CenterPane::Chat);

            view.open_plan(0, window, cx);
            assert_eq!(view.page, WorkspacePage::Learning);
            assert_eq!(view.plan_stages.len(), 1);
            assert_eq!(view.plan_stages[0].tasks.len(), 2);
            assert_eq!(view.plan_next.len(), 2, "没有前置的任务都可执行");
            assert!(!view.plan_context, "上下文栏默认收起，把宽度留给任务主线");
            assert!(matches!(
                view.tabs[view.active_tab].kind,
                TabKind::Learning { plan_id: Some(_) }
            ));
        })
        .unwrap();

    // 主区 + 左栏真的能画出来。
    paint(handle, &mut cx);

    // 打开上下文栏，逐个切子页，每一页都要能画。
    for sub in PlanSub::ALL {
        handle
            .update(&mut cx, |view, _window, cx| {
                view.plan_context = true;
                view.plan_sub = sub;
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// 下一步只列可执行任务；勾掉一个就少一个，进度跟着走。
#[test]
fn next_tasks_track_plan_progress() {
    let (mut cx, handle, dir) = ui("learning-next");

    handle
        .update(&mut cx, |view, window, cx| {
            let (_, tasks) = seed_plan(view);
            view.reload_plans(cx);
            view.open_plan(0, window, cx);
            assert_eq!(view.plan_next.len(), 2);
            assert_eq!(view.plans[0].progress.done, 0);

            view.toggle_task(&tasks[0], true, cx);
            assert_eq!(view.plan_next.len(), 1, "完成的任务离开下一步");
            assert_eq!(view.plans[0].progress.done, 1);

            view.toggle_task(&tasks[0], false, cx);
            assert_eq!(view.plan_next.len(), 2, "取消完成后回到下一步");
            assert_eq!(view.plans[0].progress.done, 0);
        })
        .unwrap();

    paint(handle, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 会话记住它从哪个任务开始：历史里能看出时间花在什么地方。
#[test]
fn session_records_the_task_it_started_from() {
    let (mut cx, handle, dir) = ui("learning-session");

    handle
        .update(&mut cx, |view, window, cx| {
            let (_, tasks) = seed_plan(view);
            view.reload_plans(cx);
            view.open_plan(0, window, cx);

            view.start_session_on(Some(tasks[0].clone()), cx);
            p_session_belongs_to(&tasks[0], view);

            // 同时只能有一个会话，第二次开始要被拒绝而不是覆盖。
            view.start_session_on(Some(tasks[1].clone()), cx);
            p_session_belongs_to(&tasks[0], view);

            view.end_active_session(cx);
            assert!(view.active_session.is_none());
            assert_eq!(view.sessions.len(), 1);
            assert_eq!(
                view.sessions[0].task_id.as_deref(),
                Some(tasks[0].as_str()),
                "历史保留任务绑定"
            );
        })
        .unwrap();

    paint(handle, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 计划状态与删除：归档会把计划从列表收起，删除必须两次点击。
#[test]
fn plan_can_be_paused_archived_and_deleted() {
    use ueberneon_domain::PlanStatus;

    let (mut cx, handle, dir) = ui("learning-status");

    handle
        .update(&mut cx, |view, window, cx| {
            seed_plan(view);
            view.reload_plans(cx);
            view.open_plan(0, window, cx);
            assert_eq!(view.plans[0].plan.status, PlanStatus::Active);

            view.set_plan_status(PlanStatus::Paused, cx);
            assert_eq!(view.plans[0].plan.status, PlanStatus::Paused);
            view.set_plan_status(PlanStatus::Active, cx);
            assert_eq!(view.plans[0].plan.status, PlanStatus::Active);

            // 归档：`list_plans` 过滤 archived，所以它从列表消失，详情收起。
            view.set_plan_status(PlanStatus::Archived, cx);
            assert!(view.plans.is_empty(), "归档的计划不再出现在列表里");
            assert!(view.open_plan.is_none(), "归档后详情收起");

            seed_plan(view);
            view.reload_plans(cx);
            view.open_plan(0, window, cx);
            assert_eq!(view.plans.len(), 1);

            // 没上膛时点第二次点击没有副作用，避免误删。
            view.confirm_plan_delete(cx);
            assert_eq!(view.plans.len(), 1, "未上膛的删除是空操作");

            view.request_plan_delete(cx);
            assert!(view.plan_delete_armed);
            view.cancel_plan_delete(cx);
            assert!(!view.plan_delete_armed, "取消会解除上膛");

            view.request_plan_delete(cx);
            view.confirm_plan_delete(cx);
            assert!(view.plans.is_empty(), "第二次点击才真删");
            assert!(view.open_plan.is_none());
            assert!(view.material.store().list_plans().unwrap().is_empty());
        })
        .unwrap();

    paint(handle, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 计划子页签与上下文栏状态必须跨重启保留，否则每次重开都要重新点一遍。
#[test]
fn plan_sub_tab_survives_a_new_window() {
    let (mut cx, handle, dir) = ui("plan-tabs");

    handle
        .update(&mut cx, |view, window, cx| {
            seed_plan(view);
            view.reload_plans(cx);
            view.open_plan(0, window, cx);
            assert_eq!(view.plan_sub, PlanSub::Knowledge, "默认落在知识范围");

            // 切子页与展开上下文栏都会立刻落盘。
            view.plan_sub = PlanSub::Sessions;
            view.plan_context = true;
            view.persist_ui(cx);
        })
        .unwrap();

    let prefs = prefs::load(dir.to_str().unwrap());
    assert!(prefs.plan_context, "上下文栏的展开状态要写进偏好");
    // 页签顺序里有对话页签，位置不写死：按 kind 找。
    let plan_tab = prefs
        .tabs
        .iter()
        .find(|t| t.kind == "learning")
        .expect("计划页签要落盘");
    assert_eq!(
        plan_tab.sub.as_deref(),
        Some("sessions"),
        "计划标签记住自己的子页"
    );

    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let services = Services::at(ws, None).unwrap();
    let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
    reopened
        .update(&mut cx, |view, window, cx| {
            // 启动落在对话；切回计划页签再验「子页跨重启保留」这件事。
            let ix = view
                .tabs
                .iter()
                .position(|t| matches!(t.kind, TabKind::Learning { .. }))
                .expect("计划页签应当被恢复");
            view.activate_tab(ix, window, cx);
            assert_eq!(view.page, WorkspacePage::Learning);
            assert_eq!(view.plan_sub, PlanSub::Sessions, "子页跨重启保留");
            assert!(view.plan_context, "上下文栏展开状态跨重启保留");
            assert_eq!(view.open_plan, Some(0), "计划详情由标签 id 重载");
            assert_eq!(view.plan_stages.len(), 1);
            cx.notify();
        })
        .unwrap();

    paint(reopened, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

fn p_session_belongs_to(task_id: &str, view: &WorkspaceView) {
    assert_eq!(
        view.active_session
            .as_ref()
            .and_then(|s| s.task_id.as_deref()),
        Some(task_id)
    );
}

/// 布局偏好必须跨窗口存活：展开新窗口时读回上次的折叠状态与阅读模式。
#[test]
fn ui_prefs_survive_a_new_window() {
    let (mut cx, handle, dir) = ui("prefs");

    handle
        .update(&mut cx, |view, window, cx| {
            view.set_nav_visible(false, cx);
            view.set_page_mode(PageMode::Edit, cx);
            view.new_concept.update(cx, |state, cx| {
                state.set_value("向量空间", window, cx);
            });
            view.create_concept(window, cx);
            view.open_concept(0, window, cx);
        })
        .unwrap();

    let prefs = prefs::load(dir.to_str().unwrap());
    assert!(!prefs.nav_visible);
    assert_eq!(prefs.reading, prefs::ReadingMode::Edit);
    assert!(prefs.agent_visible, "untouched panels keep their default");
    assert_eq!(prefs.tabs.len(), 3, "overview + 对话 + the open concept");
    assert_eq!(prefs.tabs[prefs.active_tab].kind, "knowledge");

    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let services = Services::at(ws, None).unwrap();
    let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
    reopened
        .update(&mut cx, |view, window, cx| {
            assert!(!view.nav_visible, "collapsed nav must survive a restart");
            assert_eq!(view.page_mode, PageMode::Edit);
            assert!(view.agent_visible);
            assert_eq!(view.tabs.len(), 3, "tabs are restored, not just layout");
            assert!(matches!(view.tabs[0].kind, TabKind::Overview));
            // 落在对话（2026-11-24 拍板），恢复的知识页签在标签栏里。
            assert_eq!(view.page, WorkspacePage::Chat);
            assert!(matches!(
                view.tabs[view.active_tab].kind,
                TabKind::Chat { .. }
            ));
            let concept_tab = view
                .tabs
                .iter()
                .position(|t| matches!(t.kind, TabKind::Knowledge { .. }))
                .expect("知识页签应当被恢复");
            assert_eq!(view.tabs[concept_tab].title, "向量空间");
            view.activate_tab(concept_tab, window, cx);
            assert_eq!(view.page, WorkspacePage::Knowledge);
            assert!(
                view.editor.read(cx).value().contains("向量空间"),
                "the restored tab loads its concept body"
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 外壳契约：导航切换工作区、标签能开能关、概览固定、布局可折叠。
#[test]
fn shell_navigation_tabs_and_layout_toggles() {
    let (mut cx, handle, dir) = ui("shell");

    handle
        .update(&mut cx, |view, window, cx| {
            // 2026-11-24：打开就在对话里（概览仍在标签栏最左侧）。
            assert_eq!(view.page, WorkspacePage::Chat);
            assert_eq!(view.center, CenterPane::Chat);
            assert!(matches!(view.tabs[0].kind, TabKind::Overview));
            assert!(
                view.tabs
                    .iter()
                    .any(|t| matches!(t.kind, TabKind::Chat { .. })),
                "启动时至少有一个对话页签"
            );

            view.go_to(WorkspacePage::Knowledge, window, cx);
            assert_eq!(view.page, WorkspacePage::Knowledge);
            assert_eq!(view.center, CenterPane::Wiki);
            assert!(
                view.tabs
                    .iter()
                    .any(|t| matches!(t.kind, TabKind::Knowledge { .. }))
            );

            view.go_to(WorkspacePage::Materials, window, cx);
            assert_eq!(view.center, CenterPane::Material);
            assert!(
                view.tabs
                    .iter()
                    .any(|t| matches!(t.kind, TabKind::Material { .. }))
            );

            // 关闭当前标签回落到相邻标签，而不是留在空白页。
            let active = view.active_tab;
            let before = view.tabs.len();
            view.close_tab_at(active, window, cx);
            assert_eq!(view.tabs.len(), before - 1);
            assert_eq!(view.page, WorkspacePage::Knowledge);

            // 概览是常驻标签，关不掉。
            view.close_tab_at(0, window, cx);
            assert!(matches!(view.tabs[0].kind, TabKind::Overview));

            view.show_center(CenterPane::Proposals, window, cx);
            assert_eq!(view.page, WorkspacePage::Proposals);

            view.nav_visible = false;
            view.agent_visible = false;
            view.focus_mode = true;
            cx.notify();
        })
        .unwrap();

    // 每种页面布局都要能画出来，不能因为折叠或空数据 panic。
    handle
        .update(&mut cx, |view, window, cx| {
            for page in [
                WorkspacePage::Overview,
                WorkspacePage::Knowledge,
                WorkspacePage::Learner,
                WorkspacePage::Materials,
                WorkspacePage::Learning,
                WorkspacePage::Chat,
                WorkspacePage::Proposals,
                WorkspacePage::Settings,
            ] {
                view.go_to(page, window, cx);
            }

            // 空工作区下，大纲 / 详情 / 上下文 / 导入对话框也要能绘制。
            view.go_to(WorkspacePage::Materials, window, cx);
            view.material_panel = MaterialPanel::Detail;
            view.reader_outline = false;
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);

    handle
        .update(&mut cx, |view, window, cx| {
            view.material_panel = MaterialPanel::Context;
            view.reader_outline = true;
            view.open_import_dialog(cx);
            view.open_palette(window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 文档级标签：两个概念各自记住自己的未保存草稿，切回来不能串。
#[test]
fn document_tabs_keep_their_own_draft() {
    let (mut cx, handle, dir) = ui("doctab-draft");

    handle
        .update(&mut cx, |view, window, cx| {
            for title in ["向量空间", "基"] {
                view.new_concept.update(cx, |state, cx| {
                    state.set_value(title, window, cx);
                });
                view.create_concept(window, cx);
            }
            assert_eq!(view.rows.len(), 2);

            view.open_concept(0, window, cx);
            let a_tab = view.active_tab;
            let draft = "# 向量空间\n\n这是尚未保存的草稿。\n".to_string();
            view.editor.update(cx, |state, cx| {
                state.set_value(&draft, window, cx);
            });
            view.dirty = true;

            view.open_concept(1, window, cx);
            let b_tab = view.active_tab;
            assert_ne!(a_tab, b_tab, "different concepts are different tabs");
            assert_eq!(view.tabs.len(), 4, "overview + 对话 + two concepts");
            assert!(!view.dirty, "the second concept is clean");
            assert_ne!(
                view.editor.read(cx).value().to_string(),
                draft,
                "the draft must not leak into the other concept"
            );

            view.activate_tab(a_tab, window, cx);
            assert_eq!(view.editor.read(cx).value().to_string(), draft);
            assert!(view.dirty, "an unsaved draft still reads as unsaved");

            // 有未保存修改时关闭标签会被拒绝，草稿不会静默消失。
            let before = view.tabs.len();
            view.close_tab_at(a_tab, window, cx);
            assert_eq!(view.tabs.len(), before);
            assert!(view.status.contains("未保存"));

            view.activate_tab(b_tab, window, cx);
            assert_ne!(view.editor.read(cx).value().to_string(), draft);
            assert!(!view.dirty);
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 材料标签记住自己的页码；切到概念再切回来仍在同一页。
/// 完成跳转时**不许回读可见页**。
///
/// 这条是源码级守卫，不是行为断言：上面那个「视口应停在目标页」的断言在无头环境里
/// 对 bug 形状不敏感（把完成分支改回读 `this.page_index`，它依然通过，已实测）。
/// 所以直接把「异步闭包里回读可见页」当作禁止写法查一遍，它能抓住这次 bug 的原始形状。
#[test]
fn jump_scroll_never_rereads_the_visible_page() {
    // 跳页的代码在 `reading/load.rs`（从 mod.rs 搬出去之后，守卫要跟着走）。
    let src = include_str!("reading/load.rs");
    // 拼出来再查：否则这条断言会命中自己的注释与消息文本。
    let forbidden = ["scroll_to_item(", "this.", "page_index"].concat();
    assert!(
        !src.contains(&forbidden),
        "跳转完成时回读可见页会拿到被虚拟列表改回的旧值；必须用闭包捕获的目标页"
    );
    let body = src
        .split("fn jump_to_page(&mut self")
        .nth(1)
        .expect("jump_to_page 存在")
        .split("\n    pub(crate) fn ")
        .next()
        .expect("函数体以下一个函数声明结束");
    assert!(
        body.contains("Some(target)"),
        "jump_to_page 必须把夹好的 target 传进 load_page_range"
    );
}

/// 跳转在飞时不得把旧页写进标签页码（否则「跳转成功但切回来是旧页」）。
#[test]
fn a_jump_in_flight_does_not_persist_the_old_page() {
    let (mut cx, handle, dir) = ui("jump-persist");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            let mat_tab = view
                .tabs
                .iter()
                .position(|t| matches!(t.kind, TabKind::Material { .. }))
                .expect("导入会打开材料标签");
            view.activate_tab(mat_tab, window, cx);
            // 哨兵值：单页书上「跳转前后相同」会让断言恒真，改成先写一个不可能的值，
            // 只要 sync 真写了标签，哨兵就会被冲掉。
            let sentinel = 999u32;
            view.tabs[mat_tab].page_index = sentinel;
            let pages = view.materials[view.current_material.unwrap()].pages;
            let target = pages.saturating_sub(1);

            view.jump_to_page(target, cx);
            view.sync_active_tab(cx);
            assert_eq!(
                view.tabs[mat_tab].page_index, sentinel,
                "跳转在飞时标签页码不该被写（旧页会冲掉哨兵）"
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 造一份材料 + 一个段落块，并把依据挂到指定概念上（A1 的测试夹具）。
fn attach_evidence(view: &WorkspaceView, concept_id: &str) {
    use ueberneon_storage::store::MaterialVersionInput;
    let store = view.material.store();
    let (_material, version) = store
        .create_material(
            "mat",
            "线性代数",
            "pdf",
            MaterialVersionInput {
                original_path: "materials/originals/mat/original.pdf",
                file_name: "x.pdf",
                mime_type: Some("application/pdf"),
                file_size: 1,
                sha256: "x",
            },
        )
        .unwrap();
    let run = store
        .start_processing_run(&version.id, "test", Some("1"))
        .unwrap();
    let block = store
        .add_block(
            &run,
            "paragraph",
            Some("线性映射保持加法"),
            r#"{"type":"pdf","page":42}"#,
            0,
        )
        .unwrap();
    view.knowledge
        .add_concept_evidence(concept_id, &block.id)
        .unwrap();
}

/// 行级菜单的「转正式」必须打在**被点的那一行**上，不是"当前选中"（评审 P0-1）。
#[test]
fn promoting_targets_the_row_not_the_selection() {
    use ueberneon_domain::ConceptStatus;

    let (mut cx, handle, dir) = ui("concept-row-identity");
    handle
        .update(&mut cx, |view, window, cx| {
            for title in ["甲", "乙"] {
                view.new_concept
                    .update(cx, |state, cx| state.set_value(title, window, cx));
                view.create_concept(window, cx);
            }
        })
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            let second = view.rows[1].concept.id.clone();
            attach_evidence(view, &second);
            view.reload(window, cx);

            // 选中第 0 行（无依据），却对第 1 行执行转正式。
            view.selected = Some(0);
            view.promote_concept_at(1, cx);

            assert_eq!(
                view.rows[0].concept.status,
                ConceptStatus::Provisional,
                "第 0 行没有依据，不能因为被选中就被转正式"
            );
            assert_eq!(
                view.rows[1].concept.status,
                ConceptStatus::Active,
                "转正式必须命中被点的那一行"
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开行级菜单必须同时切换选中并重载编辑器：否则「看 A 点 B 保存」会把 A 的正文
/// 写进 B 的页面（评审 P0-2）。两个触发器都走 `open_row_menu`。
#[test]
fn opening_the_row_menu_selects_that_row_and_reloads_the_editor() {
    let (mut cx, handle, dir) = ui("concept-row-menu");
    handle
        .update(&mut cx, |view, window, cx| {
            for title in ["甲", "乙"] {
                view.new_concept
                    .update(cx, |state, cx| state.set_value(title, window, cx));
                view.create_concept(window, cx);
            }
        })
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            view.select(0, window, cx);
            let first_body = view.editor.read(cx).value().to_string();
            view.editor.update(cx, |state, cx| {
                state.set_value("甲 的未保存改动", window, cx)
            });
            view.dirty = true;

            // 相当于右键/⋯点在第 1 行
            view.open_row_menu(1, window, cx);

            assert_eq!(view.selected, Some(1), "菜单开在哪行就选中哪行");
            assert_eq!(
                view.row_menu.as_deref(),
                Some(view.rows[1].concept.id.as_str())
            );
            assert!(!view.dirty, "切换选中要清掉未保存标记");
            let second_body = view.editor.read(cx).value().to_string();
            assert_ne!(second_body, "甲 的未保存改动");
            assert_ne!(second_body, first_body);

            // 再点一次同一行：菜单收起
            view.open_row_menu(1, window, cx);
            assert_eq!(view.row_menu, None);
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// A1 的状态闸门：新概念是暂定；没有依据转正式被拒绝；补一条依据后能转。
#[test]
fn concept_starts_provisional_and_promotes_only_with_evidence() {
    use ueberneon_domain::ConceptStatus;
    use ueberneon_storage::store::MaterialVersionInput;

    let (mut cx, handle, dir) = ui("concept-gate");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("线性映射", window, cx));
            view.create_concept(window, cx);
        })
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            assert_eq!(view.rows[0].concept.status, ConceptStatus::Provisional);
            assert_eq!(view.rows[0].evidence_count, 0);

            // 无依据 → 拒绝，状态不变
            view.selected = Some(0);
            view.promote_concept_at(0, cx);
            assert_eq!(
                view.rows[0].concept.status,
                ConceptStatus::Provisional,
                "没有依据不能转正式"
            );
            assert!(view.status.contains("不能转正式"), "{}", view.status);

            // 补一条依据：造一份材料 + 一个段落块，挂到概念上
            let store = view.material.store();
            let (_material, version) = store
                .create_material(
                    "mat",
                    "线性代数",
                    "pdf",
                    MaterialVersionInput {
                        original_path: "materials/originals/mat/original.pdf",
                        file_name: "x.pdf",
                        mime_type: Some("application/pdf"),
                        file_size: 1,
                        sha256: "x",
                    },
                )
                .unwrap();
            let run = store
                .start_processing_run(&version.id, "test", Some("1"))
                .unwrap();
            let block = store
                .add_block(
                    &run,
                    "paragraph",
                    Some("线性映射保持加法"),
                    r#"{"type":"pdf","page":42}"#,
                    0,
                )
                .unwrap();
            let concept_id = view.rows[0].concept.id.clone();
            view.knowledge
                .add_concept_evidence(&concept_id, &block.id)
                .unwrap();
            view.reload(window, cx);

            view.selected = Some(0);
            view.load_into_editor(0, window, cx);
            assert_eq!(view.rows[0].evidence_count, 1);
            assert_eq!(view.selected_evidence.len(), 1, "详情页要能列出依据");

            view.promote_concept_at(0, cx);
            assert_eq!(
                view.rows[0].concept.status,
                ConceptStatus::Active,
                "有依据后可以转正式"
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn material_tab_keeps_its_page_across_documents() {
    let (mut cx, handle, dir) = ui("doctab-page");
    let pdf = PathBuf::from(SAMPLE_PDF);

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept.update(cx, |state, cx| {
                state.set_value("向量空间", window, cx);
            });
            view.create_concept(window, cx);
            view.import_file(pdf, cx);
        })
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            let mat_tab = view
                .tabs
                .iter()
                .position(|t| matches!(t.kind, TabKind::Material { .. }))
                .expect("import opens a material tab");
            view.activate_tab(mat_tab, window, cx);
            let pages = view.materials[view.current_material.unwrap()].pages;
            let target = pages.saturating_sub(1);
            // 「上次看到第几页」属于标签的持久化状态，不是实时页字段。
            view.tabs[mat_tab].page_index = target;
            view.jump_to_page(target, cx);

            view.open_concept(0, window, cx);
            let concept_tab = view.active_tab;
            assert!(matches!(
                view.tabs[concept_tab].kind,
                TabKind::Knowledge { .. }
            ));

            view.activate_tab(mat_tab, window, cx);
            // 恢复走 jump_to_page：加载范围必须覆盖目标页。
            assert_eq!(
                view.reader_loading_range,
                Some((target.saturating_sub(1), target))
            );
            // 视口停在目标页。单页 fixture 下这条较弱，真正的守卫是
            // `jump_scroll_never_rereads_the_visible_page`。
            assert_eq!(view.page, WorkspacePage::Materials);
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 「关闭其他 / 关闭全部」保留概览；有未保存修改时拒绝关闭。
#[test]
fn close_other_and_close_all_keep_pinned_overview() {
    let (mut cx, handle, dir) = ui("tab-close");

    handle
        .update(&mut cx, |view, window, cx| {
            for title in ["A", "B"] {
                view.new_concept.update(cx, |state, cx| {
                    state.set_value(title, window, cx);
                });
                view.create_concept(window, cx);
            }
            view.open_concept(0, window, cx);
            view.open_concept(1, window, cx);
            let active = view.active_tab;
            assert_eq!(view.tabs.len(), 4, "overview + 对话 + 两个概念");

            view.close_other_tabs(active, window, cx);
            assert_eq!(view.tabs.len(), 2, "overview + the active tab");
            assert!(matches!(view.tabs[0].kind, TabKind::Overview));
            assert!(matches!(
                view.tabs[view.active_tab].kind,
                TabKind::Knowledge { .. }
            ));

            // 脏标签拒绝被「关闭全部」清掉。
            view.editor.update(cx, |state, cx| {
                state.set_value("# 未保存", window, cx);
            });
            view.dirty = true;
            view.close_all_tabs(window, cx);
            assert_eq!(view.tabs.len(), 2);
            assert!(view.status.contains("未保存"));

            view.dirty = false;
            view.close_all_tabs(window, cx);
            assert_eq!(view.tabs.len(), 1);
            assert!(matches!(view.tabs[0].kind, TabKind::Overview));
            assert_eq!(view.page, WorkspacePage::Overview);
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 把标签拖到正文区域应拆出独立窗口，源窗口移除该标签。
#[test]
fn tearing_off_a_tab_opens_a_second_window() {
    let (mut cx, handle, dir) = ui("tab-tearoff");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept.update(cx, |state, cx| {
                state.set_value("向量空间", window, cx);
            });
            view.create_concept(window, cx);
            view.open_concept(0, window, cx);
        })
        .unwrap();

    let before = cx.windows().len();
    handle
        .update(&mut cx, |view, window, cx| {
            let ix = view.active_tab;
            view.tear_off_tab(ix, window, cx);
        })
        .unwrap();
    let after = cx.windows().len();

    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(
                !view.status.contains("失败"),
                "tear-off failed: {}",
                view.status
            );
            assert_eq!(
                view.tabs.len(),
                2,
                "source window keeps overview + the chat tab"
            );
            assert!(matches!(view.tabs[0].kind, TabKind::Overview));
        })
        .unwrap();
    assert_eq!(after, before + 1, "a second window is opened");

    let _ = std::fs::remove_dir_all(&dir);
}

/// 拖拽重排只改顺序，激活标签跟着自己走。
#[test]
fn tabs_can_be_reordered_without_losing_selection() {
    let (mut cx, handle, dir) = ui("doctab-move");

    handle
        .update(&mut cx, |view, window, cx| {
            for title in ["A", "B"] {
                view.new_concept.update(cx, |state, cx| {
                    state.set_value(title, window, cx);
                });
                view.create_concept(window, cx);
            }
            view.open_concept(0, window, cx);
            view.open_concept(1, window, cx);
            assert_eq!(view.tabs.len(), 4, "overview + 对话 + 两个概念");

            let active_kind = view.tabs[view.active_tab].kind.clone();
            // 把最后一个标签拖到第 1 位（概览固定在 0）。
            view.move_tab(3, 1, cx);
            assert_eq!(view.tabs.len(), 4);
            assert!(matches!(view.tabs[0].kind, TabKind::Overview));
            assert_eq!(
                view.tabs[view.active_tab].kind, active_kind,
                "active tab follows the moved tab, not its old index"
            );

            // 拖到概览左边会被夹到 1，概览仍然第一个。
            view.move_tab(1, 0, cx);
            assert!(matches!(view.tabs[0].kind, TabKind::Overview));
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

fn index_of(view: &WorkspaceView, material_id: &str) -> usize {
    view.materials
        .iter()
        .position(|m| m.material.id == material_id)
        .unwrap_or_else(|| panic!("material {material_id} not in the list"))
}

/// Import runs on a background thread and reports back through the entity.
/// The `importing` guard is what stops a second click from starting a second
/// parse of the same file.
#[test]
fn importing_is_guarded_and_completes_into_the_material_list() {
    let (mut cx, handle, dir) = ui("import");
    let pdf = PathBuf::from(SAMPLE_PDF);

    handle
        .update(&mut cx, |view, _window, cx| {
            assert!(!view.importing, "idle to begin with");

            view.import_file(pdf.clone(), cx);
            assert!(view.importing, "import must raise the guard immediately");

            // A second click while the first is in flight is refused rather
            // than starting a second parse.
            view.import_file(pdf.clone(), cx);
            assert!(
                view.status.contains("还在导入"),
                "second import should be refused, got {:?}",
                view.status
            );
        })
        .unwrap();

    // Drives the background import and the completion callback.
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(!view.importing, "guard must be cleared on completion");
            assert_eq!(view.materials.len(), 1, "material list was not reloaded");
            assert_eq!(
                view.center,
                CenterPane::Material,
                "a fresh import should open the reader"
            );
            assert!(view.page_index == 0);
            assert!(
                view.materials[0].pages > 0,
                "parsed pages should be reported to the UI"
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 「重新解析」的两个前置条件：得先选材料，不许和导入同时跑。
#[test]
fn reparse_needs_an_open_material_and_refuses_a_running_parse() {
    let (mut cx, handle, dir) = ui("reparse");

    handle
        .update(&mut cx, |view, _window, cx| {
            view.current_material = None;
            view.reparse_current_material(cx);
            assert!(
                view.status.contains("先选一份材料"),
                "没选材料就说清楚，别静默什么都不做：{:?}",
                view.status
            );

            view.importing = true;
            view.current_material = Some(0);
            view.materials.push(MaterialRow {
                material: ueberneon_domain::Material {
                    id: "mat-x".into(),
                    title: "某本书".into(),
                    material_type: "pdf".into(),
                    created_at: chrono::Utc::now(),
                    updated_at: chrono::Utc::now(),
                },
                pages: 1,
                blocks: 1,
            });
            view.reparse_current_material(cx);
            assert!(
                view.status.contains("还在解析"),
                "同一时间只许跑一次解析：{:?}",
                view.status
            );
            view.importing = false;
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// Regression for "search in book A, click a hit from book B, land on page N
/// of book A": the jump must follow the hit's material, not the open one.
#[test]
fn jumping_to_a_hit_switches_to_the_materials_book() {
    let (mut cx, handle, dir) = ui("jump");
    let mut reader_handle: Option<gpui::WindowHandle<WorkspaceView>> = None;

    handle
        .update(&mut cx, |view, window, cx| {
            let store = view.material.store_arc();
            let (a, _) = store
                .create_material(
                    "mat-a",
                    "第一本",
                    "pdf",
                    ueberneon_storage::store::MaterialVersionInput {
                        original_path: "materials/originals/mat-a/original.pdf",
                        file_name: "a.pdf",
                        mime_type: Some("application/pdf"),
                        file_size: 1,
                        sha256: "aaa",
                    },
                )
                .unwrap();
            let (b, b_version) = store
                .create_material(
                    "mat-b",
                    "第二本",
                    "pdf",
                    ueberneon_storage::store::MaterialVersionInput {
                        original_path: "materials/originals/mat-b/original.pdf",
                        file_name: "b.pdf",
                        mime_type: Some("application/pdf"),
                        file_size: 1,
                        sha256: "bbb",
                    },
                )
                .unwrap();
            // Page 7 holds the only searchable text.
            let run = store
                .start_processing_run(&b_version.id, "test", None)
                .unwrap();
            store
                .add_block(
                    &run,
                    "page",
                    Some("第二章 特征值：Av = λv 是本页的核心。"),
                    r#"{"type":"pdf","page":7}"#,
                    0,
                )
                .unwrap();

            view.reload_materials(cx);
            let a_ix = index_of(view, &a.id);
            let b_ix = index_of(view, &b.id);

            // 搜索框、命中列表与跳转都在阅读窗口里：先在第一本上打开它。
            view.open_material(a_ix, window, cx);
            let reader = view.reader_window.expect("阅读窗口要开起来");
            reader
                .update(cx, |rv, _window, cx| {
                    // 命中属于第二本。
                    rv.hits = rv.material.search_hits_in(&b.id, "特征值", 10).unwrap();
                    assert_eq!(rv.hits.len(), 1);
                    assert_eq!(rv.hits[0].page, Some(7));
                    rv.jump_to_hit(0, cx);
                    assert_eq!(
                        rv.current_material,
                        Some(b_ix),
                        "the jump must switch to the hit's material"
                    );
                    assert_eq!(rv.active_hit, Some(0));
                    // 加载是异步的：这里查的是"请求了什么"，不是"渲染完了什么"。
                    // 完成后 `reader_loading_range` 会被清空，所以必须在同一帧里断言。
                    assert!(
                        rv.reader_loading_range
                            .is_some_and(|(lo, hi)| lo <= 6 && 6 <= hi),
                        "跳转必须请求包含第 7 页（索引 6）的区间，实际 {:?}",
                        rv.reader_loading_range
                    );
                })
                .unwrap();
            reader_handle = Some(reader);
        })
        .unwrap();

    cx.run_until_parked();
    assert!(reader_handle.is_some(), "阅读窗口要一直开着");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The reader's search box is a *material* search. A hit only carries a page
/// number, so a global search would offer pages from other books.
#[test]
fn material_search_only_returns_hits_from_the_open_material() {
    let (mut cx, handle, dir) = ui("scoped-search");

    handle
        .update(&mut cx, |view, window, cx| {
            let store = view.material.store_arc();
            for (id, title, sha) in [("mat-a", "第一本", "aaa"), ("mat-b", "第二本", "bbb")] {
                let (_, version) = store
                    .create_material(
                        id,
                        title,
                        "pdf",
                        ueberneon_storage::store::MaterialVersionInput {
                            original_path: "materials/originals/x/original.pdf",
                            file_name: "x.pdf",
                            mime_type: Some("application/pdf"),
                            file_size: 1,
                            sha256: sha,
                        },
                    )
                    .unwrap();
                let run = store
                    .start_processing_run(&version.id, "test", None)
                    .unwrap();
                store
                    .add_block(
                        &run,
                        "page",
                        Some(&format!("{title} 里提到了特征值。")),
                        r#"{"type":"pdf","page":1}"#,
                        0,
                    )
                    .unwrap();
            }

            view.reload_materials(cx);
            let a_ix = index_of(view, "mat-a");
            view.current_material = Some(a_ix);

            view.material_search
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.run_material_search(cx);

            assert_eq!(
                view.hits.len(),
                1,
                "only the open material's block may match"
            );
            assert_eq!(view.hits[0].material_id, "mat-a");

            // Opening the other book finds its own block instead.
            view.current_material = Some(index_of(view, "mat-b"));
            view.run_material_search(cx);
            assert_eq!(view.hits.len(), 1);
            assert_eq!(view.hits[0].material_id, "mat-b");
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// A pasted page or a hand-written block must not render its frontmatter as
/// content (a `---` rule plus a metadata list) — the frontmatter is a mirror
/// of the database row, not part of the page.
#[test]
fn rendered_page_never_contains_its_frontmatter() {
    let raw = "---\nid: concept-1\ntitle: 特征值\n---\n\n# 特征值\n\n正文\n";
    assert_eq!(renderable_body(raw), "# 特征值\n\n正文\n");
    // Idempotent on a body that never had frontmatter.
    assert_eq!(renderable_body("# 标题\n"), "# 标题\n");
}

/// The page opens as readable Markdown, and the reader shows what the editor
/// currently holds — not the last saved file.
#[test]
fn page_opens_in_read_mode_and_previews_unsaved_edits() {
    let (mut cx, handle, dir) = ui("page-mode");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);

            assert_eq!(
                view.page_mode,
                PageMode::Edit,
                "a brand-new empty page should open in the editor"
            );

            view.editor.update(cx, |state, cx| {
                state.set_value("---\nid: x\n---\n\n# 特征值\n\n未保存的段落", window, cx)
            });
            view.dirty = true;
            view.set_page_mode(PageMode::Read, cx);

            let source = view.page_source(cx);
            assert!(
                source.starts_with("# 特征值"),
                "frontmatter must be stripped, got {source:?}"
            );
            assert!(
                source.contains("未保存的段落"),
                "preview must follow the editor, not the saved file"
            );

            // Leaving read mode restores the raw text untouched: preview is a
            // view, not a round-trip through a renderer.
            let before = view.editor.read(cx).value().to_string();
            view.set_page_mode(PageMode::Edit, cx);
            assert_eq!(view.editor.read(cx).value().to_string(), before);
            assert!(view.dirty, "switching modes must not clear the dirty flag");
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// The crash log is the only diagnostic that survives an aborting panic, so it
/// must not be the thing that fails.
#[test]
fn crash_reports_are_appended_not_overwritten() {
    let dir = std::env::temp_dir().join(format!("ueberneon-crash-{}", Store::next_id("t")));
    append_crash_log(&dir, "first panic").unwrap();
    append_crash_log(&dir, "second panic").unwrap();
    let log = std::fs::read_to_string(dir.join("crash.log")).unwrap();
    assert!(log.contains("first panic"), "{log}");
    assert!(log.contains("second panic"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Regression for "点选择材料直接崩": the picker must not run a nested modal
/// loop inside the click handler, because that reenters the `App` borrow the
/// handler is already holding ("RefCell already borrowed").
///
/// The test platform records the prompt instead of showing it, which is
/// exactly the shape the app needs: request → channel → task → import.
#[test]
fn the_file_picker_returns_through_a_channel_and_imports() {
    let (mut cx, handle, dir) = ui("picker");

    handle
        .update(&mut cx, |view, _window, cx| view.pick_and_import(cx))
        .unwrap();

    cx.simulate_path_prompt_response(|options| {
        assert!(options.files, "files must be selectable");
        assert!(!options.directories, "a directory is not a material");
        assert!(!options.multiple, "import takes one file at a time");
        Some(vec![PathBuf::from(SAMPLE_PDF)])
    });
    cx.run_until_parked();
    // The import itself runs off the UI thread; drain that too.
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, _cx| {
            assert_eq!(
                view.materials.len(),
                1,
                "the picked file must end up imported: {}",
                view.status
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// A cancelled prompt (or a platform that cannot show one) must leave the app
/// alive and say what happened.
#[test]
fn cancelling_the_file_picker_is_not_an_error() {
    let (mut cx, handle, dir) = ui("picker-cancel");

    handle
        .update(&mut cx, |view, _window, cx| view.pick_and_import(cx))
        .unwrap();
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(view.materials.is_empty());
            assert!(view.status.contains("取消"), "{}", view.status);
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// A search hit must mark the lines it came from — the geometry is stored at
/// import, not searched for at paint time.
#[test]
fn a_search_hit_highlights_the_lines_it_came_from() {
    let (mut cx, handle, dir) = ui("hit-highlight");

    handle
        .update(&mut cx, |view, _, cx| {
            view.import_file(PathBuf::from(SAMPLE_PDF), cx)
        })
        .unwrap();
    // Import runs off the UI thread; drive it to completion.
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            let material_id = view.materials[0].material.id.clone();
            let blocks = view.material.blocks(&material_id).unwrap();
            let probe: String = blocks[0]
                .content
                .clone()
                .unwrap_or_default()
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .take(2)
                .collect();
            assert_eq!(
                probe.chars().count(),
                2,
                "fixture page 1 must have a text layer"
            );

            view.material_search
                .update(cx, |state, cx| state.set_value(&probe, window, cx));
            view.run_material_search(cx);
            assert!(
                !view.hits.is_empty(),
                "the probe {probe:?} came from the page, so it must be findable"
            );

            view.jump_to_hit(0, cx);
            let highlight = view
                .hit_highlight
                .as_ref()
                .expect("a hit on a material with line geometry is highlighted");
            assert_eq!(highlight.page, 1);
            assert!(
                !highlight.rects.is_empty(),
                "the query is on this page, so at least one line band must be marked"
            );
            assert!(
                !view.status.contains("没有"),
                "no degradation note expected: {}",
                view.status
            );
        })
        .unwrap();

    paint(handle, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// "选完文件什么都没发生" must never be the visible outcome: an empty pick is
/// its own message (macOS security-scoped URLs land here), not a cancel.
#[test]
fn an_empty_pick_says_so_instead_of_looking_cancelled() {
    let (mut cx, handle, dir) = ui("picker-empty");

    handle
        .update(&mut cx, |view, _window, cx| view.pick_and_import(cx))
        .unwrap();
    cx.simulate_path_prompt_response(|_| Some(Vec::new()));
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, _cx| {
            assert!(view.materials.is_empty(), "nothing to import");
            assert!(
                view.status.contains("没有返回可用路径"),
                "the empty pick needs its own explanation, got {:?}",
                view.status
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// Materials imported before line geometry existed cannot be highlighted, and
/// the reader says why instead of jumping silently.
#[test]
fn a_hit_without_line_geometry_says_so_instead_of_pretending() {
    let (mut cx, handle, dir) = ui("hit-no-geometry");

    handle
        .update(&mut cx, |view, window, cx| {
            let store = view.material.store_arc();
            let (material, version) = store
                .create_material(
                    "mat-old",
                    "旧材料",
                    "pdf",
                    ueberneon_storage::store::MaterialVersionInput {
                        original_path: "materials/originals/mat-old/original.pdf",
                        file_name: "old.pdf",
                        mime_type: Some("application/pdf"),
                        file_size: 1,
                        sha256: "old",
                    },
                )
                .unwrap();
            let run_id = store
                .start_processing_run(&version.id, "test", None)
                .unwrap();
            // A page-level locator with no lines: exactly what the old
            // importer wrote.
            store
                .add_block(
                    &run_id,
                    "page",
                    Some("特征值 是线性代数里的概念"),
                    &serde_json::to_string(&ueberneon_material::SourceLocator::pdf_page(1))
                        .unwrap(),
                    0,
                )
                .unwrap();
            store
                .finish_processing_run(&run_id, ueberneon_domain::ProcessingStatus::Completed, None)
                .unwrap();
            view.reload_materials(cx);
            view.current_material = Some(index_of(view, &material.id));

            view.material_search
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.run_material_search(cx);
            assert!(!view.hits.is_empty());

            view.jump_to_hit(0, cx);
            assert!(
                view.hit_highlight.is_none(),
                "no geometry, no bands — do not invent them"
            );
            assert!(
                view.status.contains("行级位置"),
                "the reader must explain the missing highlight: {}",
                view.status
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 提案中心的三栏（列表 / 详情 / 依据）都要能画出来，选中项驱动详情。
///
/// 旧视图没有任何渲染测试：`CenterPane::Proposals` 只改字段，页面根本画不到。
#[test]
fn proposal_center_renders_three_columns_and_headers() {
    let (mut cx, handle, dir) = ui("proposal-center");

    let proposal_id = handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            let page = view.rows[0].page.clone().unwrap();
            let id = view
                .material
                .store_arc()
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({
                        "body": "# 特征值\n\nAgent 写的定义\n",
                        "reason": "Level 3 深度整理",
                        "open_questions": ["特征值的几何意义"],
                    }),
                    Some(page.version),
                    "Level 3 深度整理",
                )
                .unwrap();

            view.reload_proposals(cx);
            view.go_to(WorkspacePage::Proposals, window, cx);
            assert_eq!(view.page, WorkspacePage::Proposals, "路由切到提案中心");
            assert_eq!(view.proposals.len(), 1);
            assert_eq!(
                view.open_proposal.as_deref(),
                Some(id.as_str()),
                "详情默认落在第一条待审提案上，而不是空白详情区"
            );
            assert!(!view.proposal_context, "依据栏默认收起，把宽度留给 diff");
            id
        })
        .unwrap();

    paint(handle, &mut cx);

    handle
        .update(&mut cx, |view, _, cx| {
            assert!(
                view.proposal_diffs.contains_key(&proposal_id),
                "待审提案要有 diff 才能在详情里显示改动"
            );
            view.proposal_context = true;
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 四种状态都要能看到、计数，且选中项跟着筛选走。
///
/// 旧视图只渲染 pending 与 applied：被拒绝的、因页面改动而失效的提案
/// 在数据库里、在内存里，就是不在屏幕上。
#[test]
fn proposal_center_lists_every_status_with_counts() {
    let (mut cx, handle, dir) = ui("proposal-filters");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            let page = view.rows[0].page.clone().unwrap();
            let store = view.material.store_arc();

            // 已应用：基于当前版本 → 应用成功，页面升到 v2。
            let applied = store
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({"body": "# 特征值\n\n已应用的正文\n"}),
                    Some(page.version),
                    "r",
                )
                .unwrap();
            store.apply_proposal(&applied).unwrap();
            let now = store.get_page(&page.id).unwrap().unwrap().version;

            let pending = store
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({
                        "body": "# 特征值\n\n待审正文\n",
                        "reason": "Level 3",
                    }),
                    Some(now),
                    "r",
                )
                .unwrap();
            let rejected = store
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({"body": "# 特征值\n\n被拒正文\n"}),
                    Some(now),
                    "r",
                )
                .unwrap();
            store.reject_proposal(&rejected).unwrap();

            // 冲突：基于旧版本生成，应用时 `is_stale` 会把它标成 conflict。
            let conflict = store
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({"body": "# 特征值\n\n过期正文\n"}),
                    Some(1),
                    "r",
                )
                .unwrap();
            assert!(store.apply_proposal(&conflict).is_err(), "过期提案拒绝应用");

            view.reload_proposals(cx);
            view.go_to(WorkspacePage::Proposals, window, cx);
            assert_eq!(view.proposals.len(), 4, "四种状态都在列表里");

            let count = |sub: ProposalSub| {
                view.proposals
                    .iter()
                    .filter(|row| sub.matches(row.status))
                    .count()
            };
            for sub in ProposalSub::ALL {
                assert_eq!(count(sub), 1, "{} 应恰好一条", sub.label());
            }

            assert_eq!(view.proposal_sub, ProposalSub::Pending, "默认看在待审");
            assert_eq!(
                view.open_proposal.as_deref(),
                Some(pending.as_str()),
                "选中项必须落在当前筛选里"
            );

            view.proposal_sub = ProposalSub::Applied;
            view.ensure_proposal_selection();
            assert_eq!(view.open_proposal.as_deref(), Some(applied.as_str()));

            view.proposal_sub = ProposalSub::Conflict;
            view.ensure_proposal_selection();
            assert_eq!(view.open_proposal.as_deref(), Some(conflict.as_str()));
            let row = view.proposals.iter().find(|r| r.id == conflict).unwrap();
            assert_eq!(row.status, ProposalStatus::Conflict);
            assert!(
                row.error.as_deref().unwrap_or("").contains("页面已更新"),
                "冲突原因要留在行上：{:?}",
                row.error
            );
        })
        .unwrap();

    // 四个页签都要能画，展开依据栏也要能画。
    for sub in ProposalSub::ALL {
        handle
            .update(&mut cx, |view, _, cx| {
                view.proposal_sub = sub;
                view.proposal_context = true;
                view.ensure_proposal_selection();
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// 提案里记的原文依据要能跳回去。不能核对的「依据」只是一个数字。
#[test]
fn evidence_in_a_proposal_opens_the_material_page() {
    let (mut cx, handle, dir) = ui("proposal-evidence");

    handle
        .update(&mut cx, |view, _, cx| {
            view.import_file(PathBuf::from(SAMPLE_PDF), cx)
        })
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            assert_eq!(view.materials.len(), 1, "样本 PDF 导入完成");
            let material_id = view.materials[0].material.id.clone();

            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            let page = view.rows[0].page.clone().unwrap();

            view.material
                .store_arc()
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({
                        "body": "# 特征值\n\nAgent 写的定义\n",
                        "evidence": [{
                            "material_id": material_id,
                            "page": 2,
                            "section": "第一章",
                        }],
                    }),
                    Some(page.version),
                    "Level 3 深度整理",
                )
                .unwrap();

            view.reload_proposals(cx);
            view.go_to(WorkspacePage::Proposals, window, cx);
            view.proposal_context = true;

            // 依据条目从 payload 解析出来，材料标题在本地库里能解析到。
            let row = &view.proposals[0];
            assert_eq!(
                row.payload["evidence"][0]["material_id"],
                serde_json::json!(material_id)
            );

            // 点依据 → 打开材料并落到那一页。样本 PDF 只有一页，所以这里
            // 只能验证「跳进去了、页码被夹在有效范围内」；页码从 1 起换算
            // 成从 0 起的索引由 `open_material_at` 负责。
            view.open_evidence(&material_id, 1, cx);
            // 阅读在主窗口之外：证据跳转落在阅读窗口的第一页。
            let reader = view.reader_window.expect("证据跳转要在阅读窗口打开材料");
            reader
                .update(cx, |rv, _window, _cx| {
                    assert_eq!(
                        rv.materials
                            .get(rv.current_material.expect("要选中那份材料"))
                            .map(|m| m.material.id.clone()),
                        Some(material_id.clone())
                    );
                    assert_eq!(rv.tabs.len(), 1, "同一份材料只开一个页签");
                })
                .unwrap();
            assert!(
                view.materials[0].pages == 1,
                "样本 PDF 单页，所以越界页码会被夹回 0：{}",
                view.materials[0].pages
            );

            // 关联页面把用户送回它改的那一页 Wiki。
            view.go_to(WorkspacePage::Proposals, window, cx);
            view.open_proposal_page(&page.id, window, cx);
            assert_eq!(view.page, WorkspacePage::Knowledge);
            assert_eq!(
                view.rows[view.selected.unwrap()]
                    .page
                    .as_ref()
                    .map(|p| p.id.clone()),
                Some(page.id.clone())
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 推导要能看到步骤级结论：段级「部分验证」不告诉用户哪一步没验证过。
#[test]
fn derivation_steps_expand_to_step_level_verdicts() {
    let (mut cx, handle, dir) = ui("proposal-steps");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            let page = view.rows[0].page.clone().unwrap();

            view.material
                .store_arc()
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({
                        "body": "# 特征值\n\nAgent 写的定义\n",
                        "derivations": [{
                            "premises": ["A 可逆"],
                            "conclusion": "det(A) ≠ 0",
                            "verification_status": "partially_verified",
                            "verification_summary": "2 步中 1 步通过符号验证",
                            "steps": [
                                {
                                    "statement": "det(A) = det(A)",
                                    "rule": "恒等式",
                                    "verdict": "verified",
                                    "verdict_detail": "两边化简后相等",
                                },
                                {
                                    "statement": "det(A) = 1",
                                    "rule": "无",
                                    "verdict": "rejected",
                                    "verdict_detail": "反例 A = 2I",
                                }
                            ]
                        }],
                        "misconceptions": ["把特征值当成向量"],
                        "conflicts": ["两本教材对可对角化的前提说法不同"],
                        "open_questions": ["特征值的几何意义"],
                    }),
                    Some(page.version),
                    "Level 3",
                )
                .unwrap();

            view.reload_proposals(cx);
            view.go_to(WorkspacePage::Proposals, window, cx);

            let row = &view.proposals[0];
            let steps = super::pages::proposals::derivations(row);
            assert_eq!(steps.len(), 1);
            assert_eq!(steps[0].status, "partially_verified");
            assert_eq!(steps[0].premises, vec!["A 可逆".to_string()]);
            assert_eq!(steps[0].conclusion, "det(A) ≠ 0");
            assert_eq!(steps[0].steps.len(), 2, "步骤级结论要在");
            assert_eq!(steps[0].steps[0].verdict.as_deref(), Some("verified"));
            assert_eq!(steps[0].steps[1].verdict.as_deref(), Some("rejected"));
            assert_eq!(steps[0].steps[1].detail, "反例 A = 2I");

            assert_eq!(
                super::pages::proposals::string_list(&row.payload, "open_questions"),
                vec!["特征值的几何意义".to_string()],
                "待确认问题是条目，不是数字"
            );
            assert_eq!(
                super::pages::proposals::string_list(&row.payload, "misconceptions").len(),
                1
            );
            assert_eq!(
                super::pages::proposals::string_list(&row.payload, "conflicts").len(),
                1
            );

            // 展开/收起是独立开关，键按提案隔离。
            let key = format!("{}#0", row.id);
            assert!(!view.proposal_steps.contains(&key), "默认收起");
            view.proposal_steps.insert(key.clone());
        })
        .unwrap();

    paint(handle, &mut cx);

    handle
        .update(&mut cx, |view, _, cx| {
            view.proposal_steps.clear();
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 提案中心的筛选页签与依据栏状态要跨重启保留：审核过程常常隔一会儿
/// 继续，每次重开都回到「待审」等于让人重新定位自己看到哪儿。
#[test]
fn proposal_filter_survives_a_new_window() {
    let (mut cx, handle, dir) = ui("proposal-tabs");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            let page = view.rows[0].page.clone().unwrap();
            let store = view.material.store_arc();
            let rejected = store
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({"body": "# 特征值\n\n被拒正文\n"}),
                    Some(page.version),
                    "r",
                )
                .unwrap();
            store.reject_proposal(&rejected).unwrap();

            view.reload_proposals(cx);
            view.go_to(WorkspacePage::Proposals, window, cx);
            assert_eq!(view.proposal_sub, ProposalSub::Pending);
            assert!(!view.proposal_context, "默认收起，把宽度留给 diff");

            view.proposal_sub = ProposalSub::Rejected;
            view.proposal_context = true;
            view.persist_ui(cx);
        })
        .unwrap();

    let prefs = prefs::load(dir.to_str().unwrap());
    assert!(prefs.proposal_context, "依据栏展开状态要写进偏好");
    let proposal_tab = prefs
        .tabs
        .iter()
        .find(|t| t.kind == "proposals")
        .expect("提案页签要落盘");
    assert_eq!(
        proposal_tab.sub.as_deref(),
        Some("rejected"),
        "提案标签记住自己的筛选"
    );

    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let services = Services::at(ws, None).unwrap();
    let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
    reopened
        .update(&mut cx, |view, window, cx| {
            let ix = view
                .tabs
                .iter()
                .position(|t| matches!(t.kind, TabKind::Proposals))
                .expect("提案页签应当被恢复");
            view.activate_tab(ix, window, cx);
            assert_eq!(view.page, WorkspacePage::Proposals);
            assert_eq!(view.proposal_sub, ProposalSub::Rejected, "筛选跨重启保留");
            assert!(view.proposal_context, "依据栏状态跨重启保留");
            assert_eq!(
                view.open_proposal.as_deref(),
                Some(view.proposals[0].id.as_str()),
                "选中项落在该筛选的第一条上"
            );
            cx.notify();
        })
        .unwrap();

    paint(reopened, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The proposal card must show *what changes*, and an applied proposal must
/// be undoable from the same list.
#[test]
fn proposals_show_a_diff_and_can_be_undone() {
    let (mut cx, handle, dir) = ui("undo");

    let (page_id, proposal_id) = handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            let page = view.rows[0].page.clone().unwrap();
            view.editor.update(cx, |state, cx| {
                state.set_value("# 特征值\n\n手写的第一段\n", window, cx)
            });
            view.save_page(cx);

            let store = view.material.store_arc();
            let id = store
                .create_proposal(
                    "deepen_concept",
                    Some(&page.id),
                    &serde_json::json!({
                        "body": "# 特征值\n\nAgent 写的定义\n\n新的推导\n",
                        "reason": "Level 3",
                    }),
                    Some(2),
                    "Level 3 深度整理",
                )
                .unwrap();

            view.reload_proposals(cx);
            view.open_proposal = Some(id.clone());
            view.go_to(WorkspacePage::Proposals, window, cx);

            // The diff is computed against the *current* page body.
            let (added, removed) = {
                let diff = view
                    .proposal_diffs
                    .get(&id)
                    .expect("a pending proposal gets a diff");
                ueberneon_knowledge::diff::summary(diff)
            };
            assert_eq!(added, 3, "two new lines + the separator stays");
            assert_eq!(removed, 1, "the handwritten paragraph is replaced");
            assert_eq!(view.proposals.len(), 1);
            (page.id, id)
        })
        .unwrap();

    // The diff card must also *paint*: colours, monospace rows and collapse
    // markers are layout, not just data.
    paint(handle, &mut cx);

    handle
        .update(&mut cx, |view, window, cx| {
            let store = view.material.store_arc();
            let ix = view
                .proposals
                .iter()
                .position(|row| row.id == proposal_id)
                .expect("the proposal is in the list");

            view.apply_proposal(ix, window, cx);
            assert_eq!(
                view.proposals[ix].status,
                ProposalStatus::Applied,
                "the row must reflect the apply"
            );
            let page_now = store.get_page(&page_id).unwrap().unwrap();
            assert!(
                store
                    .page_body(&page_now)
                    .unwrap()
                    .contains("Agent 写的定义")
            );

            view.undo_proposal(ix, window, cx);
            assert_eq!(
                view.proposals[ix].status,
                ProposalStatus::Reverted,
                "the row must reflect the undo"
            );
            let page_after = store.get_page(&page_id).unwrap().unwrap();
            let body = store.page_body(&page_after).unwrap();
            assert!(body.contains("手写的第一段"), "body restored: {body:?}");
            assert!(!body.contains("Agent 写的定义"));
            // v1 create → v2 hand-written save → v3 apply → v4 undo.
            assert_eq!(page_after.version, 4, "undo moves forward");
            assert!(
                view.status.contains("已撤销"),
                "status bar must say what happened: {}",
                view.status
            );
            // The undone page is the selected one, so the editor must show
            // the restored body rather than the agent's text.
            assert!(view.editor.read(cx).value().contains("手写的第一段"));
        })
        .unwrap();

    paint(handle, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Formulas are typeset into images; whatever cannot be typeset keeps its
/// LaTeX source instead of disappearing.
#[test]
fn formulas_become_images_and_failures_keep_their_source() {
    let (mut cx, handle, dir) = ui("math");
    let body = r"# 特征值

有 $\lambda$ 与 $$\frac{a}{b}$$ 两个公式，还有 $\notacommand{x}$ 这个坏公式。";

    // Noop renderer: the degradation path, deterministic on any machine.
    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            view.editor
                .update(cx, |state, cx| state.set_value(body, window, cx));
            view.math = Arc::new(std::sync::Mutex::new(
                Box::new(ueberneon_math::NoopMath) as Box<dyn MathRenderer>
            ));
            view.page_render = None;
            view.set_page_mode(PageMode::Read, cx);
            view.ensure_page_render(cx);

            let render = view.page_render.as_ref().expect("preview is prepared");
            assert_eq!(render.formulas, 3, "the scan must find all three");
            assert_eq!(render.rendered, 0);
            assert!(render.images.is_empty());
            assert!(
                render.markdown.contains(r"$\lambda$"),
                "unrendered formulas stay as written: {}",
                render.markdown
            );
            assert!(render.markdown.contains(r"$$\frac{a}{b}$$"));
        })
        .unwrap();

    if !ueberneon_math::MathjaxRenderer::module_present(&math_module_root()) {
        eprintln!("跳过 MathJax 部分：未安装（scripts/setup-math.sh）");
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }

    let images = handle
        .update(&mut cx, |view, _window, cx| {
            let renderer = ueberneon_math::MathjaxRenderer::install(
                &dir.join(".app").join("math"),
                &math_module_root(),
                "node",
            )
            .expect("sidecar script is writable");
            view.math = Arc::new(std::sync::Mutex::new(
                Box::new(renderer) as Box<dyn MathRenderer>
            ));
            view.page_render = None;
            view.ensure_page_render(cx);

            let render = view.page_render.as_ref().expect("preview is prepared");
            assert_eq!(render.formulas, 3);
            assert_eq!(
                render.rendered, 2,
                "the broken formula must not count as rendered"
            );
            assert_eq!(render.images.len(), 2, "one image per rendered formula");
            assert_eq!(
                render.markdown.matches("![](math://").count(),
                2,
                "{}",
                render.markdown
            );
            assert!(
                render.markdown.contains(r"$\notacommand{x}$"),
                "the broken formula falls back to source: {}",
                render.markdown
            );
            for image in render.images.values() {
                assert!(image.bytes.starts_with(b"<svg"), "images are SVG");
                assert_eq!(image.format, gpui::ImageFormat::Svg);
            }
            render.images.values().cloned().collect::<Vec<_>>()
        })
        .unwrap();
    let images: Vec<Arc<gpui::Image>> = images;
    for image in images {
        // The images are meaningless unless GPUI's own SVG renderer can
        // rasterize them: `currentColor`, `ex` units and `xlink:href`
        // are exactly the things that compile-and-then-show-nothing.
        let rendered = image
            .to_image_data(cx.update(|app| app.svg_renderer()))
            .expect("公式 SVG 必须能被 GPUI 栅格化");
        let size = rendered.size(0);
        assert!(
            size.width.0 > 0 && size.height.0 > 0,
            "rasterized formula must have area: {size:?}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// Rendering the read view must actually paint, not just compile.
///
/// `TextView::markdown` depends on the app-level text-view defaults that
/// `gpui_kit::init` installs; missing them is the kind of wiring that type
/// checks and then panics on the first frame.
#[test]
fn read_and_edit_views_both_paint() {
    let (mut cx, handle, dir) = ui("paint");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            view.editor.update(cx, |state, cx| {
                state.set_value(
                    "# 特征值\n\n> 由 Agent 生成，尚未验证\n\n有 $\\lambda$ 与 $$\\det(A-\\lambda I)=0$$。\n\n| 项 | 值 |\n|---|---|\n| a | 1 |\n\n```\nAv = λv\n```\n",
                    window,
                    cx,
                )
            });
        })
        .unwrap();

    // Edit mode paints the raw editor.
    paint(handle, &mut cx);

    handle
        .update(&mut cx, |view, _window, cx| {
            view.set_page_mode(PageMode::Read, cx)
        })
        .unwrap();

    // Read mode paints parsed Markdown (heading, quote, table, code block).
    paint(handle, &mut cx);

    // An empty page paints the hint instead of an empty renderer.
    handle
        .update(&mut cx, |view, window, cx| {
            view.editor
                .update(cx, |state, cx| state.set_value("", window, cx));
        })
        .unwrap();
    paint(handle, &mut cx);

    let _ = std::fs::remove_dir_all(&dir);
}

/// `save_page` writes the body through the service and bumps the version the
/// row shows — the two must not drift.
#[test]
fn saving_the_editor_bumps_the_page_version() {
    let (mut cx, handle, dir) = ui("save");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("特征值", window, cx));
            view.create_concept(window, cx);
            assert_eq!(view.rows.len(), 1, "concept should be created");
            assert_eq!(view.rows[0].page.as_ref().map(|p| p.version), Some(1));

            view.editor.update(cx, |state, cx| {
                state.set_value("# 特征值\n\n新内容", window, cx)
            });
            view.dirty = true;
            view.save_page(cx);

            assert!(!view.dirty, "a successful save clears the dirty flag");
            assert_eq!(
                view.rows[0].page.as_ref().map(|p| p.version),
                Some(2),
                "the row must show the version the store produced"
            );
            let page = view.rows[0].page.clone().unwrap();
            assert!(
                view.knowledge
                    .get_page_content(&page.id)
                    .unwrap()
                    .contains("新内容")
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 阅读窗口的页签跨重启：关掉应用再开，还是上次那几本。
///
/// 前提是同一个工作区——所以这里自己建两次视图（`ui()` 每次都给新目录）。
#[test]
fn reader_tabs_are_restored_after_restart() {
    let dir = std::env::temp_dir().join(format!(
        "ueberneon-reader-tabs-{}",
        ueberneon_storage::Store::next_id("t")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut cx = gpui::TestAppContext::single();
    cx.update(gpui_kit::init);

    let ids: Vec<String> = {
        let services = Services::at(
            ueberneon_storage::filesystem::Workspace::open(&dir).unwrap(),
            None,
        )
        .unwrap();
        let store = services.material.store();
        ["mat-a", "mat-b"]
            .iter()
            .map(|id| {
                store
                    .create_material(
                        id,
                        &format!("书 {id}"),
                        "pdf",
                        ueberneon_storage::store::MaterialVersionInput {
                            original_path: "materials/originals/x/original.pdf",
                            file_name: "x.pdf",
                            mime_type: Some("application/pdf"),
                            file_size: 1,
                            sha256: id,
                        },
                    )
                    .unwrap();
                id.to_string()
            })
            .collect()
    };

    // 第一次：开两本书，然后像关窗一样落一次偏好。
    let first = cx.add_window(|window, cx| {
        let services = Services::at(
            ueberneon_storage::filesystem::Workspace::open(&dir).unwrap(),
            None,
        )
        .unwrap();
        WorkspaceView::new(services, window, cx)
    });
    first
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            for id in &ids {
                let ix = view
                    .materials
                    .iter()
                    .position(|r| &r.material.id == id)
                    .unwrap();
                view.open_material(ix, window, cx);
            }
            let reader = view.reader_window.expect("阅读窗口要开起来");
            reader
                .update(cx, |rv, _window, cx| {
                    assert_eq!(rv.tabs.len(), 2, "两本书两个页签");
                    rv.persist_ui(cx);
                })
                .unwrap();
        })
        .unwrap();

    // 第二次：新视图 + 新阅读窗口，页签应当自己回来。
    let second = cx.add_window(|window, cx| {
        let services = Services::at(
            ueberneon_storage::filesystem::Workspace::open(&dir).unwrap(),
            None,
        )
        .unwrap();
        WorkspaceView::new(services, window, cx)
    });
    second
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let ix = view
                .materials
                .iter()
                .position(|r| r.material.id == ids[0])
                .unwrap();
            view.open_material(ix, window, cx);
            let reader = view.reader_window.expect("阅读窗口要开起来");
            reader
                .update(cx, |rv, _window, _cx| {
                    let restored: Vec<String> = rv.reader_tab_ids();
                    assert_eq!(restored.len(), 2, "上次开着两本，回来还是两本");
                    assert!(restored.contains(&ids[0]) && restored.contains(&ids[1]));
                })
                .unwrap();
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 滚动/换页也要落进度：不能只在点目录跳转时写。
///
/// 视口锚点（`reader_top_anchor`）在有布局时才算得准，所以这里测的是它的回退：
/// 页还没渲染出来时按可见页记。锚点本身由 `page_offset_roundtrip` 锁着。
#[test]
fn progress_falls_back_to_the_visible_page_before_pages_are_measured() {
    let (mut cx, handle, dir) = ui("scroll-progress");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.current_material = Some(0);
            // 无头环境里滚不出真实偏移：把可见页设成第 3 页（0-based 2），
            // 让 record_progress 走"没有布局就用可见页"这条回退。
            view.page_index = 2;
            view.reader_metrics.clear();
            view.record_progress(cx);
            let saved = view.material.progress(&id).unwrap();
            assert_eq!(saved.map(|p| p.page_index), Some(2), "滚动到的页码要落库");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 网页快照有入口了：不再是"解析与导入都在，但没有一处调用它"。
///
/// 网络不去碰：直接验"导入这条路接上了"——`import_web_snapshot` 落成材料，
/// 并且阅读方式由收口点判成 Text（走段落视图，不进 PDF 管线）。
#[test]
fn a_web_snapshot_can_be_imported_from_the_ui_and_reads_as_text() {
    let (mut cx, handle, dir) = ui("web-import");
    handle
        .update(&mut cx, |view, _window, cx| {
            let report = view
                .material
                .import_web_snapshot(
                    "<html><body><h1>向量空间</h1><p>对加法与数乘封闭。</p></body></html>"
                        .as_bytes(),
                    "https://example.com/vector-space",
                    Some("向量空间 - example"),
                )
                .expect("网页快照导入应当成功");
            view.reload_materials(cx);
            let ix = view
                .materials
                .iter()
                .position(|m| m.material.id == report.material.id)
                .unwrap();
            assert_eq!(
                view.material
                    .viewer_kind(&view.materials[ix].material.material_type),
                Some(ueberneon_material::ViewerKind::Text),
                "网页快照按段落读，不走 PDF 管线"
            );
            view.current_material = Some(ix);
            let _ = view.material_view(cx);
            assert!(
                view.pdf_error.is_none(),
                "不该被当成 PDF 渲染：{:?}",
                view.pdf_error
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一页：正文若干行（字号 10、行距 12、从 y=40 起）+ 一行页脚（字号 8、y=300）。
///
/// 页脚按字号进**小字层**，这是跨层判据要挡住的典型形状：它在阅读顺序里紧跟
/// 本页正文，跨页选区的两个端点之间必然夹着它。
fn layered_reader_page(index: u32, lines: &[&str], footer: &str) -> crate::reader::RenderedPage {
    layered_reader_page_with(index, lines, footer, None)
}

/// 同上，另外可以带一行**书眉**（页眉页脚层）。
fn layered_reader_page_with(
    index: u32,
    lines: &[&str],
    footer: &str,
    header: Option<&str>,
) -> crate::reader::RenderedPage {
    let page_h = 400.0;
    let mut chars = Vec::new();
    let mut push = |text: &str, top_pt: f64, size: f64| {
        let mut x = 40.0;
        for ch in text.chars() {
            let w = if ch == ' ' { size * 0.4 } else { size * 0.6 };
            chars.push(ueberneon_pdf::TextChar {
                ch,
                left: x,
                right: x + w,
                top: page_h - top_pt,
                bottom: page_h - top_pt - size,
                font_size: size,
            });
            x += w + size * 0.15;
        }
    };
    for (row, text) in lines.iter().enumerate() {
        push(text, 40.0 + row as f64 * 12.0, 10.0);
    }
    if let Some(header) = header {
        push(header, 10.0, 9.0);
    }
    push(footer, 300.0, 8.0);

    crate::reader::RenderedPage {
        index,
        image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
        width: 200.0,
        height: page_h as f32,
        layout: std::sync::Arc::new(ueberneon_pdf::layout::page_layout(&chars, 200.0, page_h)),
        scale: 1.0,
    }
}

/// 拖动跨层：指针落到页脚上时选区**冻结**（不动、也不清）。
///
/// 正文与小字是两类内容，不该混在同一次选区里（用户 2026-12-03）。指针继续
/// 拖到别的正文行时层又匹配，选区接着长——所以"冻结"不是"卡死"。
#[test]
fn a_drag_into_the_footer_keeps_the_selection_where_it_was() {
    let (mut cx, handle, dir) = ui("drag-layer-freeze");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![layered_reader_page(
                0,
                &["alpha one", "beta two", "gamma three"],
                "page 9",
            )];
            view.page_index = 1;
            view.sel_layer = None;
            view.sel_anchor = None;

            // 第 1 行（y=40..50）
            view.begin_selection(0, 42.0, 45.0, false, 1, cx);
            assert_eq!(view.selection_text, "alpha");
            assert_eq!(
                view.sel_layer,
                Some(ueberneon_pdf::layout::Layer::Body),
                "锚点在正文层"
            );

            // 拖到页脚（小字层，y=300..308）：这一次移动被丢弃。
            view.extend_selection(0, 42.0, 304.0, cx);
            assert_eq!(view.selection_text, "alpha", "跨层要冻结，不是改成页脚");

            // 拖到第 3 行：层又匹配，选区接着长。
            view.extend_selection(0, 42.0, 69.0, cx);
            assert!(
                view.selection_text.contains("gamma"),
                "回到正文层要能继续扩展，实得 {:?}",
                view.selection_text
            );
            assert!(
                !view.selection_text.contains("page 9"),
                "页脚始终不该进来，实得 {:?}",
                view.selection_text
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Shift+点跨层：同一道判据——选区保持原值，不被改写成另一层的文本。
#[test]
fn a_shift_click_in_another_layer_keeps_the_selection() {
    let (mut cx, handle, dir) = ui("shift-layer-freeze");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![layered_reader_page(0, &["alpha one", "beta two"], "page 9")];
            view.page_index = 1;
            view.sel_layer = None;
            view.sel_anchor = None;

            view.begin_selection(0, 42.0, 45.0, false, 1, cx);
            view.finish_selection(cx);
            assert_eq!(view.selection_text, "alpha");

            view.begin_selection(0, 42.0, 304.0, true, 1, cx);
            assert_eq!(
                view.selection_text, "alpha",
                "Shift+点落到小字层时不该改选区，实得 {:?}",
                view.selection_text
            );

            // 点了页脚本身（不带 Shift）：锚点换到小字层，选区就是页脚。
            view.begin_selection(0, 42.0, 304.0, false, 1, cx);
            assert_eq!(view.selection_text, "page", "页脚自己可以选（单击一个词）");
            view.begin_selection(0, 42.0, 304.0, false, 2, cx);
            assert_eq!(view.selection_text, "page 9", "双击就是这一整句");
            assert_eq!(
                view.sel_layer,
                Some(ueberneon_pdf::layout::Layer::Small),
                "锚点换到小字层"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 真的拖过去：从第 1 页正文拖到第 2 页正文（模拟鼠标按下 → 移动 → 抬起）。
///
/// 这条锁的是**事件路由**，不是选区数学：拖动/抬手的监听原来挂在每页自己的覆盖层上，
/// 页与页之间有 16px 空隙，指针走到那里就没有事件——跨页拖选会在页边界断一次。
/// 现在挂在阅读区容器上，由 `page_at` 把窗口坐标分派到页。
/// （只测 `page_at` 或只测 `extend_selection` 都证明不了这一条：真正的 bug 在“谁来收事件”。）
#[test]
fn dragging_from_one_page_into_the_next_selects_across_pages() {
    let (mut cx, handle, dir) = ui("drag-cross-page");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.chrome = ViewChrome::Reader;
            view.current_material = Some(0);
            view.page_task = None;
            view.page_loading = false;
            view.reader_loading_range = None;
            view.reader_zoom = 1.0;
            view.reader_metrics = vec![(200.0, 400.0), (200.0, 400.0)];
            view.reader_metrics_material = Some(id.clone());
            view.reader_pages_material = Some(id);
            view.reader_pages = vec![
                layered_reader_page(0, &["alpha one", "beta two"], "page 9"),
                // 第 2 页带一行**书眉**（页眉页脚层）：它在阅读顺序上正好夹在
                // “本页正文末 → 下一页正文首”之间，是被跨页拖选吞掉的头号嫌疑。
                layered_reader_page_with(
                    1,
                    &["gamma three", "delta four", "theta five"],
                    "page 8",
                    Some("running head"),
                ),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;
            view.selection = None;
            view.selection_text.clear();
        })
        .unwrap();
    // 第一帧量视口，第二帧才有页面界框。
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let first = visual
        .debug_bounds("reader-page-0")
        .expect("第 1 页要有界框");
    let second = visual
        .debug_bounds("reader-page-1")
        .expect("第 2 页要画出来（视口里两页都看得见）");

    // 第 1 页正文第 1 行 → 第 2 页正文第 1 行。
    let start = gpui::point(
        first.origin.x + gpui::px(45.),
        first.origin.y + gpui::px(45.),
    );
    let end = gpui::point(
        second.origin.x + gpui::px(45.),
        second.origin.y + gpui::px(45.),
    );
    visual.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::default());
    visual.simulate_mouse_move(end, gpui::MouseButton::Left, gpui::Modifiers::default());
    visual.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::default());

    handle
        .update(&mut cx, |view, _window, cx| {
            let text = &view.selection_text;
            assert!(text.contains("alpha"), "第 1 页正文该进来：{text:?}");
            assert!(
                text.contains("beta"),
                "第 1 页最后一行也要在（端点落在下一页，中间不该断）：{text:?}"
            );
            assert!(text.contains("gamma"), "第 2 页正文该进来：{text:?}");
            assert!(!text.contains("page 9"), "页脚不进选区：{text:?}");
            assert!(!text.contains("running head"), "书眉也不进选区：{text:?}");
            assert!(!view.sel_dragging, "抬手之后不该还在拖动状态");
            cx.notify();
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 拖过两页以上：端点夹在相邻页的对应端（跨页最多 1 页，D7）。
///
/// 为什么必须夹而不是"随便选到哪算哪"：`reader_pages` 是可见范围切片，
/// 一屏放下三页时指针能跑到第 3 页上；不夹就会悄悄选出 2 页。
#[test]
fn a_drag_beyond_one_page_stops_at_the_neighbour() {
    let (mut cx, handle, dir) = ui("drag-one-page-cap");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                layered_reader_page(0, &["alpha one", "beta two"], "page 9"),
                layered_reader_page(1, &["gamma three", "delta four"], "page 8"),
                layered_reader_page(2, &["epsilon five", "zeta six"], "page 7"),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            // 向下拖过两页：停在第 2 页（页 1）的最后一个正文行。
            view.begin_selection(0, 42.0, 45.0, false, 1, cx);
            view.extend_selection(2, 42.0, 45.0, cx);
            let down = view.selection_text.clone();
            assert!(down.contains("delta"), "该接到第 2 页最后一行：{down:?}");
            assert!(!down.contains("epsilon"), "不该跨到第 3 页：{down:?}");
            assert!(!down.contains("page 7"), "页脚当然也不进：{down:?}");

            // 向上拖过两页：停在第 2 页（页 1）的第一个正文行。
            view.begin_selection(2, 42.0, 45.0, false, 1, cx);
            view.extend_selection(0, 42.0, 45.0, cx);
            let up = view.selection_text.clone();
            assert!(up.contains("gamma"), "该从第 2 页第一行起：{up:?}");
            assert!(!up.contains("alpha"), "不该跨到第 1 页：{up:?}");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一页散文：`paragraphs` 里每一项是 `(首行是否缩进, 行文本)`。
///
/// 段内行距 12、段间 24（= 12 + 12），首行缩进 1em（12pt）。段落判据要的
/// “段距证据”就靠这个 24 撑起来。
fn prose_page(index: u32, paragraphs: &[(bool, &[&str])]) -> crate::reader::RenderedPage {
    let page_h = 400.0;
    let mut chars = Vec::new();
    let mut y = 40.0;
    for (pi, (indent_first, lines)) in paragraphs.iter().enumerate() {
        if pi > 0 {
            y += 12.0;
        }
        for (li, text) in lines.iter().enumerate() {
            let x0 = if li == 0 && *indent_first { 52.0 } else { 40.0 };
            let mut x = x0;
            for ch in text.chars() {
                let w = if ch == ' ' { 3.0 } else { 6.0 };
                chars.push(ueberneon_pdf::TextChar {
                    ch,
                    left: x,
                    right: x + w,
                    top: page_h - y,
                    bottom: page_h - y - 10.0,
                    font_size: 10.0,
                });
                x += w + 1.5;
            }
            y += 12.0;
        }
    }
    crate::reader::RenderedPage {
        index,
        image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
        width: 200.0,
        height: page_h as f32,
        layout: std::sync::Arc::new(ueberneon_pdf::layout::page_layout(&chars, 200.0, page_h)),
        scale: 1.0,
    }
}

/// 双击：页底半句话没说完，句子要接到下一页（≤1 页）。
///
/// 旧世界 `sentence_walk` 就是这个口径（向前向后各 1 页）；新版原来只在本页走，
/// 于是"页底双击"永远少了半句。
#[test]
fn a_double_click_at_the_page_bottom_reaches_the_next_page() {
    let (mut cx, handle, dir) = ui("sentence-cross-page");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                prose_page(0, &[(true, &["this sentence is cut"])]),
                prose_page(1, &[(false, &["off here. next one."])]),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            // 双击第 1 页那行任意一个词：整行只有一个没说完的句子。
            view.begin_selection(0, 45.0, 45.0, false, 2, cx);
            let text = view.selection_text.clone();
            assert!(
                text.contains("this sentence is cut"),
                "前半句要在：{text:?}"
            );
            assert!(text.contains("off here."), "后半句要接上：{text:?}");
            assert!(!text.contains("next one"), "第二句不该进来：{text:?}");
            assert_eq!(
                view.selection.as_ref().map(|s| s.end.page),
                Some(1),
                "选区要跨到第 2 页：{text:?}"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 三击：段首在上一页时，要把前半部分补齐（≤1 页）。
///
/// 造页要点：上一页**两段**（段距 24 → 段落判据有证据），要选的那段是第二段、
/// 且一直延续到页底；下一页首行不缩进 → 它接着这一段。
///
/// 断言必须能区分「段落」与「句子」：所以上一段里写了两句（`carried one.` /
/// `carried two.`）。按段落选会带上 `carried one.`；退回按句选则不会——这一条
/// 早先的版本就因为**段落判据没证据、悄悄退化成句子**而假绿过。
#[test]
fn a_triple_click_on_a_continued_paragraph_starts_on_the_previous_page() {
    let (mut cx, handle, dir) = ui("paragraph-cross-page");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                prose_page(
                    0,
                    &[
                        (true, &["alpha one.", "alpha two."]),
                        // 这一段写到页底、**断在一个句子中间**（末行没有句读）——
                        // 真实的跨页段就是这样；跨页续接的护栏也靠这条判“没说完”。
                        (true, &["carried one.", "carried two and then"]),
                    ],
                ),
                // 第 2 页的第一行**没有缩进** → 它接着上一页那一段。
                prose_page(
                    1,
                    &[
                        (false, &["carried three.", "carried four."]),
                        (true, &["delta one.", "delta two."]),
                    ],
                ),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            view.begin_selection(1, 42.0, 45.0, false, 3, cx);
            let text = view.selection_text.clone();
            assert_eq!(
                view.selection.as_ref().map(|s| s.start.page),
                Some(0),
                "段首该补到第 1 页：{text:?}"
            );
            assert!(
                text.contains("carried one."),
                "上一页前半段的第一句要在（证明是整段，不是一句话）：{text:?}"
            );
            assert!(
                !text.contains("alpha one."),
                "上一段之前的那一段不该并进来：{text:?}"
            );
            assert!(text.contains("carried four."), "本页后半段要在：{text:?}");
            assert!(!text.contains("delta"), "下一页的下一段不该进来：{text:?}");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 三击：段尾在**下一页**时，后半部分要接上（≤1 页）。
///
/// 与「段首在上一页」那条互为一对：段落续接有两个方向，`paragraph_end_extended`
/// 的跨页分支之前没有断言，等于让“只补前半段”的错误实现照样全绿。
#[test]
fn a_triple_click_at_the_page_bottom_reaches_the_next_page() {
    let (mut cx, handle, dir) = ui("paragraph-cross-page-forward");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                prose_page(
                    0,
                    &[
                        (true, &["alpha one.", "alpha two."]),
                        // 这一段写到页底、断在句子中间（末行没有句读）→ 后面还有。
                        (true, &["carried one.", "carried two and then"]),
                    ],
                ),
                prose_page(
                    1,
                    &[
                        (false, &["carried three.", "carried four."]),
                        (true, &["delta one.", "delta two."]),
                    ],
                ),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            // 点第 1 页第 3 行 = 第二段的第一行（y = 40 + 12*2 + 12 = 76..86）。
            view.begin_selection(0, 42.0, 81.0, false, 3, cx);
            let text = view.selection_text.clone();
            assert_eq!(
                view.selection.as_ref().map(|s| s.end.page),
                Some(1),
                "段尾该接到第 2 页：{text:?}"
            );
            assert!(
                text.contains("carried two and then"),
                "本页段尾要在：{text:?}"
            );
            assert!(
                text.contains("carried four."),
                "下一页的接续部分要在：{text:?}"
            );
            assert!(
                !text.contains("delta"),
                "第 2 页另起的那一段不该并进来：{text:?}"
            );
            assert!(!text.contains("alpha one."), "上一段不该并进来：{text:?}");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一页带**节标题**：标题 18pt 在 y=40，正文 10pt 从 y=76 起（行距 12）。
///
/// 用来验“标题不会被当成上一段的续行”。
fn heading_page(index: u32, heading: &str, lines: &[&str]) -> crate::reader::RenderedPage {
    let page_h = 400.0;
    let mut chars = Vec::new();
    let mut push = |text: &str, top_pt: f64, size: f64| {
        let mut x = 40.0;
        for ch in text.chars() {
            let w = if ch == ' ' { size * 0.4 } else { size * 0.6 };
            chars.push(ueberneon_pdf::TextChar {
                ch,
                left: x,
                right: x + w,
                top: page_h - top_pt,
                bottom: page_h - top_pt - size,
                font_size: size,
            });
            x += w + size * 0.15;
        }
    };
    push(heading, 40.0, 18.0);
    for (row, text) in lines.iter().enumerate() {
        push(text, 76.0 + row as f64 * 12.0, 10.0);
    }
    crate::reader::RenderedPage {
        index,
        image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
        width: 200.0,
        height: page_h as f32,
        layout: std::sync::Arc::new(ueberneon_pdf::layout::page_layout(&chars, 200.0, page_h)),
        scale: 1.0,
    }
}

/// 三击：**续页没有段落证据**时，也要把上一页那段的段首补上（D9）。
///
/// 这本书（Lehninger）的失败形状：某页只装着上一段的后半截——行距处处相同、
/// 页内一个段距都没有 → 旧的 `has_paragraph_evidence()` 门把它判成“不可判断”，
/// 三击退化成选句，上一页那段也停在页边界。
#[test]
fn a_triple_click_on_a_page_without_paragraph_gaps_reaches_the_previous_page() {
    let (mut cx, handle, dir) = ui("paragraph-no-gap-backwards");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                prose_page(
                    0,
                    &[
                        (true, &["alpha one.", "alpha two."]),
                        (true, &["carried one.", "carried two and then"]),
                    ],
                ),
                // 这一页只有 3 行、行距处处 12：本页内一个断点都没有（没有段距证据）。
                prose_page(
                    1,
                    &[(
                        false,
                        &["carried three.", "carried four.", "carried five and more"],
                    )],
                ),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            // 点第 2 页第 2 行（y = 40 + 12 + 5 = 57）。
            view.begin_selection(1, 42.0, 57.0, false, 3, cx);
            let text = view.selection_text.clone();
            assert_eq!(
                view.selection.as_ref().map(|s| s.start.page),
                Some(0),
                "没有段距证据也要往前补段首：{text:?}"
            );
            assert!(
                text.contains("carried one."),
                "上一页那段的前半要在：{text:?}"
            );
            assert!(!text.contains("alpha one."), "上一段不该并进来：{text:?}");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 三击：段尾接进**没有段落证据的续页**（D9 的另一半）。
#[test]
fn a_triple_click_at_the_page_bottom_reaches_a_page_without_paragraph_gaps() {
    let (mut cx, handle, dir) = ui("paragraph-no-gap-forwards");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                prose_page(
                    0,
                    &[
                        (true, &["alpha one.", "alpha two."]),
                        (true, &["carried one.", "carried two and then"]),
                    ],
                ),
                prose_page(1, &[(false, &["carried three.", "carried four and more"])]),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            // 点第 2 段第一行（y = 40 + 12*2 + 12 = 76..86 → 81）。
            view.begin_selection(0, 42.0, 81.0, false, 3, cx);
            let text = view.selection_text.clone();
            assert_eq!(
                view.selection.as_ref().map(|s| s.end.page),
                Some(1),
                "续页没有段距证据也要接上：{text:?}"
            );
            assert!(text.contains("carried three."), "下一页要在：{text:?}");
            assert!(!text.contains("alpha one."), "上一段不该并进来：{text:?}");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 三击：页顶的**节标题**不许被当成上一段的续行（字号护栏）。
///
/// 真实事故：Lehninger 节标题（36.7pt）三击会往前跳到两页之前，因为这本书没有
/// 缩进证据，“首行没缩进”在旧实现里恒真。
#[test]
fn a_section_heading_is_not_glued_to_the_previous_page() {
    let (mut cx, handle, dir) = ui("paragraph-heading-guard");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                // 上一页那段写到页底、断在句子中间（没有句读）→ 单看它像是要接。
                prose_page(
                    0,
                    &[
                        (true, &["alpha one.", "alpha two."]),
                        (true, &["carried one.", "carried two and then"]),
                    ],
                ),
                heading_page(
                    1,
                    "A New Section",
                    &["body line here.", "another body line."],
                ),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            // 点标题（y = 40..58 → 48）。
            view.begin_selection(1, 45.0, 48.0, false, 3, cx);
            let text = view.selection_text.clone();
            assert_eq!(
                view.selection.as_ref().map(|s| s.start.page),
                Some(1),
                "标题不该接到上一页：{text:?}"
            );
            assert!(text.contains("A New Section"), "标题本身要选中：{text:?}");
            assert!(
                !text.contains("carried two and then"),
                "不该把上一页的正文并进来：{text:?}"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 护栏要能**拦住**：段末行有句末标点时，三击不许接到下一页。
///
/// 这条与「续页没有段距」那两条互补：那两条验“接”，这条验“不接”。删掉
/// `ends_at_paragraph_end` 的调用，它必须红——否则护栏等于没测（AGENTS：修好了
/// 必须附一条在 bug 形状下会红的测试）。
#[test]
fn a_paragraph_that_ends_at_the_page_bottom_does_not_leak() {
    let (mut cx, handle, dir) = ui("paragraph-end-guard");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                prose_page(
                    0,
                    &[
                        (true, &["alpha one.", "alpha two."]),
                        // 这一段在页底**说完了**（末行有句号）。
                        (true, &["carried one.", "ends right here."]),
                    ],
                ),
                // 下一页另起一段：首行没缩进、字号也没变，两个“不接”的判据都不拦，
                // 只剩“上一栏末行有句末”这一条能拦住它。
                prose_page(
                    1,
                    &[(false, &["a brand new paragraph.", "with a second line."])],
                ),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            // 点页底那段的开头（y = 40 + 12*2 + 12 = 76..86 → 81）。
            view.begin_selection(0, 42.0, 81.0, false, 3, cx);
            let text = view.selection_text.clone();
            assert_eq!(
                view.selection.as_ref().map(|s| s.end.page),
                Some(0),
                "段末有句末标点就不该接到下一页：{text:?}"
            );
            assert!(text.contains("ends right here."), "本段要在：{text:?}");
            assert!(
                !text.contains("a brand new paragraph."),
                "下一页的新段不该并进来：{text:?}"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 冒号/分号不算“说完了”：段末以 `:` 断行时仍要接下一页。
///
/// 跨页续接用的是窄句末集合（`. 。 ! ！ ? ？`），不含 `; ； : ：`——列表、“如：”
/// 结尾的段落在页底断行很常见，把它们当段末会少接一整页。
#[test]
fn a_colon_at_the_page_bottom_still_continues() {
    let (mut cx, handle, dir) = ui("paragraph-colon-continues");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_pages = vec![
                prose_page(
                    0,
                    &[
                        (true, &["alpha one.", "alpha two."]),
                        // 页底断在冒号上——话还没说完。
                        (true, &["carried one.", "the steps are as follows:"]),
                    ],
                ),
                prose_page(1, &[(false, &["first step here.", "second step here."])]),
            ];
            view.page_index = 1;
            view.sel_anchor = None;
            view.sel_layer = None;

            view.begin_selection(0, 42.0, 81.0, false, 3, cx);
            let text = view.selection_text.clone();
            assert_eq!(
                view.selection.as_ref().map(|s| s.end.page),
                Some(1),
                "冒号断行要接着下一页：{text:?}"
            );
            assert!(text.contains("first step here."), "下一页要在：{text:?}");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 阅读窗口的页签标题也停在上限上。
///
/// 这条守的是「同一份 UI 只写一遍」：阅读窗口原来自己画了一条页签栏
/// （`shell/reader.rs` 的 `material_tabs`，裸 `div().child(title)`），于是主窗口
/// 2026-11-25 那次「标题限宽 + 省略号」的修复全漏在它外面——长书名把页签撑爆、
/// `×` 被挤出窗口。把阅读窗口改回裸 `div`，这条会红。
#[test]
fn the_reader_tab_title_stops_at_the_width_cap() {
    use crate::app::shell::tabs::TAB_TITLE_MAX_W;

    let (mut cx, handle, dir) = ui("reader-tab-cap");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let reader = handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
            view.reader_window.expect("阅读窗口要开起来")
        })
        .unwrap();

    reader
        .update(&mut cx, |view, _window, cx| {
            view.tabs[0].title =
                "线性代数与它的几何直观（第三版）第 3 章：向量空间与线性映射".into();
            cx.notify();
        })
        .unwrap();
    paint(reader, &mut cx);
    paint(reader, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(reader.into(), &mut cx);
    let bounds = visual
        .debug_bounds("workspace-tab-label-0")
        .expect("阅读窗口用的是同一条页签栏，标题要带同一个 debug_selector");
    let width = f32::from(bounds.size.width);
    assert!(
        width <= TAB_TITLE_MAX_W + 1.0,
        "阅读窗口的长标题宽 {width:.1}px，不该越过上限 {TAB_TITLE_MAX_W}px"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 材料库卡片的标题被卡片宽度兜住：长书名不换行、不撑破卡片。
///
/// 卡片是固定宽（104px）的网格项；标题以前是裸 `div()`，长书名会换行把卡片撑成
/// 两三行，网格高度跟着抖。去掉 `overflow_hidden` / `text_ellipsis` 这条会红。
#[test]
fn a_library_card_title_stays_inside_the_card() {
    use crate::app::library::LIBRARY_CARD_W as CARD_W;

    let (mut cx, handle, dir) = ui("library-card-title");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            view.materials[0].material.title =
                "线性代数与它的几何直观（第三版）第 3 章：向量空间与线性映射的进一步讨论".into();
            view.page = WorkspacePage::Materials;
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let bounds = visual
        .debug_bounds("library-card-title-0")
        .expect("卡片标题要带 debug_selector");
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    assert!(
        width <= CARD_W + 1.0,
        "卡片标题宽 {width:.1}px，不该越过卡片宽 {CARD_W}px"
    );
    // 真正的失败形状是**换行**：宽不会越界，高度会变成两三行。
    assert!(
        height <= 20.0,
        "卡片标题高 {height:.1}px——它换行了，应该单行省略（`text_xs` 一行约 14–16px）"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 阅读窗口里没有「导入」：导入是材料库的动作，不是阅读的动作。
///
/// 两条断言缺一不可：
/// ① 阅读窗口的工具栏里没有导入按钮（`material-import` 已从 `pages/materials.rs` 删掉）；
/// ② 主窗口材料页的导入入口**还在**（`library-open-import`）——防止"顺手把别处的也删了"。
#[test]
fn the_reader_window_has_no_import_button() {
    let (mut cx, handle, dir) = ui("reader-no-import");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    // ① 主窗口材料页：导入入口在（正向对照，顺带证明 debug_bounds 这条路本身可用）。
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            view.page = WorkspacePage::Materials;
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("library-open-import").is_some(),
        "主窗口材料页的「导入…」不该被一起删掉"
    );

    // ② 阅读窗口：工具栏里三个动作还在，导入不在。
    let reader = handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
            view.reader_window.expect("阅读窗口要开起来")
        })
        .unwrap();
    paint(reader, &mut cx);
    paint(reader, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(reader.into(), &mut cx);
    assert!(
        visual.debug_bounds("reader-toolbar-outline").is_some(),
        "工具栏本身要在（正向对照）"
    );
    // 阅读窗口的工具栏**不包含**导入按钮：这条由下面的源码级断言守。
    let _ = std::fs::remove_dir_all(&dir);
}

/// 阅读窗口的工具栏里不该再有导入按钮。
///
/// **为什么读源码**：这是"某个按钮不该存在"的断言。`debug_bounds` 只认
/// `debug_selector`，而被删掉的按钮 id 是 `material-import`、从来没挂过 selector——
/// 拿它做断言恒为 `None`，按原形状把按钮加回去照样绿（这条踩过一次）。
/// 读源码这一步不管换成哪种写法把它加回来都会红。
///
/// 它守的是"删干净了"这个事实；"主窗口的导入入口还在"由
/// `the_reader_window_has_no_import_button` 守。
#[test]
fn the_reader_toolbar_source_has_no_import_button() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/app/pages/materials.rs");
    let src = std::fs::read_to_string(path).expect("读 pages/materials.rs");
    assert!(
        !src.contains("material-import"),
        "阅读窗口的工具栏里不该再有导入按钮（`material-import`）"
    );
}

/// 阅读窗口「关闭全部」/ 关掉最后一个页签 = **彻底关掉阅读窗口**。
///
/// 用户：「关闭全部应该是彻底关闭阅读器,关闭最后一个页签也是」。两个窗口共用页签栏之后，
/// 阅读窗口也能点「关闭全部」——而它没有「概览」可留，空窗口对谁都没用。
/// 这里量的是**窗口数**：关完之后 `cx.windows()` 少一个。
#[test]
fn closing_the_last_reader_tab_closes_the_reader_window() {
    let (mut cx, handle, dir) = ui("reader-close-last");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let windows_before = cx.update(|cx| cx.windows().len());

    // ① 点页签上的 ×（`close_tab_at`）：最后一个 → 关窗。
    let reader = handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
            view.reader_window.expect("阅读窗口要开起来")
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| cx.windows().len()),
        windows_before + 1,
        "阅读窗口开起来了"
    );

    reader
        .update(&mut cx, |view, window, cx| {
            view.close_tab_at(0, window, cx);
        })
        .unwrap();
    // 关掉的窗口不能再 `paint`（句柄已失效）：直接量窗口数。
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| cx.windows().len()),
        windows_before,
        "关掉最后一个页签＝关掉阅读窗口"
    );

    // ② 「关闭全部」（`⋯` 菜单）：同样关窗，而且不会留下一个空的阅读窗口。
    let reader = handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
            view.reader_window.expect("再开一次")
        })
        .unwrap();
    cx.run_until_parked();
    reader
        .update(&mut cx, |view, window, cx| {
            view.close_all_tabs(window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| cx.windows().len()),
        windows_before,
        "「关闭全部」＝关掉阅读窗口"
    );

    // ③ 主窗口的「关闭全部」不受影响：仍然只留「概览」，窗口不关。
    handle
        .update(&mut cx, |view, window, cx| {
            view.close_all_tabs(window, cx);
            assert!(
                view.tabs
                    .iter()
                    .any(|t| matches!(t.kind, TabKind::Overview)),
                "主窗口关空之后要留「概览」"
            );
        })
        .unwrap();
    assert_eq!(
        cx.update(|cx| cx.windows().len()),
        windows_before,
        "主窗口不该被关掉"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
