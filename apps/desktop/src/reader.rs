//! PDF reader with **cross-page text selection**.
//!
//! gpui-kit has no PDF component, so the reader is ours end to end:
//!
//! * PDFium renders a page to a bitmap (shown with `img`).
//! * PDFium also reports every glyph's bounding box. Those boxes are the
//!   selection layer — clicking does not hit DOM text, it binary-searches
//!   glyph boxes.
//! * A selection is a pair of `(page, char)` positions ordered in reading
//!   order, so a drag that leaves the bottom of one page and enters the top of
//!   the next produces one continuous selection, not two.
//!
//! This mirrors what the legacy Dioxus reader did (self-drawn selection rather
//! than browser/WebView selection), which is why cross-page selection is
//! possible at all: we own the coordinates.

use std::sync::Arc;

use gpui_kit::{ImageSource, RenderImage};

/// One glyph box in **page-local CSS pixels**, origin top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharBox {
    pub ch: char,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A position in the document's reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub page: u32,
    /// Index into that page's `chars`.
    pub ch: usize,
}

/// A selection, always normalised so `start <= end`.
///
/// `start.ch` is inclusive and `end.ch` is **exclusive**, matching
/// [`snap_to_word_end`]: the word under the cursor is fully included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub start: Pos,
    pub end: Pos,
}

impl Selection {
    /// Build a selection from two arbitrary endpoints (drag direction agnostic).
    pub fn new(a: Pos, b: Pos) -> Self {
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// A rendered page plus everything needed to select text on it.
#[derive(Clone)]
pub struct RenderedPage {
    pub index: u32,
    /// 页面位图。`RenderImage` 内部就是 BGRA，PDFium 的 BGRx 可以直接交进来，
    /// 交图走 `ImageSource::Render`——不经过 PNG 编解码（每页省 11–27ms）。
    pub image: Arc<RenderImage>,
    /// Displayed size in CSS pixels.
    pub width: f32,
    pub height: f32,
    /// Glyph boxes in the same coordinate space as `width`/`height`.
    pub chars: Arc<Vec<CharBox>>,
    /// CSS pixels per PDF point. Line geometry from the importer is stored in
    /// points, so painting it needs this factor.
    pub scale: f32,
}

impl RenderedPage {
    /// 这页的裸像素（BGRA）与光栅尺寸。
    ///
    /// 注意光栅尺寸**不等于** `width`/`height`：宽页会被降采样、两段式先上低清档。
    /// 拿显示坐标换算成像素坐标时要除的因子是 `raster_w / width`，不是 1。
    pub fn raster(&self) -> Raster<'_> {
        let size = self.image.size(0);
        Raster {
            width: size.width.0.max(0) as u32,
            height: size.height.0.max(0) as u32,
            bgra: self.image.as_bytes(0).unwrap_or(&[]),
        }
    }

    /// 交图用的源：GPUI 直接拿这张位图上屏，不再解码。
    pub fn image_source(&self) -> ImageSource {
        ImageSource::Render(self.image.clone())
    }
}

/// 一页的裸像素：BGRA，4 字节/像素，alpha 恒 255。
///
/// OCR 与选区裁切要的是像素，不是「PNG 字节」——存 PNG 就要多一次编码
/// （渲染侧）和一次解码（消费侧），而这层语义在两边都不需要。
#[derive(Clone, Copy)]
pub struct Raster<'a> {
    pub width: u32,
    pub height: u32,
    pub bgra: &'a [u8],
}

impl Raster<'_> {
    /// 转成 `image` 的 RGBA 缓冲（OCR 后端与裁切都吃这个）。
    ///
    /// 只在这里换一次通道：`image` 的 `RgbaImage` 按名字存的是红绿蓝，
    /// 而光栅是蓝绿红。
    pub fn to_rgba(&self) -> Option<image::RgbaImage> {
        let mut rgba = self.bgra.to_vec();
        if rgba.len() != self.width as usize * self.height as usize * 4 {
            return None;
        }
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        image::RgbaImage::from_raw(self.width, self.height, rgba)
    }
}

/// 裸 BGRA → GPUI 的 `RenderImage`。
///
/// `RenderImage` 存的字节布局就是 BGRA（`gpui-pre` 解 PNG 时把 RGBA 的 0/2 互换后才塞进去），
/// 所以这里不需要任何通道变换；`Frame` 只接受带类型的 `RgbaImage`，名字是 RGBA、
/// 实际内容按 BGRA 解释。尺寸与缓冲区长度不匹配时返回 `None`（当作未命中重渲）。
pub fn render_image_from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    let buffer = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(width, height, bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// 页面位图的最大渲染宽度。超过这个宽度没有显示收益，只吃内存。
const MAX_RENDER_WIDTH_PX: f32 = 2400.0;

/// 按页宽压渲染比例：显示比例仍是用户选的 zoom，位图可以更小。
pub fn render_scale_for(page_width_pt: f32, display_scale: f32) -> f32 {
    let cap = MAX_RENDER_WIDTH_PX / page_width_pt.max(1.0);
    cap.clamp(1.0, display_scale.max(1.0))
}

/// `PKOS_FRAME_TRACE=1` 时每页打一行：这页是渲的还是读缓存、渲染花了多久。
///
/// 冷页的代价全在「渲染完 → 可上屏」之间，PNG 编解码已经不在那条路上，
/// 所以人工核对要看的是这一行而不是帧耗时。
fn page_trace_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PKOS_FRAME_TRACE").is_some())
}

fn trace_page(index: u32, render_ms: f32, cached: bool) {
    if !page_trace_enabled() {
        return;
    }
    eprintln!(
        "[page] index={index} render={render_ms:.1}ms cache={}",
        if cached { "hit" } else { "miss" }
    );
}

/// 一页的位图：磁盘缓存优先，未命中才渲染并落盘。返回 `(位图, 是否命中)`。
///
/// 命中与未命中走的是**同一条**构造路径（`render_image_from_bgra`），
/// 所以两条路上屏的位图形态完全一致——这正是不再存 PNG 的直接好处。
fn load_bitmap(
    doc: &ueberneon_pdf::PdfDocument,
    index: u32,
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
    render_scale: f32,
) -> Result<(Arc<RenderImage>, bool), String> {
    let page_no = index + 1;
    if let Some(image) = cached_bitmap(workspace_root, material_id, source, page_no, render_scale) {
        trace_page(index, 0.0, true);
        return Ok((image, true));
    }

    let started = std::time::Instant::now();
    let (width, height, bgra) = doc
        .render_page_bgra(index, render_scale)
        .map_err(|e| format!("渲染第 {page_no} 页失败: {e}"))?;
    let elapsed_ms = started.elapsed().as_secs_f32() * 1000.0;
    page_cache::save(
        workspace_root,
        material_id,
        source,
        page_no,
        render_scale,
        width,
        height,
        &bgra,
    );
    let image = render_image_from_bgra(width, height, bgra)
        .ok_or_else(|| format!("第 {page_no} 页的位图尺寸与像素数不匹配"))?;
    trace_page(index, elapsed_ms, false);
    Ok((image, false))
}

/// **只读磁盘**的位图：没缓存或缓存损坏就返回 `None`，绝不渲染。
fn cached_bitmap(
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
    page_no: u32,
    render_scale: f32,
) -> Option<Arc<RenderImage>> {
    let raster = page_cache::load(workspace_root, material_id, source, page_no, render_scale)?;
    render_image_from_bgra(raster.width, raster.height, raster.bgra)
}

/// 渲染一页（不走缓存）。测试与需要直接控制缩放时使用。
#[allow(dead_code)]
pub fn render_page(
    doc: &ueberneon_pdf::PdfDocument,
    index: u32,
    scale: f32,
) -> Result<RenderedPage, String> {
    let (width_pt, height_pt) = doc
        .page_size(index)
        .map_err(|e| format!("读取页面尺寸失败: {e}"))?;
    let render_scale = render_scale_for(width_pt, scale);
    let (width, height, bgra) = doc
        .render_page_bgra(index, render_scale)
        .map_err(|e| format!("渲染第 {} 页失败: {e}", index + 1))?;
    let image = render_image_from_bgra(width, height, bgra)
        .ok_or_else(|| format!("第 {} 页的位图尺寸与像素数不匹配", index + 1))?;
    let raw_chars = doc
        .page_text_chars(index)
        .map_err(|e| format!("读取文字层失败: {e}"))?;
    Ok(build_page(
        index, scale, width_pt, height_pt, image, raw_chars,
    ))
}

/// 只从磁盘缓存取一页：**不渲染**，没缓存就返回 `None`。
///
/// 阅读器要把「已经能看的页」和「还得先渲染的页」分开：前者立刻上屏，后者逐页补。
/// 拿这个函数做那个判定——不能拿 `load_page` 判，它命中不上都会渲染。
pub fn load_cached_page(
    doc: &ueberneon_pdf::PdfDocument,
    index: u32,
    display_scale: f32,
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
) -> Option<RenderedPage> {
    let (width_pt, height_pt) = doc.page_size(index).ok()?;
    let render_scale = render_scale_for(width_pt, display_scale);
    let page_no = index + 1;
    let image = cached_bitmap(workspace_root, material_id, source, page_no, render_scale)?;
    trace_page(index, 0.0, true);
    let chars = page_cache::load_chars(workspace_root, material_id, source, page_no)?;
    let raw_chars = chars.into_iter().map(|r| r.into_text_char()).collect();
    Some(build_page(
        index,
        display_scale,
        width_pt,
        height_pt,
        image,
        raw_chars,
    ))
}

