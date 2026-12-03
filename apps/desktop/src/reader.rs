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
use ueberneon_pdf::layout::Layer;

/// 选区端点，按**阅读顺序**定位：第几页、第几栏、栏内第几行、行内第几个词。
///
/// 不存"字符数组下标"：字符下标只在扁平一维时才有阅读顺序，双栏页上
/// 它和阅读顺序不是一回事。派生出的 `Ord` 就是阅读顺序——`layout.columns`
/// 已按左缘排序，`Column.lines` 已按从上到下排序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub page: u32,
    /// `page.layout.columns` 里的下标。
    pub col: usize,
    /// `column.lines` 里的下标（栏内第几行）。
    pub row: usize,
    /// 该行 `words` 里的下标；可以等于 `words.len()`，表示"选到这一行末尾"。
    pub word: usize,
    /// 词内第几个**字符**。中文的最小可选单位是字，所以端点要能落在词中间；
    /// 拉丁文永远取 0 或 `chars.len()`（整词）。
    pub ch: usize,
}

/// 选区：`start` 含、`end` 不含（以词为单位），且**整段落在同一层里**。
///
/// 层不是渲染图层，是“这一页的文本属于哪一类内容”（正文 / 小字 / 页眉页脚）。
/// 跨层拼出来的文本没有意义——正文中间会插进一句脚注——所以选区带层，
/// 高亮与复制都只走本层（旧世界的 `Selection.layer`，`reader_panel.rs:142-152`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub start: Pos,
    pub end: Pos,
    pub layer: Layer,
}

