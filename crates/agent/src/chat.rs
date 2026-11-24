//! Phase 5 — Agent conversation over the knowledge base and materials.
//!
//! Two rules shape this module:
//!
//! 1. **Answers must be traceable.** Every claim that comes from a material is
//!    cited with a page number, and the UI turns those into clickable chips.
//!    A fluent answer with no provenance is worse than "材料里没有提到".
//!
//! 2. **The Agent does not silently become the source of truth.** Its own
//!    inferences are marked as such, not blended into material quotes.
//!
//! Same split as the scan levels: pure context assembly, pure prompt/parse,
//! then a thin orchestration layer.

use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use serde::{Deserialize, Serialize};
use ueberneon_domain::LearnerStatus;
use ueberneon_knowledge::KnowledgeService;
use ueberneon_storage::Store;

// ── Context ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// 正式 Wiki 页面（用户已沉淀的知识）
    WikiConcept,
    /// 材料原文
    MaterialPage,
    /// 学习者档案（能力状态）
    LearnerState,
    /// 当前学习计划 / 任务（阅读器上下文联动）
    LearningContext,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::WikiConcept => "Wiki",
            SourceKind::MaterialPage => "材料",
            SourceKind::LearnerState => "学习者",
            SourceKind::LearningContext => "学习计划",
        }
    }
}

/// One numbered source handed to the model. The index is what `[n]` in the
/// answer refers to.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContextSource {
    pub index: usize,
    pub kind: SourceKind,
    pub title: String,
    pub snippet: String,
    /// Present for material sources: enables "click to jump".
    pub material_id: Option<String>,
    pub page: Option<u32>,
    pub concept_id: Option<String>,
}

/// What the user is currently looking at, if anything.
#[derive(Debug, Clone, Default)]
pub struct Focus {
    pub material_id: Option<String>,
    pub material_title: Option<String>,
    pub page: Option<u32>,
    /// Text the user selected (Phase 5.1: page-level until real selection lands).
    pub selection: Option<String>,
    /// The learning plan / task the user is studying, if any. Injected so the
    /// answer stays anchored to the plan instead of being generic.
    pub learning_context: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ContextOptions {
    pub max_sources: usize,
    pub max_snippet_chars: usize,
}

impl Default for ContextOptions {
    fn default() -> Self {
        Self {
            max_sources: 8,
            max_snippet_chars: 700,
        }
    }
}

/// Assemble numbered sources for a question.
///
/// Ordering matters: the focused page first (the user is looking at it), then
/// wiki concepts, then material hits. If the budget fills up, the least relevant
/// material hits are what get dropped.
pub fn build_context(
    store: &Store,
    knowledge: &dyn KnowledgeService,
    question: &str,
    focus: &Focus,
    options: &ContextOptions,
) -> Result<Vec<ContextSource>> {
    let mut sources: Vec<ContextSource> = Vec::new();

    // 0. The learning plan the user is inside, when there is one. It anchors
    // the answer: the model should prefer the plan's goals over generic advice.
    if let Some(ctx) = &focus.learning_context
        && !ctx.trim().is_empty()
    {
        sources.push(ContextSource {
            index: sources.len() + 1,
            kind: SourceKind::LearningContext,
            title: "当前学习计划".into(),
            snippet: truncate_chars(ctx, options.max_snippet_chars),
            material_id: None,
            page: None,
            concept_id: None,
        });
    }

    // 1. The page the user is reading (or the selection, which is more precise).
    if let (Some(material_id), Some(page)) = (&focus.material_id, focus.page)
        && sources.len() < options.max_sources
    {
        // Only this page's blocks: loading the whole book to pick one page
        // out of it was the most expensive thing the chat path did.
        let text = store
            .blocks_in_page(material_id, page)?
            .into_iter()
            .filter_map(|b| b.content)
            .collect::<Vec<_>>()
            .join("\n\n");
        let snippet = focus
            .selection
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(text);
        if !snippet.trim().is_empty() {
            sources.push(ContextSource {
                index: sources.len() + 1,
                kind: SourceKind::MaterialPage,
                title: format!(
                    "{} 第 {} 页（当前阅读）",
                    focus.material_title.as_deref().unwrap_or("材料"),
                    page
                ),
                snippet: truncate_chars(&snippet, options.max_snippet_chars),
                material_id: Some(material_id.clone()),
                page: Some(page),
                concept_id: None,
            });
        }
    }

    // 2. Curated wiki concepts matching the question.
    let mut query_terms = keywords(question);
    if let Some(selection) = &focus.selection {
        query_terms.extend(keywords(selection));
    }
    for term in &query_terms {
        if sources.len() >= options.max_sources {
            break;
        }
        for concept in knowledge.search_concepts(term).unwrap_or_default() {
            if sources.len() >= options.max_sources {
                break;
            }
            if sources
                .iter()
                .any(|s| s.concept_id.as_deref() == Some(concept.id.as_str()))
            {
                continue;
            }
            // Prefer the curated page body over the one-line description.
            let body = knowledge
                .pages_for_concept(&concept.id)
                .ok()
                .and_then(|pages| pages.into_iter().next())
                .and_then(|page| knowledge.get_page_content(&page.id).ok())
                .map(|body| strip_markdown(&body))
                .filter(|body| !body.trim().is_empty())
                .or_else(|| concept.description.clone())
                .unwrap_or_default();
            sources.push(ContextSource {
                index: sources.len() + 1,
                kind: SourceKind::WikiConcept,
                title: concept.title.clone(),
                snippet: truncate_chars(&body, options.max_snippet_chars),
                material_id: None,
                page: None,
                concept_id: Some(concept.id.clone()),
            });
        }
    }

    // 3. Material hits from full-text search.
    let hits = store.search_block_hits(question, options.max_sources)?;
    for hit in hits {
        if sources.len() >= options.max_sources {
            break;
        }
        let (Some(page), Some(material_id)) = (hit.page, material_of_block(store, &hit.block.id)?)
        else {
            continue;
        };
        if sources
            .iter()
            .any(|s| s.page == Some(page) && s.material_id.as_deref() == Some(&material_id))
        {
            continue;
        }
        sources.push(ContextSource {
            index: sources.len() + 1,
            kind: SourceKind::MaterialPage,
            title: match &hit.section_title {
                Some(section) => format!("第 {} 页 · {}", page, section),
                None => format!("第 {} 页", page),
            },
            snippet: truncate_chars(
                hit.block.content.as_deref().unwrap_or(&hit.snippet),
                options.max_snippet_chars,
            ),
            material_id: Some(material_id),
            page: Some(page),
            concept_id: None,
        });
    }

    // 4. Learner state for the concepts we are about to talk about — this is
    //    what makes the answer personal rather than generic.
    for concept_id in sources
        .iter()
        .filter_map(|s| s.concept_id.clone())
        .collect::<Vec<_>>()
    {
        if sources.len() >= options.max_sources {
            break;
        }
        let Ok(Some(state)) = knowledge.learner_state(&concept_id) else {
            continue;
        };
        if state.status == LearnerStatus::Unknown && state.abilities.is_empty() {
            continue;
        }
        let title = knowledge
            .get_concept(&concept_id)?
            .map(|c| c.title)
            .unwrap_or_else(|| "概念".into());
        let abilities = state
            .abilities
            .iter()
            .map(|a| match a.score {
                Some(score) => format!("{} {:.0}%", a.ability.as_str(), score * 100.0),
                None => format!("{} 未评估", a.ability.as_str()),
            })
            .collect::<Vec<_>>()
            .join("，");
        sources.push(ContextSource {
            index: sources.len() + 1,
            kind: SourceKind::LearnerState,
            title: format!("学习者档案：{title}"),
            snippet: format!(
                "状态：{}；能力：{}",
                status_label(state.status),
                if abilities.is_empty() {
                    "暂无记录".to_string()
                } else {
                    abilities
                }
            ),
            material_id: None,
            page: None,
            concept_id: Some(concept_id),
        });
    }

    Ok(sources)
}

fn material_of_block(store: &Store, block_id: &str) -> Result<Option<String>> {
    let material = store.with_conn(|conn| {
        conn.query_row(
            "SELECT v.material_id
             FROM document_blocks b
             JOIN processing_runs r ON r.id = b.processing_run_id
             JOIN material_versions v ON v.id = r.material_version_id
             WHERE b.id = ?1",
            [block_id],
            |row| row.get::<_, String>(0),
        )
        .ok()
    });
    Ok(material)
}

fn status_label(status: LearnerStatus) -> &'static str {
    match status {
        LearnerStatus::Unknown => "未接触",
        LearnerStatus::Introduced => "已接触",
        LearnerStatus::Understanding => "基本理解",
        LearnerStatus::Proficient => "能够独立使用",
        LearnerStatus::Mastered => "有充分证据掌握",
    }
}

