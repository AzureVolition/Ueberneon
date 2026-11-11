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

use gpui_kit::Image;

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
pub struct RenderedPage {
    pub index: u32,
    pub image: Arc<Image>,
    /// Raw PNG bytes, kept so a selection can be cropped and sent to OCR.
    pub png: Arc<Vec<u8>>,
    /// Displayed size in CSS pixels.
    pub width: f32,
    pub height: f32,
    /// Glyph boxes in the same coordinate space as `width`/`height`.
    pub chars: Arc<Vec<CharBox>>,
    /// CSS pixels per PDF point. Line geometry from the importer is stored in
    /// points, so painting it needs this factor.
    pub scale: f32,
}

/// Render one page and extract its glyph boxes.
///
/// `scale` is the display scale (1.0 = 72 dpi points).
pub fn render_page(
    doc: &ueberneon_pdf::PdfDocument,
    index: u32,
    scale: f32,
) -> Result<RenderedPage, String> {
    let png = doc
        .render_page_png(index, scale)
        .map_err(|e| format!("渲染第 {} 页失败: {e}", index + 1))?;
    let (width_pt, height_pt) = doc
        .page_size(index)
        .map_err(|e| format!("读取页面尺寸失败: {e}"))?;
    let raw_chars = doc
        .page_text_chars(index)
        .map_err(|e| format!("读取文字层失败: {e}"))?;

    // PDFium reports boxes in PDF space: points, origin bottom-left. Flip to
    // CSS space (pixels, origin top-left) once, here, so hit-testing and
    // painting share one coordinate system.
    let chars = raw_chars
        .into_iter()
        .filter(|c| !c.ch.is_control())
        .map(|c| CharBox {
            ch: c.ch,
            x: (c.left as f32) * scale,
            y: (height_pt - c.top as f32) * scale,
            w: ((c.right - c.left) as f32 * scale).max(1.0),
            h: ((c.top - c.bottom) as f32 * scale).max(1.0),
        })
        .collect::<Vec<_>>();
    // Reorder into human reading order so multi-column pages select correctly.
    let chars = in_reading_order(chars, width_pt * scale);

    Ok(RenderedPage {
        index,
        image: Arc::new(Image::from_bytes(gpui_kit::ImageFormat::Png, png.clone())),
        png: Arc::new(png),
        width: width_pt * scale,
        height: height_pt * scale,
        chars: Arc::new(chars),
        scale,
    })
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
/// `dpi_scale` converts page-local CSS pixels back to bitmap pixels — the
/// bitmap is rendered at exactly the display size, so they match, but the
/// parameter keeps the intent explicit.
pub fn crop_selection_png(
    page: &RenderedPage,
    selection: &Selection,
    padding: f32,
) -> Option<(Vec<u8>, u32, u32)> {
    let (x, y, w, h) = selection_bounds(page, selection)?;
    let image = image::load_from_memory(page.png.as_slice())
        .ok()?
        .to_rgba8();
    let (img_w, img_h) = image.dimensions();

    let x0 = (x - padding).max(0.0) as u32;
    let y0 = (y - padding).max(0.0) as u32;
    let x1 = ((x + w + padding).min(img_w as f32)).max(0.0) as u32;
    let y1 = ((y + h + padding).min(img_h as f32)).max(0.0) as u32;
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
    use super::*;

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
            image: Arc::new(Image::from_bytes(gpui_kit::ImageFormat::Png, Vec::new())),
            png: Arc::new(Vec::new()),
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
            image: Arc::new(Image::from_bytes(gpui_kit::ImageFormat::Png, Vec::new())),
            png: Arc::new(Vec::new()),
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
