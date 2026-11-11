//! 一页文本的统一入口。
//!
//! 在此之前「这一页的文字」有两条互不相通的路：PDFium 文字层（导入时写进
//! `document_blocks`）和 OCR（只有阅读器渲染时才会跑）。Agent 遍历块时因此读不到
//! 用户没打开过的扫描页，任何人想再要一次 OCR 文本都只能把「渲染 → 识别 → 回填」
//! 重写一遍。
//!
//! 这里只定义**契约**：`page_text` 先看文字层，没有就问 OCR provider，没有就返回
//! 空。OCR 实现由宿主注入（`set_ocr_provider`），所以本 crate 不依赖任何模型运行时
//! ——`ueberneon-page-ocr` 仍是叶子 crate。

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use crate::LineBox;

/// 这一页的文本是从哪来的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageTextSource {
    /// PDF 自带文字层（导入时已写进页块）。
    TextLayer,
    /// 扫描页 OCR 的结果。
    Ocr,
}

/// 一个字符在页面上的位置（归一化坐标，原点左上）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageChar {
    pub ch: char,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 一页的文本 + 几何。
#[derive(Debug, Clone, PartialEq)]
pub struct PageText {
    pub text: String,
    /// 页面 pt 坐标的行框，可直接写进 `SourceLocator`。
    pub lines: Vec<LineBox>,
    /// 字符级位置；空表示这一页没有字符级几何（文字层目前就是这种情况）。
    pub chars: Vec<PageChar>,
    pub source: PageTextSource,
}

/// provider 需要的上下文。
///
/// 把 `doc` 一起传进来是为了避免为「取一页文字」重新打开整个 PDF：阅读器已经
/// 有句柄，直接复用。
pub struct PageTextRequest<'a> {
    pub material_id: &'a str,
    pub workspace_root: &'a str,
    pub source_path: &'a Path,
    /// 0-based，与 `ueberneon_pdf` 一致。
    pub page_index: u32,
    pub page_w_pt: f32,
    pub page_h_pt: f32,
    pub doc: &'a ueberneon_pdf::PdfDocument,
}

/// 一页的 OCR 能力。实现方自己负责缓存与幂等。
pub trait OcrPageProvider: Send + Sync {
    fn ocr_page(&self, req: &PageTextRequest<'_>) -> Option<PageText>;
}

static PROVIDER: OnceLock<Mutex<Option<Arc<dyn OcrPageProvider>>>> = OnceLock::new();

/// 注册 OCR 实现（宿主在启动时调用一次）。重复注册会被忽略。
pub fn set_ocr_provider(provider: Arc<dyn OcrPageProvider>) {
    let slot = PROVIDER.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|p| p.into_inner());
    if guard.is_none() {
        *guard = Some(provider);
    }
}

pub fn ocr_provider() -> Option<Arc<dyn OcrPageProvider>> {
    PROVIDER
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
}
