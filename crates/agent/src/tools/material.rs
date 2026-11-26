//! 材料工具 —— Agent 读材料的唯一入口。
//!
//! 三个工具各自单义：**读一页**、**搜一份材料**、**记一条引用**。合成一个
//! 「page 与 query 二选一」的工具是老世界踩过的形状（模型会在两个参数之间摇摆，
//! 老 `read_book` 的报错「page 与 query 只能二选一」就是证据），所以这里拆开。
//!
//! 工具定义在 App 侧：`ueberneon-agent-loop` 的 `lib.rs` 明写了「具体工具在各自的
//! App 里，注册进 `tools::Registry`」。因此这里不走 `ToolMetaImpl` 宏——那个宏
//! 生成的是 `crate::agent::…` / `crate::tools::…` 路径，只适用于定义在 agent-loop
//! 内部的工具。
//!
//! 读写边界：三个工具都**只读**。读取不触发 OCR、不回填块（那是阅读器打开扫描页
//! 的副作用，走 `MaterialService::page_text`）。解析缺口由每次返回的首行覆盖度
//! 说清楚，让模型能区分「材料里没提到」与「这页还没解析」。

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use serde::Deserialize;
use ueberneon_agent_loop::agent::{Tool, ToolContext, ToolResult};
use ueberneon_agent_loop::permission::Decision;
use ueberneon_agent_loop::tools::{CheckableTool, Registry};
use ueberneon_domain::Material;
use ueberneon_material::{
    LineBox, MaterialService, SourceLocator, SpanError, find_spans, map_span_to_lines,
};
use ueberneon_storage::Store;

/// 一次读取最多回多少字。老世界的 `read_book` 也是 6000（`max_chars` 默认值），
/// 一页教材正文通常在这个量级内。
const DEFAULT_MAX_CHARS: usize = 6000;
/// 一次检索最多回多少条。同样沿老世界 `search_book` 的默认值。
const DEFAULT_MAX_RESULTS: usize = 40;
/// 一条命中里最多报几处区间：一页同一个词出现十几次时，列全部只会淹掉上下文。
const MAX_SPANS_PER_HIT: usize = 5;

// ── 材料解析 ───────────────────────────────────────────────────────────────

/// 解析好的材料：id 与标题（标题用于给模型看的输出）。
struct Resolved {
    id: String,
    title: String,
}

/// 把「材料 id 或标题」解析成一份确定的材料。
///
/// 匹配顺序：id 精确 → 标题精确 → 标题前缀唯一 → 标题包含唯一。
/// **歧义一律报错并列候选**，绝不取第一个：读错材料比读不到更糟。
fn resolve_material(store: &Store, raw: &str) -> Result<Resolved, String> {
    let wanted = raw.trim();
    if wanted.is_empty() {
        return Err("material 不能为空（可给材料 id 或标题）".to_string());
    }
    let rows = store
        .list_materials()
        .map_err(|error| format!("读取材料清单失败：{error}"))?;
    if rows.is_empty() {
        return Err("工作区还没有任何材料".to_string());
    }

    let exact_id = rows.iter().find(|(material, _, _)| material.id == wanted);
    if let Some((material, _, _)) = exact_id {
        return Ok(resolved(material));
    }
    // 标题不是唯一键（`materials` 上没有唯一索引）：同名也要报歧义。
    let mut exact: Vec<&Material> = rows
        .iter()
        .map(|(material, _, _)| material)
        .filter(|material| material.title == wanted || material.title.eq_ignore_ascii_case(wanted))
        .collect();
    if exact.len() == 1 {
        return Ok(resolved(exact[0]));
    }
    if exact.len() > 1 {
        exact.sort_by(|left, right| left.id.cmp(&right.id));
        return Err(ambiguous(wanted, &exact));
    }

    let lowered = wanted.to_lowercase();
    let prefixed: Vec<&Material> = rows
        .iter()
        .map(|(material, _, _)| material)
        .filter(|material| material.title.to_lowercase().starts_with(&lowered))
        .collect();
    if prefixed.len() == 1 {
        return Ok(resolved(prefixed[0]));
    }
    let contained: Vec<&Material> = rows
        .iter()
        .map(|(material, _, _)| material)
        .filter(|material| material.title.to_lowercase().contains(&lowered))
        .collect();
    if prefixed.is_empty() && contained.len() == 1 {
        return Ok(resolved(contained[0]));
    }

    let candidates: Vec<&Material> = if prefixed.is_empty() {
        contained
    } else {
        prefixed
    };
    if candidates.is_empty() {
        return Err(format!(
            "未找到材料「{wanted}」；现有材料：{}",
            titles(&rows, 5)
        ));
    }
    Err(ambiguous(wanted, &candidates))
}

