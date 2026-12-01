//! Material Space — raw materials are the external input to the knowledge
//! system, kept strictly distinct from the Wiki.
//!
//! ## Progressive ingestion, not "import = build wiki"
//!
//! Importing a PDF only produces **Level 1 (Raw Material)**: the original file
//! is stored untouched, and a per-page text layer is extracted as
//! `document_blocks`. No concepts, no wiki pages, no candidates are created
//! here. Those come from *Discover* (Phase 4) and only when the user actually
//! reads something.
//!
//! Crucially, a failed/partial parse never fails the import: the original file
//! is already safely stored, so the user can still read the material and the
//! Agent can still work from whatever text exists.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ueberneon_domain::{
    Material, MaterialBlock, MaterialFolder, MaterialVersion, ProcessingStatus, Timestamp,
};
// Re-exported so callers (the UI) do not need to depend on `ueberneon-storage`
// just to name a search result.
pub use ueberneon_storage::store::{BlockHit, DocumentSection, SearchMode};

use ueberneon_storage::Store;

// ── Document model ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockType {
    Heading,
    Paragraph,
    Formula,
    Image,
    Table,
    Code,
    List,
    Quote,
    /// A whole page with no finer structure yet (Level 1 extraction).
    Page,
    Unknown,
}

impl BlockType {
    pub fn as_str(self) -> &'static str {
        match self {
            BlockType::Heading => "heading",
            BlockType::Paragraph => "paragraph",
            BlockType::Formula => "formula",
            BlockType::Image => "image",
            BlockType::Table => "table",
            BlockType::Code => "code",
            BlockType::List => "list",
            BlockType::Quote => "quote",
            BlockType::Page => "page",
            BlockType::Unknown => "unknown",
        }
    }
}

pub mod page_text;

pub use page_text::{OcrPageProvider, PageText, PageTextRequest, PageTextSource};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Format-specific location of a block in its original material.
///
/// Always bound to a specific `material_version`: replacing the file can make
/// an old locator point at the wrong place, which is why import never
/// overwrites an existing version.
/// One text line on a page: where it is, and what it says.
///
/// `rect` is in **page space — points, origin top-left, y down**. PDFium reports
/// glyph boxes in bottom-left space; the flip happens once, at import, so every
/// consumer (highlight, citation jump, future PDF features) shares one
/// convention.
///
/// Lines, not glyph boxes: a page has ~50 lines and ~4000 glyphs. A highlight is
/// a line band anyway, and storing glyphs would multiply the database by the
/// text itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineBox {
    pub rect: Rect,
    /// The line's text, with spaces where the glyph gaps look like word breaks.
    pub text: String,
    /// 这一行的字形落在**块正文**里的字符区间（半开、已排序，可能多段）。
    ///
    /// 行按坐标排、正文按 PDFium 取文流排——两种顺序各自都对，但不一致。区间就是
    /// 那张翻译表：引用映射用它求交，不再靠两份文本「碰巧同序」。
    ///
    /// 空表示没有区间：老版本解析器写的 locator，或者 OCR 补写的页（没有字形下标）。
    /// 这时引用仍然成立，只是不能高亮。
    #[serde(default)]
    pub ranges: Vec<(u32, u32)>,
}

impl LineBox {
    pub fn new(rect: Rect, text: impl Into<String>, ranges: Vec<(u32, u32)>) -> Self {
        Self {
            rect,
            text: text.into(),
            ranges,
        }
    }

