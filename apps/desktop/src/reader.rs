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
    /// Displayed size in CSS pixels.
    pub width: f32,
    pub height: f32,
    /// Glyph boxes in the same coordinate space as `width`/`height`.
    pub chars: Arc<Vec<CharBox>>,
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

    Ok(RenderedPage {
        index,
        image: Arc::new(Image::from_bytes(gpui_kit::ImageFormat::Png, png)),
        width: width_pt * scale,
        height: height_pt * scale,
        chars: Arc::new(chars),
    })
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
        let pages = vec![page(0, grid())];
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
        let pages = vec![page(0, grid())];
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
        let pages = vec![page(0, grid()), page(1, grid())];
        let sel = Selection::new(Pos { page: 0, ch: 0 }, Pos { page: 1, ch: 3 });
        assert!(!selection_rects(&pages[0], &sel).is_empty());
        assert!(!selection_rects(&pages[1], &sel).is_empty());
    }
}