/// 歧义就报错并列出候选——读错材料比读不到更糟（D3）。
fn ambiguous(wanted: &str, candidates: &[&Material]) -> String {
    format!(
        "「{wanted}」对应多份材料，请给 id：{}",
        candidates
            .iter()
            .take(5)
            .map(|material| format!("{}（{}）", material.title, material.id))
            .collect::<Vec<_>>()
            .join(" | ")
    )
}

fn resolved(material: &Material) -> Resolved {
    Resolved {
        id: material.id.clone(),
        title: material.title.clone(),
    }
}

fn titles(rows: &[(Material, u32, i64)], limit: usize) -> String {
    rows.iter()
        .take(limit)
        .map(|(material, _, _)| material.title.clone())
        .collect::<Vec<_>>()
        .join(" | ")
}

// ── 输出小工具 ─────────────────────────────────────────────────────────────

/// 每次读取的第一行：这份材料解析到什么程度。
///
/// 它存在的理由只有一个——让模型能区分「材料里没提到」与「这页还没解析」。
/// 两种情形对作者来说都是「没有文本」，对用户来说却是完全不同的两句话。
fn coverage_line(store: &Store, material: &Resolved) -> String {
    match store.material_coverage(&material.id) {
        Ok(coverage) => {
            let missing = coverage
                .page_blocks
                .saturating_sub(coverage.pages_with_text);
            let status = coverage.last_run_status.as_deref().unwrap_or("无记录");
            format!(
                "材料《{}》共 {} 页 / 有文本 {} 页 / {} 页待 OCR；上次解析：{}",
                material.title, coverage.page_blocks, coverage.pages_with_text, missing, status
            )
        }
        // 覆盖度读不到不该让「读一页」失败：正文比元信息重要。
        Err(error) => format!("材料《{}》（覆盖度读取失败：{error}）", material.title),
    }
}

fn truncate_chars(text: &str, max: usize) -> (String, bool) {
    let total = text.chars().count();
    if total <= max {
        return (text.to_string(), false);
    }
    (text.chars().take(max).collect(), true)
}

fn lines_of(locator_json: &str) -> Vec<LineBox> {
    serde_json::from_str::<SourceLocator>(locator_json)
        .map(|locator| locator.lines().to_vec())
        .unwrap_or_default()
}

/// `SpanError` 转成模型能自纠的一句话。
fn span_error(error: SpanError) -> String {
    match error {
        SpanError::Empty => "start 必须小于 end，且区间内不能只有空白".to_string(),
        SpanError::OutOfRange { chars } => {
            format!("end 超出本块正文长度（共 {chars} 字）")
        }
        SpanError::NoLines => "该材料没有行级位置信息（网页快照或未识别的扫描页）".to_string(),
        SpanError::StaleLines => {
            "行几何是老版本解析写的，重新解析这份材料后可以精确引用".to_string()
        }
        SpanError::OutsideLines => {
            "区间与行几何对不上（材料可能被重新解析过，重新扫描后可精确引用）".to_string()
        }
    }
}

fn schema_of<T: schemars::JsonSchema + 'static>() -> String {
    serde_json::to_string_pretty(&schemars::schema_for!(T)).unwrap_or_else(|_| "{}".to_string())
}

// ── ReadMaterial ───────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReadMaterialParams {
    /// 材料 id 或标题。标题有歧义时会报错并列候选。
    #[schemars(
        description = "Material id or title. Ambiguous titles are rejected with the candidate list"
    )]
    pub material: String,
    /// 1-based 页码。
    #[schemars(description = "1-based page number")]
    pub page: u32,
    /// 返回正文上限（字符数，默认 6000）。截断只影响显示，引用区间始终相对完整正文。
    #[serde(default = "default_max_chars")]
    #[schemars(
        range(min = 200, max = 20000),
        description = "Max characters to return (default 6000). Truncation never changes the coordinate system of start/end"
    )]
    pub max_chars: usize,
}

fn default_max_chars() -> usize {
    DEFAULT_MAX_CHARS
}

static READ_SCHEMA: LazyLock<String> = LazyLock::new(|| schema_of::<ReadMaterialParams>());

/// read_material —— 读材料的一页。
pub struct ReadMaterial {
    store: Arc<Store>,
    service: MaterialService,
}

impl ReadMaterial {
    pub fn new(store: Arc<Store>) -> Self {
        Self {
            service: MaterialService::new(store.clone()),
            store,
        }
    }