    /// 这一行是否覆盖正文的 `[start, end)`。
    fn covers(&self, start: usize, end: usize) -> bool {
        self.ranges
            .iter()
            .any(|(from, to)| (*from as usize) < end && start < (*to as usize))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceLocator {
    /// `page` is 1-based so it matches what the reader shows.
    Pdf {
        page: u32,
        rect: Option<Rect>,
        /// Per-line geometry, filled by the importer. `serde(default)` keeps
        /// locators written before this existed readable — they simply carry no
        /// lines, and search hits on them cannot be highlighted.
        #[serde(default)]
        lines: Vec<LineBox>,
    },
    Docx {
        paragraph_index: Option<u32>,
    },
    Epub {
        chapter: String,
        element_id: Option<String>,
    },
    Html {
        url: String,
        selector: Option<String>,
    },
    PlainText {
        start_offset: u64,
        end_offset: u64,
    },
}

impl SourceLocator {
    pub fn pdf_page(page_1based: u32) -> Self {
        SourceLocator::Pdf {
            page: page_1based,
            rect: None,
            lines: Vec::new(),
        }
    }

    /// A page locator that also knows where its lines are.
    pub fn pdf_page_with_lines(page_1based: u32, lines: Vec<LineBox>) -> Self {
        SourceLocator::Pdf {
            page: page_1based,
            rect: None,
            lines,
        }
    }

    pub fn page(&self) -> Option<u32> {
        match self {
            SourceLocator::Pdf { page, .. } => Some(*page),
            _ => None,
        }
    }

    /// Line geometry, when the material was imported with it.
    pub fn lines(&self) -> &[LineBox] {
        match self {
            SourceLocator::Pdf { lines, .. } => lines,
            _ => &[],
        }
    }
}

// ── Line geometry ──────────────────────────────────────────────────────────

/// 一页的正文与行几何：**同一次字形遍历**的两个视图。
///
/// 两份东西必须一起产出。分两次抽取，就允许它们各自漏字、各自排序，而引用映射要在
/// 两份之间换算字符下标——那正是「区间与行几何对不上」的老根（`docs/decisions/0006`）。
///
/// 返回 `(text, lines)`：
///
/// * `text` 是块正文，PDFium 取文顺序，控制字符照原样保留（与 `page_text` 逐字相同）；
///   检索与引用下标都以它为准。
/// * `lines` 按坐标重排（上面的行在前），每行的 `ranges` 记着它在 `text` 里的字符区间。
///   高亮要坐标，所以要这个顺序；两种顺序靠 `ranges` 翻译，谁也不胁迫谁。
///
/// 页面没有文字层（扫描件）时正文与行都空：几何是增强，不是导入的门槛。
pub fn page_text_and_lines(
    doc: &ueberneon_pdf::PdfDocument,
    page_index: u32,
) -> (String, Vec<LineBox>) {
    let Ok(chars) = doc.page_chars(page_index) else {
        return (String::new(), Vec::new());
    };
    // 正文：与 `page_text` 同一套字符（含控制字符），下标就是这里的位置。
    let text: String = chars.iter().map(|c| c.ch).collect();
    let Ok((_, height_pt)) = doc.page_size(page_index) else {
        return (text, Vec::new());
    };
    // 字形：有字符盒的非控制字符；`index` 把它接回正文。
    let mut glyphs: Vec<Glyph> = chars
        .into_iter()
        .filter(|c| !c.ch.is_control())
        .filter_map(|c| {
            let rect = c.rect?;
            Some(Glyph {
                ch: c.ch,
                index: c.index,
                left: rect.left,
                right: rect.right,
                bottom: rect.bottom,
                top: rect.top,
            })
        })
        .collect();
    if glyphs.is_empty() {
        return (text, Vec::new());
    }
    // PDF space has y growing upward, so "top to bottom" is descending top.
    glyphs.sort_by(|a, b| {
        b.top
            .partial_cmp(&a.top)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.left
                    .partial_cmp(&b.left)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });

    let mut groups: Vec<Vec<Glyph>> = Vec::new();
    for glyph in glyphs {
        let center = (glyph.top + glyph.bottom) / 2.0;
        let height = (glyph.top - glyph.bottom).abs().max(1.0);
        let joins_last = match groups.last() {
            Some(line) => {
                let line_center: f64 =
                    line.iter().map(|g| (g.top + g.bottom) / 2.0).sum::<f64>() / line.len() as f64;
                let line_height = line
                    .iter()
                    .map(|g| (g.top - g.bottom).abs())
                    .fold(0.0f64, f64::max)
                    .max(1.0);
                // Half a line height of vertical slack: ascenders, descenders and
                // superscripts stay on their line; a real next line is a full
                // line height away.
                (center - line_center).abs() <= 0.5 * height.max(line_height)
            }
            None => false,
        };
        if joins_last {
            groups.last_mut().expect("checked above").push(glyph);
        } else {
            groups.push(vec![glyph]);
        }
    }

    let lines = groups
        .into_iter()
        .filter_map(|mut line| {
            line.sort_by(|a, b| {
                a.left
                    .partial_cmp(&b.left)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let first = line.first()?;
            let mut left = first.left;
            let mut right = first.right;
            let mut top = first.top;
            let mut bottom = first.bottom;
            let mut text = String::new();
            let mut previous_right: Option<f64> = None;
            let mut indices: Vec<u32> = Vec::with_capacity(line.len());
            for glyph in &line {
                left = left.min(glyph.left);
                right = right.max(glyph.right);
                top = top.max(glyph.top);
                bottom = bottom.min(glyph.bottom);
                let height = (glyph.top - glyph.bottom).abs().max(1.0);
                if let Some(previous) = previous_right
                    && glyph.left - previous > 0.35 * height
                    && !text.ends_with(' ')
                {
                    text.push(' ');
                }
                text.push(glyph.ch);
                indices.push(glyph.index);
                previous_right = Some(glyph.right);
            }
            let text = text.trim().to_string();
            if text.is_empty() {
                return None;
            }
            indices.sort_unstable();
            Some(LineBox {
                rect: Rect {
                    x: left as f32,
                    // Flip to top-left origin once, here.
                    y: (height_pt as f64 - top) as f32,
                    width: (right - left).max(0.0) as f32,
                    height: (top - bottom).max(0.0) as f32,
                },
                text,
                ranges: coalesce(&indices),
            })
        })
        .collect();
    (text, lines)
}

/// 一个带正文下标的字形。只在 [`page_text_and_lines`] 内部用。
struct Glyph {
    ch: char,
    index: u32,
    left: f64,
    right: f64,
    bottom: f64,
    top: f64,
}

/// 把排好序的字符下标合成尽量少的半开区间。
///
/// 一行通常只要一段；多栏页面里同一视觉行由两栏的字拼成，就会得到两段——
/// 这正是「区间列表」而不是 `(start,end)` 单值的原因。
fn coalesce(indices: &[u32]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &index in indices {
        match out.last_mut() {
            Some((_, last)) if *last == index => *last = index + 1,
            _ => out.push((index, index + 1)),
        }
    }
    out
}

/// 去掉页首页尾空白，并同步挪动每行的字符区间。
///
/// 落库的正文是 trim 过的：不挪区间的话，页首一个换行就能让所有引用差一格。
pub fn trim_page_text(text: &str, lines: &mut [LineBox]) -> String {
    let trimmed = text.trim();
    if trimmed.len() == text.len() {
        return trimmed.to_string();
    }
    let leading = text
        .chars()
        .take(text.len() - text.trim_start().len())
        .count() as u32;
    let total = trimmed.chars().count() as u32;
    for line in lines.iter_mut() {
        line.ranges = line
            .ranges
            .iter()
            .filter_map(|&(start, end)| {
                let start = start.saturating_sub(leading);
                let end = end.saturating_sub(leading).min(total);
                (start < end).then_some((start, end))
            })
            .collect();
    }
    trimmed.to_string()
}

/// Which lines of a page contain `query`.
///
/// Whitespace and case are ignored on both sides: PDFium splits words into runs,
/// so the page says `线性 无关` where the index says `线性无关`, and a reader
/// that respected that difference would highlight nothing.
///
/// A phrase can also wrap: when no single line matches, adjacent pairs are
/// tried, and both lines are reported.
pub fn matching_lines(lines: &[LineBox], query: &str) -> Vec<usize> {
    let needle = normalize(query);
    if needle.is_empty() {
        return Vec::new();
    }
    let normalized: Vec<String> = lines.iter().map(|line| normalize(&line.text)).collect();
    let mut hits: Vec<usize> = (0..normalized.len())
        .filter(|index| normalized[*index].contains(needle.as_str()))
        .collect();
    for index in 0..normalized.len().saturating_sub(1) {
        if hits.contains(&index) || hits.contains(&(index + 1)) {
            continue;
        }
        let joined = format!("{}{}", normalized[index], normalized[index + 1]);
        if joined.contains(&needle) {
            hits.push(index);
            hits.push(index + 1);
        }
    }
    hits.sort_unstable();
    hits.dedup();
    hits
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

// ── 字符区间 → 行区间 ───────────────────────────────────────────────────────

/// 为什么区间对不上。每一条都能直接变成给模型看的一句话。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanError {
    /// `start >= end`：空区间不是引用。
    Empty,
    /// `end` 超过块正文的字符数。
    OutOfRange { chars: usize },
    /// 这份材料没有行几何（网页快照、没有文字层的扫描页）。
    NoLines,
    /// 行几何里一个字符区间都没有：老版本解析器写的 locator，重新解析就会补上。
    StaleLines,
    /// 有区间，但目标区间落在所有行之外。
    OutsideLines,
}

/// 把「块正文里的字符区间」对齐到「行几何里的行区间」。
///
/// `start`/`end` 是**块正文**（`document_blocks.content`）里的字符下标，半开区间：
/// `start` 含、`end` 不含。返回值是 `locator.lines` 上的闭区间。
///
/// 两份文本是两种顺序（正文＝PDFium 取文流，行＝坐标重排），所以这里**不比较文本**：
/// 每行自带它在正文里的字符区间（`LineBox::ranges`，由同一次抽取算出），求交即可。
/// 没有区间就报 [`SpanError::StaleLines`]，让调用方重新解析或降级成「只跳页不高亮」；
/// **绝不 clamp 到最近的行**——老世界那样做的代价是引用指到别处却不报错。
pub fn map_span_to_lines(
    text: &str,
    lines: &[LineBox],
    start: usize,
    end: usize,
) -> Result<std::ops::RangeInclusive<usize>, SpanError> {
    if start >= end {
        return Err(SpanError::Empty);
    }
    let total = text.chars().count();
    if end > total {
        return Err(SpanError::OutOfRange { chars: total });
    }
    if lines.is_empty() {
        return Err(SpanError::NoLines);
    }
    // 只有空白也不是引用：它在页面上指不到东西。
    if text
        .chars()
        .skip(start)
        .take(end - start)
        .all(char::is_whitespace)
    {
        return Err(SpanError::Empty);
    }
    if lines.iter().all(|line| line.ranges.is_empty()) {
        return Err(SpanError::StaleLines);
    }

    let first = lines
        .iter()
        .position(|line| line.covers(start, end))
        .ok_or(SpanError::OutsideLines)?;
    let last = lines
        .iter()
        .rposition(|line| line.covers(start, end))
        .ok_or(SpanError::OutsideLines)?;
    Ok(first..=last)
}
/// 找不到返回空（命中可能来自分词差异或别名）。
pub fn find_spans(text: &str, query: &str, limit: usize) -> Vec<(usize, usize)> {
    let needle: Vec<char> = query
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if needle.is_empty() || limit == 0 {
        return Vec::new();
    }
    // 归一化正文，同时记住每个归一化字符来自哪个原始字符下标。
    let mut normalized: Vec<char> = Vec::new();
    let mut origin: Vec<usize> = Vec::new();
    for (index, ch) in text.chars().enumerate() {
        if ch.is_whitespace() {
            continue;
        }
        for lower in ch.to_lowercase() {
            normalized.push(lower);
            origin.push(index);
        }
    }
    if needle.len() > normalized.len() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    let mut at = 0;
    while at + needle.len() <= normalized.len() && spans.len() < limit {
        let Some(found) = normalized[at..]
            .windows(needle.len())
            .position(|window| window == needle.as_slice())
        else {
            break;
        };
        let from = at + found;
        if let (Some(start), Some(end)) = (origin.get(from), origin.get(from + needle.len() - 1)) {
            spans.push((*start, end + 1));
        }
        at = from + 1;
    }
    spans
}

/// 第一处出现的位置。多数调用只关心它；要找全部用 [`find_spans`]。
pub fn find_span(text: &str, query: &str) -> Option<(usize, usize)> {
    find_spans(text, query, 1).into_iter().next()
}

// ── Parser trait (future: DOCX / EPUB / HTML) ──────────────────────────────

/// Progress of a long parse: `done` units out of `total`.
pub type ParseProgress<'a> = &'a mut dyn FnMut(u32, u32);

pub trait DocumentParser: Send + Sync {
    fn supports(&self, mime_type: &str) -> bool;
    /// Parse into blocks, reporting progress. Partial output is allowed and
    /// expected.
    fn parse_with_progress(
        &self,
        input: &Path,
        progress: ParseProgress<'_>,
    ) -> Result<ParsedDocument>;

    /// Parse without caring about progress.
    fn parse(&self, input: &Path) -> Result<ParsedDocument> {
        self.parse_with_progress(input, &mut |_, _| {})
    }
}

pub struct ParsedDocument {
    pub title: Option<String>,
    pub blocks: Vec<RawBlock>,
    pub sections: Vec<RawSection>,
    /// Real degradation (missing text layer, failed extraction) — degrades the
    /// processing run to `Partial`.
    pub warnings: Vec<String>,
    /// Informational observations that are *not* problems (e.g. a book legitimately
    /// has no outline). Must not degrade the run.
    pub notes: Vec<String>,
}

/// A chapter/section discovered in the material.
pub struct RawSection {
    pub title: String,
    /// 1-based page where the section starts.
    pub start_page: u32,
    /// Index into the same `Vec<RawSection>`; `None` = top level.
    pub parent: Option<usize>,
}

pub struct RawBlock {
    pub block_type: BlockType,
    pub text: Option<String>,
    pub locator: SourceLocator,
    pub order: i64,
}

// ── HTML parser（网页快照）─────────────────────────────────────────────────

/// 网页快照的解析器：段落级切分，每块记住它在原文里的选择器。
///
/// 和 PDF 一样只做"文本 + 定位"，不碰样式、图片、脚本。定位用
/// `SourceLocator::Html { url, selector }`，`selector` 是从根到这块的完整路径
/// （`body > div:nth-of-type(2) > p:nth-of-type(1)`），每段的 `n` 在**父节点内**数，
/// 所以同一页里不会有两块拿到同一个选择器——A3 的 `[n]` 跳转要靠它。
pub struct HtmlParser {
    /// 抓取时**重定向之后**的地址。存进 locator，跳转才不会跑偏。
    url: String,
}

impl HtmlParser {
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }
}

impl DocumentParser for HtmlParser {
    fn supports(&self, mime_type: &str) -> bool {
        matches!(mime_type, "text/html" | "application/xhtml+xml")
    }

    fn parse_with_progress(
        &self,
        input: &Path,
        progress: ParseProgress<'_>,
    ) -> Result<ParsedDocument> {
        let raw = std::fs::read_to_string(input)
            .with_context(|| format!("读取网页快照失败: {}", input.display()))?;
        progress(0, 1);
        let parsed = parse_html_document(&raw, &self.url);
        progress(1, 1);
        Ok(parsed)
    }
}

/// 把一页 HTML 切成块。纯函数，夹具可测。
pub fn parse_html_document(html: &str, url: &str) -> ParsedDocument {
    use scraper::{Html, Selector};

    let document = Html::parse_document(html);
    let title = document
        .select(&Selector::parse("title").expect("title 选择器"))
        .next()
        .map(|node| node.text().collect::<String>().trim().to_string())
        .filter(|t| !t.is_empty());

    let mut blocks: Vec<RawBlock> = Vec::new();
    let mut warnings = Vec::new();
    let mut notes = Vec::new();

    // 只看正文容器：宁可少抓，也不要把导航与页脚当知识。
    let scope: scraper::ElementRef = ["main", "article", "body"]
        .iter()
        .filter_map(|sel| Selector::parse(sel).ok())
        .find_map(|sel| document.select(&sel).next())
        .unwrap_or_else(|| document.root_element());

    // 一次选完所有块级标签：`select` 按**文档顺序**返回，块序就等于原文顺序。
    // 逐个标签分别选会把「所有标题 → 所有段落」排出来，段落顺序就丢了。
    let Ok(block_sel) = Selector::parse("h1, h2, h3, h4, h5, h6, p, li, blockquote, pre") else {
        warnings.push("块级选择器不合法（不该发生）".to_string());
        return ParsedDocument {
            title,
            blocks,
            sections: Vec::new(),
            warnings,
            notes,
        };
    };

    for node in scope.select(&block_sel) {
        let text = node.text().collect::<String>();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let block_type = match node.value().name() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => BlockType::Heading,
            "li" => BlockType::List,
            "blockquote" => BlockType::Quote,
            "pre" => BlockType::Code,
            _ => BlockType::Paragraph,
        };
        blocks.push(RawBlock {
            block_type,
            text: Some(text.to_string()),
            locator: SourceLocator::Html {
                url: url.to_string(),
                selector: Some(css_path(node)),
            },
            order: blocks.len() as i64,
        });
    }

    if blocks.is_empty() {
        warnings.push("没有解析到正文（可能需要登录或页面由脚本渲染）".to_string());
    }
    notes.push(format!("网页快照：{url}"));

    ParsedDocument {
        title,
        blocks,
        sections: Vec::new(),
        warnings,
        notes,
    }
}

/// 从根到这一块的路径，每段 `tag:nth-of-type(n)`，段间用 ` > ` 连。
///
/// `nth-of-type` 在 CSS 里是**父节点内**同名兄弟的序号，不是全文里第几个同名标签。
/// 早先按全文计数，嵌套页面里两块会拿到同一个选择器，跳转会落到别处。
fn css_path(node: scraper::ElementRef<'_>) -> String {
    let mut segments: Vec<String> = Vec::new();
    let mut current = Some(node);
    while let Some(element) = current {
        let tag = element.value().name();
        if tag == "html" {
            break;
        }
        segments.push(format!("{tag}:nth-of-type({})", sibling_index(element)));
        current = element.parent().and_then(scraper::ElementRef::wrap);
    }
    segments.reverse();
    segments.join(" > ")
}

/// 同名兄弟里的序号（1-based）。
fn sibling_index(node: scraper::ElementRef<'_>) -> usize {
    let tag = node.value().name();
    let mut index = 1;
    let mut cursor = node.prev_sibling();
    while let Some(prev) = cursor {
        if let Some(element) = scraper::ElementRef::wrap(prev)
            && element.value().name() == tag
        {
            index += 1;
        }
        cursor = prev.prev_sibling();
    }
    index
}

// ── PDF parser ─────────────────────────────────────────────────────────────

/// Level 1 PDF extraction: one block per page, with the page's text layer.
///
/// Page-level blocks are deliberate. Splitting into paragraphs/headings needs
/// layout heuristics (Level 2, on-demand chapter analysis); doing it eagerly
/// for an 800-page book would burn tokens and produce junk the user never reads.
/// 解析器版本：写进 `processing_runs.parser_version`，用来判断派生层是否过期。
///
/// 改抽取/排序/区间逻辑时必须升版本——否则老块看起来「没问题」，而引用会走
/// `StaleLines` 那条降级路径，没人知道为什么不高亮。
pub const PARSER_VERSION: &str = "pdfium-stream-ranges-1";

#[derive(Clone, Copy)]
pub struct PdfParser;

impl DocumentParser for PdfParser {
    fn supports(&self, mime_type: &str) -> bool {
        mime_type == "application/pdf"
    }

    fn parse_with_progress(
        &self,
        input: &Path,
        progress: ParseProgress<'_>,
    ) -> Result<ParsedDocument> {
        let doc = ueberneon_pdf::open(input).map_err(|e| anyhow!("PDF 打开失败: {e}"))?;
        let page_count = doc.page_count();
        if page_count == 0 {
            return Err(anyhow!("PDF 没有任何页面"));
        }

        let mut blocks = Vec::with_capacity(page_count as usize);
        let mut warnings = Vec::new();
        let mut notes = Vec::new();
        let mut empty_pages = 0;

        for index in 0..page_count {
            // 正文与行几何来自同一次遍历：两份东西的对应关系在产出时就定下了，
            // 引用不再需要「两份文本碰巧同序」。
            let (text, mut lines) = page_text_and_lines(&doc, index);
            let trimmed = trim_page_text(&text, &mut lines);
            if trimmed.is_empty() {
                empty_pages += 1;
            }
            // Line geometry travels with the block so a search hit can point at
            // the line it came from instead of making the reader re-find it.
            blocks.push(RawBlock {
                block_type: BlockType::Page,
                text: (!trimmed.is_empty()).then_some(trimmed),
                locator: SourceLocator::pdf_page_with_lines(index + 1, lines),
                order: index as i64,
            });
            // A 5400-page book parses in ~34 s; without this the window shows one
            // frozen line and the user concludes it hung.
            progress(index + 1, page_count);
        }

        if empty_pages > 0 {
            warnings.push(format!(
                "{empty_pages} 页没有文本层（可能是扫描件），需要 OCR 才能检索"
            ));
        }

        // Chapter tree from the PDF outline (bookmarks). A book without an
        // outline simply gets no sections — we do not invent headings from
        // font sizes, because a wrong chapter tree is worse than none.
        let mut sections = Vec::new();
        match doc.bookmarks() {
            Ok(bookmarks) => {
                // `level` is a tree depth; track the last section seen per level
                // so children attach to the right parent.
                let mut ancestors: Vec<Option<usize>> = Vec::new();
                for bookmark in bookmarks {
                    let Some(page_index) = bookmark.page_index else {
                        continue; // outline entry with no target page
                    };
                    let level = bookmark.level as usize;
                    ancestors.truncate(level + 1);
                    let parent = if level == 0 {
                        None
                    } else {
                        ancestors.get(level - 1).copied().flatten()
                    };
                    let index = sections.len();
                    sections.push(RawSection {
                        title: bookmark.title.trim().to_string(),
                        start_page: page_index + 1,
                        parent,
                    });
                    if ancestors.len() <= level {
                        ancestors.resize(level + 1, None);
                    }
                    ancestors[level] = Some(index);
                }
                if sections.is_empty() {
                    // Not a problem: outline-less PDFs are completely normal.
                    notes.push("PDF 没有书签目录，未建立章节树".into());
                }
            }
            Err(e) => warnings.push(format!("读取书签失败: {e}")),
        }

        Ok(ParsedDocument {
            title: None,
            blocks,
            sections,
            warnings,
            notes,
        })
    }
}

// ── Import report ──────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ImportReport {
    pub material: Material,
    pub version: MaterialVersion,
    /// True when an identical file (same SHA-256) was already imported, possibly
    /// under a different name.
    pub reused: bool,
    pub page_count: u32,
    pub block_count: u32,
    pub section_count: u32,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    pub imported_at: Timestamp,
}

impl ImportReport {
    /// One-line status for the UI: headline first, then the most relevant note.
    pub fn summary(&self) -> String {
        let extra = self
            .warnings
            .first()
            .or_else(|| self.notes.first())
            .map(|s| format!("（{s}）"))
            .unwrap_or_default();
        format!("{}{extra}", self.headline())
    }

