//! 概念工具 —— Agent 写知识的唯一入口。
//!
//! 两个工具：**建**一个概念、**改**一条概念的正文。边界只有一条：
//!
//! **任何一次写都落在「修改中」（`editing`）。** 改一条已保存的概念不会拒绝，
//! 但会把它退回 `editing`——「已保存」只能由人再点一次（`AGENTS.md` §2.1）。
//! 这样"谁确认过"这个信息永远由人掌握，Agent 再活跃也改不了它。
//!
//! 改动以 diff 回到对话里：`+N −M 行` 加前若干行逐行变化。用户看的是"变了什么"，
//! 不是"现在是什么"——后者去知识页看正文。

use std::sync::{Arc, LazyLock, Mutex};
use ueberneon_storage::markdown;

// 每轮工具注册只保留实际读过的页。原文不进入模型上下文。
type WikiReads = Arc<Mutex<std::collections::HashMap<String, String>>>;

use serde::Deserialize;
use ueberneon_agent_loop::agent::{Tool, ToolContext, ToolResult};
use ueberneon_agent_loop::permission::Decision;
use ueberneon_agent_loop::tools::{CheckableTool, Registry};
use ueberneon_domain::{Concept, ConceptStatus, WikiPage};
use ueberneon_knowledge::{KnowledgeService as _, SqliteKnowledgeService, diff};

/// diff 里最多回几行变化。再多就该去知识页看，而不是把它们倒进对话。
const MAX_DIFF_LINES: usize = 20;

// ── 共用：按 id 或标题找概念 ────────────────────────────────────────────────

fn resolve_concept(
    svc: &SqliteKnowledgeService,
    key: &str,
    project_ids: &[String],
) -> Result<Concept, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("concept 不能为空：给概念 id 或标题".into());
    }
    // 会话绑了项目（可能多个）就只在这些项目里认人：别的项目的概念不许被这个对话改
    // （用户 2026-12-10：概念查询只在对话选定的项目范围内）。
    let in_scope: Vec<Concept> = if project_ids.is_empty() {
        svc.list_concepts()
            .map_err(|e| format!("读概念列表失败：{e}"))?
    } else {
        let mut all = Vec::new();
        for project in project_ids {
            all.extend(
                svc.list_concepts_in_project(project)
                    .map_err(|e| format!("读项目里的概念失败：{e}"))?,
            );
        }
        all
    };

    let is_hit = |c: &Concept| {
        c.title == key
            || c.english_name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(key))
            || c.aliases.iter().any(|a| a == key)
    };
    if let Some(concept) = in_scope.iter().find(|c| c.id == key) {
        return Ok(concept.clone());
    }
    let hits: Vec<Concept> = in_scope.iter().filter(|c| is_hit(c)).cloned().collect();
    match hits.len() {
        1 => Ok(hits.into_iter().next().expect("len checked")),
        0 => {
            // 绑定范围里没有，但库里别处有：说清它在哪儿，而不是「知识库里没有」。
            if !project_ids.is_empty() {
                let elsewhere = svc
                    .get_concept(key)
                    .ok()
                    .flatten()
                    .or_else(|| svc.list_concepts().ok()?.into_iter().find(|c| is_hit(c)));
                if let Some(concept) = elsewhere {
                    let owner = svc
                        .pages_for_concept(&concept.id)
                        .ok()
                        .and_then(|pages| pages.into_iter().next())
                        .and_then(|page| page.project_id)
                        .and_then(|id| svc.store().get_project(&id).ok().flatten())
                        .map(|p| p.name)
                        .unwrap_or_else(|| "另一个项目".into());
                    return Err(format!(
                        "「{}」在项目「{owner}」里，不在这个对话选的项目里。把它加进对话的项目，或去那个项目的对话改它。",
                        concept.title
                    ));
                }
            }
            Err(format!("知识库里没有「{key}」。要新建就用 CreateConcept。"))
        }
        _ => Err(format!(
            "「{key}」对上多条概念，请改用 id：{}",
            hits.iter()
                .map(|c| format!("{}（{}）", c.title, c.id))
                .collect::<Vec<_>>()
                .join("、")
        )),
    }
}

/// 概念的正文页面：一个概念默认一页。
fn first_page(svc: &SqliteKnowledgeService, concept_id: &str) -> Result<Option<WikiPage>, String> {
    svc.pages_for_concept(concept_id)
        .map(|pages| pages.into_iter().next())
        .map_err(|e| format!("读页面失败：{e}"))
}

/// 逐行 diff 的摘要：先一行统计，再列变化行。
fn diff_summary(old: &str, new: &str) -> String {
    let all = diff::lines(old, new);
    let added = all
        .iter()
        .filter(|l| l.kind == diff::DiffKind::Added)
        .count();
    let removed = all
        .iter()
        .filter(|l| l.kind == diff::DiffKind::Removed)
        .count();
    if added == 0 && removed == 0 {
        return "正文没有变化（内容与原来一致）".to_string();
    }

    let mut out = format!("+{added} −{removed} 行\n");
    let changed: Vec<&diff::DiffLine> = all
        .iter()
        .filter(|l| l.kind != diff::DiffKind::Equal)
        .collect();
    for line in changed.iter().take(MAX_DIFF_LINES) {
        let sign = if line.kind == diff::DiffKind::Added {
            "+"
        } else {
            "-"
        };
        out.push_str(&format!("{sign} {}\n", line.text.trim_end()));
    }
    if changed.len() > MAX_DIFF_LINES {
        out.push_str(&format!(
            "…… 还有 {} 行变化，去知识页看全文\n",
            changed.len() - MAX_DIFF_LINES
        ));
    }
    out.push_str(NO_SAVE_HINT);
    out
}

/// 每次写都提醒一次：这不是给人看的礼貌话，是让模型别再建议"我已经保存了"。
const NO_SAVE_HINT: &str = "（状态：修改中。只有用户可以点「保存」。）";

// ── CreateConcept ──────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateConceptParams {
    #[serde(default)]
    #[schemars(
        with = "Option<String>",
        description = "concept (default), insight, question or relation"
    )]
    pub page_type: Option<ueberneon_domain::WikiKind>,
    /// 概念标题，知识库里唯一。
    #[schemars(description = "File title within this project directory")]
    pub title: String,
    /// 正文（Markdown）。
    #[schemars(description = "Wiki Markdown body")]
    pub body: String,
    /// 落在哪个项目（项目名或 id）。对话只选了一个项目时可省略；
    /// 选了多个时必须给，否则会报错列出现有项目。
    #[schemars(
        description = "Target project name or id. Omit when the conversation has exactly one project"
    )]
    pub project: Option<String>,
    /// 一句话摘要（进 frontmatter，参与搜索）。给了就写，不给就是空。
    #[schemars(description = "One-line summary stored in frontmatter; used by concept search")]
    pub description: Option<String>,
    #[schemars(description = "English term if known and missing")]
    pub english_name: Option<String>,
}