/// 带磁盘缓存的页面加载。
///
/// 显示比例 `display_scale` 决定页面尺寸与字形坐标；位图按页宽自适应降采样。
/// 位图与文字层分别缓存，任一命中都会省掉对应的 PDFium 调用。
pub fn load_page(
    doc: &ueberneon_pdf::PdfDocument,
    index: u32,
    display_scale: f32,
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
) -> Result<(RenderedPage, bool), String> {
    let (width_pt, height_pt) = doc
        .page_size(index)
        .map_err(|e| format!("读取页面尺寸失败: {e}"))?;
    let render_scale = render_scale_for(width_pt, display_scale);

    let (image, bitmap_cached) = load_bitmap(
        doc,
        index,
        workspace_root,
        material_id,
        source,
        render_scale,
    )?;

    let (raw_chars, chars_cached) =
        load_chars_for(doc, index, workspace_root, material_id, source)?;

    Ok((
        build_page(index, display_scale, width_pt, height_pt, image, raw_chars),
        bitmap_cached && chars_cached,
    ))
}

/// 文字层：缓存优先，未命中就问 PDFium 并落盘。返回 `(字符, 是否命中)`。
fn load_chars_for(
    doc: &ueberneon_pdf::PdfDocument,
    index: u32,
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
) -> Result<(Vec<ueberneon_pdf::TextChar>, bool), String> {
    let page_no = index + 1;
    if let Some(records) = page_cache::load_chars(workspace_root, material_id, source, page_no) {
        return Ok((
            records.into_iter().map(|r| r.into_text_char()).collect(),
            true,
        ));
    }
    let chars = doc
        .page_text_chars(index)
        .map_err(|e| format!("读取文字层失败: {e}"))?;
    page_cache::save_chars(
        workspace_root,
        material_id,
        source,
        page_no,
        &chars
            .iter()
            .map(page_cache::CachedChar::from_text_char)
            .collect::<Vec<_>>(),
    );
    Ok((chars, false))
}

/// 两段式的低清档：`min(1.0, render_scale)`。
///
/// 返回 `None` 表示不值得分段——显示倍率本身不超过 1.0 时，低清与高清是同一档，
/// 多渲一次只是白花时间。
pub fn low_stage_scale(render_scale: f32) -> Option<f32> {
    (render_scale > 1.0 + 1e-3).then_some(1.0)
}

/// 冷页的两段式加载结果。
pub struct StagedPage {
    pub page: RenderedPage,
    /// 还欠一个高清档：有值就是它的渲染比例，停手后据此补渲。
    pub high_res_pending: Option<f32>,
}

/// 冷页优先：高清已在盘上就直接用，否则先上低清、把高清记成待办。
///
/// 两段式占的是**同一套缓存**：低清档也是一个正常档位（`s10`），第二次翻到
/// 同一页时它就是磁盘命中，不必再渲染一遍。
pub fn load_page_staged(
    doc: &ueberneon_pdf::PdfDocument,
    index: u32,
    display_scale: f32,
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
) -> Result<StagedPage, String> {
    let (width_pt, height_pt) = doc
        .page_size(index)
        .map_err(|e| format!("读取页面尺寸失败: {e}"))?;
    let render_scale = render_scale_for(width_pt, display_scale);
    let page_no = index + 1;

    // 高清已经渲过（例如预热过）：直接上高清，不存在第二段。
    if let Some(image) = cached_bitmap(workspace_root, material_id, source, page_no, render_scale) {
        trace_page(index, 0.0, true);
        let (raw_chars, _) = load_chars_for(doc, index, workspace_root, material_id, source)?;
        return Ok(StagedPage {
            page: build_page(index, display_scale, width_pt, height_pt, image, raw_chars),
            high_res_pending: None,
        });
    }

    let Some(low_scale) = low_stage_scale(render_scale) else {
        let (page, fully_cached) = load_page(
            doc,
            index,
            display_scale,
            workspace_root,
            material_id,
            source,
        )?;
        let _ = fully_cached;
        return Ok(StagedPage {
            page,
            high_res_pending: None,
        });
    };

    let (image, _) = load_bitmap(doc, index, workspace_root, material_id, source, low_scale)?;
    let (raw_chars, _) = load_chars_for(doc, index, workspace_root, material_id, source)?;
    Ok(StagedPage {
        page: build_page(index, display_scale, width_pt, height_pt, image, raw_chars),
        high_res_pending: Some(render_scale),
    })
}

/// 补渲高清档：只要位图，同一份磁盘缓存。
pub fn load_page_bitmap_at(
    doc: &ueberneon_pdf::PdfDocument,
    index: u32,
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
    render_scale: f32,
) -> Result<Arc<RenderImage>, String> {
    let (image, _) = load_bitmap(
        doc,
        index,
        workspace_root,
        material_id,
        source,
        render_scale,
    )?;
    Ok(image)
}

fn build_page(
    index: u32,
    display_scale: f32,
    width_pt: f32,
    height_pt: f32,
    image: Arc<RenderImage>,
    raw_chars: Vec<ueberneon_pdf::TextChar>,
) -> RenderedPage {
    // PDFium reports boxes in PDF space: points, origin bottom-left. Flip to
    // CSS space (pixels, origin top-left) once, here, so hit-testing and
    // painting share one coordinate system. Geometry follows the *display*
    // scale; only the bitmap is downsampled.
    let chars = raw_chars
        .into_iter()
        .filter(|c| !c.ch.is_control())
        .map(|c| CharBox {
            ch: c.ch,
            x: (c.left as f32) * display_scale,
            y: (height_pt - c.top as f32) * display_scale,
            w: ((c.right - c.left) as f32 * display_scale).max(1.0),
            h: ((c.top - c.bottom) as f32 * display_scale).max(1.0),
        })
        .collect::<Vec<_>>();
    let chars = in_reading_order(chars, width_pt * display_scale);

    RenderedPage {
        index,
        image,
        width: width_pt * display_scale,
        height: height_pt * display_scale,
        chars: Arc::new(chars),
        scale: display_scale,
    }
}

