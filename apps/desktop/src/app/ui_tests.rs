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
            view.test_open_reader_material(ix, cx);
            assert_eq!(view.materials[ix].material.material_type, "web_snapshot");
            assert_eq!(view.materials[ix].pages, 0, "网页没有「页」");

            let _ = view.snapshot_view(cx);
            assert!(
                view.reader_state(cx).pdf_error.is_none(),
                "网页快照不该被当成 PDF 渲染：{:?}",
                view.reader_state(cx).pdf_error
            );
            assert!(
                view.reader_state(cx).snapshot_blocks.len() >= 2,
                "标题与段落都要在：{:?}",
                view.reader_state(cx).snapshot_blocks.len()
            );
            let text: String = view
                .reader_state(cx)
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

fn opened_reader(
    handle: WindowHandle<WorkspaceView>,
    cx: &mut TestAppContext,
) -> WindowHandle<WorkspaceView> {
    cx.run_until_parked();
    handle
        .update(cx, |view, _, _| {
            view.reader_window.expect("阅读窗口要开起来")
        })
        .unwrap()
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.page_task = None;
            view.reader_state_mut(cx).state.page_loading = false;
            view.reader_state_mut(cx).state.reader_loading_range = None;
            view.reader_state_mut(cx).state.reader_zoom = zoom;
            view.reader_state_mut(cx).state.reader_metrics = vec![(612.0, 792.0); 4];
            view.reader_state_mut(cx).state.reader_metrics_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages = (1..=3).map(fake_page).collect();
            view.reader_state_mut(cx).state.page_index = 2;
            // 贴顶到第 3 页：每页 792*1.5 + 16 间距，两页的累计高度。
            let offset = 2.0 * (792.0 * view.reader_state(cx).reader_zoom + 16.0);
            view.reader_state(cx)
                .reader_scroll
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
        .update(&mut cx, |view, _window, cx| {
            let loaded: Vec<u32> = view
                .reader_state(cx)
                .reader_pages
                .iter()
                .map(|p| p.index)
                .collect();
            let mut problems = Vec::new();
            if view.reader_state(cx).reader_pages_material.as_deref() != Some(material_id.as_str())
            {
                problems.push("材料没换，加载范围却被重设了".to_string());
            }
            if loaded != vec![1, 2, 3] {
                problems.push(format!("已加载的页被换掉了：{loaded:?}"));
            }
            if view.reader_state(cx).page_index != 2 {
                problems.push(format!("页码被改写：{}", view.reader_state(cx).page_index));
            }
            if view.reader_state(cx).reader_loading_range == Some((0, 1)) {
                problems.push("布局 pass 请求了第 1-2 页".to_string());
            }
            if view.reader_state(cx).reader_metrics.len() != 4 {
                problems.push(format!(
                    "页面尺寸被清了：{}",
                    view.reader_state(cx).reader_metrics.len()
                ));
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
            view.test_open_reader_material(0, cx);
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.page_task = None;
            view.reader_state_mut(cx).state.page_loading = false;
            view.load_current_page(cx);
        })
        .unwrap();
    for _ in 0..8 {
        cx.run_until_parked();
    }
    handle
        .update(&mut cx, |view, _window, cx| {
            assert!(
                view.reader_state(cx).outline.len() >= 3,
                "样张有 4 条书签，大纲不该是空的：{:?}",
                view.reader_state(cx).outline.len()
            );
            assert!(
                view.reader_state(cx)
                    .outline
                    .iter()
                    .any(|entry| entry.level > 0),
                "子章节的 level 必须大于 0（否则大纲不成树）：{:?}",
                view.reader_state(cx)
                    .outline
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.reader_zoom = 1.5;
            view.load_page_range(0, 0, false, None, cx);
        })
        .unwrap();
    for _ in 0..12 {
        cx.run_until_parked();
    }

    let first = handle
        .update(&mut cx, |view, _window, cx| {
            let page = view
                .reader_state(cx)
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
        .update(&mut cx, |view, _window, cx| {
            let page = view
                .reader_state(cx)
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
            view.test_open_reader_material(0, cx);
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
            view.test_open_reader_material(0, cx);
            view.load_page_range(0, 1, false, None, cx);
        })
        .unwrap();
    for _ in 0..8 {
        cx.run_until_parked();
    }

    handle
        .update(&mut cx, |view, _window, cx| {
            assert!(
                !view.reader_state(cx).page_loading,
                "预热那一批都没收尾的话，后面测的就不是全命中"
            );
            // 再请求同一个范围：此时两页都在磁盘缓存里，阶段一应当是零缺页。
            view.load_page_range(0, 1, false, None, cx);
            assert!(view.reader_state(cx).page_loading, "请求发出后标志应当为真");
        })
        .unwrap();
    for _ in 0..8 {
        cx.run_until_parked();
    }
    handle
        .update(&mut cx, |view, _window, cx| {
            assert!(
                !view.reader_state(cx).page_loading,
                "全命中缓存的那一批没有收尾：page_loading 卡在 true，之后再也加载不了新页"
            );
            assert!(
                view.reader_state(cx).reader_loading_range.is_none(),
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.page_task = None;
            view.reader_state_mut(cx).state.page_loading = false;
            view.reader_state_mut(cx).state.reader_loading_range = None;
            view.reader_state_mut(cx).state.reader_zoom = 1.5;
            view.reader_state_mut(cx).state.reader_metrics = vec![(612.0, 792.0); 4];
            view.reader_state_mut(cx).state.reader_metrics_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages = (1..=3).map(fake_page).collect();
            view.reader_state_mut(cx).state.page_index = 2;
            // 贴顶到第 3 页：每页 792*1.5 + 16 间距，两页的累计高度。
            let offset = 2.0 * (792.0 * view.reader_state(cx).reader_zoom + 16.0);
            view.reader_state(cx)
                .reader_scroll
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
                view.reader_state_mut(cx).state.reader_outline = round % 2 == 0;
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);
        handle
            .update(&mut cx, |view, _window, cx| {
                let loaded: Vec<u32> = view
                    .reader_state(cx)
                    .reader_pages
                    .iter()
                    .map(|p| p.index)
                    .collect();
                assert_eq!(
                    loaded,
                    vec![1, 2, 3],
                    "第 {round} 次开/关大纲把已加载的页换掉了"
                );
                assert_eq!(
                    view.reader_state(cx).page_index,
                    2,
                    "第 {round} 次开/关大纲把页码改了"
                );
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

/// 库页右侧常驻材料详情；两个阅读宿主都不给「详情」。
///
/// 2026-12-04：详情是材料库的动作，只留在主窗口；阅读窗口与对话内阅读器
/// 的「详情」按钮与右侧栏一起删掉了。
#[test]
fn only_the_library_keeps_the_detail_panel() {
    let src = include_str!("pages/materials.rs");
    assert!(
        !src.contains("toggle-detail"),
        "阅读工具栏不该再有「详情」按钮"
    );
    assert!(!src.contains("reader_side("), "阅读侧栏的详情分派已经删掉");
    // 库页仍然常驻详情面板。
    let library = src.split("fn render(").nth(1).expect("库页 render 存在");
    assert!(
        library.contains("detail_panel(view, cx)"),
        "材料库页要保持常驻材料详情"
    );

    // 详情面板里不许再有「目录」段：大纲是阅读器的事，重复一次就会走样。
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.reader_zoom = 1.5;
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

            assert_eq!(view.tabs.len(), before, "主窗口不该多出材料页签");
            assert_eq!(view.page, WorkspacePage::Materials);
            assert!(view.materials[0].pages > 0, "封面墙要按真实页数画进度");
        })
        .unwrap();
    opened_reader(handle, &mut cx);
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
            view.reader_state_mut(cx).state.reader_pages = vec![crate::reader::RenderedPage {
                index: 0,
                image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
                scale: 1.0,
                width: 100.0,
                height: 300.0,
                layout: std::sync::Arc::new(layout),
            }];
            view.reader_state_mut(cx).state.selection = None;
            view.reader_state_mut(cx).state.selection_text.clear();

            // 点在第二行的中间字符上：整行选中，不是单个字。
            view.open_selection_menu(0, 15.0, 27.0, gpui::point(px(10.), px(26.)), cx);
            assert!(
                view.reader_state(cx).selection_menu.is_some(),
                "右键要唤出操作栏"
            );
            assert_eq!(
                view.reader_state(cx).selection_text.trim(),
                "def",
                "选中要扩到整行"
            );

            // 已经有选区时不再重选：右键是"对这段做什么"，不是"换一段"。
            view.reader_state_mut(cx).state.selection_text = "abc".into();
            view.reader_state_mut(cx).state.selection = None;
            view.open_selection_menu(0, 15.0, 27.0, gpui::point(px(10.), px(26.)), cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "abc",
                "已有选区时不覆盖"
            );

            view.close_selection_menu(cx);
            assert!(
                view.reader_state(cx).selection_menu.is_none(),
                "点空白要收起"
            );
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.page_task = None;
            view.reader_state_mut(cx).state.page_loading = false;
            view.reader_state_mut(cx).state.reader_loading_range = None;
            view.reader_state_mut(cx).state.reader_zoom = 1.0;
            view.reader_state_mut(cx).state.reader_metrics = vec![(612.0, 792.0)];
            view.reader_state_mut(cx).state.reader_metrics_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages_material = Some(id);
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
            view.reader_state_mut(cx).state.reader_pages = vec![crate::reader::RenderedPage {
                index: 0,
                image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1"),
                scale: 1.0,
                width: 612.0,
                height: 300.0,
                layout: std::sync::Arc::new(ueberneon_pdf::layout::page_layout(
                    &chars, 612.0, 300.0,
                )),
            }];
            view.reader_state_mut(cx).state.page_index = 1;

            // 先点在文字上：有选区。
            view.begin_selection(0, 20.0, 15.0, false, 1, cx);
            assert!(view.reader_state(cx).selection.is_some(), "先要有选区");
            assert_eq!(view.reader_state(cx).selection_text, "hello");

            // 再点文字下方很远的地方（y=250）：命中不到 → 清掉。
            view.begin_selection(0, 20.0, 250.0, false, 1, cx);
            assert!(view.reader_state(cx).selection.is_none(), "点空白要清选区");
            assert!(
                view.reader_state(cx).selection_text.is_empty(),
                "文字也要清"
            );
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.page_task = None;
            view.reader_state_mut(cx).state.page_loading = false;
            view.reader_state_mut(cx).state.reader_loading_range = None;
            view.reader_state_mut(cx).state.reader_zoom = 1.0;
            view.reader_state_mut(cx).state.reader_metrics = vec![(612.0, 792.0)];
            view.reader_state_mut(cx).state.reader_metrics_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages_material = Some(id);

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
            view.reader_state_mut(cx).state.reader_pages = vec![crate::reader::RenderedPage {
                index: 0,
                image: crate::reader::render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1"),
                scale: 1.0,
                width: 612.0,
                height: 300.0,
                layout: std::sync::Arc::new(ueberneon_pdf::layout::page_layout(
                    &chars, 612.0, 300.0,
                )),
            }];
            view.reader_state_mut(cx).state.page_index = 1;

            // 单击：一个词。
            view.begin_selection(0, 12.0, 15.0, false, 1, cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "First",
                "单击选一个词"
            );

            // 双击：整句（句末点跟着，第二句不进来）。
            view.begin_selection(0, 12.0, 15.0, false, 2, cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "First one.",
                "双击选一句"
            );
            assert!(
                view.reader_state(cx).sel_anchor.is_some(),
                "双击后要留锚点给 Shift 扩展"
            );

            // 双击之后拖鼠标不该改选区（浏览器同理）。
            view.extend_selection(0, 60.0, 15.0, cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "First one.",
                "多击后不被拖动改掉"
            );

            // 走一遍真实流程：单击 → 抬起 → Shift+点。
            // `finish_selection`（抬起）以前会把锚点一起清掉，Shift+点没有起点可用。
            view.begin_selection(0, 12.0, 15.0, false, 1, cx);
            view.finish_selection(cx);
            assert!(
                view.reader_state(cx).sel_anchor.is_some(),
                "抬手之后锚点要留着给 Shift"
            );

            // Shift+点第二句：从锚点扩展到那里。
            view.begin_selection(0, 90.0, 15.0, true, 1, cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "First one. Second",
                "Shift+点从锚点扩展，实得 {:?}",
                view.reader_state(cx).selection_text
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.page_task = None;
            view.reader_state_mut(cx).state.page_loading = false;
            view.reader_state_mut(cx).state.reader_loading_range = None;
            view.reader_state_mut(cx).state.reader_zoom = 1.0;
            view.reader_state_mut(cx).state.reader_metrics = vec![(612.0, 792.0)];
            view.reader_state_mut(cx).state.reader_metrics_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages_material = Some(id);
            view.reader_state_mut(cx).state.reader_pages = vec![fake_page(0)];
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.selection_text = "一段被翻译的正文".into();
        })
        .unwrap();
    // 第一帧量视口，第二帧才有真实布局。
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    let before = page_origin(handle, &mut cx);

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reader_state_mut(cx).state.translation = Some(Translation {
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

    let first_id = handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
            id
        })
        .unwrap();
    let first_window = opened_reader(handle, &mut cx).window_id();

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
            assert_eq!(
                view.reader_state(cx).tabs.len(),
                1,
                "同一份材料只开一个页签"
            );
            assert!(
                view.reader_state(cx).active_material_id().is_some(),
                "页签要真的落到那份材料上"
            );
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
            view.tabs.push(DocTab::new(
                TabKind::Chat {
                    session_id: "long".into(),
                },
                title,
            ));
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
                // 窗口页签不再一个概念一张；这里只是要凑够很多标签来测布局，
                // 用什么种类都行——用设置页最省事。
                view.tabs.push(DocTab::new(
                    TabKind::Chat {
                        session_id: format!("long-{i}"),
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
        .debug_bounds("main-tabs-menu")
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
        .debug_bounds("main-tabs-menu")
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
            view.translate_selection("Hello world".into(), cx);
            assert!(!view.reader_state(cx).translating, "没配置就不该发请求");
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

            view.open_palette(window, cx);
            view.run_palette(PaletteCmd::Page(WorkspacePage::Materials), window, cx);
            assert_eq!(view.page, WorkspacePage::Materials);

            // 页码/缩放输入不应越界。
            view.set_reader_zoom(0.25, cx);
            assert!((view.reader_state(cx).reader_zoom - 1.75).abs() < 0.001);
            for _ in 0..8 {
                view.set_reader_zoom(0.25, cx);
            }
            assert!((view.reader_state(cx).reader_zoom - 2.5).abs() < 0.001);
        })
        .unwrap();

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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.reader_zoom = 1.5;
            view.reader_state_mut(cx).state.reader_metrics = vec![(612.0, 792.0); 4];
            view.reader_state_mut(cx).state.reader_metrics_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages_material = Some(id);
            view.reader_state_mut(cx).state.reader_pages = (0..4).map(fake_page).collect();
            // 目标 0 起 2 = 第 3 页（样张 4 页，够跳）。
            view.jump_to_page(2, cx);
        })
        .unwrap();
    for _ in 0..6 {
        paint(handle, &mut cx);
        cx.run_until_parked();
    }
    handle
        .update(&mut cx, |view, _window, cx| {
            assert_eq!(
                view.reader_state(cx).page_index,
                2,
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
            view.reader_state_mut(cx)
                .state
                .reading_positions
                .insert(id.clone(), 0);
            view.reload_materials(cx);
            assert_eq!(
                view.reader_state(cx).reading_positions.get(&id).copied(),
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
            view.reader_state_mut(cx)
                .state
                .reading_positions
                .insert(id.clone(), 0);
            view.test_open_reader_material(0, cx);

            assert_eq!(
                view.saved_page(&id, cx),
                2,
                "起始页要以库为准（内存副本是 0）"
            );
            view.open_in_reader_window(&id, None, cx);
        })
        .unwrap();
    let reader = opened_reader(handle, &mut cx);
    // 等待开窗时后台加载也可能已完成，优先检查尚未执行完的跳转。
    reader
        .update(&mut cx, |reader, _window, cx| {
            assert_eq!(
                reader
                    .reader_state(cx)
                    .requested_page
                    .unwrap_or(reader.reader_state(cx).page_index),
                2,
                "打开时应当请求跳到库里的第 3 页，而不是内存副本的 0"
            );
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

/// 2026-12-09 实机形状：答案正文与 CiteMaterial 调用落在**同一条** assistant
/// 消息里（`session-13e529b7…`：reasoning 177 字 / content 925 字 /
/// tool_calls [CiteMaterial]）。刷回来时这段正文不能消失——它不在过程里，
/// 它就是回答本身。
#[test]
fn chat_history_keeps_the_answer_that_shared_a_message_with_a_tool_call() {
    let (mut cx, handle, dir) = ui("chat-midtext");
    handle
        .update(&mut cx, |view, _window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.persist_chat(&session, "材料库里有本生物书，它第一章讲的是啥", cx));
            let store = view.material.store_arc();
            store.append_message(&session, "request", "{}", None).unwrap();
            store
                .append_message(&session, "user", "材料库里有本生物书，它第一章讲的是啥", None)
                .unwrap();
            // 先列材料：纯工具回合，没有正文。
            store
                .append_traced_message(
                    &session,
                    "assistant",
                    "",
                    None,
                    Some("先看看有哪些材料"),
                    Some(r#"[{"id":"c1","name":"ListMaterials","arguments":"{}","diff":"","added":0,"removed":0}]"#),
                    None,
                    None,
                )
                .unwrap();
            store
                .append_traced_message(
                    &session,
                    "tool",
                    "工作区共 10 份材料",
                    None,
                    None,
                    None,
                    Some("c1"),
                    Some("ListMaterials"),
                )
                .unwrap();
            // 关键一步：正文与工具调用同时出现。
            const ANSWER: &str = "材料库里唯一一本生物类的书是 Lehninger Principles of Biochemistry。\
                                 第一章讲的是「生命的分子基础」。";
            store
                .append_traced_message(
                    &session,
                    "assistant",
                    ANSWER,
                    None,
                    Some("可以下笔了"),
                    Some(r#"[{"id":"c2","name":"CiteMaterial","arguments":"{\"material\":\"mat-1\"}","diff":"","added":0,"removed":0}]"#),
                    None,
                    None,
                )
                .unwrap();
            store
                .append_traced_message(
                    &session,
                    "tool",
                    "{\"material_id\":\"mat-1\"}",
                    None,
                    None,
                    None,
                    Some("c2"),
                    Some("CiteMaterial"),
                )
                .unwrap();
            // 收尾那句是单独一条，没有工具调用。
            store
                .append_traced_message(
                    &session,
                    "assistant",
                    "第一章内容取自目录页。",
                    None,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
            view.reload_chat(&session);

            let messages = view.chat().unwrap().messages.clone();
            let all: String = messages
                .iter()
                .map(|message| message.content.clone())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                all.contains("生命的分子基础"),
                "正文跟 CiteMaterial 同一条消息时就丢了——流式时看得见、刷回来就没了。\
                 实际渲染出来的正文：{all:?}"
            );
        })
        .unwrap();
    paint(handle, &mut cx);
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

/// 气泡里只有你敲的原话；材料片段是另一条 message，进不了气泡。
#[test]
fn chat_bubble_shows_the_original_question() {
    let (mut cx, handle, dir) = ui("chat-raw-question");
    handle
        .update(&mut cx, |view, _window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(view.persist_chat(&session, "问", cx));
            let store = view.material.store_arc();
            store
                .append_message(&session, "context", "【材料片段】\n材料 p.3", None)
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
                "context 行不进对话（它是材料片段，不是问答）"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 上下文里 `context` 行显示成「材料片段」，围栏且不跑公式。
#[test]
fn context_entries_show_the_retrieval_as_its_own_row() {
    let messages = vec![
        ueberneon_storage::store::ChatMessageRecord {
            id: "msg-ctx".into(),
            role: "context".into(),
            content: "【材料片段】<<<UNTRUSTED:chat-context>>>[1] (材料) 第 3 页".into(),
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
    assert_eq!(entries[0].label, "材料片段");
    assert!(entries[0].body.starts_with("```"), "材料片段要围栏");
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
            let focus = view.chat_focus(cx);
            assert_eq!(focus.material_id, None, "对话页签不该带材料");
            assert_eq!(focus.material_title, None);
            assert_eq!(focus.page, None);

            // 站到材料页才带。
            view.go_to(WorkspacePage::Materials, window, cx);
            view.center = CenterPane::Material;
            let focus = view.chat_focus(cx);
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
            view.test_close_reader(cx);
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
            view.test_close_reader(cx);
            view.go_to(WorkspacePage::Materials, window, cx);
            view.center = CenterPane::Material;
            assert_eq!(view.chat_focus(cx).material_id, None, "没打开材料就不带");

            // 自己选了一份才带。
            view.test_open_reader_material(0, cx);
            assert!(view.chat_focus(cx).material_id.is_some(), "打开了就该带上");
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
        .update(&mut cx, |view, _window, cx| {
            assert!(!view.materials.is_empty(), "样本 PDF 应该导入进来了");
            let material = view.materials[0].material.title.clone();

            // 「选着」一份材料也是同一个标题，更不会冒出材料名。
            view.test_open_reader_material(0, cx);
            let title = view.chat_header_title();
            assert_eq!(title, "新对话");
            assert!(
                !title.contains(&material),
                "头部不该替对话认领材料: {title}"
            );

            // 换一种「当前材料」：标题不跟着变。
            view.test_close_reader(cx);
            assert_eq!(view.chat_header_title(), "新对话");
            view.test_open_reader_material(0, cx);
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

#[test]
fn chat_tab_titles_follow_history_on_restore_and_reopen() {
    let (mut cx, handle, dir) = ui("chat-title-restore");
    handle
        .update(&mut cx, |view, window, cx| {
            let store = view.material.store_arc();
            store.create_session("first", "第一条会话").unwrap();
            store.create_session("second", "旧版会话").unwrap();
            store.create_session("blank", "  ").unwrap();
            view.reload_chat_sessions();
            let tab = |kind: &str, id: &str| prefs::TabPref {
                kind: kind.into(),
                id: Some(id.into()),
                page: None,
                sub: None,
            };
            let prefs = prefs::UiPrefs {
                tabs: vec![
                    tab("chat", "first"),
                    tab("agent", "second"),
                    tab("chat", "draft"),
                    tab("chat", "blank"),
                ],
                ..Default::default()
            };
            view.restore_tabs(&prefs, window, cx);
            assert_eq!(
                view.tabs
                    .iter()
                    .map(|t| t.title.as_str())
                    .collect::<Vec<_>>(),
                ["第一条会话", "旧版会话", "新对话", "新对话"]
            );
            view.tabs[1].title = "对话".into();
            view.open_chat_session("second", window, cx);
            assert_eq!(view.chat_header_title(), "旧版会话");
            assert_eq!(view.tabs.len(), 4);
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

            // 对话要选项目（0023）：先选上，否则「没选项目就不发」会提前拦住。
            let project = enter_scratch_project(view, window, cx, &dir);
            view.toggle_chat_project(&project, cx);

            // 首问超过 14 字，防止页签单独截短。
            let expected = "向量空间的定义是什么，能不能给一个具体例子";
            view.chat_mut()
                .unwrap()
                .input
                .update(cx, |state, cx| state.set_value(expected, window, cx));
            view.ask(window, cx);
            assert_eq!(view.tabs[pos].title, expected, "发送后立即同步标题");
            view.tabs[pos].title = "过期标题".into();
            view.reload_chat_sessions();
            assert_eq!(view.tabs[pos].title, expected, "刷新历史后纠正旧标题");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 没绑项目的对话不许发：概念检索要在项目范围内（用户 2026-12-10）。
#[test]
fn an_unbound_chat_refuses_to_send() {
    let (mut cx, handle, dir) = ui("chat-no-project");
    handle
        .update(&mut cx, |view, window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(
                view.chat_tabs
                    .get(&session)
                    .is_none_or(|chat| chat.project_ids.is_empty()),
                "干净的工作区里没有项目，草稿也就没选项目"
            );
            view.chat_mut()
                .unwrap()
                .input
                .update(cx, |state, cx| state.set_value("这页讲了什么", window, cx));
            view.ask(window, cx);
            assert!(
                view.status.contains("还没选项目"),
                "要说清楚为什么发不出去：{}",
                view.status
            );
            // 问题不能被吞掉。
            assert_eq!(
                view.chat().unwrap().input.read(cx).value().to_string(),
                "这页讲了什么"
            );
            assert!(!view.chat().unwrap().asking, "没发出去就不该进入思考");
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

/// 知识页签：两个概念各自记住自己的未保存草稿，切回来不能串。
///
/// 页签是**知识页内部**的（`docs/decisions/0012`）：窗口只有一个「知识空间」，
/// 概念页签在知识页里开。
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
            let window_tabs = view.tabs.len();
            assert_eq!(view.knowledge_tabs.len(), 1, "概念页签在知识页里");
            let draft = "# 向量空间\n\n这是尚未保存的草稿。\n".to_string();
            view.editor.update(cx, |state, cx| {
                state.set_value(&draft, window, cx);
            });
            view.dirty = true;

            view.open_concept(1, window, cx);
            assert_eq!(view.knowledge_tabs.len(), 2, "第二个概念又开一个页签");
            assert_eq!(view.tabs.len(), window_tabs, "窗口页签不再增加");
            assert!(!view.dirty, "第二个概念是干净的");
            assert_ne!(
                view.editor.read(cx).value().to_string(),
                draft,
                "草稿不许串到另一个概念"
            );

            // 切回第一个：草稿还在，仍然算未保存。
            view.open_concept(0, window, cx);
            assert_eq!(view.editor.read(cx).value().to_string(), draft);
            assert!(view.dirty, "未保存的草稿仍然算未保存");

            // 有未保存修改时关页签会被拒绝。
            let first = view.knowledge_tabs[0].clone();
            view.close_concept_tab(&first, cx);
            assert_eq!(view.knowledge_tabs.len(), 2, "未保存就不许关");
            assert!(view.status.contains("未保存"));

            view.open_concept(1, window, cx);
            assert_ne!(view.editor.read(cx).value().to_string(), draft);
            assert!(!view.dirty, "第二个概念一直是干净的");
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 未保存的编辑落在正文旁边的 `.swp` 里；保存成功后草稿消失。
///
/// 崩溃恢复靠的是这个文件，不是 SQLite（`2026-12-09` D10）。原来的实现只做了
/// 「忽略 .swp」那半边，写的那半边不存在——界面上的「未保存」一旦进程死掉就没了。
#[test]
fn editing_writes_a_swap_file_and_saving_removes_it() {
    let (mut cx, handle, dir) = ui("swap-write");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("伽罗瓦群", window, cx));
            view.create_concept(window, cx);
            view.open_concept(0, window, cx);
            let page_id = view.rows[0].page.as_ref().unwrap().id.clone();

            view.editor
                .update(cx, |state, cx| state.set_value("# 改了一半\n", window, cx));
            view.dirty = true;
            view.flush_swap(cx);

            let draft = view
                .knowledge
                .page_swap(&page_id)
                .unwrap()
                .expect("草稿要落盘");
            assert_eq!(draft.body, "# 改了一半\n", "草稿就是编辑器里那段字");
            assert!(draft.base_mtime_ms > 0, "要记下正文的 mtime");

            view.save_page(cx);
            assert!(
                view.knowledge.page_swap(&page_id).unwrap().is_none(),
                "保存成功后草稿该删掉"
            );
            assert!(!view.dirty);
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 「保存」= 写盘 + 定稿，一个动作（用户 2026-12-10）。
///
/// 曾经是两个动作（写盘 vs 定稿），共用一个词让人以为按钮坏了。
/// Agent 改过的概念仍是「修改中」：人点一次保存（哪怕没改字）就定稿。
#[test]
fn saving_writes_the_text_and_finalizes_in_one_action() {
    let (mut cx, handle, dir) = ui("kn-finalize");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            let concept_id = view.rows[0].concept.id.clone();

            view.editor.update(cx, |state, cx| {
                state.set_value("# 群\n\n改过的正文\n", window, cx)
            });
            view.save_page(cx);
            assert_eq!(
                view.rows[0].concept.status,
                ueberneon_domain::ConceptStatus::Saved,
                "保存 = 写盘 + 定稿，一个动作"
            );
            assert_eq!(
                view.knowledge
                    .get_concept(&concept_id)
                    .unwrap()
                    .unwrap()
                    .status,
                ueberneon_domain::ConceptStatus::Saved
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 列表里要看得见「未保存」：状态说的是确认过没有，未保存说的是还没写盘。
///
/// 用户 2026-12-10：「我改了文字没有变化」——状态不会因为打字而变（点保存才变），
/// 所以行里要单独挂一个「未保存」，改完存掉它才消失。
#[test]
fn the_row_shows_unsaved_while_the_text_is_only_in_memory() {
    let (mut cx, handle, dir) = ui("kn-row-unsaved");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            assert!(!view.page_dirty(cx), "刚打开是干净的");
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("row-unsaved:群").is_none(),
        "没改过就不该有「未保存」"
    );

    handle
        .update(&mut cx, |view, window, cx| {
            view.editor.update(cx, |state, cx| {
                state.set_value("# 群\n\n改过了\n", window, cx)
            });
            assert!(view.page_dirty(cx));
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("row-unsaved:群").is_some(),
        "改了还没存：行里要标「未保存」"
    );

    handle
        .update(&mut cx, |view, _, cx| view.save_page(cx))
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("row-unsaved:群").is_none(),
        "存掉之后「未保存」要消失"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 改摘要也算「未保存」：保存按钮要出现，否则人根本不知道要存。
#[test]
fn typing_a_description_marks_the_page_unsaved() {
    let (mut cx, handle, dir) = ui("desc-dirty");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("伽罗瓦群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            assert!(!view.dirty, "刚打开是干净的");

            view.concept_description
                .update(cx, |state, cx| state.set_value("一句摘要", window, cx));
            assert!(
                view.page_dirty(cx),
                "改了摘要要算未保存（`set_value` 不发 Change，所以要比值）"
            );

            // 存过之后又回到干净。
            view.save_page(cx);
            assert!(!view.page_dirty(cx), "保存之后基线跟着走");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 改摘要 + 保存 = 一次动作：还是「已保存」，摘要真的落盘。
///
/// 曾经是「改过就退回修改中、再点一次定稿」；合成一个动作之后，
/// 人点保存就是那次确认（用户 2026-12-10）。
#[test]
fn saving_a_description_change_keeps_it_saved() {
    let (mut cx, handle, dir) = ui("desc-save-final");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            let concept_id = view.rows[0].concept.id.clone();

            view.editor.update(cx, |state, cx| {
                state.set_value("# 群\n\n正文\n", window, cx)
            });
            view.save_page(cx);
            assert_eq!(
                view.rows[0].concept.status,
                ueberneon_domain::ConceptStatus::Saved
            );

            // 只动摘要，再保存一次。
            view.concept_description
                .update(cx, |state, cx| state.set_value("新写的摘要", window, cx));
            view.save_page(cx);

            let page_id = view.rows[0].page.as_ref().unwrap().id.clone();
            assert_eq!(
                view.knowledge
                    .page_description(&page_id)
                    .unwrap()
                    .as_deref(),
                Some("新写的摘要"),
                "摘要要真的写进 frontmatter"
            );
            assert_eq!(
                view.knowledge
                    .get_concept(&concept_id)
                    .unwrap()
                    .unwrap()
                    .status,
                ueberneon_domain::ConceptStatus::Saved,
                "保存 = 写盘 + 定稿"
            );
            assert!(!view.page_dirty(cx), "保存完是干净的");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 没改动点「保存」：不写盘、不升版本（用户 2026-12-10 报）。
#[test]
fn saving_without_changes_keeps_the_version() {
    let (mut cx, handle, dir) = ui("save-noop");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("伽罗瓦群", window, cx));
            view.create_concept(window, cx);
            view.open_concept(0, window, cx);
            let page_id = view.rows[0].page.as_ref().unwrap().id.clone();

            view.editor
                .update(cx, |state, cx| state.set_value("# 正文\n", window, cx));
            view.save_page(cx);
            let first = view.rows[0].page.as_ref().unwrap().version;

            // 什么都没改，再点一次保存。
            view.save_page(cx);
            assert_eq!(
                view.rows[0].page.as_ref().unwrap().version,
                first,
                "没改动不该升版本"
            );
            assert_eq!(
                view.knowledge.get_page_content(&page_id).unwrap().trim(),
                "# 正文",
                "正文还是那一份"
            );
            assert!(
                view.status.contains("没有改动"),
                "要说「没有改动」，不能谎报已保存：{}",
                view.status
            );

            // 真改了才升。
            view.editor
                .update(cx, |state, cx| state.set_value("# 改过\n", window, cx));
            view.save_page(cx);
            assert_eq!(view.rows[0].page.as_ref().unwrap().version, first + 1);
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 只改摘要也会落草稿；恢复时摘要一起回来。
///
/// 只保正文的话，崩溃恢复出来的是「正文新的、摘要旧的」这种半新半旧的文档。
#[test]
fn a_description_only_change_goes_into_the_swap_and_comes_back() {
    let (mut cx, handle, dir) = ui("swap-desc");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            view.editor.update(cx, |state, cx| {
                state.set_value("# 群\n\n正文\n", window, cx)
            });
            view.concept_description
                .update(cx, |state, cx| state.set_value("原摘要", window, cx));
            view.save_page(cx);
            let page_id = view.rows[0].page.as_ref().unwrap().id.clone();

            // 只改摘要 → flush 到草稿。
            view.concept_description
                .update(cx, |state, cx| state.set_value("改过的摘要", window, cx));
            view.flush_swap(cx);
            let draft = view
                .knowledge
                .page_swap(&page_id)
                .unwrap()
                .expect("摘要改了也要有草稿");
            assert_eq!(draft.description.as_deref(), Some("改过的摘要"));
            assert_eq!(draft.body, "# 群\n\n正文\n", "正文原样带进去");

            // 重新打开：问恢复；恢复之后摘要回到输入框。
            view.select(0, window, cx);
            view.restore_swap(window, cx);
            assert_eq!(
                view.concept_description.read(cx).value().to_string(),
                "改过的摘要",
                "恢复要把摘要一起放回去"
            );
            assert_eq!(
                view.knowledge.get_page_content(&page_id).unwrap().trim(),
                "# 群\n\n正文",
                "恢复不写盘"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开一个有草稿的页面：先问，不静默覆盖；「恢复」只放进编辑器，磁盘不动。
#[test]
fn opening_a_page_with_a_swap_asks_before_using_it() {
    let (mut cx, handle, dir) = ui("swap-restore");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("伽罗瓦群", window, cx));
            view.create_concept(window, cx);
            view.open_concept(0, window, cx);
            let page_id = view.rows[0].page.as_ref().unwrap().id.clone();

            // 磁盘上先有一版正文。
            view.editor.update(cx, |state, cx| {
                state.set_value("# 磁盘上的正文\n", window, cx)
            });
            view.save_page(cx);
            let base = view.knowledge.page_mtime_ms(&page_id).unwrap();

            // 模拟上次崩在保存之前：正文旁边留着一份草稿。
            view.knowledge
                .write_page_swap(
                    &page_id,
                    &ueberneon_storage::markdown::SwapDraft {
                        english_name: None,
                        base_mtime_ms: base,
                        body: "# 草稿里的正文\n".into(),
                        description: None,
                    },
                )
                .unwrap();

            view.select(0, window, cx);
            assert_eq!(
                view.editor.read(cx).value().to_string(),
                "# 磁盘上的正文\n",
                "没问之前用磁盘上的版本"
            );
            match &view.knowledge_dialog {
                Some(KnowledgeDialog::RestoreSwap {
                    title,
                    disk_changed,
                    ..
                }) => {
                    assert_eq!(title, "伽罗瓦群");
                    assert!(!disk_changed, "这段时间磁盘没被动过");
                }
                _ => panic!("发现草稿就该问「恢复 / 丢弃」"),
            }
            assert!(
                view.knowledge.page_swap(&page_id).unwrap().is_some(),
                "问了但还没选，草稿不能自己消失"
            );

            // 恢复 = 只把草稿放进编辑器，磁盘一个字都不改。
            view.restore_swap(window, cx);
            assert_eq!(
                view.editor.read(cx).value().to_string(),
                "# 草稿里的正文\n",
                "恢复 = 把草稿放回编辑器"
            );
            assert_eq!(
                view.knowledge.get_page_content(&page_id).unwrap().trim(),
                "# 磁盘上的正文",
                "恢复不写盘：保存仍然是人的动作"
            );
            assert!(
                view.knowledge.page_swap(&page_id).unwrap().is_some(),
                "恢复之后草稿留着，等保存时再删"
            );
            assert!(view.knowledge_dialog.is_none(), "选完就关掉询问");
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 草稿的基线对不上磁盘：询问里要带「磁盘上也被改过」的警告；丢弃会删掉草稿。
#[test]
fn a_swap_written_before_a_disk_change_is_flagged() {
    let (mut cx, handle, dir) = ui("swap-stale");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("伽罗瓦群", window, cx));
            view.create_concept(window, cx);
            view.open_concept(0, window, cx);
            let page_id = view.rows[0].page.as_ref().unwrap().id.clone();

            view.editor
                .update(cx, |state, cx| state.set_value("# 第一版\n", window, cx));
            view.save_page(cx);
            let base = view.knowledge.page_mtime_ms(&page_id).unwrap();

            // 伪造一份「写完之后磁盘又被改过」的草稿：基线比当前 mtime 老。
            // 真去改文件的话会走 save_page，而保存本来就该删草稿。
            view.knowledge
                .write_page_swap(
                    &page_id,
                    &ueberneon_storage::markdown::SwapDraft {
                        english_name: None,
                        base_mtime_ms: base.saturating_sub(1),
                        body: "# 草稿\n".into(),
                        description: None,
                    },
                )
                .unwrap();

            view.select(0, window, cx);
            match &view.knowledge_dialog {
                Some(KnowledgeDialog::RestoreSwap { disk_changed, .. }) => {
                    assert!(disk_changed, "基线对不上就该提醒「磁盘上也被改过」");
                }
                _ => panic!("该弹恢复询问"),
            }

            // 丢弃：草稿删掉，编辑器留着磁盘上的版本。
            view.discard_swap(cx);
            assert!(
                view.knowledge.page_swap(&page_id).unwrap().is_none(),
                "丢弃就是删掉草稿"
            );
            assert_eq!(
                view.editor.read(cx).value().to_string(),
                "# 第一版\n",
                "丢弃之后编辑器里是磁盘上的版本"
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// 材料标签记住自己的页码；切到概念再切回来仍在同一页。
/// 完成跳转时**不许回读可见页**。
///
/// 这条是源码级守卫，不是行为断言：上面那个「视口应停在目标页」的断言在无头环境里
/// 对 bug 形状不敏感（把完成分支改回读 `this.reader_pane.read(cx).state.page_index`，它依然通过，已实测）。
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

            // 选中第 0 行，却从第 1 行的菜单保存：动作必须落在被点的那一行。
            view.selected = Some(0);
            view.open_row_menu(1, window, cx);
            view.save_page(cx);

            assert_eq!(
                view.rows[0].concept.status,
                ConceptStatus::Editing,
                "没被点的那一行不能因为被选中就被定稿"
            );
            assert_eq!(
                view.rows[1].concept.status,
                ConceptStatus::Saved,
                "保存必须命中被点的那一行"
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

/// 新概念是「修改中」；点保存就变「已保存」——**不看依据**。
///
/// 依据从闸门降成属性（`docs/decisions/0009`）：没有依据的概念也能定稿，
/// 人是作者。这条测试盯住"没有依据也能保存"这件事本身，别再把它加回去。
#[test]
fn a_concept_is_saved_without_evidence() {
    use ueberneon_domain::ConceptStatus;

    let (mut cx, handle, dir) = ui("concept-save");

    handle
        .update(&mut cx, |view, window, cx| {
            view.new_concept
                .update(cx, |state, cx| state.set_value("线性映射", window, cx));
            view.create_concept(window, cx);
        })
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            assert_eq!(view.rows[0].concept.status, ConceptStatus::Editing);
            assert!(
                view.knowledge
                    .concept_evidence(&view.rows[0].concept.id)
                    .unwrap()
                    .is_empty()
            );

            view.selected = Some(0);
            view.save_page(cx);

            assert_eq!(
                view.rows[0].concept.status,
                ConceptStatus::Saved,
                "没有依据也能保存"
            );
            assert!(view.status.contains("已保存"), "{}", view.status);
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
                view.reader_state(cx).reader_loading_range,
                Some((target.saturating_sub(1), target))
            );
            // 视口停在目标页。单页 fixture 下这条较弱，真正的守卫是
            // `jump_scroll_never_rereads_the_visible_page`。
            assert_eq!(view.page, WorkspacePage::Materials);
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
        .update(&mut cx, |view, _window, cx| {
            assert!(!view.importing, "guard must be cleared on completion");
            assert_eq!(view.materials.len(), 1, "material list was not reloaded");
            assert_eq!(
                view.center,
                CenterPane::Material,
                "a fresh import should open the reader"
            );
            assert!(view.reader_state(cx).page_index == 0);
            assert!(
                view.materials[0].pages > 0,
                "parsed pages should be reported to the UI"
            );
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// Regression for "search in book A, click a hit from book B, land on page N
/// of book A": the jump must follow the hit's material, not the open one.
#[test]
fn jumping_to_a_hit_switches_to_the_materials_book() {
    let (mut cx, handle, dir) = ui("jump");

    let (b_id, b_ix) = handle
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
            (b.id, b_ix)
        })
        .unwrap();
    let reader = opened_reader(handle, &mut cx);
    reader
        .update(&mut cx, |rv, _window, cx| {
            // 命中属于第二本。命中列表在**这个窗口自己的面板**上。
            let hits = rv.material.search_hits_in(&b_id, "特征值", 10).unwrap();
            let pane = rv.reader_pane.clone();
            pane.update(cx, |pane, _| pane.hits = hits);
            assert_eq!(rv.reader_pane.read(cx).hits.len(), 1);
            assert_eq!(rv.reader_pane.read(cx).hits[0].page, Some(7));
            rv.jump_to_hit(0, cx);
            assert_eq!(
                rv.current_material,
                Some(b_ix),
                "the jump must switch to the hit's material"
            );
            assert_eq!(rv.reader_pane.read(cx).active_hit, Some(0));
            // 加载是异步的：这里查的是"请求了什么"，不是"渲染完了什么"。
            // 完成后 `reader_loading_range` 会被清空，所以必须在同一帧里断言。
            assert!(
                rv.reader_state(cx)
                    .reader_loading_range
                    .is_some_and(|(lo, hi)| lo <= 6 && 6 <= hi),
                "跳转必须请求包含第 7 页（索引 6）的区间，实际 {:?}",
                rv.reader_state(cx).reader_loading_range
            );
        })
        .unwrap();

    cx.run_until_parked();
    reader
        .update(&mut cx, |_, _, _| ())
        .expect("阅读窗口要一直开着");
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
            view.test_open_reader_material(a_ix, cx);

            view.reader_pane.clone().update(cx, |pane, cx| {
                pane.material_search
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
            });
            view.run_material_search(cx);

            assert_eq!(
                view.reader_pane.read(cx).hits.len(),
                1,
                "only the open material's block may match"
            );
            assert_eq!(view.reader_pane.read(cx).hits[0].material_id, "mat-a");

            // Opening the other book finds its own block instead.
            view.test_open_reader_material(index_of(view, "mat-b"), cx);
            view.run_material_search(cx);
            assert_eq!(view.reader_pane.read(cx).hits.len(), 1);
            assert_eq!(view.reader_pane.read(cx).hits[0].material_id, "mat-b");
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

#[test]
fn library_picker_opens_directly_and_imports_the_clicked_pdf() {
    let (mut cx, handle, dir) = ui("picker");
    let files = dir.join("files");
    std::fs::create_dir(&files).unwrap();
    std::fs::copy(SAMPLE_PDF, files.join("sample.pdf")).unwrap();
    handle
        .update(&mut cx, |view, _, cx| {
            view.page = WorkspacePage::Materials;
            cx.notify();
        })
        .unwrap();
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
    visual.simulate_resize(gpui::size(gpui::px(900.), gpui::px(680.)));
    for id in [
        "library-open-import",
        "picker-row-sample.pdf",
        "picker-choose",
    ] {
        paint(handle, &mut cx);
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
        let bounds = visual
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("缺少 {id}"));
        assert!(bounds.right() <= gpui::px(900.) && bounds.bottom() <= gpui::px(680.));
        visual.simulate_click(bounds.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        if id == "library-open-import" {
            handle
                .update(&mut cx, |view, window, cx| {
                    assert!(!view.import_dialog_open);
                    assert_eq!(
                        view.picker.as_ref().unwrap().target,
                        super::folder_picker::PickerTarget::ImportPath
                    );
                    view.picker_enter(files.clone(), window, cx);
                })
                .unwrap();
        }
    }
    handle
        .update(&mut cx, |view, _, _| {
            assert!(view.picker.is_none());
            assert_eq!(view.materials.len(), 1, "{}", view.status);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn palette_imports_use_the_picker_or_web_form() {
    let (mut cx, handle, dir) = ui("picker-cancel");
    handle
        .update(&mut cx, |view, window, cx| {
            for query in ["导入材料", "导入网页"] {
                view.open_palette(window, cx);
                view.palette_query
                    .update(cx, |q, cx| q.set_value(query, window, cx));
                view.run_selected_palette(window, cx);
                assert!(!view.palette_open);
                if query == "导入材料" {
                    assert_eq!(
                        view.picker.as_ref().unwrap().target,
                        super::folder_picker::PickerTarget::ImportPath
                    );
                    view.picker_select(PathBuf::from(SAMPLE_PDF), cx);
                    view.picker_close(window, cx);
                    assert!(!view.importing && view.materials.is_empty());
                } else {
                    assert!(view.picker.is_none() && view.import_dialog_open);
                }
            }
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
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

            view.reader_pane.clone().update(cx, |pane, cx| {
                pane.material_search
                    .update(cx, |state, cx| state.set_value(&probe, window, cx));
            });
            view.run_material_search(cx);
            assert!(
                !view.reader_pane.read(cx).hits.is_empty(),
                "the probe {probe:?} came from the page, so it must be findable"
            );

            view.jump_to_hit(0, cx);
            let highlight = view
                .reader_state(cx)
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

#[test]
fn long_material_tree_scrolls_to_the_last_group() {
    let (mut cx, handle, dir) = ui("long-tree");
    handle
        .update(&mut cx, |view, _, cx| {
            view.page = WorkspacePage::Materials;
            view.material_folders = (0..80)
                .map(|i| folder_row_fixture(&format!("id-{i}"), None, "分组", i))
                .collect();
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
    let panel = visual.debug_bounds("nav-scroll").unwrap();
    assert!(panel.size.height > gpui::px(260.));
    assert!(
        visual
            .debug_bounds("material-folder-79")
            .is_none_or(|row| row.bottom() > panel.bottom())
    );
    visual.simulate_event(gpui::ScrollEvent {
        position: panel.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-5000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
    let last = visual.debug_bounds("material-folder-79").unwrap();
    assert!(last.bottom() <= panel.bottom() && last.top() >= panel.top());
    let _ = std::fs::remove_dir_all(dir);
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
            view.test_open_reader_material(index_of(view, &material.id), cx);

            view.reader_pane.clone().update(cx, |pane, cx| {
                pane.material_search
                    .update(cx, |state, cx| state.set_value("特征值", window, cx));
            });
            view.run_material_search(cx);
            assert!(!view.reader_pane.read(cx).hits.is_empty());

            view.jump_to_hit(0, cx);
            assert!(
                view.reader_state(cx).hit_highlight.is_none(),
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

#[test]
fn knowledge_reading_has_a_viewport_after_editing_and_switching_pages() {
    let (mut cx, handle, dir) = ui("read-viewport");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
        })
        .unwrap();
    for (title, body) in [
        (
            "细胞",
            format!("# 细胞\n\n{}", "## 结构\n\n细胞有质膜。\n\n".repeat(80)),
        ),
        ("质膜", "膜具有选择透过性。".to_owned()),
        ("空页", String::new()),
    ] {
        handle
            .update(&mut cx, |view, window, cx| {
                view.new_concept
                    .update(cx, |s, cx| s.set_value(title, window, cx));
                view.create_concept_in_project(window, cx);
                let ix = view
                    .rows
                    .iter()
                    .position(|r| r.concept.title == title)
                    .unwrap();
                view.open_concept(ix, window, cx);
                view.set_page_mode(PageMode::Edit, cx);
                view.editor
                    .update(cx, |s, cx| s.set_value(&body, window, cx));
                view.save_page(cx);
                assert!(!view.page_dirty(cx), "{}", view.status);
            })
            .unwrap();
        paint(handle, &mut cx);
        handle
            .update(&mut cx, |view, _, cx| {
                view.set_page_mode(PageMode::Read, cx);
            })
            .unwrap();
        paint(handle, &mut cx);
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        let selector = if body.is_empty() {
            "knowledge-empty-body"
        } else {
            "knowledge-reading-column"
        };
        let bounds = visual.debug_bounds(selector).expect("正文区应在知识页内");
        assert!(
            bounds.size.height > px(100.) && bounds.size.width > px(0.),
            "{title} 正文区 {bounds:?}"
        );
        handle
            .update(&mut cx, |view, _, cx| {
                assert_eq!(view.page_render.as_ref().unwrap().body, body);
                view.set_page_mode(PageMode::Edit, cx);
                assert_eq!(view.editor.read(cx).value().as_ref(), body);
            })
            .unwrap();
    }
    let _ = std::fs::remove_dir_all(dir);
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
        })
        .unwrap();
    let reader = opened_reader(first, &mut cx);
    reader
        .update(&mut cx, |rv, _window, cx| {
            assert_eq!(rv.reader_state(cx).tabs.len(), 2, "两本书两个页签");
            rv.persist_ui(cx);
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
        })
        .unwrap();
    let reader = opened_reader(second, &mut cx);
    reader
        .update(&mut cx, |rv, _window, cx| {
            let restored: Vec<String> = rv.reader_tab_ids(cx);
            assert_eq!(restored.len(), 2, "上次开着两本，回来还是两本");
            assert!(restored.contains(&ids[0]) && restored.contains(&ids[1]));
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
            view.test_open_reader_material(0, cx);
            // 无头环境里滚不出真实偏移：把可见页设成第 3 页（0-based 2），
            // 让 record_progress 走"没有布局就用可见页"这条回退。
            view.reader_state_mut(cx).state.page_index = 2;
            view.reader_state_mut(cx).state.reader_metrics.clear();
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
            view.test_open_reader_material(ix, cx);
            let _ = view.material_view(cx);
            assert!(
                view.reader_state(cx).pdf_error.is_none(),
                "不该被当成 PDF 渲染：{:?}",
                view.reader_state(cx).pdf_error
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
            view.reader_state_mut(cx).state.reader_pages = vec![layered_reader_page(
                0,
                &["alpha one", "beta two", "gamma three"],
                "page 9",
            )];
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_layer = None;
            view.reader_state_mut(cx).state.sel_anchor = None;

            // 第 1 行（y=40..50）
            view.begin_selection(0, 42.0, 45.0, false, 1, cx);
            assert_eq!(view.reader_state(cx).selection_text, "alpha");
            assert_eq!(
                view.reader_state(cx).sel_layer,
                Some(ueberneon_pdf::layout::Layer::Body),
                "锚点在正文层"
            );

            // 拖到页脚（小字层，y=300..308）：这一次移动被丢弃。
            view.extend_selection(0, 42.0, 304.0, cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "alpha",
                "跨层要冻结，不是改成页脚"
            );

            // 拖到第 3 行：层又匹配，选区接着长。
            view.extend_selection(0, 42.0, 69.0, cx);
            assert!(
                view.reader_state(cx).selection_text.contains("gamma"),
                "回到正文层要能继续扩展，实得 {:?}",
                view.reader_state(cx).selection_text
            );
            assert!(
                !view.reader_state(cx).selection_text.contains("page 9"),
                "页脚始终不该进来，实得 {:?}",
                view.reader_state(cx).selection_text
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
            view.reader_state_mut(cx).state.reader_pages =
                vec![layered_reader_page(0, &["alpha one", "beta two"], "page 9")];
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_layer = None;
            view.reader_state_mut(cx).state.sel_anchor = None;

            view.begin_selection(0, 42.0, 45.0, false, 1, cx);
            view.finish_selection(cx);
            assert_eq!(view.reader_state(cx).selection_text, "alpha");

            view.begin_selection(0, 42.0, 304.0, true, 1, cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "alpha",
                "Shift+点落到小字层时不该改选区，实得 {:?}",
                view.reader_state(cx).selection_text
            );

            // 点了页脚本身（不带 Shift）：锚点换到小字层，选区就是页脚。
            view.begin_selection(0, 42.0, 304.0, false, 1, cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "page",
                "页脚自己可以选（单击一个词）"
            );
            view.begin_selection(0, 42.0, 304.0, false, 2, cx);
            assert_eq!(
                view.reader_state(cx).selection_text,
                "page 9",
                "双击就是这一整句"
            );
            assert_eq!(
                view.reader_state(cx).sel_layer,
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
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.page_task = None;
            view.reader_state_mut(cx).state.page_loading = false;
            view.reader_state_mut(cx).state.reader_loading_range = None;
            view.reader_state_mut(cx).state.reader_zoom = 1.0;
            view.reader_state_mut(cx).state.reader_metrics = vec![(200.0, 400.0), (200.0, 400.0)];
            view.reader_state_mut(cx).state.reader_metrics_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages_material = Some(id);
            view.reader_state_mut(cx).state.reader_pages = vec![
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
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;
            view.reader_state_mut(cx).state.selection = None;
            view.reader_state_mut(cx).state.selection_text.clear();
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
            let text = &view.reader_state(cx).selection_text;
            assert!(text.contains("alpha"), "第 1 页正文该进来：{text:?}");
            assert!(
                text.contains("beta"),
                "第 1 页最后一行也要在（端点落在下一页，中间不该断）：{text:?}"
            );
            assert!(text.contains("gamma"), "第 2 页正文该进来：{text:?}");
            assert!(!text.contains("page 9"), "页脚不进选区：{text:?}");
            assert!(!text.contains("running head"), "书眉也不进选区：{text:?}");
            assert!(
                !view.reader_state(cx).sel_dragging,
                "抬手之后不该还在拖动状态"
            );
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
            view.reader_state_mut(cx).state.reader_pages = vec![
                layered_reader_page(0, &["alpha one", "beta two"], "page 9"),
                layered_reader_page(1, &["gamma three", "delta four"], "page 8"),
                layered_reader_page(2, &["epsilon five", "zeta six"], "page 7"),
            ];
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            // 向下拖过两页：停在第 2 页（页 1）的最后一个正文行。
            view.begin_selection(0, 42.0, 45.0, false, 1, cx);
            view.extend_selection(2, 42.0, 45.0, cx);
            let down = view.reader_state(cx).selection_text.clone();
            assert!(down.contains("delta"), "该接到第 2 页最后一行：{down:?}");
            assert!(!down.contains("epsilon"), "不该跨到第 3 页：{down:?}");
            assert!(!down.contains("page 7"), "页脚当然也不进：{down:?}");

            // 向上拖过两页：停在第 2 页（页 1）的第一个正文行。
            view.begin_selection(2, 42.0, 45.0, false, 1, cx);
            view.extend_selection(0, 42.0, 45.0, cx);
            let up = view.reader_state(cx).selection_text.clone();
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
            view.reader_state_mut(cx).state.reader_pages = vec![
                prose_page(0, &[(true, &["this sentence is cut"])]),
                prose_page(1, &[(false, &["off here. next one."])]),
            ];
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            // 双击第 1 页那行任意一个词：整行只有一个没说完的句子。
            view.begin_selection(0, 45.0, 45.0, false, 2, cx);
            let text = view.reader_state(cx).selection_text.clone();
            assert!(
                text.contains("this sentence is cut"),
                "前半句要在：{text:?}"
            );
            assert!(text.contains("off here."), "后半句要接上：{text:?}");
            assert!(!text.contains("next one"), "第二句不该进来：{text:?}");
            assert_eq!(
                view.reader_state(cx).selection.as_ref().map(|s| s.end.page),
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
            view.reader_state_mut(cx).state.reader_pages = vec![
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
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            view.begin_selection(1, 42.0, 45.0, false, 3, cx);
            let text = view.reader_state(cx).selection_text.clone();
            assert_eq!(
                view.reader_state(cx)
                    .selection
                    .as_ref()
                    .map(|s| s.start.page),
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
            view.reader_state_mut(cx).state.reader_pages = vec![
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
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            // 点第 1 页第 3 行 = 第二段的第一行（y = 40 + 12*2 + 12 = 76..86）。
            view.begin_selection(0, 42.0, 81.0, false, 3, cx);
            let text = view.reader_state(cx).selection_text.clone();
            assert_eq!(
                view.reader_state(cx).selection.as_ref().map(|s| s.end.page),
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
            view.reader_state_mut(cx).state.reader_pages = vec![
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
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            // 点第 2 页第 2 行（y = 40 + 12 + 5 = 57）。
            view.begin_selection(1, 42.0, 57.0, false, 3, cx);
            let text = view.reader_state(cx).selection_text.clone();
            assert_eq!(
                view.reader_state(cx)
                    .selection
                    .as_ref()
                    .map(|s| s.start.page),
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
            view.reader_state_mut(cx).state.reader_pages = vec![
                prose_page(
                    0,
                    &[
                        (true, &["alpha one.", "alpha two."]),
                        (true, &["carried one.", "carried two and then"]),
                    ],
                ),
                prose_page(1, &[(false, &["carried three.", "carried four and more"])]),
            ];
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            // 点第 2 段第一行（y = 40 + 12*2 + 12 = 76..86 → 81）。
            view.begin_selection(0, 42.0, 81.0, false, 3, cx);
            let text = view.reader_state(cx).selection_text.clone();
            assert_eq!(
                view.reader_state(cx).selection.as_ref().map(|s| s.end.page),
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
            view.reader_state_mut(cx).state.reader_pages = vec![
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
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            // 点标题（y = 40..58 → 48）。
            view.begin_selection(1, 45.0, 48.0, false, 3, cx);
            let text = view.reader_state(cx).selection_text.clone();
            assert_eq!(
                view.reader_state(cx)
                    .selection
                    .as_ref()
                    .map(|s| s.start.page),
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
            view.reader_state_mut(cx).state.reader_pages = vec![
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
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            // 点页底那段的开头（y = 40 + 12*2 + 12 = 76..86 → 81）。
            view.begin_selection(0, 42.0, 81.0, false, 3, cx);
            let text = view.reader_state(cx).selection_text.clone();
            assert_eq!(
                view.reader_state(cx).selection.as_ref().map(|s| s.end.page),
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
            view.reader_state_mut(cx).state.reader_pages = vec![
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
            view.reader_state_mut(cx).state.page_index = 1;
            view.reader_state_mut(cx).state.sel_anchor = None;
            view.reader_state_mut(cx).state.sel_layer = None;

            view.begin_selection(0, 42.0, 81.0, false, 3, cx);
            let text = view.reader_state(cx).selection_text.clone();
            assert_eq!(
                view.reader_state(cx).selection.as_ref().map(|s| s.end.page),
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

    handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
        })
        .unwrap();
    let reader = opened_reader(handle, &mut cx);

    reader
        .update(&mut cx, |view, _window, cx| {
            view.reader_state_mut(cx).state.tabs[0].title =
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
        "主窗口材料页的「选择文件…」不该被一起删掉"
    );

    // ② 阅读窗口：工具栏里三个动作还在，导入不在。
    handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
        })
        .unwrap();
    let reader = opened_reader(handle, &mut cx);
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
    handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
        })
        .unwrap();
    let reader = opened_reader(handle, &mut cx);
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| cx.windows().len()),
        windows_before + 1,
        "阅读窗口开起来了"
    );

    reader
        .update(&mut cx, |view, window, cx| {
            view.close_reader_tab(0, window, cx);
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
    handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, None, cx);
        })
        .unwrap();
    let reader = opened_reader(handle, &mut cx);
    cx.run_until_parked();
    reader
        .update(&mut cx, |view, window, cx| {
            view.close_all_reader_tabs(window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| cx.windows().len()),
        windows_before,
        "「关闭全部」＝关掉阅读窗口"
    );

    // ③ 主窗口的「关闭全部」不受影响：窗口不关（关空之后落在对话上）。
    handle
        .update(&mut cx, |view, window, cx| {
            view.close_all_tabs(window, cx);
            assert!(
                view.tabs
                    .iter()
                    .all(|t| matches!(t.kind, TabKind::Chat { .. }))
                    && !view.tabs.is_empty(),
                "主窗口关空之后落在对话上（概览页已删，不留空窗口）"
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

/// 从别的页面点「知识空间」，必须真的落到知识页的概念子页。
///
/// bug 形状（2026-12-04 修过一次）：`show_center(Wiki)` 曾经走 `go_to(Knowledge)`，
/// 而 `go_to` 只激活已有的知识页签、再按页签记着的 `sub` 恢复子页——页签记着别的
/// 子页时点了没反应。现在知识页只有一个子页，但「显式设 sub 与 center」这条不能退回去。
#[test]
fn clicking_the_concept_item_lands_on_the_concept_sub_page() {
    let (mut cx, handle, dir) = ui("nav-knowledge-sub");

    handle
        .update(&mut cx, |view, window, cx| {
            view.go_to(WorkspacePage::Materials, window, cx);
            assert_eq!(view.page, WorkspacePage::Materials);

            view.show_center(CenterPane::Wiki, window, cx);
            assert_eq!(view.page, WorkspacePage::Knowledge);
            assert_eq!(view.center, CenterPane::Wiki);
            let tab = view.tabs.get(view.active_tab).expect("知识页签");
            assert_eq!(tab.sub, CenterPane::Wiki, "页签记的子页也要跟着切");
        })
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

// ── 对话内阅读器（S5）──────────────────────────────────────────────────

/// 对话里打开材料：进的是**这个对话**的阅读器，不是独立窗口。
#[test]
fn a_material_opens_in_the_conversation_not_in_a_window() {
    let (mut cx, handle, dir) = ui("dock-open");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            let session = view.active_chat.clone().expect("启动就有一个对话");
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, None, cx);

            let chat = view.chat_tabs.get(&session).unwrap();
            assert_eq!(
                chat.reader_pane.read(cx).state.tabs.len(),
                1,
                "书开在这个对话里"
            );
            assert_eq!(
                chat.reader_pane.read(cx).state.active_material_id(),
                Some(id.as_str()),
                "激活的是刚打开的那本"
            );
            assert!(!chat.reader_collapsed, "打开就该展开");
            assert!(
                view.reader_window.is_none(),
                "对话里打开不该弹出独立阅读窗口"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn book_updates_compare_with_the_last_successful_send() {
    use super::reader_state::ReaderTab;
    let (mut cx, handle, dir) = ui("book-updates");
    handle
        .update(&mut cx, |view, window, cx| {
            let chat = view.chat_mut().unwrap();
            let pane = chat.reader_pane.clone();
            let book = |id: &str| ReaderTab {
                material_id: id.into(),
                title: "同名书".into(),
                target_kind: "material".into(),
                pages: 20,
                kind: "pdf".into(),
                blocks: 0,
            };
            assert_eq!(chat.book_update(cx), None);
            pane.update(cx, |p, _| {
                p.state.tabs = vec![book("a"), ReaderTab::concept("c", "概念")];
            });
            let first = chat.book_update(cx);
            assert_eq!(first.as_ref().unwrap().len(), 1);
            chat.finish_book_update(first.clone(), false);
            assert_eq!(chat.book_update(cx), first, "失败后应重发");
            pane.update(cx, |p, _| p.state.tabs.push(book("b")));
            chat.finish_book_update(first, true);
            let both = chat.book_update(cx).unwrap();
            assert_eq!(
                both.iter()
                    .map(|b| b.material_id.as_str())
                    .collect::<Vec<_>>(),
                ["a", "b"]
            );
            chat.finish_book_update(Some(both.clone()), true);
            chat.reader_collapsed = true;
            pane.update(cx, |p, _| {
                p.state.active = 2;
                p.state.page_index = 4;
                p.state.tabs.push(book("temp"));
                p.state.tabs.pop();
            });
            assert_eq!(chat.book_update(cx), None);
            pane.update(cx, |p, _| p.state.tabs.swap(0, 2));
            assert_eq!(chat.book_update(cx).unwrap()[0].material_id, "b");
            pane.update(cx, |p, _| {
                p.state.tabs.swap(0, 2);
                p.state.tabs[0].title = "新书名".into();
            });
            assert_eq!(chat.book_update(cx).unwrap()[0].title, "新书名");
            pane.update(cx, |p, _| {
                p.state.active = 0;
                p.state.tabs.pop();
            });
            let remaining = chat.book_update(cx).unwrap();
            assert_eq!(remaining.len(), 1);
            assert_eq!(remaining[0].material_id, "a");
            chat.finish_book_update(Some(remaining), true);
            pane.update(cx, |p, _| p.state.tabs.clear());
            assert_eq!(chat.book_update(cx), Some(vec![]));
            chat.finish_book_update(Some(vec![]), true);
            assert_eq!(chat.book_update(cx), None);
            view.open_chat_session("fresh-books", window, cx);
            let fresh = view.chat().unwrap();
            fresh
                .reader_pane
                .update(cx, |p, _| p.state.tabs = vec![book("a"), book("b")]);
            assert_eq!(fresh.book_update(cx), Some(both.clone()));
            view.chat_mut()
                .unwrap()
                .finish_book_update(Some(both.clone()), true);
            assert_eq!(view.chat().unwrap().book_update(cx), None);
            view.close_chat("fresh-books", window, cx);
            view.open_chat_session("fresh-books", window, cx);
            let reopened = view.chat().unwrap();
            reopened
                .reader_pane
                .update(cx, |p, _| p.state.tabs = vec![book("a"), book("b")]);
            assert_eq!(reopened.book_update(cx), Some(both));
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 每个对话一套：A 开的书不出现在 B 的页签里。
#[test]
fn each_conversation_keeps_its_own_reader_tabs() {
    let (mut cx, handle, dir) = ui("dock-per-chat");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();

            let first = view.active_chat.clone().expect("启动就有一个对话");
            view.open_in_chat_reader(&first, &id, Some(2), cx);

            let sent = view.chat().unwrap().book_update(cx).unwrap();
            assert_eq!(sent[0].material_id, id);
            view.chat_mut()
                .unwrap()
                .finish_book_update(Some(sent.clone()), true);

            // 两个对话用两个明确的 id：`new_chat_tab` 会复用"开着的空对话"，
            // 这里要的是两份真正独立的会话状态。
            view.open_chat_session("session-second", window, cx);
            let second = view.active_chat.clone().expect("第二个对话");
            assert_ne!(first, second);
            assert!(
                view.chat_tabs
                    .get(&second)
                    .unwrap()
                    .reader_pane
                    .read(cx)
                    .state
                    .tabs
                    .is_empty(),
                "新对话不继承别人的页签"
            );

            view.open_in_chat_reader(&second, &id, Some(5), cx);
            let second_update = view.chat().unwrap().book_update(cx);
            assert_eq!(second_update, Some(sent), "同一本书在 B 里仍要首发");
            view.chat_mut()
                .unwrap()
                .finish_book_update(second_update, true);
            view.open_chat_session(&first, window, cx);
            assert_eq!(view.active_chat.as_ref(), Some(&first));
            assert_eq!(view.chat().unwrap().book_update(cx), None, "回到 A 不重发");
            let a_pane = view.chat_tabs.get(&first).unwrap().reader_pane.clone();
            let b_pane = view.chat_tabs.get(&second).unwrap().reader_pane.clone();
            let a = &a_pane.read(cx).state;
            let b = &b_pane.read(cx).state;
            assert_eq!(a.tabs.len(), 1);
            assert_eq!(b.tabs.len(), 1);
            assert_eq!(b.page_index, 5, "B 落在自己那一页");
            assert_ne!(a.page_index, 5, "A 的页码不该被 B 改掉");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开概念**不会**在材料页签条上多出一条：概念有自己那一条
/// （用户 2026-12-12：概念页签「进入了材料里头」）。
#[test]
fn a_concept_never_shows_up_in_the_material_strip() {
    let (mut cx, handle, dir) = ui("concept-not-in-material-strip");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let (session, concept_id) = handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            let concept_id = view.rows[0].concept.id.clone();
            view.reload_materials(cx);
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("对话页签");
            view.activate_tab(pos, window, cx);
            let session = view.active_chat.clone().expect("对话");
            // 开一本材料 + 一个概念：两个都在面板的 `tabs` 里。
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, None, cx);
            view.material
                .store()
                .touch_session_concept(&session, &concept_id, None, "群")
                .unwrap();
            view.open_concept_in_chat_reader(&session, &concept_id, cx);
            assert_eq!(view.dock_tab_count(&session, cx), 1, "材料条只数材料");
            view.chat_mut().unwrap().directory.open = Some(directory::Kind::Material);
            (session, concept_id)
        })
        .unwrap();

    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let lane: &'static str = Box::leak(format!("chat-concept-lane:{concept_id}").into_boxed_str());
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("chat-dock-strip").is_some(),
        "有材料就该有材料页签条"
    );
    assert!(
        visual.debug_bounds("chat-dock-tab-0").is_some(),
        "材料页签要在"
    );
    assert!(
        visual.debug_bounds("chat-dock-tab-1").is_none(),
        "概念不许上材料页签条（它在自己那一条上）"
    );
    assert!(
        visual.debug_bounds("chat-tabs-menu").is_none(),
        "对话内那条不该有 ⋯（那是窗口级那条的活）"
    );
    assert!(visual.debug_bounds(lane).is_none(), "材料目录不列概念");
    assert!(visual.debug_bounds("chat-concept-strip").is_some());
    let _ = session;
    let _ = std::fs::remove_dir_all(&dir);
}

/// 材料条上的「关闭全部」只关材料：概念页签不在那条上，就不该被它删掉。
#[test]
fn closing_all_materials_keeps_open_concepts() {
    let (mut cx, handle, dir) = ui("close-all-keeps-concepts");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            let concept_id = view.rows[0].concept.id.clone();
            view.reload_materials(cx);
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("对话页签");
            view.activate_tab(pos, window, cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, None, cx);
            view.material
                .store()
                .touch_session_concept(&session, &concept_id, Some(&concept_id), "测试")
                .unwrap();
            view.open_concept_in_chat_reader(&session, &concept_id, cx);

            // 对话内那条没有「关闭全部」了，材料只能靠 `×` 一本本关。
            while view.dock_tab_count(&session, cx) > 0 {
                let ix = view
                    .chat_tabs
                    .get(&session)
                    .map(|chat| {
                        chat.reader_pane
                            .read(cx)
                            .state
                            .tabs
                            .iter()
                            .position(|tab| !tab.is_concept())
                    })
                    .flatten()
                    .expect("还有材料");
                view.close_chat_reader_tab(&session, ix, cx);
            }

            let pane = view
                .chat_tabs
                .get(&session)
                .map(|chat| chat.reader_pane.clone())
                .expect("有阅读面板");
            let concepts = pane
                .read(cx)
                .state
                .tabs
                .iter()
                .filter(|tab| tab.is_concept())
                .count();
            assert_eq!(concepts, 1, "关掉材料之后概念页签还在");
            assert_eq!(view.dock_tab_count(&session, cx), 0, "材料都关了");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 对话内的材料条**不画 `⋯`**：它是"这个对话开着哪几本书"，不是窗口页签条。
///
/// 用户 2026-12-12：「我怎么感觉这么设计不对」。那个 `⋯` 是照抄窗口级那条的
/// 批处理菜单（关闭其他 / 关闭全部），而对话里通常只开一两本，`×` 就够——
/// 更要命的是它让两条条长得一模一样，还要靠 `tab_menu_sink` 去猜是谁点的。
#[test]
fn the_dock_strip_has_no_tab_menu() {
    let (mut cx, handle, dir) = ui("dock-strip-no-menu");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.reload_materials(cx);
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("对话页签");
            view.activate_tab(pos, window, cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, None, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("chat-dock-strip").is_some(),
        "材料条本身要在"
    );
    // **按 sink 分开量**：对话条上不许有 ⋯，主窗口那条的 ⋯ 不能跟着消失。
    // 以前两处都只断"存在"，而 selector 是三条条共用的——把 DOCK.menu 改回
    // true 这条测试照样绿，等于空守卫（审查 B1）。
    assert!(
        visual.debug_bounds("chat-tabs-menu").is_none(),
        "对话内的材料条不许再画 ⋯"
    );
    assert!(
        visual.debug_bounds("main-tabs-menu").is_some(),
        "窗口页签条上的 ⋯ 不能跟着消失"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 收起后页签还在（收起不是关闭），再展开还是那本。
#[test]
fn collapsing_the_dock_keeps_its_tabs() {
    let (mut cx, handle, dir) = ui("dock-collapse");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let (session, id) = handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("对话页签");
            view.activate_tab(pos, window, cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, None, cx);
            (session, id)
        })
        .unwrap();

    // ① 展开态：阅读区 + 页签条 + 「▾」
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("chat-dock-strip").is_some(),
            "展开态要有页签条"
        );
        assert!(
            visual.debug_bounds("chat-dock-collapse").is_some(),
            "展开态要能收起"
        );
    }

    // ② 收起（= 发送时的动作）：阅读区没了，页签条**还在**——它就是最小化后的样子。
    handle
        .update(&mut cx, |view, _window, cx| {
            view.chat_mut().expect("对话").reader_collapsed = true;
            assert_eq!(view.dock_tab_count(&session, cx), 1, "收起不等于关页签");
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("chat-dock-strip").is_some(),
            "收起之后页签条要留着（收起到只剩页签条）"
        );
        assert!(
            visual.debug_bounds("reader-page-0").is_none(),
            "收起之后不该还画着页面"
        );
        assert!(
            visual.debug_bounds("chat-dock-collapse").is_none(),
            "收起态没有可收起的东西"
        );
    }

    // ③ 点页签 = 回到那本书：阅读区重新展开，还是同一本。
    handle
        .update(&mut cx, |view, _window, cx| {
            view.activate_chat_reader_tab(&session, 0, cx);
            assert!(
                !view.chat_mut().expect("对话").reader_collapsed,
                "点页签要把阅读区打开"
            );
            assert_eq!(
                view.chat_tabs
                    .get(&session)
                    .unwrap()
                    .reader_pane
                    .read(cx)
                    .state
                    .active_material_id(),
                Some(id.as_str())
            );
        })
        .unwrap();
    for _ in 0..4 {
        paint(handle, &mut cx);
        cx.run_until_parked();
    }
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("reader-page-0").is_some(),
        "点页签之后页面该回来"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 关掉最后一本 = 没有阅读器：页签条与阅读区一起消失。
///
/// 用户 2026-12-04：「如果关闭的材料是最后一个，这个框也消失」——这个框（页签条）
/// 就是阅读器最小化后的样子，没有材料就没有它。
#[test]
fn closing_the_last_material_takes_the_whole_dock_away() {
    let (mut cx, handle, dir) = ui("dock-close-last-material");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let session = handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("对话页签");
            view.activate_tab(pos, window, cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, None, cx);
            // 收起 = 只剩页签条
            view.chat_mut().expect("对话").reader_collapsed = true;
            session
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("chat-dock-strip").is_some(),
            "有书的时候页签条要在"
        );
    }

    handle
        .update(&mut cx, |view, _window, cx| {
            view.close_chat_reader_tab(&session, 0, cx);
            assert_eq!(view.dock_tab_count(&session, cx), 0);
            assert!(
                view.chat().is_some_and(|chat| chat.reader_collapsed),
                "没有材料就不该还摆着一块阅读区"
            );
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("chat-dock-strip").is_none(),
        "最后一本关掉之后，页签条这块也要消失"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回答里的引用点进来：落在**这个对话自己**的阅读器里，不弹独立窗口。
#[test]
fn a_citation_opens_in_the_conversation() {
    let (mut cx, handle, dir) = ui("dock-citation");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            let rects = vec![ueberneon_material::Rect {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 12.0,
            }];
            view.open_citation_in_chat(&session, &id, 2, Some(rects), cx);

            assert!(
                view.reader_window.is_none(),
                "对话里的引用不该弹出独立阅读窗口"
            );
            let chat = view.chat_tabs.get(&session).unwrap();
            assert_eq!(
                chat.reader_pane.read(cx).state.tabs.len(),
                1,
                "书开在这个对话里"
            );
            assert!(!chat.reader_collapsed, "点引用要把阅读区展开");
            let highlight = chat
                .reader_pane
                .read(cx)
                .state
                .hit_highlight
                .as_ref()
                .expect("引用带来的高亮要落在这个对话上");
            assert_eq!(highlight.page, 2);
            assert_eq!(highlight.material_id, id);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 对话阅读器的异步加载必须落回**它自己**那份状态。
///
/// bug 形状：换状态那套只在同步期间把宿主状态换进来，异步完成时
/// 早就换回去了——页面尺寸与位图会写进窗口那份，对话阅读器永远停在
/// 「正在读取页面尺寸」。这个测试就是要它在对话那份里落地。
#[test]
fn the_docked_reader_finishes_loading_in_its_own_state() {
    let (mut cx, handle, dir) = ui("dock-load");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let session = handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, Some(0), cx);
            session
        })
        .unwrap();
    // 加载是异步的：跑完事件队列，页面与尺寸都该到位。
    for _ in 0..6 {
        cx.run_until_parked();
    }

    handle
        .update(&mut cx, |view, _window, cx| {
            let chat = view.chat_tabs.get(&session).expect("对话还在");
            assert!(
                !chat.reader_pane.read(cx).state.reader_metrics.is_empty(),
                "页面尺寸要写进对话自己那份状态（否则界面永远停在「正在读取页面尺寸」）"
            );
            assert!(
                !chat.reader_pane.read(cx).state.reader_pages.is_empty(),
                "页面位图也要落在这个对话上"
            );
            assert!(
                !chat.reader_pane.read(cx).state.page_loading,
                "加载完要放下这个标志"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 引用指向的材料已经不在材料库里：如实说一句，不留下一个空的阅读区。
#[test]
fn a_citation_to_a_missing_material_says_so_instead_of_going_blank() {
    let (mut cx, handle, dir) = ui("dock-missing-citation");

    handle
        .update(&mut cx, |view, _window, cx| {
            let session = view.active_chat.clone().expect("对话");
            view.open_citation_in_chat(&session, "mat-does-not-exist", 3, None, cx);

            let chat = view.chat_tabs.get(&session).unwrap();
            assert!(
                chat.reader_pane.read(cx).state.tabs.is_empty(),
                "不该为一份不存在的材料留下空页签"
            );
            assert!(
                view.status.contains("材料库"),
                "要说清为什么打不开：{:?}",
                view.status
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 对话内阅读器要真的画出东西：页签条上的「收起」按钮必须能在布局里找到。
///
/// bug 形状：宿主面板找不到（对话已经关掉）时阅读区只剩一个空 div，于是
/// 一个空 div——屏幕上是一块黑底，一个字都没有，状态栏也没有话说。
#[test]
fn the_docked_reader_actually_renders() {
    let (mut cx, handle, dir) = ui("dock-render");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, Some(0), cx);
            // 切到对话页签，让主栏真的渲染对话（阅读分支）
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("有对话页签");
            view.activate_tab(pos, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.run_until_parked();
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("chat-dock-collapse").is_some(),
        "页签条没画出来 —— 阅读区多半是个空 div"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 对话内阅读器要真的占满那块面积：页面槽不能只有几十像素高。
///
/// bug 形状：视口只有 40px 高时，页面上只能看到一条缝（其余是未加载页的深色
/// 底），看起来就是"黑屏、没字"。
#[test]
fn the_docked_reader_pane_gets_its_height() {
    let (mut cx, handle, dir) = ui("dock-height");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, Some(0), cx);
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("对话页签");
            view.activate_tab(pos, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.run_until_parked();
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let bounds = visual
        .debug_bounds("reader-page-0")
        .expect("页面槽要带 debug_selector");
    assert!(
        f32::from(bounds.size.height) > 200.0,
        "页面槽只有 {:.0}px 高 —— 阅读区没拿到高度，看到的会是一条缝",
        f32::from(bounds.size.height)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 阅读状态**只有一份**：面板自己的。换状态的机制不许回来。
///
/// **契约改动，不是放宽**（`docs/changes/2026-12-04-chat-reader-dock.md` §11）：
/// - 旧形状守的是"事件回调要套一层宿主状态"——那时状态挂在宿主身上，
///   回调不套那一层就会改到窗口那份（表现：点了没反应）。
/// - 新形状：状态在 `ReaderPane` 实体里，两个宿主嵌的是**同一个实体**，
///   回调天然拿着面板自己的句柄，换状态那三件套全部删除。所以守卫从
///   "要记得调用"改成"机制不许回来"。
#[test]
fn the_reader_state_is_owned_by_the_pane() {
    for (name, src) in [
        ("reading/view.rs", include_str!("reading/view.rs")),
        ("reading/search.rs", include_str!("reading/search.rs")),
        ("reading/load.rs", include_str!("reading/load.rs")),
        ("reading/selection.rs", include_str!("reading/selection.rs")),
        ("reading/tabs.rs", include_str!("reading/tabs.rs")),
        ("reader_state.rs", include_str!("reader_state.rs")),
        ("reader_pane.rs", include_str!("reader_pane.rs")),
        ("chat.rs", include_str!("chat.rs")),
        ("shell/reader.rs", include_str!("shell/reader.rs")),
    ] {
        // 触发词拆开拼再查，否则断言会命中自己的注释与消息文本。
        for banned in [
            ["with", "_reader("].concat(),
            ["reader_", "installed"].concat(),
            ["reader_", "listener"].concat(),
        ] {
            assert!(
                !src.contains(&banned),
                "{name} 里还有 `{banned}`：状态已经归面板，换状态的机制不许回来"
            );
        }
    }
}

/// 面板回调宿主只有一条窄缝：**状态栏与失败记录**，别的一律走事件。
///
/// 为什么要有这条守卫：从面板的监听器里同步回调宿主，宿主再回头碰面板就是重入
/// 同一个借用（`RefCell` 直接 panic，`progress_falls_back_to_the_visible_page…`
/// 第一次接线时就是这么挂的）。要宿主动手的事（换书 / 引用 / 落偏好 / 翻译 /
/// 查知识）都发 `ReaderEvent`，它延迟到帧末，那时面板的借用已经放开。
#[test]
fn the_pane_talks_to_its_host_through_events_only() {
    for (name, src) in [
        ("reading/view.rs", include_str!("reading/view.rs")),
        ("reading/search.rs", include_str!("reading/search.rs")),
        ("reading/load.rs", include_str!("reading/load.rs")),
        ("reading/selection.rs", include_str!("reading/selection.rs")),
    ] {
        assert!(
            !src.contains("self.shell("),
            "{name} 里直接回调了宿主：这条缝只留给状态栏与失败记录，其余走 ReaderEvent"
        );
    }
    // 面板自己的文件里，`self.shell(` 只出现在 `set_status` 与 `record_failure` 里。
    let pane = include_str!("reader_pane.rs");
    assert_eq!(
        pane.matches("self.shell(").count(),
        2,
        "`self.shell(` 只允许在 set_status / record_failure 里出现"
    );
}

/// 「+」在**输入区**里，而且新对话就看得见——它是把第一本书开进对话的入口。
///
/// bug 形状（用户 2026-12-04 实机报的）：`+` 原本挂在页签条右端，而页签条只在
/// 阅读区**展开**时才画；新对话默认收起 → 屏幕上没有 `+`，第一本书也就开不进来
/// （鸡生蛋）。现在 `+` 与引用卡片跟着输入区走，收起态一样在。
#[test]
fn the_plus_lives_in_the_composer_and_shows_before_any_book_is_open() {
    let (mut cx, handle, dir) = ui("composer-plus");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    let session = handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            // 让主栏真的画对话（与其它对话内测试同一套准备）。
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("有对话页签");
            view.activate_tab(pos, window, cx);
            let session = view.active_chat.clone().expect("启动就有一个对话");
            assert!(
                view.chat().is_some_and(|chat| chat.reader_collapsed),
                "新对话的阅读区是收起的"
            );
            session
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("chat-dock-open").is_some(),
            "输入区里没有「+」：第一本书根本开不进对话"
        );
        assert!(
            visual.debug_bounds("chat-dock-strip").is_none(),
            "一本材料都没开时不该有页签条（没有阅读器）"
        );
        assert!(
            visual.debug_bounds("dock-material-picker").is_none(),
            "小列表默认是收着的"
        );
    }

    // 点「+」= 展开小列表。
    handle
        .update(&mut cx, |view, _window, cx| {
            view.chat_mut().expect("对话").directory.open = Some(directory::Kind::Material);
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("dock-material-picker").is_some(),
            "「+」没把小列表打开"
        );
    }

    // 从列表里挑一本 = 调 `open_in_chat_reader`：阅读区展开，页签条与页面一起出来。
    handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, Some(0), cx);
        })
        .unwrap();
    for _ in 0..4 {
        paint(handle, &mut cx);
        cx.run_until_parked();
    }
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("chat-dock-collapse").is_some(),
        "挑完书页签条该出现"
    );
    assert!(
        visual.debug_bounds("reader-page-0").is_some(),
        "挑完书页面该上屏"
    );
    assert!(
        visual.debug_bounds("chat-dock-open").is_some(),
        "「+」属于输入区，展开阅读区之后仍然在"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 引用卡片在**收起态**也画得出来。
///
/// 引用时保留阅读器。手动返回讨论后，引用仍跟随输入区。
#[test]
fn a_quote_chip_shows_while_the_reader_is_collapsed() {
    let (mut cx, handle, dir) = ui("quote-chip-collapsed");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            let title = view.materials[0].material.title.clone();
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("有对话页签");
            view.activate_tab(pos, window, cx);
            assert!(view.open_in_chat_reader(&session, &id, Some(0), cx));
            view.quote_excerpt_into_chat(
                &session,
                id,
                title,
                crate::app::reader_state::Excerpt {
                    text: "样张里的一段话".into(),
                    page: 1,
                    rects: Vec::new(),
                },
                cx,
            );
            assert!(
                view.chat().is_some_and(|chat| !chat.reader_collapsed),
                "引用不应改变阅读模式"
            );
            assert_eq!(view.chat().unwrap().quotes.len(), 1);
            view.chat_mut().unwrap().reader_collapsed = true;
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let chip = visual
        .debug_bounds("chat-quote-0")
        .expect("引用卡片没画出来：它只长在展开那条分支里？");
    // 卡片要在**输入框里面**（用户：要的是"这次要发出去的内容"，不是框外的一行提示）。
    let boxed = visual
        .debug_bounds("chat-composer-box")
        .expect("输入框本体没找到");
    assert!(
        chip.origin.y >= boxed.origin.y
            && chip.origin.y + chip.size.height <= boxed.origin.y + boxed.size.height
            && chip.origin.x >= boxed.origin.x,
        "引用卡片跑到输入框外面了：卡片 {chip:?} / 输入框 {boxed:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 两个宿主画的是**同一块面板**：同一个 `ReaderPane` 实体，不是两份实现。
///
/// 证据取面板自己的两个元素：工具栏（`reader-toolbar-outline`）与页面槽
/// （`reader-page-0`）。它们只由 `ReaderPane` 渲染——两边都能在布局里找到，
/// 就说明对话内阅读器不是另写的一份。
#[test]
fn both_hosts_render_the_same_panel() {
    let (mut cx, handle, dir) = ui("one-panel");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    // ① 独立阅读窗口
    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            let id = view.materials[0].material.id.clone();
            view.open_in_reader_window(&id, Some(0), cx);
        })
        .unwrap();
    let reader = opened_reader(handle, &mut cx);
    for _ in 0..4 {
        paint(reader, &mut cx);
        cx.run_until_parked();
    }
    {
        let mut visual = gpui::VisualTestContext::from_window(reader.into(), &mut cx);
        assert!(
            visual.debug_bounds("reader-toolbar-outline").is_some(),
            "阅读窗口里找不到面板工具栏"
        );
        assert!(
            visual.debug_bounds("reader-page-0").is_some(),
            "阅读窗口里找不到页面槽"
        );
    }

    // ② 对话内阅读器
    handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, Some(0), cx);
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("对话页签");
            view.activate_tab(pos, window, cx);
        })
        .unwrap();
    for _ in 0..4 {
        paint(handle, &mut cx);
        cx.run_until_parked();
    }
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("reader-toolbar-outline").is_some(),
        "对话内找不到面板工具栏——它画的不是同一块面板"
    );
    assert!(
        visual.debug_bounds("reader-page-0").is_some(),
        "对话内找不到页面槽——它画的不是同一块面板"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 右键操作栏要在对话里真的画出来。
///
/// bug 形状：右键只把 `selection_menu` 写进状态，宿主没渲染那一层浮层 →
/// 屏幕上什么都没出现（用户报过）。这里断言浮层元素进入了布局。
#[test]
fn the_selection_menu_renders_inside_the_conversation() {
    let (mut cx, handle, dir) = ui("dock-menu");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            let session = view.active_chat.clone().expect("对话");
            let id = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &id, Some(0), cx);
            // 打开浮层（等价于右键那一刻的状态）：状态在对方面板上，浮层也由它自己画。
            let pane = view.reader_pane_of(Some(&session)).expect("对话面板");
            pane.update(cx, |pane, _| {
                pane.state.selection_menu = Some(gpui::point(gpui::px(40.), gpui::px(40.)));
            });
            let pos = view
                .tabs
                .iter()
                .position(|t| matches!(&t.kind, TabKind::Chat { .. }))
                .expect("对话页签");
            view.activate_tab(pos, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.run_until_parked();
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
    assert!(
        visual.debug_bounds("reader-menu-quote").is_some(),
        "右键菜单里的「引用到对话」没画出来 —— 对话宿主漏了浮层"
    );
    assert!(visual.debug_bounds("reader-menu-formula-ocr").is_none());
    assert_eq!(
        visual
            .debug_bounds("reader-context-menu")
            .unwrap()
            .size
            .height,
        gpui::px(188.)
    );
    click_context_action(
        handle,
        &mut cx,
        "reader-menu-copy-selection",
        "copy-selection-icon",
    );
    handle
        .update(&mut cx, |view, _, cx| {
            let session = view.active_chat.as_ref().unwrap();
            let pane = view.reader_pane_of(Some(session)).unwrap();
            pane.update(cx, |pane, cx| {
                assert!(
                    pane.state.selection_menu.is_some(),
                    "无文字时点击复制应无效"
                );
                pane.state.selection_text = "x^2 = 4".into();
                pane.state.selection_menu = Some(gpui::point(gpui::px(5000.), gpui::px(5000.)));
                cx.notify();
            });
        })
        .unwrap();
    cx.run_until_parked();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
    let menu = visual.debug_bounds("reader-context-menu").unwrap();
    let surface = visual.debug_bounds("material-reader-surface").unwrap();
    assert_eq!(menu.right() + gpui::px(8.), surface.right());
    assert_eq!(menu.bottom() + gpui::px(8.), surface.bottom());
    assert_eq!(menu.size.height, gpui::px(223.));
    assert!(visual.debug_bounds("reader-menu-formula-ocr").is_some());
    let quote = visual.debug_bounds("reader-menu-quote").unwrap();
    assert_eq!(quote.bottom() + gpui::px(7.), menu.bottom());

    // 面板比五行菜单还矮时，仍应在面板内滚动，不压住输入区。
    visual.simulate_resize(gpui::size(gpui::px(900.), gpui::px(420.)));
    cx.run_until_parked();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
    let short = visual.debug_bounds("material-reader-surface").unwrap();
    let clipped = visual.debug_bounds("reader-context-menu").unwrap();
    assert!(short.size.height < gpui::px(223.), "{short:?}");
    assert!(clipped.size.height > gpui::px(83.));
    assert_eq!(clipped.bottom() + gpui::px(8.), short.bottom());
    assert_eq!(
        visual
            .debug_bounds("reader-menu-copy-selection")
            .unwrap()
            .size
            .height,
        gpui::px(35.)
    );
    visual.simulate_event(gpui::ScrollEvent {
        position: clipped.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-300.))),
        ..Default::default()
    });
    cx.run_until_parked();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
    let last = visual
        .debug_bounds("reader-menu-quote")
        .expect("滚动后能到最后一项");
    assert!(last.bottom() <= clipped.bottom());
    visual.simulate_event(gpui::ScrollEvent {
        position: clipped.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(300.))),
        ..Default::default()
    });
    click_context_action(
        handle,
        &mut cx,
        "reader-menu-copy-selection",
        "copy-selection-icon",
    );
    handle
        .update(&mut cx, |view, _, cx| {
            let pane = view.reader_pane_of(view.active_chat.as_deref()).unwrap();
            assert!(
                pane.read(cx).state.selection_menu.is_none(),
                "有文字时点击复制应收起"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 选区操作栏是**内容宽的一条**，不是撑满 680 的通栏。
///
/// 用户 2026-12-08 看到的是"一排方块"。两个原因叠在一起：条目用了 `Button`
/// （自带底色与描边，一排下来像一串按钮），容器又被父级 `v_flex` 拉到 680 上限。
/// 这条量的是**后一半**：`self_start` 有没有生效。
///
/// 反向验过：去掉 `self_start` 之后宽度从 463 顶到 680，这条立刻红。
/// **它抓不到前一半**——把条目换回 `Button::small()`、`self_start` 留着，
/// 宽度只从 463 变 469，照样绿。按钮的底色是画出来的，`debug_bounds` 看不见；
/// 那一半只能靠人眼，见 change doc §12 的 S7 记录。
#[test]
fn the_selection_bar_is_a_pill_not_a_full_width_block() {
    let (mut cx, handle, dir) = ui("selection-bar-pill");
    let pdf = PathBuf::from(SAMPLE_PDF);
    handle
        .update(&mut cx, |view, _window, cx| view.import_file(pdf, cx))
        .unwrap();
    cx.run_until_parked();

    handle
        .update(&mut cx, |view, _window, cx| {
            view.reload_materials(cx);
            view.chrome = ViewChrome::Reader;
            view.test_open_reader_material(0, cx);
            view.reader_state_mut(cx).state.page_task = None;
            view.reader_state_mut(cx).state.page_loading = false;
            view.reader_state_mut(cx).state.reader_loading_range = None;
            view.reader_state_mut(cx).state.reader_zoom = 1.0;
            view.reader_state_mut(cx).state.reader_metrics = vec![(612.0, 792.0)];
            let id = view.materials[0].material.id.clone();
            view.reader_state_mut(cx).state.reader_metrics_material = Some(id.clone());
            view.reader_state_mut(cx).state.reader_pages_material = Some(id);
            view.reader_state_mut(cx).state.reader_pages = vec![fake_page(0)];
            view.reader_state_mut(cx).state.selection_text = "一段被选中的正文".into();
        })
        .unwrap();
    // 第一帧量视口，第二帧才有真实布局。
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let bounds = visual
        .debug_bounds("reader-selection-bar")
        .expect("选区条要带 debug_selector");

    assert!(
        bounds.size.width.as_f32() < 560.,
        "选区条被撑到 {:?}：`self_start` 没生效，它整条铺满了 680 的容器",
        bounds.size
    );
    assert!(
        bounds.size.height.as_f32() <= 60.,
        "选区条超过一行高了：{:?}",
        bounds
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 页签一个不剩的时候要有默认页，不能留一块空白。
///
/// 用户 2026-12-08：「所有页签都关闭的时候，应该有个默认页面」。
/// 默认是知识空间——它不依赖任何一本书或一个会话。
///
/// 反向验过：去掉 `page_content` 里那条 `tabs.is_empty()` 分支，这里
/// `knowledge-page` 就找不到了（会退回上一个页签留下的页面）。
#[test]
fn closing_the_last_tab_leaves_a_default_page() {
    let (mut cx, handle, dir) = ui("default-page");
    handle
        .update(&mut cx, |view, _window, cx| {
            view.tabs.clear();
            view.active_tab = 0;
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("project-list").is_some(),
        "页签全关了却没有默认页（知识页第一级 = 项目列表）"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 每个页面都必须还有顶栏。
///
/// 用户 2026-12-09：「材料和对话界面在标头能看到搜索，但知识里看不到是啥情况」。
/// 顶栏（全局搜索 / 面包屑 / 导入 / 新建对话）是**外壳**，不属于任何一个页面；
/// 材料库与对话因为多了副面板走另一条分支，知识/学习/设置那条分支里一句
/// `return` 把整个 chrome 一起返回掉了（`shell/mod.rs:1072-1083`）。
///
/// 这里量的是「元素在不在」：没挂进树就是 `None`，不是「尺寸为零」。
#[test]
fn every_page_keeps_the_top_bar_with_the_global_search() {
    let (mut cx, handle, dir) = ui("app-bar-every-page");
    for page in [
        super::WorkspacePage::Knowledge,
        super::WorkspacePage::Materials,
        super::WorkspacePage::Chat,
        super::WorkspacePage::Learning,
        super::WorkspacePage::Settings,
    ] {
        handle
            .update(&mut cx, |view, window, cx| view.go_to(page, window, cx))
            .unwrap();
        paint(handle, &mut cx);
        paint(handle, &mut cx);
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("app-bar").is_some(),
            "{page:?} 页没有顶栏——全局搜索、面包屑与导入按钮跟着一起没了"
        );
        assert!(
            visual.debug_bounds("status-bar").is_some(),
            "{page:?} 页没有状态栏"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 全局搜索不许压在红绿灯上。
///
/// 用户 2026-12-09：「把搜索框往右点，和关闭最小化那三个按钮有点重叠」。
/// 红绿灯的右边缘在 x≈68（`traffic_light_position` 16 + 间距 20×2 + 直径 12）；
/// 这里只钉「留出了空隙」这个不变式，不钉具体数值——数值可以在 84–92 之间调，
/// 但只要有人把它调回 72，这条会红。
#[test]
fn the_global_search_clears_the_traffic_lights() {
    let (mut cx, handle, dir) = ui("search-clears-lights");
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let bounds = visual
        .debug_bounds("global-search")
        .expect("顶栏应该有全局搜索");
    assert!(
        bounds.origin.x >= gpui::px(84.),
        "搜索框起点 x={}，离红绿灯（右边缘 ≈68）太近",
        bounds.origin.x
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 会话列表只属于对话空间。
///
/// 用户 2026-12-08：「为啥每个模块都能看到对话列表」。副面板回答的是
/// "这个空间里有什么"，不是一块全局收件箱。
#[test]
fn the_session_list_only_shows_on_the_chat_page() {
    let (mut cx, handle, dir) = ui("sessions-only-chat");
    handle
        .update(&mut cx, |view, window, cx| {
            view.go_to(super::WorkspacePage::Materials, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("nav-sessions").is_none(),
        "材料库里不该有会话列表"
    );

    let (mut cx2, handle2, dir2) = ui("sessions-on-chat");
    handle2
        .update(&mut cx2, |view, window, cx| {
            view.go_to(super::WorkspacePage::Chat, window, cx);
        })
        .unwrap();
    paint(handle2, &mut cx2);
    let mut visual2 = gpui::VisualTestContext::from_window(handle2.into(), &mut cx2);
    assert!(
        visual2.debug_bounds("nav-sessions").is_some(),
        "对话页应该有会话列表"
    );

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn dump_backdrop() {
    let (mut cx, handle, dir) = ui("dump-backdrop");
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    println!("BD night-sky = {:?}", visual.debug_bounds("night-sky"));
    println!("BD app-bar   = {:?}", visual.debug_bounds("app-bar"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 造一个临时项目并进去：知识页的第二级需要"有一个项目 + 一条正文"。
fn enter_scratch_project(
    view: &mut WorkspaceView,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<WorkspaceView>,
    dir: &std::path::Path,
) -> String {
    let root = dir.join("vault");
    std::fs::create_dir_all(&root).unwrap();
    let project = view
        .material
        .store()
        .create_project("临时项目", &root.to_string_lossy())
        .expect("建项目");
    // 先落到知识页：默认落点是对话，光有 current_project 不会渲染知识页。
    view.go_to(super::WorkspacePage::Knowledge, window, cx);
    view.reload_projects();
    view.enter_project(&project.id, window, cx);
    project.id
}

/// 在某个分组下建一个分组（对话框只收名字；父分组由左栏选中决定）。
fn create_group_via_dialog(
    view: &mut WorkspaceView,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<WorkspaceView>,
    parent: Option<&str>,
    name: &str,
) {
    view.select_group(parent.map(|p| p.to_string()), cx);
    view.open_new_group_dialog(window, cx);
    view.new_group
        .update(cx, |state, cx| state.set_value(name, window, cx));
    view.create_group_from_dialog(window, cx);
}

/// 阅读面板能开一个概念：读得到正文，改得动，存得上，**改不了状态**。
#[test]
fn a_concept_opens_in_the_reader_pane_and_saves_edits() {
    let (mut cx, handle, dir) = ui("reader-concept");
    let mut concept_id = String::new();
    let mut page_id = String::new();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            concept_id = view.rows[0].concept.id.clone();
            page_id = view.rows[0].page.as_ref().unwrap().id.clone();
            view.editor.update(cx, |state, cx| {
                state.set_value("# 群\n\n磁盘上的正文\n", window, cx)
            });
            view.save_page(cx);
            // 人确认过了：之后阅读器里改字不许把它退回「修改中」。
            let status_before = view
                .knowledge
                .get_concept(&concept_id)
                .unwrap()
                .unwrap()
                .status;
            assert_eq!(status_before, ueberneon_domain::ConceptStatus::Saved);

            let pane = view.reader_pane.clone();
            pane.update(cx, |pane, cx| {
                pane.state.open(
                    crate::app::reader_state::ReaderTab::concept(&concept_id, "群"),
                    0,
                );
                pane.ensure_concept_loaded(window, cx);
                assert_eq!(
                    pane.concept_body.read(cx).value().to_string(),
                    "# 群\n\n磁盘上的正文\n",
                    "阅读面板要读得到正文"
                );
                assert!(!pane.concept_dirty(cx), "刚载入是干净的");

                pane.concept_edit = true;
                pane.concept_body.update(cx, |state, cx| {
                    state.set_value("# 群\n\n阅读器里改的\n", window, cx)
                });
                assert!(pane.concept_dirty(cx));
                let saved = pane.save_concept(cx).expect("保存要成功");
                assert!(saved >= 2, "版本号要涨：{saved}");
                assert!(!pane.concept_dirty(cx), "保存后回到干净");
            });
        })
        .unwrap();

    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(
                view.knowledge.get_page_content(&page_id).unwrap().trim(),
                "# 群\n\n阅读器里改的",
                "写盘了"
            );
            assert_eq!(
                view.knowledge
                    .get_concept(&concept_id)
                    .unwrap()
                    .unwrap()
                    .status,
                ueberneon_domain::ConceptStatus::Saved,
                "阅读器里改字不许动状态"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 没点保存就发消息：对话里那条概念的改动先落盘、并记进这一轮要告诉 agent 的清单。
///
/// 用户 2026-12-10：「我没有保存，他回复 能看到当前保存的正文，看不到编辑历史」。
#[test]
fn sending_flushes_the_concept_edited_inside_the_conversation() {
    let (mut cx, handle, dir) = ui("chat-flush-concept");
    let mut session = String::new();
    let mut page_id = String::new();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            let concept_id = view.rows[0].concept.id.clone();
            page_id = view.rows[0].page.as_ref().unwrap().id.clone();
            view.editor.update(cx, |state, cx| {
                state.set_value("# 群\n\n磁盘上的正文\n", window, cx)
            });
            view.save_page(cx);
            session = view.active_chat.clone().expect("启动就有对话");

            // 对话里打开这条概念，改字但**不点保存**。
            view.material
                .store()
                .touch_session_concept(&session, &concept_id, Some(&concept_id), "测试")
                .unwrap();
            view.open_concept_in_chat_reader(&session, &concept_id, cx);
            let pane = view
                .chat_tabs
                .get(&session)
                .map(|chat| chat.reader_pane.clone())
                .expect("对话有阅读面板");
            pane.update(cx, |pane, cx| {
                pane.ensure_concept_loaded(window, cx);
                pane.concept_edit = true;
                pane.concept_body.update(cx, |state, cx| {
                    state.set_value("# 群\n\n对话里改的，还没保存\n", window, cx)
                });
                assert!(pane.concept_dirty(cx));
            });

            // 发送前的这一步由 `ask` 调；这里直接调它验行为。
            view.flush_chat_concept_edits(&session, cx);
        })
        .unwrap();

    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(
                view.knowledge.get_page_content(&page_id).unwrap().trim(),
                "# 群\n\n对话里改的，还没保存",
                "发消息就等于把这条落盘"
            );
            let store = view.material.store();
            let page = store.get_page(&page_id).unwrap().unwrap();
            let snapshot = store.saved_markdown(&page).unwrap().unwrap();
            assert!(snapshot.contains("磁盘上的正文"));
            assert!(!snapshot.contains("对话里改的"));
            let edits = view
                .material
                .store()
                .take_session_concept_edits(&session)
                .unwrap();
            assert_eq!(edits.len(), 1, "要记进这一轮告诉 agent 的清单");
            assert!(
                view.status.contains("已保存你在对话里改的"),
                "{}",
                view.status
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 发送前那一步必须真的挂在 `ask` 上（源码守卫：不能只留个没人调的方法）。
#[test]
fn ask_flushes_concept_edits_before_running() {
    let src = include_str!("chat.rs");
    let body = src
        .split("pub(in crate::app) fn ask(")
        .nth(1)
        .expect("ask 还在")
        .split("fn start_session(")
        .next()
        .unwrap();
    assert!(
        !body.contains("reader_collapsed = true"),
        "发送不能打断阅读"
    );
    assert!(
        body.contains("flush_chat_concept_edits(&session_id, cx)"),
        "ask 要在发送前把对话里的概念改动落盘"
    );
}

/// 概念已经不在那份材料清单里了（用户 2026-12-12）：它在自己那条上，
/// 点开落在**对话自己的**阅读面板，不是独立窗口。
#[test]
fn the_concept_lane_opens_the_chat_hosted_reader() {
    let (mut cx, handle, dir) = ui("dock-concepts");
    let mut session = String::new();
    let mut concept_id = String::new();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            concept_id = view.rows[0].concept.id.clone();
            session = view.active_chat.clone().expect("启动就有对话");
            // 模拟 Agent 在对话里改过它（工具会写这一行）。
            view.material
                .store()
                .touch_session_concept(&session, &concept_id, None, "群")
                .unwrap();
            // 回到对话页（open_concept 把页面切到知识页了），把清单也打开。
            view.go_to(super::WorkspacePage::Chat, window, cx);
            if let Some(chat) = view.chat_mut() {
                chat.directory.open = Some(directory::Kind::Material);
                chat.reader_collapsed = false;
            }
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let lane: &'static str = Box::leak(format!("chat-concept-lane:{concept_id}").into_boxed_str());
    let old_row: &'static str =
        Box::leak(format!("dock-pick-concept:{concept_id}").into_boxed_str());
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("dock-material-picker").is_some(),
        "清单本身要在树里（否则后面的断言没有意义）"
    );
    assert!(
        visual.debug_bounds(old_row).is_none(),
        "材料清单里不许再出现概念行"
    );
    assert!(
        visual.debug_bounds("chat-concept-strip").is_some(),
        "概念要在自己那条上"
    );

    assert!(visual.debug_bounds(lane).is_none());
    handle
        .update(&mut cx, |view, _, cx| {
            view.chat_mut().unwrap().directory.open = Some(directory::Kind::Concept);
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("dock-material-picker").is_none());
    // 点它：落在对话自己的阅读面板（host = Chat），不是独立窗口。
    let target = visual.debug_bounds(lane).expect("有这一条").center();
    visual.simulate_click(target, gpui::Modifiers::default());
    visual.update(|window, cx| window.draw(cx).clear(cx));
    handle
        .update(&mut cx, |view, _, cx| {
            let pane = view
                .chat_tabs
                .get(&session)
                .map(|chat| chat.reader_pane.clone())
                .expect("对话有阅读面板");
            let is_concept = pane.read(cx).state.active_is_concept();
            assert!(is_concept, "点开之后对话的阅读面板里要有一个概念页签");
            assert!(view.reader_window.is_none(), "不许开独立阅读窗口");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 只有**对话内**的概念编辑才攒给下一轮；知识页/独立阅读窗口的修改不攒。
#[test]
fn only_the_chat_hosted_reader_reports_concept_edits() {
    let (mut cx, handle, dir) = ui("reader-concept-edits");
    let mut concept_id = String::new();
    let mut session = String::new();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            concept_id = view.rows[0].concept.id.clone();
            view.editor.update(cx, |state, cx| {
                state.set_value("# 群\n\n正文\n", window, cx)
            });
            view.save_page(cx);

            // ① 独立阅读窗口那份面板（host = Window）：改了**不**记。
            let pane = view.reader_pane.clone();
            pane.update(cx, |pane, cx| {
                pane.state.open(
                    crate::app::reader_state::ReaderTab::concept(&concept_id, "群"),
                    0,
                );
                pane.ensure_concept_loaded(window, cx);
                pane.concept_body.update(cx, |state, cx| {
                    state.set_value("# 群\n\n窗口里改的\n", window, cx)
                });
                pane.save_concept(cx).unwrap();
            });
        })
        .unwrap();

    handle
        .update(&mut cx, |view, _, _| {
            session = view.active_chat.clone().expect("启动就有对话");
            assert!(
                view.material
                    .store()
                    .take_session_concept_edits(&session)
                    .unwrap()
                    .is_empty(),
                "独立阅读窗口里的修改不许进上下文"
            );
        })
        .unwrap();

    // ② 某个对话自己的阅读面板（host = Chat）：改了要记。
    handle
        .update(&mut cx, |view, window, cx| {
            let pane = view
                .chat_tabs
                .get(&session)
                .map(|chat| chat.reader_pane.clone())
                .expect("对话有自己的阅读面板");
            pane.update(cx, |pane, cx| {
                pane.state.open(
                    crate::app::reader_state::ReaderTab::concept(&concept_id, "群"),
                    0,
                );
                pane.ensure_concept_loaded(window, cx);
                pane.concept_body.update(cx, |state, cx| {
                    state.set_value("# 群\n\n对话里改的\n", window, cx)
                });
                pane.save_concept(cx).unwrap();
                assert!(
                    matches!(
                        pane.state.host,
                        crate::app::reader_state::ReaderHost::Chat(_)
                    ),
                    "这个面板应该是对话宿主"
                );
                assert!(
                    !pane.concept_dirty(cx),
                    "保存后应回到干净（否则说明没写进去）"
                );
            });
        })
        .unwrap();

    handle
        .update(&mut cx, |view, _, _| {
            let edits = view
                .material
                .store()
                .take_session_concept_edits(&session)
                .unwrap();
            assert_eq!(edits.len(), 1, "对话里的编辑要攒下来");
            assert!(
                edits[0].after_body.contains("对话里改的"),
                "{:?}",
                edits[0].after_body
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开一个概念**不**往 `session_concepts` 写：那张表只记正文写入，
/// 于是它的 `updated_at` 就是编辑时间（用户 2026-12-12）。
///
/// 以前 `open_concept_in_chat_reader` 会 `touch` 一行，结果「点开看一眼」也能
/// 把一条顶到概念条最前面——这正是这次要拆掉的行为。
#[test]
fn opening_a_concept_does_not_touch_session_concepts() {
    let (mut cx, handle, dir) = ui("concept-open-no-touch");
    let mut concept_id = String::new();
    let mut session = String::new();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            concept_id = view.rows[0].concept.id.clone();
            session = view.active_chat.clone().expect("启动就有对话");
            view.go_to(super::WorkspacePage::Chat, window, cx);
            assert!(
                !view.open_concept_in_chat_reader(&session, &concept_id, cx),
                "未在本次对话编辑过的概念不允许打开"
            );
        })
        .unwrap();

    handle
        .update(&mut cx, |view, _, _| {
            let rows = view.material.store().session_concepts(&session).unwrap();
            assert!(
                rows.is_empty(),
                "打开页签不许记账（否则排序被「碰过」污染）：{:?}",
                rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>()
            );
        })
        .unwrap();
    handle
        .update(&mut cx, |view, _, cx| {
            let store = view.material.store_arc();
            let page = store.get_page(&concept_id).unwrap().unwrap();
            let other = view
                .knowledge
                .create_concept_in(page.project_id.as_deref().unwrap(), "", "环")
                .unwrap();
            store
                .touch_session_concept(&session, &concept_id, Some(&concept_id), "群")
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
            store
                .touch_session_concept(&session, &other.id, Some(&other.id), "环")
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(view.open_concept_in_chat_reader(&session, &concept_id, cx));
            let rows = store.session_concepts(&session).unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(
                rows[0].concept_id, other.id,
                "浏览较早一项不能刷新其编辑时间"
            );
            assert_eq!(rows[1].concept_id, concept_id);
            assert!(view.edited_concepts("other-session", cx).is_empty());
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 在对话阅读面板里**保存正文**才算"编辑过"：`session_concepts` 里它排到最前
/// （表里 `updated_at` 就是编辑时间，概念条直接按它倒序 — 用户 2026-12-12）。
#[test]
fn editing_a_concept_in_the_chat_bumps_its_edit_time() {
    let (mut cx, handle, dir) = ui("concept-edit-touch");
    let mut concept_id = String::new();
    let mut other_id = String::new();
    let mut session = String::new();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            for title in ["群", "环"] {
                view.new_concept
                    .update(cx, |state, cx| state.set_value(title, window, cx));
                view.create_concept_in_project(window, cx);
            }
            concept_id = view.rows[0].concept.id.clone();
            other_id = view.rows[1].concept.id.clone();
            session = view.active_chat.clone().expect("启动就有对话");
            // 模拟 agent 早一步碰过另一条：它应该被这次编辑顶下去。
            view.material
                .store()
                .touch_session_concept(&session, &other_id, None, "环")
                .unwrap();
        })
        .unwrap();

    // 两次写入必需隔开，否则同一时刻的 RFC3339 会打平。
    std::thread::sleep(std::time::Duration::from_millis(5));

    handle
        .update(&mut cx, |view, window, cx| {
            let pane = view
                .chat_tabs
                .get(&session)
                .map(|chat| chat.reader_pane.clone())
                .expect("对话有自己的阅读面板");
            pane.update(cx, |pane, cx| {
                pane.state.open(
                    crate::app::reader_state::ReaderTab::concept(&concept_id, "群"),
                    0,
                );
                pane.ensure_concept_loaded(window, cx);
                pane.concept_body.update(cx, |state, cx| {
                    state.set_value("# 群\n\n对话里改的\n", window, cx)
                });
            });
            assert!(
                view.edited_concepts(&session, cx).contains_key(&concept_id),
                "草稿应可从目录找回"
            );
            pane.update(cx, |pane, cx| pane.save_concept(cx).unwrap());
            view.close_chat_reader_tab(&session, 0, cx);
            assert!(pane.read(cx).state.tabs.is_empty());
            assert!(
                view.edited_concepts(&session, cx).contains_key(&concept_id),
                "已保存记录不随阅读页关闭消失"
            );
            view.open_chat_session("isolated", window, cx);
            assert!(!view.open_concept_in_chat_reader("isolated", &concept_id, cx));
            assert!(view.edited_concepts("isolated", cx).is_empty());
            view.open_chat_session(&session, window, cx);
            assert!(view.open_concept_in_chat_reader(&session, &concept_id, cx));
        })
        .unwrap();

    handle
        .update(&mut cx, |view, _, _| {
            let rows = view.material.store().session_concepts(&session).unwrap();
            assert_eq!(rows.len(), 2, "保存之后表里应该有两条");
            assert_eq!(
                rows[0].concept_id, concept_id,
                "刚编辑过的那条要排在最前（排序 = 编辑时间倒序）"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 没在这段对话里编辑过的概念 → 整条不存在（不占像素、不留空位、无引导语）。
#[test]
fn no_edits_means_no_concept_strip() {
    let (mut cx, handle, dir) = ui("concept-strip-empty");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            // 概念存在、项目也有，但这段对话里没有任何一条正文被写过。
            view.go_to(super::WorkspacePage::Chat, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("chat-concept-strip").is_none(),
        "没编辑过就该整条不画（常驻的东西一出现就应该是有内容的）"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 概念条只列**这段对话编辑过**的那几条：没碰过的不出现（不是“项目里所有概念”）。
#[test]
fn the_concept_strip_lists_only_concepts_edited_here() {
    let (mut cx, handle, dir) = ui("concept-strip-only-edited");
    let mut edited = String::new();
    let mut untouched = String::new();
    let mut session = String::new();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            for title in ["群", "环"] {
                view.new_concept
                    .update(cx, |state, cx| state.set_value(title, window, cx));
                view.create_concept_in_project(window, cx);
            }
            edited = view.rows[0].concept.id.clone();
            untouched = view.rows[1].concept.id.clone();
            session = view.active_chat.clone().expect("启动就有对话");
            // 只让其中一条算“在这段对话里被写过”。
            view.material
                .store()
                .touch_session_concept(&session, &edited, None, "群")
                .unwrap();
            view.go_to(super::WorkspacePage::Chat, window, cx);
            view.chat_mut().unwrap().directory.open = Some(directory::Kind::Concept);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let edited_lane: &'static str =
        Box::leak(format!("chat-concept-lane:{edited}").into_boxed_str());
    let untouched_lane: &'static str =
        Box::leak(format!("chat-concept-lane:{untouched}").into_boxed_str());
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("chat-concept-strip").is_some(),
        "有条目时这条要在树里"
    );
    assert!(
        visual.debug_bounds(edited_lane).is_some(),
        "编辑过的那条要出现"
    );
    assert!(
        visual.debug_bounds(untouched_lane).is_none(),
        "没碰过的概念不许上这条"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 圆点只说“这一条正开着、而且还有没保存的改动”；保存后它消失。
#[test]
fn a_dirty_concept_tab_shows_the_dot() {
    let (mut cx, handle, dir) = ui("concept-strip-dirty-dot");
    let mut concept_id = String::new();
    let mut session = String::new();

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |state, cx| state.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            concept_id = view.rows[0].concept.id.clone();
            session = view.active_chat.clone().expect("启动就有对话");
            view.material
                .store()
                .touch_session_concept(&session, &concept_id, None, "群")
                .unwrap();
            view.go_to(super::WorkspacePage::Chat, window, cx);
            view.open_concept_in_chat_reader(&session, &concept_id, cx);
            // 打开但没改：不该有圆点。
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let dot: &'static str = Box::leak(format!("chat-concept-dirty:{concept_id}").into_boxed_str());
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds(dot).is_none(),
            "刚打开、还没改，不该有未保存圆点"
        );
    }

    handle
        .update(&mut cx, |view, window, cx| {
            let pane = view
                .chat_tabs
                .get(&session)
                .map(|chat| chat.reader_pane.clone())
                .expect("对话有自己的阅读面板");
            pane.update(cx, |pane, cx| {
                pane.concept_body.update(cx, |state, cx| {
                    state.set_value("# 群\n\n改了还没存\n", window, cx)
                });
            });
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds(dot).is_some(),
            "改了没保存，圆点要出现（这是这条上唯一能看出“改完没存”的地方）"
        );
    }

    handle
        .update(&mut cx, |view, _window, cx| {
            let pane = view
                .chat_tabs
                .get(&session)
                .map(|chat| chat.reader_pane.clone())
                .expect("对话有自己的阅读面板");
            pane.update(cx, |pane, cx| {
                pane.save_concept(cx).unwrap();
            });
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds(dot).is_none(), "保存之后圆点就要消失");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 阅读器里的概念视图**没有**状态切换：状态只在知识页改（D-layout 的权限切分）。
///
/// 源码级守卫：写行为断言要真开第二个窗口；这条只锁"那一块视图里没有状态动作"。
#[test]
fn the_reader_concept_view_offers_no_status_switch() {
    let src = include_str!("reader_pane.rs");
    let start = src.find("fn concept_view(").expect("阅读器的概念视图还在");
    let body = &src[start..];
    for forbidden in [
        "promote_concept",
        "mark_concept_saved",
        "set_concept_status",
    ] {
        assert!(
            !body.contains(forbidden),
            "阅读器里不许出现 `{forbidden}`——状态只能在知识页改"
        );
    }
}

/// 知识页有自己的页签条，窗口那条在这里不画（`docs/decisions/0012`）。
#[test]
fn the_knowledge_page_draws_no_window_tabs() {
    let (mut cx, handle, dir) = ui("kn-tabs-only");
    handle
        .update(&mut cx, |view, window, cx| {
            view.go_to(super::WorkspacePage::Knowledge, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("tab-strip").is_none(),
            "知识页不该再画窗口级页签条"
        );
        assert!(
            visual.debug_bounds("project-list").is_some(),
            "知识页第一级是项目列表"
        );
    }

    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("knowledge-tabs").is_some(),
        "进了项目就该有知识页自己的页签条"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 关掉最后一个概念页签 → 空态（不是留着上一个概念的正文）。
#[test]
fn closing_the_last_concept_tab_shows_the_empty_state() {
    let (mut cx, handle, dir) = ui("kn-empty");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            let project_id = view.current_project.clone().unwrap();
            // 概念必须落在项目里：项目视图只列本项目的概念（2026-12-09）。
            let concept = view
                .knowledge
                .create_concept_in(&project_id, "", "伽罗瓦群")
                .expect("建概念");
            view.reload(window, cx);
            let ix = view
                .rows
                .iter()
                .position(|row| row.concept.id == concept.id)
                .expect("列表里要有它");
            view.open_concept(ix, window, cx);
            assert_eq!(view.knowledge_tabs.len(), 1);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("knowledge-empty").is_none(),
            "打开着概念时不该是空态"
        );
    }

    handle
        .update(&mut cx, |view, _window, cx| {
            let id = view.knowledge_tabs[0].clone();
            view.close_concept_tab(&id, cx);
            assert!(view.knowledge_tabs.is_empty());
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("knowledge-empty").is_some(),
        "关掉最后一个页签要回到空态"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 知识页第一级：项目卡片，点进去是项目内的树。
#[test]
fn the_project_cards_enter_their_project() {
    let (mut cx, handle, dir) = ui("project-cards");
    let project_id = handle
        .update(&mut cx, |view, window, cx| {
            view.go_to(super::WorkspacePage::Knowledge, window, cx);
            let root = dir.join("vault");
            std::fs::create_dir_all(&root).unwrap();
            let project = view
                .material
                .store()
                .create_project("笔记", &root.to_string_lossy())
                .expect("建项目");
            view.reload_projects();
            cx.notify();
            project.id
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("project-card-0").is_some(),
            "项目列表里要有卡片（名字 + 真实路径）"
        );
        assert!(visual.debug_bounds("project-list").is_some());
    }

    handle
        .update(&mut cx, |view, window, cx| {
            view.enter_project(&project_id, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("knowledge-tabs").is_some(),
        "点卡片之后是项目内（有自己的页签条）"
    );
    assert!(visual.debug_bounds("project-list").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 「＋」弹框：名称 + 位置 → 文件真的落在那个分组里。
#[test]
fn creating_from_the_dialog_writes_into_the_chosen_folder() {
    let (mut cx, handle, dir) = ui("kn-dialog-create");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.open_new_concept_dialog(window, cx);
            assert_eq!(
                view.knowledge_dialog,
                Some(super::KnowledgeDialog::NewConcept)
            );
            view.select_group(Some("math/algebra".into()), cx);
            view.new_concept
                .update(cx, |state, cx| state.set_value("伽罗瓦群", window, cx));
            view.create_concept_in_project(window, cx);
            assert!(view.knowledge_dialog.is_none(), "创建完要关掉弹框");
        })
        .unwrap();
    paint(handle, &mut cx);

    let expected = dir.join("vault/math/algebra/伽罗瓦群.md");
    assert!(expected.is_file(), "文件要落在 {}：", expected.display());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 知识页不再有「详情」与右栏属性检查器（用户 2026-12-09：直接不要）。
#[test]
fn the_knowledge_page_source_has_no_inspector() {
    let source = std::fs::read_to_string("src/app/pages/knowledge.rs").unwrap_or_default();
    assert!(
        !source.contains("attributes_pane"),
        "右栏属性检查器还在源码里"
    );
    assert!(
        !source.contains(".label(\"详情\")"),
        "「详情」按钮还在源码里"
    );
}

/// 导入材料 / 新对话不该出现在知识页顶栏。
#[test]
fn import_and_new_chat_hide_on_the_knowledge_page() {
    let (mut cx, handle, dir) = ui("appbar-knowledge");
    handle
        .update(&mut cx, |view, window, cx| {
            view.go_to(super::WorkspacePage::Knowledge, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(visual.debug_bounds("app-bar").is_some(), "顶栏本身要在");
        assert!(
            visual.debug_bounds("app-import").is_none(),
            "知识页不该有「导入材料」"
        );
        assert!(
            visual.debug_bounds("app-new-chat").is_none(),
            "知识页不该有「新对话」"
        );
    }
    handle
        .update(&mut cx, |view, window, cx| {
            view.go_to(super::WorkspacePage::Materials, window, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("app-import").is_none()
            && visual.debug_bounds("library-open-import").is_some(),
        "仅在材料库内部提供文件选择"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 新建一个空项目，左栏就是空的。
///
/// 用户 2026-12-09：「我新建一个项目咋还能看到甲乙两个概念」——
/// `reload` 当时用的是全局概念列表。
#[test]
fn a_new_project_starts_with_an_empty_concept_list() {
    let (mut cx, handle, dir) = ui("project-scope");
    handle
        .update(&mut cx, |view, window, cx| {
            // 第一个项目：一个概念。之后建的第二个项目必须是空的。
            enter_scratch_project(view, window, cx, &dir);
            let concept = view.knowledge.create_concept("伽罗瓦群", None).unwrap();
            let project_id = view.current_project.clone().unwrap();
            view.knowledge
                .create_concept_in(&project_id, "", "基本群")
                .unwrap();
            view.reload(window, cx);
            assert!(!view.rows.is_empty());

            let other = dir.join("other");
            std::fs::create_dir_all(&other).unwrap();
            let second = view
                .material
                .store()
                .create_project("空项目", &other.to_string_lossy())
                .unwrap();
            let _ = concept;
            view.enter_project(&second.id, window, cx);
            assert!(
                view.rows.is_empty(),
                "空项目里不该看见别的项目的概念：{:?}",
                view.rows
                    .iter()
                    .map(|row| row.concept.title.clone())
                    .collect::<Vec<_>>()
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 分类可以单独建：目录建了就出现在左栏，哪怕里面一个概念都没有。
#[test]
fn creating_a_group_lists_it_even_when_empty() {
    let (mut cx, handle, dir) = ui("kn-group");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.open_new_group_dialog(window, cx);
            assert_eq!(
                view.knowledge_dialog,
                Some(super::KnowledgeDialog::NewGroup)
            );
            view.new_group
                .update(cx, |state, cx| state.set_value("math", window, cx));
            view.create_group_from_dialog(window, cx);
            // 子分组：接着选中 math 再建 algebra。
            create_group_via_dialog(view, window, cx, Some("math"), "algebra");
            assert!(view.knowledge_dialog.is_none());
            assert!(
                view.group_rows.iter().any(|group| group == "math/algebra"),
                "空分组也要进树：{:?}",
                view.group_rows
            );
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("group-row:math/algebra").is_some(),
        "空分组也要画在树里"
    );
    assert!(dir.join("vault/math/algebra").is_dir());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 同名分组要被拒绝：弹框留着、给出原因，不能谎报「已建分组」。
#[test]
fn creating_a_group_twice_reports_it_exists() {
    let (mut cx, handle, dir) = ui("kn-group-dup");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            create_group_via_dialog(view, window, cx, None, "algebra");
            assert!(view.knowledge_dialog.is_none(), "第一次该成功");

            // 同名再来一次。
            create_group_via_dialog(view, window, cx, None, "algebra");

            assert_eq!(
                view.knowledge_dialog,
                Some(super::KnowledgeDialog::NewGroup),
                "失败时弹框要留着，不能关掉让人以为成了"
            );
            let error = view.knowledge_error.clone().unwrap_or_default();
            assert!(error.contains("已经存在"), "{error}");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 左栏「＋」是一个菜单，两项都在；删掉的那个尾部入口不该回来。
#[test]
fn the_plus_opens_a_menu_with_concept_and_group() {
    let (mut cx, handle, dir) = ui("kn-plus-menu");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.open_new_menu(window, cx);
            assert!(view.new_menu_at.is_some(), "＋ 要弹出菜单");
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("new-concept-menu").is_some(),
        "菜单里要有「新建概念」"
    );
    assert!(
        visual.debug_bounds("new-group-menu").is_some(),
        "菜单里要有「新建分组」"
    );
    assert!(
        visual.debug_bounds("new-group").is_none(),
        "列表尾部那个「＋ 新建分组」应该已经删掉"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 点分组只改「新建落点」：不打开概念、不动正文、不关页签。
#[test]
fn selecting_a_group_does_not_open_a_concept() {
    let (mut cx, handle, dir) = ui("kn-group-select");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.select_group(Some("代数".into()), cx);
            for title in ["伽罗瓦群", "基"] {
                view.new_concept
                    .update(cx, |state, cx| state.set_value(title, window, cx));
                view.create_concept_in_project(window, cx);
            }
            view.open_concept(0, window, cx);
            let opened = view.knowledge_active.clone();
            let selected = view.selected;
            let body = view.editor.read(cx).value().to_string();
            assert_eq!(
                view.current_group.as_deref(),
                Some("代数"),
                "打开概念会同步分组"
            );

            view.select_group(Some("拓扑".into()), cx);
            assert_eq!(view.current_group.as_deref(), Some("拓扑"));
            assert_eq!(view.selected, selected, "选中行不跟着走");
            assert_eq!(view.knowledge_active, opened, "页签不跟着走");
            assert_eq!(view.editor.read(cx).value().to_string(), body, "正文不动");

            // 新建的落点就是这里（对话框只要名字，地址跟着选中的分组）。
            view.open_new_concept_dialog(window, cx);
            assert_eq!(view.current_group.as_deref(), Some("拓扑"));
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 同一层的两个分组都得能点。
///
/// 曾经按**深度**给分组行取 id（`("group", depth)`）：同一层有两个分组时 id
/// 撞在一起，后画的那个点不动（用户 2026-12-10 报「无法点击分组」）。
#[test]
fn sibling_groups_at_the_same_depth_are_both_clickable() {
    let (mut cx, handle, dir) = ui("kn-group-siblings");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            for (parent, name) in [(None, "math"), (Some("math"), "algebra"), (None, "physics")] {
                create_group_via_dialog(view, window, cx, parent, name);
            }
            view.select_group(None, cx);
        })
        .unwrap();
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let physics = visual
        .debug_bounds("group-row:physics")
        .expect("第二个同层分组也要画出来");
    visual.simulate_click(physics.center(), gpui::Modifiers::default());
    visual.update(|window, cx| window.draw(cx).clear(cx));

    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(
                view.current_group.as_deref(),
                Some("physics"),
                "同层的第二个分组也得点得动"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 真去点分组行：它要能选中（不是只有函数能调）。
///
/// 用户 2026-12-10 报「无法点击分组」——直接调 `select_group` 的测试对这种事
/// 完全不敏感，必须点到行上。
#[test]
fn clicking_a_group_row_selects_it() {
    let (mut cx, handle, dir) = ui("kn-group-click");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_group
                .update(cx, |state, cx| state.set_value("math/algebra", window, cx));
            view.create_group_from_dialog(window, cx);
            view.select_group(None, cx);
        })
        .unwrap();
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let bounds = visual
        .debug_bounds("group-row:math")
        .expect("分组行要带 debug_selector");
    visual.simulate_click(bounds.center(), gpui::Modifiers::default());
    visual.update(|window, cx| window.draw(cx).clear(cx));

    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(
                view.current_group.as_deref(),
                Some("math"),
                "点分组行要选中它"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 折叠一个分组：它的子分组与概念都不画；解开的祖先仍画着。
#[test]
fn a_collapsed_group_hides_its_children() {
    let (mut cx, handle, dir) = ui("kn-group-collapse");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_group
                .update(cx, |state, cx| state.set_value("math/algebra", window, cx));
            view.create_group_from_dialog(window, cx);
            view.toggle_group_collapsed("math", cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("group-row:math").is_some(),
        "被折叠的那一层自己还画着"
    );
    assert!(
        visual.debug_bounds("group-row:math/algebra").is_none(),
        "折叠之后子分组不画"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 弹框的「创建」按钮必须真的收得到点击。
///
/// 2026-12-10 用户报「创建按钮没有反应」：浮层少了 `.occlude()`，点击穿到下面的
/// 页面上，按钮画着、按着不动。这条真去点（`simulate_click`），不是直接调动作函数——
/// 直接调函数永远绿，正好漏掉这类 bug。
#[test]
fn clicking_create_in_the_dialog_actually_creates() {
    let (mut cx, handle, dir) = ui("kn-dialog-click");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.open_new_concept_dialog(window, cx);
            view.select_group(Some("math/algebra".into()), cx);
            view.new_concept
                .update(cx, |state, cx| state.set_value("伽罗瓦群", window, cx));
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);

    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let button = visual
        .debug_bounds("kn-dialog-create")
        .expect("创建按钮要带 debug_selector");
    let click = button.center();
    visual.simulate_click(click, gpui::Modifiers::default());
    visual.update(|window, cx| window.draw(cx).clear(cx));

    let expected = dir.join("vault/math/algebra/伽罗瓦群.md");
    assert!(
        expected.is_file(),
        "点了创建却没写文件——点击没到按钮上：{}",
        expected.display()
    );
    assert!(
        visual.debug_bounds("knowledge-dialog").is_none(),
        "创建完弹框要关掉"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 打开弹框就把光标放进名称框；空名字点「创建」要有话说，不能静默。
///
/// 2026-12-10 用户报「创建按钮没有反应」：对话框打开后输入框没拿到焦点，
/// 敲的字没人接，点「创建」时标题是空的 —— 函数直接 return，屏幕上一动不动。
#[test]
fn the_new_concept_dialog_focuses_its_name_and_explains_an_empty_submit() {
    let (mut cx, handle, dir) = ui("kn-dialog-focus");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.open_new_concept_dialog(window, cx);
            assert!(
                view.new_concept
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window),
                "打开弹框就要把光标放进名称框"
            );

            // 名字是空的：点创建必须给出原因，并且弹框还开着。
            view.create_concept_in_project(window, cx);
            assert_eq!(
                view.knowledge_error.as_deref(),
                Some("名称不能为空"),
                "空名字要说话"
            );
            assert_eq!(
                view.knowledge_dialog,
                Some(super::KnowledgeDialog::NewConcept),
                "失败不该把弹框关掉"
            );
        })
        .unwrap();
    paint(handle, &mut cx);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目录选择器：选一个文件夹 → 回填到「新建项目」的目录栏。
///
/// 组件是通用的（`folder_picker.rs`），这里只验 `PickerTarget::ProjectRoot` 这条路。
#[test]
fn choosing_a_folder_fills_the_new_project_dialog() {
    let (mut cx, handle, dir) = ui("picker-fill");
    let target = dir.join("vault");
    std::fs::create_dir_all(&target).unwrap();
    handle
        .update(&mut cx, |view, window, cx| {
            view.open_new_project_dialog(window, cx);
            view.open_picker(
                crate::app::folder_picker::PickerTarget::ProjectRoot,
                Some(dir.clone()),
                window,
                cx,
            );
            assert!(view.picker.is_some(), "选择器要打开");
            view.picker_select(target.clone(), cx);
            view.picker_choose(window, cx);
            assert!(view.picker.is_none(), "选完要关掉");
        })
        .unwrap();
    handle
        .update(&mut cx, |view, _window, cx| {
            assert_eq!(
                view.project_root.read(cx).value().to_string(),
                target.to_string_lossy(),
                "选中的文件夹要回填到目录栏"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 项目里 / 项目自己 / 包着项目的目录，选择器要提前挡住并说清理由。
#[test]
fn the_picker_refuses_folders_that_cannot_be_projects() {
    let (mut cx, handle, dir) = ui("picker-blocked");
    handle
        .update(&mut cx, |view, window, cx| {
            let root = dir.join("vault");
            std::fs::create_dir_all(root.join("algebra")).unwrap();
            let project = view
                .material
                .store()
                .create_project("笔记", &root.to_string_lossy())
                .unwrap();
            view.reload_projects();
            view.open_picker(
                crate::app::folder_picker::PickerTarget::ProjectRoot,
                Some(dir.clone()),
                window,
                cx,
            );

            // 项目自己
            view.picker_select(root.clone(), cx);
            assert!(view.picker.as_ref().unwrap().selected.is_none());
            assert!(
                view.picker
                    .as_ref()
                    .unwrap()
                    .notice
                    .as_deref()
                    .is_some_and(|text| text.contains("已经是一个项目")),
                "要点名它已经是项目"
            );

            // 项目里面
            view.picker_select(root.join("algebra"), cx);
            assert!(view.picker.as_ref().unwrap().selected.is_none());
            assert!(
                view.picker
                    .as_ref()
                    .unwrap()
                    .notice
                    .as_deref()
                    .is_some_and(|text| text.contains("不能嵌套")),
                "要点名不能嵌套"
            );

            // 能选的地方照常能选。
            view.picker_select(dir.clone(), cx);
            let _ = project;
            let _ = cx;
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 列表不许压在底栏上。
///
/// 2026-12-10 实机截图里正是这个形状：滚动区没有 `min_h(0)`，按内容撑高，
/// 把底栏（新建文件夹 / 取消 / 选择文件夹）整个盖住，按钮点不到。
#[test]
fn the_picker_list_never_paints_over_the_footer() {
    let (mut cx, handle, dir) = ui("picker-overflow");
    // 造 40 个目录，一定能撑出滚动。
    for index in 0..40 {
        std::fs::create_dir_all(dir.join(format!("dir-{index:02}"))).unwrap();
    }
    handle
        .update(&mut cx, |view, window, cx| {
            view.open_picker(
                crate::app::folder_picker::PickerTarget::ProjectRoot,
                Some(dir.clone()),
                window,
                cx,
            );
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let list = visual.debug_bounds("picker-list").expect("列表");
    let footer = visual.debug_bounds("picker-footer").expect("底栏");
    assert!(
        f32::from(list.bottom()) <= f32::from(footer.top()) + 1.0,
        "列表底 {:.1} 压到了底栏顶 {:.1}",
        f32::from(list.bottom()),
        f32::from(footer.top())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 空文件夹可以选：底栏可直接选当前文件夹。
///
/// 用户 2026-12-10：「空文件夹可以选择，选择就是选择当前文件夹」。
#[test]
fn an_empty_folder_offers_itself_for_selection() {
    let (mut cx, handle, dir) = ui("picker-empty");
    let empty = dir.join("empty-vault");
    std::fs::create_dir_all(&empty).unwrap();
    handle
        .update(&mut cx, |view, window, cx| {
            view.open_picker(
                crate::app::folder_picker::PickerTarget::ProjectRoot,
                Some(empty.clone()),
                window,
                cx,
            );
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds("picker-current").is_some(),
            "空目录要提供选择当前文件夹的按钮"
        );
    }
    handle
        .update(&mut cx, |view, window, cx| {
            view.picker_select(empty.clone(), cx);
            assert!(
                view.picker.as_ref().unwrap().selected.is_some(),
                "空文件夹也要能选中"
            );
            view.picker_choose(window, cx);
        })
        .unwrap();
    handle
        .update(&mut cx, |view, _window, cx| {
            assert_eq!(
                view.project_root.read(cx).value().to_string(),
                empty.to_string_lossy()
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reply_folds_are_independent_between_discussion_and_reading() {
    const ANSWER: &str = "OK\n## 推理与论证的关键步骤以及每一步所需的前提条件\n详细解释";
    let (mut cx, handle, dir) = ui("fold-reply");
    handle
        .update(&mut cx, |view, _, cx| {
            let chat = view.chat_mut().unwrap();
            for (id, role, body) in [
                ("first", "user", "旧问题"),
                ("old", "assistant", "旧回答"),
                ("question", "user", "提问"),
                ("answer", "assistant", ANSWER),
            ] {
                chat.messages.push(RenderedTurn {
                    id: id.into(),
                    role: role.into(),
                    content: body.into(),
                    process: vec![],
                    citations: vec![],
                    links: Default::default(),
                });
            }
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("reply-full-answer-body-3").is_some());
    let section = "reply-full-answer-section-3";
    for expanded in [false, true] {
        let bounds = visual.debug_bounds(section).unwrap();
        assert!(
            bounds.size.height
                > visual
                    .debug_bounds("reply-full-answer")
                    .unwrap()
                    .size
                    .height
        );
        visual.simulate_mouse_move(bounds.center(), None, gpui::Modifiers::default());
        visual.simulate_click(bounds.center(), gpui::Modifiers::default());
        for ms in [0, 500, 500, 1000] {
            if expanded && ms == 0 {
                visual.simulate_mouse_move(
                    gpui::point(px(1.), px(1.)),
                    None,
                    gpui::Modifiers::default(),
                );
            }
            visual
                .background_executor
                .advance_clock(std::time::Duration::from_millis(ms));
            visual.run_until_parked();
            let start = std::time::Instant::now();
            visual.update(|w, cx| w.draw(cx).clear(cx));
            eprintln!(
                "分节 expanded={expanded} 移开={expanded} 时钟推进={ms}ms 重绘={:?}",
                start.elapsed()
            );
            assert_eq!(
                visual.debug_bounds("reply-full-answer-body-3").is_some(),
                expanded
            );
            assert!(visual.debug_bounds(section).is_some());
        }
    }
    let target = visual.debug_bounds("reply-full-answer").unwrap().center();
    visual.simulate_click(target, gpui::Modifiers::default());
    visual.update(|w, cx| w.draw(cx).clear(cx));
    assert!(visual.debug_bounds("reply-full-answer-body-3").is_none());
    handle
        .update(&mut cx, |v, _, cx| {
            v.chat_mut().unwrap().reader_collapsed = false;
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("reading-bubbles").is_some());
    assert!(visual.debug_bounds("reply-mini-old").is_none());
    assert!(visual.debug_bounds("reply-mini-answer-body-3").is_none());
    let target = visual
        .debug_bounds("reply-mini-answer-section-3")
        .unwrap()
        .center();
    visual.simulate_click(target, gpui::Modifiers::default());
    visual.update(|w, cx| w.draw(cx).clear(cx));
    assert!(visual.debug_bounds("reply-mini-answer-body-3").is_some());
    handle
        .update(&mut cx, |v, _, cx| {
            let chat = v.chat_mut().unwrap();
            chat.reader_collapsed = true;
            assert_eq!(chat.messages[3].content, ANSWER);
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    assert!(
        gpui::VisualTestContext::from_window(handle.into(), &mut cx)
            .debug_bounds("reply-full-answer-body-3")
            .is_none()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn concept_metadata_survives_switching_both_editors_and_conflicts_block_send() {
    let (mut cx, handle, dir) = ui("bilingual-drafts");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            for title in ["群", "环"] {
                view.new_concept
                    .update(cx, |s, cx| s.set_value(title, window, cx));
                view.create_concept_in_project(window, cx);
            }
            let group = view
                .rows
                .iter()
                .position(|r| r.concept.title == "群")
                .unwrap();
            let ids = view
                .rows
                .iter()
                .map(|r| r.concept.id.clone())
                .collect::<Vec<_>>();
            let page = view.rows[group].page.as_ref().unwrap().id.clone();
            view.open_concept(group, window, cx);
            view.concept_english
                .update(cx, |s, cx| s.set_value("Group", window, cx));
            assert!(view.page_dirty(cx));
            view.open_concept(1 - group, window, cx);
            assert_eq!(
                view.knowledge
                    .page_swap(&page)
                    .unwrap()
                    .unwrap()
                    .english_name
                    .as_deref(),
                Some("Group")
            );
            view.open_concept(group, window, cx);
            assert!(view.pending_swap.is_none());
            assert_eq!(view.concept_english.read(cx).value().as_ref(), "Group");
            view.save_page(cx);
            assert_eq!(
                view.knowledge.page_english_name(&page).unwrap().as_deref(),
                Some("Group")
            );
            let session = view.active_chat.clone().unwrap();
            let pane = view.chat().unwrap().reader_pane.clone();
            for id in [&ids[0], &ids[1]] {
                view.material
                    .store()
                    .touch_session_concept(&session, id, Some(id), "测试")
                    .unwrap();
            }
            view.open_concept_in_chat_reader(&session, &ids[group], cx);
            pane.update(cx, |pane, cx| {
                pane.ensure_concept_loaded(window, cx);
                assert_eq!(pane.concept_english.read(cx).value().as_ref(), "Group");
                pane.concept_edit = true;
                pane.concept_english
                    .update(cx, |s, cx| s.set_value("", window, cx));
                pane.concept_description
                    .update(cx, |s, cx| s.set_value("群运算", window, cx));
            });
            view.open_concept_in_chat_reader(&session, &ids[1 - group], cx);
            pane.update(cx, |pane, cx| {
                pane.ensure_concept_loaded(window, cx);
                assert!(!pane.concept_dirty(cx));
                assert!(pane.has_drafts(cx));
            });
            view.open_concept_in_chat_reader(&session, &ids[group], cx);
            pane.update(cx, |pane, cx| {
                pane.ensure_concept_loaded(window, cx);
                assert!(pane.concept_edit && pane.concept_dirty(cx));
                pane.save_concept(cx).unwrap();
                assert!(!pane.has_drafts(cx));
                pane.concept_english
                    .update(cx, |s, cx| s.set_value("Group", window, cx));
            });
            assert_eq!(
                view.knowledge.page_description(&page).unwrap().as_deref(),
                Some("群运算")
            );
            assert!(view.knowledge.page_english_name(&page).unwrap().is_none());
            view.knowledge
                .save_page_content(&page, "外部修改", None)
                .unwrap();
            let input = view.chat().unwrap().input.clone();
            input.update(cx, |s, cx| s.set_value("为什么", window, cx));
            assert!(!view.flush_chat_concept_edits(&session, cx));
            assert!(view.status.contains("别处修改"));
            assert!(pane.read(cx).concept_dirty(cx));
            assert_eq!(input.read(cx).value().as_ref(), "为什么");
            assert_eq!(
                view.knowledge.get_page_content(&page).unwrap().trim(),
                "外部修改"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn opening_material_preserves_session_strip_and_selection_lookup() {
    let (mut cx, handle, dir) = ui("session-strip-reading");
    let book = handle
        .update(&mut cx, |view, _, cx| {
            view.material
                .import(std::path::Path::new(OUTLINE_PDF))
                .unwrap();
            view.reload_materials(cx);
            view.materials[0].material.id.clone()
        })
        .unwrap();
    for width in [1200., 720.] {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(760.)));
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        let strip = visual.debug_bounds("main-tab-strip").unwrap();
        handle
            .update(&mut cx, |view, _, cx| {
                let session = view.active_chat.clone().unwrap();
                assert!(view.open_in_chat_reader(&session, &book, Some(1), cx));
                let pane = view.chat().unwrap().reader_pane.clone();
                pane.update(cx, |pane, cx| {
                    pane.state.selection_text = "同态".into();
                    cx.notify();
                });
            })
            .unwrap();
        cx.run_until_parked();
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        let lookup = visual.debug_bounds("reader-bar-lookup").unwrap();
        assert!(
            visual
                .debug_bounds("material-reader-surface")
                .unwrap()
                .contains(&lookup.center())
        );
        visual.simulate_click(lookup.center(), gpui::Modifiers::default());
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        handle
            .update(&mut cx, |view, _, cx| {
                let chat = view.chat().unwrap();
                assert_eq!(
                    chat.reader_pane.read(cx).state.selection_text,
                    "同态",
                    "点击查知识时应保留原选区"
                );
                assert_eq!(
                    chat.directory.open,
                    Some(directory::Kind::Concept),
                    "{}",
                    view.status
                );
            })
            .unwrap();
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(visual.debug_bounds("dock-concept-picker").is_some());
        assert_eq!(
            visual.debug_bounds("main-tab-strip"),
            Some(strip),
            "打开材料后会话页签行不应让位给概念操作"
        );
        visual.simulate_keystrokes("escape");
        visual.update(|w, cx| w.draw(cx).clear(cx));
        let collapse = visual.debug_bounds("chat-dock-collapse").unwrap().center();
        visual.simulate_click(collapse, gpui::Modifiers::default());
        visual.update(|w, cx| w.draw(cx).clear(cx));
        assert!(visual.debug_bounds("material-reader-surface").is_none());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn selection_lookup_reads_in_chat_and_directory_closes_with_escape() {
    let (mut cx, handle, dir) = ui("in-chat-lookup");
    handle
        .update(&mut cx, |view, window, cx| {
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |s, cx| s.set_value("同态", window, cx));
            view.create_concept_in_project(window, cx);
            let cid = view.rows[0].concept.id.clone();
            view.ensure_chat_tab(window, cx);
            let pane = view.chat().unwrap().reader_pane.clone();
            let session = view.active_chat.clone().unwrap();
            view.related_concepts(&session, "同态", cx);
            assert_eq!(pane.read(cx).state.active_concept_id(), None);
            assert!(!view.chat().unwrap().directory.all);
            view.material
                .store()
                .touch_session_concept(&session, &cid, Some(&cid), "同态")
                .unwrap();
            view.on_reader_event(
                pane.clone(),
                &reader_pane::ReaderEvent::Lookup {
                    query: "同态".to_owned(),
                },
                window,
                cx,
            );
            assert_eq!(pane.read(cx).state.active_concept_id(), Some(cid.as_str()));
            assert!(!view.chat().unwrap().reader_collapsed);
            assert_eq!(view.page, WorkspacePage::Chat);
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    for (trigger, picker) in [
        ("chat-concept-open", "dock-concept-picker"),
        ("chat-dock-open", "dock-material-picker"),
    ] {
        let target = visual.debug_bounds(trigger).unwrap().center();
        visual.simulate_click(target, gpui::Modifiers::default());
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        assert!(visual.debug_bounds(picker).is_some(), "点击应打开 {picker}");
        visual.simulate_keystrokes("escape");
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        assert!(visual.debug_bounds(picker).is_none(), "Esc 应关闭 {picker}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn original_opens_from_material_detail_without_a_rendered_page() {
    let (mut cx, handle, dir) = ui("library-original");
    handle
        .update(&mut cx, |view, _, cx| {
            view.import_file(PathBuf::from(SAMPLE_PDF), cx)
        })
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, window, cx| {
            view.reload_materials(cx);
            view.go_to(WorkspacePage::Materials, window, cx);
            view.test_open_reader_material(0, cx);
            let id = &view.materials[0].material.id;
            let path = view.original_for_open(id).unwrap();
            assert_eq!(
                std::fs::read(path).unwrap(),
                std::fs::read(SAMPLE_PDF).unwrap()
            );
            assert!(view.original_for_open("missing").is_err());
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("library-original").is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reading_bubbles_overlay_without_resizing_the_reader() {
    let (mut cx, handle, dir) = reading_with_answer("reader-overlay");
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    for width in [1440., 720.] {
        visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(850.)));
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        let reader = visual.debug_bounds("material-reader-surface").unwrap();
        let area = visual.debug_bounds("conversation-area").unwrap();
        assert_eq!(reader.size.width, area.size.width);
        let initial = visual.debug_bounds("reading-bubbles").unwrap();
        assert!(initial.center().x > reader.center().x && initial.center().y > reader.center().y);
        for (key, left) in [
            ("bubble-flip", true),
            ("bubble-size", true),
            ("bubble-hide", true),
            ("show-bubble", true),
            ("bubble-size", true),
            ("bubble-flip", false),
        ] {
            let point = visual.debug_bounds(key).unwrap().center();
            visual.simulate_click(point, gpui::Modifiers::default());
            for _ in 0..2 {
                visual.update(|w, cx| w.draw(cx).clear(cx));
            }
            assert_eq!(
                visual.debug_bounds("material-reader-surface"),
                Some(reader),
                "{key}"
            );
            let bubble = visual.debug_bounds("reading-bubbles");
            if key == "bubble-hide" {
                assert!(bubble.is_none());
            } else {
                let b = bubble.unwrap();
                assert!(reader.contains(&b.origin) && reader.contains(&b.bottom_right()));
                assert_eq!(b.center().x < reader.center().x, left);
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reading_bubbles_follow_reader_and_discussion_events() {
    use super::dialogue::BubbleMode::{Preview, Reading, Talking};
    let (mut cx, handle, dir) = reading_with_answer("reader-opacity");
    handle
        .update(&mut cx, |view, _, cx| {
            view.import_file(OUTLINE_PDF.into(), cx)
        })
        .unwrap();
    cx.run_until_parked();
    let workspace = handle
        .update(&mut cx, |view, w, cx| {
            view.reload_materials(cx);
            view.go_to(WorkspacePage::Chat, w, cx);
            w.activate_window();
            let session = view.active_chat.clone().unwrap();
            let material = view.materials[0].material.id.clone();
            view.open_in_chat_reader(&session, &material, Some(1), cx);
            cx.entity()
        })
        .unwrap();
    cx.run_until_parked();
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    visual.simulate_resize(gpui::size(gpui::px(1440.), gpui::px(850.)));
    let mode = |v: &mut gpui::VisualTestContext| {
        v.update(|w, cx| {
            w.draw(cx).clear(cx);
            workspace.read(cx).chat().unwrap().dialogue.fade.mode
        })
    };
    assert_eq!(mode(&mut visual), Reading);
    let pane = visual
        .debug_bounds("material-reader-surface")
        .unwrap()
        .center();
    let bubble = visual.debug_bounds("reading-question-1").unwrap().center();
    let input = visual.debug_bounds("chat-composer-box").unwrap().center();
    let mods = gpui::Modifiers::default();
    visual.simulate_mouse_move(bubble, None, mods);
    assert_eq!(mode(&mut visual), Preview);
    visual.simulate_mouse_move(pane, None, mods);
    assert_eq!(mode(&mut visual), Reading);
    visual.simulate_click(bubble, mods);
    visual.simulate_mouse_move(pane, None, mods);
    assert_eq!(mode(&mut visual), Talking);
    visual.simulate_click(pane, mods);
    assert_eq!(mode(&mut visual), Reading);
    visual.simulate_click(input, mods);
    assert_eq!(mode(&mut visual), Talking);
    let scroll = |position| gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Lines(gpui::point(0., -1.)),
        ..Default::default()
    };
    let position = |v: &mut gpui::VisualTestContext| {
        v.update(|_, cx| {
            let state = &workspace
                .read(cx)
                .chat()
                .unwrap()
                .reader_pane
                .read(cx)
                .state;
            (
                state.page_index,
                state.reader_zoom,
                state.reader_scroll.offset(),
            )
        })
    };
    let before = position(&mut visual);
    assert_eq!(before.0, 1);
    for key in [
        "bubble-size",
        "bubble-flip",
        "bubble-hide",
        "show-bubble",
        "bubble-flip",
        "bubble-size",
    ] {
        let pt = visual.debug_bounds(key).unwrap().center();
        visual.simulate_click(pt, mods);
        visual.update(|w, cx| w.draw(cx).clear(cx));
        assert_eq!(position(&mut visual), before, "{key} 不应移动 PDF");
    }
    visual.simulate_event(scroll(bubble));
    assert_eq!(mode(&mut visual), Talking);
    assert_eq!(position(&mut visual), before, "滚动气泡不能移动 PDF");
    let progress_scheduled = |v: &mut gpui::VisualTestContext| {
        v.update(|_, cx| {
            workspace
                .read(cx)
                .chat()
                .unwrap()
                .reader_pane
                .read(cx)
                .state
                .progress_task
                .is_some()
        })
    };
    assert!(
        !progress_scheduled(&mut visual),
        "滚动气泡不能触发 PDF 进度写入"
    );
    visual.simulate_event(scroll(pane));
    assert!(progress_scheduled(&mut visual), "滚动正文必须安排进度写入");
    assert_eq!(mode(&mut visual), Reading);
    assert_ne!(
        position(&mut visual).2,
        before.2,
        "同样的滚动在正文上应能移动 PDF"
    );
    visual.update(|_, cx| {
        workspace.update(cx, |view, cx| {
            view.chat_mut()
                .unwrap()
                .messages
                .last_mut()
                .unwrap()
                .content
                .push_str("继续回答");
            cx.notify();
        })
    });
    assert_eq!(mode(&mut visual), Reading);
    visual.simulate_keystrokes("a");
    assert_eq!(mode(&mut visual), Talking);
    visual.simulate_event(scroll(pane));
    assert_eq!(mode(&mut visual), Reading);
    visual.update(|w, cx| {
        let focus = workspace.read(cx).chat().unwrap().bubble_focus.clone();
        w.focus(&focus, cx);
    });
    assert_eq!(mode(&mut visual), Talking);
    let _ = std::fs::remove_dir_all(dir);
}

fn reading_with_answer(label: &str) -> Ui {
    let (mut cx, handle, dir) = ui(label);
    handle
        .update(&mut cx, |view, _, cx| {
            let chat = view.chat_mut().unwrap();
            chat.reader_collapsed = false;
            chat.messages.push(RenderedTurn {
                id: "question".into(),
                role: "user".into(),
                content: "怎么理解这段推导？".into(),
                process: vec![],
                citations: vec![],
                links: Default::default(),
            });
            chat.messages.push(RenderedTurn {
                id: "answer".into(),
                role: "assistant".into(),
                content: "简答。\n## 推导\n".to_owned() + &"一行推导。".repeat(90),
                process: vec![],
                citations: vec![],
                links: Default::default(),
            });
            cx.notify();
        })
        .unwrap();
    (cx, handle, dir)
}

#[test]
fn reading_controls_fit_compact_and_large_type_windows() {
    let (mut cx, handle, dir) = reading_with_answer("reading-breakpoints");
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    for (width, height, rem) in [(720., 620., 16.), (1024., 740., 20.), (1440., 900., 16.)] {
        visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        for _ in 0..2 {
            visual.update(|w, cx| {
                w.set_rem_size(gpui::px(rem));
                w.draw(cx).clear(cx)
            });
        }
        for id in [
            "reading-bubbles",
            "rail-materials",
            "rail-knowledge",
            "rail-chat",
            "rail-settings",
            "chat-new",
            "chat-pane-context",
            "chat-concept-open",
            "chat-dock-open",
            "chat-composer-box",
        ] {
            let b = visual
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("缺少 {id}"));
            assert!(
                b.size.width > gpui::px(0.)
                    && b.size.height > gpui::px(0.)
                    && b.left() >= gpui::px(-1.)
                    && b.top() >= gpui::px(-1.)
                    && b.right() <= gpui::px(width + 1.)
                    && b.bottom() <= gpui::px(height + 1.),
                "{width}x{height} {id} 越界 {b:?}"
            );
        }
        assert!(
            visual.debug_bounds("reading-bubbles").unwrap().bottom()
                <= visual.debug_bounds("chat-dock-open").unwrap().top()
        );
    }
    visual.simulate_resize(gpui::size(gpui::px(720.), gpui::px(620.)));
    visual.update(|w, cx| w.draw(cx).clear(cx));
    for click_outside in [true, false] {
        let pos = visual.debug_bounds("show-history").unwrap().center();
        visual.simulate_click(pos, gpui::Modifiers::default());
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        let panel = visual.debug_bounds("nav-sessions").unwrap();
        let body = visual.debug_bounds("conversation-area").unwrap();
        assert_eq!(panel.right(), body.right());
        assert!(panel.left() > body.center().x);
        if click_outside {
            visual.simulate_click(body.center(), gpui::Modifiers::default());
        } else {
            visual.simulate_keystrokes("escape");
        }
        visual.update(|w, cx| w.draw(cx).clear(cx));
        assert!(visual.debug_bounds("nav-sessions").is_none());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reopening_a_project_resyncs_english_and_reader_without_touching_drafts() {
    let (mut cx, handle, dir) = ui("external-english");
    handle
        .update(&mut cx, |view, window, cx| {
            let project = enter_scratch_project(view, window, cx, &dir);
            assert!(view.project_watch.is_some());
            view.new_concept
                .update(cx, |s, cx| s.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            let cid = view.rows[0].concept.id.clone();
            let file = view
                .material
                .store()
                .page_abs_path(view.rows[0].page.as_ref().unwrap())
                .unwrap();
            let session = view.active_chat.clone().unwrap();
            view.material
                .store()
                .touch_session_concept(&session, &cid, Some(&cid), "测试")
                .unwrap();
            view.open_concept_in_chat_reader(&session, &cid, cx);
            let pane = view.chat().unwrap().reader_pane.clone();
            pane.update(cx, |p, cx| p.ensure_concept_loaded(window, cx));
            let old = std::fs::read_to_string(&file).unwrap();
            std::fs::write(
                &file,
                old.replacen("---\n", "---\nenglish_name: Group\n", 1),
            )
            .unwrap();
            view.enter_project(&project, window, cx);
            assert_eq!(
                view.knowledge
                    .search_concepts_in_project(&project, "group")
                    .unwrap()
                    .len(),
                1
            );
            view.refresh_project_files(&project, window, cx);
            pane.update(cx, |p, cx| {
                p.ensure_concept_loaded(window, cx);
                assert_eq!(p.concept_english.read(cx).value().as_ref(), "Group");
                p.concept_english
                    .update(cx, |s, cx| s.set_value("Draft", window, cx));
            });
            std::fs::write(&file, old).unwrap();
            view.enter_project(&project, window, cx);
            view.refresh_project_files(&project, window, cx);
            assert!(
                view.knowledge
                    .search_concepts_in_project(&project, "group")
                    .unwrap()
                    .is_empty()
            );
            pane.update(cx, |p, cx| {
                p.ensure_concept_loaded(window, cx);
                assert_eq!(p.concept_english.read(cx).value().as_ref(), "Draft");
                assert!(p.save_concept(cx).is_err());
            });
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn wiki_links_resolve_from_the_source_and_stay_in_the_chat_project() {
    let (mut cx, handle, dir) = ui("wiki-links");
    let (click, target_id) = handle
        .update(&mut cx, |view, window, cx| {
            let id = enter_scratch_project(view, window, cx, &dir);
            let from = view
                .knowledge
                .create_concept_in(&id, "笔记", "问题")
                .unwrap();
            let to = view
                .knowledge
                .create_concept_in(&id, "代数", "群 论")
                .unwrap();
            let store = view.material.store();
            let href = "../代数/群%20论.md#定义";
            let file = wiki_link::target(store, &from.id, href).unwrap();
            assert_eq!(file.id, to.id);
            for bad in [
                "../../群.md",
                "/绝对.md",
                "../缺失.md",
                "%2e%2e/%2e%2e/a.md",
                "file:///x.md",
            ] {
                assert!(wiki_link::target(store, &from.id, bad).is_err());
            }
            #[cfg(unix)]
            {
                let outside_dir = dir.join("other-project");
                std::fs::create_dir_all(outside_dir.join("private")).unwrap();
                std::os::unix::fs::symlink(outside_dir, dir.join("vault/跨项目")).unwrap();
                assert!(
                    !store
                        .groups_for_project(&id)
                        .unwrap()
                        .iter()
                        .any(|path| path.starts_with("跨项目"))
                );
                let outside = dir.join("outside.md");
                std::fs::write(&outside, "outside").unwrap();
                std::os::unix::fs::symlink(outside, dir.join("vault/笔记/out.md")).unwrap();
                assert!(wiki_link::target(store, &from.id, "out.md").is_err());
                let alias = dir.join("vault/笔记/内部.md");
                std::os::unix::fs::symlink(dir.join("vault/代数/群 论.md"), &alias).unwrap();
                store.scan_project(&id).unwrap();
                assert!(store.page_by_path(&id, "笔记/内部.md").unwrap().is_none());
                assert!(store.page_by_path(&id, "笔记/out.md").unwrap().is_none());
                store
                    .register_scanned_page(&id, "old-alias", "旧链接", "笔记/内部.md")
                    .unwrap();
                assert!(wiki_link::target(store, &from.id, "内部.md").is_err());
                assert!(view.knowledge.get_page_content("old-alias").is_err());
                assert!(
                    view.knowledge
                        .save_page_content("old-alias", "不可写", None)
                        .is_err()
                );
            }
            let session = view.active_chat.clone().unwrap();
            view.material
                .store()
                .touch_session_concept(&session, &from.id, Some(&from.id), "测试")
                .unwrap();
            view.open_concept_in_chat_reader(&session, &from.id, cx);
            (
                wiki_link::handler(cx.entity().downgrade(), Some(from.id), Some(session)),
                file.id,
            )
        })
        .unwrap();
    gpui::VisualTestContext::from_window(handle.into(), &mut cx).update(|w, cx| {
        click(
            &"../代数/群%20论.md#定义".into(),
            &gpui::ClickEvent::Keyboard(Default::default()),
            w,
            cx,
        )
    });
    handle
        .update(&mut cx, |v, _, cx| {
            assert_eq!(
                v.chat().unwrap().reader_pane.read(cx).state.tabs.len(),
                1,
                "链接不能绕过本次编辑范围"
            );
            let session = v.active_chat.clone().unwrap();
            v.material
                .store()
                .touch_session_concept(&session, &target_id, Some(&target_id), "群 论")
                .unwrap();
        })
        .unwrap();
    gpui::VisualTestContext::from_window(handle.into(), &mut cx).update(|w, cx| {
        click(
            &"../代数/群%20论.md#定义".into(),
            &gpui::ClickEvent::Keyboard(Default::default()),
            w,
            cx,
        )
    });
    handle
        .update(&mut cx, |view, _, cx| {
            let state = &view.chat().unwrap().reader_pane.read(cx).state;
            assert_eq!(state.active_concept_id(), Some(target_id.as_str()));
            assert_eq!(state.tabs.len(), 2);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn save_key_only_writes_when_a_wiki_field_has_focus() {
    let (mut cx, handle, dir) = ui("save-focus");
    let id = handle
        .update(&mut cx, |view, window, cx| {
            cx.bind_keys([KeyBinding::new("cmd-s", SaveConcept, None)]);
            enter_scratch_project(view, window, cx, &dir);
            view.new_concept
                .update(cx, |s, cx| s.set_value("群", window, cx));
            view.create_concept_in_project(window, cx);
            view.open_concept(0, window, cx);
            view.concept_english
                .update(cx, |s, cx| s.set_value("Group", window, cx));
            window.focus(&view.global_search.read(cx).focus_handle(cx), cx);
            view.rows[0].page.as_ref().unwrap().id.clone()
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    visual.simulate_keystrokes("cmd-s");
    handle
        .update(&mut cx, |view, w, cx| {
            assert!(view.knowledge.page_english_name(&id).unwrap().is_none());
            w.focus(&view.concept_english.read(cx).focus_handle(cx), cx);
        })
        .unwrap();
    visual.simulate_keystrokes("cmd-s");
    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(
                view.knowledge.page_english_name(&id).unwrap().as_deref(),
                Some("Group")
            )
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn long_discussions_render_only_visible_replies_and_reach_the_tail() {
    let (mut cx, handle, dir) = ui("virtual-discussion");
    handle
        .update(&mut cx, |view, _, cx| {
            let chat = view.chat_mut().unwrap();
            for i in 0..180 {
                chat.messages.push(RenderedTurn {
                    id: i.to_string(),
                    role: "assistant".into(),
                    content: "示例".into(),
                    process: vec![],
                    citations: vec![],
                    links: Default::default(),
                });
            }
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("reply-full-0").is_some());
    assert!(visual.debug_bounds("reply-full-179").is_none());
    handle
        .update(&mut cx, |v, _, cx| {
            v.chat().unwrap().dialogue.turns.0.scroll_to_end();
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("reply-full-179").is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ambiguous_history_does_not_grant_access_to_unverified_files() {
    let (mut cx, handle, dir) = ui("old-wiki-history");
    let ids = handle
        .update(&mut cx, |view, window, cx| {
            let project = enter_scratch_project(view, window, cx, &dir);
            let session = view.active_chat.clone().unwrap();
            let store = view.material.store();
            let old = store.create_concept("旧记录", None).unwrap();
            let ids = ["甲", "乙"].map(|group| {
                let file = view
                    .knowledge
                    .create_concept_in(&project, group, "环")
                    .unwrap();
                store
                    .link_page_concept(&file.id, &old.id, "describes")
                    .unwrap();
                file.id
            });
            store
                .touch_session_concept(&session, &old.id, None, "旧记录")
                .unwrap();
            view.go_to(super::WorkspacePage::Chat, window, cx);
            let chat = view.chat_mut().unwrap();
            chat.project_ids = vec![project];
            chat.directory.open = Some(directory::Kind::Concept);
            ids
        })
        .unwrap();
    paint(handle, &mut cx);
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    for id in ids {
        assert!(
            visual
                .debug_bounds(Box::leak(
                    format!("chat-concept-lane:{id}").into_boxed_str()
                ))
                .is_none()
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn context_displays_stored_rows_and_expands_in_place() {
    let (mut cx, handle, dir) = ui("context-visible");
    handle
        .update(&mut cx, |view, _, cx| {
            let id = view.active_chat.clone().unwrap();
            assert!(view.persist_chat(&id, "上下文", cx));
            let store = view.material.store_arc();
            store.append_message(&id, "user", "为什么？", None).unwrap();
            store
                .append_message(&id, "assistant", "已有的回答", None)
                .unwrap();
            view.reload_chat(&id);
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    for selector in [
        "chat-pane-context",
        "context-row-1",
        "context-body-1",
        "chat-context-back",
        "chat-composer-box",
    ] {
        let b = visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        let viewport = visual.update(|w, _| w.viewport_size());
        assert!(
            b.size.width > gpui::px(0.)
                && b.size.height > gpui::px(0.)
                && b.bottom() <= viewport.height,
            "{selector} {b:?}"
        );
        if selector != "context-body-1" && selector != "chat-composer-box" {
            visual.simulate_click(b.center(), gpui::Modifiers::default());
            for _ in 0..2 {
                visual.update(|w, cx| w.draw(cx).clear(cx));
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn session_bar_switches_inside_chat_and_keeps_the_draft() {
    let (mut cx, handle, dir) = ui("session-bar");
    let session = handle
        .update(&mut cx, |v, w, cx| {
            v.material
                .import(std::path::Path::new(OUTLINE_PDF))
                .unwrap();
            let session = v.active_chat.clone().unwrap();
            assert!(v.persist_chat(&session, "旧会话", cx));
            v.material
                .store()
                .append_message(&session, "user", "问题", None)
                .unwrap();
            v.reload_chat_sessions();
            v.reload_chat(&session);
            v.chat()
                .unwrap()
                .input
                .update(cx, |s, cx| s.set_value("追问", w, cx));
            v.reload_materials(cx);
            let book = v.materials[0].material.id.clone();
            v.open_in_chat_reader(&session, &book, Some(2), cx);
            v.tabs.push(DocTab::new(TabKind::Knowledge, "知识"));
            cx.notify();
            session
        })
        .unwrap();
    paint(handle, &mut cx);
    let history: &'static str = Box::leak(format!("history-row-{session}").into_boxed_str());
    for (key, page) in [
        ("chat-new", 3),
        ("workspace-tab-label-0", 2),
        ("workspace-tab-label-2", 3),
        ("show-history", 3),
        (history, 2),
    ] {
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        if key == "chat-new" || key == "show-history" {
            let width = if key == "chat-new" { 1200. } else { 720. };
            visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(700.)));
            for _ in 0..2 {
                visual.update(|w, cx| w.draw(cx).clear(cx));
            }
            assert!(visual.debug_bounds("main-tab-1").is_none());
            if width == 720. {
                assert!(visual.debug_bounds("main-tab-0").is_none());
                for name in [
                    "chat-new",
                    "show-history",
                    "chat-pane-context",
                    "main-tab-2",
                ] {
                    let bounds = visual.debug_bounds(name).unwrap();
                    assert!(
                        bounds.size.width > gpui::px(0.) && bounds.right() <= gpui::px(width),
                        "{name} {bounds:?}"
                    );
                }
            }
        }
        let target = visual
            .debug_bounds(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .center();
        visual.simulate_click(target, gpui::Modifiers::default());
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        handle
            .update(&mut cx, |v, w, cx| {
                let active = v.active_chat.clone().unwrap();
                if key == "chat-new" {
                    assert_ne!(active, session);
                    let book = v.materials[0].material.id.clone();
                    v.open_in_chat_reader(&active, &book, Some(3), cx);
                    v.chat()
                        .unwrap()
                        .input
                        .update(cx, |s, cx| s.set_value("第二份输入", w, cx));
                }
                let chat = v.chat().unwrap();
                assert_eq!(chat.reader_pane.read(cx).state.page_index, page, "{key}");
                assert_eq!(
                    chat.input.read(cx).value().as_ref(),
                    if page == 2 {
                        "追问"
                    } else {
                        "第二份输入"
                    }
                );
                assert_eq!(
                    v.shows_history(),
                    !v.narrow_history() || key == "show-history"
                );
            })
            .unwrap();
        paint(handle, &mut cx);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn searching_the_whole_library_opens_an_unseen_material_in_chat() {
    let (mut cx, handle, dir) = ui("library-in-chat");
    let id = handle
        .update(&mut cx, |v, _, cx| {
            let entry = v
                .material
                .import_web_snapshot(
                    b"<html><body><h1>Orbit</h1><p>Motion.</p></body></html>",
                    "https://example.com/orbit",
                    Some("Orbit"),
                )
                .unwrap();
            v.material
                .import_web_snapshot(
                    b"<html><body><h1>Other</h1><p>Other.</p></body></html>",
                    "https://example.com/other",
                    Some("Other"),
                )
                .unwrap();
            v.reload_materials(cx);
            assert_eq!(v.dock_tab_count(v.active_chat.as_ref().unwrap(), cx), 0);
            entry.material.id
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    for key in ["chat-dock-open", "directory-scope", "library-query"] {
        let target = visual
            .debug_bounds(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .center();
        visual.simulate_click(target, gpui::Modifiers::default());
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
    }
    visual.simulate_keystrokes("o r b");
    for _ in 0..2 {
        visual.update(|w, cx| w.draw(cx).clear(cx));
    }
    let match_row: &'static str = Box::leak(format!("material-{id}-1").into_boxed_str());
    for visible in [false, true] {
        let group = visual
            .debug_bounds("branch-search/未分组")
            .unwrap()
            .center();
        visual.simulate_click(group, gpui::Modifiers::default());
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        assert_eq!(visual.debug_bounds(match_row).is_some(), visible);
    }
    let row = visual
        .debug_bounds(match_row)
        .expect("分组下第一行应为匹配项");
    visual.simulate_click(row.center(), gpui::Modifiers::default());
    visual.update(|w, cx| w.draw(cx).clear(cx));
    handle
        .update(&mut cx, |v, _, cx| {
            let chat = v.chat().unwrap();
            assert_eq!(chat.library_search.read(cx).value().as_ref(), "orb");
            assert_eq!(
                chat.reader_pane.read(cx).state.active_material_id(),
                Some(id.as_str())
            );
            assert!(
                v.edited_concepts(v.active_chat.as_ref().unwrap(), cx)
                    .is_empty()
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn persistent_navigation_routes_to_the_library_and_back_without_mixed_tabs() {
    let (mut cx, handle, dir) = ui("space-menu");
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("switch-space").is_none());
    for key in ["rail-materials", "rail-chat"] {
        let target = visual
            .debug_bounds(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .center();
        visual.simulate_click(target, gpui::Modifiers::default());
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        if key == "rail-materials" {
            assert!(visual.debug_bounds("main-tab-strip").is_none());
            assert!(visual.debug_bounds("show-history").is_none());
        }
    }
    assert!(visual.debug_bounds("chat-new").is_some());
    assert!(visual.debug_bounds("main-tab-1").is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn right_history_searches_older_answers_and_restores_drafts() {
    let (mut cx, handle, dir) = ui("history-panel");
    let (id, old) = handle
        .update(&mut cx, |view, w, cx| {
            let store = view.material.store_arc();
            let old = store.new_session("早期讨论").unwrap();
            store
                .append_message(&old, "user", "坐标变换", None)
                .unwrap();
            store
                .append_message(&old, "assistant", "matrix answer", None)
                .unwrap();
            for i in 0..53 {
                store.new_session(&format!("问题 {i}")).unwrap();
            }
            let id = view.active_chat.clone().unwrap();
            assert!(view.persist_chat(&id, "讨论", cx));
            for role in ["user", "assistant", "user", "tool", "assistant"] {
                store.append_message(&id, role, "正文", None).unwrap();
            }
            view.reload_chat_sessions();
            view.reload_chat(&id);
            view.chat()
                .unwrap()
                .input
                .update(cx, |s, cx| s.set_value("下一问", w, cx));
            cx.notify();
            (id, old)
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    visual.simulate_resize(gpui::size(gpui::px(1320.), gpui::px(850.)));
    for _ in 0..2 {
        visual.update(|w, cx| w.draw(cx).clear(cx));
    }
    let panel = visual.debug_bounds("nav-sessions").unwrap();
    let body = visual.debug_bounds("conversation-area").unwrap();
    assert!(body.right() == panel.left() && panel.size.height == body.size.height);
    let meta = Box::leak(format!("history-info-{id}-2-0-0").into_boxed_str());
    assert!(visual.debug_bounds(meta).unwrap().size.height > gpui::px(0.));
    assert!(
        visual
            .debug_bounds(Box::leak(format!("history-draft-{id}").into_boxed_str()))
            .is_some()
    );
    for key in ["hide-history", "show-history", "history-search"] {
        let pt = visual.debug_bounds(key).unwrap().center();
        visual.simulate_click(pt, gpui::Modifiers::default());
        for _ in 0..2 {
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        if key == "hide-history" {
            assert!(visual.debug_bounds("nav-sessions").is_none());
        }
    }
    visual.simulate_keystrokes("m a t r i x");
    for _ in 0..2 {
        visual.update(|w, cx| w.draw(cx).clear(cx));
    }
    assert!(visual.debug_bounds(meta).is_none());
    let pt = visual
        .debug_bounds(Box::leak(format!("history-row-{old}").into_boxed_str()))
        .unwrap()
        .center();
    visual.simulate_click(pt, gpui::Modifiers::default());
    visual.update(|w, cx| w.draw(cx).clear(cx));
    assert!(visual.debug_bounds("nav-sessions").is_some());
    handle
        .update(&mut cx, |v, _, cx| {
            assert_eq!(v.active_chat.as_ref(), Some(&old));
            assert_eq!(v.chat_tabs[&id].input.read(cx).value().as_ref(), "下一问");
        })
        .unwrap();
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    let new = visual.debug_bounds("chat-new").unwrap().center();
    visual.simulate_click(new, gpui::Modifiers::default());
    for _ in 0..2 {
        visual.update(|w, cx| w.draw(cx).clear(cx));
    }
    let active = handle
        .update(&mut cx, |v, _, cx| {
            assert!(v.history_search.read(cx).value().is_empty());
            v.active_chat.clone().unwrap()
        })
        .unwrap();
    assert!(
        gpui::VisualTestContext::from_window(handle.into(), &mut cx)
            .debug_bounds(Box::leak(format!("history-row-{active}").into_boxed_str()))
            .is_some()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn history_excludes_out_of_scope_edits_before_and_after_opening() {
    let (mut cx, handle, dir) = ui("history-scope");
    let id = handle
        .update(&mut cx, |view, w, cx| {
            let project = enter_scratch_project(view, w, cx, &dir);
            let root = dir.join("outside");
            std::fs::create_dir_all(&root).unwrap();
            let store = view.material.store_arc();
            let other = store
                .create_project("其他", &root.to_string_lossy())
                .unwrap();
            let id = store.new_session("跨项目讨论").unwrap();
            store
                .set_session_projects(&id, std::slice::from_ref(&project))
                .unwrap();
            for pid in [&project, &other.id] {
                let file = view.knowledge.create_concept_in(pid, "", "同名").unwrap();
                store
                    .touch_session_concept(&id, &file.id, Some(&file.id), "同名")
                    .unwrap();
            }
            view.reload_chat_sessions();
            view.go_to(WorkspacePage::Chat, w, cx);
            id
        })
        .unwrap();
    let info: &'static str = Box::leak(format!("history-info-{id}-0-0-1").into_boxed_str());
    for open in [false, true] {
        handle
            .update(&mut cx, |v, w, cx| {
                if open {
                    v.open_chat_session(&id, w, cx);
                }
                assert_eq!(v.active_chat.as_ref() == Some(&id), open);
            })
            .unwrap();
        paint(handle, &mut cx);
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        assert!(
            visual.debug_bounds(info).is_some(),
            "会话是否打开 {open}，只应显示范围内的一条"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

fn click_context_action(
    handle: gpui::WindowHandle<WorkspaceView>,
    cx: &mut gpui::TestAppContext,
    row: &'static str,
    icon: &'static str,
) {
    cx.run_until_parked();
    paint(handle, cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), cx);
    let bounds = visual.debug_bounds(row).expect(row);
    let glyph = visual.debug_bounds(icon).expect(icon);
    assert_eq!(bounds.size.height, gpui::px(35.), "{row}");
    assert_eq!(
        glyph.size,
        gpui::size(gpui::px(16.), gpui::px(16.)),
        "{icon}"
    );
    assert_eq!(glyph.origin.x - bounds.origin.x, gpui::px(8.), "{icon}");
    visual.simulate_click(bounds.center(), gpui::Modifiers::default());
}

#[test]
fn concept_menu_saves_only_the_target_row() {
    use ueberneon_domain::ConceptStatus;
    let (mut cx, handle, dir) = ui("context-save");
    handle
        .update(&mut cx, |view, window, cx| {
            for title in ["甲", "乙"] {
                view.new_concept
                    .update(cx, |input, cx| input.set_value(title, window, cx));
                view.create_concept(window, cx);
            }
        })
        .unwrap();
    cx.run_until_parked();
    let target = handle
        .update(&mut cx, |view, window, cx| {
            view.select(0, window, cx);
            view.open_row_menu(1, window, cx);
            view.rows[1].concept.id.clone()
        })
        .unwrap();
    click_context_action(
        handle,
        &mut cx,
        "save-concept-menu",
        "save-concept-menu-icon",
    );
    handle
        .update(&mut cx, |view, _, _| {
            assert!(view.row_menu.is_none());
            assert_eq!(view.rows.len(), 2);
            for row in &view.rows {
                assert_eq!(
                    row.concept.status,
                    if row.concept.id == target {
                        ConceptStatus::Saved
                    } else {
                        ConceptStatus::Editing
                    }
                );
            }
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn chat_menu_click_requires_a_second_delete() {
    let (mut cx, handle, dir) = ui("context-delete");
    let session = handle
        .update(&mut cx, |view, window, cx| {
            let id = view.active_chat.clone().unwrap();
            assert!(view.persist_chat(&id, "问", cx));
            view.material
                .store_arc()
                .append_message(&id, "user", "问", None)
                .unwrap();
            view.reload_chat_sessions();
            view.open_chat_menu(&id, window, cx);
            id
        })
        .unwrap();
    click_context_action(handle, &mut cx, "chat-menu-delete", "chat-menu-delete-icon");
    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(view.chat_delete_armed.as_ref(), Some(&session));
            assert_eq!(
                view.material.store_arc().messages(&session).unwrap().len(),
                1
            );
        })
        .unwrap();
    click_context_action(
        handle,
        &mut cx,
        "chat-menu-delete-armed",
        "chat-menu-delete-armed-icon",
    );
    handle
        .update(&mut cx, |view, _, _| {
            assert!(view.chat_menu.is_none());
            assert!(
                view.material
                    .store_arc()
                    .messages(&session)
                    .unwrap()
                    .is_empty()
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn chat_menu_rechecks_generation_on_delete_confirmation() {
    let (mut cx, handle, dir) = ui("context-busy");
    let id = handle
        .update(&mut cx, |view, window, cx| {
            let id = view.active_chat.clone().unwrap();
            assert!(view.persist_chat(&id, "问", cx));
            view.reload_chat_sessions();
            view.open_chat_menu(&id, window, cx);
            id
        })
        .unwrap();
    click_context_action(handle, &mut cx, "chat-menu-delete", "chat-menu-delete-icon");
    handle
        .update(&mut cx, |view, _, cx| {
            assert_eq!(view.chat_delete_armed.as_ref(), Some(&id));
            view.chat_tabs.get_mut(&id).unwrap().asking = true;
            cx.notify();
        })
        .unwrap();
    click_context_action(
        handle,
        &mut cx,
        "chat-menu-delete-armed",
        "chat-menu-delete-armed-icon",
    );
    handle
        .update(&mut cx, |view, _, _| {
            assert!(view.status.contains("先点「停止」"), "{}", view.status);
            assert!(view.chat_menu.is_none() && view.chat_delete_armed.is_none());
            assert!(view.chat_sessions.iter().any(|row| row.id == id));
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tear_off_completion_tracks_the_original_tab_only() {
    let (mut cx, handle, dir) = ui("tear-off-completion");
    handle
        .update(&mut cx, |view, window, cx| {
            let settings = || DocTab::new(TabKind::Settings, "设置");
            view.tabs = vec![settings(), DocTab::new(TabKind::Knowledge, "知识")];
            view.active_tab = 0;
            let (_, failed) = view.tabs[0].begin_tear_off().unwrap();
            assert!(view.tabs[0].begin_tear_off().is_none());
            view.finish_tear_off(failed, Err(anyhow::anyhow!("failed")), window, cx);
            assert_eq!(view.tabs.len(), 2);
            let (_, stale) = view.tabs[0].begin_tear_off().unwrap();
            view.tabs[0] = settings();
            view.finish_tear_off(stale, Ok(()), window, cx);
            assert_eq!(view.tabs.len(), 2);
            // open_plan 会复用空学习页签，旧请求不能带走新打开的计划。
            view.tabs[0] = DocTab::new(TabKind::Learning { plan_id: None }, "学习");
            let (_, replaced) = view.tabs[0].begin_tear_off().unwrap();
            let plan = TabKind::Learning {
                plan_id: Some("new-plan".into()),
            };
            view.tabs[0].kind = plan.clone();
            view.finish_tear_off(replaced, Ok(()), window, cx);
            assert_eq!(view.tabs[0].kind, plan, "原位换文档后必须保留新页签");
            let (_, pending) = view.tabs[0].begin_tear_off().unwrap();
            view.tabs.swap(0, 1);
            view.active_tab = 0;
            view.finish_tear_off(pending, Ok(()), window, cx);
            assert_eq!(view.tabs.len(), 1);
            assert_eq!(view.tabs[view.active_tab].kind, TabKind::Knowledge);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reader_open_failure_allows_retry_and_drains_requests_in_order() {
    let (mut cx, handle, dir) = ui("reader-requests");
    let reader = cx.add_window(|window, cx| {
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let mut view = WorkspaceView::new(Services::at(ws, None).unwrap(), window, cx);
        view.chrome = ViewChrome::Reader;
        view
    });
    handle
        .update(&mut cx, |view, _, cx| {
            let request = |id: &str| shell::ReaderRequest {
                id: id.into(),
                title: id.into(),
                page: 0,
            };
            assert!(view.enqueue_reader_tab(request("discard")));
            view.finish_reader_window(Err(anyhow::anyhow!("failed")), cx);
            assert!(view.reader_window.is_none());
            assert!(view.enqueue_reader_tab(request("first")));
            assert!(!view.enqueue_reader_tab(request("second")));
            view.finish_reader_window(Ok(reader), cx);
            assert_eq!(view.reader_window.unwrap().window_id(), reader.window_id());
        })
        .unwrap();
    reader
        .update(&mut cx, |view, _, cx| {
            let state = view.reader_state(cx);
            assert_eq!(
                state
                    .tabs
                    .iter()
                    .map(|tab| tab.material_id.as_str())
                    .collect::<Vec<_>>(),
                ["first", "second"]
            );
            assert_eq!(state.active_material_id(), Some("second"));
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn asynchronous_tear_off_opens_one_window_and_preserves_the_other_tab() {
    let (mut cx, handle, dir) = ui("async-tear-off");
    handle
        .update(&mut cx, |view, window, cx| {
            view.tabs = vec![
                DocTab::new(TabKind::Settings, "设置"),
                DocTab::new(TabKind::Knowledge, "知识"),
            ];
            view.active_tab = 0;
            view.tear_off_tab(0, window, cx);
            view.tear_off_tab(0, window, cx);
            assert_eq!(view.tabs.len(), 2, "开窗完成前保留原页签");
            view.move_tab(0, 1, cx);
            view.activate_tab(0, window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(view.tabs.len(), 1);
            assert_eq!(view.tabs[view.active_tab].kind, TabKind::Knowledge);
        })
        .unwrap();
    let detached = cx.update(|cx| {
        let windows = cx.windows();
        assert_eq!(windows.len(), 2);
        windows
            .into_iter()
            .find(|w| w.window_id() != handle.window_id())
            .unwrap()
            .downcast::<WorkspaceView>()
            .unwrap()
    });
    detached
        .update(&mut cx, |view, _, _| {
            assert!(view.is_secondary_window);
            assert_eq!(view.tabs.len(), 1);
            assert_eq!(view.tabs[0].kind, TabKind::Settings);
            assert!(view.tabs[0].tear_off.is_none());
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn library_directory_toggle_stays_reachable_and_persists() {
    let (mut cx, handle, dir) = ui("library-directory");
    handle
        .update(&mut cx, |view, _, cx| {
            view.page = WorkspacePage::Materials;
            cx.notify();
        })
        .unwrap();
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    visual.simulate_resize(gpui::size(gpui::px(900.), gpui::px(680.)));
    for visible in [false, true] {
        paint(handle, &mut cx);
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
        let toggle = visual.debug_bounds("show-directory").unwrap();
        assert!(toggle.top() >= visual.debug_bounds("app-bar").unwrap().bottom());
        assert!(toggle.right() < gpui::px(900.));
        visual.simulate_click(toggle.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(prefs::load(dir.to_str().unwrap()).nav_visible, visible);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn material_picker_checks_files_without_project_root_restrictions() {
    use super::folder_picker::PickerTarget;
    let (mut cx, handle, dir) = ui("material-picker");
    let vault = dir.join("vault");
    let pdf = vault.join("选读.PDF");
    std::fs::create_dir_all(vault.join("sub")).unwrap();
    std::fs::copy(SAMPLE_PDF, &pdf).unwrap();
    std::fs::write(vault.join("notes.md"), "text").unwrap();
    handle
        .update(&mut cx, |view, window, cx| {
            view.material
                .store()
                .create_project("笔记", &vault.to_string_lossy())
                .unwrap();
            view.reload_projects();
            view.open_picker(PickerTarget::ImportPath, Some(vault.clone()), window, cx);
            let entries = &view.picker.as_ref().unwrap().entries;
            assert_eq!(
                entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
                ["sub", "选读.PDF"]
            );
            for invalid in [vault.clone(), vault.join("notes.md")] {
                view.picker_select(invalid, cx);
                assert!(view.picker.as_ref().unwrap().selected.is_none());
            }
            view.picker_select(pdf.clone(), cx);
            assert_eq!(view.picker.as_ref().unwrap().selected.as_ref(), Some(&pdf));
            view.picker_enter(vault.join("sub"), window, cx);
            assert!(view.picker.as_ref().unwrap().selected.is_none());
            view.picker_navigate(window, cx, super::folder_picker::FolderPicker::up);
            view.picker_select(pdf.clone(), cx);
            std::fs::remove_file(&pdf).unwrap();
            view.picker_choose(window, cx);
            assert!(view.picker.as_ref().unwrap().notice.is_some());
            assert!(!view.importing);
            std::fs::copy(SAMPLE_PDF, &pdf).unwrap();
            view.picker_select(pdf, cx);
            view.picker_choose(window, cx);
            assert!(view.picker.is_none());
            assert!(view.importing);
            view.picker_choose(window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(view.materials.len(), 1, "{}", view.status)
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn library_directory_opens_from_focus_with_either_preference() {
    let (mut cx, handle, dir) = ui("library-focus");
    for visible in [false, true] {
        handle
            .update(&mut cx, |view, _, cx| {
                view.page = WorkspacePage::Materials;
                view.set_nav_visible(visible, cx);
                view.focus_mode = true;
                cx.notify();
            })
            .unwrap();
        paint(handle, &mut cx);
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
        assert!(visual.debug_bounds("nav-scroll").is_none());
        let toggle = visual.debug_bounds("show-directory").unwrap();
        visual.simulate_click(toggle.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        paint(handle, &mut cx);
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), &cx);
        assert!(visual.debug_bounds("nav-scroll").is_some());
        handle
            .update(&mut cx, |view, _, _| {
                assert!(!view.focus_mode && view.nav_visible)
            })
            .unwrap();
    }
    let _ = std::fs::remove_dir_all(dir);
}

fn picker_click(
    handle: gpui::WindowHandle<WorkspaceView>,
    cx: &mut gpui::TestAppContext,
    id: &'static str,
) {
    paint(handle, cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), cx);
    let b = visual
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("缺少 {id}"));
    visual.simulate_click(b.center(), gpui::Modifiers::default());
    cx.run_until_parked();
}

#[test]
fn picker_sidebar_resizes_and_history_navigates_real_rows() {
    let (mut cx, handle, dir) = ui("picker-size");
    let folder = dir.join("深层目录".repeat(14));
    std::fs::create_dir_all(folder.join("chapter")).unwrap();
    handle
        .update(&mut cx, |view, w, cx| {
            view.open_picker(
                folder_picker::PickerTarget::ImportPath,
                Some(folder.clone()),
                w,
                cx,
            )
        })
        .unwrap();
    for (width, height, sidebar) in [(1050., 820., true), (500., 395., false)] {
        gpui::VisualTestContext::from_window(handle.into(), &cx)
            .simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        paint(handle, &mut cx);
        paint(handle, &mut cx);
        let mut vis = gpui::VisualTestContext::from_window(handle.into(), &cx);
        let panel = vis.debug_bounds("folder-picker").unwrap();
        assert_eq!(vis.debug_bounds("picker-places").is_some(), sidebar);
        assert!(
            panel.size.width <= gpui::px(847.)
                && panel.top() >= gpui::px(0.)
                && panel.bottom() <= gpui::px(height)
        );
        for id in [
            "picker-search",
            "picker-back",
            "picker-choose",
            "picker-cancel",
            "picker-row-chapter",
        ] {
            let b = vis.debug_bounds(id).unwrap();
            assert!(
                b.left() >= panel.left()
                    && b.right() <= panel.right()
                    && b.bottom() <= panel.bottom()
                    && b.size.width > gpui::px(0.),
                "{id} {b:?} {panel:?}"
            );
        }
    }
    for (id, expected) in [
        ("picker-row-chapter", folder.join("chapter")),
        ("picker-back", folder.clone()),
        ("picker-forward", folder.join("chapter")),
        ("picker-up", folder.clone()),
    ] {
        picker_click(handle, &mut cx, id);
        handle
            .update(&mut cx, |view, _, _| {
                assert_eq!(view.picker.as_ref().unwrap().cwd, expected, "{id}")
            })
            .unwrap();
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn picker_keyboard_filters_scrolls_and_restores_focus() {
    let (mut cx, handle, dir) = ui("picker-keys");
    let folder = dir.join("books");
    std::fs::create_dir(&folder).unwrap();
    for i in 0..45 {
        std::fs::create_dir(folder.join(format!("item-{i:02}"))).unwrap();
    }
    handle
        .update(&mut cx, |view, w, cx| {
            w.focus(&view.global_search.read(cx).focus_handle(cx), cx);
            view.open_picker(
                folder_picker::PickerTarget::ProjectRoot,
                Some(folder.clone()),
                w,
                cx,
            );
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.simulate_keystrokes(handle.into(), "up");
    paint(handle, &mut cx);
    let mut vis = gpui::VisualTestContext::from_window(handle.into(), &cx);
    let last = vis.debug_bounds("picker-row-item-44").unwrap();
    assert!(last.bottom() <= vis.debug_bounds("picker-list").unwrap().bottom());
    cx.simulate_keystrokes(handle.into(), "cmd-f");
    paint(handle, &mut cx);
    cx.simulate_input(handle.into(), "item-15");
    cx.run_until_parked();
    paint(handle, &mut cx);
    let mut vis = gpui::VisualTestContext::from_window(handle.into(), &cx);
    assert!(vis.debug_bounds("picker-row-item-15").is_some());
    assert!(vis.debug_bounds("picker-row-item-00").is_none());
    handle
        .update(&mut cx, |v, _, _| {
            assert!(v.picker.as_ref().unwrap().selected.is_none())
        })
        .unwrap();
    cx.simulate_keystrokes(handle.into(), "down enter");
    handle
        .update(&mut cx, |v, w, cx| {
            assert!(v.picker.is_none());
            assert_eq!(
                v.project_root.read(cx).value().to_string(),
                folder.join("item-15").to_string_lossy()
            );
            assert!(v.global_search.read(cx).focus_handle(cx).is_focused(w));
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn picker_escape_cancels_name_then_filter_then_dialog() {
    let (mut cx, handle, dir) = ui("picker-esc");
    handle
        .update(&mut cx, |v, w, cx| {
            v.open_picker(
                folder_picker::PickerTarget::ProjectRoot,
                Some(dir.clone()),
                w,
                cx,
            )
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.simulate_keystrokes(handle.into(), "ctrl-f");
    paint(handle, &mut cx);
    cx.simulate_input(handle.into(), "absent");
    cx.run_until_parked();
    paint(handle, &mut cx);
    assert!(
        gpui::VisualTestContext::from_window(handle.into(), &cx)
            .debug_bounds("picker-empty")
            .is_some()
    );
    picker_click(handle, &mut cx, "picker-new-folder");
    paint(handle, &mut cx);
    cx.simulate_input(handle.into(), "do-not-create");
    cx.simulate_keystrokes(handle.into(), "escape");
    handle
        .update(&mut cx, |v, _, cx| {
            assert!(!v.picker.as_ref().unwrap().naming);
            assert_eq!(v.picker_search.read(cx).value().as_ref(), "absent");
        })
        .unwrap();
    assert!(!dir.join("do-not-create").exists());
    paint(handle, &mut cx);
    cx.simulate_keystrokes(handle.into(), "escape");
    handle
        .update(&mut cx, |v, _, cx| {
            assert!(v.picker.is_some());
            assert!(v.picker_search.read(cx).value().is_empty());
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.simulate_keystrokes(handle.into(), "escape");
    handle
        .update(&mut cx, |v, _, _| assert!(v.picker.is_none()))
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn picker_ime_enter_is_not_folder_creation_and_current_directory_is_selectable() {
    let (mut cx, handle, dir) = ui("picker-ime");
    let folder = dir.join("parent");
    std::fs::create_dir_all(folder.join("child")).unwrap();
    handle
        .update(&mut cx, |v, w, cx| {
            v.open_picker(
                folder_picker::PickerTarget::ProjectRoot,
                Some(folder.clone()),
                w,
                cx,
            )
        })
        .unwrap();
    picker_click(handle, &mut cx, "picker-current");
    handle
        .update(&mut cx, |v, _, _| {
            assert_eq!(v.picker.as_ref().unwrap().selected.as_ref(), Some(&folder))
        })
        .unwrap();
    picker_click(handle, &mut cx, "picker-new-folder");
    paint(handle, &mut cx);
    handle
        .update(&mut cx, |v, w, cx| {
            v.picker_name.update(cx, |state, cx| {
                state.replace_and_mark_text_in_range(None, "shu", Some(3..3), w, cx);
                assert!(state.is_composing());
            });
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.simulate_keystrokes(handle.into(), "enter");
    assert!(!folder.join("shu").exists());
    handle
        .update(&mut cx, |v, w, cx| {
            assert!(v.picker.as_ref().unwrap().naming);
            v.picker_name.update(cx, |s, cx| {
                s.unmark_text(w, cx);
                s.set_value("数学", w, cx);
            });
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.simulate_keystrokes(handle.into(), "enter");
    assert!(folder.join("数学").is_dir());
    handle
        .update(&mut cx, |v, _, _| {
            assert_eq!(
                v.picker.as_ref().unwrap().selected,
                Some(folder.join("数学"))
            )
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn picker_search_focus_disarms_the_previous_pdf_before_enter() {
    let (mut cx, handle, dir) = ui("picker-search-focus");
    let files = dir.join("files");
    std::fs::create_dir(&files).unwrap();
    std::fs::copy(SAMPLE_PDF, files.join("old.pdf")).unwrap();
    handle
        .update(&mut cx, |v, w, cx| {
            v.open_picker(folder_picker::PickerTarget::ImportPath, Some(files), w, cx)
        })
        .unwrap();
    picker_click(handle, &mut cx, "picker-row-old.pdf");
    handle
        .update(&mut cx, |v, _, _| {
            assert!(v.picker.as_ref().unwrap().selected.is_some())
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.simulate_keystrokes(handle.into(), "cmd-f");
    paint(handle, &mut cx);
    cx.simulate_keystrokes(handle.into(), "enter");
    handle
        .update(&mut cx, |v, _, _| {
            assert!(
                v.picker.as_ref().is_some_and(|p| p.selected.is_none()),
                "搜索时不能确认旧文件"
            );
            assert!(!v.importing && v.materials.is_empty());
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn saved_wiki_reading_is_read_only_and_editing_uses_the_chat_pane() {
    let (mut cx, handle, dir) = ui("wiki-compare");
    let (page, insight) = handle
        .update(&mut cx, |view, w, cx| {
            let project = enter_scratch_project(view, w, cx, &dir);
            let c = view
                .knowledge
                .create_concept_in(&project, "", "细胞")
                .unwrap();
            let insight = view
                .knowledge
                .create_wiki_in(
                    &project,
                    "",
                    "细胞膜体系",
                    ueberneon_domain::WikiKind::Insight,
                )
                .unwrap();
            view.knowledge
                .save_page_content(
                    &insight.id,
                    &format!("膜分隔空间。\n\n[细胞](wiki:{})", c.id),
                    None,
                )
                .unwrap();
            view.knowledge.mark_concept_saved(&insight.id).unwrap();
            view.knowledge.mark_concept_saved(&c.id).unwrap();
            let page = view.material.store().get_page(&c.id).unwrap().unwrap();
            view.reload(w, cx);
            let ix = view.rows.iter().position(|r| r.concept.id == c.id).unwrap();
            view.open_concept(ix, w, cx);
            view.set_page_mode(PageMode::Read, cx);
            (page, insight.id)
        })
        .unwrap();
    paint(handle, &mut cx);
    cx.run_until_parked();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("wiki-preview-insight").is_some());
    assert!(
        visual
            .debug_bounds("knowledge-reading-column")
            .unwrap()
            .size
            .height
            > px(100.)
    );
    let left = visual.debug_bounds("wiki-main").unwrap();
    let right = visual.debug_bounds("wiki-related").unwrap();
    assert!(left.size.width > px(0.) && left.right() <= right.left() && right.size.width > px(0.));
    handle
        .update(&mut cx, |view, w, cx| {
            let session = view.active_chat.clone().unwrap();
            assert!(view.edited_concepts(&session, cx).is_empty());
            // 搜索结果中只有主概念。打开右栏目标需要清掉搜索，不能丢失本页草稿。
            view.search
                .update(cx, |s, cx| s.set_value("细胞.md", w, cx));
            view.reload(w, cx);
            assert_eq!(view.rows.len(), 1);
            assert_eq!(view.selected_id().as_deref(), Some(page.id.as_str()));
            view.editor
                .update(cx, |s, cx| s.set_value("未保存的正文", w, cx));
            view.open_wiki_target(&insight, w, cx);
            assert!(view.search.read(cx).value().is_empty());
            assert_eq!(view.selected_id().as_deref(), Some(insight.as_str()));
            let back = view.wiki_back.last().unwrap().clone();
            assert_eq!(back, page.id);
            view.open_wiki_target(&back, w, cx);
            assert_eq!(view.selected_id().as_deref(), Some(page.id.as_str()));
            assert!(view.wiki_back.is_empty());
            assert_eq!(view.editor.read(cx).value().as_ref(), "未保存的正文");
            assert!(view.page_dirty(cx));
            view.set_page_mode(PageMode::Edit, cx);
        })
        .unwrap();
    paint(handle, &mut cx);
    assert!(
        gpui::VisualTestContext::from_window(handle.into(), &mut cx)
            .debug_bounds("wiki-related")
            .is_none()
    );
    handle
        .update(&mut cx, |view, w, cx| {
            view.go_to(shell::WorkspacePage::Materials, w, cx)
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("library-open-import").is_some());
    assert!(visual.debug_bounds("wiki-library").is_none());
    assert!(visual.debug_bounds("wiki-related").is_none());
    handle
        .update(&mut cx, |view, w, cx| {
            view.go_to(shell::WorkspacePage::Knowledge, w, cx);
            view.set_page_mode(PageMode::Read, cx);
            view.edit_saved_wiki(&page, w, cx);
            let chat = view.chat().unwrap();
            assert!(!chat.reader_collapsed);
            assert!(chat.reader_pane.read(cx).concept_edit);
            assert_eq!(
                chat.reader_pane.read(cx).concept_page.as_deref(),
                Some(page.id.as_str())
            );
            view.wiki_kind = ueberneon_domain::WikiKind::Question;
            view.new_concept
                .update(cx, |state, cx| state.set_value("膜如何分隔空间", w, cx));
            view.create_related_wiki(&page.id, w, cx).unwrap();
            let pane = view.chat().unwrap().reader_pane.read(cx);
            assert!(
                pane.concept_body
                    .read(cx)
                    .value()
                    .contains(&format!("wiki:{}", page.id))
            );
            let new_id = pane.concept_page.clone().unwrap();
            assert_eq!(
                view.material
                    .store()
                    .get_page(&new_id)
                    .unwrap()
                    .unwrap()
                    .page_type,
                "question"
            );
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("reader-concept-editor").is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn knowledge_previews_publish_only_after_save_and_refresh_on_return() {
    let (mut cx, handle, dir) = ui("wiki-refresh");
    let (main, question) = handle
        .update(&mut cx, |view, w, cx| {
            let project = enter_scratch_project(view, w, cx, &dir);
            let main = view
                .knowledge
                .create_concept_in(&project, "", "细胞")
                .unwrap();
            let q = view
                .knowledge
                .create_wiki_in(
                    &project,
                    "",
                    "质膜如何工作",
                    ueberneon_domain::WikiKind::Question,
                )
                .unwrap();
            view.knowledge.mark_concept_saved(&q.id).unwrap();
            view.reload(w, cx);
            let ix = view
                .rows
                .iter()
                .position(|r| r.concept.id == main.id)
                .unwrap();
            view.open_concept(ix, w, cx);
            let draft = format!("未保存的正文 [问题](wiki:{})", q.id);
            view.editor.update(cx, |s, cx| s.set_value(draft, w, cx));
            view.set_page_mode(PageMode::Read, cx);
            (main.id, q.id)
        })
        .unwrap();
    let preview = |cx: &mut gpui::TestAppContext, selector: &'static str| {
        paint(handle, cx);
        cx.run_until_parked();
        paint(handle, cx);
        let mut visual = gpui::VisualTestContext::from_window(handle.into(), cx);
        assert!(visual.debug_bounds("wiki-related").is_some());
        visual.debug_bounds(selector).is_some()
    };
    assert!(preview(&mut cx, "wiki-preview-question"));
    handle
        .update(&mut cx, |view, w, cx| {
            assert!(
                view.page_render
                    .as_ref()
                    .unwrap()
                    .body
                    .starts_with("未保存的正文")
            );
            view.open_wiki_target(&question, w, cx);
        })
        .unwrap();
    assert!(!preview(&mut cx, "wiki-preview-concept"));
    handle
        .update(&mut cx, |view, w, cx| view.open_wiki_target(&main, w, cx))
        .unwrap();
    assert!(preview(&mut cx, "wiki-preview-question"));
    handle
        .update(&mut cx, |view, _, cx| {
            view.save_page(cx);
            assert!(!view.page_dirty(cx), "{}", view.status);
        })
        .unwrap();
    assert!(preview(&mut cx, "wiki-preview-question"));
    handle
        .update(&mut cx, |view, w, cx| {
            view.open_wiki_target(&question, w, cx)
        })
        .unwrap();
    assert!(preview(&mut cx, "wiki-preview-concept"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn inline_citations_reopen_the_right_page_after_restart() {
    let (mut cx, handle, dir) = ui("inline-citation");
    handle
        .update(&mut cx, |v, _, cx| {
            v.import_file(PathBuf::from(OUTLINE_PDF), cx)
        })
        .unwrap();
    cx.run_until_parked();
    let (session, answer, material, prior, first) = handle
        .update(&mut cx, |v, _, cx| {
            v.reload_materials(cx);
            let session = v.active_chat.clone().unwrap();
            assert!(v.persist_chat(&session, "出处", cx));
            let store = v.material.store_arc();
            let material = v.materials[0].material.id.clone();
            let sources = [1, 2, 3].map(|index| ContextSource {
                index,
                kind: SourceKind::MaterialPage,
                title: "材料".into(),
                snippet: String::new(),
                material_id: Some(material.clone()),
                page: Some(index as u32),
                concept_id: None,
                span: Some(ueberneon_agent::chat::MaterialSpan {
                    block_id: format!("b{index}"),
                    start: 0,
                    end: 2,
                    rects: vec![ueberneon_material::Rect {
                        x: 10.,
                        y: 20.,
                        width: 30.,
                        height: 12.,
                    }],
                }),
            });
            store
                .append_message(&session, "user", "出处", None)
                .unwrap();
            let old = serde_json::to_string(&sources).unwrap();
            let prior = store
                .append_message(&session, "assistant", "旧数组[1]", Some(&old))
                .unwrap();
            store
                .append_message(&session, "user", "再问", None)
                .unwrap();
            let first = store
                .append_message(&session, "assistant", "前段[1]", None)
                .unwrap();
            let chunks =
                ["引言", "。\n## 依据\n[", "2] 第二处"].map(|s| StreamSegment::Text(s.into()));
            let blocks = live_blocks(&chunks);
            let [LiveBlock::Text(body)] = blocks.as_slice() else {
                panic!("应合并回答文本分片")
            };
            let answer = store
                .append_message(&session, "assistant", &body, None)
                .unwrap();
            store
                .attach_citations(&session, &citation_links::encode(&sources).unwrap())
                .unwrap();
            (session, answer.id, material, prior.id, first.id)
        })
        .unwrap();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let services = Services::at(ws, None).unwrap();
    let reopened = cx.add_window(|window, cx| WorkspaceView::new(services, window, cx));
    reopened
        .update(&mut cx, |v, _, cx| {
            v.reload_chat(&session);
            let turn = v.chat_tabs[&session].messages.last().unwrap();
            assert_eq!(turn.id, answer);
            let messages = &v.chat_tabs[&session].messages;
            assert!(
                !messages
                    .iter()
                    .find(|m| m.id == prior)
                    .unwrap()
                    .links
                    .contains(1)
            );
            assert!(
                messages
                    .iter()
                    .find(|m| m.id == first)
                    .unwrap()
                    .links
                    .contains(1)
            );
            assert!(turn.links.contains(2));
            assert!(!turn.links.missing(1));
            assert!(turn.links.missing(3));
            assert!(
                !messages
                    .iter()
                    .find(|m| m.id == prior)
                    .unwrap()
                    .links
                    .missing(3)
            );
            let body = "[2] 第二处";
            assert!(
                turn.links
                    .markdown(body, turn.content.len() - body.len())
                    .contains("ueberneon-cite:2")
            );
            cx.notify();
        })
        .unwrap();
    paint(reopened, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(reopened.into(), &mut cx);
    let offset = "引言。\n".len();
    let bounds = visual
        .debug_bounds(Box::leak(
            format!("reply-full-{answer}-body-{offset}").into_boxed_str(),
        ))
        .unwrap();
    visual.simulate_click(
        gpui::point(bounds.origin.x + px(9.), bounds.origin.y + px(14.)),
        gpui::Modifiers::default(),
    );
    visual.run_until_parked();
    reopened
        .update(&mut cx, |v, _, cx| {
            let pane = v.chat_tabs[&session].reader_pane.read(cx);
            assert_eq!(
                pane.state.hit_highlight.as_ref().map(|hit| hit.page),
                Some(2),
                "正文 [2] 要跳到第二页"
            );
            for (index, expected) in [(1, 1), (2, 2), (99, 2)] {
                v.open_inline_citation(
                    &session,
                    if index == 1 { &first } else { &answer },
                    index,
                    cx,
                );
                let pane = v.chat_tabs[&session].reader_pane.read(cx);
                let hit = pane.state.hit_highlight.as_ref().unwrap();
                assert_eq!(hit.material_id, material);
                assert_eq!(hit.page, expected);
            }
        })
        .unwrap();
    // 正文跳转打开阅读气泡。展开来源列表，点击第一条应定位到另一页。
    paint(reopened, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(reopened.into(), &mut cx);
    let toggle = Box::leak(format!("citations-mini-{answer}").into_boxed_str());
    let chip = Box::leak(format!("cite-{answer}-0").into_boxed_str());
    assert!(visual.debug_bounds(chip).is_none());
    click_citation_control(&mut visual, toggle);
    click_citation_control(&mut visual, chip);
    reopened
        .update(&mut cx, |v, _, cx| {
            let pane = v.chat_tabs[&session].reader_pane.read(cx);
            assert_eq!(
                pane.state.hit_highlight.as_ref().map(|hit| hit.page),
                Some(1)
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

fn click_citation_control(visual: &mut gpui::VisualTestContext, selector: &'static str) {
    let point = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("未找到 {selector}"))
        .center();
    visual.simulate_click(point, gpui::Modifiers::default());
    visual.run_until_parked();
    visual.update(|window, cx| window.draw(cx).clear(cx));
}

#[test]
fn citation_lists_start_closed_and_toggle_per_answer_and_view() {
    let (mut cx, handle, dir) = ui("fold-citations");
    handle
        .update(&mut cx, |view, _, cx| {
            let chat = view.chat_mut().unwrap();
            for (id, role, body, count) in [
                ("q1", "user", "问题一", 0),
                ("a1", "assistant", "回答一", 1),
                ("q2", "user", "选文", 1),
                ("a2", "assistant", "答\n## 分节\n正文", 2),
                ("empty", "assistant", "补充", 0),
            ] {
                let citations = (1..=count)
                    .map(|index| ContextSource {
                        index,
                        kind: SourceKind::MaterialPage,
                        title: "材料".into(),
                        snippet: "位置\n选文".into(),
                        material_id: Some("book".into()),
                        page: Some(index as u32),
                        concept_id: None,
                        span: None,
                    })
                    .collect();
                chat.messages.push(RenderedTurn {
                    id: id.into(),
                    role: role.into(),
                    content: body.into(),
                    process: vec![],
                    citations,
                    links: Default::default(),
                });
            }
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(
        visual.debug_bounds("cite-a2-0").is_none(),
        "回答来源默认收起"
    );
    assert!(
        visual.debug_bounds("cite-q2-0").is_some(),
        "用户选文始终展示"
    );
    assert!(visual.debug_bounds("citations-full-q2").is_none());
    assert!(visual.debug_bounds("citations-full-empty").is_none());
    assert!(visual.debug_bounds("citations-full-a1").is_some());
    for open in [true, false, true] {
        click_citation_control(&mut visual, "citations-full-a2");
        assert_eq!(visual.debug_bounds("cite-a2-1").is_some(), open);
        assert!(visual.debug_bounds("cite-a1-0").is_none());
        assert!(visual.debug_bounds("reply-full-a2-body-4").is_some());
    }
    handle
        .update(&mut cx, |v, _, cx| {
            v.chat_mut().unwrap().reader_collapsed = false;
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("cite-a2-0").is_none());
    click_citation_control(&mut visual, "citations-mini-a2");
    assert!(visual.debug_bounds("cite-a2-0").is_some());
    assert!(visual.debug_bounds("reply-mini-a2-body-4").is_none());
    click_citation_control(&mut visual, "citations-mini-a2");
    assert!(visual.debug_bounds("cite-a2-0").is_none());
    handle
        .update(&mut cx, |v, _, cx| {
            v.chat_mut().unwrap().reader_collapsed = true;
            cx.notify();
        })
        .unwrap();
    paint(handle, &mut cx);
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), &mut cx);
    assert!(visual.debug_bounds("cite-a2-1").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