fn check_wiki_links(
    service: &SqliteKnowledgeService,
    project: Option<&str>,
    old: &str,
    body: &str,
) -> Result<(), String> {
    use ueberneon_storage::wiki::wiki_links;
    for id in wiki_links(body).difference(&wiki_links(old)) {
        if service.store().wiki_target_in_project(project, id).is_err() {
            return Err(format!(
                "wiki:{id} 无效，请用 SearchConcepts 查同项目页面 ID"
            ));
        }
    }
    Ok(())
}

fn validate_metadata(description: Option<&str>, english: Option<&str>) -> Result<(), String> {
    if [description, english]
        .into_iter()
        .flatten()
        .any(|s| s.contains(['\r', '\n']))
    {
        return Err("摘要和英文名须各写成一行".into());
    }
    Ok(())
}

static CREATE_SCHEMA: LazyLock<String> = LazyLock::new(|| {
    serde_json::to_string(&schemars::schema_for!(CreateConceptParams)).unwrap_or_default()
});

/// create_concept —— 建一个「修改中」的概念。
pub struct CreateConcept {
    knowledge: Arc<SqliteKnowledgeService>,
    /// 对话选的项目（可以多个）。落点是它们中间的一个：只选了一个就用它，
    /// 选了多个就得在参数里说清楚（`project`），不猜。
    project_ids: Vec<String>,
    /// 这段对话的 id：碰过的概念记进 `session_concepts`（对话里的概念列表）。
    session: Option<String>,
}

impl CreateConcept {
    pub fn new(
        knowledge: Arc<SqliteKnowledgeService>,
        project_ids: Vec<String>,
        session: Option<String>,
    ) -> Self {
        Self {
            knowledge,
            project_ids,
            session,
        }
    }

    /// 这次要落在哪个项目：没绑 → 报错；绑一个 → 就是它；绑多个 → 必须指定。
    fn target_project(&self, wanted: Option<&str>) -> Result<String, String> {
        match self.project_ids.len() {
            0 => Err("这个对话还没选项目：先在对话头部选一个知识库项目".into()),
            1 => Ok(self.project_ids[0].clone()),
            _ => {
                let names: Vec<String> = self
                    .project_ids
                    .iter()
                    .filter_map(|id| {
                        self.knowledge
                            .store()
                            .get_project(id)
                            .ok()
                            .flatten()
                            .map(|p| format!("{}（{}）", p.name, p.id))
                    })
                    .collect();
                let Some(wanted) = wanted.map(str::trim).filter(|w| !w.is_empty()) else {
                    return Err(format!(
                        "这个对话选了多个项目，请用 project 参数指定落在哪个：{}",
                        names.join("、")
                    ));
                };
                for id in &self.project_ids {
                    let Ok(Some(project)) = self.knowledge.store().get_project(id) else {
                        continue;
                    };
                    if project.name == wanted || project.id == wanted {
                        return Ok(project.id);
                    }
                }
                Err(format!(
                    "「{wanted}」不在这个对话选的项目里：{}",
                    names.join("、")
                ))
            }
        }
    }

    fn run(&self, params: CreateConceptParams) -> Result<String, String> {
        validate_metadata(
            params.description.as_deref(),
            params.english_name.as_deref(),
        )?;
        let title = params.title.trim().to_string();
        if title.is_empty() {
            return Err("title 不能为空".into());
        }
        if params.body.trim().is_empty() {
            return Err("body 不能为空——空概念没有意义，至少写一句它是什么".into());
        }

        let project_id = self.target_project(params.project.as_deref())?;
        check_wiki_links(&self.knowledge, Some(&project_id), "", &params.body)?;
        if let Some(existing) = self
            .knowledge
            .list_concepts_in_project(&project_id)
            .map_err(|e| format!("读概念列表失败：{e}"))?
            .into_iter()
            .find(|c| {
                c.title == title
                    && self
                        .knowledge
                        .pages_for_concept(&c.id)
                        .is_ok_and(|pages| pages.iter().any(|p| !p.path.contains('/')))
            })
        {
            return Err(format!(
                "「{title}」已经存在（id: {}，状态：{}）。要改它用 EditConcept。",
                existing.id,
                status_label(existing.status)
            ));
        }

        let concept = self
            .knowledge
            .create_wiki_in(
                &project_id,
                "",
                &title,
                params.page_type.unwrap_or_default(),
            )
            .map_err(|e| format!("建概念失败：{e}"))?;
        let page = self
            .knowledge
            .pages_for_concept(&concept.id)
            .map_err(|e| format!("读页面失败：{e}"))?
            .into_iter()
            .next()
            .ok_or_else(|| "概念建好了但没有正文页".to_string())?;
        // 模板页先落一版，再写正文：版本历史里能看出"从模板开始"。
        self.knowledge
            .save_page_metadata(
                &page.id,
                params.body.trim_end(),
                params.description.as_deref(),
                params.english_name.as_deref(),
            )
            .map_err(|e| format!("写正文失败：{e}"))?;

        if let Ok(Some(page)) = first_page(&self.knowledge, &concept.id)
            && let Some(session) = self.session.as_deref()
        {
            // 让对话知道"我碰过这条"：下一轮它出现在概念列表里（0025）。
            let _ = self.knowledge.store().touch_session_concept(
                session,
                &concept.id,
                Some(&page.id),
                &title,
            );
        }
        Ok(format!(
            "已建{kind}「{title}」（状态：{status}）\n概念 id：{id}\n正文 {lines} 行\n{NO_SAVE_HINT}",
            kind = params.page_type.unwrap_or_default().label(),
            title = title,
            status = status_label(ConceptStatus::Editing),
            id = concept.id,
            lines = params.body.lines().count(),
        ))
    }
}

#[async_trait::async_trait]
impl Tool for CreateConcept {
    async fn execute(
        &self,
        _ctx: &ToolContext,
        args: &serde_json::Value,
    ) -> Result<ToolResult, String> {
        let params: CreateConceptParams = serde_json::from_value(args.clone())
            .map_err(|error| format!("CreateConcept 参数错误：{error}"))?;
        self.run(params).map(ToolResult::ok)
    }
}

impl llm::tool::ToolMeta for CreateConcept {
    fn name(&self) -> &str {
        "CreateConcept"
    }
    fn description(&self) -> &str {
        "用户同意后新建 Wiki 草稿。同名先核实 ID。"
    }
    fn schema_str_str(&self) -> &str {
        CREATE_SCHEMA.as_str()
    }
    fn read_only(&self) -> bool {
        false
    }
}

impl CheckableTool for CreateConcept {
    fn check(&self, _ctx: &ToolContext, _args: &serde_json::Value) -> Decision {
        // 建的是「修改中」的概念，不是定稿：可以放行。要审批的写已经不存在了
        // （提案体系 2026-12-04 删掉），这里的边界靠状态本身兜住。
        Decision::Allow
    }
}

