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

use std::sync::{Arc, LazyLock};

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

    let is_hit = |c: &Concept| c.title == key || c.aliases.iter().any(|a| a == key);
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
const NO_SAVE_HINT: &str = "（状态：修改中。定稿要人自己点「保存」，工具做不到。）";

// ── CreateConcept ──────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateConceptParams {
    /// 概念标题，知识库里唯一。
    #[schemars(description = "Concept title. Must be unique in the knowledge base")]
    pub title: String,
    /// 正文（Markdown）。
    #[schemars(
        description = "Markdown body of the concept page. Keep it short and concrete; the user will edit it with you"
    )]
    pub body: String,
    /// 落在哪个项目（项目名或 id）。对话只选了一个项目时可省略；
    /// 选了多个时必须给，否则会报错列出现有项目。
    #[schemars(
        description = "Target project name or id. Omit when the conversation has exactly one project"
    )]
    pub project: Option<String>,
}

static CREATE_SCHEMA: LazyLock<String> = LazyLock::new(|| {
    serde_json::to_string_pretty(&schemars::schema_for!(CreateConceptParams)).unwrap_or_default()
});

/// create_concept —— 建一个「修改中」的概念。
pub struct CreateConcept {
    knowledge: Arc<SqliteKnowledgeService>,
    /// 对话选的项目（可以多个）。落点是它们中间的一个：只选了一个就用它，
    /// 选了多个就得在参数里说清楚（`project`），不猜。
    project_ids: Vec<String>,
}

