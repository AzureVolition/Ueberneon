//! Knowledge Wiki service — the "world" half of the dual-Wiki system.
//!
//! These are business service interfaces, NOT Agent-facing tools. Direct
//! mutation here belongs to the application layer (a user, or a user working
//! with the Agent in a conversation, editing their own knowledge base).
//!
//! **Synchronous by design** — see `ueberneon_storage::store` for the rationale.

pub mod diff;

use std::sync::Arc;

use ueberneon_domain::{
    Concept, ConceptStatus, KnowledgeRelation, KnowledgeRelationType, LearnerState, WikiPage,
};
use ueberneon_storage::Store;

pub trait KnowledgeService: Send + Sync {
    fn create_concept(&self, title: &str, description: Option<&str>) -> anyhow::Result<Concept>;

    /// Return the existing concept with this title, or create it.
    fn ensure_concept(&self, title: &str) -> anyhow::Result<Concept>;

    /// 某个项目里的概念。项目视图必须用它——`list_concepts` 是全局的。
    fn list_concepts_in_project(&self, project_id: &str) -> anyhow::Result<Vec<Concept>>;

    /// 项目内的概念检索。
    fn search_concepts_in_project(
        &self,
        project_id: &str,
        query: &str,
    ) -> anyhow::Result<Vec<Concept>>;

    fn get_concept(&self, id: &str) -> anyhow::Result<Option<Concept>>;
    fn list_concepts(&self) -> anyhow::Result<Vec<Concept>>;
    fn search_concepts(&self, query: &str) -> anyhow::Result<Vec<Concept>>;

    /// Direct prerequisites (one hop) of a concept.
    fn get_prerequisites(&self, concept_id: &str) -> anyhow::Result<Vec<Concept>>;

    /// Concepts that depend on this one (reverse prerequisite edges).
    fn get_dependents(&self, concept_id: &str) -> anyhow::Result<Vec<Concept>>;

    /// `(material_id, material_title, page)` evidence for accepted prerequisite
    /// edges pointing at this concept.
    fn prerequisite_sources(&self, concept_id: &str) -> anyhow::Result<Vec<(String, String, u32)>>;

    /// Transitive prerequisites with depth, nearest first.
    fn get_prerequisite_chain(
        &self,
        concept_id: &str,
        max_depth: i64,
    ) -> anyhow::Result<Vec<(Concept, i64)>>;

    fn add_prerequisite(
        &self,
        prerequisite_id: &str,
        of_concept_id: &str,
    ) -> anyhow::Result<KnowledgeRelation>;

    /// Replace a concept's aliases. Aliases are how the same knowledge entity
    /// ("线性变换" / "线性映射" / "linear transformation") stays one Concept
    /// instead of being re-extracted as duplicates.
    fn set_aliases(&self, concept_id: &str, aliases: &[String]) -> anyhow::Result<()>;

    /// 直接改状态：`Editing` ↔ `Saved`。
    ///
    /// 两个方向都不需要依据——依据是属性，不是闸门（`docs/decisions/0009`）。
    /// 唯一的人为约束在调用方：Agent 不得把概念置成 `Saved`（`AGENTS.md` §2.1）。
    fn set_concept_status(&self, concept_id: &str, status: ConceptStatus) -> anyhow::Result<()>;

    /// 给概念挂一条依据（指向某份材料的某一段原文）。
    fn add_concept_evidence(&self, concept_id: &str, block_id: &str) -> anyhow::Result<()>;

    /// 概念的依据列表，带材料标题、页码与原文片段。
    fn concept_evidence(
        &self,
        concept_id: &str,
    ) -> anyhow::Result<Vec<ueberneon_storage::store::ConceptEvidenceRow>>;

    /// 每个概念的依据条数（列表页一次问完）。
    fn concept_evidence_counts(&self) -> anyhow::Result<std::collections::HashMap<String, usize>>;

    /// 把概念定稿（`Saved`）。**人工动作，Agent 不得调用**（`AGENTS.md` §2.1）。
    ///
    /// 不检查依据。名字里没有 "promote" 是因为它不再是一次"晋升"：没有闸门要跨。
    fn mark_concept_saved(&self, concept_id: &str) -> anyhow::Result<()>;