    fn headline(&self) -> String {
        if self.reused {
            format!(
                "已存在相同内容的材料「{}」（{} 页），直接复用",
                self.material.title, self.page_count
            )
        } else {
            format!(
                "已导入「{}」：{} 页，{} 章，{} 个文本块",
                self.material.title, self.page_count, self.section_count, self.block_count
            )
        }
    }
}

// ── Service ────────────────────────────────────────────────────────────────

/// 一页的已解析快照：正文 + 块标识 + 行几何。
///
/// 引用要落回原文时靠的就是这三样：`block_id` 说明引的是哪个块，
/// `text` 是字符下标的坐标系，`lines` 把区间对回页面几何。
#[derive(Debug, Clone, PartialEq)]
pub struct StoredPage {
    pub block_id: String,
    pub text: String,
    pub lines: Vec<LineBox>,
}

/// 一份材料**怎么被读**。类型是产品口径，读法是实现口径——两者在这里对上。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerKind {
    /// 有页：位图渲染、字符盒选区、页码定位。
    Paged,
    /// 按段落读：没有页，也没有行几何，引用只能落到段落。
    Text,
}

/// 阅读方式的插件口。
///
/// 以前界面各处自己写 `material_type == "web_snapshot"`——再加一种材料就要改三处，
/// 而且总会漏一处。现在只有 [`MaterialService::viewer_kind`] 一个判断点：
/// 加新类型＝写一个 `MaterialViewer` 实现并挂进注册表。
pub trait MaterialViewer: Send + Sync {
    /// 稳定名字，用于日志与「解析器选择收口点」这类证据。
    fn name(&self) -> &'static str;
    fn supports(&self, material_type: &str) -> bool;
    fn kind(&self) -> ViewerKind;
}

