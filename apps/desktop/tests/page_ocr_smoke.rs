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
