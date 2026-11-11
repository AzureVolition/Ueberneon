//! Finding formulas in Markdown text.
//!
//! The reader re-writes a page body so each formula becomes an image, which
//! means this scan has to be **conservative**: a false positive destroys prose
//! (a price, a `$` in a shell snippet), while a false negative merely leaves the
//! LaTeX source visible — the state the app was in before any of this existed.
//!
//! Delimiters: `$…$` and `\(…\)` inline, `$$…$$` and `\[…\]` display.
//! Code — fenced blocks and inline spans — is passed through untouched, because
//! that is where literal `$` lives.

/// A piece of the document: prose, or a formula to typeset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    Formula { tex: String, display: bool },
}

/// Split `source` into prose and formulas.
///
/// Returns segments in document order; concatenating the text back together
/// with the formulas is lossless (the delimiters are not part of either side).
pub fn split(source: &str) -> Vec<Segment> {
    let bytes = source.as_bytes();
    let mut out: Vec<Segment> = Vec::new();
    let mut text = String::new();
    let mut i = 0;

    while i < bytes.len() {
        // Fenced code block: copy the whole thing, fences included.
        if at_line_start(source, i)
            && let Some(fence) = fence_at(source, i)
        {
            let end = fence_end(source, i, fence).unwrap_or(bytes.len());
            text.push_str(&source[i..end]);
            i = end;
            continue;
        }

        // Inline code span: `…` or ``…``. Copy through the closing run.
        if bytes[i] == b'`' {
            let ticks = run_length(bytes, i, b'`');
            if let Some(end) = find_ticks(source, i + ticks, ticks) {
                text.push_str(&source[i..end]);
                i = end;
                continue;
            }
            // No closing run: it is just a backtick.
            text.push('`');
            i += 1;
            continue;
        }

        // Escapes: `\$` is a literal dollar sign, not a delimiter.
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'(' => {
                    if let Some(end) = source[i + 2..].find("\\)") {
                        push_formula(&mut out, &mut text, &source[i + 2..i + 2 + end], false);
                        i = i + 2 + end + 2;
                        continue;
                    }
                }
                b'[' => {
                    if let Some(end) = source[i + 2..].find("\\]") {
                        push_formula(&mut out, &mut text, &source[i + 2..i + 2 + end], true);
                        i = i + 2 + end + 2;
                        continue;
                    }
                }
                _ => {
                    // Any other escape is prose (`\lambda`, `\\`, `\$`).
                    let end = next_char_boundary(source, i + 2);
                    text.push_str(&source[i..end]);
                    i = end;
                    continue;
                }
            }
        }

        if bytes[i] == b'$' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'$' {
                if let Some(end) = source[i + 2..].find("$$") {
                    let tex = &source[i + 2..i + 2 + end];
                    if !tex.trim().is_empty() {
                        push_formula(&mut out, &mut text, tex, true);
                        i = i + 2 + end + 2;
                        continue;
                    }
                }
            } else if let Some(end) = inline_math_end(source, i) {
                push_formula(&mut out, &mut text, &source[i + 1..end], false);
                i = end + 1;
                continue;
            }
        }

        let end = next_char_boundary(source, i + 1);
        text.push_str(&source[i..end]);
        i = end;
    }

    if !text.is_empty() {
        out.push(Segment::Text(text));
    }
    out
}

fn push_formula(out: &mut Vec<Segment>, text: &mut String, tex: &str, display: bool) {
    if !text.is_empty() {
        out.push(Segment::Text(std::mem::take(text)));
    }
    let tex = tex.trim().to_string();
    if !tex.is_empty() {
        out.push(Segment::Formula { tex, display });
    }
}

/// Byte offset of the closing `$` of an inline formula starting at `open`.
///
/// The rule is deliberately strict: nothing may follow the opening `$` but
/// content (no space), the closing `$` must not be preceded by a space, and an
/// inline formula cannot span a blank line. `$5 到 $10` is money, not math.
fn inline_math_end(source: &str, open: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let start = open + 1;
    if start >= bytes.len() {
        return None;
    }
    if bytes[start] == b'$' || bytes[start].is_ascii_whitespace() {
        return None;
    }
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i = next_char_boundary(source, i + 2);
                continue;
            }
            b'$' => {
                if i == start {
                    return None;
                }
                if bytes[i - 1].is_ascii_whitespace() {
                    return None;
                }
                return Some(i);
            }
            b'\n' => {
                // A blank line ends the paragraph; an inline formula cannot span one.
                if source[i..].starts_with("\n\n") || source[i..].starts_with("\n \n") {
                    return None;
                }
                i += 1;
            }
            _ => i = next_char_boundary(source, i + 1),
        }
    }
    None
}