/// PDF：有页、有位图、有字符盒。
pub struct PagedPdfViewer;

impl MaterialViewer for PagedPdfViewer {
    fn name(&self) -> &'static str {
        "pdf"
    }
    fn supports(&self, material_type: &str) -> bool {
        material_type == "pdf"
    }
    fn kind(&self) -> ViewerKind {
        ViewerKind::Paged
    }
}

/// 文字类：网页快照现在就走这条；`plain_text` / `html` 以后接同一实现即可。
pub struct TextMaterialViewer;

impl MaterialViewer for TextMaterialViewer {
    fn name(&self) -> &'static str {
        "text"
    }
    fn supports(&self, material_type: &str) -> bool {
        matches!(material_type, "web_snapshot" | "plain_text" | "html")
    }
    fn kind(&self) -> ViewerKind {
        ViewerKind::Text
    }
}

fn default_viewers() -> Vec<Arc<dyn MaterialViewer>> {
    vec![Arc::new(PagedPdfViewer), Arc::new(TextMaterialViewer)]
}

#[derive(Clone)]
pub struct MaterialService {
    store: Arc<Store>,
    parser: PdfParser,
    /// 阅读方式的注册表。用 `Arc` 是为了让 `MaterialService` 保持 `Clone`
    /// （窗口之间、agent 与界面之间都要共享同一份）。
    viewers: Vec<Arc<dyn MaterialViewer>>,
}