impl CreateConcept {
    pub fn new(knowledge: Arc<SqliteKnowledgeService>, project_ids: Vec<String>) -> Self {
        Self {
            knowledge,
            project_ids,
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
        let title = params.title.trim().to_string();
        if title.is_empty() {
            return Err("title 不能为空".into());
        }
        if params.body.trim().is_empty() {
            return Err("body 不能为空——空概念没有意义，至少写一句它是什么".into());
        }

        // 同名先挡：重名会让后续的 EditConcept 分不清指谁。
        if let Some(existing) = self
            .knowledge
            .list_concepts()
            .map_err(|e| format!("读概念列表失败：{e}"))?
            .into_iter()
            .find(|c| c.title == title)
        {
            return Err(format!(
                "「{title}」已经存在（id: {}，状态：{}）。要改它用 EditConcept。",
                existing.id,
                status_label(existing.status)
            ));
        }

        // 落在对话选定的项目里（选一个就是它；选多个要在参数里指定）。
        let project_id = self.target_project(params.project.as_deref())?;
        let concept = self
            .knowledge
            .create_concept_in(&project_id, "", &title)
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
            .save_page_content(&page.id, params.body.trim_end())
            .map_err(|e| format!("写正文失败：{e}"))?;

        Ok(format!(
            "已建概念「{title}」（状态：{status}）\n概念 id：{id}\n正文 {lines} 行\n{NO_SAVE_HINT}",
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
        "在知识库里新建一个概念（一条 Markdown 正文），状态是「修改中」。\
         知识库里没有这个东西、且用户认可要记下来时调用。同名已存在会报错并给出 id，\
         那就改用 EditConcept。新建的概念不会自动定稿——定稿是人的动作。"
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
    #[schemars(
        description = "New Markdown body, replacing the whole page. Read the current body first and keep what should stay"
    )]
    pub body: String,
}

static EDIT_SCHEMA: LazyLock<String> = LazyLock::new(|| {
    serde_json::to_string_pretty(&schemars::schema_for!(EditConceptParams)).unwrap_or_default()
});

/// edit_concept —— 改一条概念的正文。已保存的会被退回「修改中」。
pub struct EditConcept {
    knowledge: Arc<SqliteKnowledgeService>,
    /// 会话选的项目（可以多个）：解析与改写都只在这些里面进行。
    project_ids: Vec<String>,
}

impl EditConcept {
    pub fn new(knowledge: Arc<SqliteKnowledgeService>, project_ids: Vec<String>) -> Self {
        Self {
            knowledge,
            project_ids,
        }
    }

    fn run(&self, params: EditConceptParams) -> Result<String, String> {
        let concept = resolve_concept(&self.knowledge, &params.concept, &self.project_ids)?;
        let page = first_page(&self.knowledge, &concept.id)?
            .ok_or_else(|| format!("「{}」还没有正文页面，先 CreateConcept", concept.title))?;
        let old = self
            .knowledge
            .get_page_content(&page.id)
            .map_err(|e| format!("读正文失败：{e}"))?;

        let new = params.body.trim_end();
        if new.trim() == old.trim() {
            return Ok(format!(
                "「{}」的正文没有变化，什么都没写。\n{NO_SAVE_HINT}",
                concept.title
            ));
        }

        self.knowledge
            .save_page_content(&page.id, new)
            .map_err(|e| format!("写正文失败：{e}"))?;

        // 已保存的被改过就不再是"人确认过的那句话"，退回修改中。
        let dropped = if concept.status == ConceptStatus::Saved {
            self.knowledge
                .set_concept_status(&concept.id, ConceptStatus::Editing)
                .map_err(|e| format!("退回修改中失败：{e}"))?;
            true
        } else {
            false
        };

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
        "改一条概念的 Markdown 正文（整篇替换）。改已保存的概念会被退回「修改中」，\
         因为改动之后它就不再是人确认过的那句话了。结果里会带逐行 diff：把变化讲给用户听。"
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

/// 把两个写概念的工具注册进循环。
pub fn register_concept_tools(
    registry: &Registry,
    knowledge: Arc<SqliteKnowledgeService>,
    project_ids: Vec<String>,
) {
    registry.add(Box::new(EditConcept::new(
        knowledge.clone(),
        project_ids.clone(),
    )));
    registry.add(Box::new(CreateConcept::new(knowledge, project_ids)));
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
        svc.save_page_content(&page_a.id, "甲项目里的正文").unwrap();
        svc.save_page_content(&page_b.id, "乙项目里的正文").unwrap();

        // 在项目 B 的对话里改 B 的概念：成功。
        call(
            &EditConcept::new(svc.clone(), vec![b.clone()]),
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
            &EditConcept::new(svc.clone(), vec![b.clone()]),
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
        svc.save_page_content(&page_a.id, "原来的正文").unwrap();

        // 在项目 B 的对话里按 id 点 A 的概念：拒绝，并说明它在哪个项目。
        let error = call(
            &EditConcept::new(svc.clone(), vec![b.clone()]),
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
    async fn creating_a_concept_writes_editing_and_its_body() {
        let (svc, project, dir) = svc_with_project("create");
        let out = call(
            &CreateConcept::new(svc.clone(), vec![project]),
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

    #[tokio::test]
    async fn a_duplicate_title_points_at_edit_instead() {
        let (svc, project, dir) = svc_with_project("dup");
        let tool = CreateConcept::new(svc.clone(), vec![project]);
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
        svc.save_page_content(&page.id, "# 可分多项式\n\n没有重根。\n")
            .unwrap();
        svc.set_concept_status(&concept.id, ConceptStatus::Saved)
            .unwrap();

        let out = call(
            &EditConcept::new(svc.clone(), Vec::new()),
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
        svc.save_page_content(&page.id, "# 正规扩张\n\n固定的东西。\n")
            .unwrap();

        let out = call(
            &EditConcept::new(svc, Vec::new()),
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
            &CreateConcept::new(svc.clone(), vec![project.clone()]),
            serde_json::json!({"title": "特征子群", "body": "x"}),
        )
        .await
        .unwrap();
        let concept = svc.list_concepts().unwrap().into_iter().next().unwrap();
        svc.set_concept_status(&concept.id, ConceptStatus::Saved)
            .unwrap();
        call(
            &EditConcept::new(svc.clone(), Vec::new()),
            serde_json::json!({"concept": "特征子群", "body": "y"}),
        )
        .await
        .unwrap();

        let after = svc.get_concept(&concept.id).unwrap().unwrap();
        assert_eq!(after.status, ConceptStatus::Editing);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
