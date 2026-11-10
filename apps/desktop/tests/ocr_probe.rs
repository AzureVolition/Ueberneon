//! Manual probe for the formula OCR backend.
//!
//! `#[ignore]` by default: it loads a 334 MB ONNX model and takes seconds.
//! Run with:
//!   FORMULA_SAMPLE=/tmp/formula-sample.png \
//!     cargo test -p ueberneon-desktop --test ocr_probe -- --ignored --nocapture
//!
//! Pointing `FORMULA_SAMPLE` at a cropped formula image is the only honest way
//! to judge recognition quality — the model is trained on tight formula crops,
//! so feeding it a whole page of prose produces confident nonsense.

#[test]
#[ignore = "loads a large ONNX model; run manually"]
fn probe_formula_ocr() {
    let models = ueberneon_ocr::discover_models();
    println!("发现的模型: {models:?}");
    if models.is_empty() {
        println!("没有模型，跳过");
        return;
    }

    let sample = std::env::var("FORMULA_SAMPLE").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sample-cjk.pdf"
        )
        .to_string()
    });
    let path = std::path::Path::new(&sample);

    let image = if sample.ends_with(".pdf") {
        let doc = ueberneon_pdf::open(path).expect("open pdf");
        let png = doc.render_page_png(0, 2.0).expect("render");
        image::load_from_memory(&png)
            .expect("decode png")
            .to_rgba8()
    } else {
        image::open(path).expect("decode image").to_rgba8()
    };
    let (w, h) = image.dimensions();

    let backend = ueberneon_ocr::backend_arc().expect("backend");
    let started = std::time::Instant::now();
    match backend.recognize_rgba(image.as_raw(), w, h) {
        Ok(latex) => println!(
            "样本 {sample} ({w}×{h})\n耗时 {:?}\nLaTeX: {latex}",
            started.elapsed()
        ),
        Err(e) => println!("识别失败 ({:?}): {e}", started.elapsed()),
    }
}