    fn run(&self, params: ReadMaterialParams) -> Result<String, String> {
        let material = resolve_material(&self.store, &params.material)?;
        if params.page == 0 {
            return Err("page 从 1 开始".to_string());
        }
        let coverage = coverage_line(&self.store, &material);
        let total_pages = self
            .store
            .page_count(&material.id)
            .map_err(|error| format!("读取页数失败：{error}"))?;
        if params.page > total_pages {
            return Err(format!(
                "{coverage}\n第 {} 页超出范围（共 {total_pages} 页）",
                params.page
            ));
        }
        let Some(page) = self
            .service
            .parsed_page(&material.id, params.page)
            .map_err(|error| format!("读取第 {} 页失败：{error}", params.page))?
        else {
            return Ok(format!(
                "{coverage}\n第 {} 页没有文字层（可能是扫描页，需要 OCR 才能检索）",
                params.page
            ));
        };
        let total = page.text.chars().count();
        let (body, truncated) = truncate_chars(&page.text, params.max_chars);
        let mut out = format!(
            "{coverage}\n[block: {}] 第 {} 页（正文 {total} 字）\n{body}",
            page.block_id, params.page
        );
        if truncated {
            out.push_str(&format!(
                "\n…（已截断，本页共 {total} 字；引用区间仍相对完整正文）"
            ));
        }
        Ok(out)
    }
}

#[async_trait]
impl Tool for ReadMaterial {
    async fn execute(
        &self,
        _ctx: &ToolContext,
        args: &serde_json::Value,
    ) -> Result<ToolResult, String> {
        let params: ReadMaterialParams = serde_json::from_value(args.clone())
            .map_err(|error| format!("ReadMaterial 参数错误：{error}"))?;
        self.run(params).map(ToolResult::ok)
    }
}

impl llm::tool::ToolMeta for ReadMaterial {
    fn name(&self) -> &str {
        "ReadMaterial"
    }
    fn description(&self) -> &str {
        "读材料的一页正文（按 1-based 页码）。只读：不触发 OCR、不改库。\
         首行给出这份材料的解析覆盖度——它能区分「材料里没提到」与「这页还没解析」。"
    }
    fn schema_str_str(&self) -> &str {
        READ_SCHEMA.as_str()
    }
    fn read_only(&self) -> bool {
        true
    }
}

impl CheckableTool for ReadMaterial {
    fn check(&self, _ctx: &ToolContext, _args: &serde_json::Value) -> Decision {
        Decision::Allow
    }
}

// ── SearchMaterial ─────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchMaterialParams {
    /// 材料 id 或标题。
    #[schemars(description = "Material id or title")]
    pub material: String,
    /// 关键词。**必须用材料原文的语言和术语**：中文问英文书时传英文词
    /// （「中心法则」→ `central dogma`），否则子串匹配不可能命中。
    /// 两字中文也能命中（检索会回落到 LIKE）。
    #[schemars(
        description = "Keyword(s) in the material's own language and terminology. \
                       Asked in Chinese about an English book, pass the English term \
                       (e.g. 'central dogma'). Two-character CJK queries work too \
                       (falls back to LIKE). One miss is not evidence — retry with \
                       synonyms, another language, or a shorter term."
    )]
    pub query: String,
    /// 最多返回几条（默认 40）。
    #[serde(default = "default_max_results")]
    #[schemars(
        range(min = 1, max = 100),
        description = "Max result entries (default 40)"
    )]
    pub max_results: usize,
    /// 返回内容上限（字符数，默认 6000）。
    #[serde(default = "default_max_chars")]
    #[schemars(
        range(min = 200, max = 20000),
        description = "Max characters to return (default 6000)"
    )]
    pub max_chars: usize,
}

fn default_max_results() -> usize {
    DEFAULT_MAX_RESULTS
}

static SEARCH_SCHEMA: LazyLock<String> = LazyLock::new(|| schema_of::<SearchMaterialParams>());

/// search_material —— 在一份材料里搜关键词。
pub struct SearchMaterial {
    store: Arc<Store>,
}

impl SearchMaterial {
    pub fn new(store: Arc<Store>) -> Self {
        Self { store }
    }