impl Selection {
    /// Build a selection from two arbitrary endpoints (drag direction agnostic).
    pub fn new(a: Pos, b: Pos, layer: Layer) -> Self {
        if a <= b {
            Self {
                start: a,
                end: b,
                layer,
            }
        } else {
            Self {
                start: b,
                end: a,
                layer,
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// 端点所在行的层。越界（行号不在了）当成正文。
pub fn layer_of(page: &RenderedPage, pos: Pos) -> Layer {
    page.layout.layer_at(pos.col, pos.row)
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
    /// 排版几何（**pt**，原点左上）：行、栏、词。上屏与命中时乘 `scale`。
    ///
    /// 坐标只在这里保留一套单位：`layout` 是页内 pt，`scale` 只做一次换算。
    /// 以前字符盒按 `display_scale` 缩放、行几何按 pt，两套单位并存是高亮
    /// 整体偏移的温床。
    pub layout: Arc<ueberneon_pdf::layout::Layout>,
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
    // 排版几何留在**页内 pt**（原点左上），分行/断词/分栏全由 `layout` 负责。
    // 这里不再自己缩放字符盒：只有上屏与命中换算时才乘 `display_scale`。
    let layout = ueberneon_pdf::layout::page_layout(&raw_chars, width_pt as f64, height_pt as f64);

    RenderedPage {
        index,
        image,
        width: width_pt * display_scale,
        height: height_pt * display_scale,
        layout: Arc::new(layout),
        scale: display_scale,
    }
}

/// 这一页有没有可选的文字（扫描页没有）。
pub fn page_has_text(page: &RenderedPage) -> bool {
    !page.layout.lines.is_empty()
}

/// 命中：页内**像素**点 → 阅读顺序里的一个词。
///
/// 三级收缩：先找栏（横向余量 2 个行高），再找行（垂直余量 0.75 个行高），
/// 最后在同一行里取最近的非空格词。
///
/// **没有"全页最近字形"的兜底。** 旧实现有那一级，于是点页边、点图里、
/// 点空白都会把锚点丢到别处的字上，再一拖就是一大片（用户报的"选中不准"）。
/// 现在拿不到就返回 `None`，调用方据此清掉选区——与旧世界一致
/// （`src/ui/components/reader_panel.rs:3669` 点空白清选区）。
pub fn hit_test(page: &RenderedPage, x_px: f32, y_px: f32) -> Option<Pos> {
    let layout = &page.layout;
    if layout.columns.is_empty() {
        return None;
    }
    let scale = page.scale.max(0.01) as f64;
    let x = x_px as f64 / scale;
    let y = y_px as f64 / scale;

    // ① 栏：横向最近，余量 2 个行高。
    let mut best: Option<(f64, usize)> = None;
    for (col, column) in layout.columns.iter().enumerate() {
        let pad = column
            .lines
            .iter()
            .map(|i| layout.lines[*i].height())
            .fold(0.0_f64, f64::max)
            .max(8.0)
            * 2.0;
        let dx = if x < column.left {
            column.left - x
        } else if x > column.right {
            x - column.right
        } else {
            0.0
        };
        if dx <= pad && best.map(|(d, _)| dx < d).unwrap_or(true) {
            best = Some((dx, col));
        }
    }
    let (_, col) = best?;
    let column = &layout.columns[col];

    // ② 行：垂直最近，余量 0.75 个行高。
    let mut best: Option<(f64, usize)> = None;
    for (row, line_index) in column.lines.iter().enumerate() {
        let line = &layout.lines[*line_index];
        let dy = if y < line.top {
            line.top - y
        } else if y > line.bottom {
            y - line.bottom
        } else {
            0.0
        };
        if dy <= line.height().max(8.0) * 0.75 && best.map(|(d, _)| dy < d).unwrap_or(true) {
            best = Some((dy, row));
        }
    }
    let (_, row) = best?;
    let line = &layout.lines[column.lines[row]];

    // ③ 词：同行内横向最近。**纯标点不参与**——点在括号/逗号上应该吸附到旁边的
    // 真词，而不是把那个标点当成词选上（用户提的"括号逗号不该吸附进词"）。
    // 整行只有标点时才退回标点。
    let nearest = |only_words: bool| -> Option<(f64, usize)> {
        let mut best: Option<(f64, usize)> = None;
        for (word, w) in line.words.iter().enumerate() {
            if w.is_space || (only_words && !w.is_word()) {
                continue;
            }
            let dx = if x < w.left {
                w.left - x
            } else if x > w.right() {
                x - w.right()
            } else {
                0.0
            };
            if best.map(|(d, _)| dx < d).unwrap_or(true) {
                best = Some((dx, word));
            }
        }
        best
    };
    let (_, word) = nearest(true).or_else(|| nearest(false))?;
    let ch = line.words[word].char_at(x);

    Some(Pos {
        page: page.index,
        col,
        row,
        word,
        ch,
    })
}

/// 最小可选单位的两端 `[start, end)`。
///
/// * 中文（一行没有空格、整行聚成一个词）：**一个字**。按词选会直接吞掉一整句。
/// * 拉丁文：**一个词**（不让拖选把词切一半）。
pub fn unit_span(page: &RenderedPage, pos: Pos) -> (Pos, Pos) {
    let word = page
        .layout
        .columns
        .get(pos.col)
        .and_then(|c| c.lines.get(pos.row))
        .and_then(|i| page.layout.lines.get(*i))
        .and_then(|line| line.words.get(pos.word));
    match word {
        Some(w) if w.is_cjk_run() => {
            let ch = pos.ch.min(w.chars.len().saturating_sub(1));
            (Pos { ch, ..pos }, Pos { ch: ch + 1, ..pos })
        }
        Some(_) => (
            Pos { ch: 0, ..pos },
            Pos {
                word: pos.word + 1,
                ch: 0,
                ..pos
            },
        ),
        None => (pos, pos),
    }
}

/// 句末标点。`.` 单独成词才算句末——`3.14` / `e.g.` 的句点被"连接符规则"
/// 留在词里，不会走到这里。
fn is_sentence_end(word: &ueberneon_pdf::layout::Word) -> bool {
    if !word.is_punct {
        return false;
    }
    word.text == "."
        || word
            .text
            .chars()
            .any(|c| matches!(c, '。' | '！' | '？' | '；' | '…' | '!' | '?' | ';'))
}

/// 一段话在**这一页的某一层**里的全部词，按阅读顺序排好，附上"这个词之后断不断"。
///
/// 断的条件有两个，命中任一即断：
///
/// 1. 词本身是句末标点（`。！？；…!?;` 或独立成词的 `.`）；
/// 2. **段落断**，见 [`ColumnStats::paragraph_ends_at`]。
///
/// 行序列是“本层的行”：别的层的行不参与，句子与段落都看不见它们。
fn layer_units(page: &RenderedPage, layer: Layer) -> Vec<(Pos, bool)> {
    let mut out: Vec<(Pos, bool)> = Vec::new();

    for (col, column) in page.layout.columns.iter().enumerate() {
        let rows = page.layout.rows_in_layer(col, layer);
        if rows.is_empty() {
            continue;
        }
        let stats = ColumnStats::over(&page.layout, column, &rows);
        for (k, row) in rows.iter().enumerate() {
            let Some(line) = page.layout.lines.get(column.lines[*row]) else {
                continue;
            };
            let words: Vec<usize> = line
                .words
                .iter()
                .enumerate()
                .filter(|(_, w)| !w.is_space)
                .map(|(i, _)| i)
                .collect();
            for (n, word) in words.iter().enumerate() {
                let last_on_line = n + 1 == words.len();
                let break_after = is_sentence_end(&line.words[*word])
                    || (last_on_line && stats.breaks_after(&page.layout, column, &rows, k));
                out.push((
                    Pos {
                        page: page.index,
                        col,
                        row: *row,
                        word: *word,
                        ch: 0,
                    },
                    break_after,
                ));
            }
        }
    }
    out
}

/// 一栏自己的统计量：段界判据的基准**全部从本栏数据里推**，不用写死的比例。
///
/// 旧世界是全书一套常数（`column_gap_cqw` / `paragraph_indent_cqw`，只采样前 5 页），
/// 单栏页与双栏页共用一组，必然有一种判错。这里全部改成"本栏的分布"：
///
/// * `pitch_cut`：行距的中位数 + 3×MAD（中位绝对偏差）。3 是统计上的常规倍数，
///   不是排版常数；MAD 为 0（行距极整齐）时它就等于中位数本身。
/// * `last_line_fill_cut`：本栏各行填充率的第 25 百分位。段末行天然比正文行短，
///   比自己写死 0.85 稳——有的书每行都只填 80%。
/// * `indent_cut`：本栏"正缩进"的**中位数的一半**。缩进单位是从这一栏里学来的
///   （常见值是 1em / 2em），不同字号的书都能对上。
struct ColumnStats {
    pitch_cut: f64,
    last_line_fill_cut: f64,
    /// 段首缩进的判定下界（缩进单位的 0.5 倍）。
    indent_cut: f64,
    /// 学到的缩进单位：段首缩进必须落在它的 0.5–1.6 倍之间
    /// （太小是字形抖动，太大是公式/图注的缩进）。
    indent_unit: f64,
    /// 正文左缘（本栏行左缘的众数）。缩进、填充率都以它为基准。
    body_left: f64,
    /// 缩进这条证据**可不可信**。
    ///
    /// 判据：本栏"缩进的行"里，多数（≥60%）的**上一行是以句末标点结尾的**。
    /// 数学排版页的缩进行多是公式/定理正文，上一行常常是 `= … )` 结尾，
    /// 于是这条证据不成立——实测 arXiv 一页会因此切出 30+ 段。
    ///
    /// D9 之后它不再参与“能不能选段”的判定，只给诊断探针回答
    /// “本页当年有没有证据”。
    #[cfg_attr(not(test), allow(dead_code))]
    indent_credible: bool,
}

impl ColumnStats {
    /// 只用 `rows`（`column.lines` 的下标）算本栏统计量。
    ///
    /// 选区带层之后，句子/段落的走位是在“同一层的行序列”上做的，判据就必须用同一串
    /// 行算——否则“层的边界”与“段落边界”各用一套基准，跨层那一行会两边都不认。
    fn over(
        layout: &ueberneon_pdf::layout::Layout,
        column: &ueberneon_pdf::layout::Column,
        rows: &[usize],
    ) -> Self {
        let line_at = |row: usize| &layout.lines[column.lines[row]];
        // 行距：本栏相邻两行"顶到顶"的距离。
        let pitches: Vec<f64> = rows
            .windows(2)
            .map(|w| line_at(w[1]).top - line_at(w[0]).top)
            .filter(|p| *p > 0.0)
            .collect();
        // 段距判定：**行距中位数的 1.6 倍**（`paragraph_gap_cut`，与行分层共用一份
        // 实现）。
        //
        // 为什么不用一维二分类（Otsu）：段距不是一个独立的簇，它是"行距 + 一点"
        // 的一簇，而排版里还混着标题/图表造成的更大空档。方差最大的切点会落在
        // "段距 24 vs 标题空档 44" 之间，真正的段距反而判不出来（实测样张的
        // pitch_cut 被推到 28–34，Alpha 与 Beta 粘成一段）。
        //
        // 本栏一次都没超过这个下界 → 这一栏没有段距证据（LaTeX 论文、纯缩进书）。
        let leading = median(&pitches);
        let cut = ueberneon_pdf::layout::paragraph_gap_cut(leading);
        let pitch_cut = if leading > 0.0 && pitches.iter().any(|p| *p >= cut) {
            cut
        } else {
            f64::INFINITY
        };

        // 正文左缘 = 本栏行左缘的**众数**（1pt 分箱），不是最小值。
        // 最小值会被一两条外凸的行（列表符号、悬挂缩进）拉走，正常正文行全都
        // "看起来缩进了 30pt"，缩进证据从此恒真。
        let body_left = {
            let mut bins: std::collections::BTreeMap<i64, usize> =
                std::collections::BTreeMap::new();
            for row in rows {
                *bins.entry(line_at(*row).left().round() as i64).or_insert(0) += 1;
            }
            bins.iter()
                .max_by_key(|(_, n)| **n)
                .map(|(x, _)| *x as f64)
                .unwrap_or(column.left)
        };

        // 填充率：本栏各行"右缘 - 栏左缘"占栏宽的比例。
        let width = (column.right - column.left).max(1.0);
        let fills: Vec<f64> = rows
            .iter()
            .map(|row| ((line_at(*row).right() - body_left) / width).clamp(0.0, 1.0))
            .collect();
        let last_line_fill_cut = percentile(&fills, 0.25).unwrap_or(1.0);

        // 缩进单位：本栏"够得上缩进量级"的**正缩进**的中位数。
        //
        // 两道门槛缺一不可：
        // * 只统计 ≥ 0.5 em 的缩进。字形盒边距会让行左缘有 0.5–1.5pt 的抖动，
        //   把这些抖动也放进中位数，缩进单位就被拉到 1pt 上下，于是**每一行都算缩进**
        //   ——实测 Sheldon 散文因此被切成 35 段（真实是每栏 3–5 段）。
        // * 用中位数而不是最小值：有的书里目录/公式行的缩进比正文更大。
        let em = {
            let fonts: Vec<f64> = rows
                .iter()
                .map(|row| line_at(*row).font_size)
                .filter(|f| *f > 4.0)
                .collect();
            if !fonts.is_empty() {
                median(&fonts)
            } else {
                let heights: Vec<f64> = rows.iter().map(|row| line_at(*row).height()).collect();
                (median(&heights) * 1.35).max(1.0)
            }
        };
        // 缩进单位取"**至少出现两次的最小缩进量级**"，不是缩进的中位数：
        // 数学书/论文里公式、图注、定理正文都有各自的缩进，缩进的中位数会被
        // 这些大缩进拉走（实测 arXiv 页算出 107pt，段首缩进 12pt 反而判不出来）。
        // 真正的段首缩进是**最小的那个反复出现的量级**。
        let mut indents: Vec<f64> = rows
            .iter()
            .map(|row| line_at(*row).left() - body_left)
            .filter(|d| *d >= em * 0.5 && *d <= em * 4.0)
            .collect();
        indents.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let indent_unit = indents
            .iter()
            .enumerate()
            .find(|(i, v)| {
                indents
                    .get(i + 1)
                    .is_some_and(|next| (*next - *v).abs() <= em * 0.1)
            })
            .map(|(_, v)| *v);
        let indent_cut = match indent_unit {
            Some(unit) if unit > 0.0 => unit * 0.5,
            _ => f64::INFINITY, // 这一栏没有反复出现的缩进 → 这条证据不成立
        };

        // 缩进证据的**事后校验**：先用缩进规则切一遍，再看切出来的段像不像散文。
        //
        // 判据：段末以句末标点收尾的比例 ≥ 60%，且单行段不超过 25%。
        // 数学排版页用缩进规则切出来的是"公式行 + 定理正文"的碎片，这两个数会
        // 立刻塌下来（实测 arXiv 句末 27%、Dummit 13%、Hatcher 37%），于是这条
        // 证据被判为不可信——**宁可退化到"选句"，也不把公式行当段落边界**。
        let indent_credible = {
            let unit = indent_unit.unwrap_or(f64::INFINITY);
            let mut segments = 0usize;
            let mut ends_sentence = 0usize;
            let mut single_line = 0usize;
            let mut segment_start = 0usize;
            // 复用**同一条**判据（只看缩进那一条，避免段距把它掩盖掉）。
            // 自己再写一份判据，就等于拿另一条规则去评估这条规则。
            for k in 0..rows.len().saturating_sub(1) {
                if !indent_break(
                    layout,
                    column,
                    rows[k],
                    rows[k + 1],
                    indent_cut,
                    unit,
                    last_line_fill_cut,
                    body_left,
                ) {
                    continue;
                }
                segments += 1;
                if k + 1 - segment_start <= 1 {
                    single_line += 1;
                }
                if ends_with_sentence_punct(line_at(rows[k])) {
                    ends_sentence += 1;
                }
                segment_start = k + 1;
            }
            segments >= 2
                && ends_sentence * 100 >= segments * 60
                && single_line * 100 <= segments * 25
        };

        Self {
            pitch_cut,
            last_line_fill_cut,
            indent_cut,
            indent_unit: indent_unit.unwrap_or(f64::INFINITY),
            body_left,
            indent_credible,
        }
    }

    /// 本栏有没有任何段落证据（段距，或可信的缩进）。
    ///
    /// **D9 之后不再用它决定“能不能选段”**：没有证据 = 本栏一个断点都没有
    /// = 整栏就是一段。它现在只给诊断探针回答“这一页当年为什么退化过”。
    #[cfg_attr(not(test), allow(dead_code))]
    fn has_paragraph_evidence(&self) -> bool {
        self.pitch_cut.is_finite() || self.indent_credible
    }

    /// `rows[k]` 这一行之后是不是段落断（`k` 是**层内行序列**的下标）。
    fn breaks_after(
        &self,
        layout: &ueberneon_pdf::layout::Layout,
        column: &ueberneon_pdf::layout::Column,
        rows: &[usize],
        k: usize,
    ) -> bool {
        match (rows.get(k), rows.get(k + 1)) {
            (Some(current), Some(next)) => self.ends_between(layout, column, *current, *next),
            _ => false,
        }
    }

    /// `current_row` 这一行之后是不是**段落断**。
    ///
    /// 两个证据，任一成立即断：
    ///
    /// 1. 段距：下一行的行距超过 `pitch_cut`；
    /// 2. 缩进 + 段末行短：下一行缩进超过 `indent_cut`，且本行填充率低于
    ///    `last_line_fill_cut`，且本行不以连字符结尾（那是一个被拆开的词）。
    ///
    /// 只有缩进的排版（最常见的书）段距等于行距，证据 1 永远不成立，
    /// 全靠证据 2——旧世界没有它，于是"上一段以冒号结尾"就把下一段吞进同一句。
    fn ends_between(
        &self,
        layout: &ueberneon_pdf::layout::Layout,
        column: &ueberneon_pdf::layout::Column,
        current_row: usize,
        next_row: usize,
    ) -> bool {
        let (Some(current), Some(next)) =
            (column.lines.get(current_row), column.lines.get(next_row))
        else {
            return false;
        };
        let next_line = &layout.lines[*next];
        let current_line = &layout.lines[*current];

        if self.pitch_cut > 0.0 && next_line.top - current_line.top > self.pitch_cut {
            return true;
        }

        // 缩进那一条与自检指标共用同一个实现（`indent_break`），
        // 免得"判据"与"判据的自我校验"各写一份、基准再走散。
        indent_break(
            layout,
            column,
            current_row,
            next_row,
            self.indent_cut,
            self.indent_unit,
            self.last_line_fill_cut,
            self.body_left,
        )
    }
}

/// **缩进那一条**段落证据的唯一实现。
///
/// 段首缩进要落在一个缩进单位的量级里（`indent_cut` 到 `indent_unit × 1.6`），
/// 并且上一行看起来是段末（填充率低于本栏第 25 百分位、且不是被连字符拆开的）。
/// 自我校验与实际判据都调用它——以前两处各写一份、基准不同，自检量的是另一条规则。
#[allow(clippy::too_many_arguments)]
fn indent_break(
    layout: &ueberneon_pdf::layout::Layout,
    column: &ueberneon_pdf::layout::Column,
    current_row: usize,
    next_row: usize,
    indent_cut: f64,
    indent_unit: f64,
    last_line_fill_cut: f64,
    body_left: f64,
) -> bool {
    let (Some(next), Some(current)) = (column.lines.get(next_row), column.lines.get(current_row))
    else {
        return false;
    };
    let current_line = &layout.lines[*current];
    let next_line = &layout.lines[*next];

    let indent = next_line.left() - body_left;
    if indent <= indent_cut || indent > indent_unit * 1.6 {
        return false;
    }
    let width = (column.right - body_left).max(1.0);
    let fill = ((current_line.right() - body_left) / width).clamp(0.0, 1.0);
    let hyphenated = current_line
        .last_char()
        .is_some_and(|c| c == '-' || c == '\u{2010}' || c == '\u{2011}');
    fill < last_line_fill_cut && !hyphenated
}

/// 行末是不是句子说完（含闭合引号/括号的情况：`…(proof.)”` 的行末是 `”`）。
fn ends_with_sentence_punct(line: &ueberneon_pdf::layout::Line) -> bool {
    ends_with_any_of(
        line,
        &['.', '。', '!', '！', '?', '？', ';', '；', ':', '：'],
    )
}

/// 行末有没有**实打实的句末**（`. 。 ! ！ ? ？`）。
///
/// 跨页续接只用这一条，比 [`ends_with_sentence_punct`] 窄：`; ； : ：` 是“话还没说完”，
/// 拿它当段末会让“段末以冒号断行”的段落少接一页（列表、`如：` 结尾的句子很常见）。
fn ends_with_terminal_stop(line: &ueberneon_pdf::layout::Line) -> bool {
    ends_with_any_of(line, &['.', '。', '!', '！', '?', '？'])
}

/// 行末（剥掉闭合引号/括号后）是不是 `puncts` 里的某个标点。
fn ends_with_any_of(line: &ueberneon_pdf::layout::Line, puncts: &[char]) -> bool {
    let text = line.text();
    let trimmed = text.trim_end_matches(|c: char| {
        matches!(
            c,
            '”' | '’' | '"' | '\'' | ')' | ']' | '）' | '】' | '」' | '』' | '》' | ' '
        )
    });
    trimmed.chars().last().is_some_and(|c| puncts.contains(&c))
}

fn median(values: &[f64]) -> f64 {
    percentile(values, 0.5).unwrap_or(0.0)
}

/// 线性插值的分位数（`q` 取 0..1）。空集返回 `None`。
fn percentile(values: &[f64], q: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<f64> = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let pos = (sorted.len() as f64 - 1.0) * q.clamp(0.0, 1.0);
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        return Some(sorted[lo]);
    }
    let t = pos - lo as f64;
    Some(sorted[lo] * (1.0 - t) + sorted[hi] * t)
}

/// 把锚点所在的**整段**选出来（只在锚点那一层里走）。
///
/// 返回 `None` 只有一种情况：锚点那一行不在本层的行序列里（理论上不该发生，
/// 调用方据此退回最小单位）。**“本栏没有段落证据”不是 `None`**——没有证据就是
/// 本栏一个断点都没有 = 整栏一段（D9；以前这里会弃权，于是只装着上一段后半截的
/// 续页三击退化成选句）。
///
/// 跨栏/跨页续段受三条护栏约束（各 ≤1 页，D7）：
/// * 接出去的方向上，本栏最后一行**行末有句末标点** → 这一段说完了，不接；
/// * 下一栏首行**有缩进** → 新段，不接；
/// * 下一栏首行**比正文大 5%** → 章标题，不接。
pub fn paragraph_span(pages: &[RenderedPage], pos: Pos, layer: Layer) -> Option<Selection> {
    let page_index = pages.iter().position(|p| p.index == pos.page)?;
    let page = &pages[page_index];
    let column = page.layout.columns.get(pos.col)?;
    let rows = page.layout.rows_in_layer(pos.col, layer);
    // 锚点行必须在本层的行序列里；不在（比如点在正文里、但那一行被判成小字）就是没证据。
    let at = rows.iter().position(|row| *row == pos.row)?;
    // D9：段落证据只决定“本栏内要不要断开”，**不**决定“能不能选段”。
    // 没有证据 = 本栏一个断点都没有 = 整栏就是一段，再按 ±1 页向两端接。
    // （以前这里 `return None`，于是只装着上一段后半截的续页三击退化成选句。）
    let stats = ColumnStats::over(&page.layout, column, &rows);

    let mut lo = at;
    while lo > 0 && !stats.breaks_after(&page.layout, column, &rows, lo - 1) {
        lo -= 1;
    }
    let mut hi = at;
    while hi + 1 < rows.len() && !stats.breaks_after(&page.layout, column, &rows, hi) {
        hi += 1;
    }

    // 前半部分：段首在本栏第一行、且那一行没有缩进时，往前一栏接着补（各 ≤1 页）。
    let start = paragraph_start_extended(pages, page_index, pos.col, &rows, lo, page.index, layer);
    // 后半部分：段尾在本栏最后一行、且下一栏首行没有缩进时，往后接着补。
    let end = paragraph_end_extended(pages, page_index, pos.col, &rows, hi, page.index, layer);

    Some(Selection { start, end, layer })
}

/// 段落的**前半部分**：本栏从头开始且首行无缩进时，向上一栏/上一页续接。
///
/// 与旧世界 `paragraph_backward_with`（`src/ui/components/reader_panel.rs:2560`）
/// 同一口径：段首缩进就不再往前；上一栏的段落如果自己也是从栏首开始的，继续往前。
/// 上限是锚点页前后各 1 页（D7）。
fn paragraph_start_extended(
    pages: &[RenderedPage],
    mut page_index: usize,
    mut col: usize,
    rows_in: &[usize],
    mut lo: usize,
    anchor_page: u32,
    layer: Layer,
) -> Pos {
    let mut rows: Vec<usize> = rows_in.to_vec();
    let mut start = Pos {
        page: pages[page_index].index,
        col,
        row: rows[lo],
        word: 0,
        ch: 0,
    };
    // 栏数量有限，再加一道保险：防止布局异常时在这里转圈。
    for _ in 0..8 {
        if lo != 0 {
            return start;
        }
        let page = &pages[page_index];
        let column = &page.layout.columns[col];
        let Some(stats) = column_stats_of_layer(page, col, &rows) else {
            return start;
        };
        // 本栏首行本身就否掉了“接着上面走”：有缩进 或 字号陡然变大（章标题）。
        let first = &page.layout.lines[column.lines[rows[0]]];
        if !continues_paragraph(first, &page.layout, &stats) {
            return start;
        }
        let Some((prev_index, prev_col, prev_rows)) =
            previous_column(pages, page_index, col, layer)
        else {
            return start;
        };
        if pages[prev_index].index.abs_diff(anchor_page) > 1 {
            return start;
        }
        let prev_page = &pages[prev_index];
        let prev_column = &prev_page.layout.columns[prev_col];
        let Some(prev_stats) = column_stats_of_layer(prev_page, prev_col, &prev_rows) else {
            return start;
        };
        // 上一栏最后一行**看着像段末行**（行末有句末）→ 上一段在那儿就结束了。
        if ends_at_paragraph_end(&prev_page.layout, prev_column, &prev_rows) {
            return start;
        }
        // 上一栏的**最后一段**。
        let mut last = prev_rows.len() - 1;
        while last > 0
            && !prev_stats.breaks_after(&prev_page.layout, prev_column, &prev_rows, last - 1)
        {
            last -= 1;
        }
        start = Pos {
            page: prev_page.index,
            col: prev_col,
            row: prev_rows[last],
            word: 0,
            ch: 0,
        };
        // 段首在上一栏中间 → 到此为止；否则继续往前看。
        if last != 0 {
            return start;
        }
        page_index = prev_index;
        col = prev_col;
        rows = prev_rows;
        lo = 0;
    }
    start
}

/// 段落的**后半部分**：段尾落在本栏最后一行时，向下一栏/下一页续接。
///
/// 与旧世界 `paragraph_forward_with`（`reader_panel.rs:2620`）同一口径：
/// 下一栏首行缩进就是新段；各 ≤1 页。
fn paragraph_end_extended(
    pages: &[RenderedPage],
    mut page_index: usize,
    mut col: usize,
    rows_in: &[usize],
    mut hi: usize,
    anchor_page: u32,
    layer: Layer,
) -> Pos {
    let mut rows: Vec<usize> = rows_in.to_vec();
    let mut end = paragraph_end_in_column(&pages[page_index], col, &rows, hi);
    for _ in 0..8 {
        // 段尾不在本栏最后一行 → 段落已经结束。
        if hi + 1 != rows.len() {
            return end;
        }
        let Some((next_index, next_col, next_rows)) = next_column(pages, page_index, col, layer)
        else {
            return end;
        };
        if pages[next_index].index.abs_diff(anchor_page) > 1 {
            return end;
        }
        let next_page = &pages[next_index];
        let next_column = &next_page.layout.columns[next_col];
        let Some(next_stats) = column_stats_of_layer(next_page, next_col, &next_rows) else {
            return end;
        };
        // 本栏最后一行**看着像段末行**（行末有句末）→ 这一段在这儿就结束了。
        let page = &pages[page_index];
        if ends_at_paragraph_end(&page.layout, &page.layout.columns[col], &rows) {
            return end;
        }
        // 下一栏首行有缩进 / 是标题 → 新的一段，不接。
        let first = &next_page.layout.lines[next_column.lines[next_rows[0]]];
        if !continues_paragraph(first, &next_page.layout, &next_stats) {
            return end;
        }
        let mut last = 0usize;
        while last + 1 < next_rows.len()
            && !next_stats.breaks_after(&next_page.layout, next_column, &next_rows, last)
        {
            last += 1;
        }
        end = paragraph_end_in_column(next_page, next_col, &next_rows, last);

        page_index = next_index;
        col = next_col;
        rows = next_rows;
        hi = last;
    }
    end
}

/// 本栏内 `row` 这一行的行尾（不含之后的词）。
fn paragraph_end_in_column(page: &RenderedPage, col: usize, rows: &[usize], row_at: usize) -> Pos {
    let column = &page.layout.columns[col];
    Pos {
        page: page.index,
        col,
        row: rows[row_at],
        word: page.layout.lines[column.lines[rows[row_at]]].words.len(),
        ch: 0,
    }
}

/// 本层最后一行**看着像段末行**吗（行末有句末标点）。
///
/// 页边界上没有行距可用，只剩这一行的形状。用“行末有句末”而不是填充率：
/// 右对齐参差的书里正文行也能只填 86%——实测 Lehninger p268 的末行填 0.859，
/// 比本栏 25 分位（0.866）还低一点，填充率在页边界上根本分不出段末行；
/// 而“行末有句末”在那一页给出了正确答案（末行停在 `hydrogen`，没有句读 → 接）。
///
/// 代价（少选方向）：段末行恰好没有句读（公式、列表、`et al.` 断行）时会被当成
/// “接”，也就会多选一页；反过来段中行以句点结尾时会被当成“断”，少选。
fn ends_at_paragraph_end(
    layout: &ueberneon_pdf::layout::Layout,
    column: &ueberneon_pdf::layout::Column,
    rows: &[usize],
) -> bool {
    rows.last()
        .and_then(|row| layout.lines.get(column.lines[*row]))
        .map(ends_with_terminal_stop)
        .unwrap_or(true)
}

/// 跨栏/跨页续接的护栏：**这一行还属于上一段吗**。
///
/// 页边界上没有行距可用，只能看这一行自己。两条判据都是已有的，没有新常数：
///
/// 1. 有缩进（且本栏学得出缩进单位）→ 新段，不接；
/// 2. 尺寸比本页正文大 5% 以上 → 那是章标题，不接（与页眉页脚共用
///    `BODY_SIZE_CEILING`）。
///
/// “上一栏最后一行是不是段末行”由 [`ColumnStats::ends_at_paragraph_end`] 判，
/// 两个方向各自调用——这里只判“接不接得上”。
fn continues_paragraph(
    first: &ueberneon_pdf::layout::Line,
    layout: &ueberneon_pdf::layout::Layout,
    stats: &ColumnStats,
) -> bool {
    if stats.indent_cut.is_finite() && first.left() - stats.body_left > stats.indent_cut {
        return false;
    }
    // 量纲必须与 `body_size` 一致：字号不可信时它是行高中位，拿 `font_size`（报 1.0）
    // 去比会恒假——护栏在 Hatcher 那类书上就不存在了。
    if layout.body_size > 0.0
        && layout.line_size(first) > layout.body_size * ueberneon_pdf::layout::BODY_SIZE_CEILING
    {
        return false;
    }
    true
}

/// 阅读顺序里的上一栏：同页上一栏；没有就上一份已加载页面的最后一栏。
fn previous_column(
    pages: &[RenderedPage],
    page_index: usize,
    col: usize,
    layer: Layer,
) -> Option<(usize, usize, Vec<usize>)> {
    let page = pages.get(page_index)?;
    if col > 0 {
        let rows = page.layout.rows_in_layer(col - 1, layer);
        if rows.is_empty() {
            return None;
        }
        return Some((page_index, col - 1, rows));
    }
    let prev_index = adjacent_index(pages, page_index, -1)?;
    let prev = pages.get(prev_index)?;
    let last_col = prev.layout.columns.len().checked_sub(1)?;
    let rows = prev.layout.rows_in_layer(last_col, layer);
    if rows.is_empty() {
        return None;
    }
    Some((prev_index, last_col, rows))
}

/// 阅读顺序里的下一栏：同页下一栏；没有就下一份已加载页面的第一栏。
///
/// 返回的是**该层在该栏的行序列**（`column.lines` 的下标），调用方拿它算统计量、
/// 走段落。空序列＝这一栏在这一层里没有内容，继续往后找的活交给调用方。
fn next_column(
    pages: &[RenderedPage],
    page_index: usize,
    col: usize,
    layer: Layer,
) -> Option<(usize, usize, Vec<usize>)> {
    let page = pages.get(page_index)?;
    if col + 1 < page.layout.columns.len() {
        let rows = page.layout.rows_in_layer(col + 1, layer);
        if rows.is_empty() {
            return None;
        }
        return Some((page_index, col + 1, rows));
    }
    let next_index = adjacent_index(pages, page_index, 1)?;
    let next_page = pages.get(next_index)?;
    next_page.layout.columns.first()?;
    let rows = next_page.layout.rows_in_layer(0, layer);
    if rows.is_empty() {
        return None;
    }
    Some((next_index, 0, rows))
}

/// 某页某栏在某一层上的统计量。行序列为空时返回 `None`。
fn column_stats_of_layer(page: &RenderedPage, col: usize, rows: &[usize]) -> Option<ColumnStats> {
    if rows.is_empty() {
        return None;
    }
    let column = page.layout.columns.get(col)?;
    Some(ColumnStats::over(&page.layout, column, rows))
}

/// 把锚点所在的**一句话**选出来：向前扩到上一个句末之后，向后扩到句末（含）。
///
/// 走位在本层的**跨页窗口**上做：锚点页 + 相邻页（各 1 页，D7），按阅读顺序拼成一串。
/// 于是“页底的半句话双击”会接到下一页的接续部分——旧世界也是这个口径
/// （`src/ui/components/reader_panel.rs:1890` `sentence_walk`，向前向后各 1 页）。
pub fn sentence_span(pages: &[RenderedPage], pos: Pos, layer: Layer) -> Selection {
    let Some(page_index) = pages.iter().position(|p| p.index == pos.page) else {
        return Selection::new(pos, pos, layer);
    };
    // 拼接窗口：上一页（相邻才接）+ 本页 + 下一页（相邻才接）。
    let mut units: Vec<(Pos, bool)> = Vec::new();
    if let Some(prev) = adjacent_page(pages, page_index, -1) {
        units.extend(layer_units(prev, layer));
    }
    units.extend(layer_units(&pages[page_index], layer));
    if let Some(next) = adjacent_page(pages, page_index, 1) {
        units.extend(layer_units(next, layer));
    }

    let Some(anchor) = units.iter().position(|(p, _)| *p == Pos { ch: 0, ..pos }) else {
        let (start, end) = unit_span(&pages[page_index], pos);
        return Selection::new(start, end, layer);
    };
    let mut lo = anchor;
    while lo > 0 && !units[lo - 1].1 {
        lo -= 1;
    }
    let mut hi = anchor;
    while hi + 1 < units.len() && !units[hi].1 {
        hi += 1;
    }
    // 句末那个标点也算进这一句。
    let start = units[lo].0;
    let end = Pos {
        word: units[hi].0.word + 1,
        ch: 0,
        ..units[hi].0
    };
    Selection::new(start, end, layer)
}

/// 阅读顺序上相邻的那一页的**切片下标**（`delta` 为 ±1）。
///
/// 只有一处校验“真的相邻”：`pages` 是可见范围切片，缺页时按位置取会跨过空档。
/// 句子窗口、段落续接、跨页夹取三处都从这里拿，免得各写一份。
fn adjacent_index(pages: &[RenderedPage], page_index: usize, delta: i64) -> Option<usize> {
    let page = pages.get(page_index)?;
    let target = page.index as i64 + delta;
    if target < 0 {
        return None;
    }
    let target = target as u32;
    let at = pages.iter().position(|p| p.index == target)?;
    (pages[at].index.abs_diff(page.index) == 1).then_some(at)
}

/// 相邻的那一页本身。
fn adjacent_page(pages: &[RenderedPage], page_index: usize, delta: i64) -> Option<&RenderedPage> {
    pages.get(adjacent_index(pages, page_index, delta)?)
}

/// 一页里某层的两端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerEdge {
    /// 阅读顺序上的第一个可选端点。
    First,
    /// 阅读顺序上的最后一个可选端点（行尾）。
    Last,
}

/// 某一页某一层的第一个/最后一个可选端点。
///
/// 用途：跨页上限（±1 页）需要把端点夹到相邻页的对应端。页在该层里没有内容时
/// 返回 `None`，调用方保持原端点。
pub fn layer_edge(page: &RenderedPage, layer: Layer, edge: LayerEdge) -> Option<Pos> {
    let columns: Vec<usize> = (0..page.layout.columns.len())
        .filter(|col| !page.layout.rows_in_layer(*col, layer).is_empty())
        .collect();
    let col = match edge {
        LayerEdge::First => *columns.first()?,
        LayerEdge::Last => *columns.last()?,
    };
    let rows = page.layout.rows_in_layer(col, layer);
    let row = match edge {
        LayerEdge::First => *rows.first()?,
        LayerEdge::Last => *rows.last()?,
    };
    let line = page.layout.line_at(col, row)?;
    Some(Pos {
        page: page.index,
        col,
        row,
        word: match edge {
            LayerEdge::First => 0,
            LayerEdge::Last => line.words.len(),
        },
        ch: 0,
    })
}

/// 这一行有多少个词（"整行选中"的终点）。
pub fn line_word_count(page: &RenderedPage, pos: Pos) -> usize {
    page.layout
        .line_at(pos.col, pos.row)
        .map(|line| line.words.len())
        .unwrap_or(0)
}

/// 段 `[start, end)` 是否整段落在选区内。
fn contains(selection: &Selection, start: Pos, end: Pos) -> bool {
    end > selection.start && start < selection.end
}

/// 选区里的文字。
///
/// 按阅读顺序走：页 → 栏 → 行 → 词。行间怎么接：前一行末与后一行首都是汉字就
/// 直接接，其余补一个空格；**跨栏、跨页一定是换行**——那是真的断了。
/// 段落边界还没接上（P3 才做），所以同一栏内会被拼成一行，粘出去是通顺的。
pub fn selected_text(selection: &Selection, pages: &[RenderedPage]) -> String {
    if selection.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut last_char: Option<char> = None;

    for page in pages {
        if page.index < selection.start.page || page.index > selection.end.page {
            continue;
        }
        for (col, column) in page.layout.columns.iter().enumerate() {
            for (row, line_index) in column.lines.iter().enumerate() {
                // 只走本层：选区从不跨层，别的层的行即使落在两端点之间也不算进来
                // （页脚正好夹在“本页正文末”和“下一页正文首”之间）。
                if page.layout.layer_of_line(*line_index) != selection.layer {
                    continue;
                }
                let Some(line) = page.layout.lines.get(*line_index) else {
                    continue;
                };
                let line_start = Pos {
                    page: page.index,
                    col,
                    row,
                    word: 0,
                    ch: 0,
                };
                let line_end = Pos {
                    page: page.index,
                    col,
                    row,
                    word: line.words.len(),
                    ch: 0,
                };
                if !contains(selection, line_start, line_end) {
                    continue;
                }

                let mut text = String::new();
                // 两个相邻的词之间没有空格词条，就说明它们是被**词间空隙**切开的
                // （`layout` 只在双峰分布的分界处切词），复制时要补一个空格。
                // 这里不写死任何比例：切分本身已经是分布驱动的结论。
                let mut prev_was_word = false;
                for (word, w) in line.words.iter().enumerate() {
                    let w_start = Pos {
                        page: page.index,
                        col,
                        row,
                        word,
                        ch: 0,
                    };
                    let w_end = Pos {
                        page: page.index,
                        col,
                        row,
                        word: word + 1,
                        ch: 0,
                    };
                    if !contains(selection, w_start, w_end) {
                        continue;
                    }
                    // 部分选中（中文选单字）时按字符裁；整词选中时用 `spaced_text`，
                    // 把 OCR 文本层缺失的空格按字符间隙补回来。
                    let from = if w_start >= selection.start {
                        0
                    } else {
                        selection.start.ch
                    };
                    let to = if w_end <= selection.end {
                        w.text.chars().count()
                    } else {
                        selection.end.ch
                    };
                    if prev_was_word && w.is_word() && !text.ends_with(' ') {
                        text.push(' ');
                    }
                    if from == 0 && to >= w.text.chars().count() {
                        text.push_str(&w.spaced_text());
                    } else {
                        text.extend(w.text.chars().skip(from).take(to.saturating_sub(from)));
                    }
                    prev_was_word = w.is_word();
                }
                let text = text.trim_end();
                if text.trim().is_empty() {
                    continue;
                }

                if !out.is_empty() {
                    let first = text.chars().find(|c| !c.is_whitespace());
                    let joined =
                        matches!((last_char, first), (Some(a), Some(b)) if is_cjk(a) && is_cjk(b));
                    if !joined && !out.ends_with('\n') {
                        out.push(' ');
                    }
                }
                out.push_str(text);
                last_char = text.chars().rev().find(|c| !c.is_whitespace());
            }
            // 一栏走完就是一次真实的断（视觉上翻到下栏/下一页）。
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
                last_char = None;
            }
        }
    }
    out.trim().to_string()
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}' | '\u{f900}'..='\u{faff}')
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
    if selection.is_empty() || page.index < selection.start.page || page.index > selection.end.page
    {
        return Vec::new();
    }
    let scale = page.scale.max(0.0) as f64;
    let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();

