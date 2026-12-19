//! 引用：从阅读器里选出的一段原文，连同它的位置一起带进对话。
//!
//! 属于 **AI 层**，不属于阅读核心：阅读核心只交出"选了哪些字、在第几页、
//! 行框在哪"（`ReaderState::selection_excerpt`），把它变成 `ContextSource`
//! 是这一层的事。这样阅读器不知道什么叫"对话"，而对话也不必懂 PDF 几何。

use ueberneon_agent::chat::{ContextSource, MaterialSpan, SourceKind};
use ueberneon_material::Rect;

/// 一枚引用。位置有两份用途不同的信息：
///
/// - `block_id` + `range`：给模型定位（它能据此再按页读原文），进请求；
/// - `rects`：页面 pt 的矩形，给界面高亮用，**不进请求**（模型读不懂 pt 数字）。
#[derive(Clone, Debug)]
pub struct Quote {
    pub material_id: String,
    pub title: String,
    /// 1 起。
    pub page: u32,
    pub text: String,
    pub block_id: Option<String>,
    pub range: Option<(usize, usize)>,
    pub rects: Vec<Rect>,
}

/// 一次最多带这么多字进请求：三击整栏会选一大段，全塞进去只会挤掉历史。
pub(crate) const QUOTE_MAX_CHARS: usize = 6000;

impl Quote {
    /// 请求里那一格：位置写在一行抬头里，原文跟在后面。
    pub(crate) fn snippet(&self) -> String {
        let mut locator = format!("〔第 {} 页 · material={}", self.page, self.material_id);
        if let Some(block) = &self.block_id {
            locator.push_str(&format!(" · 块 {block}"));
        }
        if let Some((start, end)) = self.range {
            locator.push_str(&format!(" · 字符 {start}–{end}"));
        }
        locator.push('〕');

        let mut text: String = self.text.chars().take(QUOTE_MAX_CHARS).collect();
        let truncated = self.text.chars().count() > QUOTE_MAX_CHARS;
        text = text.trim().to_string();
        let body = if truncated {
            format!("\"{text}…\"（已截断：只带前 {QUOTE_MAX_CHARS} 字）")
        } else {
            format!("\"{text}\"")
        };
        format!("{locator}\n{body}")
    }
}

/// 引用 → 请求里的来源。位置（块 id + 字符区间 + 行框）随 `span` 一起带走，
/// 于是回答里的 citation chip 与引用是同一套坐标。
pub(crate) fn quotes_as_sources(quotes: &[Quote], start_index: usize) -> Vec<ContextSource> {
    quotes
        .iter()
        .enumerate()
        .filter_map(|(offset, quote)| {
            let span = match (&quote.block_id, quote.range) {
                (Some(block_id), Some((start, end))) => Some(MaterialSpan {
                    block_id: block_id.clone(),
                    start,
                    end,
                    rects: quote.rects.clone(),
                }),
                _ => None,
            };
            Some(ContextSource {
                index: start_index + offset + 1,
                kind: SourceKind::MaterialPage,
                title: format!("{}（引用）", quote.title),
                snippet: quote.snippet(),
                material_id: Some(quote.material_id.clone()),
                page: Some(quote.page),
                concept_id: None,
                span,
            })
        })
        .collect()
}

/// 在某一页的块里找到这段文字，给出块 id 与块内字符区间。
///
/// 选区来自页面的取文流，块的 `content` 也是同一份取文流，所以直接找子串；
/// 用**字符**下标（不是字节），与 `map_span_to_lines` 的口径一致。
pub(crate) fn locate_in_blocks(
    blocks: &[ueberneon_domain::MaterialBlock],
    text: &str,
) -> Option<(String, usize, usize)> {
    let needle: Vec<char> = text.trim().chars().collect();
    if needle.is_empty() {
        return None;
    }
    for block in blocks {
        let Some(content) = block.content.as_deref() else {
            continue;
        };
        let hay: Vec<char> = content.chars().collect();
        if needle.len() > hay.len() {
            continue;
        }
        for start in 0..=(hay.len() - needle.len()) {
            if hay[start..start + needle.len()] == needle[..] {
                return Some((block.id.clone(), start, start + needle.len()));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(id: &str, content: &str) -> ueberneon_domain::MaterialBlock {
        ueberneon_domain::MaterialBlock {
            id: id.to_string(),
            processing_run_id: "run-1".to_string(),
            block_type: "paragraph".into(),
            content: Some(content.to_string()),
            locator_json: "{}".into(),
            block_order: 0,
        }
    }

    fn quote(block_id: Option<&str>, range: Option<(usize, usize)>) -> Quote {
        Quote {
            material_id: "mat-1".into(),
            title: "线性代数".into(),
            page: 12,
            text: "特征值必须配非零向量".into(),
            block_id: block_id.map(str::to_string),
            range,
            rects: Vec::new(),
        }
    }

    /// 引用把**块 id 与字符区间**带进请求：模型据此能回到原文核对。
    #[test]
    fn a_quote_carries_its_block_range() {
        let blocks = vec![block("b7", "定义：特征值必须配非零向量，否则等式无信息。")];
        let (id, start, end) =
            locate_in_blocks(&blocks, "特征值必须配非零向量").expect("这段来自同一页的块正文");
        assert_eq!(id, "b7");
        // 下标是**字符**下标（与 `map_span_to_lines` 同口径），不是字节。
        let chars: Vec<char> = blocks[0].content.as_deref().unwrap().chars().collect();
        assert_eq!(
            chars[start..end].iter().collect::<String>(),
            "特征值必须配非零向量"
        );

        let sources = quotes_as_sources(&[quote(Some("b7"), Some((start, end)))], 0);
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].kind, SourceKind::MaterialPage);
        assert_eq!(sources[0].page, Some(12));
        assert!(sources[0].snippet.contains("material=mat-1"));
        let span = sources[0].span.as_ref().expect("引用要带 span");
        assert_eq!(span.block_id, "b7");
        assert_eq!((span.start, span.end), (start, end));
        assert!(
            sources[0].snippet.contains("块 b7") && sources[0].snippet.contains("第 12 页"),
            "抬头要写清位置：{}",
            sources[0].snippet
        );
    }

    /// 找不到块时仍然能引用，只是没有精确区间——不许因此丢内容。
    #[test]
    fn a_quote_without_a_block_still_lands() {
        let sources = quotes_as_sources(&[quote(None, None)], 3);
        assert_eq!(sources.len(), 1);
        assert!(sources[0].span.is_none());
        assert_eq!(sources[0].index, 4, "序号接在检索来源之后");
        assert!(sources[0].snippet.contains("特征值必须配非零向量"));
    }

    /// 三击整栏会选一大段：进请求的字数要有上限，并明确标注被截断。
    #[test]
    fn a_huge_quote_is_truncated_and_says_so() {
        let mut huge = quote(None, None);
        huge.text = "一".repeat(QUOTE_MAX_CHARS + 50);
        let snippet = huge.snippet();
        assert!(snippet.contains("已截断"), "截断必须写在请求里：{snippet}");
        assert_eq!(
            snippet.chars().filter(|c| *c == '一').count(),
            QUOTE_MAX_CHARS
        );
    }
}
