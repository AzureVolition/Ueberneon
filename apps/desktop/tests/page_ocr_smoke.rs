//! 扫描页 OCR 冒烟测试：模型未安装时直接跳过，不把 CI 绑在本地模型上。

#[test]
fn scanned_page_can_be_recognized_when_a_model_is_installed() {
    let backend = match ueberneon_page_ocr::backend_arc() {
        Ok(backend) => backend,
        Err(_) => {
            eprintln!("跳过：未安装 ~/.ueberneon/page-ocr-models");
            return;
        }
    };

    let pdf = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/sample-scanned.pdf");
    let doc = ueberneon_pdf::open(&pdf).expect("open scanned fixture");
    let png = doc.render_page_png(0, 2.0).expect("render page");
    let image = image::load_from_memory(&png)
        .expect("decode png")
        .to_rgba8();

    let lines = backend
        .recognize_page_rgba(image.as_raw(), image.width(), image.height())
        .expect("recognize page");
    assert!(!lines.is_empty(), "scanned page should produce OCR lines");
    let text = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    eprintln!("OCR: {text}");
    assert!(
        text.chars().filter(|c| !c.is_whitespace()).count() >= 4,
        "OCR should produce some text, got {text:?}"
    );
}

/// 字符框精度：rec 的 CTC 时序给出每个字符自己的横区间，替代「按字数均分」。
///
/// 均分算法的判据很干脆——同一行里每个字的框等宽（`max/min == 1.0`）。所以
/// 「宽度比 > 1.5」这条断言就是「精度真的提高了」的可执行定义；如果哪天它退回
/// 均分，这条测试会立刻失败。
#[test]
fn char_boxes_are_ink_aware_not_an_even_split() {
    let backend = match ueberneon_page_ocr::backend_arc() {
        Ok(backend) => backend,
        Err(_) => {
            eprintln!("跳过：未安装 ~/.ueberneon/page-ocr-models");
            return;
        }
    };

    let pdf = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/sample-scanned.pdf");
    let doc = ueberneon_pdf::open(&pdf).expect("open scanned fixture");
    let png = doc.render_page_png(0, 2.0).expect("render page");
    let image = image::load_from_memory(&png)
        .expect("decode png")
        .to_rgba8();
    let lines = backend
        .recognize_page_rgba(image.as_raw(), image.width(), image.height())
        .expect("recognize page");
    assert!(!lines.is_empty(), "扫描页应产生 OCR 行");

    let mut checked = 0usize;
    for line in &lines {
        if line.chars.len() < 2 {
            continue;
        }
        checked += 1;
        let widths: Vec<f64> = line
            .chars
            .iter()
            .map(|c| (c.x1 - c.x0).max(0.0))
            .filter(|w| *w > 0.0)
            .collect();
        let min = widths.iter().cloned().fold(f64::INFINITY, f64::min);
        let max = widths.iter().cloned().fold(0.0f64, f64::max);
        assert!(
            max / min > 1.5,
            "字符宽度必须随字形变化（均分算法下恒为 1.0）: {:?} -> {:?}",
            line.text,
            widths
        );
        // 阅读顺序里的横坐标必须单调，且每个字符框都落在行框内。
        for pair in line.chars.windows(2) {
            assert!(
                pair[1].x0 >= pair[0].x0 - 1e-6,
                "行内字符应按 x 递增: {:?}",
                line.text
            );
        }
        for c in &line.chars {
            assert!(
                c.x0 >= line.x0 - 0.005
                    && c.x1 <= line.x1 + 0.005
                    && c.y0 >= line.y0 - 0.005
                    && c.y1 <= line.y1 + 0.005,
                "字符框必须含于行框: {:?} in {:?}",
                c,
                (line.x0, line.y0, line.x1, line.y1)
            );
        }
        // 相邻字符之间不应留下空隙：中点补齐后应基本连续。
        for pair in line.chars.windows(2) {
            let gap = pair[1].x0 - pair[0].x1;
            assert!(
                gap.abs() < 0.01,
                "同一行的字符框应连续（不留空洞）: gap={gap} in {:?}",
                line.text
            );
        }
    }
    assert!(checked > 0, "至少要有一行多字符文本可校验");
}

/// 行几何要能直接当引用定位用：pt 坐标、落在页面内。
#[test]
fn line_geometry_is_usable_for_citation() {
    let backend = match ueberneon_page_ocr::backend_arc() {
        Ok(backend) => backend,
        Err(_) => {
            eprintln!("跳过：未安装 ~/.ueberneon/page-ocr-models");
            return;
        }
    };
    let pdf = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/sample-scanned.pdf");
    let doc = ueberneon_pdf::open(&pdf).expect("open scanned fixture");
    let (page_w_pt, page_h_pt) = doc.page_size(0).expect("page size");
    let png = doc.render_page_png(0, 2.0).expect("render page");
    let image = image::load_from_memory(&png)
        .expect("decode png")
        .to_rgba8();
    let lines = backend
        .recognize_page_rgba(image.as_raw(), image.width(), image.height())
        .expect("recognize page");
    let boxes = ueberneon_page_ocr::page_line_boxes(&lines, page_w_pt as f64, page_h_pt as f64);
    assert!(!boxes.is_empty());
    for b in &boxes {
        assert!(b.x0 >= -1.0 && b.x1 <= page_w_pt as f64 + 1.0, "{b:?}");
        assert!(b.y0 >= -1.0 && b.y1 <= page_h_pt as f64 + 1.0, "{b:?}");
        assert!(b.x1 > b.x0 && b.y1 > b.y0, "{b:?}");
    }
}