    for (col, column) in page.layout.columns.iter().enumerate() {
        for (row, line_index) in column.lines.iter().enumerate() {
            if page.layout.layer_of_line(*line_index) != selection.layer {
                continue;
            }
            let Some(line) = page.layout.lines.get(*line_index) else {
                continue;
            };
            let line_start = Pos {
                page: page.index,
                col,
                row,
                word: 0,
                ch: 0,
            };
            let line_end = Pos {
                page: page.index,
                col,
                row,
                word: line.words.len(),
                ch: 0,
            };
            if !contains(selection, line_start, line_end) {
                continue;
            }

            // 一行的矩形 = 选中部分的横向并集。中文只选中一个词的一部分时，
            // 靠词内的字符盒把矩形收窄到那个字（不然会整词发亮）。
            let mut left = f64::INFINITY;
            let mut right = f64::NEG_INFINITY;
            for (word, w) in line.words.iter().enumerate() {
                let w_start = Pos {
                    page: page.index,
                    col,
                    row,
                    word,
                    ch: 0,
                };
                let w_end = Pos {
                    page: page.index,
                    col,
                    row,
                    word: word + 1,
                    ch: 0,
                };
                if !contains(selection, w_start, w_end) {
                    continue;
                }
                let total = w.text.chars().count();
                let from = if w_start >= selection.start {
                    0
                } else {
                    selection.start.ch.min(total)
                };
                let to = if w_end <= selection.end {
                    total
                } else {
                    selection.end.ch.min(total)
                };
                let (lo, hi) = w.span_x(from, to);
                left = left.min(lo);
                right = right.max(hi);
            }
            if !left.is_finite() || right <= left {
                continue;
            }
            rects.push((
                (left * scale) as f32,
                (line.top * scale) as f32,
                ((right - left) * scale) as f32,
                (line.height() * scale) as f32,
            ));
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    /// 样张路径。多个测试模块都要，所以放在这里供 `super::tests::sample_path()` 用。
    pub(super) fn sample_path() -> std::path::PathBuf {
        std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sample-cjk.pdf"
        ))
    }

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