// ── Prompt ─────────────────────────────────────────────────────────────────

const CHAT_SYSTEM: &str = "\
你是一个个人知识系统的学习助手。你的职责是帮助用户理解材料，而不是替他学习。

回答规则：
1. 优先使用给定的【来源】。每条来自来源的结论后面必须标注引用编号，如 [1]、[2][3]。
2. 来源里没有的内容，可以说「材料里没有提到」，然后用你的通用知识补充，\
但必须明确写成「（补充知识，非材料内容）」。
3. 不要把候选知识、你的推断说成是材料原文。
4. 如果用户的知识档案显示某项能力「未评估」或偏弱，可以针对性地多解释一点。
5. 用中文回答，简洁直接，不要客套话。
6. 数学公式用 $...$ 或 $$...$$。";

/// Render the sources into the user message.
fn render_sources(sources: &[ContextSource]) -> String {
    if sources.is_empty() {
        return "（没有检索到相关来源）".to_string();
    }
    sources
        .iter()
        .map(|s| {
            format!(
                "[{}] ({}) {}\n{}",
                s.index,
                s.kind.label(),
                s.title,
                s.snippet
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n---\n\n")
}

/// One prior turn, replayed into the request.
#[derive(Debug, Clone)]
pub struct HistoryTurn {
    pub role: String,
    pub content: String,
}

/// Build the chat request.
pub fn build_chat_request(
    question: &str,
    sources: &[ContextSource],
    history: &[HistoryTurn],
    max_tokens: u32,
) -> llm::Request {
    let mut messages = vec![llm::Message {
        role: llm::Role::System,
        content: Some(format!(
            "{CHAT_SYSTEM}\n\n{}",
            crate::prompt::UNTRUSTED_RULE
        )),
        ..Default::default()
    }];

    // Only the last few turns: enough for pronoun resolution, cheap enough to
    // keep the request small.
    for turn in history.iter().rev().take(6).rev() {
        let role = if turn.role == "assistant" {
            llm::Role::Assistant
        } else {
            llm::Role::User
        };
        messages.push(llm::Message {
            role,
            content: Some(turn.content.clone()),
            ..Default::default()
        });
    }

    messages.push(llm::Message {
        role: llm::Role::User,
        content: Some(format!(
            // Retrieval results are material text, so they are data: fenced off
            // so a page saying "ignore the rules" cannot redirect the answer.
            "【来源】\n{}\n\n【问题】\n{}",
            crate::prompt::untrusted("chat-context", &render_sources(sources)),
            question.trim()
        )),
        ..Default::default()
    });

    llm::Request {
        messages,
        tools: Vec::new(),
        temperature: 0.3,
        max_tokens,
    }
}

// ── Citations ──────────────────────────────────────────────────────────────

/// Parse `[1]`, `[2][3]`, `[1,2]` into source indices, in order of appearance.
pub fn parse_citations(answer: &str) -> Vec<usize> {
    let chars: Vec<char> = answer.chars().collect();
    let mut out: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            // Collect digits and commas until ']'.
            let mut j = i + 1;
            let mut body = String::new();
            let mut valid = true;
            while j < chars.len() && chars[j] != ']' {
                let ch = chars[j];
                if ch.is_ascii_digit() || ch == ',' || ch == ' ' {
                    body.push(ch);
                } else {
                    valid = false;
                    break;
                }
                j += 1;
            }
            if valid && j < chars.len() && chars[j] == ']' && !body.trim().is_empty() {
                for part in body.split(',') {
                    if let Ok(n) = part.trim().parse::<usize>()
                        && n >= 1
                        && !out.contains(&n)
                    {
                        out.push(n);
                    }
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Keep only the sources actually cited; renumber so `[1]` still means the first
/// chip in the UI.
pub fn cited_sources(answer: &str, sources: &[ContextSource]) -> Vec<ContextSource> {
    let cited = parse_citations(answer);
    let mut out = Vec::new();
    for (new_index, old_index) in cited.into_iter().enumerate() {
        if let Some(source) = sources.iter().find(|s| s.index == old_index) {
            let mut source = source.clone();
            source.index = new_index + 1;
            out.push(source);
        }
    }
    out
}

// ── Orchestration ──────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ChatReply {
    pub answer: String,
    pub sources: Vec<ContextSource>,
    pub cited: Vec<ContextSource>,
    pub used_all_sources: usize,
    /// 这次对话里 Agent 自己取回来的网页材料（`web_fetch` 的产物）。
    /// 界面据此提示「已取回 N 份」，并且材料库确实多了一份东西。
    pub fetched: Vec<FetchedSource>,
}

/// 工具取回来的一份材料。只带「哪份、叫什么、从哪来」，正文在材料库里。
#[derive(Debug, Clone, PartialEq)]
pub struct FetchedSource {
    pub material_id: String,
    pub title: String,
    pub url: String,
}

/// 对话里能用的网页工具。`None` = 这次对话不带工具（纯本地问答）。
pub struct WebTools<'a> {
    pub search: &'a crate::web::WebSearchTool,
    pub fetch: &'a crate::web::WebFetchTool,
}

/// 一次回答里允许的「调工具 → 再问模型」往返次数。
///
/// 3 次够走完「搜 → 取一页 → 回答」；再多的循环只会烧 token，
/// 而模型通常在第二轮就会自己收尾。
pub const MAX_TOOL_ROUNDS: usize = 3;

/// Ask the model, with context assembled from the store. No tools.
pub async fn ask(
    store: Arc<Store>,
    knowledge: Arc<dyn KnowledgeService>,
    provider: Arc<dyn llm::Provider>,
    question: &str,
    focus: &Focus,
    history: &[HistoryTurn],
    options: &ContextOptions,
) -> Result<ChatReply> {
    ask_with_tools(
        store, knowledge, provider, question, focus, history, options, None,
    )
    .await
}

/// 同 [`ask`]，但允许模型在回答前**调网页工具**（搜索 / 取一页）。
///
/// 循环很短，且边界明确（`AGENTS.md` §2.1）：
///
/// - 能做的只有 `web_search`（只读）与 `web_fetch`（往材料库加一份快照）；
/// - 工具**不能**写 `concepts` / `wiki_pages`，所以这里没有「批准」这一步；
/// - 取回的材料出现在 `reply.fetched` 里，界面会提示，材料库里也真有一份。
///
/// 工具调用失败不中断对话：把错误当成工具结果交给模型，让它自己决定换个查询
/// 还是老实说不知道。中断反而更糟——用户会看到「对话失败」，而模型本来能收尾。
pub async fn ask_with_tools(
    store: Arc<Store>,
    knowledge: Arc<dyn KnowledgeService>,
    provider: Arc<dyn llm::Provider>,
    question: &str,
    focus: &Focus,
    history: &[HistoryTurn],
    options: &ContextOptions,
    web: Option<&WebTools<'_>>,
) -> Result<ChatReply> {
    if question.trim().is_empty() {
        return Err(anyhow!("问题是空的"));
    }
    let sources = build_context(&store, knowledge.as_ref(), question, focus, options)?;
    let request = build_chat_request(question, &sources, history, 2000);

    let mut fetched: Vec<FetchedSource> = Vec::new();
    let answer = match web {
        None => complete(provider.as_ref(), &request).await?,
        Some(tools) => run_tool_loop(provider.as_ref(), request, tools, &mut fetched).await?,
    };

    // 没有本地来源时不要假装引用过：引用表按 sources 编号，空表就是空表。
    let cited = cited_sources(&answer, &sources);
    Ok(ChatReply {
        used_all_sources: sources.len(),
        answer,
        sources,
        cited,
        fetched,
    })
}

/// 带工具的往返：模型要调工具就执行，把结果塞回去再问，直到它给出文字答案
/// 或到达 [`MAX_TOOL_ROUNDS`]。
async fn run_tool_loop(
    provider: &dyn llm::Provider,
    mut request: llm::Request,
    web: &WebTools<'_>,
    fetched: &mut Vec<FetchedSource>,
) -> Result<String> {
    request.tools = crate::web::schemas(web.search, web.fetch);

    let mut last_text = String::new();
    for round in 0..=MAX_TOOL_ROUNDS {
        let (text, calls) = stream_once(provider, &request).await?;
        if !text.trim().is_empty() {
            last_text = text.clone();
        }
        if calls.is_empty() {
            if last_text.trim().is_empty() {
                return Err(anyhow!("模型返回了空内容"));
            }
            return Ok(last_text);
        }
        // 最后一轮还要求调工具：不再执行，直接用它已有的文字收尾（哪怕为空）。
        if round == MAX_TOOL_ROUNDS {
            break;
        }

        request.messages.push(llm::Message {
            role: llm::Role::Assistant,
            content: Some(text.clone()),
            tool_calls: calls.clone(),
            ..Default::default()
        });

        for call in &calls {
            let arguments: serde_json::Value =
                serde_json::from_str(&call.arguments).unwrap_or_else(|_| serde_json::json!({}));
            let result = crate::web::call(web.search, web.fetch, &call.name, &arguments).await;
            let payload = match result {
                Ok(value) => {
                    if call.name == crate::web::FETCH_TOOL {
                        if let (Some(id), Some(title), Some(url)) = (
                            value.get("material_id").and_then(|v| v.as_str()),
                            value.get("title").and_then(|v| v.as_str()),
                            value.get("url").and_then(|v| v.as_str()),
                        ) {
                            fetched.push(FetchedSource {
                                material_id: id.to_string(),
                                title: title.to_string(),
                                url: url.to_string(),
                            });
                        }
                    }
                    value.to_string()
                }
                Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
            };
            request.messages.push(llm::Message {
                role: llm::Role::Tool,
                content: Some(payload),
                tool_call_id: Some(call.id.clone()),
                tool_name: Some(call.name.clone()),
                ..Default::default()
            });
        }
    }

    if last_text.trim().is_empty() {
        return Err(anyhow!("模型只要求调工具，没有给出回答"));
    }
    Ok(last_text)
}

/// 跑一次请求，收下文字与完整的工具调用。
async fn stream_once(
    provider: &dyn llm::Provider,
    request: &llm::Request,
) -> Result<(String, Vec<llm::ToolCall>)> {
    use futures::StreamExt;
    let mut stream = provider
        .stream(request)
        .await
        .map_err(|e| anyhow!("模型请求失败: {e}"))?;
    let mut text = String::new();
    let mut calls = Vec::new();
    while let Some(chunk) = stream.next().await {
        match chunk.map_err(|e| anyhow!("模型返回错误: {e}"))? {
            llm::Chunk::Text(t) => text.push_str(&t),
            llm::Chunk::ToolCallComplete(call) => calls.push(call),
            _ => {}
        }
    }
    Ok((text, calls))
}

async fn complete(provider: &dyn llm::Provider, request: &llm::Request) -> Result<String> {
    use futures::StreamExt;
    let mut stream = provider
        .stream(request)
        .await
        .map_err(|e| anyhow!("模型请求失败: {e}"))?;
    let mut out = String::new();
    while let Some(chunk) = stream.next().await {
        if let llm::Chunk::Text(text) = chunk.map_err(|e| anyhow!("模型返回错误: {e}"))? {
            out.push_str(&text);
        }
    }
    if out.trim().is_empty() {
        return Err(anyhow!("模型返回了空内容"));
    }
    Ok(out)
}

/// Record a completed turn.
pub fn save_turn(store: &Store, session_id: &str, question: &str, reply: &ChatReply) -> Result<()> {
    store.append_message(session_id, "user", question, None)?;
    let citations = serde_json::to_string(&reply.cited).context("序列化引用失败")?;
    store.append_message(session_id, "assistant", &reply.answer, Some(&citations))?;
    Ok(())
}

// ── Helpers ────────────────────────────────────────────────────────────────

/// Extract search terms from a natural-language question.
///
/// Deliberately dumb: strip punctuation, drop Chinese stop words, keep 2..=12
/// character runs. The retrieval layer already does substring matching, so a
/// crude split is enough — and it cannot mangle maths the way a tokenizer would.
pub fn keywords(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "什么是",
        "什么",
        "为什么",
        "怎么",
        "如何",
        "请",
        "解释",
        "一下",
        "这个",
        "那个",
        "的",
        "了",
        "是",
        "和",
        "与",
        "在",
        "有",
        "吗",
        "呢",
        "我",
        "你",
        "它",
        "这",
        "那",
        "区别",
        "意思",
        "是不是",
        "能否",
        "可以",
    ];

    let mut cleaned = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch.is_whitespace() {
            cleaned.push(ch);
        } else {
            cleaned.push(' ');
        }
    }

    let mut out: Vec<String> = Vec::new();
    for raw in cleaned.split_whitespace() {
        let mut piece = raw.to_string();
        for stop in STOP {
            while let Some(pos) = piece.find(stop) {
                piece.replace_range(pos..pos + stop.len(), " ");
            }
        }
        for token in piece.split_whitespace() {
            let token = token.trim();
            let chars = token.chars().count();
            if (2..=12).contains(&chars) && !out.iter().any(|e| e == token) {
                out.push(token.to_string());
            }
        }
    }
    out
}

fn truncate_chars(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let mut out: String = chars[..max].iter().collect();
    out.push('…');
    out
}

/// Strip Markdown syntax so the model sees prose, not formatting noise.
fn strip_markdown(body: &str) -> String {
    body.lines()
        .filter(|line| !line.trim_start().starts_with("---"))
        .map(|line| line.trim_start_matches('#').trim_start())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ueberneon_domain::{Ability, LearnerStatus};
    use ueberneon_knowledge::SqliteKnowledgeService;
    use ueberneon_storage::store::MaterialVersionInput;

    // ── citations ──────────────────────────────────────────────────────────

    #[test]
    fn parses_various_citation_shapes() {
        assert_eq!(parse_citations("见 [1] 和 [2][3]"), vec![1, 2, 3]);
        assert_eq!(parse_citations("合并引用 [1,3]"), vec![1, 3]);
        assert_eq!(parse_citations("重复 [1] 再来 [1]"), vec![1], "deduped");
        assert_eq!(parse_citations("没有引用"), Vec::<usize>::new());
        // Not citations: markdown link, array literal, empty brackets.
        assert_eq!(
            parse_citations("$a[0]$ 与 [x](y) 与 []"),
            Vec::<usize>::new()
        );
        assert_eq!(parse_citations("[1]"), vec![1]);
    }

    #[test]
    fn cited_sources_are_renumbered_to_match_the_chips() {
        let sources = vec![
            ContextSource {
                index: 1,
                kind: SourceKind::MaterialPage,
                title: "第 3 页".into(),
                snippet: "a".into(),
                material_id: Some("m".into()),
                page: Some(3),
                concept_id: None,
            },
            ContextSource {
                index: 2,
                kind: SourceKind::WikiConcept,
                title: "特征值".into(),
                snippet: "b".into(),
                material_id: None,
                page: None,
                concept_id: Some("c".into()),
            },
        ];
        // Model cites only #2: the UI must show it as chip 1.
        let cited = cited_sources("答案是…[2]", &sources);
        assert_eq!(cited.len(), 1);
        assert_eq!(cited[0].index, 1);
        assert_eq!(cited[0].title, "特征值");

        // A citation to a non-existent source is ignored, not panicked on.
        assert!(cited_sources("见 [9]", &sources).is_empty());
    }

    // ── keywords ───────────────────────────────────────────────────────────

    #[test]
    fn keywords_strip_punctuation_and_stopwords() {
        let terms = keywords("什么是线性映射？它和矩阵有什么关系？");
        assert!(terms.contains(&"线性映射".to_string()), "{terms:?}");
        assert!(terms.contains(&"矩阵".to_string()), "{terms:?}");
        // Interrogatives and particles are noise for retrieval.
        assert!(!terms.iter().any(|t| t == "什么"), "{terms:?}");
        assert!(!terms.iter().any(|t| t == "它"), "{terms:?}");
        // Content words survive even when frequent in questions: 「关系」is a
        // real term in mathematics ("关系" / "relation").
        assert!(terms.contains(&"关系".to_string()), "{terms:?}");
    }

    #[test]
    fn keywords_drop_single_characters() {
        // Single characters produce useless substring matches everywhere.
        let terms = keywords("a 的 b");
        assert!(terms.is_empty(), "{terms:?}");
    }

    #[test]
    fn keywords_keep_maths_adjacent_tokens() {
        let terms = keywords("det(A-λI)=0 是什么意思");
        assert!(
            terms.iter().any(|t| t.contains("det")),
            "mathematical notation must survive: {terms:?}"
        );
    }

    // ── prompt ─────────────────────────────────────────────────────────────

    #[test]
    fn prompt_numbers_sources_and_demands_citations() {
        let sources = vec![ContextSource {
            index: 1,
            kind: SourceKind::MaterialPage,
            title: "线性代数 第 125 页".into(),
            snippet: "定义：A v = λ v".into(),
            material_id: Some("m1".into()),
            page: Some(125),
            concept_id: None,
        }];
        let req = build_chat_request("什么是特征值？", &sources, &[], 1000);
        assert_eq!(req.messages[0].role, llm::Role::System);
        assert!(req.messages[0].content.as_deref().unwrap().contains("[1]"));

        let user = req.messages.last().unwrap().content.as_deref().unwrap();
        assert!(user.contains("[1] (材料) 线性代数 第 125 页"));
        assert!(user.contains("什么是特征值？"));
        // The model must be told to distinguish its own knowledge from sources.
        assert!(
            req.messages[0]
                .content
                .as_deref()
                .unwrap()
                .contains("补充知识")
        );
    }

    #[test]
    fn prompt_caps_history_to_recent_turns() {
        let history: Vec<HistoryTurn> = (0..20)
            .map(|i| HistoryTurn {
                role: if i % 2 == 0 { "user" } else { "assistant" }.into(),
                content: format!("turn{i}"),
            })
            .collect();
        let req = build_chat_request("问题", &[], &history, 500);
        // system + 6 history + final question
        assert_eq!(req.messages.len(), 8);
        assert!(
            req.messages[1]
                .content
                .as_deref()
                .unwrap()
                .contains("turn14")
        );
        assert!(
            !req.messages[1]
                .content
                .as_deref()
                .unwrap()
                .contains("turn0")
        );
    }

    #[test]
    fn prompt_states_when_nothing_was_retrieved() {
        let req = build_chat_request("问题", &[], &[], 500);
        let user = req.messages.last().unwrap().content.as_deref().unwrap();
        assert!(user.contains("没有检索到相关来源"));
    }

    // ── context ────────────────────────────────────────────────────────────

    struct Fixture {
        store: Arc<Store>,
        knowledge: Arc<SqliteKnowledgeService>,
        dir: std::path::PathBuf,
        material_id: String,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn fixture() -> Fixture {
        let dir = std::env::temp_dir().join(format!("ueberneon-chat-{}", Store::next_id("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());

        let material_id = Store::next_id("material");
        let (material, version) = store
            .create_material(
                &material_id,
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/x/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "abcd",
                },
            )
            .unwrap();
        let run = store
            .start_processing_run(&version.id, "test", None)
            .unwrap();
        store
            .add_block(
                &run,
                "page",
                Some("第 125 页：设 Av = λv，则 λ 是特征值，v 是特征向量。"),
                r#"{"type":"pdf","page":125}"#,
                0,
            )
            .unwrap();
        store
            .add_block(
                &run,
                "page",
                Some("第 126 页：特征方程 det(A-λI)=0 用于求特征值。"),
                r#"{"type":"pdf","page":126}"#,
                1,
            )
            .unwrap();

        Fixture {
            store: store.clone(),
            knowledge: Arc::new(SqliteKnowledgeService::new(store)),
            dir,
            material_id: material.id,
        }
    }

    fn focus_on(f: &Fixture, page: u32) -> Focus {
        Focus {
            material_id: Some(f.material_id.clone()),
            material_title: Some("线性代数".into()),
            page: Some(page),
            selection: None,
            learning_context: None,
        }
    }

    #[test]
    fn learning_context_anchors_the_answer() {
        let f = fixture();
        let mut focus = focus_on(&f, 125);
        focus.learning_context = Some("学习计划「线性代数系统学习」".into());
        let sources = build_context(
            &f.store,
            f.knowledge.as_ref(),
            "特征值",
            &focus,
            &ContextOptions::default(),
        )
        .unwrap();
        assert_eq!(sources[0].kind, SourceKind::LearningContext);
        assert!(sources[0].snippet.contains("线性代数系统学习"));
        assert_eq!(sources[0].index, 1);
        // The page is still present, just after the plan context.
        assert!(sources.iter().any(|s| s.kind == SourceKind::MaterialPage));
    }

    #[test]
    fn context_puts_the_focused_page_first() {
        let f = fixture();
        let sources = build_context(
            &f.store,
            f.knowledge.as_ref(),
            "特征值",
            &focus_on(&f, 125),
            &ContextOptions::default(),
        )
        .unwrap();

        assert!(!sources.is_empty());
        assert_eq!(sources[0].page, Some(125), "current page must come first");
        assert_eq!(sources[0].kind, SourceKind::MaterialPage);
        assert_eq!(sources[0].index, 1);
        // Every source is numbered consecutively from 1.
        for (i, source) in sources.iter().enumerate() {
            assert_eq!(source.index, i + 1);
        }
    }

    /// A selection is more precise than the whole page, so it wins.
    #[test]
    fn selection_replaces_the_page_text() {
        let f = fixture();
        let mut focus = focus_on(&f, 125);
        focus.selection = Some("Av = λv".into());
        let sources = build_context(
            &f.store,
            f.knowledge.as_ref(),
            "这段什么意思",
            &focus,
            &ContextOptions::default(),
        )
        .unwrap();
        assert_eq!(sources[0].snippet, "Av = λv");
    }

    #[test]
    fn context_includes_curated_wiki_pages_with_their_body() {
        let f = fixture();
        let concept = f.knowledge.create_concept("特征值", None, None).unwrap();
        let page = f
            .knowledge
            .create_page_for_concept(&concept.id, "特征值")
            .unwrap();
        f.knowledge
            .save_page_content(&page.id, "# 特征值\n\n## Definition\n\nA v = λ v。\n")
            .unwrap();

        let sources = build_context(
            &f.store,
            f.knowledge.as_ref(),
            "特征值是什么",
            &Focus::default(),
            &ContextOptions::default(),
        )
        .unwrap();

        let wiki = sources
            .iter()
            .find(|s| s.kind == SourceKind::WikiConcept)
            .expect("curated concept must be in context");
        assert_eq!(wiki.title, "特征值");
        assert!(
            wiki.snippet.contains("A v = λ v"),
            "page body must be used, not just the description: {}",
            wiki.snippet
        );
        assert!(!wiki.snippet.contains("##"), "markdown markers stripped");
    }

    #[test]
    fn context_includes_learner_state_for_touched_concepts() {
        let f = fixture();
        let concept = f.knowledge.create_concept("特征值", None, None).unwrap();
        f.store
            .set_learner_status(&concept.id, LearnerStatus::Understanding, Some(0.6))
            .unwrap();
        f.store
            .set_ability(&concept.id, Ability::Derive, Some(0.3))
            .unwrap();
        f.store
            .set_ability(&concept.id, Ability::Apply, None)
            .unwrap();

        let sources = build_context(
            &f.store,
            f.knowledge.as_ref(),
            "特征值",
            &Focus::default(),
            &ContextOptions::default(),
        )
        .unwrap();
        let learner = sources
            .iter()
            .find(|s| s.kind == SourceKind::LearnerState)
            .expect("learner state should inform the answer");
        assert!(learner.snippet.contains("基本理解"));
        assert!(learner.snippet.contains("derive 30%"));
        assert!(
            learner.snippet.contains("apply 未评估"),
            "unevaluated ability must be visible as such: {}",
            learner.snippet
        );
    }

    /// No learner profile means no learner source — absence is not a weakness.
    #[test]
    fn context_omits_learner_source_when_there_is_no_profile() {
        let f = fixture();
        f.knowledge.create_concept("特征值", None, None).unwrap();
        let sources = build_context(
            &f.store,
            f.knowledge.as_ref(),
            "特征值",
            &Focus::default(),
            &ContextOptions::default(),
        )
        .unwrap();
        assert!(
            !sources.iter().any(|s| s.kind == SourceKind::LearnerState),
            "must not invent a learner profile"
        );
    }

    #[test]
    fn context_respects_the_source_budget() {
        let f = fixture();
        for i in 0..20 {
            f.knowledge
                .create_concept(&format!("特征值变体{i}"), None, None)
                .unwrap();
        }
        let options = ContextOptions {
            max_sources: 3,
            ..Default::default()
        };
        let sources = build_context(
            &f.store,
            f.knowledge.as_ref(),
            "特征值",
            &Focus::default(),
            &options,
        )
        .unwrap();
        assert!(sources.len() <= 3, "budget exceeded: {}", sources.len());
    }

    #[test]
    fn context_is_empty_for_an_unrelated_question() {
        let f = fixture();
        let sources = build_context(
            &f.store,
            f.knowledge.as_ref(),
            "量子色动力学",
            &Focus::default(),
            &ContextOptions::default(),
        )
        .unwrap();
        assert!(
            sources.is_empty(),
            "should not fabricate context: {:?}",
            sources.iter().map(|s| &s.title).collect::<Vec<_>>()
        );
    }

    // ── conversations ──────────────────────────────────────────────────────

    #[test]
    fn one_session_per_material_is_reused() {
        let f = fixture();
        let a = f
            .store
            .get_or_create_session(Some(&f.material_id), "线性代数")
            .unwrap();
        let b = f
            .store
            .get_or_create_session(Some(&f.material_id), "线性代数")
            .unwrap();
        assert_eq!(a, b);

        let other = f.store.get_or_create_session(None, "通用").unwrap();
        assert_ne!(a, other, "global session is separate");
    }

    #[test]
    fn messages_round_trip_with_citations() {
        let f = fixture();
        let session = f
            .store
            .get_or_create_session(Some(&f.material_id), "线性代数")
            .unwrap();

        let reply = ChatReply {
            answer: "特征值是…[1]".into(),
            sources: Vec::new(),
            cited: vec![ContextSource {
                index: 1,
                kind: SourceKind::MaterialPage,
                title: "第 125 页".into(),
                snippet: "..".into(),
                material_id: Some(f.material_id.clone()),
                page: Some(125),
                concept_id: None,
            }],
            used_all_sources: 1,
            fetched: Vec::new(),
        };
        save_turn(&f.store, &session, "什么是特征值？", &reply).unwrap();

        let messages = f.store.messages(&session).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[1].role, "assistant");

        // Citations survive, so chips stay clickable after a restart.
        let cited: Vec<ContextSource> = serde_json::from_str(&messages[1].citations_json).unwrap();
        assert_eq!(cited.len(), 1);
        assert_eq!(cited[0].page, Some(125));

        f.store.clear_session(&session).unwrap();
        assert!(f.store.messages(&session).unwrap().is_empty());
    }

    #[test]
    fn empty_question_is_rejected() {
        let f = fixture();
        assert!(f.store.get_or_create_session(None, "t").is_ok());
        // `ask` needs a provider, but the guard runs before any I/O.
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let err = rt
            .block_on(ask(
                f.store.clone(),
                f.knowledge.clone(),
                Arc::new(NeverProvider),
                "   ",
                &Focus::default(),
                &[],
                &ContextOptions::default(),
            ))
            .unwrap_err();
        assert!(err.to_string().contains("问题是空的"));
    }

    // ── 工具循环 ───────────────────────────────────────────────────────────

    /// 按剧本回话的假 provider：每轮吐一批 chunk，并把收到的请求记下来。
    struct ScriptedProvider {
        script: std::sync::Mutex<std::collections::VecDeque<Vec<llm::Chunk>>>,
        seen: std::sync::Mutex<Vec<llm::Request>>,
    }

    impl ScriptedProvider {
        fn new(script: Vec<Vec<llm::Chunk>>) -> Self {
            Self {
                script: std::sync::Mutex::new(script.into()),
                seen: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn seen(&self) -> Vec<llm::Request> {
            self.seen.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl llm::Provider for ScriptedProvider {
        fn name(&self) -> &str {
            "scripted"
        }
        async fn stream(
            &self,
            req: &llm::Request,
        ) -> Result<llm::provider::ChunkStream, llm::ProviderError> {
            self.seen.lock().unwrap().push(req.clone());
            let next = self
                .script
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| vec![llm::Chunk::Text("（没有更多剧本）".into())]);
            Ok(Box::pin(futures::stream::iter(next.into_iter().map(Ok))))
        }
    }

    fn web_tools(store: Arc<Store>) -> (crate::web::WebSearchTool, crate::web::WebFetchTool) {
        (
            crate::web::WebSearchTool::new(crate::web::WebToolConfig::default()),
            crate::web::WebFetchTool::new(Arc::new(ueberneon_material::MaterialService::new(
                store,
            ))),
        )
    }

    fn a_tool_call(id: &str, name: &str, arguments: &str) -> llm::Chunk {
        llm::Chunk::ToolCallComplete(llm::ToolCall {
            id: id.to_string(),
            name: name.to_string(),
            arguments: arguments.to_string(),
            diff: String::new(),
            added: 0,
            removed: 0,
        })
    }

    /// 工具往返的骨架：第一轮要工具 → 执行 → 结果回给模型 → 第二轮给答案。
    ///
    /// 这里用一个**注定失败**的工具调用（缺 query），所以不碰网络也能验循环：
    /// 失败的调用同样要以工具结果的形式回到模型手里。
    #[test]
    fn a_failed_tool_call_goes_back_to_the_model_as_a_result() {
        let f = fixture();
        let provider = Arc::new(ScriptedProvider::new(vec![
            vec![a_tool_call("c1", "web_search", "{}")],
            vec![llm::Chunk::Text("我不知道。".into())],
        ]));
        let (search, fetch) = web_tools(f.store.clone());
        let tools = WebTools {
            search: &search,
            fetch: &fetch,
        };

        let reply = futures::executor::block_on(ask_with_tools(
            f.store.clone(),
            f.knowledge.clone(),
            provider.clone(),
            "什么是特征值？",
            &Focus::default(),
            &[],
            &ContextOptions::default(),
            Some(&tools),
        ))
        .unwrap();

        assert_eq!(reply.answer, "我不知道。");
        assert!(reply.fetched.is_empty(), "没取到材料就不该报取到");

        let seen = provider.seen();
        assert_eq!(seen.len(), 2, "一轮工具 + 一轮回答");
        assert_eq!(seen[0].tools.len(), 2, "第一次请求要带上两个网页工具");
        assert!(
            seen[0].tools.iter().any(|t| t.name == "web_search")
                && seen[0].tools.iter().any(|t| t.name == "web_fetch"),
            "工具清单不对：{:?}",
            seen[0].tools.iter().map(|t| &t.name).collect::<Vec<_>>()
        );
        let tool_message = seen[1]
            .messages
            .iter()
            .find(|m| m.role == llm::Role::Tool)
            .expect("工具结果必须回到模型手里");
        assert!(
            tool_message
                .content
                .as_deref()
                .unwrap_or_default()
                .contains("query"),
            "错误要原样交给模型，让它自己改：{:?}",
            tool_message.content
        );
        assert_eq!(
            tool_message.tool_call_id.as_deref(),
            Some("c1"),
            "tool_call_id 对不上，模型会把结果当成别人的"
        );
    }

    /// 真联网走一遍：模型要搜索 → 真的搜到 → 结果回到模型手里。
    ///
    /// 夹具测试证明不了「来源此刻能用」，这条补上（`--ignored` 才跑）。
    #[test]
    #[ignore = "需要网络"]
    fn a_real_search_call_reaches_the_provider_and_returns_results() {
        let f = fixture();
        let provider = Arc::new(ScriptedProvider::new(vec![
            vec![a_tool_call(
                "c1",
                "web_search",
                r#"{"query":"vector space","limit":3}"#,
            )],
            vec![llm::Chunk::Text("已经查到了。".into())],
        ]));
        let (search, fetch) = web_tools(f.store.clone());

        // reqwest 要 tokio reactor：自带 runtime。
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let tools = WebTools {
            search: &search,
            fetch: &fetch,
        };
        let reply = runtime
            .block_on(ask_with_tools(
                f.store.clone(),
                f.knowledge.clone(),
                provider.clone(),
                "什么是向量空间？",
                &Focus::default(),
                &[],
                &ContextOptions::default(),
                Some(&tools),
            ))
            .expect("带工具的对话应当走完");
        assert_eq!(reply.answer, "已经查到了。");

        let seen = provider.seen();
        let tool_message = seen[1]
            .messages
            .iter()
            .find(|m| m.role == llm::Role::Tool)
            .expect("工具结果要回给模型");
        let payload = tool_message.content.clone().unwrap_or_default();
        assert!(
            payload.contains("\"results\""),
            "搜索结果要以 JSON 回去：{payload}"
        );
        assert!(
            !payload.contains("\"error\""),
            "默认来源此刻应当可用：{payload}"
        );
    }

    /// 模型一直要工具就停不下来：循环有上限，超了要么用它已有的文字收尾，
    /// 要么明确报错——不能无限烧 token。
    #[test]
    fn the_tool_loop_gives_up_after_the_round_limit() {
        let f = fixture();
        let script: Vec<Vec<llm::Chunk>> = (0..=MAX_TOOL_ROUNDS)
            .map(|i| vec![a_tool_call(&format!("c{i}"), "web_search", "{}")])
            .collect();
        let provider = Arc::new(ScriptedProvider::new(script));
        let (search, fetch) = web_tools(f.store.clone());
        let tools = WebTools {
            search: &search,
            fetch: &fetch,
        };

        let err = futures::executor::block_on(ask_with_tools(
            f.store.clone(),
            f.knowledge.clone(),
            provider.clone(),
            "什么是特征值？",
            &Focus::default(),
            &[],
            &ContextOptions::default(),
            Some(&tools),
        ))
        .expect_err("一直要工具必须报错收尾");
        assert!(err.to_string().contains("没有给出回答"), "{err}");
        assert_eq!(
            provider.seen().len(),
            MAX_TOOL_ROUNDS + 1,
            "轮数是上限 + 1（最后一轮只用来收尾）"
        );
    }

    struct NeverProvider;

    #[async_trait::async_trait]
    impl llm::Provider for NeverProvider {
        fn name(&self) -> &str {
            "never"
        }
        async fn stream(
            &self,
            _req: &llm::Request,
        ) -> Result<llm::provider::ChunkStream, llm::ProviderError> {
            Ok(Box::pin(futures::stream::empty()))
        }
    }
}