// ── EditConcept ────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EditConceptParams {
    /// 概念 id 或标题。
    #[schemars(description = "Concept id or exact title")]
    pub concept: String,
    /// 新的正文（整篇替换，不是补丁）。
    #[schemars(description = "Full replacement Markdown. Read first")]
    pub body: String,
    /// 允许删掉原有的一级/二级标题（默认不许，防误删没读到的节）。
    #[schemars(description = "Allow dropping existing H1/H2 headings. Default false")]
    pub allow_removing_headings: Option<bool>,
    /// 新的一行摘要。不传 = 保持原样（不是清空）。
    #[schemars(description = "New one-line summary. Omit to keep the current one")]
    pub description: Option<String>,
    #[schemars(description = "English term if known and missing")]
    pub english_name: Option<String>,
}

static EDIT_SCHEMA: LazyLock<String> = LazyLock::new(|| {
    serde_json::to_string(&schemars::schema_for!(EditConceptParams)).unwrap_or_default()
});

/// edit_concept —— 改一条概念的正文。已保存的会被退回「修改中」。
pub struct EditConcept {
    reads: Option<WikiReads>,
    knowledge: Arc<SqliteKnowledgeService>,
    /// 会话选的项目（可以多个）：解析与改写都只在这些里面进行。
    project_ids: Vec<String>,
    /// 这段对话的 id：碰过的概念记进 `session_concepts`。
    session: Option<String>,
}

impl EditConcept {
    pub fn new(
        knowledge: Arc<SqliteKnowledgeService>,
        project_ids: Vec<String>,
        session: Option<String>,
    ) -> Self {
        Self {
            reads: None,
            knowledge,
            project_ids,
            session,
        }
    }

    fn run(&self, params: EditConceptParams) -> Result<String, String> {
        validate_metadata(
            params.description.as_deref(),
            params.english_name.as_deref(),
        )?;
        let concept = resolve_concept(&self.knowledge, &params.concept, &self.project_ids)?;
        let page = self
            .knowledge
            .page_in_scope(&concept.id, &self.project_ids)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("「{}」还没有正文页面，先 CreateConcept", concept.title))?;
        let raw = self
            .knowledge
            .store()
            .page_raw(&page)
            .map_err(|e| e.to_string())?;
        if let Some(reads) = &self.reads
            && reads.lock().map_err(|_| "读取记录异常")?.get(&page.id) != Some(&raw)
        {
            return Err("未读取或文件已在别处修改，请先 ReadConcept 核对原文".into());
        }
        let (header, body) = markdown::split_frontmatter(&raw);
        let field = |key| header.and_then(|h| markdown::frontmatter_field(h, key));
        let old = body.trim_start_matches('\n').to_owned();
        let new = params.body.trim_end();
        check_wiki_links(&self.knowledge, page.project_id.as_deref(), &old, new)?;
        // 结构保护：分页读让「没读到的节」变成真实风险，而整篇替换会把它静默抹掉。
        // 原有的一级/二级标题必须都在，除非显式允许删（用户 2026-12-10）。
        if !params.allow_removing_headings.unwrap_or(false) {
            let before: Vec<String> = sections(&old)
                .into_iter()
                .filter(|s| s.level == 1 || s.level == 2)
                .map(|s| s.title)
                .collect();
            let after: Vec<String> = sections(new)
                .into_iter()
                .filter(|s| s.level == 1 || s.level == 2)
                .map(|s| s.title)
                .collect();
            let missing: Vec<&String> = before
                .iter()
                .filter(|title| !after.contains(title))
                .collect();
            if !missing.is_empty() {
                return Err(format!(
                    "这次替换会删掉这些标题：{}。整篇替换容易把没读到的节一起删掉——\
                     先 ReadConcept 把它们读完再来改；确实要删就传 allow_removing_headings: true。",
                    missing
                        .iter()
                        .map(|title| format!("「{title}」"))
                        .collect::<Vec<_>>()
                        .join("、")
                ));
            }
        }
        let english = field("english_name");
        let supplement = params
            .english_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty() && english.is_none());
        let summary = field("description");
        let summary_changed = params
            .description
            .as_deref()
            .is_some_and(|s| s.trim() != summary.as_deref().unwrap_or_default());
        let same_body = new.trim() == old.trim();
        if same_body && !summary_changed && supplement.is_none() {
            return Ok(format!(
                "「{}」的正文没有变化，什么都没写。\n{NO_SAVE_HINT}",
                concept.title
            ));
        }

        let (_, written) = self
            .knowledge
            .store()
            .write_wiki_revision(
                &page.id,
                ueberneon_storage::wiki::WikiEdit {
                    original: &raw,
                    concept_id: &concept.id,
                    body: if same_body { &old } else { new },
                    description: params.description.as_deref().or(summary.as_deref()),
                    english: supplement,
                    status: ConceptStatus::Editing,
                },
            )
            .map_err(|e| format!("写正文失败：{e}"))?;
        if let Some(reads) = &self.reads {
            reads
                .lock()
                .map_err(|_| "读取记录异常")?
                .insert(page.id.clone(), written);
        }
        let dropped = concept.status == ConceptStatus::Saved;
        if let Some(session) = self.session.as_deref() {
            let _ = self.knowledge.store().touch_session_concept(
                session,
                &concept.id,
                Some(&page.id),
                &concept.title,
            );
        }
        let head = if dropped {
            format!(
                "已改「{}」——它原来是已保存的，改动后回到修改中。\n",
                concept.title
            )
        } else {
            format!("已改「{}」。\n", concept.title)
        };
        Ok(format!("{head}{}", diff_summary(&old, new)))
    }
}

#[async_trait::async_trait]
impl Tool for EditConcept {
    async fn execute(
        &self,
        _ctx: &ToolContext,
        args: &serde_json::Value,
    ) -> Result<ToolResult, String> {
        let params: EditConceptParams = serde_json::from_value(args.clone())
            .map_err(|error| format!("EditConcept 参数错误：{error}"))?;
        self.run(params).map(ToolResult::ok)
    }
}

impl llm::tool::ToolMeta for EditConcept {
    fn name(&self) -> &str {
        "EditConcept"
    }
    fn description(&self) -> &str {
        "先 ReadConcept，再整篇替换 Wiki，返回修改中差异。"
    }
    fn schema_str_str(&self) -> &str {
        EDIT_SCHEMA.as_str()
    }
    fn read_only(&self) -> bool {
        false
    }
}

impl CheckableTool for EditConcept {
    fn check(&self, _ctx: &ToolContext, _args: &serde_json::Value) -> Decision {
        Decision::Allow
    }
}

fn status_label(status: ConceptStatus) -> &'static str {
    match status {
        ConceptStatus::Editing => "修改中",
        ConceptStatus::Saved => "已保存",
    }
}

// ── 分节：长正文按标题读 ───────────────────────────────────────────────────

/// 一节超过这么多字符就要再切块。
const SECTION_LIMIT: usize = 4000;

/// 目录里只列到第几级标题；更深的留在节内正文里。
const OUTLINE_MAX_LEVEL: usize = 3;

#[derive(Debug, Clone)]
struct Section {
    level: usize,
    title: String,
    /// 含标题行本身的全文。
    text: String,
}