        // 渲染侧落点：同一份缓存必须变成可用的排版几何（页内 pt）。
        let layout = ocr_page_layout(&root, "mat-cache", &source, 3, EMPTY_RASTER, 612.0, 792.0)
            .expect("缓存命中应产出排版几何");
        let words: Vec<&str> = layout
            .lines
            .iter()
            .flat_map(|l| l.words.iter())
            .map(|w| w.text.as_str())
            .collect();
        assert_eq!(
            words.join(""),
            "AB",
            "OCR 页要走同一条分行断词管线，实得 {words:?}"
        );
        // 归一化 x=0.10 的一栏，换算到 612pt 的页上就是 61.2pt。
        let first = layout.lines[0].words[0].left;
        assert!(
            (first - 0.10 * 612.0).abs() < 1.0,
            "坐标要换算到 pt，实得 {first}"
        );

        // 没有缓存的页：返回 None（不 panic、不静默编造）。
        assert!(ocr_page(&root, "mat-cache", &source, 4, EMPTY_RASTER, 612.0, 792.0).is_none());
        assert!(
            ocr_page_layout(&root, "mat-cache", &source, 4, EMPTY_RASTER, 612.0, 792.0).is_none()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 选区与命中：全部用合成的 `Layout`，不依赖真 PDF。
#[cfg(test)]
mod selection_tests {
    use super::*;
    use std::sync::Arc;

    /// 造一份"页内 pt"的排版：每行 12pt、每字符 8pt、词间 4pt。
    fn layout_of(lines: &[&str], page_w: f64, page_h: f64) -> ueberneon_pdf::layout::Layout {
        let mut chars = Vec::new();
        for (row, text) in lines.iter().enumerate() {
            let top_pt = 100.0 + row as f64 * 12.0;
            let mut x = 40.0;
            for ch in text.chars() {
                let w = if ch == ' ' { 4.0 } else { 8.0 };
                chars.push(ueberneon_pdf::TextChar {
                    ch,
                    left: x,
                    right: x + w,
                    top: page_h - top_pt,
                    bottom: page_h - top_pt - 10.0,
                    font_size: 10.0,
                });
                x += w;
            }
        }
        ueberneon_pdf::layout::page_layout(&chars, page_w, page_h)
    }

    /// 一页：正文若干行（字号 10）+ 一行页脚（字号 8，孤立在下方）。
    ///
    /// 页脚进的是**小字层**——这是分层要挡住的典型情况：它在阅读顺序里紧跟在
    /// 本页正文之后，跨页选区的两端点之间必然夹着它。
    fn page_with_footer(index: u32, lines: &[&str], footer: &str, page_h: f64) -> RenderedPage {
        let mut chars = Vec::new();
        for (row, text) in lines.iter().enumerate() {
            let top_pt = 100.0 + row as f64 * 12.0;
            let mut x = 40.0;
            for ch in text.chars() {
                let w = if ch == ' ' { 4.0 } else { 8.0 };
                chars.push(ueberneon_pdf::TextChar {
                    ch,
                    left: x,
                    right: x + w,
                    top: page_h - top_pt,
                    bottom: page_h - top_pt - 10.0,
                    font_size: 10.0,
                });
                x += w;
            }
        }
        let mut x = 200.0;
        for ch in footer.chars() {
            let w = if ch == ' ' { 3.0 } else { 6.0 };
            chars.push(ueberneon_pdf::TextChar {
                ch,
                left: x,
                right: x + w,
                top: page_h - 300.0,
                bottom: page_h - 300.0 - 8.0,
                font_size: 8.0,
            });
            x += w;
        }
        RenderedPage {
            index,
            image: render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
            width: 612.0,
            height: page_h as f32,
            layout: Arc::new(ueberneon_pdf::layout::page_layout(&chars, 612.0, page_h)),
            scale: 1.0,
        }
    }

    /// 选区只走本层：页脚（小字层）夹在“本页正文末 → 下一页正文首”之间也不进来。
    #[test]
    fn a_selection_skips_rows_of_other_layers() {
        let pages = vec![
            page_with_footer(0, &["alpha beta", "gamma delta"], "page 9", 792.0),
            page(1, &["epsilon zeta"]),
        ];
        let footer_line = pages[0].layout.lines.len() - 1;
        assert_eq!(
            pages[0].layout.layer_of_line(footer_line),
            Layer::Small,
            "前提：页脚要落在小字层"
        );

        let sel = Selection::new(
            Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 0,
                ch: 0,
            },
            Pos {
                page: 1,
                col: 0,
                row: 0,
                word: 1,
                ch: 0,
            },
            Layer::Body,
        );
        let text = selected_text(&sel, &pages);
        assert!(text.contains("alpha"), "正文该进选区：{text:?}");
        assert!(text.contains("epsilon"), "下一页正文该进选区：{text:?}");
        assert!(!text.contains("page 9"), "页脚不该进选区：{text:?}");

        // 高亮同理：页脚那一行的 y 不该出现在本页的矩形里。
        let footer_top = pages[0].layout.lines[footer_line].top as f32;
        let rects = selection_rects(&pages[0], &sel);
        assert!(!rects.is_empty(), "本页正文要有高亮");
        assert!(
            rects.iter().all(|(_, y, _, _)| *y < footer_top - 1.0),
            "页脚不该被高亮：{rects:?}，页脚 y={footer_top}"
        );

        // 反过来：选区属于小字层时，页脚本身要能选中（它不是一个"选不中的洞"）。
        let footer_sel = Selection::new(
            Pos {
                page: 0,
                col: 0,
                row: footer_line,
                word: 0,
                ch: 0,
            },
            Pos {
                page: 0,
                col: 0,
                row: footer_line,
                word: pages[0].layout.lines[footer_line].words.len(),
                ch: 0,
            },
            Layer::Small,
        );
        assert_eq!(selected_text(&footer_sel, &pages).trim(), "page 9");
        assert!(
            !selection_rects(&pages[0], &footer_sel).is_empty(),
            "页脚能有高亮"
        );
    }

    fn page(index: u32, lines: &[&str]) -> RenderedPage {
        RenderedPage {
            index,
            image: render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1 位图"),
            width: 612.0,
            height: 792.0,
            layout: Arc::new(layout_of(lines, 612.0, 792.0)),
            scale: 1.0,
        }
    }

    /// 点在第 2 行的第 2 个词上：命中的是那个词，不是"最近的字形"。
    #[test]
    fn hit_test_lands_on_the_word_under_the_pointer() {
        let page = page(0, &["hello world", "second line here"]);
        // 第 2 行 y=112..122，词 "line" 从 x=40+8*7=96 起。
        let hit = hit_test(&page, 100.0, 116.0).expect("该命中第 2 行");
        assert_eq!(hit.row, 0.max(1), "第 2 行（栏内第 1 行）");
        let line = &page.layout.lines[page.layout.columns[hit.col].lines[hit.row]];
        assert_eq!(line.words[hit.word].text, "line");
    }

    /// 点在页面上方的空白里：返回 None，调用方据此清选区。
    ///
    /// 旧实现有"全页最近字形"的兜底，这里会命中某一行并开始选——
    /// 那正是"点空白乱选"的来源。
    #[test]
    fn hit_test_returns_none_on_blank_page_area() {
        let page = page(0, &["hello world"]);
        assert!(hit_test(&page, 300.0, 20.0).is_none(), "页顶空白不该命中");
    }

    /// 选中一个词 → 文本就是这个词；矩形只有一行。
    #[test]
    fn selecting_one_word_yields_that_word() {
        let page = page(0, &["hello world"]);
        let hit = hit_test(&page, 100.0, 105.0).expect("命中 world");
        let (start, end) = unit_span(&page, hit);
        let sel = Selection::new(start, end, Layer::Body);
        assert_eq!(selected_text(&sel, std::slice::from_ref(&page)), "world");
        assert_eq!(selection_rects(&page, &sel).len(), 1);
    }

    /// 跨行选择：行间中文不加空格、英文补一个空格。
    #[test]
    fn lines_join_with_a_space_for_latin_and_none_for_cjk() {
        let latin = page(0, &["hello world", "again"]);
        let sel = Selection {
            layer: Layer::Body,
            start: Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 0,
                ch: 0,
            },
            end: Pos {
                page: 0,
                col: 0,
                row: 1,
                word: 1,
                ch: 0,
            },
        };
        assert_eq!(
            selected_text(&sel, std::slice::from_ref(&latin)),
            "hello world again"
        );

        let cjk = page(0, &["第一行文字", "第二行文字"]);
        let sel = Selection {
            layer: Layer::Body,
            start: Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 0,
                ch: 0,
            },
            end: Pos {
                page: 0,
                col: 0,
                row: 1,
                word: 1,
                ch: 0,
            },
        };
        assert_eq!(
            selected_text(&sel, std::slice::from_ref(&cjk)),
            "第一行文字第二行文字"
        );
    }

    /// 跨页选择：两页之间一定是换行。
    #[test]
    fn selection_spans_pages_with_a_newline() {
        let pages = [page(0, &["first page"]), page(1, &["second page"])];
        // "second page" = ["second", " ", "page"] 三个词，end 要取到行末。
        let last = pages[1].layout.lines[0].words.len();
        let sel = Selection {
            layer: Layer::Body,
            start: Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 0,
                ch: 0,
            },
            end: Pos {
                page: 1,
                col: 0,
                row: 0,
                word: last,
                ch: 0,
            },
        };
        let text = selected_text(&sel, &pages);
        assert_eq!(text, "first page\nsecond page");
    }

    /// 空选区既没文字也没矩形。
    #[test]
    fn empty_selection_has_no_text_or_rects() {
        let page = page(0, &["hello"]);
        let sel = Selection {
            layer: Layer::Body,
            start: Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 0,
                ch: 0,
            },
            end: Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 0,
                ch: 0,
            },
        };
        assert!(sel.is_empty());
        assert!(selected_text(&sel, std::slice::from_ref(&page)).is_empty());
        assert!(selection_rects(&page, &sel).is_empty());
    }

    /// 选区只覆盖被选中的那部分，不会把整行都点亮。
    #[test]
    fn rects_only_cover_the_selected_part() {
        let page = page(0, &["hello world"]);
        let hit = hit_test(&page, 100.0, 105.0).expect("命中 world");
        let (start, end) = unit_span(&page, hit);
        let rects = selection_rects(&page, &Selection::new(start, end, Layer::Body));
        assert_eq!(rects.len(), 1);
        let (x, _, w, _) = rects[0];
        assert!(x > 40.0, "highlights should start after 'hello', got x={x}");
        assert!(w < 60.0, "should not cover the whole line, got w={w}");
    }

    /// 点在标点上：吸附到旁边的**词**，别把那个标点当词选上。
    #[test]
    fn hit_test_on_punctuation_snaps_to_the_word_not_the_mark() {
        let page = page(0, &["one:"]);
        // "one" 占 x 40..64，":" 占 64..72。点在冒号上。
        let hit = hit_test(&page, 68.0, 105.0).expect("该命中这一行");
        let line = &page.layout.lines[page.layout.columns[hit.col].lines[hit.row]];
        assert_eq!(
            line.words[hit.word].text, "one",
            "点在冒号上要回到词 one，实得 {:?}",
            line.words[hit.word].text
        );
    }

    /// 中文单击选**一个字**：按词选会吞掉一整句。
    #[test]
    fn a_single_click_on_cjk_selects_one_character() {
        let page = page(0, &["这是一句话"]);
        // 第二个字 x 48..56。
        let hit = hit_test(&page, 50.0, 105.0).expect("命中");
        let (start, end) = unit_span(&page, hit);
        assert_eq!(
            selected_text(
                &Selection::new(start, end, Layer::Body),
                std::slice::from_ref(&page)
            ),
            "是",
            "中文最小单位是字"
        );
    }

    /// 拉丁文单击仍然选整词（不切半个词）。
    #[test]
    fn a_single_click_on_latin_selects_the_whole_word() {
        let page = page(0, &["hello world"]);
        let hit = hit_test(&page, 60.0, 105.0).expect("命中 hello");
        let (start, end) = unit_span(&page, hit);
        assert_eq!(
            selected_text(
                &Selection::new(start, end, Layer::Body),
                std::slice::from_ref(&page)
            ),
            "hello"
        );
    }

    /// 双击选句：句末标点跟着，下一句不进来。
    #[test]
    fn a_double_click_selects_one_sentence() {
        let page = page(0, &["First one. Second two."]);
        let hit = hit_test(&page, 45.0, 105.0).expect("命中 First");
        let text = selected_text(
            &sentence_span(std::slice::from_ref(&page), hit, Layer::Body),
            std::slice::from_ref(&page),
        );
        assert_eq!(text, "First one.", "第一句；实得 {text:?}");

        // 点第二句：只拿第二句。
        let hit = hit_test(&page, 200.0, 105.0).expect("命中 Second");
        let text = selected_text(
            &sentence_span(std::slice::from_ref(&page), hit, Layer::Body),
            std::slice::from_ref(&page),
        );
        assert_eq!(text, "Second two.");
    }

    /// 中文双击：句子在中式标点处断开。
    #[test]
    fn a_double_click_on_cjk_breaks_at_the_full_stop() {
        const PATHLESS: &str = "这是第一句。这是第二句。";
        let chars: Vec<ueberneon_pdf::TextChar> = PATHLESS
            .chars()
            .enumerate()
            .map(|(i, ch)| ueberneon_pdf::TextChar {
                ch,
                left: 40.0 + i as f64 * 10.0,
                right: 50.0 + i as f64 * 10.0,
                top: 692.0,
                bottom: 682.0,
                font_size: 10.0,
            })
            .collect();
        let page = RenderedPage {
            index: 0,
            image: render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1"),
            width: 612.0,
            height: 792.0,
            layout: Arc::new(ueberneon_pdf::layout::page_layout(&chars, 612.0, 792.0)),
            scale: 1.0,
        };
        let hit = hit_test(&page, 50.0, 105.0).expect("命中第一句");
        let text = selected_text(
            &sentence_span(std::slice::from_ref(&page), hit, Layer::Body),
            std::slice::from_ref(&page),
        );
        assert_eq!(text, "这是第一句。", "中文句读也要断；实得 {text:?}");
    }

    /// 句的走位跨行也成立：一句话被折成两行时，双击仍然拿到整句。
    #[test]
    fn a_sentence_continues_across_lines() {
        let page = page(0, &["First part of a", "sentence. Next one."]);
        let hit = hit_test(&page, 45.0, 105.0).expect("命中 First");
        let text = selected_text(
            &sentence_span(std::slice::from_ref(&page), hit, Layer::Body),
            std::slice::from_ref(&page),
        );
        assert_eq!(text, "First part of a sentence.");
    }

    /// 双击不许跨段：段距 24pt 与行距 12pt 在样张里交替出现，
    /// 双击右栏冒号那一行，句子必须停在段落断处。
    #[test]
    fn a_double_click_does_not_cross_a_paragraph_gap() {
        let path = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sample-two-column.pdf"
        ));
        let doc = ueberneon_pdf::open(&path).expect("打开双栏样张");
        let page = render_page(&doc, 0, 1.0).expect("渲染");

        // 右栏中段（y≈205pt）。段距 24 与行距 12 交替，句必须停在段界。
        let hit = hit_test(&page, 350.0, 205.0).expect("命中右栏某一段");
        let text = selected_text(
            &sentence_span(std::slice::from_ref(&page), hit, Layer::Body),
            std::slice::from_ref(&page),
        );
        assert!(
            !text.contains("no indent, so it is the same one"),
            "不该跨段吞掉上一段，实得 {text:?}"
        );
        assert!(
            !text.contains("This footnote"),
            "也不该吞到页脚，实得 {text:?}"
        );
        // 一页里最多就是一段，不会整栏通吃。
        assert!(text.len() < 400, "句子太长，跨段了：{text:?}");
    }

    /// 双栏样张里"冒号那一行 + 缩进的 Delta"是**只有缩进**的段界：
    /// 上一行以冒号结尾（不是句末标点），段距也没有，只能靠"缩进 + 段末行短"断开。
    #[test]
    fn the_colon_line_does_not_swallow_the_next_paragraph() {
        let path = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sample-two-column.pdf"
        ));
        let doc = ueberneon_pdf::open(&path).expect("打开双栏样张");
        let page = render_page(&doc, 0, 1.0).expect("渲染");

        // 按文本找那一行，别猜坐标（行距/段距改一次坐标就漂）。
        let (col, row) = page
            .layout
            .columns
            .iter()
            .enumerate()
            .find_map(|(ci, column)| {
                column.lines.iter().enumerate().find_map(|(row, i)| {
                    page.layout.lines[*i]
                        .text()
                        .contains("no indent, so it is the same one")
                        .then_some((ci, row))
                })
            })
            .expect("右栏该有那一行");
        let line_index = page.layout.columns[col].lines[row];
        let line = &page.layout.lines[line_index];
        let hit = hit_test(
            &page,
            ((line.left() + line.right()) / 2.0) as f32,
            ((line.top + line.bottom) / 2.0) as f32,
        )
        .expect("命中冒号那一行");
        let text = selected_text(
            &sentence_span(std::slice::from_ref(&page), hit, Layer::Body),
            std::slice::from_ref(&page),
        );
        assert!(
            !text.contains("Delta starts"),
            "冒号行不该把 Delta 那一段吞进来，实得 {text:?}"
        );
    }

    /// 高亮与文本要**同一段范围**：最左边那条矩形必须从第一个选中词开始。
    #[test]
    fn highlight_starts_where_the_selected_text_starts() {
        let path = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sample-two-column.pdf"
        ));
        let doc = ueberneon_pdf::open(&path).expect("打开双栏样张");
        let page = render_page(&doc, 0, 1.0).expect("渲染");

        let hit = hit_test(&page, 350.0, 205.0).expect("命中 Delta 那一段");
        let sel = sentence_span(std::slice::from_ref(&page), hit, Layer::Body);
        let text = selected_text(&sel, std::slice::from_ref(&page));
        let first_word = text
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
        assert!(!first_word.is_empty());

        // 选区起点那个词的左缘，以及起始行在页面上的 y。
        let start_line_index = page.layout.columns[sel.start.col].lines[sel.start.row];
        let start_line = &page.layout.lines[start_line_index];
        let expected_left = start_line.words[sel.start.word].left as f32;
        let expected_top = start_line.top as f32;

        // 只看**起始行那一条**矩形：后面每一行都从栏左缘起（首行缩进只有第一行有），
        // 拿"所有矩形的最小左缘"去比会把它们误当越界。
        let rects = selection_rects(&page, &sel);
        let start_rect = rects
            .iter()
            .find(|(_, y, _, _)| (y - expected_top).abs() < 0.5)
            .unwrap_or_else(|| panic!("没有起始行的矩形，rects={rects:?}"));
        assert!(
            (start_rect.0 - expected_left).abs() < 1.0,
            "起始行高亮左缘 {} 与首个词左缘 {expected_left} 不一致（文本从 {first_word:?} 起）",
            start_rect.0
        );
    }

    /// 两个词之间没有空格字形时，复制也要把空格补回来。
    #[test]
    fn missing_space_between_tokens_is_rebuilt() {
        // "Water" 与 "molecules" 之间空出 3.4pt（一个空格），字间 0.5pt。
        // 行内间隙是双峰（0.5 vs 3.4），`layout` 会在这里切词；复制时补空格。
        let mut chars = Vec::new();
        let mut x = 40.0;
        for (i, ch) in "Watermolecules".chars().enumerate() {
            if i == 5 {
                x += 3.4;
            }
            chars.push(ueberneon_pdf::TextChar {
                ch,
                left: x,
                right: x + 5.0,
                top: 692.0,
                bottom: 682.0,
                font_size: 10.0,
            });
            x += 5.5;
        }
        let page = RenderedPage {
            index: 0,
            image: render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1"),
            width: 612.0,
            height: 792.0,
            layout: Arc::new(ueberneon_pdf::layout::page_layout(&chars, 612.0, 792.0)),
            scale: 1.0,
        };
        let hit = hit_test(&page, 42.0, 105.0).expect("命中");
        let words = line_word_count(&page, hit);
        let sel = Selection {
            layer: Layer::Body,
            start: Pos {
                word: 0,
                ch: 0,
                ..hit
            },
            end: Pos {
                word: words,
                ch: 0,
                ..hit
            },
        };
        let text = selected_text(&sel, std::slice::from_ref(&page));
        assert_eq!(text, "Water molecules", "缺空格要补回来，实得 {text:?}");
    }

    /// 三击 = 整段：从段首到段尾，不带上一段/下一段。
    ///
    /// 样张的段距是 24pt（行距 12），段距证据清楚，所以 `paragraph_span` 可用。
    #[test]
    fn a_triple_click_selects_the_whole_paragraph() {
        let path = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sample-two-column.pdf"
        ));
        let doc = ueberneon_pdf::open(&path).expect("打开双栏样张");
        let page = render_page(&doc, 0, 1.0).expect("渲染");
        let pages = std::slice::from_ref(&page);

        // 左栏第一段（Alpha）第一行在 y≈95。
        let hit = hit_test(&page, 100.0, 95.0).expect("命中 Alpha 段");
        let sel = paragraph_span(pages, hit, Layer::Body).expect("段距证据该成立");
        let text = selected_text(&sel, pages);
        assert!(text.starts_with("Alpha begins"), "该从段首起：{text:?}");
        assert!(!text.contains("Beta starts"), "不该带上下一段：{text:?}");
        // 一段多行：矩形至少两条。
        assert!(selection_rects(&page, &sel).len() >= 2, "整段应该跨多行");
    }

    /// D9：**没有段落证据 ≠ 不给选段**。
    ///
    /// “本栏一个断点都没有”的真实含义是“整栏就是一段”——典型形状是只装着上一段
    /// 后半截的续页（行距处处相同、没有段距、也没有缩进）。这时三击应当给整栏
    /// （再按 ±1 页向两端接），而不是退化成选句——旧行为正是后者，导致三击比
    /// 双击还小。
    #[test]
    fn a_column_without_paragraph_evidence_yields_the_whole_column() {
        let mut chars = Vec::new();
        // 12 行“公式”：行距在 9 与 13 之间抖动，行末没有标点，缩进零星。
        for row in 0..12 {
            let top = 100.0 + row as f64 * if row % 2 == 0 { 9.0 } else { 13.0 };
            for (i, ch) in "x=1".chars().enumerate() {
                chars.push(ueberneon_pdf::TextChar {
                    ch,
                    left: 40.0 + i as f64 * 8.0,
                    right: 48.0 + i as f64 * 8.0,
                    top: 792.0 - top,
                    bottom: 782.0 - top,
                    font_size: 10.0,
                });
            }
        }
        let page = RenderedPage {
            index: 0,
            image: render_image_from_bgra(1, 1, vec![255; 4]).expect("1×1"),
            width: 612.0,
            height: 792.0,
            layout: Arc::new(ueberneon_pdf::layout::page_layout(&chars, 612.0, 792.0)),
            scale: 1.0,
        };
        let rows = page.layout.rows_in_layer(0, Layer::Body);
        assert!(rows.len() >= 10, "样张要有足够多行：{}", rows.len());
        let hit = hit_test(&page, 45.0, 105.0).expect("命中");
        let sel = paragraph_span(std::slice::from_ref(&page), hit, Layer::Body)
            .expect("没有证据也要给整栏，不再弃权");
        assert_eq!(sel.start.row, rows[0], "从一个断点都没有的栏首开始");
        assert_eq!(sel.end.row, *rows.last().expect("非空"), "到栏尾结束");

        // 句仍然能选：三击之外的手势不受影响。
        assert!(!sentence_span(std::slice::from_ref(&page), hit, Layer::Body).is_empty());
    }

    /// 点 `Pos` 的序就是阅读顺序：栏 → 行 → 词。    /// 点 `Pos` 的序就是阅读顺序：栏 → 行 → 词。
    #[test]
    fn pos_order_is_reading_order() {
        let a = Pos {
            page: 0,
            col: 0,
            row: 2,
            word: 0,
            ch: 0,
        };
        let b = Pos {
            page: 0,
            col: 0,
            row: 3,
            word: 0,
            ch: 0,
        };
        let c = Pos {
            page: 0,
            col: 1,
            row: 0,
            word: 0,
            ch: 0,
        };
        assert!(a < b && b < c);
    }

    /// 真页面上选一段：文本非空、矩形非空。
    #[test]
    fn selecting_real_page_yields_text() {
        let doc = ueberneon_pdf::open(&super::tests::sample_path()).expect("open fixture");
        let page = render_page(&doc, 0, 1.5).expect("render");
        assert!(page_has_text(&page), "样张该有文本层");
        let last_col = page.layout.columns.len() - 1;
        let last_row = page.layout.columns[last_col].lines.len() - 1;
        let last_word = line_word_count(
            &page,
            Pos {
                page: 0,
                col: last_col,
                row: last_row,
                word: 0,
                ch: 0,
            },
        );
        let sel = Selection {
            layer: Layer::Body,
            start: Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 0,
                ch: 0,
            },
            end: Pos {
                page: 0,
                col: last_col,
                row: last_row,
                word: last_word,
                ch: 0,
            },
        };
        let text = selected_text(&sel, std::slice::from_ref(&page));
        assert!(!text.trim().is_empty(), "selection produced no text");
        assert!(!selection_rects(&page, &sel).is_empty());
    }

    /// 双栏样张：点左栏拿到左栏那一行，点右栏拿到右栏那一行，互不串。
    ///
    /// 这条是用户报的"选中不准"的正面回归：旧的命中测试最后一级是"全页最近
    /// 字形"，双栏页上点左栏可能落到右栏；旧的选区是按字符下标的一维区间，
    /// 双栏拖选会横着穿过两栏。
    #[test]
    fn a_two_column_page_selects_within_the_clicked_column() {
        let path = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/sample-two-column.pdf"
        ));
        let doc = ueberneon_pdf::open(&path).expect("打开双栏样张");
        let page = render_page(&doc, 0, 1.0).expect("渲染");

        // 版面上正文第一行在 y≈92pt（页高 792，正文顶 700）。左栏 54..296，右栏 316..558。
        let left = hit_test(&page, 100.0, 95.0).expect("命中左栏第一行");
        let right = hit_test(&page, 350.0, 95.0).expect("命中右栏第一行");
        assert_ne!(left.col, right.col, "两栏应是不同的栏");

        let select_line = |hit: Pos| {
            let words = line_word_count(&page, hit);
            Selection {
                layer: Layer::Body,
                start: Pos {
                    word: 0,
                    ch: 0,
                    ..hit
                },
                end: Pos {
                    word: words,
                    ch: 0,
                    ..hit
                },
            }
        };
        let left_text = selected_text(&select_line(left), std::slice::from_ref(&page));
        let right_text = selected_text(&select_line(right), std::slice::from_ref(&page));
        assert!(
            left_text.starts_with("Alpha begins"),
            "左栏第一行，实得 {left_text:?}"
        );
        assert!(
            right_text.starts_with("all, so the first line"),
            "右栏第一行，实得 {right_text:?}"
        );

        // 高亮矩形也不能跨过栏缝：左栏那一行的右缘必须小于右栏左缘。
        let rects = selection_rects(&page, &select_line(left));
        assert!(!rects.is_empty());
        let right_edge = rects.iter().map(|r| r.0 + r.2).fold(0.0_f32, f32::max);
        assert!(right_edge <= 300.0, "左栏高亮越界到 {right_edge}");
    }

    /// 截图裁切用的包围盒必须落在页面内。
    #[test]
    fn selection_bounds_stay_inside_the_page() {
        let page = page(0, &["hello world"]);
        let hit = hit_test(&page, 100.0, 105.0).expect("命中");
        let (start, end) = unit_span(&page, hit);
        let (x, y, w, h) =
            selection_bounds(&page, &Selection::new(start, end, Layer::Body)).expect("有包围盒");
        assert!(x >= 0.0 && y >= 0.0);
        assert!(x + w <= page.width && y + h <= page.height);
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

/// 扫描页的排版几何：OCR 的归一化字符盒 → 页内 pt 的 `Layout`。
///
/// 缓存优先；拿不到（没模型 / 没缓存 / 识别失败）返回 `None`——页面照常渲染，
/// 只是没有选区，**不要在这里向上报错**。
///
/// OCR 的框是归一化坐标（0..1，原点左上），这里一次性换算成 pt 再交给
/// `layout`。于是 OCR 页与文本层页走**同一条**分行/断词/分栏管线，选段、
/// 选句、复制的行为也就一致（用户拍的口径：扫描页同样给选段）。
pub fn ocr_page_layout(
    workspace_root: &str,
    material_id: &str,
    source: &std::path::Path,
    page_no: u32,
    raster: Raster<'_>,
    page_w_pt: f32,
    page_h_pt: f32,
) -> Option<Arc<ueberneon_pdf::layout::Layout>> {
    let ocr = ocr_page(
        workspace_root,
        material_id,
        source,
        page_no,
        raster,
        page_w_pt,
        page_h_pt,
    )?;
    if ocr.chars.is_empty() {
        return None;
    }
    let (w, h) = (page_w_pt as f64, page_h_pt as f64);
    let chars: Vec<ueberneon_pdf::TextChar> = ocr
        .chars
        .iter()
        .map(|c| ueberneon_pdf::TextChar {
            ch: c.ch,
            left: c.x * w,
            right: (c.x + c.w) * w,
            // 归一化坐标原点左上、y 向下；PDF 用户空间 y 向上，要翻回来。
            top: (1.0 - c.y) * h,
            bottom: (1.0 - c.y - c.h) * h,
            font_size: c.h * h,
        })
        .collect();
    Some(Arc::new(ueberneon_pdf::layout::page_layout(&chars, w, h)))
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

    /// 一位图 + 一个词的假页：位图比显示尺寸小（宽页降采样 / 低清档）。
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
            // 版式是 pt、这里让 1pt = 1 显示像素；光栅比显示小的事实由 width 体现。
            scale: 1.0,
            width: display,
            height: display / raster_w as f32 * raster_h as f32,
            layout: Arc::new(ueberneon_pdf::layout::page_layout(
                &[ueberneon_pdf::TextChar {
                    ch: '=',
                    left: 16.0,
                    right: 24.0,
                    top: 40.0,
                    bottom: 32.0,
                    font_size: 8.0,
                }],
                60.0,
                60.0,
            )),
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
            layer: Layer::Body,
            start: Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 0,
                ch: 0,
            },
            end: Pos {
                page: 0,
                col: 0,
                row: 0,
                word: 1,
                ch: 0,
            },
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
        assert_eq!(
            again.layout.lines.len(),
            page.layout.lines.len(),
            "排版几何也要一起命中"
        );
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

/// 段落切分的**自洽指标**：不需要人工标注，只问"像不像人排的版"、
/// "两路独立证据是否互相支持"、"复制出来的文本首尾像不像完整的一句话"。
///
/// 跑法（语料不进 git，所以用环境变量指过去）：
///
/// ```bash
/// PKOS_LAYOUT_CORPUS=~/.ueberneon/test-corpus/text \
///   cargo test -p ueberneon-desktop --bins paragraph_metrics -- --nocapture
/// ```
#[cfg(test)]
mod paragraph_metrics {
    use super::*;

    fn corpus_dirs() -> Vec<std::path::PathBuf> {
        let Ok(raw) = std::env::var("PKOS_LAYOUT_CORPUS") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in raw.split(':') {
            let path = std::path::PathBuf::from(entry);
            if path.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&path) {
                    for e in entries.flatten() {
                        let p = e.path();
                        if p.extension().is_some_and(|x| x == "pdf") {
                            out.push(p);
                        }
                    }
                }
            } else if path.exists() {
                out.push(path);
            }
        }
        out.sort();
        out
    }

    /// 段末标点；先剥掉闭合引号/括号——`…(proof.)”` 这种行末是 `”` 不是句号。
    fn ends_sentence(line: &ueberneon_pdf::layout::Line) -> bool {
        let text: String = line.text();
        let trimmed = text.trim_end_matches(|c: char| {
            matches!(
                c,
                '”' | '’' | '"' | '\'' | ')' | ']' | '）' | '】' | '」' | '』' | '》' | ' '
            )
        });
        trimmed.chars().last().is_some_and(|c| {
            matches!(
                c,
                '.' | '。' | '!' | '！' | '?' | '？' | ':' | '：' | ';' | '；'
            )
        })
    }

    /// 一页一栏的段落实测：段数、段长、以及**这套切分有没有自洽的证据**。
    ///
    /// 关键不是"和另一路信号一致"——段距与缩进是两种排版风格，同一本书通常只用
    /// 一种，两者本该互补而不是重合。要问的是：切出来的边界处，本栏自己的统计量
    /// 有没有出现"明显不同"？没有，就说明这套切分缺乏证据。
    struct Acc {
        paragraphs: usize,
        lengths: Vec<f64>,
        single_line: usize,
        ends_sentence: usize,
        lower_start: usize,
        first_line_indents: Vec<f64>,
        other_line_indents: Vec<f64>,
        boundary_pitches: Vec<f64>,
        inside_pitches: Vec<f64>,
    }

    impl Acc {
        fn new() -> Self {
            Self {
                paragraphs: 0,
                lengths: Vec::new(),
                single_line: 0,
                ends_sentence: 0,
                lower_start: 0,
                first_line_indents: Vec::new(),
                other_line_indents: Vec::new(),
                boundary_pitches: Vec::new(),
                inside_pitches: Vec::new(),
            }
        }
    }

    fn collect(
        acc: &mut Acc,
        layout: &ueberneon_pdf::layout::Layout,
        column: &ueberneon_pdf::layout::Column,
    ) {
        let rows: Vec<usize> = (0..column.lines.len()).collect();
        let stats = ColumnStats::over(layout, column, &rows);
        if std::env::var_os("PKOS_PARA_DEBUG").is_some() {
            eprintln!(
                "[col] rows={} pitch_cut={:.2} indent_cut={:.1} credible={} body_left={:.1}",
                column.lines.len(),
                stats.pitch_cut,
                stats.indent_cut,
                stats.indent_credible,
                stats.body_left
            );
        }
        let row_count = rows.len();
        if row_count == 0 {
            return;
        }
        let mut start_row = 0usize;
        for row in 0..row_count {
            // 段内行距
            if row + 1 < row_count {
                let a = &layout.lines[column.lines[row]];
                let b = &layout.lines[column.lines[row + 1]];
                let pitch = b.top - a.top;
                if stats.breaks_after(layout, column, &rows, row) {
                    acc.boundary_pitches.push(pitch);
                } else {
                    acc.inside_pitches.push(pitch);
                }
            }
            let is_last = row + 1 == row_count;
            if !is_last && !stats.breaks_after(layout, column, &rows, row) {
                continue;
            }

            // —— 到这里是一段的末尾 ——
            acc.paragraphs += 1;
            let len = (row + 1 - start_row) as f64;
            acc.lengths.push(len);
            if len <= 1.0 {
                acc.single_line += 1;
            }
            let first_line = &layout.lines[column.lines[start_row]];
            acc.first_line_indents.push(first_line.left() - column.left);
            for r in start_row + 1..=row {
                acc.other_line_indents
                    .push(layout.lines[column.lines[r]].left() - column.left);
            }
            if ends_sentence(&layout.lines[column.lines[row]]) {
                acc.ends_sentence += 1;
            }
            if first_line
                .text()
                .chars()
                .find(|c| !c.is_whitespace())
                .is_some_and(|c| c.is_lowercase())
            {
                acc.lower_start += 1;
            }
            start_row = row + 1;
        }
    }

    fn report(name: &str, pages: usize, acc: &Acc) -> String {
        let pct = |n: usize| {
            if acc.paragraphs == 0 {
                0
            } else {
                n * 100 / acc.paragraphs
            }
        };
        let indent_first = median(&acc.first_line_indents);
        let indent_other = median(&acc.other_line_indents);
        let pitch_inside = median(&acc.inside_pitches);
        let pitch_boundary = median(&acc.boundary_pitches);
        format!(
            "{name:32} 页{pages:2} 段{:4} 中位段长{:4.1} 单行{:3}% 句末{:3}% 小写起{:3}% | \
             首行缩进{:5.1}pt/其余{:5.1}pt | 段内行距{:5.1}/段界行距{:5.1}",
            acc.paragraphs,
            median(&acc.lengths),
            pct(acc.single_line),
            pct(acc.ends_sentence),
            pct(acc.lower_start),
            indent_first,
            indent_other,
            pitch_inside,
            pitch_boundary,
        )
    }

    #[test]
    fn paragraph_metrics() {
        let paths = corpus_dirs();
        if paths.is_empty() {
            eprintln!("未设置 PKOS_LAYOUT_CORPUS，跳过");
            return;
        }
        for path in &paths {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let Ok(doc) = ueberneon_pdf::open(path) else {
                println!("{name}: 打不开");
                continue;
            };
            let limit = doc.page_count().min(12);
            let mut acc = Acc::new();
            let mut pages = 0usize;
            for p in 0..limit {
                let Ok((w, h)) = doc.page_size(p) else {
                    continue;
                };
                let chars = doc.page_text_chars(p).unwrap_or_default();
                let layout = ueberneon_pdf::layout::page_layout(&chars, w as f64, h as f64);
                if layout.lines.is_empty() {
                    continue;
                }
                pages += 1;
                for column in &layout.columns {
                    collect(&mut acc, &layout, column);
                }
            }
            println!("{}", report(&name, pages, &acc));
        }
    }
}