    /// Create a Wiki page from the standard concept template and link it.
    fn create_page_for_concept(&self, concept_id: &str, title: &str) -> anyhow::Result<WikiPage>;

    /// 在项目子目录新建一份 Markdown 文件。
    ///
    /// `rel_dir` 是相对项目根的目录（`""` = 项目根），不存在就建——
    /// 「地址里写一个新分组」本来就是这个意思。
    fn create_concept_in(
        &self,
        project_id: &str,
        rel_dir: &str,
        title: &str,
    ) -> anyhow::Result<Concept>;

    fn create_wiki_in(
        &self,
        project_id: &str,
        rel_dir: &str,
        title: &str,
        kind: ueberneon_domain::WikiKind,
    ) -> anyhow::Result<Concept>;

    /// 项目里有哪些分组（磁盘目录；空目录也算）。
    fn groups_in_project(&self, project_id: &str) -> anyhow::Result<Vec<String>>;

    /// 建一个分组（= 在项目根下建目录）。
    fn create_group(&self, project_id: &str, rel_dir: &str) -> anyhow::Result<String>;

    /// 改名 = 改文件名。概念 id 不变，正文跟着文件走。
    fn rename_concept(&self, concept_id: &str, new_title: &str) -> anyhow::Result<WikiPage>;

    /// 换分组 = 移动文件。概念 id 不变。
    fn move_concept(&self, concept_id: &str, rel_dir: &str) -> anyhow::Result<WikiPage>;

    /// 把一个已有目录登记成项目，并把目录里的 `.md` 各变成一个概念。
    ///
    /// 返回 `(项目, 新登记了几个概念)`。应用**不改名、不搬动、不删**目录里的文件。
    fn import_project(
        &self,
        name: &str,
        root: &str,
    ) -> anyhow::Result<(ueberneon_domain::Project, usize)>;

    fn list_pages(&self) -> anyhow::Result<Vec<WikiPage>>;
    fn pages_for_concept(&self, concept_id: &str) -> anyhow::Result<Vec<WikiPage>>;
    /// 历史导入可能有跨项目重名链接。只在明确选中的项目内解析页面。
    fn page_in_scope(
        &self,
        concept_id: &str,
        scope: &[String],
    ) -> anyhow::Result<Option<WikiPage>> {
        let mut matches = self.pages_for_concept(concept_id)?.into_iter().filter(|p| {
            scope.is_empty() || p.project_id.as_ref().is_some_and(|id| scope.contains(id))
        });
        let first = matches.next();
        anyhow::ensure!(matches.next().is_none(), "旧记录对应多个文件，请从目录选择");
        Ok(first)
    }

    fn get_page_content(&self, page_id: &str) -> anyhow::Result<String>;

    /// Save page body (and its one-line description) and bump its version.
    ///
    /// 摘要写进 frontmatter，是**权威**；`concepts.description` 只是它的派生索引。
    /// `description = None` 表示「保持原样」——不是清空。
    fn save_page_content(
        &self,
        page_id: &str,
        body: &str,
        description: Option<&str>,
    ) -> anyhow::Result<i64>;

    /// 页面在 frontmatter 里写的摘要（没有就是 `None`）。
    fn page_description(&self, page_id: &str) -> anyhow::Result<Option<String>>;
    fn page_english_name(&self, page_id: &str) -> anyhow::Result<Option<String>>;
    fn save_page_metadata(
        &self,
        page_id: &str,
        body: &str,
        description: Option<&str>,
        english_name: Option<&str>,
    ) -> anyhow::Result<i64>;

    /// 页面的未保存草稿（`.swp`）。没有就是 `None`。
    fn page_swap(
        &self,
        page_id: &str,
    ) -> anyhow::Result<Option<ueberneon_storage::markdown::SwapDraft>>;

    /// 页面正文的 mtime（毫秒）：写草稿时记进 `base-mtime`。
    fn page_mtime_ms(&self, page_id: &str) -> anyhow::Result<u64>;

    /// 写草稿。只写 `.swp`，不动正文。
    fn write_page_swap(
        &self,
        page_id: &str,
        draft: &ueberneon_storage::markdown::SwapDraft,
    ) -> anyhow::Result<()>;

    /// 删草稿（保存成功后调；没有草稿也不算错）。
    fn discard_page_swap(&self, page_id: &str) -> anyhow::Result<()>;