/// 按 ATX 标题（`#`…`######`）切节。没有标题时整篇算一节（title 为空）。
fn sections(body: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut current: Option<Section> = None;
    let mut preamble = String::new();

    for line in body.lines() {
        let heading = parse_heading(line);
        match heading {
            Some((level, title)) => {
                if let Some(section) = current.take() {
                    out.push(section);
                }
                current = Some(Section {
                    level,
                    title,
                    text: format!("{line}\n"),
                });
            }
            None => match current.as_mut() {
                Some(section) => {
                    section.text.push_str(line);
                    section.text.push('\n');
                }
                None => {
                    preamble.push_str(line);
                    preamble.push('\n');
                }
            },
        }
    }
    if let Some(section) = current {
        out.push(section);
    }
    if !preamble.trim().is_empty() {
        // 第一个标题之前的文字：当成「开头」一段，也算可读的一节。
        out.insert(
            0,
            Section {
                level: 0,
                title: String::new(),
                text: preamble,
            },
        );
    }
    out
}

/// `## 定义` → `(2, "定义")`。不是标题就 `None`。
fn parse_heading(line: &str) -> Option<(usize, String)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = line[hashes..].strip_prefix(' ')?;
    let title = rest.trim().trim_end_matches('#').trim();
    if title.is_empty() {
        return None;
    }
    Some((hashes, title.to_string()))
}

/// 目录项：`(level, title, chars)`，只到 `OUTLINE_MAX_LEVEL` 级。
fn outline(sections: &[Section]) -> Vec<(usize, String, usize)> {
    sections
        .iter()
        .filter(|s| s.level >= 1 && s.level <= OUTLINE_MAX_LEVEL)
        .map(|s| (s.level, s.title.clone(), s.text.chars().count()))
        .collect()
}

/// 把一段长文本按字符切成 `part`（1 起）；返回 `(文本, 第几块, 共几块)`。
fn cut_part(text: &str, part: usize) -> (String, usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= SECTION_LIMIT {
        return (text.to_string(), 1, 1);
    }
    let total = chars.len().div_ceil(SECTION_LIMIT);
    let index = part.clamp(1, total);
    let start = (index - 1) * SECTION_LIMIT;
    let end = (start + SECTION_LIMIT).min(chars.len());
    (chars[start..end].iter().collect(), index, total)
}

fn status_label_of(status: ConceptStatus) -> &'static str {
    match status {
        ConceptStatus::Editing => "修改中",
        ConceptStatus::Saved => "已保存",
    }
}

// ── SearchConcepts ─────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchConceptsParams {
    /// 关键词。空 = 列出这个对话选的项目里的全部概念。
    #[schemars(description = "Title, English name, summary or path. Empty lists pages")]
    pub query: Option<String>,
}

static SEARCH_SCHEMA: LazyLock<String> = LazyLock::new(|| {
    serde_json::to_string(&schemars::schema_for!(SearchConceptsParams)).unwrap_or_default()
});

/// search_concepts —— 在这个对话选定的项目里找概念。
pub struct SearchConcepts {
    knowledge: Arc<SqliteKnowledgeService>,
    project_ids: Vec<String>,
}

impl SearchConcepts {
    pub fn new(knowledge: Arc<SqliteKnowledgeService>, project_ids: Vec<String>) -> Self {
        Self {
            knowledge,
            project_ids,
        }
    }

    fn run(&self, params: SearchConceptsParams) -> Result<String, String> {
        let query = params.query.unwrap_or_default().trim().to_string();
        let mut concepts: Vec<Concept> = if self.project_ids.is_empty() {
            self.knowledge
                .list_concepts()
                .map_err(|e| format!("读概念列表失败：{e}"))?
        } else {
            let mut all = Vec::new();
            for project in &self.project_ids {
                let hits = if query.is_empty() {
                    self.knowledge.list_concepts_in_project(project)
                } else {
                    self.knowledge.search_concepts_in_project(project, &query)
                };
                all.extend(hits.map_err(|e| format!("读项目里的概念失败：{e}"))?);
            }
            all
        };
        // 同一个概念只出现一次（一个概念只属于一个项目，但防具重复绑定）。
        let mut seen = std::collections::HashSet::new();
        concepts.retain(|c| seen.insert(c.id.clone()));

        if concepts.is_empty() {
            return Ok(if query.is_empty() {
                "这个对话选的项目里还没有概念。".to_string()
            } else {
                format!(
                    "没有命中「{query}」。换同义词、换更短的词再搜；确实没有就用 CreateConcept 新建。"
                )
            });
        }

        let mut out = format!("命中 {} 条：\n", concepts.len());
        let shown = concepts.len().min(30);
        for concept in concepts.iter().take(shown) {
            let (path, kind) = self
                .knowledge
                .page_in_scope(&concept.id, &self.project_ids)
                .ok()
                .flatten()
                .map(|page| {
                    (
                        page.path,
                        ueberneon_domain::WikiKind::from_header(&page.page_type).label(),
                    )
                })
                .unwrap_or_else(|| ("（还没有正文页）".to_string(), "概念"));
            out.push_str(&format!(
                "- [{kind}] {}{}（{}，{}）— {}\n",
                concept.title,
                concept
                    .english_name
                    .as_ref()
                    .map(|name| format!(" · {name}"))
                    .unwrap_or_default(),
                concept.id,
                status_label_of(concept.status),
                path
            ));
        }
        if concepts.len() > shown {
            out.push_str(&format!(
                "…… 共 {} 条，只列了前 {shown} 条；缩小关键词再搜。\n",
                concepts.len()
            ));
        }
        out.push_str("用 ReadConcept 读正文（长正文先拿目录，再按节读）。\n");
        Ok(out)
    }
}

#[async_trait::async_trait]
impl Tool for SearchConcepts {
    async fn execute(
        &self,
        _ctx: &ToolContext,
        args: &serde_json::Value,
    ) -> Result<ToolResult, String> {
        let params: SearchConceptsParams = serde_json::from_value(args.clone())
            .map_err(|error| format!("SearchConcepts 参数错误：{error}"))?;
        self.run(params).map(ToolResult::ok)
    }
}

impl llm::tool::ToolMeta for SearchConcepts {
    fn name(&self) -> &str {
        "SearchConcepts"
    }
    fn description(&self) -> &str {
        "在会话项目搜 Wiki 标题、摘要、英文名或路径，返回类型和 ID。"
    }
    fn schema_str_str(&self) -> &str {
        SEARCH_SCHEMA.as_str()
    }
    fn read_only(&self) -> bool {
        true
    }
}

impl CheckableTool for SearchConcepts {
    fn check(&self, _ctx: &ToolContext, _args: &serde_json::Value) -> Decision {
        Decision::Allow
    }
}

// ── ReadConcept ────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReadConceptParams {
    /// 概念 id 或标题。
    #[schemars(description = "Concept id or exact title")]
    pub concept: String,
    /// 读哪一节（标题或序号）。长正文不传它会先给目录。
    #[schemars(
        description = "Section title (or 1-based index). Omit to get an outline of a long page"
    )]
    pub section: Option<String>,
    /// 这一节的第几块（1 起）。一节超过 4000 字符时用。
    #[schemars(description = "1-based chunk inside a section longer than 4000 characters")]
    pub part: Option<u32>,
}