/// 三击为什么退化成了“选句”：逐行打印这一页（以及前后各一页）的判定。
///
/// 跑法（不进 CI，`#[ignore]`，只在人工排查时跑）：
///
/// ```bash
/// PKOS_PROBE_PDF=<某本书.pdf> PKOS_PROBE_PAGE=<1-based> \
///   cargo test -p ueberneon-desktop --bins probe_paragraph_evidence -- --ignored --nocapture
/// ```
///
/// 逐行打印：所属层、该层在本栏的行数、段落证据成不成立、三击结果（`None` = 退化成选句）。
#[cfg(test)]
mod probe_paragraph_evidence {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    #[ignore = "手动诊断工具：打印某页逐行的分层与三击结果，不做断言"]
    fn probe_paragraph_evidence() {
        let Ok(path) = std::env::var("PKOS_PROBE_PDF") else {
            eprintln!("设置 PKOS_PROBE_PDF=<pdf> [PKOS_PROBE_PAGE=<1-based>]");
            return;
        };
        let page_no: u32 = std::env::var("PKOS_PROBE_PAGE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        let doc = ueberneon_pdf::open(std::path::Path::new(&path)).expect("打开 PDF");
        let root = std::env::temp_dir().join("ueberneon-probe");
        let root = root.to_str().expect("临时目录");
        // 像阅读器一样：锚点页前后各一页都在内存里。
        let from = page_no.saturating_sub(1).saturating_sub(1);
        let mut pages = Vec::new();
        for index in from..from + 3 {
            let (page, _) = load_page(&doc, index, 1.0, root, "probe", std::path::Path::new(&path))
                .expect("加载页面");
            pages.push(page);
        }
        let page_index = pages
            .iter()
            .position(|p| p.index + 1 == page_no)
            .expect("目标页在窗口里");
        let page = &pages[page_index];
        println!(
            "== 第 {page_no} 页：{} 行、{} 栏；窗口 {}..{}",
            page.layout.lines.len(),
            page.layout.columns.len(),
            pages.first().map(|p| p.index + 1).unwrap_or(0),
            pages.last().map(|p| p.index + 1).unwrap_or(0)
        );
        for (col, column) in page.layout.columns.iter().enumerate() {
            println!("-- 栏 {col}（{} 行）", column.lines.len());
            for (row, line_index) in column.lines.iter().enumerate() {
                let line = &page.layout.lines[*line_index];
                let pos = Pos {
                    page: page.index,
                    col,
                    row,
                    word: 0,
                    ch: 0,
                };
                let layer = layer_of(page, pos);
                let rows = page.layout.rows_in_layer(col, layer);
                let evidence = column_stats_of_layer(page, col, &rows)
                    .map(|s| s.has_paragraph_evidence())
                    .unwrap_or(false);
                let span = paragraph_span(&pages, pos, layer);
                println!(
                    "  row {row:>2} y={:>6.1} layer={layer:?} 本层行 {:>2} 证据 {} 三击 {} {:?}",
                    line.top,
                    rows.len(),
                    if evidence { "有" } else { "无" },
                    match span {
                        Some(sel) => format!(
                            "({}, row {}) → ({}, row {})",
                            sel.start.page, sel.start.row, sel.end.page, sel.end.row
                        ),
                        None => "None（退化选句）".to_string(),
                    },
                    line.text().chars().take(26).collect::<String>()
                );
            }
        }
    }
}