    fn run(&self, params: SearchMaterialParams) -> Result<String, String> {
        let material = resolve_material(&self.store, &params.material)?;
        let query = params.query.trim();
        if query.is_empty() {
            return Err("query 不能为空".to_string());
        }
        let hits = self
            .store
            .search_block_hits_in(Some(&material.id), query, params.max_results.max(1))
            .map_err(|error| format!("检索失败：{error}"))?;
        let coverage = coverage_line(&self.store, &material);
        if hits.is_empty() {
            // 一次没命中不是结论。这句话就写在工具返回的第一行附近，
            // 模型最容易把它当「材料里没有」。
            return Ok(format!(
                "{coverage}\n「{query}」没有匹配内容（换个词、换个语言或更短的词再试；\
                 一次没命中不等于材料里没有）"
            ));
        }

        let mut out = vec![coverage];
        let mut used = 0usize;
        for (index, hit) in hits.iter().enumerate() {
            // 命中要给的是「块内字符区间」：模型据此写 CiteMaterial，不自己数。
            // 同一个词在一页里出现多次就全列出来——只报第一处等于替模型指了
            // 另一个地方，正是这条工具链要避免的事。
            let spans: Vec<(usize, usize)> = hit
                .block
                .content
                .as_deref()
                .map(|content| find_spans(content, query, MAX_SPANS_PER_HIT))
                .unwrap_or_default();
            let page = hit
                .page
                .map(|page| format!("第 {page} 页"))
                .unwrap_or_else(|| "（无页码）".to_string());
            let entry = if spans.is_empty() {
                format!(
                    "[block: {}] #{} {page}（无区间，用 ReadMaterial 读该页后定位）\n{}",
                    hit.block.id,
                    index + 1,
                    hit.snippet
                )
            } else {
                let list = spans
                    .iter()
                    .map(|(start, end)| format!("[{start}-{end}]"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let note = if spans.len() > 1 {
                    format!(" （本块内 {} 处，按出现顺序）", spans.len())
                } else {
                    String::new()
                };
                format!(
                    "[block: {}] #{} {page} {list}{note}\n{}",
                    hit.block.id,
                    index + 1,
                    hit.snippet
                )
            };
            let cost = entry.chars().count() + 1;
            if used + cost > params.max_chars.max(200) {
                break;
            }
            used += cost;
            out.push(entry);
        }
        Ok(out.join("\n\n"))
    }
}

#[async_trait]
impl Tool for SearchMaterial {
    async fn execute(
        &self,
        _ctx: &ToolContext,
        args: &serde_json::Value,
    ) -> Result<ToolResult, String> {
        let params: SearchMaterialParams = serde_json::from_value(args.clone())
            .map_err(|error| format!("SearchMaterial 参数错误：{error}"))?;
        self.run(params).map(ToolResult::ok)
    }
}

impl llm::tool::ToolMeta for SearchMaterial {
    fn name(&self) -> &str {
        "SearchMaterial"
    }
    fn description(&self) -> &str {
        "在一份材料里搜关键词，返回命中块、页码与**块内字符区间**（可直接填进 CiteMaterial）。\
         只读。关键词要用**材料原文的语言**（中文问英文书就传英文术语）；一次没命中不是\
         「材料里没有」，换同义词/换语言/换更短的词再搜。区间给不出时会明说，不要自己数字符。"
    }
    fn schema_str_str(&self) -> &str {
        SEARCH_SCHEMA.as_str()
    }
    fn read_only(&self) -> bool {
        true
    }
}

impl CheckableTool for SearchMaterial {
    fn check(&self, _ctx: &ToolContext, _args: &serde_json::Value) -> Decision {
        Decision::Allow
    }
}

// ── CiteMaterial ───────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CiteMaterialParams {
    /// 材料 id 或标题。
    #[schemars(description = "Material id or title")]
    pub material: String,
    /// 块 id（ReadMaterial / SearchMaterial 的输出里有）。
    #[schemars(description = "Block id, as printed by ReadMaterial / SearchMaterial")]
    pub block_id: String,
    /// 区间起点（块内字符下标，含）。
    #[schemars(description = "Start char index inside the block content (inclusive)")]
    pub start: usize,
    /// 区间终点（块内字符下标，不含）。
    #[schemars(description = "End char index inside the block content (exclusive)")]
    pub end: usize,
    /// 可选展示引文；不传时用区间原文。
    #[schemars(description = "Optional display quote; the block's own text is used when omitted")]
    pub quote: Option<String>,
}

static CITE_SCHEMA: LazyLock<String> = LazyLock::new(|| schema_of::<CiteMaterialParams>());

/// cite_material —— 记录一条材料引用。
///
/// 这个工具**就是**引用：它的调用记录决定这一轮回答引用了什么，正文里不需要
/// 再写编号（老世界 `CiteBook` 也是这个语义）。结果里带 `rects`（页面 pt、原点
/// 左上），点开引用时不必再算一遍几何。
pub struct CiteMaterial {
    store: Arc<Store>,
}

impl CiteMaterial {
    pub fn new(store: Arc<Store>) -> Self {
        Self { store }
    }