impl MaterialService {
    pub fn new(store: Arc<Store>) -> Self {
        Self {
            store,
            parser: PdfParser,
            viewers: default_viewers(),
        }
    }

    /// 把一页 OCR 的结果补回它的页块，让扫描页从此可检索、可引用。
    ///
    /// 扫描件导入时页块是空的（`content` 为 NULL）。OCR 只为「正在读的那一页」
    /// 跑，所以只能事后补：把文本写进 `content`、把行几何写进
    /// `SourceLocator::Pdf.lines`。索引由触发器重建，Agent 侧的 `page_of()`、
    /// `blocks_in_page()`、`search_block_hits_in()` 都不需要改。
    ///
    /// 只补空的页块；已有文字层的页面绝不覆盖。返回是否写入了。
    pub fn fill_page_text_from_ocr(
        &self,
        material_id: &str,
        page: u32,
        text: &str,
        lines: &[LineBox],
    ) -> Result<bool> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(false);
        }
        let locator =
            serde_json::to_string(&SourceLocator::pdf_page_with_lines(page, lines.to_vec()))?;
        let mut written = false;
        for block in self.store.blocks_in_page(material_id, page)? {
            if block.block_type != BlockType::Page.as_str() {
                continue;
            }
            // 策略只在这里写一次：OCR 结果只补空块，绝不覆盖已有文字层。
            written |= self
                .store
                .replace_block_content(&block.id, text, &locator, true)?;
        }
        Ok(written)
    }

    /// 这一页的文本：文字层 → OCR（若宿主注册了 provider 且文字层为空）→ None。
    ///
    /// 这是**唯一**的入口。阅读器用它填选区，Agent 用它读扫描页，两条路拿到的是
    /// 同一份数据、同一套几何；OCR 结果在这里就地回填页块（只填空块）。
    pub fn page_text(&self, material_id: &str, page_1based: u32) -> Result<Option<PageText>> {
        let Some(path) = self.original_file(material_id)? else {
            return Ok(None);
        };
        let doc = ueberneon_pdf::open(&path).map_err(|e| anyhow!("打开原件失败: {e}"))?;
        self.page_text_with_doc(material_id, page_1based, &doc)
    }

    /// `page_text` 的复用句柄版本：调用方已经打开了 PDF（阅读器每帧都在用）。
    pub fn page_text_with_doc(
        &self,
        material_id: &str,
        page_1based: u32,
        doc: &ueberneon_pdf::PdfDocument,
    ) -> Result<Option<PageText>> {
        let page_index = page_1based.saturating_sub(1);
        // 1) 文字层：导入时就写好了页块，这里只读出来。
        let blocks = self.store.blocks_in_page(material_id, page_1based)?;
        if let Some(block) = blocks.iter().find(|block| {
            block.block_type == BlockType::Page.as_str()
                && block
                    .content
                    .as_deref()
                    .is_some_and(|text| !text.trim().is_empty())
        }) {
            let lines = serde_json::from_str::<SourceLocator>(&block.locator_json)
                .map(|locator| locator.lines().to_vec())
                .unwrap_or_default();
            return Ok(Some(PageText {
                text: block.content.clone().unwrap_or_default(),
                lines,
                source: PageTextSource::TextLayer,
            }));
        }

        // 2) 没有文字层：交给宿主注入的 OCR 能力。
        let Some(provider) = page_text::ocr_provider() else {
            return Ok(None);
        };
        let Some(path) = self.original_file(material_id)? else {
            return Ok(None);
        };
        let (page_w_pt, page_h_pt) = doc
            .page_size(page_index)
            .map_err(|e| anyhow!("读取页面尺寸失败: {e}"))?;
        let workspace_root = self.store.workspace().root().to_string_lossy().to_string();
        let request = PageTextRequest {
            material_id,
            workspace_root: &workspace_root,
            source_path: &path,
            page_index,
            page_w_pt,
            page_h_pt,
            doc,
        };
        let Some(ocr) = provider.ocr_page(&request) else {
            return Ok(None);
        };

        // 3) 回填页块（只填空块），让检索与 Agent 也能看到这一页。
        self.fill_page_text_from_ocr(material_id, page_1based, &ocr.text, &ocr.lines)?;
        Ok(Some(PageText {
            source: PageTextSource::Ocr,
            ..ocr
        }))
    }

    /// 已解析的一页的**只读快照**：不调 OCR、不写库。
    ///
    /// 与 `page_text` 的分工：`page_text` 是「给人看的一页」（文字层 → 宿主
    /// 注入的 OCR → 回填块），会花钱、会写库；这里是「Agent 读一页」，只读
    /// 已经落库的派生结果。两个入口各自命名显式，把「要不要花钱」放到调用点
    /// 上——若合成一个入口，Agent 每读一页扫描件都可能触发一次 OCR。
    ///
    /// `None` 表示这一页没有可读正文（页块 `content` 为 `NULL`，通常是扫描页），
    /// 这与「页不存在」不同：调用方要看 `page_count` 才能区分两者。
    pub fn parsed_page(&self, material_id: &str, page_1based: u32) -> Result<Option<StoredPage>> {
        let blocks = self.store.blocks_in_page(material_id, page_1based)?;
        for block in blocks {
            if block.block_type != BlockType::Page.as_str() {
                continue;
            }
            let Some(text) = block.content.clone().filter(|text| !text.trim().is_empty()) else {
                continue;
            };
            let lines = serde_json::from_str::<SourceLocator>(&block.locator_json)
                .map(|locator| locator.lines().to_vec())
                .unwrap_or_default();
            return Ok(Some(StoredPage {
                block_id: block.id,
                text,
                lines,
            }));
        }
        Ok(None)
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Shared handle for background tasks (the scan runs off the UI thread).
    pub fn store_arc(&self) -> Arc<Store> {
        self.store.clone()
    }

    /// Import a file into the workspace.
    ///
    /// Order matters: (1) hash, (2) dedupe, (3) validate it parses, (4) copy the
    /// original, (5) insert rows, (6) write blocks. A parse failure leaves a
    /// stored original plus a `Failed` run, never a half-written material.
    pub fn import(&self, source: &Path) -> Result<ImportReport> {
        self.import_titled(source, None)
    }

    /// Import with an explicit title.
    ///
    /// The file name is not always a name: a download lands in a temp file
    /// called `84.txt.utf-8` or a random slug, and using its stem as the title
    /// produces a library entry nobody can recognize. The caller that *does*
    /// know the title (a provider search result) passes it here.
    pub fn import_titled(&self, source: &Path, title: Option<&str>) -> Result<ImportReport> {
        self.import_inner(source, title, &mut |_, _| {})
    }

    /// Import while reporting parse progress, in pages.
    ///
    /// A 5400-page book parses in ~34 s. The window has to be able to say
    /// "512 / 5400" instead of showing one frozen line — otherwise the user
    /// reasonably concludes it hung and closes the app, which is how a
    /// half-written material with a `running` run was left behind.
    pub fn import_with_progress(
        &self,
        source: &Path,
        title: Option<&str>,
        progress: ParseProgress<'_>,
    ) -> Result<ImportReport> {
        self.import_inner(source, title, progress)
    }

    fn import_inner(
        &self,
        source: &Path,
        title: Option<&str>,
        progress: ParseProgress<'_>,
    ) -> Result<ImportReport> {
        if !source.is_file() {
            return Err(anyhow!("文件不存在: {}", source.display()));
        }
        let mime = mime_for(source)?;

        let bytes =
            std::fs::read(source).with_context(|| format!("读取文件失败: {}", source.display()))?;
        let file_size = bytes.len() as i64;
        let sha256 = sha256_hex(&bytes);

        // Dedupe by content, never by file name: the same book renamed is the
        // same material.
        //
        // …but "we already have these bytes" is only an answer if the previous
        // import **finished**. An interrupted run means the material is half
        // written, and returning early would freeze it forever: the content hash
        // makes re-importing the same file impossible to use as a repair. So
        // throw the incomplete runs away and parse again into the same version.
        let mut existing = self.store.find_version_by_sha256(&sha256)?;
        if let Some((material, version)) = &existing {
            let pending = self.store.incomplete_runs(&version.id)?;
            if pending.is_empty() {
                return Ok(self.reused_report(material, version));
            }
            for run_id in &pending {
                self.store.discard_run(run_id)?;
            }
        }

        // Validate before writing anything: a corrupt PDF must not create rows.
        let parsed = self
            .parser
            .parse_with_progress(source, progress)
            .map_err(|e| anyhow!("无法解析为 PDF，导入已取消: {e}"))?;

        if let Some((material, version)) = existing.take() {
            // The file on disk is the same bytes, so only the derived text needs
            // to be rebuilt.
            return self.write_parsed(material, version, parsed, true, "ueberneon-pdf/pdfium");
        }

        let title = title
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .or_else(|| {
                source
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "未命名材料".to_string());

        // Stable on-disk location keyed by material id, never by file name.
        let material_id = Store::next_id("material");
        let rel_dir = PathBuf::from("materials")
            .join("originals")
            .join(&material_id);
        let abs_dir = self.store.workspace().root().join(&rel_dir);
        std::fs::create_dir_all(&abs_dir)
            .with_context(|| format!("创建原件目录失败: {}", abs_dir.display()))?;

        let file_name = source
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("original")
            .to_string();
        let stored_name = format!("original{ext}", ext = extension_of(source));
        let abs_file = abs_dir.join(&stored_name);
        std::fs::write(&abs_file, &bytes)
            .with_context(|| format!("保存原件失败: {}", abs_file.display()))?;

        let rel_path = rel_dir.join(&stored_name);
        let created = self.store.create_material(
            &material_id,
            &title,
            "pdf",
            ueberneon_storage::store::MaterialVersionInput {
                original_path: &rel_path.to_string_lossy(),
                file_name: &file_name,
                mime_type: Some(mime),
                file_size,
                sha256: &sha256,
            },
        );

        let (material, version) = match created {
            Ok(v) => v,
            Err(e) => {
                // Don't leave an orphan file behind if the DB write failed.
                let _ = std::fs::remove_dir_all(&abs_dir);
                return Err(e);
            }
        };

        self.write_parsed(material, version, parsed, false, "ueberneon-pdf/pdfium")
    }

    /// 重新解析一份材料：丢掉当前派生层，从**原件**重跑一遍。
    ///
    /// 用它的场合：解析器升了版本（`PARSER_VERSION`），老块的 locator 里没有
    /// 字符区间，引用只能降级成「只跳页」。
    ///
    /// 一条不可让步的例外（AGENTS 2.2）：**OCR 补写的页要留**。那是花钱买来的结果，
    /// 重解析不会再产出来。做法是先把旧页块的正文与 locator 收下来，重解析后
    /// 只补回那些新解析为空的页（`only_if_empty` 守着，绝不覆盖文字层）。
    ///
    /// 原件与 sha256 都不变，所以 version 不变，只是多一条 run。
    pub fn reparse(&self, material_id: &str) -> Result<ImportReport> {
        self.reparse_with_progress(material_id, &mut |_, _| {})
    }

    pub fn reparse_with_progress(
        &self,
        material_id: &str,
        progress: ParseProgress<'_>,
    ) -> Result<ImportReport> {
        let material = self
            .store
            .material(material_id)?
            .ok_or_else(|| anyhow!("材料不存在: {material_id}"))?;
        let version = self
            .store
            .latest_version(material_id)?
            .ok_or_else(|| anyhow!("材料没有版本记录: {material_id}"))?;
        let original = self
            .original_file(material_id)?
            .ok_or_else(|| anyhow!("找不到原件，无法重新解析: {material_id}"))?;
        // 只认 PDF：网页快照的派生层来自 HtmlParser，没有「重新解析」这条路
        // （它连行几何都不存在，引用走的是降级那一条）。
        if mime_for(&original).unwrap_or_default() != "application/pdf" {
            return Err(anyhow!(
                "只有 PDF 支持重新解析（网页快照没有可重跑的解析器）"
            ));
        }

        // 先把旧派生层收下来：run id 用来丢弃，页块正文用来保住 OCR 结果。
        let old_blocks = self.store.list_blocks(material_id)?;
        let mut old_runs: Vec<String> = old_blocks
            .iter()
            .map(|block| block.processing_run_id.clone())
            .collect();
        old_runs.sort();
        old_runs.dedup();
        let carried: Vec<(i64, String, String)> = old_blocks
            .iter()
            .filter_map(|block| {
                let content = block
                    .content
                    .clone()
                    .filter(|text| !text.trim().is_empty())?;
                Some((block.block_order, content, block.locator_json.clone()))
            })
            .collect();

        let parsed = self
            .parser
            .parse_with_progress(&original, progress)
            .map_err(|e| anyhow!("无法重新解析：{e}"))?;

        for run_id in &old_runs {
            self.store.discard_run(run_id)?;
        }
        let report = self.write_parsed(material, version, parsed, true, "ueberneon-pdf/pdfium")?;

        // 把 OCR 补写的页补回新块上：只填空块，绝不覆盖文字层。
        let fresh = self.store.list_blocks(material_id)?;
        for block in fresh.iter().filter(|block| {
            block
                .content
                .as_deref()
                .is_none_or(|text| text.trim().is_empty())
        }) {
            let Some((_, content, locator)) = carried
                .iter()
                .find(|(order, _, _)| *order == block.block_order)
            else {
                continue;
            };
            self.store
                .replace_block_content(&block.id, content, locator, true)?;
        }
        Ok(report)
    }

    /// 把一页网页落成材料：快照写文件、正文派生、元数据进库。
    ///
    /// 与 PDF 导入同一条纪律：解析失败不留半成品；原件永远是权威，
    /// `document_blocks` 只是它的派生。`final_url` 必须是**重定向之后**的地址。
    pub fn import_web_snapshot(
        &self,
        bytes: &[u8],
        final_url: &str,
        title: Option<&str>,
    ) -> Result<ImportReport> {
        if bytes.is_empty() {
            return Err(anyhow!("网页内容为空，导入已取消"));
        }
        let sha256 = sha256_hex(bytes);
        let file_size = bytes.len() as i64;

        let existing = self.store.find_version_by_sha256(&sha256)?;
        if let Some((material, version)) = &existing {
            let pending = self.store.incomplete_runs(&version.id)?;
            if pending.is_empty() {
                return Ok(self.reused_report(material, version));
            }
            for run_id in &pending {
                self.store.discard_run(run_id)?;
            }
        }

        let material_id = Store::next_id("material");
        let rel_dir = PathBuf::from("materials")
            .join("originals")
            .join(&material_id);
        let abs_dir = self.store.workspace().root().join(&rel_dir);
        std::fs::create_dir_all(&abs_dir)
            .with_context(|| format!("创建原件目录失败: {}", abs_dir.display()))?;
        let abs_file = abs_dir.join("original.html");
        std::fs::write(&abs_file, bytes)
            .with_context(|| format!("保存网页快照失败: {}", abs_file.display()))?;

        // 先解析再写库：解析不了就不该留下一条空材料。
        let parsed = match HtmlParser::new(final_url).parse(&abs_file) {
            Ok(parsed) => parsed,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&abs_dir);
                return Err(e);
            }
        };

        let rel_path = rel_dir.join("original.html");
        let title = title
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .or_else(|| parsed.title.clone())
            .unwrap_or_else(|| final_url.to_string());

        let created = self.store.create_material(
            &material_id,
            &title,
            "web_snapshot",
            ueberneon_storage::store::MaterialVersionInput {
                original_path: &rel_path.to_string_lossy(),
                file_name: "original.html",
                mime_type: Some("text/html"),
                file_size,
                sha256: &sha256,
            },
        );
        let (material, version) = match created {
            Ok(v) => v,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&abs_dir);
                return Err(e);
            }
        };
        self.write_parsed(material, version, parsed, false, "ueberneon-html/scraper")
    }

    /// Report for a material we already had, so the caller can say "reused".
    fn reused_report(&self, material: &Material, version: &MaterialVersion) -> ImportReport {
        let page_count = self.store.page_count(&material.id).unwrap_or(0);
        let block_count = self
            .store
            .list_blocks(&material.id)
            .map(|b| b.len() as u32)
            .unwrap_or(0);
        let section_count = self
            .store
            .list_sections(&material.id)
            .map(|s| s.len() as u32)
            .unwrap_or(0);
        ImportReport {
            material: material.clone(),
            version: version.clone(),
            reused: true,
            page_count,
            block_count,
            section_count,
            warnings: Vec::new(),
            notes: Vec::new(),
            imported_at: ueberneon_domain::Timestamp::from(chrono::Utc::now()),
        }
    }

    /// Write one parse result into a material version: blocks, chapter tree, run.
    fn write_parsed(
        &self,
        material: Material,
        version: MaterialVersion,
        parsed: ParsedDocument,
        reused: bool,
        parser_name: &str,
    ) -> Result<ImportReport> {
        let run_id =
            self.store
                .start_processing_run(&version.id, parser_name, Some(PARSER_VERSION))?;

        let mut parse_error = None;
        let mut warnings = parsed.warnings.clone();
        let notes = parsed.notes.clone();

        // Serialise first, then insert in one transaction: one commit for the
        // whole book instead of one per page.
        let mut locators = Vec::with_capacity(parsed.blocks.len());
        for block in &parsed.blocks {
            locators.push(serde_json::to_string(&block.locator)?);
        }
        let rows: Vec<ueberneon_storage::store::NewBlock<'_>> = parsed
            .blocks
            .iter()
            .zip(locators.iter())
            .map(|(block, locator)| ueberneon_storage::store::NewBlock {
                block_type: block.block_type.as_str(),
                content: block.text.as_deref(),
                locator_json: locator.as_str(),
                block_order: block.order,
            })
            .collect();
        let block_count = match self.store.add_blocks(&run_id, &rows) {
            Ok(count) => count as u32,
            Err(e) => {
                parse_error = Some(format!("写入文本块失败: {e}"));
                0
            }
        };

        // Persist the chapter tree, then attach each page to its chapter.
        let section_count = parsed.sections.len() as u32;
        if !parsed.sections.is_empty() {
            let input: Vec<(Option<String>, Option<usize>)> = parsed
                .sections
                .iter()
                .map(|s| (Some(s.title.clone()), s.parent))
                .collect();
            match self.store.insert_sections(&run_id, &input) {
                Ok(sections) => {
                    let starts: Vec<(String, u32)> = sections
                        .iter()
                        .zip(parsed.sections.iter())
                        .map(|(stored, raw)| (stored.id.clone(), raw.start_page))
                        .collect();
                    if let Err(e) = self
                        .store
                        .assign_blocks_to_sections(&run_id, &sections, &starts)
                    {
                        warnings.push(format!("章节归属失败: {e}"));
                    }
                }
                Err(e) => warnings.push(format!("写入章节树失败: {e}")),
            }
        }

        // Partial is a first-class outcome: text was extracted for most pages
        // but not all, and the material is still perfectly readable.
        let status = match &parse_error {
            Some(_) => ProcessingStatus::Partial,
            None if !warnings.is_empty() => ProcessingStatus::Partial,
            None => ProcessingStatus::Completed,
        };
        self.store
            .finish_processing_run(&run_id, status, parse_error.as_deref())?;

        Ok(ImportReport {
            page_count: parsed.blocks.len() as u32,
            material,
            version,
            reused,
            block_count,
            section_count,
            warnings,
            notes,
            imported_at: ueberneon_domain::Timestamp::from(chrono::Utc::now()),
        })
    }

    /// 这份材料该怎么读。**唯一的收口点**：界面不许再自己判 `material_type`。
    ///
    /// 返回 `None` 表示"没有能读它的实现"——界面应当如实说明并给逃生口
    /// （用外部程序打开原件），而不是假装能渲染。
    pub fn viewer_kind(&self, material_type: &str) -> Option<ViewerKind> {
        self.viewers
            .iter()
            .find(|viewer| viewer.supports(material_type))
            .map(|viewer| viewer.kind())
    }

    /// 注册表里的实现名（按注册顺序），给证据与调试用。
    pub fn viewer_names(&self) -> Vec<&'static str> {
        self.viewers.iter().map(|v| v.name()).collect()
    }

    pub fn list(&self) -> Result<Vec<(Material, u32, i64)>> {
        self.store.list_materials()
    }

    // ── 材料库分组 ────────────────────────────────────────────────────────
    //
    // 分组只是「怎么摆」：这些方法都不碰 `materials` 行，也不碰磁盘原件。

    pub fn folders(&self) -> Result<Vec<MaterialFolder>> {
        self.store.list_material_folders()
    }

    /// material_id → folder_id（None = 明确放在未分组）。界面一次性建索引。
    pub fn folder_items(&self) -> Result<std::collections::HashMap<String, Option<String>>> {
        Ok(self.store.material_folder_items()?.into_iter().collect())
    }

    pub fn create_folder(&self, parent: Option<&str>, name: &str) -> Result<MaterialFolder> {
        self.store.create_material_folder(parent, name)
    }

    pub fn rename_folder(&self, id: &str, name: &str) -> Result<()> {
        self.store.rename_material_folder(id, name)
    }

    pub fn move_folder(&self, id: &str, parent: Option<&str>) -> Result<()> {
        self.store.move_material_folder(id, parent)
    }

    pub fn delete_folder(&self, id: &str) -> Result<()> {
        self.store.delete_material_folder(id)
    }

    // ── 阅读进度 ──────────────────────────────────────────────────────────
    //
    //「读到第几页」是领域状态（关掉再开要回到原处），所以存库、不存界面偏好。

    pub fn progress(
        &self,
        material_id: &str,
    ) -> Result<Option<ueberneon_domain::MaterialProgress>> {
        self.store.material_progress(material_id)
    }

    pub fn all_progress(&self) -> Result<Vec<ueberneon_domain::MaterialProgress>> {
        self.store.all_material_progress()
    }

    pub fn set_progress(
        &self,
        material_id: &str,
        page_index: u32,
        scale: f32,
        scroll_offset: f32,
    ) -> Result<()> {
        self.store
            .set_material_progress(material_id, page_index, scale, scroll_offset)
    }

    /// 把界面偏好里遗留的页码搬进表（先到先得）。返回搬了几条。
    pub fn adopt_legacy_positions(&self, positions: &[(String, u32)]) -> Result<usize> {
        self.store.adopt_legacy_positions(positions)
    }

    /// 把材料放进分组；`folder` 为 `None` 表示退回未分组。
    pub fn file_material(&self, material_id: &str, folder: Option<&str>) -> Result<()> {
        self.store.set_material_folder(material_id, folder)
    }

    pub fn blocks(&self, material_id: &str) -> Result<Vec<MaterialBlock>> {
        self.store.list_blocks(material_id)
    }

    /// Substring search over the materials' parsed text.
    ///
    /// Capped at [`Self::SEARCH_LIMIT`]: an unqualified word in a long book can
    /// match thousands of blocks, and the UI can only show a list.
    pub fn search(&self, query: &str) -> Result<Vec<MaterialBlock>> {
        self.store.search_blocks(query, Self::SEARCH_LIMIT)
    }

    /// How many substring hits a plain `search` returns.
    pub const SEARCH_LIMIT: usize = 200;

    /// Ranked hybrid search with page/section context, for the reader UI.
    ///
    /// Long queries use FTS5(trigram) + BM25; 1–2 character CJK queries fall
    /// back to substring matching because trigram cannot match them at all.
    pub fn search_hits(&self, query: &str, limit: usize) -> Result<Vec<BlockHit>> {
        self.store.search_block_hits(query, limit)
    }

    /// Same search, restricted to one material — what the reader's search bar
    /// needs, since a hit only carries a page number.
    pub fn search_hits_in(
        &self,
        material_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<BlockHit>> {
        self.store
            .search_block_hits_in(Some(material_id), query, limit)
    }

    /// Chapter tree of a material (empty when the PDF has no outline).
    pub fn sections(&self, material_id: &str) -> Result<Vec<DocumentSection>> {
        self.store.list_sections(material_id)
    }

    /// Absolute path of a material's original file, for the PDF renderer.
    pub fn original_file(&self, material_id: &str) -> Result<Option<PathBuf>> {
        let Some(version) = self.store.latest_version(material_id)? else {
            return Ok(None);
        };
        Ok(Some(self.store.original_path(&version)))
    }
}