    /// Learner state for the sidebar badge, if any.
    fn learner_state(&self, concept_id: &str) -> anyhow::Result<Option<LearnerState>>;

    // ── Relation review ────────────────────────────────────────────────────
    //
    // 关系没有审核队列了（2026-12-04）：人自己建的前置知识在创建时就是 accepted，
    // Agent 也不再产 proposed 关系（抽取管线已删）。`RelationStatus` 仍然存在，
    // 旧库里可能有 proposed 的行——它们不进图谱，也不再有界面去处理。
}

/// Standard section skeleton. Sections are optional guidance, not a
/// requirement — the user or Agent may leave any of them empty.
pub const CONCEPT_TEMPLATE: &str = "\
# {title}

## Definition

## Intuition

## Properties

## Derivations

## Examples

## Common Misconceptions

## Prerequisites

## Related Concepts

## Sources
";

pub struct SqliteKnowledgeService {
    store: Arc<Store>,
}

impl SqliteKnowledgeService {
    /// 概念当前的第一页。改名/搬家都只对一页操作——多页是以后的事。
    fn page_for_concept(&self, concept_id: &str) -> anyhow::Result<WikiPage> {
        self.page_in_scope(concept_id, &[])?
            .ok_or_else(|| anyhow::anyhow!("概念没有正文页: {concept_id}"))
    }

    pub fn new(store: Arc<Store>) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }
}

impl KnowledgeService for SqliteKnowledgeService {
    fn create_concept(&self, title: &str, description: Option<&str>) -> anyhow::Result<Concept> {
        let title = title.trim();
        if title.is_empty() {
            anyhow::bail!("概念名称不能为空");
        }
        // Refuse silent duplicates: the whole point of a Concept is that it is
        // one stable identity across many pages and materials.
        if let Some(existing) = self.store.find_concept_by_title(title)? {
            anyhow::bail!("概念「{}」已存在（id: {}）", existing.title, existing.id);
        }
        self.store.create_concept(title, description)
    }

    fn ensure_concept(&self, title: &str) -> anyhow::Result<Concept> {
        // One transaction on the store side: a find-then-create here would let
        // two callers both miss and both insert a second concept with the same
        // title.
        self.store.find_or_create_concept(title)
    }

    fn list_concepts_in_project(&self, project_id: &str) -> anyhow::Result<Vec<Concept>> {
        self.store.wiki_files(Some(project_id), None, "")
    }

    fn search_concepts_in_project(
        &self,
        project_id: &str,
        query: &str,
    ) -> anyhow::Result<Vec<Concept>> {
        self.store.wiki_files(Some(project_id), None, query)
    }

    fn get_concept(&self, id: &str) -> anyhow::Result<Option<Concept>> {
        if let Some(file) = self.store.wiki_files(None, Some(id), "")?.pop() {
            return Ok(Some(file));
        }
        self.store.get_concept(id)
    }

    fn list_concepts(&self) -> anyhow::Result<Vec<Concept>> {
        self.search_concepts("")
    }

    fn search_concepts(&self, query: &str) -> anyhow::Result<Vec<Concept>> {
        let mut files = self.store.wiki_files(None, None, query)?;
        for legacy in self.store.search_concepts(query)? {
            if !self
                .store
                .pages_for_concept(&legacy.id)?
                .iter()
                .any(|p| p.project_id.is_some())
            {
                files.push(legacy);
            }
        }
        Ok(files)
    }

    fn get_prerequisites(&self, concept_id: &str) -> anyhow::Result<Vec<Concept>> {
        self.store.direct_prerequisites(concept_id)
    }

    fn get_dependents(&self, concept_id: &str) -> anyhow::Result<Vec<Concept>> {
        self.store.direct_dependents(concept_id)
    }

    fn prerequisite_sources(&self, concept_id: &str) -> anyhow::Result<Vec<(String, String, u32)>> {
        self.store.prerequisite_sources(concept_id)
    }

    fn get_prerequisite_chain(
        &self,
        concept_id: &str,
        max_depth: i64,
    ) -> anyhow::Result<Vec<(Concept, i64)>> {
        self.store.transitive_prerequisites(concept_id, max_depth)
    }

