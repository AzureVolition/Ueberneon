//! Tolerant extraction of a JSON value out of model output.
//!
//! Models wrap JSON in code fences, prepend "好的，以下是抽取结果：", or answer
//! with a bare array instead of the envelope we asked for. All of that is
//! cosmetic, so it must not turn into a failed run.
//!
//! This lived as four near-identical copies (one per workflow) that had drifted:
//! two accepted a top-level array, two only a top-level object, so the same model
//! behaviour succeeded in one workflow and failed in another. One implementation,
//! one behaviour.

/// Cut the first balanced `{…}` or `[…]` out of a model response.
///
/// Starts at whichever of `{` / `[` appears first, and tracks string state so a
/// brace inside a string (`"集合 {a,b}"`) neither opens nor closes a block.
///
/// Trade-off, stated explicitly: if a preamble contains a stray `[` (e.g. a
/// citation marker) *before* the JSON object, the scan starts there and the
/// result will not parse. Preferring `{` would break the far more common case of
/// a bare top-level array, which is what several prompts actually get back.
pub fn extract_json_block(raw: &str) -> Option<String> {
    let chars: Vec<char> = raw.chars().collect();
    let start = chars.iter().position(|c| *c == '{' || *c == '[')?;
    let open = chars[start];
    let close = if open == '{' { '}' } else { ']' };

    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in chars.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if *ch == '\\' {
                escaped = true;
            } else if *ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            c if *c == open => depth += 1,
            c if *c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(chars[start..=i].iter().collect());
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulls_json_out_of_a_fenced_answer() {
        let raw = "好的，以下是抽取结果：\n```json\n{\"concepts\":[]}\n```\n希望有帮助。";
        assert_eq!(
            extract_json_block(raw).as_deref(),
            Some("{\"concepts\":[]}")
        );
    }

    #[test]
    fn accepts_a_bare_top_level_array() {
        let raw = "结果：[{\"title\":\"向量空间\"}]";
        assert_eq!(
            extract_json_block(raw).as_deref(),
            Some("[{\"title\":\"向量空间\"}]")
        );
    }

    #[test]
    fn braces_and_brackets_inside_strings_do_not_count() {
        let raw = r#"前言 {"title":"集合 {a,b} 与 [x]","n":1} 后记"#;
        assert_eq!(
            extract_json_block(raw).as_deref(),
            Some(r#"{"title":"集合 {a,b} 与 [x]","n":1}"#)
        );
    }

    /// Escaped quotes must not be mistaken for the end of a string.
    #[test]
    fn escaped_quotes_keep_the_string_open() {
        let raw = r#"{"title":"他说 \"好的\" 然后 {\"x\":1}"}"#;
        let block = extract_json_block(raw).unwrap();
        assert!(block.starts_with("{\"title\""));
        assert!(block.ends_with("}"));
        assert!(serde_json::from_str::<serde_json::Value>(&block).is_ok());
    }

    #[test]
    fn nothing_to_extract_is_none() {
        assert_eq!(extract_json_block("完全没有 JSON"), None);
        assert_eq!(extract_json_block("{\"unbalanced\": "), None);
    }
}