static READ_SCHEMA: LazyLock<String> = LazyLock::new(|| {
    serde_json::to_string(&schemars::schema_for!(ReadConceptParams)).unwrap_or_default()
});

/// read_concept —— 读一条概念的正文；长正文按标题分节、按块给。
pub struct ReadConcept {
    reads: WikiReads,
    knowledge: Arc<SqliteKnowledgeService>,
    project_ids: Vec<String>,
}

impl ReadConcept {
    pub fn new(knowledge: Arc<SqliteKnowledgeService>, project_ids: Vec<String>) -> Self {
        Self {
            reads: WikiReads::default(),
            knowledge,
            project_ids,
        }
    }

    fn run(&self, params: ReadConceptParams) -> Result<String, String> {
        let concept = resolve_concept(&self.knowledge, &params.concept, &self.project_ids)?;
        let page = self
            .knowledge
            .page_in_scope(&concept.id, &self.project_ids)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("「{}」还没有正文页面，先 CreateConcept", concept.title))?;
        let raw = self
            .knowledge
            .store()
            .page_raw(&page)
            .map_err(|e| e.to_string())?;
        let body = markdown::split_frontmatter(&raw)
            .1
            .trim_start_matches('\n')
            .to_owned();
        self.reads
            .lock()
            .map_err(|_| "读取记录异常")?
            .insert(page.id.clone(), raw);
        let english = self
            .knowledge
            .page_english_name(&page.id)
            .map_err(|e| e.to_string())?
            .map(|name| format!("英文名：{name}\n"))
            .unwrap_or_default();
        let prerequisites = self
            .knowledge
            .get_prerequisites(&concept.id)
            .map(|list| list.len())
            .unwrap_or(0);

        let description = self
            .knowledge
            .page_description(&page.id)
            .ok()
            .flatten()
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| "（没有摘要）".to_string());
        let kind = ueberneon_domain::WikiKind::from_header(&page.page_type).label();
        let head = format!(
            "[{kind}]「{}」（id: {}，状态：{}，{} 字符）\n地址：{}\n{english}摘要：{description}\n前置：{prerequisites} 条\n",
            concept.title,
            concept.id,
            status_label_of(concept.status),
            body.chars().count(),
            page.path
        );

        // 短正文直接给全文。
        if body.chars().count() <= SECTION_LIMIT {
            return Ok(format!("{head}---\n{}", body.trim_start_matches('\n')));
        }

        let sections = sections(&body);
        let outline_items = outline(&sections);

        // 指定了节：只给那一节（太长再切块）。
        if let Some(wanted) = params
            .section
            .as_deref()
            .map(str::trim)
            .filter(|w| !w.is_empty())
        {
            // 序号是 1 起的；也接受标题（精确）。
            let picked = wanted
                .parse::<usize>()
                .ok()
                .filter(|index| *index >= 1)
                .and_then(|index| outline_items.get(index - 1))
                .or_else(|| outline_items.iter().find(|(_, title, _)| title == wanted));
            let Some((_, title, _)) = picked else {
                return Err(format!(
                    "这条正文里没有叫「{wanted}」的节。现有：{}",
                    outline_items
                        .iter()
                        .enumerate()
                        .map(|(ix, (_, title, _))| format!("{}．{title}", ix + 1))
                        .collect::<Vec<_>>()
                        .join("、")
                ));
            };
            let text = sections
                .iter()
                .find(|s| s.level >= 1 && s.level <= OUTLINE_MAX_LEVEL && &s.title == title)
                .map(|s| s.text.clone())
                .unwrap_or_default();
            let (chunk, index, total) = cut_part(&text, params.part.unwrap_or(1) as usize);
            let note = if total > 1 {
                format!("（「{title}」第 {index}/{total} 块；用 part 取下一块）\n---\n")
            } else {
                format!("（「{title}」全文）\n---\n")
            };
            return Ok(format!("{head}{note}{chunk}"));
        }

        // 没指定节：给目录 + 第一节（或按块切第一段文字）。
        if outline_items.is_empty() {
            let (chunk, index, total) = cut_part(body.trim_start_matches('\n'), 1);
            return Ok(format!(
                "{head}这篇没有标题，按 {SECTION_LIMIT} 字符分块：第 {index}/{total} 块。\n---\n{chunk}"
            ));
        }

        let mut toc = String::from("目录（用 ReadConcept 的 section 取某一节）：\n");
        for (ix, (level, title, chars)) in outline_items.iter().enumerate() {
            toc.push_str(&format!("{}. [H{level}] {title} — {chars} 字符\n", ix + 1));
        }
        toc.push_str(&format!(
            "共 {} 节 / {} 字符。下面是第一节。\n---\n",
            outline_items.len(),
            body.chars().count()
        ));
        let first_title = &outline_items[0].1;
        let first_text = sections
            .iter()
            .find(|s| &s.title == first_title)
            .map(|s| s.text.clone())
            .unwrap_or_default();
        let (chunk, index, total) = cut_part(&first_text, 1);
        let tail = if total > 1 {
            format!("（「{first_title}」第 {index}/{total} 块）\n")
        } else {
            String::new()
        };
        Ok(format!("{head}{toc}{chunk}{tail}"))
    }
}

#[async_trait::async_trait]
impl Tool for ReadConcept {
    async fn execute(
        &self,
        _ctx: &ToolContext,
        args: &serde_json::Value,
    ) -> Result<ToolResult, String> {
        let params: ReadConceptParams = serde_json::from_value(args.clone())
            .map_err(|error| format!("ReadConcept 参数错误：{error}"))?;
        self.run(params).map(ToolResult::ok)
    }
}

impl llm::tool::ToolMeta for ReadConcept {
    fn name(&self) -> &str {
        "ReadConcept"
    }
    fn description(&self) -> &str {
        "先读再改。长 Wiki 按 section 和 part 读取。"
    }
    fn schema_str_str(&self) -> &str {
        READ_SCHEMA.as_str()
    }
    fn read_only(&self) -> bool {
        true
    }
}

impl CheckableTool for ReadConcept {
    fn check(&self, _ctx: &ToolContext, _args: &serde_json::Value) -> Decision {
        Decision::Allow
    }
}

