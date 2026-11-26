//! 扫描页 OCR → 引用链路：OCR 出来的东西必须真的能搜到、能定位、能被 Agent 读。
//!
//! 模型未安装时直接跳过，不把 CI 绑在本地模型上（与 `page_ocr_smoke` 同规）。

use std::sync::Arc;

use ueberneon_material::{LineBox, MaterialService, Rect, SourceLocator, matching_lines};
use ueberneon_storage::Store;
use ueberneon_storage::filesystem::Workspace;

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn temp_store() -> (Arc<Store>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ueberneon-ocr-citation-{}", Store::next_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = Workspace::open(&dir).unwrap();
    (Arc::new(Store::open(ws).unwrap()), dir)
}

/// OCR 一页，返回 (整页文本, 行几何)。
fn ocr_first_page() -> Option<(String, Vec<LineBox>)> {
    let backend = ueberneon_page_ocr::backend_arc().ok()?;
    let pdf = fixture("sample-scanned.pdf");
    let doc = ueberneon_pdf::open(&pdf).expect("open scanned fixture");
    let (page_w_pt, page_h_pt) = doc.page_size(0).expect("page size");
    let png = doc.render_page_png(0, 2.0).expect("render page");
    let image = image::load_from_memory(&png)
        .expect("decode png")
        .to_rgba8();
    let lines = backend
        .recognize_page_rgba(image.as_raw(), image.width(), image.height())
        .expect("recognize page");
    let text = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let boxes = ueberneon_page_ocr::page_line_boxes(&lines, page_w_pt as f64, page_h_pt as f64)
        .into_iter()
        .map(|line| LineBox {
            rect: Rect {
                x: line.x0 as f32,
                y: line.y0 as f32,
                width: (line.x1 - line.x0) as f32,
                height: (line.y1 - line.y0) as f32,
            },
            text: line.text,
            // OCR 没有字形下标：行的字符区间为空，引用只能跳页、不高亮。
            ranges: Vec::new(),
        })
        .collect();
    Some((text, boxes))
}

/// 扫描页在 OCR 之前搜不到；OCR 回填之后必须搜得到、定位得到、能引用。
#[test]
fn ocr_of_a_scanned_page_becomes_searchable_and_citable() {
    let Some((text, lines)) = ocr_first_page() else {
        eprintln!("跳过：未安装 ~/.ueberneon/page-ocr-models");
        return;
    };
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service
        .import(&fixture("sample-scanned.pdf"))
        .expect("scanned pdf imports");

    // 导入时没有文字层：搜不到。
    assert!(
        store.search_blocks("Hello", 10).unwrap().is_empty(),
        "扫描页导入时不应有可检索文本"
    );

    assert!(
        service
            .fill_page_text_from_ocr(&report.material.id, 1, &text, &lines)
            .unwrap(),
        "空页块应被 OCR 文本回填"
    );

    // 可检索：命中的是扫描页这一块。
    let hits = store.search_blocks("Hello", 10).unwrap();
    assert_eq!(hits.len(), 1, "回填后应命中扫描页, got {hits:?}");
    assert_eq!(hits[0].content.as_deref(), Some(text.as_str()));

    // 可引用：定位器带页码 + 行几何，命中能定位到具体行。
    let locator: SourceLocator =
        serde_json::from_str(&hits[0].locator_json).expect("locator roundtrips");
    assert_eq!(locator.page(), Some(1));
    assert_eq!(locator.lines().len(), lines.len());
    assert!(
        !matching_lines(locator.lines(), "Hello").is_empty(),
        "命中要能定位到行, lines={:?}",
        locator.lines()
    );

    // 幂等：再回填一次不会重复写。
    assert!(
        !service
            .fill_page_text_from_ocr(&report.material.id, 1, "别的文本", &lines)
            .unwrap(),
        "已有内容的块不应被覆盖"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
