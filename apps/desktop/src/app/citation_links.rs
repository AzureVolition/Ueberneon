//! 只对回答正文中的材料标记建链接，原文和分节的字节偏移保持不变。
use super::{ContextSource, SourceKind};
use markdown::mdast::Node;
use std::ops::Range;
use std::sync::Arc;

// 保持 citations_json 数组可由旧版读取。旧回答从未约定正文编号，不能猜位置。
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct StoredCitation<T> {
    #[serde(flatten)]
    pub source: T,
    #[serde(default)]
    pub inline_numbered: bool,
}

pub(super) fn encode(sources: &[ContextSource]) -> serde_json::Result<String> {
    serde_json::to_string(
        &sources
            .iter()
            .map(|source| StoredCitation {
                source,
                inline_numbered: true,
            })
            .collect::<Vec<_>>(),
    )
}

#[derive(Clone, Default)]
pub(super) struct CitationLinks {
    markers: Vec<(Range<usize>, usize)>,
    sources: Arc<[ContextSource]>,
    unmarked: Vec<usize>,
}

impl CitationLinks {
    // 同一轮的正文可分布在工具调用前后，来源卡片只挂在末条。
    pub(super) fn bind_round(replies: &mut [super::RenderedTurn]) {
        let Some(last) = replies.last() else { return };
        let sources: Arc<[ContextSource]> = last
            .citations
            .iter()
            .filter(|s| {
                s.kind == SourceKind::MaterialPage && s.material_id.is_some() && s.page.is_some()
            })
            .cloned()
            .collect();
        if sources.is_empty() {
            return;
        }
        let mut unmarked: Vec<_> = sources.iter().map(|s| s.index).collect();
        for turn in replies.iter_mut() {
            turn.links = Self::new(&turn.content, sources.clone());
            unmarked.retain(|n| !turn.links.contains(*n));
        }
        if let Some(last) = replies.last_mut() {
            last.links.unmarked = unmarked;
        }
    }

    pub(super) fn missing(&self, index: usize) -> bool {
        self.unmarked.contains(&index)
    }

    pub(super) fn has_markers(&self) -> bool {
        !self.markers.is_empty()
    }

    pub(super) fn target(&self, index: usize) -> Option<&ContextSource> {
        self.sources
            .iter()
            .find(|s| s.index == index && self.contains(index))
    }

    fn new(text: &str, sources: Arc<[ContextSource]>) -> Self {
        let mut links = Self {
            sources,
            ..Default::default()
        };
        if links.sources.is_empty() || !text.contains('[') {
            return links;
        }
        let mut options = markdown::ParseOptions::gfm();
        options.constructs.math_text = true;
        options.constructs.math_flow = true;
        // 将另外两种公式定界符等长替换，保留原文的字节偏移。
        let parsed = ["\\(", "\\)", "\\[", "\\]"]
            .iter()
            .fold(text.to_owned(), |s, d| s.replace(*d, "$$"));
        if let Ok(root) = markdown::to_mdast(&parsed, &options) {
            links.collect(&root, text);
        }
        links
    }

    fn collect(&mut self, node: &Node, text: &str) {
        match node {
            Node::Link(_) | Node::LinkReference(_) | Node::Heading(_) => {}
            Node::Text(t) => {
                let Some(pos) = &t.position else { return };
                let raw = &text[pos.start.offset..pos.end.offset];
                for (at, _) in raw.match_indices('[') {
                    if raw[..at].ends_with('\\') {
                        continue;
                    }
                    let digits = raw[at + 1..].bytes().take_while(u8::is_ascii_digit).count();
                    let end = at + 1 + digits;
                    if raw.as_bytes().get(end) != Some(&b']') {
                        continue;
                    }
                    let Ok(index) = raw[at + 1..end].parse::<usize>() else {
                        continue;
                    };
                    if self.sources.iter().any(|s| s.index == index) {
                        self.markers
                            .push((pos.start.offset + at..pos.start.offset + end + 1, index));
                    }
                }
            }
            _ => {
                if let Some(children) = node.children() {
                    for child in children {
                        self.collect(child, text);
                    }
                }
            }
        }
    }

    pub(super) fn contains(&self, n: usize) -> bool {
        self.markers.iter().any(|(_, index)| *index == n)
    }

    pub(super) fn markdown(&self, text: &str, offset: usize) -> String {
        let mut output = String::new();
        let mut cursor = 0;
        for (span, index) in &self.markers {
            if span.start >= offset && span.end <= offset + text.len() {
                output.push_str(&text[cursor..span.start - offset]);
                output.push_str(&format!("[[{index}]](ueberneon-cite:{index})"));
                cursor = span.end - offset;
            }
        }
        output.push_str(&text[cursor..]);
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_material_markers_in_prose_become_links() {
        let sources = [1, 2, 3].map(|index| ContextSource {
            index,
            kind: SourceKind::MaterialPage,
            material_id: Some("book".into()),
            title: "书".into(),
            snippet: String::new(),
            page: Some(index as u32),
            concept_id: None,
            span: None,
        });
        let text = "甲[1][2]，再引[1]。[8] `[3]` $x[3]$ \\(a[3]\\) [3](https://example.org)\n\n```rs\n[3]\n```";
        let links = CitationLinks::new(text, sources.clone().into());
        let md = links.markdown(text, 0);
        // 不能用反斜杠转义方括号，公式预处理器会将其视为独立公式。
        let formula_count = |s: &str| {
            ueberneon_math::latex::split(s)
                .into_iter()
                .filter(|part| matches!(part, ueberneon_math::latex::Segment::Formula { .. }))
                .count()
        };
        assert_eq!(formula_count(&md), formula_count(text));
        assert!(!links.contains(3));
        assert_eq!(md.matches("ueberneon-cite:").count(), 3, "{md}");
        assert!(md.contains("[8]"));
        let root = markdown::to_mdast(&md, &markdown::ParseOptions::gfm()).unwrap();
        let nodes = root.children().unwrap()[0].children().unwrap();
        let labels: Vec<_> = nodes
            .iter()
            .filter_map(|n| match n {
                Node::Link(l) if l.url.starts_with("ueberneon-cite:") => Some(n.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(labels, ["[1]", "[2]", "[1]"]);
        assert!(!CitationLinks::new("甲[", sources.into()).contains(1));
    }
}