    fn add_prerequisite(
        &self,
        prerequisite_id: &str,
        of_concept_id: &str,
    ) -> anyhow::Result<KnowledgeRelation> {
        self.store.add_relation(
            prerequisite_id,
            of_concept_id,
            KnowledgeRelationType::PrerequisiteOf,
        )
    }

    fn set_aliases(&self, concept_id: &str, aliases: &[String]) -> anyhow::Result<()> {
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        // Keep the list tidy: trimmed, non-empty, de-duplicated, and never
        // equal to the canonical title (that would be a self-reference).
        let title = self
            .store
            .get_concept(concept_id)?
            .map(|c| c.title)
            .unwrap_or_default();
        let mut clean: Vec<String> = Vec::new();
        for alias in aliases {
            let alias = alias.trim();
            if alias.is_empty() || alias == title {
                continue;
            }
            if !clean.iter().any(|existing| existing == alias) {
                clean.push(alias.to_string());
            }
        }
        self.store.set_concept_aliases(concept_id, &clean)
    }

    fn set_concept_status(&self, concept_id: &str, status: ConceptStatus) -> anyhow::Result<()> {
        if self.store.mark_file_state(concept_id, status)? {
            return Ok(());
        }
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        self.store.set_concept_status(concept_id, status)
    }

    fn add_concept_evidence(&self, concept_id: &str, block_id: &str) -> anyhow::Result<()> {
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        self.store.add_concept_evidence(concept_id, block_id)
    }

    fn concept_evidence(
        &self,
        concept_id: &str,
    ) -> anyhow::Result<Vec<ueberneon_storage::store::ConceptEvidenceRow>> {
        self.store.concept_evidence(concept_id)
    }

    fn concept_evidence_counts(&self) -> anyhow::Result<std::collections::HashMap<String, usize>> {
        self.store.concept_evidence_counts()
    }

    fn mark_concept_saved(&self, concept_id: &str) -> anyhow::Result<()> {
        self.set_concept_status(concept_id, ConceptStatus::Saved)
    }

    fn create_page_for_concept(&self, concept_id: &str, title: &str) -> anyhow::Result<WikiPage> {
        let concept = self
            .store
            .get_concept(concept_id)?
            .ok_or_else(|| anyhow::anyhow!("概念不存在: {concept_id}"))?;
        let body = CONCEPT_TEMPLATE.replace("{title}", title);
        let page = self.store.create_page(title, &body, "knowledge")?;
        self.store
            .link_page_concept(&page.id, &concept.id, "describes")?;
        Ok(page)
    }

    fn create_concept_in(
        &self,
        project_id: &str,
        rel_dir: &str,
        title: &str,
    ) -> anyhow::Result<Concept> {
        self.create_wiki_in(project_id, rel_dir, title, Default::default())
    }
    fn create_wiki_in(
        &self,
        project_id: &str,
        rel_dir: &str,
        title: &str,
        kind: ueberneon_domain::WikiKind,
    ) -> anyhow::Result<Concept> {
        let title = title.trim();
        anyhow::ensure!(!title.is_empty(), "页面名称不能为空");
        let body = format!("# {title}\n");
        let page = self
            .store
            .create_page_in(project_id, rel_dir, title, &body, kind.key())?;
        self.get_concept(&page.id)?
            .ok_or_else(|| anyhow::anyhow!("未找到新建文件"))
    }

    fn groups_in_project(&self, project_id: &str) -> anyhow::Result<Vec<String>> {
        self.store.groups_for_project(project_id)
    }

    fn create_group(&self, project_id: &str, rel_dir: &str) -> anyhow::Result<String> {
        if rel_dir.trim().trim_matches('/').is_empty() {
            anyhow::bail!("分组名不能为空");
        }
        self.store.create_group(project_id, rel_dir)
    }