/// Detect vertical gutters between text columns.
///
/// Works on the glyph boxes rather than the bitmap: project every box onto the
/// x axis, then a gutter is a gap that is empty across most of the page height.
/// Returned ranges are candidate separators, widest first.
///
/// `min_gutter_ratio` is relative to page width (0.02 ≈ 2%).
pub fn detect_gutters(
    chars: &[CharBox],
    page_width: f32,
    min_gutter_ratio: f32,
) -> Vec<(f32, f32)> {
    if chars.len() < 4 || page_width <= 0.0 {
        return Vec::new();
    }
    // Occupied x intervals.
    let mut spans: Vec<(f32, f32)> = chars.iter().map(|c| (c.x, c.x + c.w)).collect();
    spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    // Merge overlapping spans; what remains between them are gaps.
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (lo, hi) in spans {
        match merged.last_mut() {
            Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
            _ => merged.push((lo, hi)),
        }
    }

    let min_gutter = page_width * min_gutter_ratio;
    let mut gutters = Vec::new();
    for pair in merged.windows(2) {
        let gap = pair[1].0 - pair[0].1;
        if gap >= min_gutter {
            gutters.push((pair[0].1, pair[1].0));
        }
    }
    gutters.sort_by(|a, b| {
        (b.1 - b.0)
            .partial_cmp(&(a.1 - a.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    gutters
}

/// Column index of a glyph, given the page's gutters.
fn column_of(chars_gutters: &[(f32, f32)], center_x: f32) -> usize {
    chars_gutters
        .iter()
        .filter(|(lo, hi)| center_x >= (*lo + *hi) / 2.0)
        .count()
}

/// Sort glyph boxes into reading order.
///
/// Two-column layouts break the naive PDF order (which often interleaves
/// columns line by line), so selection would produce nonsense. Sorting by
/// (column, line, x) fixes the text and, transitively, hit-testing and
/// highlighting.
///
/// Known limitation: a full-width heading is filed under column 0. It still
/// sorts before the body, which is what matters for reading.
pub fn in_reading_order(chars: Vec<CharBox>, page_width: f32) -> Vec<CharBox> {
    let gutters = detect_gutters(&chars, page_width, 0.02);
    let mut keyed: Vec<(usize, f32, f32, CharBox)> = chars
        .into_iter()
        .map(|c| {
            let column = column_of(&gutters, c.x + c.w / 2.0);
            (column, c.y, c.x, c)
        })
        .collect();
    // Sort by column, then roughly by line (y is stable enough within a line),
    // then left to right.
    keyed.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
    });
    keyed.into_iter().map(|(_, _, _, c)| c).collect()
}

/// Find the glyph under a page-local point.
///
/// Falls back to the nearest glyph on the closest line, then to the nearest
/// glyph overall — clicking slightly below the last line should still select
/// that line's end rather than nothing.
pub fn hit_test(chars: &[CharBox], x: f32, y: f32) -> Option<usize> {
    if chars.is_empty() {
        return None;
    }

    // Direct hit.
    for (i, c) in chars.iter().enumerate() {
        if x >= c.x && x <= c.x + c.w && y >= c.y && y <= c.y + c.h {
            return Some(i);
        }
    }

    // Same line (vertical overlap) → nearest horizontally.
    let same_line = chars.iter().enumerate().filter(|(_, c)| {
        let mid = c.y + c.h / 2.0;
        (mid - y).abs() <= c.h.max(12.0) * 0.75
    });
    let mut best: Option<(f32, usize)> = None;
    for (i, c) in same_line {
        let dx = if x < c.x {
            c.x - x
        } else if x > c.x + c.w {
            x - (c.x + c.w)
        } else {
            0.0
        };
        if best.map(|(d, _)| dx < d).unwrap_or(true) {
            best = Some((dx, i));
        }
    }
    if let Some((_, i)) = best {
        return Some(i);
    }

    // Nearest glyph overall.
    let mut best: Option<(f32, usize)> = None;
    for (i, c) in chars.iter().enumerate() {
        let cx = c.x + c.w / 2.0;
        let cy = c.y + c.h / 2.0;
        let d = ((cx - x).powi(2) + (cy - y).powi(2)).sqrt();
        if best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

/// Expand an index to the surrounding word (run of non-whitespace).
///
/// Character-level selection feels broken — dragging should not cut a word in
/// half. Word boundaries are whitespace runs, which is crude but stable for
/// both CJK (no spaces: whole run is one "word") and Latin.
pub fn snap_to_word(chars: &[CharBox], index: usize) -> usize {
    if chars.is_empty() {
        return 0;
    }
    let index = index.min(chars.len() - 1);
    if chars[index].ch.is_whitespace() {
        return index;
    }
    // Walk left while contiguous glyphs belong to the same run.
    let mut lo = index;
    while lo > 0 && !chars[lo - 1].ch.is_whitespace() {
        lo -= 1;
    }
    lo
}

/// Index just past the end of the word containing `index`.
pub fn snap_to_word_end(chars: &[CharBox], index: usize) -> usize {
    if chars.is_empty() {
        return 0;
    }
    let index = index.min(chars.len() - 1);
    if chars[index].ch.is_whitespace() {
        return index + 1;
    }
    let mut hi = index + 1;
    while hi < chars.len() && !chars[hi].ch.is_whitespace() {
        hi += 1;
    }
    hi
}

/// Extract the selected text.
///
/// Lines are reconstructed heuristically: a large vertical jump within a page
/// inserts a newline (PDF text often has no newline glyphs). Pages are joined
/// with a newline so a cross-page selection reads as continuous prose.
pub fn selected_text(selection: &Selection, pages: &[RenderedPage]) -> String {
    if selection.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for page in pages {
        if page.index < selection.start.page || page.index > selection.end.page {
            continue;
        }
        let chars = page.chars.as_slice();
        if chars.is_empty() {
            continue;
        }
        let lo = if page.index == selection.start.page {
            selection.start.ch.min(chars.len() - 1)
        } else {
            0
        };
        let hi = if page.index == selection.end.page {
            selection.end.ch.min(chars.len())
        } else {
            chars.len()
        };
        if lo >= hi {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        let mut prev_y: Option<f32> = None;
        let mut prev_right: Option<f32> = None;
        for c in &chars[lo..hi] {
            if let Some(y) = prev_y {
                if (c.y - y).abs() > c.h.max(8.0) * 0.6 {
                    out.push('\n');
                } else if let Some(right) = prev_right {
                    // Insert a space where the PDF has a visual gap but no space glyph.
                    if c.x - right > c.h.max(8.0) * 0.6 && !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
            }
            out.push(c.ch);
            prev_y = Some(c.y);
            prev_right = Some(c.x + c.w);
        }
    }
    out.trim().to_string()
}

/// Bounding box of the selection on one page, in page-local pixels.
pub fn selection_bounds(
    page: &RenderedPage,
    selection: &Selection,
) -> Option<(f32, f32, f32, f32)> {
    let rects = selection_rects(page, selection);
    let first = rects.first()?;
    let mut x0 = first.0;
    let mut y0 = first.1;
    let mut x1 = first.0 + first.2;
    let mut y1 = first.1 + first.3;
    for (x, y, w, h) in rects {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x + w);
        y1 = y1.max(y + h);
    }
    Some((x0, y0, x1 - x0, y1 - y0))
}

/// Does this selection look like a formula rather than prose?
///
/// A cheap heuristic on purpose: running OCR on every selection would be slow
/// and often pointless, so the button is only offered where it is likely to
/// help. Users can still ask the Agent about prose.
pub fn looks_like_formula(text: &str) -> bool {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.is_empty() || chars.len() > 400 {
        return false;
    }
    let math = chars
        .iter()
        .filter(|c| {
            matches!(
                c,
                '=' | '∑'
                    | '∏'
                    | '∫'
                    | '√'
                    | '±'
                    | '≤'
                    | '≥'
                    | '≠'
                    | '≈'
                    | '∞'
                    | '∂'
                    | '∇'
                    | '∈'
                    | '∉'
                    | '⊂'
                    | '⊆'
                    | '→'
                    | '⇒'
                    | '⇔'
                    | 'α'
                    | 'β'
                    | 'γ'
                    | 'δ'
                    | 'ε'
                    | 'θ'
                    | 'λ'
                    | 'μ'
                    | 'π'
                    | 'σ'
                    | 'φ'
                    | 'ψ'
                    | 'ω'
                    | 'Δ'
                    | 'Σ'
                    | 'Ω'
                    | '^'
                    | '_'
                    | '×'
                    | '·'
            )
        })
        .count();
    let has_digit = chars.iter().any(|c| c.is_ascii_digit());
    // Some maths signal, and not predominantly CJK prose.
    let cjk = chars
        .iter()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(*c))
        .count();
    let signal = math + usize::from(has_digit);
    signal * 100 / chars.len().max(1) >= 8 && cjk * 2 < chars.len()
}

/// Crop the selection out of the page bitmap.
///
/// 选区是**显示坐标**（`page.width`/`page.height`），位图不一定同尺寸：宽页会被
/// `MAX_RENDER_WIDTH_PX` 降采样，两段式在冷页的头 200ms 用低清档。所以换算除数
/// 必须取「光栅宽 / 显示宽」，不能假设两者相等——否则裁出来的是别处的字。
pub fn crop_selection_png(
    page: &RenderedPage,
    selection: &Selection,
    padding: f32,
) -> Option<(Vec<u8>, u32, u32)> {
    let (x, y, w, h) = selection_bounds(page, selection)?;
    let image = page.raster().to_rgba()?;
    let (img_w, img_h) = image.dimensions();
    if page.width <= 0.0 || page.height <= 0.0 {
        return None;
    }
    let kx = img_w as f32 / page.width;
    let ky = img_h as f32 / page.height;

    let x0 = ((x - padding).max(0.0) * kx) as u32;
    let y0 = ((y - padding).max(0.0) * ky) as u32;
    let x1 = (((x + w + padding).min(page.width)) * kx) as u32;
    let y1 = (((y + h + padding).min(page.height)) * ky) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    let cropped = image::imageops::crop_imm(&image, x0, y0, x1 - x0, y1 - y0).to_image();
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(cropped)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .ok()?;
    Some((out, x1 - x0, y1 - y0))
}

/// Selection rectangles for one page: one rect per line, merged.
///
/// Painting one quad per glyph would be thousands of quads; merging by line is
/// both cheaper and visually correct (a selection is a band, not a text
/// highlighter per letter).
pub fn selection_rects(page: &RenderedPage, selection: &Selection) -> Vec<(f32, f32, f32, f32)> {
    if page.index < selection.start.page || page.index > selection.end.page {
        return Vec::new();
    }
    let chars = page.chars.as_slice();
    if chars.is_empty() {
        return Vec::new();
    }
    let lo = if page.index == selection.start.page {
        selection.start.ch.min(chars.len() - 1)
    } else {
        0
    };
    let hi = if page.index == selection.end.page {
        selection.end.ch.min(chars.len())
    } else {
        chars.len()
    };

    let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut current: Option<(f32, f32, f32, f32)> = None;
    for c in &chars[lo..hi] {
        if c.ch.is_whitespace() && c.w < 1.5 {
            continue;
        }
        current = match current {
            Some((x, y, w, h)) => {
                // Same line: extend; new line: flush.
                if (c.y - y).abs() <= h.max(8.0) * 0.6 {
                    let right = (x + w).max(c.x + c.w);
                    Some((x.min(c.x), y.min(c.y), right - x.min(c.x), h.max(c.h)))
                } else {
                    rects.push((x, y, w, h));
                    Some((c.x, c.y, c.w, c.h))
                }
            }
            None => Some((c.x, c.y, c.w, c.h)),
        };
    }
    if let Some(rect) = current {
        rects.push(rect);
    }
    rects
}

#[cfg(test)]
mod tests {
    /// 不需要像素的调用（命中缓存、失败路径）用这个。
    const EMPTY_RASTER: super::Raster<'static> = super::Raster {
        width: 0,
        height: 0,
        bgra: &[],
    };

    use super::*;

    /// 宿主 provider 这条胶水是唯一还没被测试覆盖的部分：渲染、缓存、坐标换算。
    /// 模型未安装时跳过（沿用 `page_ocr_smoke` 的规矩）。
    #[test]
    fn reader_provider_turns_a_scanned_page_into_page_text() {
        if ueberneon_page_ocr::backend_arc().is_err() {
            eprintln!("跳过：未安装页面 OCR 模型");
            return;
        }
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/sample-scanned.pdf");
        let doc = ueberneon_pdf::open(&fixture).expect("open scanned fixture");
        let (w_pt, h_pt) = doc.page_size(0).expect("page size");
        let dir = std::env::temp_dir().join(format!(
            "pkos-ocr-provider-{}",
            ueberneon_storage::Store::next_id("t")
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let provider = ReaderOcrProvider;
        let text = ueberneon_material::OcrPageProvider::ocr_page(
            &provider,
            &ueberneon_material::PageTextRequest {
                material_id: "mat-provider",
                workspace_root: dir.to_str().unwrap(),
                source_path: &fixture,
                page_index: 0,
                page_w_pt: w_pt,
                page_h_pt: h_pt,
                doc: &doc,
            },
        )
        .expect("扫描页应产出 PageText");

        assert_eq!(text.source, ueberneon_material::PageTextSource::Ocr);
        assert!(text.text.contains("Hello"), "OCR 文本: {:?}", text.text);
        // 字符级几何不在这里：它是渲染侧的派生数据，见 `cached_ocr_geometry_*`。
        assert!(!text.lines.is_empty(), "行几何应一并产出");
        assert!(
            ueberneon_material::matching_lines(&text.lines, "Hello").len() > 0,
            "行几何要能被引用链路定位"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 回归：扫描页被回填之后，字符盒必须仍然存在。
    ///
    /// 修复前它走 `page_text`——页块一旦有内容就走文字层分支、返回空 chars，
    /// 字符盒永久丢失。现在字符盒只从页面缓存取，命中即得，不需要模型。
    #[test]
    fn cached_ocr_geometry_comes_back_without_a_model() {
        let dir = std::env::temp_dir().join(format!(
            "pkos-ocr-cache-{}",
            ueberneon_storage::Store::next_id("t")
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap().to_string();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/sample-scanned.pdf");

        let chars = vec![
            ueberneon_page_ocr::NormalizedChar {
                ch: 'A',
                x: 0.10,
                y: 0.20,
                w: 0.05,
                h: 0.03,
            },
            ueberneon_page_ocr::NormalizedChar {
                ch: 'B',
                x: 0.15,
                y: 0.20,
                w: 0.07,
                h: 0.03,
            },
        ];
        let lines = vec![ueberneon_page_ocr::OcrLineBox {
            text: "AB".into(),
            x0: 60.0,
            y0: 160.0,
            x1: 300.0,
            y1: 200.0,
        }];
        // 页码 3 用 1-based 传给缓存。
        page_cache::save_ocr_page(&root, "mat-cache", &source, 3, &chars, &lines);

        let hit = ocr_page(&root, "mat-cache", &source, 3, EMPTY_RASTER, 612.0, 792.0)
            .expect("缓存命中应返回字符几何（不需要模型）");
        assert_eq!(hit.chars, chars, "字符几何必须与缓存一致");
        assert_eq!(hit.lines, lines, "行几何也要一并返回");

        // 渲染侧落点：同一份缓存必须变成可用的像素框。
        let boxes = ocr_page_chars(
            &root,
            "mat-cache",
            &source,
            3,
            EMPTY_RASTER,
            612.0,
            792.0,
            612.0,
            792.0,
        );
        assert_eq!(boxes.len(), "AB".chars().count(), "字符数必须与文本一致");
        assert!(
            (boxes[0].x - 0.10 * 612.0).abs() < 1e-3,
            "坐标要按显示宽度缩放"
        );

        // 没有缓存的页：返回空（不 panic、不静默编造）。
        assert!(ocr_page(&root, "mat-cache", &source, 4, EMPTY_RASTER, 612.0, 792.0).is_none());
        assert!(
            ocr_page_chars(
                &root,
                "mat-cache",
                &source,
                4,
                EMPTY_RASTER,
                612.0,
                792.0,
                612.0,
                792.0
            )
            .is_empty()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 回填进数据库的行几何必须能被 `matching_lines` 定位到。
    #[test]
    fn ocr_line_boxes_become_citable_line_boxes() {
        let boxes = line_boxes_from_ocr(&[ueberneon_page_ocr::OcrLineBox {
            text: "Hello OCR".into(),
            x0: 40.0,
            y0: 300.0,
            x1: 360.0,
            y1: 336.0,
        }]);
        assert_eq!(boxes.len(), 1);
        assert_eq!(boxes[0].text, "Hello OCR");
        assert!((boxes[0].rect.x - 40.0).abs() < 1e-6);
        assert!((boxes[0].rect.width - 320.0).abs() < 1e-6);
        assert!((boxes[0].rect.height - 36.0).abs() < 1e-6);
        assert_eq!(
            ueberneon_material::matching_lines(&boxes, "hello"),
            vec![0],
            "引用/高亮链路要能定位到这一行"
        );
    }

    fn ch(text: &str, x: f32, y: f32, w: f32, h: f32) -> CharBox {
        CharBox {
            ch: text.chars().next().unwrap(),
            x,
            y,
            w,
            h,
        }
    }

    /// Three lines: "abc" / "def" / "ghi".
    fn grid() -> Vec<CharBox> {
        let mut out = Vec::new();
        for (row, text) in ["abc", "def", "ghi"].iter().enumerate() {
            for (col, c) in text.chars().enumerate() {
                out.push(ch(
                    &c.to_string(),
                    col as f32 * 10.0,
                    row as f32 * 20.0,
                    8.0,
                    12.0,
                ));
            }
        }
        out
    }

    #[test]
    fn hit_test_finds_the_glyph_under_the_pointer() {
        let chars = grid();
        assert_eq!(hit_test(&chars, 1.0, 1.0), Some(0)); // 'a'
        assert_eq!(hit_test(&chars, 11.0, 1.0), Some(1)); // 'b'
        assert_eq!(hit_test(&chars, 1.0, 21.0), Some(3)); // 'd'
    }

    #[test]
    fn hit_test_snaps_to_the_nearest_line_then_glyph() {
        let chars = grid();
        // Far right of line 2 → end of that line, not the next line.
        assert_eq!(hit_test(&chars, 500.0, 21.0), Some(5));
        // Below the last line → last line.
        assert_eq!(hit_test(&chars, 0.0, 40.0), Some(6));
        // Empty page → nothing.
        assert_eq!(hit_test(&[], 5.0, 5.0), None);
    }

    #[test]
    fn word_snapping_expands_to_whitespace_boundaries() {
        let mut chars = Vec::new();
        for (i, c) in "hello world".chars().enumerate() {
            chars.push(ch(&c.to_string(), i as f32 * 10.0, 0.0, 8.0, 12.0));
        }
        assert_eq!(snap_to_word(&chars, 2), 0, "middle of hello → start");
        assert_eq!(
            snap_to_word_end(&chars, 2),
            5,
            "middle of hello → after hello"
        );
        assert_eq!(
            snap_to_word(&chars, 8),
            6,
            "middle of world → start of world"
        );
        assert_eq!(snap_to_word(&chars, 5), 5, "space stays put");
    }

    fn page(index: u32, chars: Vec<CharBox>) -> RenderedPage {
        RenderedPage {
            index,
            image: render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
            scale: 1.0,
            width: 100.0,
            height: 200.0,
            chars: Arc::new(chars),
        }
    }

    #[test]
    fn selection_order_is_direction_agnostic() {
        let a = Pos { page: 0, ch: 2 };
        let b = Pos { page: 1, ch: 5 };
        assert_eq!(Selection::new(a, b).start, a);
        assert_eq!(Selection::new(b, a).start, a, "backwards drag normalised");
        assert_eq!(Selection::new(b, a).end, b);
    }

    #[test]
    fn text_within_one_page_reconstructs_lines() {
        let pages = vec![page(0, grid())];
        let sel = Selection {
            start: Pos { page: 0, ch: 0 },
            end: Pos { page: 0, ch: 9 },
        };
        assert_eq!(selected_text(&sel, &pages), "abc\ndef\nghi");
    }

    /// The whole point of this module: a drag from page 1 into page 2 yields one
    /// continuous selection.
    #[test]
    fn text_spans_pages_in_reading_order() {
        let pages = vec![page(0, grid()), page(1, grid())];
        let sel = Selection::new(
            Pos { page: 0, ch: 6 }, // 'g'
            Pos { page: 1, ch: 3 }, // 'd' on page 2
        );
        let text = selected_text(&sel, &pages);
        // end.ch is exclusive, so page 2 contributes chars 0..3 = "abc".
        assert!(text.starts_with("ghi"), "page 1 tail: {text:?}");
        assert!(text.ends_with("abc"), "page 2 head: {text:?}");
        assert_eq!(text, "ghi\nabc");
    }

    #[test]
    fn empty_selection_has_no_text_or_rects() {
        let pages = vec![page(0, grid())];
        let sel = Selection {
            start: Pos { page: 0, ch: 4 },
            end: Pos { page: 0, ch: 4 },
        };
        assert!(sel.is_empty());
        assert_eq!(selected_text(&sel, &pages), "");
        assert!(selection_rects(&pages[0], &sel).is_empty());
    }

    #[test]
    fn rects_merge_per_line() {
        let pages = [page(0, grid())];
        let sel = Selection {
            start: Pos { page: 0, ch: 0 },
            end: Pos { page: 0, ch: 9 },
        };
        let rects = selection_rects(&pages[0], &sel);
        assert_eq!(rects.len(), 3, "one band per line, got {rects:?}");
        // First band covers "abc" (x 0..28).
        assert!(rects[0].0 <= 0.01);
        assert!((rects[0].2 - 28.0).abs() < 0.01, "width: {}", rects[0].2);
    }

    #[test]
    fn rects_only_cover_the_selected_part() {
        let pages = [page(0, grid())];
        let sel = Selection {
            start: Pos { page: 0, ch: 1 },
            end: Pos { page: 0, ch: 2 },
        };
        let rects = selection_rects(&pages[0], &sel);
        assert_eq!(rects.len(), 1);
        assert!((rects[0].0 - 10.0).abs() < 0.01, "starts at 'b'");
    }

    const SAMPLE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/sample-cjk.pdf"
    );

    /// The reader must actually rasterise and extract glyphs from a real PDF —
    /// without glyph boxes there is nothing to select.
    #[test]
    fn renders_real_pdf_page_with_selectable_glyphs() {
        let doc = ueberneon_pdf::open(std::path::Path::new(SAMPLE)).expect("open fixture");
        let page = render_page(&doc, 0, 1.5).expect("render");

        assert!(page.width > 100.0, "unexpected width {}", page.width);
        assert!(page.height > 100.0, "unexpected height {}", page.height);
        assert!(
            !page.chars.is_empty(),
            "a text-layer PDF must expose glyph boxes for selection"
        );
        // Boxes sit inside the page, in top-left origin coordinates.
        for c in page.chars.iter().take(50) {
            assert!(c.x >= -2.0 && c.y >= -2.0, "glyph outside page: {c:?}");
            assert!(
                c.x <= page.width + 2.0 && c.y <= page.height + 2.0,
                "glyph outside page: {c:?}"
            );
        }
    }

    #[test]
    fn out_of_range_page_is_an_error_not_a_panic() {
        let doc = ueberneon_pdf::open(std::path::Path::new(SAMPLE)).expect("open fixture");
        assert!(render_page(&doc, 9999, 1.0).is_err());
    }

    /// Selecting on a real page must produce non-empty text.
    #[test]
    fn selecting_real_page_yields_text() {
        let doc = ueberneon_pdf::open(std::path::Path::new(SAMPLE)).expect("open fixture");
        let page = render_page(&doc, 0, 1.5).expect("render");
        let last = page.chars.len() - 1;
        let sel = Selection {
            start: Pos { page: 0, ch: 0 },
            end: Pos { page: 0, ch: last },
        };
        let text = selected_text(&sel, std::slice::from_ref(&page));
        assert!(!text.trim().is_empty(), "selection produced no text");
        assert!(!selection_rects(&page, &sel).is_empty());
    }

    #[test]
    fn rects_are_clipped_to_their_own_page() {
        let pages = [page(0, grid()), page(1, grid())];
        let sel = Selection::new(Pos { page: 0, ch: 0 }, Pos { page: 1, ch: 3 });
        assert!(!selection_rects(&pages[0], &sel).is_empty());
        assert!(!selection_rects(&pages[1], &sel).is_empty());
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;
    use std::sync::Arc;

    fn glyph(text: &str, x: f32, y: f32, w: f32) -> CharBox {
        CharBox {
            ch: text.chars().next().unwrap(),
            x,
            y,
            w,
            h: 12.0,
        }
    }

    /// Build a 2-column page: left column x 40..240, right column 300..500.
    fn two_columns() -> Vec<CharBox> {
        let mut out = Vec::new();
        for row in 0..3 {
            let y = 100.0 + row as f32 * 20.0;
            for (i, c) in "LEFT".chars().enumerate() {
                out.push(glyph(&c.to_string(), 40.0 + i as f32 * 10.0, y, 8.0));
            }
            for (i, c) in "RGHT".chars().enumerate() {
                out.push(glyph(&c.to_string(), 300.0 + i as f32 * 10.0, y, 8.0));
            }
        }
        out
    }

    #[test]
    fn detects_the_gutter_between_columns() {
        let chars = two_columns();
        let gutters = detect_gutters(&chars, 560.0, 0.02);
        assert_eq!(gutters.len(), 1, "one gutter expected, got {gutters:?}");
        let (lo, hi) = gutters[0];
        assert!(
            lo >= 75.0 && hi <= 305.0,
            "gutter between columns: {lo}..{hi}"
        );
    }

    #[test]
    fn single_column_has_no_gutter() {
        let chars: Vec<CharBox> = (0..20)
            .map(|i| glyph("字", 40.0 + i as f32 * 9.0, 100.0, 8.0))
            .collect();
        assert!(detect_gutters(&chars, 560.0, 0.02).is_empty());
    }

    /// The core fix: without reordering, a column-major drag selects
    /// interleaved letters from both columns.
    #[test]
    fn reading_order_puts_column_one_before_column_two() {
        // Interleave the input the way PDFium often does: L1 R1 L2 R2 …
        let mut interleaved = Vec::new();
        let rows = 3;
        for row in 0..rows {
            let y = 100.0 + row as f32 * 20.0;
            for (i, c) in "LEFT".chars().enumerate() {
                interleaved.push(glyph(&c.to_string(), 40.0 + i as f32 * 10.0, y, 8.0));
            }
            for (i, c) in "RGHT".chars().enumerate() {
                interleaved.push(glyph(&c.to_string(), 300.0 + i as f32 * 10.0, y, 8.0));
            }
        }
        let ordered = in_reading_order(interleaved, 560.0);
        let text: String = ordered.iter().map(|c| c.ch).collect();
        assert_eq!(
            text, "LEFTLEFTLEFTRGHTRGHTRGHT",
            "all of column 1 must come before column 2"
        );
    }

    #[test]
    fn reading_order_keeps_single_column_layout() {
        let mut chars = Vec::new();
        for (i, c) in "abc".chars().enumerate() {
            chars.push(glyph(&c.to_string(), 40.0 + i as f32 * 10.0, 100.0, 8.0));
        }
        for (i, c) in "def".chars().enumerate() {
            chars.push(glyph(&c.to_string(), 40.0 + i as f32 * 10.0, 120.0, 8.0));
        }
        let text: String = in_reading_order(chars, 560.0)
            .iter()
            .map(|c| c.ch)
            .collect();
        assert_eq!(text, "abcdef");
    }

    /// Selecting a vertical span inside one column must not pick up the other.
    #[test]
    fn selection_inside_a_column_ignores_the_neighbour() {
        let ordered = in_reading_order(two_columns(), 560.0);
        let page = RenderedPage {
            index: 0,
            image: render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
            scale: 1.0,
            width: 560.0,
            height: 700.0,
            chars: Arc::new(ordered),
        };
        // First column is chars 0..12, so select exactly it.
        let sel = Selection {
            start: Pos { page: 0, ch: 0 },
            end: Pos { page: 0, ch: 12 },
        };
        let text = selected_text(&sel, std::slice::from_ref(&page));
        assert_eq!(text, "LEFT\nLEFT\nLEFT");
        assert!(
            !text.contains('R'),
            "must not bleed into column 2: {text:?}"
        );
    }
}

/// 页面位图的磁盘缓存。
///
/// 参考旧 Dioxus 阅读器：缓存按「材料 + 页码 + 缩放」分文件，源文件大小或
/// mtime 变化时整份作废；写入走临时文件 + rename；超过上限按最久未使用清理。
/// 缓存只存 PNG，文字层每次从 PDFium 重新取（便宜，且随版本更新不会错位）。
pub mod page_cache {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::UNIX_EPOCH;

    use serde::{Deserialize, Serialize};

    /// 每份材料保留的页面数。800 页的书也不会把磁盘吃满。
    const MAX_PAGES: usize = 120;

    static CACHE_LOCK: Mutex<()> = Mutex::new(());

    #[derive(Serialize, Deserialize, PartialEq, Eq)]
    struct SourceStamp {
        size: u64,
        mtime_ms: u64,
    }

    /// 文字层的可序列化形态。缓存的是 PDF 点坐标，与缩放无关。
    #[derive(Serialize, Deserialize, Clone)]
    pub struct CachedChar {
        pub ch: char,
        pub left: f64,
        pub bottom: f64,
        pub right: f64,
        pub top: f64,
        pub font_size: f64,
    }

    impl CachedChar {
        pub fn from_text_char(c: &ueberneon_pdf::TextChar) -> Self {
            Self {
                ch: c.ch,
                left: c.left,
                bottom: c.bottom,
                right: c.right,
                top: c.top,
                font_size: c.font_size,
            }
        }

        pub fn into_text_char(self) -> ueberneon_pdf::TextChar {
            ueberneon_pdf::TextChar {
                ch: self.ch,
                left: self.left,
                bottom: self.bottom,
                right: self.right,
                top: self.top,
                font_size: self.font_size,
            }
        }
    }

    fn safe_id(id: &str) -> String {
        id.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }

    fn cache_dir(workspace_root: &str, material_id: &str) -> PathBuf {
        Path::new(workspace_root)
            .join(".app")
            .join("page-cache")
            .join(safe_id(material_id))
    }

    fn stamp(path: &Path) -> Option<SourceStamp> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime_ms = meta
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis() as u64;
        Some(SourceStamp {
            size: meta.len(),
            mtime_ms,
        })
    }

    /// 确保缓存目录与当前源文件一致；不一致就清空重建。
    /// 上一轮校验通过的指模：同一个 (dir, 指模) 不必再读一遍 `source.json`。
    ///
    /// 每次取页要调 `prepare` 三次（位图、字符盒、页面尺寸），一页就是三次
    /// 「锁 + stat + 读小文件」。指模一致就只剩 stat。
    static PREPARED: Mutex<Option<(PathBuf, SourceStamp)>> = Mutex::new(None);

    fn prepare(workspace_root: &str, material_id: &str, source: &Path) -> Option<PathBuf> {
        let stamp = stamp(source)?;
        let _guard = CACHE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir = cache_dir(workspace_root, material_id);
        {
            let memo = PREPARED.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((known_dir, known_stamp)) = memo.as_ref()
                && *known_dir == dir
                && *known_stamp == stamp
            {
                // 目录可能被人手删了：一次幂等的 create_dir_all 比「信备忘录」便宜得多。
                let _ = std::fs::create_dir_all(&dir);
                return Some(dir);
            }
        }
        let manifest_path = dir.join("source.json");
        let valid = std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<SourceStamp>(&raw).ok())
            .is_some_and(|old| old == stamp);
        if !valid {
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::create_dir_all(&dir);
            let tmp = dir.join("source.json.tmp");
            if std::fs::write(&tmp, serde_json::to_string(&stamp).ok()?).is_ok() {
                let _ = std::fs::rename(&tmp, &manifest_path);
            }
        }
        *PREPARED.lock().unwrap_or_else(|p| p.into_inner()) = Some((dir.clone(), stamp));
        Some(dir)
    }

    fn file_name(page: u32, scale: f32) -> String {
        let tenths = (scale * 10.0).round().max(1.0) as u32;
        format!("p{page:04}@s{}.bgra", tenths)
    }

    /// `.bgra` 文件头：`PKBG` + 版本 + 3 字节保留 + 宽 + 高（皆小端 `u32`）。
    ///
    /// 没有魔数的话，一个被截断/半写的文件会被当成像素直接塞给 GPUI，
    /// 画出来是彩色乱码而不是「未命中重渲」。有魔数 + 长度校验，坏文件就当没有。
    const RASTER_MAGIC: [u8; 4] = *b"PKBG";
    const RASTER_VERSION: u8 = 1;
    /// 4 字节魔数 + 1 字节版本 + 3 字节保留 + 4 字节宽 + 4 字节高。
    const RASTER_HEADER_LEN: usize = 16;

    /// 一页的裸像素（BGRA）。缓存里的单位就是「像素」，不是「压缩图」。
    pub struct CachedRaster {
        pub width: u32,
        pub height: u32,
        pub bgra: Vec<u8>,
    }

    fn chars_file_name(page: u32) -> String {
        format!("p{page:04}.chars.json")
    }

    /// 全书的页面尺寸（点）。连续滚动需要它来排布未加载页的占位高度。
    pub fn load_metrics(
        workspace_root: &str,
        material_id: &str,
        source: &Path,
    ) -> Option<Vec<(f32, f32)>> {
        let dir = prepare(workspace_root, material_id, source)?;
        let raw = std::fs::read_to_string(dir.join("pages.json")).ok()?;
        serde_json::from_str(&raw).ok()
    }

    pub fn save_metrics(
        workspace_root: &str,
        material_id: &str,
        source: &Path,
        metrics: &[(f32, f32)],
    ) {
        let Some(dir) = prepare(workspace_root, material_id, source) else {
            return;
        };
        let tmp = dir.join(format!("pages.json.tmp-{}", std::process::id()));
        if let Ok(body) = serde_json::to_string(metrics) {
            if std::fs::write(&tmp, body).is_ok() {
                let _ = std::fs::rename(&tmp, dir.join("pages.json"));
            }
        }
    }

    #[cfg(test)]
    fn metrics_roundtrip_for_test(
        root: &str,
        id: &str,
        src: &Path,
        metrics: &[(f32, f32)],
    ) -> Option<Vec<(f32, f32)>> {
        save_metrics(root, id, src, metrics);
        load_metrics(root, id, src)
    }

    pub fn load_chars(
        workspace_root: &str,
        material_id: &str,
        source: &Path,
        page: u32,
    ) -> Option<Vec<CachedChar>> {
        let dir = prepare(workspace_root, material_id, source)?;
        let raw = std::fs::read_to_string(dir.join(chars_file_name(page))).ok()?;
        serde_json::from_str(&raw).ok()
    }

    fn ocr_file_name(page: u32) -> String {
        format!("p{page:04}.ocr.json")
    }

    /// 一页 OCR 的落盘内容。
    ///
    /// `version` 是字符框/行几何的布局版本。算法升级后版本号加一，旧文件按
    /// 未命中处理（下次打开该页自动重跑），不会继续复用旧的均分框。旧文件
    /// 本身不删除，回退版本时还能读回来（解析失败也只是重新 OCR）。
    #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct OcrPage {
        pub version: u32,
        pub chars: Vec<ueberneon_page_ocr::NormalizedChar>,
        #[serde(default)]
        pub lines: Vec<ueberneon_page_ocr::OcrLineBox>,
    }

    pub fn load_ocr_page(
        workspace_root: &str,
        material_id: &str,
        source: &Path,
        page: u32,
    ) -> Option<OcrPage> {
        let dir = prepare(workspace_root, material_id, source)?;
        let raw = std::fs::read_to_string(dir.join(ocr_file_name(page))).ok()?;
        // 旧格式是裸数组，没有 version 字段；解析成 OcrPage 会失败 → 未命中。
        let parsed: OcrPage = serde_json::from_str(&raw).ok()?;
        (parsed.version == ueberneon_page_ocr::CHAR_LAYOUT_VERSION).then_some(parsed)
    }

    pub fn save_ocr_page(
        workspace_root: &str,
        material_id: &str,
        source: &Path,
        page: u32,
        chars: &[ueberneon_page_ocr::NormalizedChar],
        lines: &[ueberneon_page_ocr::OcrLineBox],
    ) {
        let Some(dir) = prepare(workspace_root, material_id, source) else {
            return;
        };
        let path = dir.join(ocr_file_name(page));
        let tmp = dir.join(format!(
            "{}.tmp-{}",
            ocr_file_name(page),
            std::process::id()
        ));
        let payload = OcrPage {
            version: ueberneon_page_ocr::CHAR_LAYOUT_VERSION,
            chars: chars.to_vec(),
            lines: lines.to_vec(),
        };
        if let Ok(body) = serde_json::to_string(&payload) {
            if std::fs::write(&tmp, body).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    fn cover_file_name() -> &'static str {
        "cover.png"
    }

    /// 封面：材料第 1 页的缩略图。
    ///
    /// 它走同一个 `prepare()`，所以原件一变，封面和页面缓存一起作废——不会
    /// 出现"换了一版 PDF，库里还挂着旧封面"。
    pub fn load_cover(workspace_root: &str, material_id: &str, source: &Path) -> Option<Vec<u8>> {
        let dir = prepare(workspace_root, material_id, source)?;
        std::fs::read(dir.join(cover_file_name())).ok()
    }

    pub fn save_cover(workspace_root: &str, material_id: &str, source: &Path, png: &[u8]) {
        let Some(dir) = prepare(workspace_root, material_id, source) else {
            return;
        };
        let path = dir.join(cover_file_name());
        let tmp = dir.join(format!("{}.tmp-{}", cover_file_name(), std::process::id()));
        if std::fs::write(&tmp, png).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub fn save_chars(
        workspace_root: &str,
        material_id: &str,
        source: &Path,
        page: u32,
        chars: &[CachedChar],
    ) {
        let Some(dir) = prepare(workspace_root, material_id, source) else {
            return;
        };
        let path = dir.join(chars_file_name(page));
        let tmp = dir.join(format!(
            "{}.tmp-{}",
            chars_file_name(page),
            std::process::id()
        ));
        if let Ok(body) = serde_json::to_string(chars) {
            if std::fs::write(&tmp, body).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn load(
        workspace_root: &str,
        material_id: &str,
        source: &Path,
        page: u32,
        scale: f32,
    ) -> Option<CachedRaster> {
        let dir = prepare(workspace_root, material_id, source)?;
        let raw = std::fs::read(dir.join(file_name(page, scale))).ok()?;
        if raw.len() < RASTER_HEADER_LEN || raw[0..4] != RASTER_MAGIC || raw[4] != RASTER_VERSION {
            return None;
        }
        let width = u32::from_le_bytes(raw[8..12].try_into().ok()?);
        let height = u32::from_le_bytes(raw[12..16].try_into().ok()?);
        let pixels = raw.len().checked_sub(RASTER_HEADER_LEN)?;
        if pixels != width as usize * height as usize * 4 {
            return None;
        }
        Some(CachedRaster {
            width,
            height,
            bgra: raw[RASTER_HEADER_LEN..].to_vec(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save(
        workspace_root: &str,
        material_id: &str,
        source: &Path,
        page: u32,
        scale: f32,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) {
        let Some(dir) = prepare(workspace_root, material_id, source) else {
            return;
        };
        if bgra.len() != width as usize * height as usize * 4 {
            return;
        }
        let mut body = Vec::with_capacity(RASTER_HEADER_LEN + bgra.len());
        body.extend_from_slice(&RASTER_MAGIC);
        body.push(RASTER_VERSION);
        body.extend_from_slice(&[0, 0, 0]);
        body.extend_from_slice(&width.to_le_bytes());
        body.extend_from_slice(&height.to_le_bytes());
        body.extend_from_slice(bgra);

        let path = dir.join(file_name(page, scale));
        let tmp = dir.join(format!(
            "{}.tmp-{}",
            file_name(page, scale),
            std::process::id()
        ));
        if std::fs::write(&tmp, &body).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
        // 每存一页就扫一遍目录是白扫的：上限 120 页，溢出一次就该一次，
        // 每 32 次才检查一次（最多超 32 个文件）。
        static SAVES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let nth = SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if nth % 32 == 0 {
            prune(&dir);
        }
    }

    /// 超出上限时按修改时间删除最旧的页面，保留最近读过的。
    ///
    /// `.png` 与 `.bgra` 一并算：换格式后旧文件不再被认，但没人删就永远是死重。
    /// 上限按**文件数**算，所以两档（低清 + 高清）各自占名额。
    fn prune(dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut pages: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('p') && (name.ends_with(".png") || name.ends_with(".bgra")) {
                    let mtime = e.metadata().ok()?.modified().ok()?;
                    Some((mtime, e.path()))
                } else {
                    None
                }
            })
            .collect();
        if pages.len() <= MAX_PAGES {
            return;
        }
        pages.sort_by_key(|(mtime, _)| *mtime);
        let overflow = pages.len() - MAX_PAGES;
        for (_, path) in pages.into_iter().take(overflow) {
            let _ = std::fs::remove_file(path);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::prelude::v1::test;

        fn temp() -> (PathBuf, PathBuf) {
            let dir = std::env::temp_dir().join(format!(
                "pkos-pdf-cache-{}",
                ueberneon_storage::Store::next_id("t")
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let src = dir.join("source.pdf");
            std::fs::write(&src, b"version-one").unwrap();
            (dir, src)
        }

        fn bgra_pixels(width: u32, height: u32, seed: u8) -> Vec<u8> {
            (0..width as usize * height as usize * 4)
                .map(|i| (i as u8).wrapping_add(seed))
                .collect()
        }

        #[test]
        fn page_cache_roundtrips_bgra() {
            let (dir, src) = temp();
            let root = dir.to_str().unwrap();
            // 两个档位不能互相覆盖：低清与高清是两份文件。
            let low = bgra_pixels(3, 2, 1);
            let high = bgra_pixels(3, 2, 200);
            save(root, "mat-1", &src, 7, 1.0, 3, 2, &low);
            save(root, "mat-1", &src, 7, 1.5, 3, 2, &high);

            let hit_low = load(root, "mat-1", &src, 7, 1.0).expect("低清档命中");
            let hit_high = load(root, "mat-1", &src, 7, 1.5).expect("高清档命中");
            assert_eq!((hit_low.width, hit_low.height), (3, 2), "宽高要读得回来");
            assert_eq!(hit_low.bgra, low, "像素必须逐字节往返");
            assert_eq!(hit_high.bgra, high, "两档不能串味");

            // 没渲染过的页：未命中，不许编造。
            assert!(load(root, "mat-1", &src, 8, 1.0).is_none());

            // 指模（原件大小/mtime）一变，整份缓存作废。
            std::fs::write(&src, b"version-two-longer").unwrap();
            assert!(
                load(root, "mat-1", &src, 7, 1.0).is_none(),
                "换原件必须失效"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// 坏文件不能当像素读：长度不对、魔数不对都要按未命中处理，
        /// 否则截断的缓存会画成彩色乱码，而且**永远**不会自愈。
        #[test]
        fn page_cache_rejects_corrupt_rasters() {
            let (dir, src) = temp();
            let root = dir.to_str().unwrap();
            save(root, "mat-1", &src, 3, 1.0, 2, 2, &bgra_pixels(2, 2, 0));
            let dir_path = dir.join(".app").join("page-cache").join("mat-1");
            let file = dir_path.join("p0003@s10.bgra");
            let good = std::fs::read(&file).unwrap();
            assert!(load(root, "mat-1", &src, 3, 1.0).is_some());

            // 截断：少了像素
            std::fs::write(&file, &good[..good.len() - 4]).unwrap();
            assert!(
                load(root, "mat-1", &src, 3, 1.0).is_none(),
                "截断要判未命中"
            );

            // 魔数不对
            let mut bad_magic = good.clone();
            bad_magic[0] = b'X';
            std::fs::write(&file, &bad_magic).unwrap();
            assert!(
                load(root, "mat-1", &src, 3, 1.0).is_none(),
                "魔数错要判未命中"
            );

            // 宽高被改大：长度校验必须兜住
            let mut bad_dims = good.clone();
            bad_dims[8..12].copy_from_slice(&9u32.to_le_bytes());
            std::fs::write(&file, &bad_dims).unwrap();
            assert!(
                load(root, "mat-1", &src, 3, 1.0).is_none(),
                "尺寸对不上要判未命中"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn chars_roundtrip() {
            let (dir, src) = temp();
            let root = dir.to_str().unwrap();
            let chars = vec![CachedChar {
                ch: 'λ',
                left: 1.0,
                bottom: 2.0,
                right: 3.0,
                top: 4.0,
                font_size: 12.0,
            }];
            save_chars(root, "mat-1", &src, 9, &chars);
            let loaded = load_chars(root, "mat-1", &src, 9).unwrap();
            assert_eq!(loaded.len(), 1);
            let c = loaded.into_iter().next().unwrap().into_text_char();
            assert_eq!(c.ch, 'λ');
            assert_eq!(c.font_size, 12.0);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn ocr_cache_roundtrips_chars_and_lines() {
            let (dir, src) = temp();
            let root = dir.to_str().unwrap();
            let chars = vec![ueberneon_page_ocr::NormalizedChar {
                ch: '你',
                x: 0.1,
                y: 0.2,
                w: 0.05,
                h: 0.03,
            }];
            let lines = vec![ueberneon_page_ocr::OcrLineBox {
                text: "你好".into(),
                x0: 60.0,
                y0: 160.0,
                x1: 300.0,
                y1: 200.0,
            }];
            save_ocr_page(root, "mat-1", &src, 3, &chars, &lines);
            let page = load_ocr_page(root, "mat-1", &src, 3).expect("命中缓存");
            assert_eq!(page.version, ueberneon_page_ocr::CHAR_LAYOUT_VERSION);
            assert_eq!(page.chars, chars);
            assert_eq!(page.lines, lines);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// 旧缓存是裸数组（没有 version）。算法换了就必须重跑，否则会一直
        /// 复用按字数均分的旧框。
        #[test]
        fn ocr_cache_with_old_layout_is_ignored() {
            let (dir, src) = temp();
            let root = dir.to_str().unwrap();
            let dir_path = prepare(root, "mat-1", &src).unwrap();
            std::fs::write(
                dir_path.join(ocr_file_name(4)),
                r#"[{"ch":"a","x":0.1,"y":0.1,"w":0.1,"h":0.1}]"#,
            )
            .unwrap();
            assert!(
                load_ocr_page(root, "mat-1", &src, 4).is_none(),
                "旧格式必须当作未命中"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// 版本号差的缓存同理：不重跑就会把旧算法的框当成新算法的。
        #[test]
        fn ocr_cache_version_mismatch_is_ignored() {
            let (dir, src) = temp();
            let root = dir.to_str().unwrap();
            let dir_path = prepare(root, "mat-1", &src).unwrap();
            std::fs::write(
                dir_path.join(ocr_file_name(5)),
                r#"{"version":1,"chars":[],"lines":[]}"#,
            )
            .unwrap();
            assert!(load_ocr_page(root, "mat-1", &src, 5).is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn metrics_roundtrip() {
            let (dir, src) = temp();
            let root = dir.to_str().unwrap();
            let metrics = vec![(612.0, 792.0), (595.0, 842.0)];
            let loaded = metrics_roundtrip_for_test(root, "mat-1", &src, &metrics).unwrap();
            assert_eq!(loaded, metrics);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn source_change_invalidates_the_whole_cache() {
            let (dir, src) = temp();
            let root = dir.to_str().unwrap();
            save(root, "mat-1", &src, 1, 1.5, 1, 1, &[1, 2, 3, 255]);
            std::fs::write(&src, b"version-two-is-longer").unwrap();
            assert!(
                load(root, "mat-1", &src, 1, 1.5).is_none(),
                "a different source file must not serve stale pages"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// 封面缩略图的目标宽度（pt）。库里几十份材料要长得一样齐，尺寸必须统一。
pub const COVER_WIDTH_PT: f32 = 160.0;

/// 给一份材料渲染第 1 页当封面，写进页面缓存。返回是否真的写成了。
///
/// 失败不报错：原件缺失、PDF 打不开、渲染失败都只是"没有封面"，库里显示占位块。
/// 封面是派生的派生，不能因为它挡住导入。
pub fn generate_cover(workspace_root: &str, material_id: &str, source: &std::path::Path) -> bool {
    let Ok(doc) = ueberneon_pdf::open(source) else {
        return false;
    };
    let Ok((w_pt, _)) = doc.page_size(0) else {
        return false;
    };
    if w_pt <= 1.0 {
        return false;
    }
    let scale = (COVER_WIDTH_PT / w_pt).clamp(0.05, 2.0);
    let Ok(png) = doc.render_page_png(0, scale) else {
        return false;
    };
    page_cache::save_cover(workspace_root, material_id, source, &png);
    true
}

/// 已有的封面（不渲染）：只从缓存读。
pub fn load_cover(
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
) -> Option<Vec<u8>> {
    page_cache::load_cover(workspace_root, material_id, source)
}

/// 页面 OCR 后端只初始化一次（模型加载有成本）。
static PAGE_OCR_BACKEND: std::sync::OnceLock<
    Option<std::sync::Arc<dyn ueberneon_page_ocr::PageOcrBackend>>,
> = std::sync::OnceLock::new();

fn page_ocr_backend() -> Option<std::sync::Arc<dyn ueberneon_page_ocr::PageOcrBackend>> {
    PAGE_OCR_BACKEND
        .get_or_init(|| ueberneon_page_ocr::backend_arc().ok())
        .clone()
}

/// 一页 OCR 的结果：页面归一化的字符盒 + 页面 pt 坐标的行几何。
pub struct OcrResult {
    pub chars: Vec<ueberneon_page_ocr::NormalizedChar>,
    /// 与文字层 `LineBox` 同构的行几何，供 `SourceLocator` 与命中高亮使用。
    pub lines: Vec<ueberneon_page_ocr::OcrLineBox>,
}

/// 对扫描页跑一次 OCR。
///
/// 结果按「材料 + 页码」缓存：字符盒是页面归一化坐标（与缩放无关），行几何是
/// 页面 pt 坐标（与缩放无关，可直接当引用定位）。未配置模型时返回 `None`，
/// 调用方据此保留「扫描页无文字层」的状态。
pub fn ocr_page(
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
    page_no: u32,
    raster: Raster<'_>,
    page_w_pt: f32,
    page_h_pt: f32,
) -> Option<OcrResult> {
    if let Some(cached) = page_cache::load_ocr_page(workspace_root, material_id, source, page_no) {
        return Some(OcrResult {
            chars: cached.chars,
            lines: cached.lines,
        });
    }
    let backend = page_ocr_backend()?;
    let image = raster.to_rgba()?;
    if image.width() == 0 || image.height() == 0 {
        return None;
    }
    let lines = backend
        .recognize_page_rgba(image.as_raw(), image.width(), image.height())
        .ok()?;
    let normalized = ueberneon_page_ocr::normalized_chars(&lines);
    if normalized.is_empty() {
        return None;
    }
    let line_boxes =
        ueberneon_page_ocr::page_line_boxes(&lines, page_w_pt as f64, page_h_pt as f64);
    page_cache::save_ocr_page(
        workspace_root,
        material_id,
        source,
        page_no,
        &normalized,
        &line_boxes,
    );
    Some(OcrResult {
        chars: normalized,
        lines: line_boxes,
    })
}

/// 页面归一化的字符盒 → 屏幕像素的 `CharBox`（渲染侧：命中测试与选区用）。
pub fn scale_page_chars(
    chars: &[ueberneon_page_ocr::NormalizedChar],
    width: f32,
    height: f32,
) -> Vec<CharBox> {
    chars
        .iter()
        .map(|c| CharBox {
            ch: c.ch,
            x: (c.x as f32) * width,
            y: (c.y as f32) * height,
            w: ((c.w as f32) * width).max(1.0),
            h: ((c.h as f32) * height).max(1.0),
        })
        .collect()
}

/// 扫描页的字符盒（渲染侧落点）。
///
/// 缓存优先 → 换算成屏幕像素；拿不到就返回空。它原先内联在 UI 的加载闭包里，
/// 没有测试能覆盖——而「页块被回填后字符盒是否还在」正是要锁住的行为，
/// 所以单独成函数。
#[allow(clippy::too_many_arguments)]
pub fn ocr_page_chars(
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
    page_no: u32,
    raster: Raster<'_>,
    width: f32,
    height: f32,
    page_w_pt: f32,
    page_h_pt: f32,
) -> Vec<CharBox> {
    match ocr_page(
        workspace_root,
        material_id,
        source,
        page_no,
        raster,
        page_w_pt,
        page_h_pt,
    ) {
        Some(ocr) if !ocr.chars.is_empty() => scale_page_chars(&ocr.chars, width, height),
        // 没有模型 / 没有缓存 / OCR 失败：这一页就是没有字符盒，
        // 页面照常渲染。不要在这里向上报错。
        _ => Vec::new(),
    }
}

/// 宿主注入给 `material::page_text` 的 OCR 实现。
///
/// 只产出**文本 + 行几何**（内容侧）。字符盒属于渲染侧（命中测试、选区），
/// 由 [`ocr_page`] 直接提供给阅读器——两件事分开，避免「页块被回填后
/// 字符几何就从唯一的入口消失了」。
///
/// 渲染、缓存、坐标换算都留在这一层：`material` 只依赖 `ueberneon-pdf` 与
/// 一个 trait，不依赖 ONNX 运行时。
pub struct ReaderOcrProvider;

impl ueberneon_material::OcrPageProvider for ReaderOcrProvider {
    fn ocr_page(
        &self,
        req: &ueberneon_material::PageTextRequest<'_>,
    ) -> Option<ueberneon_material::PageText> {
        let (width, height, bgra) = req
            .doc
            .render_page_bgra(req.page_index, OCR_RENDER_SCALE)
            .ok()?;
        let ocr = ocr_page(
            req.workspace_root,
            req.material_id,
            req.source_path,
            req.page_index + 1,
            Raster {
                width,
                height,
                bgra: &bgra,
            },
            req.page_w_pt,
            req.page_h_pt,
        )?;
        Some(ueberneon_material::PageText {
            text: ocr
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            lines: line_boxes_from_ocr(&ocr.lines),
            source: ueberneon_material::PageTextSource::Ocr,
        })
    }
}

/// 启动时注册一次 OCR 能力，之后 `MaterialService::page_text` 就能拿到扫描页文本。
pub fn install_ocr_provider() {
    ueberneon_material::page_text::set_ocr_provider(Arc::new(ReaderOcrProvider));
}

/// 扫描页 OCR 的渲染比例：与阅读器默认缩放一致，避免和页面缓存各存一份位图。
const OCR_RENDER_SCALE: f32 = 2.0;

/// OCR 行几何 → 引用管线用的行框。
///
/// `OcrLineBox` 已经是页面 pt 坐标、原点左上，与 `ueberneon_material::LineBox`
/// 同一套约定（`page_text_and_lines` 也在出口处翻转过 y），所以这里只做平移与改名。
///
/// OCR 没有字形下标，所以行的 `ranges` 是空的：这类页的引用只能跳页、不能高亮
/// （见 `map_span_to_lines` 的 `StaleLines`）。
pub fn line_boxes_from_ocr(
    lines: &[ueberneon_page_ocr::OcrLineBox],
) -> Vec<ueberneon_material::LineBox> {
    lines
        .iter()
        .map(|line| ueberneon_material::LineBox {
            rect: ueberneon_material::Rect {
                x: line.x0 as f32,
                y: line.y0 as f32,
                width: (line.x1 - line.x0).max(0.0) as f32,
                height: (line.y1 - line.y0).max(0.0) as f32,
            },
            text: line.text.clone(),
            ranges: Vec::new(),
        })
        .collect()
}

/// 单文档缓存：同一份材料翻页时不再重复打开 PDF。
///
/// PDFium 打开一部 800 页的书并不便宜；旧 Dioxus 阅读器一个会话只开一次。
#[derive(Clone, Default)]
pub struct PdfCache(
    std::sync::Arc<std::sync::Mutex<Option<(String, std::sync::Arc<ueberneon_pdf::PdfDocument>)>>>,
);

impl PdfCache {
    pub fn get_or_open(
        &self,
        material_id: &str,
        source: &std::path::Path,
    ) -> Result<std::sync::Arc<ueberneon_pdf::PdfDocument>, String> {
        let mut guard = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((id, doc)) = guard.as_ref() {
            if id == material_id {
                return Ok(doc.clone());
            }
        }
        let doc = std::sync::Arc::new(
            ueberneon_pdf::open(source).map_err(|e| format!("打开 PDF 失败: {e}"))?,
        );
        *guard = Some((material_id.to_string(), doc.clone()));
        Ok(doc)
    }
}

#[cfg(test)]
mod raster_tests {
    use super::*;

    /// 裸 BGRA 能直接变成 `RenderImage`，且字节一个不差。
    ///
    /// 这条是「不经过 PNG」的地基：`RenderImage` 内部存的就是 BGRA，
    /// 尺寸与字节数不匹配时返回 `None`（当作未命中重渲），不许 panic。
    #[test]
    fn render_image_can_be_built_from_raw_bgra() {
        let bgra = vec![10u8, 20, 30, 255, 40, 50, 60, 255];
        let image = render_image_from_bgra(2, 1, bgra.clone()).expect("2×1 位图");
        assert_eq!(image.as_bytes(0), Some(bgra.as_slice()), "字节必须原样保留");
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.size(0).width.0, 2);
        assert_eq!(image.size(0).height.0, 1);

        assert!(
            render_image_from_bgra(2, 2, vec![0; 8]).is_none(),
            "像素数与尺寸不符要判未命中，不能 panic"
        );
    }

    /// 一位图 + 一个字符盒的假页：位图比显示尺寸小（宽页降采样 / 低清档）。
    fn page_with_red_block(raster_w: u32, raster_h: u32, display: f32) -> RenderedPage {
        let mut bgra = vec![255u8; raster_w as usize * raster_h as usize * 4];
        for y in 10..20u32 {
            for x in 10..20u32 {
                let i = ((y * raster_w + x) * 4) as usize;
                bgra[i..i + 4].copy_from_slice(&[0, 0, 255, 255]); // BGRA：纯红
            }
        }
        RenderedPage {
            index: 0,
            image: render_image_from_bgra(raster_w, raster_h, bgra).expect("位图"),
            scale: display / raster_w as f32,
            width: display,
            height: display / raster_w as f32 * raster_h as f32,
            chars: Arc::new(vec![CharBox {
                ch: '=',
                x: 16.0,
                y: 16.0,
                w: 8.0,
                h: 8.0,
            }]),
        }
    }

    /// 裁切必须按光栅自己的宽高换算。
    ///
    /// 这条锁的是「位图 = 显示尺寸」这个已经被打破的假设：宽页会被
    /// `MAX_RENDER_WIDTH_PX` 降采样，两段式在冷页的头 200ms 用低清档，
    /// 两者都让光栅比显示小。直接把显示坐标当像素坐标去裁，切到的是别处的字，
    /// 送到公式 OCR 就是一次静默的错误。
    #[test]
    fn crop_uses_raster_size_not_display_size() {
        // 光栅 40×40、显示 60×60：除数是 40/60，不是 1。
        let page = page_with_red_block(40, 40, 60.0);
        let selection = Selection {
            start: Pos { page: 0, ch: 0 },
            end: Pos { page: 0, ch: 1 },
        };
        let (png, w, h) = crop_selection_png(&page, &selection, 0.0).expect("要能裁出来");
        assert!(
            (5..=7).contains(&w) && (5..=7).contains(&h),
            "显示坐标 16..24 映射到光栅应是 10..16，实际裁出 {w}×{h}"
        );

        let cropped = image::load_from_memory(&png)
            .expect("解裁切结果")
            .to_rgba8();
        for (x, y, px) in cropped.enumerate_pixels() {
            assert_eq!(
                px.0[0..3],
                [255, 0, 0],
                "({x},{y}) 不在红色块里：裁切区域按显示坐标算了"
            );
        }
    }
}

#[cfg(test)]
mod pdf_cache_tests {
    use super::*;

    fn sample_pdf() -> std::path::PathBuf {
        std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sample-cjk.pdf"
        ))
    }

    /// 「已经能看」与「还得先渲染」必须分得开：前者立刻上屏，后者逐页补。
    ///
    /// 拿 `load_cached_page` 做这个判定——它冷缓存返回 None，命中返回页。
    /// 用 `load_page` 判不了：它在两种情况下都会渲染。
    #[test]
    fn a_cached_page_can_be_read_without_rendering() {
        let dir =
            std::env::temp_dir().join(format!("ueberneon-cached-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = sample_pdf();
        let doc = ueberneon_pdf::open(&path).unwrap();
        let root = dir.to_string_lossy().to_string();

        // 冷缓存：不渲染就取不到。这一条保证下面那条不是恒真。
        assert!(
            load_cached_page(&doc, 0, 1.5, &root, "mat", &path).is_none(),
            "冷缓存不该能取到页"
        );

        let (page, fully_cached) = load_page(&doc, 0, 1.5, &root, "mat", &path).unwrap();
        assert!(!fully_cached, "第一次必须是真的渲染");
        let raster = page.raster();
        assert!(
            raster.width > 0
                && raster.bgra.len() == raster.width as usize * raster.height as usize * 4,
            "渲染要有位图，且像素数与尺寸对得上"
        );

        // 热缓存：不渲染也能取到同一页（这就是「立刻上屏」那一路）。
        let again = load_cached_page(&doc, 0, 1.5, &root, "mat", &path)
            .expect("渲染过一次之后，缓存必须命中");
        assert_eq!(again.index, page.index);
        assert_eq!(again.chars.len(), page.chars.len(), "字符盒也要一起命中");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 同一份材料翻页不应反复打开 PDF；换材料才重新打开。
    #[test]
    fn document_is_opened_once_per_material() {
        let cache = PdfCache::default();
        let path = sample_pdf();
        let a = cache.get_or_open("mat-a", &path).unwrap();
        let b = cache.get_or_open("mat-a", &path).unwrap();
        assert!(std::sync::Arc::ptr_eq(&a, &b));
        let c = cache.get_or_open("mat-b", &path).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&a, &c));
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    /// 两段式只在「高清真的比低清细」时才值得做。
    ///
    /// 显示倍率 ≤ 1.0 时两档是同一张图，硬做两段式等于白渲一遍再换一张一样的。
    #[test]
    fn low_stage_exists_only_when_there_is_something_to_gain() {
        assert_eq!(low_stage_scale(1.5), Some(1.0));
        assert_eq!(low_stage_scale(2.0), Some(1.0));
        assert_eq!(low_stage_scale(1.0), None);
        assert_eq!(low_stage_scale(0.8), None);
        assert_eq!(
            low_stage_scale(f32::NAN),
            None,
            "NaN 不许当成「需要两段式」"
        );
    }

    #[test]
    fn wide_pages_are_downsampled_but_never_below_1x() {
        assert!((render_scale_for(612.0, 2.0) - 2.0).abs() < 0.001);
        let wide = render_scale_for(2000.0, 2.0);
        assert!((wide - 1.2).abs() < 0.001, "2400 / 2000 = 1.2");
        assert!(render_scale_for(5000.0, 1.5) >= 1.0);
    }
}