/// 把概念工具（两个读、两个写）注册进循环。
pub fn register_concept_tools(
    registry: &Registry,
    knowledge: Arc<SqliteKnowledgeService>,
    project_ids: Vec<String>,
    session: Option<String>,
) {
    // 读工具排前面：不知道库里有啥，写也就无从谈起。
    registry.add(Box::new(SearchConcepts::new(
        knowledge.clone(),
        project_ids.clone(),
    )));
    let read = ReadConcept::new(knowledge.clone(), project_ids.clone());
    let edit = EditConcept {
        reads: Some(read.reads.clone()),
        ..EditConcept::new(knowledge.clone(), project_ids.clone(), session.clone())
    };
    registry.add(Box::new(read));
    registry.add(Box::new(edit));
    registry.add(Box::new(CreateConcept::new(
        knowledge,
        project_ids,
        session,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ueberneon_agent_loop::agent::{ActionMode, ToolContext};
    use ueberneon_storage::Store;

    fn ctx() -> ToolContext {
        ToolContext {
            call_id: "test".into(),
            plan_mode: ActionMode::Regular,
            handler: ueberneon_agent_loop::agent::AgentHandler::default(),
            progress: None,
            main_conversation_id: String::new(),
            project_id: None,
            cancel_token: None,
        }
    }

    /// 带一个真实项目的知识服务：概念现在必须落在对话选定的项目里。
    fn svc_with_project(label: &str) -> (Arc<SqliteKnowledgeService>, String, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("ueberneon-tools-{label}-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());
        let root = dir.join("vault");
        std::fs::create_dir_all(&root).unwrap();
        let project = store
            .create_project("代数", &root.to_string_lossy())
            .unwrap();
        (
            Arc::new(SqliteKnowledgeService::new(store)),
            project.id,
            dir,
        )
    }

    fn svc() -> Arc<SqliteKnowledgeService> {
        Arc::new(SqliteKnowledgeService::new(Arc::new(
            Store::open_in_memory().unwrap(),
        )))
    }

    async fn call(tool: &dyn Tool, args: serde_json::Value) -> Result<ToolResult, String> {
        tool.execute(&ctx(), &args).await
    }

    fn body_of(svc: &SqliteKnowledgeService, concept_id: &str) -> String {
        let page = first_page(svc, concept_id).unwrap().expect("有页面");
        svc.get_page_content(&page.id).unwrap()
    }

    /// 建一条有正文的概念，返回概念 id。
    fn concept_with_body(
        svc: &Arc<SqliteKnowledgeService>,
        project: &str,
        title: &str,
        body: &str,
    ) -> String {
        let concept = svc.create_concept_in(project, "", title).unwrap();
        let page = first_page(svc, &concept.id).unwrap().unwrap();
        svc.save_page_content(&page.id, body, None).unwrap();
        concept.id
    }

    #[tokio::test]
    async fn agent_rejects_a_changed_body_even_with_identical_headings() {
        let (svc, project, dir) = svc_with_project("stale");
        let id = concept_with_body(&svc, &project, "群", "# 群\n原文");
        let read = ReadConcept::new(svc.clone(), vec![project.clone()]);
        let edit = EditConcept {
            reads: Some(read.reads.clone()),
            ..EditConcept::new(svc.clone(), vec![project], None)
        };
        call(&read, serde_json::json!({"concept":"群"}))
            .await
            .unwrap();
        let page = first_page(&svc, &id).unwrap().unwrap();
        svc.save_page_content(&page.id, "# 群\n用户修改", None)
            .unwrap();
        let args = serde_json::json!({"concept":"群","body":"# 群\n新草稿"});
        assert!(
            call(&edit, args.clone())
                .await
                .unwrap_err()
                .contains("ReadConcept")
        );
        assert_eq!(body_of(&svc, &id), "# 群\n用户修改");
        call(&read, serde_json::json!({"concept":"群"}))
            .await
            .unwrap();
        call(&edit, args).await.unwrap();
        assert_eq!(body_of(&svc, &id), "# 群\n新草稿");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[tokio::test]
    async fn searching_lists_the_concepts_in_the_session_projects() {
        let (svc, a, b, dir) = two_projects();
        concept_with_body(&svc, &a, "伽罗瓦群", "# 伽罗瓦群\n\n正文");
        concept_with_body(&svc, &b, "基本群", "# 基本群\n\n正文");

        // 只选 A：看不到 B 的概念。
        let only_a = call(
            &SearchConcepts::new(svc.clone(), vec![a.clone()]),
            serde_json::json!({}),
        )
        .await
        .unwrap();
        assert!(only_a.output.contains("伽罗瓦群"), "{}", only_a.output);
        assert!(!only_a.output.contains("基本群"), "{}", only_a.output);

        // 两个都选：两条都在。
        let both = call(
            &SearchConcepts::new(svc.clone(), vec![a.clone(), b.clone()]),
            serde_json::json!({}),
        )
        .await
        .unwrap();
        assert!(both.output.contains("伽罗瓦群") && both.output.contains("基本群"));

        // 关键词没命中：给出下一步，而不是「库里没有」。
        let miss = call(
            &SearchConcepts::new(svc.clone(), vec![a.clone()]),
            serde_json::json!({"query": "不存在的词"}),
        )
        .await
        .unwrap();
        assert!(miss.output.contains("没有命中"), "{}", miss.output);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn agent_fills_missing_english_once_without_overwriting_user_metadata() {
        let (svc, project, dir) = svc_with_project("english");
        let scope = vec![project];
        let create = CreateConcept::new(svc.clone(), scope.clone(), None);
        assert!(
            call(
                &create,
                serde_json::json!({"title":"群","body":"运算","english_name":"Group\nfoo: bar"})
            )
            .await
            .is_err()
        );
        call(
            &create,
            serde_json::json!({"title":"群","body":"运算","english_name":"Group"}),
        )
        .await
        .unwrap();
        let edit = EditConcept::new(svc.clone(), scope.clone(), None);
        call(
            &edit,
            serde_json::json!({"concept":"群","body":"群运算","english_name":"Other"}),
        )
        .await
        .unwrap();
        let read = ReadConcept::new(svc.clone(), scope.clone());
        let text = call(&read, serde_json::json!({"concept":"Group"}))
            .await
            .unwrap()
            .output;
        assert!(
            text.contains("英文名：Group") && text.contains("群运算") && !text.contains("依据")
        );
        call(&create, serde_json::json!({"title":"环","body":"运算"}))
            .await
            .unwrap();
        call(&edit,serde_json::json!({"concept":"环","body":"运算","english_name":"Ring","description":"代数结构"})).await.unwrap();
        let text = call(&read, serde_json::json!({"concept":"环"}))
            .await
            .unwrap()
            .output;
        assert!(text.contains("英文名：Ring") && text.contains("摘要：代数结构"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn reading_a_short_concept_returns_the_whole_body() {
        let (svc, a, dir) = svc_with_project("read-short");
        concept_with_body(&svc, &a, "基", "# 基\n\n线性无关且张成。\n");

        let out = call(
            &ReadConcept::new(svc.clone(), vec![a.clone()]),
            serde_json::json!({"concept": "基"}),
        )
        .await
        .unwrap();
        assert!(out.output.contains("线性无关且张成"), "{}", out.output);
        assert!(
            out.output.contains("修改中"),
            "头信息要有状态：{}",
            out.output
        );
        assert!(!out.output.contains("目录"), "短正文不该给目录");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn reading_a_long_concept_returns_an_outline_first() {
        let (svc, a, dir) = svc_with_project("read-long");
        let filler = "x".repeat(4500);
        let body =
            format!("# 伽罗瓦群\n\n## 定义\n\n{filler}\n\n## 例子\n\n{filler}\n\n### 小例\n\n短\n");
        concept_with_body(&svc, &a, "伽罗瓦群", &body);

        let out = call(
            &ReadConcept::new(svc.clone(), vec![a.clone()]),
            serde_json::json!({"concept": "伽罗瓦群"}),
        )
        .await
        .unwrap();
        assert!(
            out.output.contains("目录"),
            "长正文先给目录：{}",
            out.output
        );
        assert!(out.output.contains("定义") && out.output.contains("例子"));
        assert!(out.output.contains("H2"), "目录里要标层级：{}", out.output);
        assert!(out.output.contains("[H3] 小例"), "{}", out.output);

        // 按序号取第三节（目录顺序：1 伽罗瓦群 / 2 定义 / 3 例子 / 4 小例）。
        let section = call(
            &ReadConcept::new(svc.clone(), vec![a.clone()]),
            serde_json::json!({"concept": "伽罗瓦群", "section": "3"}),
        )
        .await
        .unwrap();
        assert!(section.output.contains("例子"), "{}", section.output);
        assert!(
            section.output.contains("第 1/"),
            "一节超长要分块并说明：{}",
            section.output
        );
        // 只返回那一节：不含「定义」正文。
        assert!(!section.output.contains("## 定义"), "{}", section.output);

        let part2 = call(
            &ReadConcept::new(svc.clone(), vec![a.clone()]),
            serde_json::json!({"concept": "伽罗瓦群", "section": "例子", "part": 2}),
        )
        .await
        .unwrap();
        assert!(part2.output.contains("第 2/"), "{}", part2.output);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn reading_a_section_that_does_not_exist_lists_the_ones_that_do() {
        let (svc, a, dir) = svc_with_project("read-miss");
        let filler = "y".repeat(4200);
        concept_with_body(&svc, &a, "群", &format!("# 群\n\n## 定义\n\n{filler}\n"));
        let error = call(
            &ReadConcept::new(svc.clone(), vec![a.clone()]),
            serde_json::json!({"concept": "群", "section": "不存在的节"}),
        )
        .await
        .expect_err("不该猜一节");
        assert!(error.contains("定义"), "要把现有节列出来：{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn editing_refuses_to_drop_a_heading_it_never_read() {
        let (svc, a, dir) = svc_with_project("edit-guard");
        let filler = "z".repeat(3000);
        let body = format!("# 群\n\n## 定义\n\n{filler}\n\n## 例子\n\n{filler}\n");
        concept_with_body(&svc, &a, "群", &body);

        // 只留下第一节：会删掉「例子」——拒绝。
        let error = call(
            &EditConcept::new(svc.clone(), vec![a.clone()], None),
            serde_json::json!({"concept": "群", "body": format!("# 群\n\n## 定义\n\n改过了\n")}),
        )
        .await
        .expect_err("删节要拦");
        assert!(error.contains("例子"), "要说清删了哪一节：{error}");
        assert!(error.contains("allow_removing_headings"), "{error}");

        // 显式允许：可以删。
        call(
            &EditConcept::new(svc.clone(), vec![a.clone()], None),
            serde_json::json!({
                "concept": "群",
                "body": "# 群\n\n## 定义\n\n改过了\n",
                "allow_removing_headings": true,
            }),
        )
        .await
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 两个项目各有一条同名概念：编辑只能碰会话自己那个项目的。
    fn two_projects() -> (
        Arc<SqliteKnowledgeService>,
        String,
        String,
        std::path::PathBuf,
    ) {
        let dir =
            std::env::temp_dir().join(format!("ueberneon-tools-projects-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());
        let a_root = dir.join("a");
        let b_root = dir.join("b");
        std::fs::create_dir_all(&a_root).unwrap();
        std::fs::create_dir_all(&b_root).unwrap();
        let a = store
            .create_project("代数", &a_root.to_string_lossy())
            .unwrap();
        let b = store
            .create_project("拓扑", &b_root.to_string_lossy())
            .unwrap();
        (
            Arc::new(SqliteKnowledgeService::new(store)),
            a.id,
            b.id,
            dir,
        )
    }

    #[tokio::test]
    async fn editing_is_scoped_to_the_session_project() {
        let (svc, a, b, dir) = two_projects();
        // 概念标题在库里是**全局唯一**的（0022 之前就是这样），所以两个项目
        // 不会各有一条同名概念——页面的路径才是按项目唯一的。
        let in_a = svc.create_concept_in(&a, "", "伽罗瓦群").unwrap();
        let in_b = svc.create_concept_in(&b, "", "基本群").unwrap();
        let page_a = first_page(&svc, &in_a.id).unwrap().unwrap();
        let page_b = first_page(&svc, &in_b.id).unwrap().unwrap();
        svc.save_page_content(&page_a.id, "甲项目里的正文", None)
            .unwrap();
        svc.save_page_content(&page_b.id, "乙项目里的正文", None)
            .unwrap();

        // 在项目 B 的对话里改 B 的概念：成功。
        call(
            &EditConcept::new(svc.clone(), vec![b.clone()], None),
            serde_json::json!({"concept": "基本群", "body": "B 改过了"}),
        )
        .await
        .unwrap();
        assert_eq!(svc.get_page_content(&page_b.id).unwrap(), "B 改过了");
        assert_eq!(
            svc.get_page_content(&page_a.id).unwrap(),
            "甲项目里的正文",
            "另一个项目的概念不许被动"
        );

        // 同一个对话里按标题找 A 的概念：找不到，不会改错人。
        let error = call(
            &EditConcept::new(svc.clone(), vec![b.clone()], None),
            serde_json::json!({"concept": "伽罗瓦群", "body": "改错了"}),
        )
        .await
        .expect_err("本项目里没有这个名字");
        assert!(error.contains("代数"), "要说清它在哪个项目：{error}");
        assert_eq!(svc.get_page_content(&page_a.id).unwrap(), "甲项目里的正文");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn editing_a_concept_from_another_project_is_refused() {
        let (svc, a, b, dir) = two_projects();
        let in_a = svc.create_concept_in(&a, "", "伽罗瓦群").unwrap();
        let page_a = first_page(&svc, &in_a.id).unwrap().unwrap();
        svc.save_page_content(&page_a.id, "原来的正文", None)
            .unwrap();

        // 在项目 B 的对话里按 id 点 A 的概念：拒绝，并说明它在哪个项目。
        let error = call(
            &EditConcept::new(svc.clone(), vec![b.clone()], None),
            serde_json::json!({"concept": in_a.id, "body": "偷偷改掉"}),
        )
        .await
        .expect_err("跨项目编辑要拒绝");
        assert!(error.contains("代数"), "要说清在哪个项目里：{error}");
        assert_eq!(
            svc.get_page_content(&page_a.id).unwrap(),
            "原来的正文",
            "被拒的编辑不能落盘"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn typed_wiki_rejects_cross_project_links_on_edit() {
        let (svc, a, b, dir) = two_projects();
        let id = concept_with_body(&svc, &a, "群", "原文");
        let foreign = concept_with_body(&svc, &b, "环", "正文");
        let tool = EditConcept::new(svc.clone(), vec![a, b], None);
        let err = call(
            &tool,
            serde_json::json!({"concept":id,"body":format!("[环](wiki:{foreign})")}),
        )
        .await
        .unwrap_err();
        assert!(err.contains("同项目"));
        assert_eq!(body_of(&svc, &id).trim(), "原文");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[tokio::test]
    async fn typed_wiki_tools_check_ids_and_do_not_publish() {
        let (svc, project, dir) = svc_with_project("typed");
        let id = concept_with_body(&svc, &project, "向量", "正文");
        let create = CreateConcept::new(svc.clone(), vec![project.clone()], None);
        let bad = serde_json::json!({"title":"问题","page_type":"question","body":"[向量](wiki:missing)"});
        assert!(call(&create, bad).await.is_err());
        assert_eq!(svc.list_concepts_in_project(&project).unwrap().len(), 1);
        let body = format!("[向量](wiki:{id})");
        let out = call(
            &create,
            serde_json::json!({"title":"问题","page_type":"question","body":body}),
        )
        .await
        .unwrap();
        assert!(out.output.contains("已建问题"));
        let c = svc
            .search_concepts_in_project(&project, "问题")
            .unwrap()
            .remove(0);
        let page = svc.store().get_page(&c.id).unwrap().unwrap();
        assert_eq!(page.page_type, "question");
        assert!(svc.store().saved_markdown(&page).unwrap().is_none());
        let list = call(
            &SearchConcepts::new(svc.clone(), vec![project.clone()]),
            serde_json::json!({"query":"问题"}),
        )
        .await
        .unwrap();
        assert!(list.output.contains("[问题]") && list.output.contains(&c.id));
        let out = call(
            &ReadConcept::new(svc.clone(), vec![project]),
            serde_json::json!({"concept":c.id}),
        )
        .await
        .unwrap();
        assert!(out.output.contains("[问题]") && out.output.contains(&body));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[tokio::test]
    async fn creating_a_concept_writes_editing_and_its_body() {
        let (svc, project, dir) = svc_with_project("create");
        let out = call(
            &CreateConcept::new(svc.clone(), vec![project], None),
            serde_json::json!({
                "title": "Galois 群",
                "body": "# Galois 群\n\n保持 F 逐点不动的自同构全体。",
            }),
        )
        .await
        .expect("应当成功");

        let concept = svc.list_concepts().unwrap().into_iter().next().unwrap();
        assert_eq!(concept.title, "Galois 群");
        assert_eq!(
            concept.status,
            ConceptStatus::Editing,
            "新建的概念必须是修改中"
        );
        assert!(body_of(&svc, &concept.id).contains("自同构全体"));
        assert!(out.output.contains("修改中"), "结果里要报状态：{out:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 建/改概念都记进「这段对话碰过它」——对话里的概念列表靠它。
    #[tokio::test]
    async fn creating_and_editing_record_the_concept_on_the_conversation() {
        let (svc, project, dir) = svc_with_project("session-touch");
        let session = "session-touch-1";
        call(
            &CreateConcept::new(svc.clone(), vec![project.clone()], Some(session.into())),
            serde_json::json!({"title": "群", "body": "# 群\n\n正文\n"}),
        )
        .await
        .unwrap();
        let rows = svc.store().session_concepts(session).unwrap();
        assert_eq!(rows.len(), 1, "建完要记一行：{rows:?}");
        assert_eq!(rows[0].title, "群");
        assert!(rows[0].page_id.is_some(), "要记下正文页");

        // 改一次：还是那一行（同一个概念不重复记）。
        call(
            &EditConcept::new(svc.clone(), vec![project.clone()], Some(session.into())),
            serde_json::json!({"concept": "群", "body": "# 群\n\n改过\n"}),
        )
        .await
        .unwrap();
        assert_eq!(svc.store().session_concepts(session).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_duplicate_title_points_at_edit_instead() {
        let (svc, project, dir) = svc_with_project("dup");
        let tool = CreateConcept::new(svc.clone(), vec![project], None);
        let args = serde_json::json!({"title": "域扩张", "body": "a"});
        call(&tool, args.clone()).await.unwrap();
        let err = call(&tool, args).await.expect_err("重名要报错");
        assert!(
            err.contains("EditConcept"),
            "要告诉模型改用 EditConcept：{err}"
        );
    }

    #[tokio::test]
    async fn editing_a_saved_concept_drops_it_back_to_editing() {
        let svc = svc();
        let concept = svc.create_concept("可分多项式", None).unwrap();
        let page = svc
            .create_page_for_concept(&concept.id, "可分多项式")
            .unwrap();
        svc.save_page_content(&page.id, "# 可分多项式\n\n没有重根。\n", None)
            .unwrap();
        svc.set_concept_status(&concept.id, ConceptStatus::Saved)
            .unwrap();

        let out = call(
            &EditConcept::new(svc.clone(), Vec::new(), None),
            serde_json::json!({
                "concept": "可分多项式",
                "body": "# 可分多项式\n\n没有重根。\n\n等价于与导数互素。",
            }),
        )
        .await
        .expect("改已保存的概念应当成功");

        let after = svc.get_concept(&concept.id).unwrap().unwrap();
        assert_eq!(
            after.status,
            ConceptStatus::Editing,
            "改过就不再是人确认过的那句话"
        );
        assert!(body_of(&svc, &concept.id).contains("与导数互素"));
        assert!(out.output.contains("+2"), "结果里要有 diff：{out:?}");
        assert!(out.output.contains("修改中"));
    }

    #[tokio::test]
    async fn an_unchanged_body_says_nothing_changed() {
        let svc = svc();
        let concept = svc.create_concept("正规扩张", None).unwrap();
        let page = svc
            .create_page_for_concept(&concept.id, "正规扩张")
            .unwrap();
        svc.save_page_content(&page.id, "# 正规扩张\n\n固定的东西。\n", None)
            .unwrap();

        let out = call(
            &EditConcept::new(svc, Vec::new(), None),
            serde_json::json!({"concept": "正规扩张", "body": "# 正规扩张\n\n固定的东西。"}),
        )
        .await
        .unwrap();
        assert!(out.output.contains("没有变化"), "{out:?}");
    }

    /// 两个写工具都不会把概念置成「已保存」。
    #[tokio::test]
    async fn no_tool_writes_the_saved_status() {
        let (svc, project, dir) = svc_with_project("saved");
        call(
            &CreateConcept::new(svc.clone(), vec![project.clone()], None),
            serde_json::json!({"title": "特征子群", "body": "x"}),
        )
        .await
        .unwrap();
        let concept = svc.list_concepts().unwrap().into_iter().next().unwrap();
        svc.set_concept_status(&concept.id, ConceptStatus::Saved)
            .unwrap();
        call(
            &EditConcept::new(svc.clone(), Vec::new(), None),
            serde_json::json!({"concept": "特征子群", "body": "y"}),
        )
        .await
        .unwrap();

        let after = svc.get_concept(&concept.id).unwrap().unwrap();
        assert_eq!(after.status, ConceptStatus::Editing);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