    fn rename_concept(&self, concept_id: &str, new_title: &str) -> anyhow::Result<WikiPage> {
        let new_title = new_title.trim();
        if new_title.is_empty() {
            anyhow::bail!("概念名称不能为空");
        }
        if let Some(page) = self.store.get_page(concept_id)?
            && let Some(project) = page.project_id.as_deref()
        {
            for other in self.store.wiki_files(Some(project), None, new_title)? {
                if other.title == new_title
                    && other.id != concept_id
                    && let Some(target) = self.store.get_page(&other.id)?
                    && std::path::Path::new(&target.path).parent()
                        == std::path::Path::new(&page.path).parent()
                {
                    anyhow::bail!("当前目录已存在同名文件");
                }
            }
            return self.store.move_page(&page.id, None, Some(new_title));
        }
        let concept = self
            .store
            .get_concept(concept_id)?
            .ok_or_else(|| anyhow::anyhow!("概念不存在: {concept_id}"))?;
        if new_title != concept.title
            && let Some(existing) = self.store.find_concept_by_title(new_title)?
        {
            anyhow::bail!("概念「{}」已存在（id: {}）", existing.title, existing.id);
        }
        let page = self.page_for_concept(concept_id)?;
        // 先挪文件（失败就整件事失败），再改概念标题；概念标题失败就把文件挪回去。
        let moved = self.store.move_page(&page.id, None, Some(new_title))?;
        if let Err(error) = self.store.set_concept_title(concept_id, new_title) {
            let _ = self.store.move_page(&page.id, None, Some(&concept.title));
            return Err(error);
        }
        Ok(moved)
    }

    fn move_concept(&self, concept_id: &str, rel_dir: &str) -> anyhow::Result<WikiPage> {
        let page = self.page_for_concept(concept_id)?;
        self.store.move_page(&page.id, Some(rel_dir), None)
    }

    fn import_project(
        &self,
        name: &str,
        root: &str,
    ) -> anyhow::Result<(ueberneon_domain::Project, usize)> {
        let project = self.store.create_project(name, root)?;
        // 扫一遍把文件登记成页面（不读正文，正文本来就是文件）。
        let imported = self.store.scan_project(&project.id)?;
        Ok((project, imported))
    }

    fn list_pages(&self) -> anyhow::Result<Vec<WikiPage>> {
        self.store.list_pages()
    }

    fn pages_for_concept(&self, concept_id: &str) -> anyhow::Result<Vec<WikiPage>> {
        if let Some(page) = self.store.get_page(concept_id)?
            && page.project_id.is_some()
        {
            return Ok(if page.status == "active" {
                vec![page]
            } else {
                vec![]
            });
        }
        self.store.pages_for_concept(concept_id)
    }

    fn get_page_content(&self, page_id: &str) -> anyhow::Result<String> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        self.store.page_body(&page)
    }

    fn save_page_content(
        &self,
        page_id: &str,
        body: &str,
        description: Option<&str>,
    ) -> anyhow::Result<i64> {
        self.save_page_metadata(page_id, body, description, None)
    }
    fn page_english_name(&self, page_id: &str) -> anyhow::Result<Option<String>> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在 {page_id}"))?;
        self.store.page_english_name(&page)
    }
    fn save_page_metadata(
        &self,
        page_id: &str,
        body: &str,
        description: Option<&str>,
        english_name: Option<&str>,
    ) -> anyhow::Result<i64> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        // 「不改摘要」要真的不改：调用方没给就把磁盘上的传下去。
        let description = match description {
            Some(text) => Some(text.to_string()),
            None => self.store.page_description(&page)?,
        };
        self.store
            .save_page_metadata(&page, body, description.as_deref(), english_name)
    }

    fn page_description(&self, page_id: &str) -> anyhow::Result<Option<String>> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        self.store.page_description(&page)
    }

    fn page_swap(
        &self,
        page_id: &str,
    ) -> anyhow::Result<Option<ueberneon_storage::markdown::SwapDraft>> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        self.store.page_swap(&page)
    }

    fn page_mtime_ms(&self, page_id: &str) -> anyhow::Result<u64> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        self.store.page_mtime_ms(&page)
    }

    fn write_page_swap(
        &self,
        page_id: &str,
        draft: &ueberneon_storage::markdown::SwapDraft,
    ) -> anyhow::Result<()> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        self.store.write_page_swap(&page, draft)
    }

    fn discard_page_swap(&self, page_id: &str) -> anyhow::Result<()> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        self.store.discard_page_swap(&page)
    }

    fn learner_state(&self, concept_id: &str) -> anyhow::Result<Option<LearnerState>> {
        self.store.get_learner_state(concept_id)
    }
}