// ── helpers ────────────────────────────────────────────────────────────────

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default()
}

/// Trust content, not just the extension: anything that isn't a PDF is refused
/// before it can reach the parser.
fn mime_for(path: &Path) -> Result<&'static str> {
    let ext = extension_of(path);
    match ext.as_str() {
        ".pdf" => Ok("application/pdf"),
        other => Err(anyhow!(
            "目前只支持 PDF 导入（收到 {other:?}）。DOCX/EPUB 在后续阶段接入。"
        )),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod viewer_tests {
    use super::*;
    use std::prelude::v1::test;

    fn service() -> MaterialService {
        MaterialService::new(Arc::new(Store::open_in_memory().unwrap()))
    }

    /// 读法是**一个**收口点定的：界面不再各处判 `material_type`。
    #[test]
    fn the_registry_decides_how_a_material_is_read() {
        let m = service();
        assert_eq!(m.viewer_kind("pdf"), Some(ViewerKind::Paged));
        assert_eq!(m.viewer_kind("web_snapshot"), Some(ViewerKind::Text));
        // 还没有实现的类型：如实返回 None，界面要显示逃生口而不是假装能读。
        assert_eq!(m.viewer_kind("pptx"), None);
        assert_eq!(m.viewer_kind("docx"), None);
        assert_eq!(m.viewer_names(), vec!["pdf", "text"]);
    }

    /// 新增一种材料＝写一个实现挂进注册表，别处一行都不用改。
    #[test]
    fn adding_a_viewer_is_a_registry_entry() {
        struct SlidesViewer;
        impl MaterialViewer for SlidesViewer {
            fn name(&self) -> &'static str {
                "slides"
            }
            fn supports(&self, material_type: &str) -> bool {
                material_type == "pptx"
            }
            fn kind(&self) -> ViewerKind {
                ViewerKind::Paged
            }
        }
        let mut m = service();
        assert_eq!(m.viewer_kind("pptx"), None);
        m.viewers.push(Arc::new(SlidesViewer));
        assert_eq!(m.viewer_kind("pptx"), Some(ViewerKind::Paged));
        assert_eq!(m.viewer_names(), vec!["pdf", "text", "slides"]);
    }
}