fn at_line_start(source: &str, index: usize) -> bool {
    source[..index].rfind('\n').map(|p| p + 1) == Some(index) || index == 0
}

/// A fence opening at `index`, as (character, run length).
fn fence_at(source: &str, index: usize) -> Option<(u8, usize)> {
    let bytes = source.as_bytes();
    let byte = *bytes.get(index)?;
    if byte != b'`' && byte != b'~' {
        return None;
    }
    let run = run_length(bytes, index, byte);
    if run < 3 {
        return None;
    }
    Some((byte, run))
}

/// End offset (exclusive) of the fenced block opened at `index`.
fn fence_end(source: &str, index: usize, (byte, run): (u8, usize)) -> Option<usize> {
    let mut cursor = index;
    while let Some(offset) = source[cursor..].find('\n') {
        let line_start = cursor + offset + 1;
        let line_end = source[line_start..]
            .find('\n')
            .map(|o| line_start + o)
            .unwrap_or(source.len());
        let line = &source[line_start..line_end];
        let trimmed = line.trim_end();
        let closes = trimmed.len() >= run && trimmed.bytes().all(|b| b == byte);
        if closes {
            return Some(line_end);
        }
        cursor = line_start;
        if line_start >= source.len() {
            break;
        }
    }
    None
}

fn run_length(bytes: &[u8], index: usize, byte: u8) -> usize {
    bytes[index..].iter().take_while(|b| **b == byte).count()
}

fn find_ticks(source: &str, from: usize, ticks: usize) -> Option<usize> {
    let needle = "`".repeat(ticks);
    source[from..].find(&needle).map(|o| from + o + ticks)
}

fn next_char_boundary(source: &str, index: usize) -> usize {
    let mut index = index.min(source.len());
    while index < source.len() && !source.is_char_boundary(index) {
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(segments: &[Segment]) -> String {
        segments
            .iter()
            .map(|segment| match segment {
                Segment::Text(text) => text.clone(),
                Segment::Formula { .. } => String::new(),
            })
            .collect()
    }

    fn formulas(segments: &[Segment]) -> Vec<(String, bool)> {
        segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Formula { tex, display } => Some((tex.clone(), *display)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn inline_and_display_delimiters_are_both_found() {
        let segments = split("特征值是 $\\det(A-\\lambda I)=0$ 的解，$$\\frac{a}{b}$$");
        assert_eq!(
            formulas(&segments),
            vec![
                ("\\det(A-\\lambda I)=0".to_string(), false),
                ("\\frac{a}{b}".to_string(), true),
            ]
        );
    }

    #[test]
    fn latex_bracket_forms_are_found() {
        let segments = split("行内 \\(a+b\\)，独立 \\[c+d\\]");
        assert_eq!(
            formulas(&segments),
            vec![("a+b".to_string(), false), ("c+d".to_string(), true)]
        );
    }

    #[test]
    fn fences_and_inline_code_keep_their_dollars() {
        let source = "```sh\nfor f in $HOME; do echo $f; done\n```\n\n`$x$` 与 $y$";
        let segments = split(source);
        assert_eq!(formulas(&segments), vec![("y".to_string(), false)]);
        let text = text_of(&segments);
        assert!(
            text.contains("$HOME"),
            "shell variables must survive: {text:?}"
        );
        assert!(text.contains("`$x$`"), "inline code must survive: {text:?}");
    }

    #[test]
    fn prices_are_not_formulas() {
        // `$5 到 $10`: the closing candidate is preceded by a space, so it is prose.
        let segments = split("价格 $5 到 $10 之间");
        assert!(formulas(&segments).is_empty(), "{segments:?}");
    }

    #[test]
    fn an_unclosed_dollar_stays_text() {
        let segments = split("只有一半 $\\lambda");
        assert!(formulas(&segments).is_empty());
        assert_eq!(text_of(&segments), "只有一半 $\\lambda");
    }

    #[test]
    fn escaped_dollar_is_literal() {
        let segments = split("价格 \\$5 固定");
        assert!(formulas(&segments).is_empty(), "{segments:?}");
    }

    #[test]
    fn unclosed_fence_does_not_swallow_the_scan() {
        // No closing fence: everything after it is code, and nothing panics.
        let segments = split("```\n$x$");
        assert!(formulas(&segments).is_empty());
    }

    #[test]
    fn empty_formulas_are_dropped() {
        let segments = split("$$ $$ 和 $ $");
        assert!(formulas(&segments).is_empty(), "{segments:?}");
    }

    #[test]
    fn multibyte_text_around_formulas_is_preserved() {
        let segments = split("设 $v$ 是特征向量，λ 为特征值。");
        assert_eq!(formulas(&segments), vec![("v".to_string(), false)]);
        assert_eq!(text_of(&segments), "设  是特征向量，λ 为特征值。");
    }
}