impl SqliteKnowledgeService {
    /// Test/diagnostic helper: create a provisional concept.
    pub fn create_concept_full_svc(&self, title: &str) -> anyhow::Result<Concept> {
        self.store
            .create_concept_full(title, None, &[], ConceptStatus::Editing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use ueberneon_storage::Store;

    fn service() -> SqliteKnowledgeService {
        SqliteKnowledgeService::new(Arc::new(Store::open_in_memory().unwrap()))
    }

    /// 项目里建概念：概念行 + 一页正文，文件就在项目目录里。
    #[test]
    fn creating_in_a_project_writes_the_file_into_the_project_root() {
        let dir = std::env::temp_dir().join(format!("ueberneon-kn-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());
        let svc = SqliteKnowledgeService::new(Arc::clone(&store));
        let root = dir.join("vault");
        std::fs::create_dir_all(&root).unwrap();
        let project = store
            .create_project("几何", &root.to_string_lossy())
            .unwrap();

        let concept = svc
            .create_concept_in(&project.id, "代数", "伽罗瓦群")
            .unwrap();
        assert_eq!(concept.title, "伽罗瓦群");

        let page = svc.pages_for_concept(&concept.id).unwrap().remove(0);
        assert_eq!(page.path, "代数/伽罗瓦群.md");
        assert!(root.join("代数/伽罗瓦群.md").is_file(), "文件要落在项目里");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 改名 = 改文件名，概念 id 不变；重名会被拦下来。
    #[test]
    fn renaming_a_concept_renames_the_file_and_keeps_the_identity() {
        let dir = std::env::temp_dir().join(format!("ueberneon-kn-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());
        let svc = SqliteKnowledgeService::new(Arc::clone(&store));
        let root = dir.join("vault");
        std::fs::create_dir_all(&root).unwrap();
        let project = store
            .create_project("几何", &root.to_string_lossy())
            .unwrap();

        let concept = svc.create_concept_in(&project.id, "", "伽罗瓦群").unwrap();
        let page = svc.rename_concept(&concept.id, "基本群").unwrap();
        assert_eq!(page.path, "基本群.md");
        assert_eq!(
            page.id,
            svc.pages_for_concept(&concept.id).unwrap()[0].id,
            "还是同一页"
        );
        assert!(root.join("基本群.md").is_file());
        assert!(!root.join("伽罗瓦群.md").exists(), "旧文件要消失");
        assert_eq!(
            svc.get_concept(&concept.id).unwrap().unwrap().title,
            "基本群"
        );

        // 另一个概念占了「基本群」这个名字之后，再改名过去要报错。
        svc.create_concept_in(&project.id, "拓扑", "基本群").ok();
        let taken = svc.create_concept_in(&project.id, "", "别的名字").unwrap();
        let error = svc.rename_concept(&taken.id, "基本群").unwrap_err();
        assert!(error.to_string().contains("已存在"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 导入一个已有目录：每个 md 变成一个概念，文件不动。
    #[test]
    fn equally_named_imports_keep_english_names_and_pages_in_their_projects() {
        let dir = std::env::temp_dir().join(format!("ueberneon-kn-{}", Store::next_id("t")));
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let svc = SqliteKnowledgeService::new(Arc::new(Store::open(ws).unwrap()));
        let import = |name: &str, english: &str| {
            let root = dir.join(name);
            std::fs::create_dir_all(&root).unwrap();
            let raw = format!("---\ntitle: 环\nenglish_name: {english}\n---\n{name}");
            std::fs::write(root.join("环.md"), &raw).unwrap();
            let (project, _) = svc.import_project(name, &root.to_string_lossy()).unwrap();
            assert_eq!(std::fs::read_to_string(root.join("环.md")).unwrap(), raw);
            project.id
        };
        let a = import("代数", "Ring");
        let b = import("图论", "Cycle");
        let ca = svc
            .search_concepts_in_project(&a, "Ring")
            .unwrap()
            .remove(0);
        let cb = svc
            .search_concepts_in_project(&b, "Cycle")
            .unwrap()
            .remove(0);
        assert_ne!(ca.id, cb.id);
        assert_eq!(ca.title, cb.title);
        assert!(!svc.store.page_has_concept(&ca.id).unwrap());
        assert!(!svc.store.page_has_concept(&cb.id).unwrap());
        let fresh = svc.create_concept_in(&a, "分组", "环").unwrap();
        assert!(!svc.store.page_has_concept(&fresh.id).unwrap());
        assert!(svc.store.list_concepts().unwrap().is_empty());
        assert!(
            svc.search_concepts_in_project(&a, "Cycle")
                .unwrap()
                .is_empty()
        );
        assert!(
            svc.page_in_scope(&ca.id, std::slice::from_ref(&b))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            svc.page_in_scope(&cb.id, &[b]).unwrap().unwrap().title,
            "环"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn importing_a_folder_turns_markdown_into_concepts() {
        let dir = std::env::temp_dir().join(format!("ueberneon-kn-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());
        let svc = SqliteKnowledgeService::new(Arc::clone(&store));
        let root = dir.join("notes");
        std::fs::create_dir_all(root.join("代数")).unwrap();
        std::fs::write(
            root.join("代数/伽罗瓦群.md"),
            "---\nid: a\ntitle: 伽罗瓦群\n---\n\n正文\n",
        )
        .unwrap();
        std::fs::write(
            root.join("拓扑.md"),
            "---\nid: b\ntitle: 拓扑\n---\n\n正文\n",
        )
        .unwrap();

        let (project, imported) = svc.import_project("笔记", &root.to_string_lossy()).unwrap();
        assert_eq!(imported, 2, "两个 md 两个概念");
        let titles: Vec<String> = svc
            .list_concepts()
            .unwrap()
            .into_iter()
            .map(|concept| concept.title)
            .collect();
        assert!(titles.contains(&"伽罗瓦群".to_string()), "{titles:?}");
        assert!(titles.contains(&"拓扑".to_string()), "{titles:?}");

        // 再导一次同一个目录：项目已经在库里了 → 报错；换名字导一次也不重复长概念。
        assert!(svc.import_project("笔记", &root.to_string_lossy()).is_err());
        assert_eq!(store.all_pages_for_project(&project.id).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Aliases exist so the same entity does not become three concepts when a
    /// second material names it differently.
    #[test]
    fn ensure_concept_resolves_through_aliases() {
        let svc = service();
        let concept = svc.create_concept("线性映射", None).unwrap();
        svc.set_aliases(
            &concept.id,
            &[
                "线性变换".to_string(),
                "  linear transformation  ".to_string(),
                "线性映射".to_string(), // same as title: dropped
                "".to_string(),         // empty: dropped
                "线性变换".to_string(), // duplicate: dropped
            ],
        )
        .unwrap();

        // Resolving by any alias returns the same concept instead of new ones.
        let by_cn = svc.ensure_concept("线性变换").unwrap();
        let by_en = svc.ensure_concept("Linear Transformation").unwrap();
        assert_eq!(by_cn.id, concept.id);
        assert_eq!(by_en.id, concept.id);
        assert_eq!(svc.list_concepts().unwrap().len(), 1, "no duplicates");

        // Cleaned up: title/empty/duplicate removed.
        let stored = svc.get_concept(&concept.id).unwrap().unwrap();
        assert_eq!(stored.aliases, vec!["线性变换", "linear transformation"]);
    }

    /// 反向关系是概念详情「衍生概念」的数据来源；方向不能反。
    #[test]
    fn dependents_are_the_reverse_of_prerequisites() {
        let svc = service();
        let base = svc.create_concept("向量空间", None).unwrap();
        let derived = svc.create_concept("基", None).unwrap();
        svc.add_prerequisite(&base.id, &derived.id).unwrap();

        assert_eq!(svc.get_prerequisites(&derived.id).unwrap()[0].id, base.id);
        assert_eq!(svc.get_dependents(&base.id).unwrap()[0].id, derived.id);
        assert!(svc.get_dependents(&derived.id).unwrap().is_empty());
        assert!(
            svc.prerequisite_sources(&derived.id).unwrap().is_empty(),
            "手动关系没有原文块，来源必须为空而不是编造"
        );
    }

    #[test]
    fn aliases_cannot_be_set_on_missing_concept() {
        let svc = service();
        assert!(svc.set_aliases("nope", &["x".to_string()]).is_err());
        assert!(
            svc.set_concept_status("nope", ConceptStatus::Saved)
                .is_err()
        );
    }
}
