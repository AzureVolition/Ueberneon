//! PDF material view (Phase 0 spike, reused in Phase 1 as the Material pane).

use std::sync::Arc;

// Import precisely: a glob would pull in gpui's `test` attribute macro and
// shadow the standard `#[test]` in this module.
use gpui_kit::{Image, ImageFormat};

pub struct PdfPageView {
    pub image: Arc<Image>,
    pub width: f32,
    pub height: f32,
}

/// Rasterise page `page_index` of a PDF with our own PDFium wrapper and wrap it
/// for GPUI's `img`. gpui-kit ships no PDF component, so this is the whole
/// PDF pipeline: PDFium bitmap -> PNG bytes -> `Image`.
pub fn render_page(
    path: &std::path::Path,
    page_index: u32,
    scale: f32,
) -> Result<PdfPageView, String> {
    if !path.is_file() {
        return Err(format!("找不到材料文件: {}", path.display()));
    }
    let doc = ueberneon_pdf::open(path).map_err(|e| format!("打开 PDF 失败: {e}"))?;
    if page_index >= doc.page_count() {
        return Err(format!(
            "页码越界: {page_index}（共 {} 页）",
            doc.page_count()
        ));
    }
    let png = doc
        .render_page_png(page_index, scale)
        .map_err(|e| format!("渲染失败: {e}"))?;
    let (w, h) = doc
        .page_size(page_index)
        .map_err(|e| format!("读取页面尺寸失败: {e}"))?;

    Ok(PdfPageView {
        image: Arc::new(Image::from_bytes(ImageFormat::Png, png)),
        width: w * scale,
        height: h * scale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/sample-cjk.pdf"
    );

    #[test]
    fn renders_sample_page_to_bitmap() {
        let page = render_page(std::path::Path::new(SAMPLE), 0, 1.5).expect("should render");
        assert!(page.width > 100.0, "unexpected width {}", page.width);
        assert!(page.height > 100.0, "unexpected height {}", page.height);
    }

    #[test]
    fn out_of_range_page_is_an_error_not_a_panic() {
        let err = match render_page(std::path::Path::new(SAMPLE), 9999, 1.0) {
            Ok(_) => panic!("out-of-range page should fail"),
            Err(e) => e,
        };
        assert!(err.contains("页码越界"), "unexpected error: {err}");
    }
}