    fn run(&self, params: CiteMaterialParams) -> Result<String, String> {
        let material = resolve_material(&self.store, &params.material)?;
        let owned = self
            .store
            .block(&params.block_id)
            .map_err(|error| format!("读取块失败：{error}"))?
            .ok_or_else(|| {
                format!(
                    "找不到块 {}（材料可能被重新导入过，用 SearchMaterial 重新拿 block id）",
                    params.block_id
                )
            })?;
        if owned.material_id != material.id {
            return Err(format!(
                "块 {} 不属于材料《{}》",
                params.block_id, material.title
            ));
        }
        let Some(content) = owned
            .block
            .content
            .as_deref()
            .filter(|content| !content.trim().is_empty())
        else {
            return Err(format!(
                "块 {} 没有正文（可能是扫描页尚未识别）",
                params.block_id
            ));
        };
        let lines = lines_of(&owned.block.locator_json);
        let mapped = map_span_to_lines(content, &lines, params.start, params.end);
        // 区间本身合法不合法，与「有没有几何」无关：空区间、越界一律先报错。
        if let Err(error) = &mapped
            && !matches!(error, SpanError::NoLines | SpanError::StaleLines)
        {
            return Err(span_error(*error));
        }
        let chars: Vec<char> = content.chars().collect();
        let quote = params
            .quote
            .clone()
            .filter(|quote| !quote.trim().is_empty())
            .unwrap_or_else(|| {
                chars[params.start.min(chars.len())..params.end.min(chars.len())]
                    .iter()
                    .collect()
            });
        // 几何是**可选**的：没有行、或者行没有字符区间（老版本解析器、OCR 补写），
        // 引用仍然成立——它是「块 + 块内区间」这个事实，高亮只是附赠。
        // 拿不到几何就说清楚，不要拿「无法高亮」把整条引用判死。
        let (rects, note) = match mapped {
            Ok(span) => (
                lines[span.clone()]
                    .iter()
                    .map(|line| line.rect)
                    .collect::<Vec<_>>(),
                None,
            ),
            Err(SpanError::NoLines) => (
                Vec::new(),
                Some(
                    "这份材料没有行级位置信息（网页快照或未识别的扫描页）：引用已记录，点开只跳页、不高亮",
                ),
            ),
            Err(SpanError::StaleLines) => (
                Vec::new(),
                Some(
                    "行几何是老版本解析写的（没有字符区间）：引用已记录，点开只跳页；重新解析这份材料后可高亮",
                ),
            ),
            Err(error) => return Err(span_error(error)),
        };
        let payload = serde_json::json!({
            "material_id": owned.material_id,
            "title": material.title,
            "page": owned.page,
            "block_id": owned.block.id,
            "start": params.start,
            "end": params.end,
            "quote": quote,
            "rects": rects,
            "note": note,
        });
        serde_json::to_string(&payload).map_err(|error| format!("序列化引用失败：{error}"))
    }
}

#[async_trait]
impl Tool for CiteMaterial {
    async fn execute(
        &self,
        _ctx: &ToolContext,
        args: &serde_json::Value,
    ) -> Result<ToolResult, String> {
        let params: CiteMaterialParams = serde_json::from_value(args.clone())
            .map_err(|error| format!("CiteMaterial 参数错误：{error}"))?;
        self.run(params).map(ToolResult::ok)
    }
}

impl llm::tool::ToolMeta for CiteMaterial {
    fn name(&self) -> &str {
        "CiteMaterial"
    }
    fn description(&self) -> &str {
        "记录一条材料引用：块 id + 块内字符区间。只要回答里用到材料原文就必须调用，\
         正文不必再写编号。区间对不上会报错（不会替你猜），换区间或重新检索。"
    }
    fn schema_str_str(&self) -> &str {
        CITE_SCHEMA.as_str()
    }
    fn read_only(&self) -> bool {
        true
    }
}

impl CheckableTool for CiteMaterial {
    fn check(&self, _ctx: &ToolContext, _args: &serde_json::Value) -> Decision {
        Decision::Allow
    }
}

// ── 注册 ───────────────────────────────────────────────────────────────────

/// 把三个材料工具注册进循环。三个都只读，不需要审批。
pub fn register_material_tools(registry: &Registry, store: Arc<Store>) {
    registry.add(Box::new(ReadMaterial::new(store.clone())));
    registry.add(Box::new(SearchMaterial::new(store.clone())));
    registry.add(Box::new(CiteMaterial::new(store)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ueberneon_domain::ProcessingStatus;
    use ueberneon_material::Rect;

    fn temp_store() -> Arc<Store> {
        let dir = std::env::temp_dir().join(format!("ueberneon-tools-{}", Store::next_id("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let workspace = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        Arc::new(Store::open(workspace).unwrap())
    }

    /// 造一份材料。`pages` 里 `None` 是扫描页（`content` 为 NULL）。
    /// 有正文的页会同时拿到两行几何，便于验证引用能落回行。
    fn material(store: &Store, title: &str, pages: &[Option<&[&str]>]) -> String {
        let id = Store::next_id("mat");
        let (_row, version) = store
            .create_material(
                &id,
                title,
                "pdf",
                ueberneon_storage::store::MaterialVersionInput {
                    original_path: "materials/originals/x.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: &id,
                },
            )
            .unwrap();
        let run = store
            .start_processing_run(&version.id, "pdf", Some("test-1"))
            .unwrap();
        for (index, lines) in pages.iter().enumerate() {
            let page = index as u32 + 1;
            // 真实的 PDF 长这样：页脚页码在**取文流**里排最前，行几何里它压根不是
            // 正文的一部分。正文顺序与行顺序因此不一致——这正是引用要跨的那道沟，
            // fixture 必须带着它，否则测试永远绿（上一版 fixture 就是这么恒真的）。
            let sep = "\r\n";
            let (content, locator) = match lines {
                Some(lines) => {
                    let content = format!("{page}{sep}{}", lines.join(sep));
                    let mut cursor = 0usize;
                    let boxes = lines
                        .iter()
                        .enumerate()
                        .map(|(row, text)| {
                            let byte = content[cursor..]
                                .find(text)
                                .map(|at| cursor + at)
                                .expect("行文本必须能在正文里找到");
                            let start = content[..byte].chars().count() as u32;
                            let end = start + text.chars().count() as u32;
                            cursor = byte + text.len();
                            LineBox {
                                rect: Rect {
                                    x: 0.0,
                                    y: row as f32 * 14.0,
                                    width: 200.0,
                                    height: 12.0,
                                },
                                text: text.to_string(),
                                ranges: vec![(start, end)],
                            }
                        })
                        .collect();
                    (
                        Some(content),
                        SourceLocator::pdf_page_with_lines(page, boxes),
                    )
                }
                None => (None, SourceLocator::pdf_page(page)),
            };
            store
                .add_block(
                    &run,
                    "page",
                    content.as_deref(),
                    &serde_json::to_string(&locator).unwrap(),
                    index as i64,
                )
                .unwrap();
        }
        store
            .finish_processing_run(&run, ProcessingStatus::Partial, None)
            .unwrap();
        id
    }

    fn read(store: &Arc<Store>, material: &str, page: u32) -> Result<String, String> {
        ReadMaterial::new(store.clone()).run(ReadMaterialParams {
            material: material.to_string(),
            page,
            max_chars: DEFAULT_MAX_CHARS,
        })
    }

    fn search(store: &Arc<Store>, material: &str, query: &str) -> Result<String, String> {
        SearchMaterial::new(store.clone()).run(SearchMaterialParams {
            material: material.to_string(),
            query: query.to_string(),
            max_results: DEFAULT_MAX_RESULTS,
            max_chars: DEFAULT_MAX_CHARS,
        })
    }

    fn cite(
        store: &Arc<Store>,
        material: &str,
        block_id: &str,
        start: usize,
        end: usize,
    ) -> Result<String, String> {
        CiteMaterial::new(store.clone()).run(CiteMaterialParams {
            material: material.to_string(),
            block_id: block_id.to_string(),
            start,
            end,
            quote: None,
        })
    }

    #[test]
    fn reading_a_page_carries_its_coverage_and_the_block_id() {
        let store = temp_store();
        let id = material(&store, "代数", &[Some(&["线性 无关 的", "两组向量"]), None]);
        let text = read(&store, &id, 1).unwrap();
        assert!(text.contains("共 2 页"), "首行要有覆盖度：{text}");
        assert!(text.contains("有文本 1 页"), "扫描页不算有文本：{text}");
        assert!(text.contains("1 页待 OCR"), "{text}");
        assert!(text.contains("[block: "), "引用需要块 id：{text}");
        assert!(text.contains("两组向量"), "{text}");

        // NULL 正文不是空串：说「没有文字层」，并给出覆盖度。
        let scanned = read(&store, &id, 2).unwrap();
        assert!(scanned.contains("没有文字层"), "{scanned}");
        assert!(!scanned.contains("（正文 0 字）"), "{scanned}");

        let out_of_range = read(&store, &id, 3).unwrap_err();
        assert!(out_of_range.contains("超出范围"), "{out_of_range}");
    }

    #[test]
    fn an_ambiguous_title_is_rejected_instead_of_guessed() {
        let store = temp_store();
        let first = material(&store, "代数 第一卷", &[Some(&["甲"])]);
        let second = material(&store, "代数 第二卷", &[Some(&["乙"])]);
        let error = read(&store, "代数", 1).unwrap_err();
        assert!(error.contains("对应多份材料"), "{error}");
        assert!(error.contains(&first), "候选里要有 id：{error}");
        assert!(error.contains(&second), "候选里要有 id：{error}");

        // 精确标题仍然可用。
        assert!(read(&store, "代数 第一卷", 1).is_ok());
    }

    /// 中文词搜英文材料必然 0 命中。此时返回必须说「换词再试」，
    /// 否则模型会把它读成「材料里没有」。
    #[test]
    fn a_miss_asks_for_another_term_instead_of_concluding_absence() {
        let store = temp_store();
        let id = material(
            &store,
            "English",
            &[Some(&["the central dogma", "transcription"])],
        );
        let out = search(&store, &id, "中心法则").unwrap();
        assert!(out.contains("没有匹配内容"), "{out}");
        assert!(
            out.contains("一次没命中不等于材料里没有"),
            "一次没命中不能变成「材料里没有」：{out}"
        );
    }

    /// schema 是模型唯一能看到的工具说明书：跨语言的说法必须在里面。
    #[test]
    fn the_search_schema_tells_the_model_to_match_the_material_language() {
        let schema: serde_json::Value =
            serde_json::from_str(&schema_of::<SearchMaterialParams>()).unwrap();
        let query = schema
            .get("properties")
            .and_then(|p| p.get("query"))
            .and_then(|q| q.get("description"))
            .and_then(|d| d.as_str())
            .unwrap_or_default();
        assert!(query.contains("material's own language"), "{query}");
        assert!(query.contains("central dogma"), "{query}");
    }

    #[test]
    fn search_hands_out_a_span_that_cite_accepts() {
        let store = temp_store();
        let id = material(&store, "几何", &[Some(&["第一行 向量", "第二行 空间"])]);
        let found = search(&store, &id, "空间").unwrap();
        assert!(found.contains("[block: "), "{found}");
        // 命中行形如：`[block: <id>] #1 第 1 页 [11-13]`
        let header = found
            .lines()
            .find(|line| line.contains("block: "))
            .expect("命中要有头部行");
        let block_id = header
            .split("block: ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .expect("命中里要有 block id")
            .trim_end_matches(']')
            .to_string();
        let span = header
            .split_whitespace()
            .find(|token| {
                token.starts_with('[')
                    && token.ends_with(']')
                    && token
                        .trim_matches(|ch| ch == '[' || ch == ']')
                        .split_once('-')
                        .is_some_and(|(start, end)| {
                            start.parse::<usize>().is_ok() && end.parse::<usize>().is_ok()
                        })
            })
            .expect("命中里要有区间")
            .trim_matches(|ch| ch == '[' || ch == ']')
            .to_string();
        let (start, end) = span.split_once('-').unwrap();
        let payload = cite(
            &store,
            &id,
            &block_id,
            start.parse().unwrap(),
            end.parse().unwrap(),
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(value["block_id"], block_id.as_str());
        assert_eq!(value["page"], 1);
        assert_eq!(value["quote"], "空间", "{payload}");
        assert_eq!(
            value["rects"].as_array().map(|rects| rects.len()),
            Some(1),
            "两行文字里，「空间」只在第二行：{payload}"
        );
    }

    #[test]
    fn two_materials_with_the_same_title_are_rejected_not_picked() {
        // `materials` 上没有唯一标题约束（0009 只覆盖 concepts），所以同名是可能的。
        let store = temp_store();
        let first = material(&store, "同名", &[Some(&["甲"])]);
        let second = material(&store, "同名", &[Some(&["乙"])]);
        let error = read(&store, "同名", 1).unwrap_err();
        assert!(error.contains("对应多份材料"), "{error}");
        assert!(error.contains(&first) && error.contains(&second), "{error}");
    }

    /// 页码在取文流里排最前（Lehninger 那种页），引用仍然要落回它所在的行。
    /// 上一版 fixture 把正文直接由行拼出来，这条永远绿——现在是真形状。
    #[test]
    fn a_page_whose_footer_comes_first_is_still_citable() {
        let store = temp_store();
        let id = material(&store, "页脚", &[Some(&["甲乙丙丁", "戊己庚辛"])]);
        let block = store.blocks_in_page(&id, 1).unwrap().remove(0);
        let content = block.content.clone().unwrap();
        assert!(content.starts_with('1'), "正文以页码开头：{content}");

        let start = content.find("戊己").expect("正文里有这个词");
        let start = content[..start].chars().count();
        let payload = cite(&store, &id, &block.id, start, start + 2).unwrap();
        let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            value["rects"].as_array().unwrap().len(),
            1,
            "几何要跟得上取文流里的位置：{payload}"
        );
        assert_eq!(value["quote"], "戊己");
    }

    /// 网页快照没有行几何：引用**仍然成立**，只是不高亮。
    #[test]
    fn a_citation_without_lines_still_lands() {
        let store = temp_store();
        let id = material(&store, "网页", &[Some(&["甲乙丙丁"])]);
        let block = store.blocks_in_page(&id, 1).unwrap().remove(0);
        let locator = serde_json::to_string(&SourceLocator::Html {
            url: "https://example.com/".into(),
            selector: None,
        })
        .unwrap();
        assert!(
            store
                .replace_block_content(&block.id, "甲乙丙丁", &locator, false)
                .unwrap()
        );

        let payload = cite(&store, &id, &block.id, 0, 2).unwrap();
        let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert!(
            value["rects"].as_array().unwrap().is_empty(),
            "没有几何就不给 rects：{payload}"
        );
        assert_eq!(value["quote"], "甲乙");
        assert!(
            value["note"].as_str().unwrap().contains("没有行级位置信息"),
            "要说清楚为什么不高亮：{payload}"
        );
    }

    /// 老版本解析器写的 locator（行没有字符区间）：引用保留，并提示重新解析。
    #[test]
    fn a_citation_on_stale_lines_keeps_the_reference() {
        let store = temp_store();
        let id = material(&store, "老库", &[Some(&["甲乙丙丁"])]);
        let block = store.blocks_in_page(&id, 1).unwrap().remove(0);
        let stale = vec![LineBox::new(
            Rect {
                x: 0.0,
                y: 10.0,
                width: 200.0,
                height: 12.0,
            },
            "甲乙丙丁",
            Vec::new(),
        )];
        let locator = serde_json::to_string(&SourceLocator::pdf_page_with_lines(1, stale)).unwrap();
        assert!(
            store
                .replace_block_content(&block.id, "甲乙丙丁", &locator, false)
                .unwrap()
        );

        let payload = cite(&store, &id, &block.id, 0, 2).unwrap();
        let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert!(value["rects"].as_array().unwrap().is_empty(), "{payload}");
        assert!(
            value["note"].as_str().unwrap().contains("重新解析"),
            "要告诉用户怎么恢复高亮：{payload}"
        );
    }

    #[test]
    fn an_unknown_block_id_is_rejected() {
        let store = temp_store();
        let id = material(&store, "有块的书", &[Some(&["甲乙"])]);
        let error = cite(&store, &id, "block-nope", 0, 1).unwrap_err();
        assert!(error.contains("找不到块"), "{error}");
        assert!(error.contains("block-nope"), "{error}");
    }

    #[test]
    fn a_term_that_appears_twice_lists_both_spans() {
        // 只报第一处等于替模型指了另一个地方：同一个词出现两次就都列出来。
        let store = temp_store();
        let id = material(&store, "重复词", &[Some(&["群的定义 先看群"])]);
        let found = search(&store, &id, "群").unwrap();
        let header = found
            .lines()
            .find(|line| line.contains("block: "))
            .expect("命中要有头部行");
        // 「群」在「群的定义 先看群」里出现两次，两处都要报（下标按块正文算）。
        let spans: Vec<&str> = header
            .split_whitespace()
            .filter(|token| token.starts_with('[') && token.contains('-') && token.ends_with(']'))
            .collect();
        assert_eq!(spans.len(), 2, "两处都要报：{header}");
        assert!(header.contains("2 处"), "并说明有几处：{header}");
        let block = store
            .blocks_in_page(&id, 1)
            .unwrap()
            .remove(0)
            .content
            .unwrap();
        let block_chars: Vec<char> = block.chars().collect();
        for span in spans {
            let (start, end) = span.trim_matches(['[', ']']).split_once('-').unwrap();
            let slice: String = block_chars
                [start.parse::<usize>().unwrap()..end.parse::<usize>().unwrap()]
                .iter()
                .collect();
            assert_eq!(slice, "群", "报告的区间要正好框住这个词：{header}");
        }
    }

    #[test]
    fn citing_outside_the_block_or_another_material_is_an_error() {
        let store = temp_store();
        let mine = material(&store, "我的书", &[Some(&["甲乙丙丁"])]);
        let other = material(&store, "别人的书", &[Some(&["戊己庚辛"])]);
        let block_id = store
            .blocks_in_page(&mine, 1)
            .unwrap()
            .first()
            .expect("页块")
            .id
            .clone();

        let foreign = cite(&store, &other, &block_id, 0, 2).unwrap_err();
        assert!(foreign.contains("不属于材料"), "{foreign}");

        let out_of_range = cite(&store, &mine, &block_id, 0, 99).unwrap_err();
        assert!(out_of_range.contains("超出本块正文长度"), "{out_of_range}");

        let reversed = cite(&store, &mine, &block_id, 3, 1).unwrap_err();
        assert!(reversed.contains("start 必须小于 end"), "{reversed}");
    }
}
