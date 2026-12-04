//! Knowledge Wiki service — the "world" half of the dual-Wiki system.
//!
//! These are business service interfaces, NOT Agent-facing tools. The Agent
//! must go through the proposal interface; direct mutation here is reserved for
//! the application layer (a user editing their own knowledge base).
//!
//! **Synchronous by design** — see `ueberneon_storage::store` for the rationale.

pub mod diff;

use std::sync::Arc;

use ueberneon_domain::{
    Concept, ConceptStatus, KnowledgeRelation, KnowledgeRelationType, LearnerState, RelationStatus,
    WikiPage,
};
use ueberneon_storage::Store;
use ueberneon_storage::store::ProposedRelationRow;

pub trait KnowledgeService: Send + Sync {
    fn create_concept(
        &self,
        title: &str,
        description: Option<&str>,
        domain: Option<&str>,
    ) -> anyhow::Result<Concept>;

    /// Return the existing concept with this title, or create it.
    fn ensure_concept(&self, title: &str) -> anyhow::Result<Concept>;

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

    fn list_pages(&self) -> anyhow::Result<Vec<WikiPage>>;
    fn pages_for_concept(&self, concept_id: &str) -> anyhow::Result<Vec<WikiPage>>;
    fn get_page_content(&self, page_id: &str) -> anyhow::Result<String>;

    /// Promote a candidate into the curated Wiki: create (or reuse) the
    /// concept, create its page, and record the source page in the body.
    ///
    /// This is the *only* path from candidate → curated knowledge, and it is
    /// invoked by an explicit user action. The Agent can never call it.
    fn promote_candidate(
        &self,
        candidate: &ueberneon_domain::KnowledgeCandidate,
        source_pages: &[u32],
    ) -> anyhow::Result<(Concept, WikiPage)>;

    /// Save page body and bump its version.
    fn save_page_content(&self, page_id: &str, body: &str) -> anyhow::Result<i64>;

    /// Learner state for the sidebar badge, if any.
    fn learner_state(&self, concept_id: &str) -> anyhow::Result<Option<LearnerState>>;

    // ── Relation review ────────────────────────────────────────────────────
    //
    // The Agent may only *propose* relations. These methods are the review
    // surface: what is pending, and the user's decision.

    fn proposed_relations(&self) -> anyhow::Result<Vec<ProposedRelationRow>>;
    fn proposed_relation_count(&self) -> anyhow::Result<i64>;

    fn accept_relation(&self, relation_id: &str) -> anyhow::Result<()>;
    fn reject_relation(&self, relation_id: &str) -> anyhow::Result<()>;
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
    pub fn new(store: Arc<Store>) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }
}

impl KnowledgeService for SqliteKnowledgeService {
    fn create_concept(
        &self,
        title: &str,
        description: Option<&str>,
        domain: Option<&str>,
    ) -> anyhow::Result<Concept> {
        let title = title.trim();
        if title.is_empty() {
            anyhow::bail!("概念名称不能为空");
        }
        // Refuse silent duplicates: the whole point of a Concept is that it is
        // one stable identity across many pages and materials.
        if let Some(existing) = self.store.find_concept_by_title(title)? {
            anyhow::bail!("概念「{}」已存在（id: {}）", existing.title, existing.id);
        }
        self.store.create_concept(title, description, domain)
    }

    fn ensure_concept(&self, title: &str) -> anyhow::Result<Concept> {
        // One transaction on the store side: a find-then-create here would let
        // two callers both miss and both insert a second concept with the same
        // title.
        self.store.find_or_create_concept(title)
    }

    fn get_concept(&self, id: &str) -> anyhow::Result<Option<Concept>> {
        self.store.get_concept(id)
    }

    fn list_concepts(&self) -> anyhow::Result<Vec<Concept>> {
        self.store.list_concepts()
    }

    fn search_concepts(&self, query: &str) -> anyhow::Result<Vec<Concept>> {
        self.store.search_concepts(query)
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
        self.store
            .set_concept_status(concept_id, ConceptStatus::Saved)
    }

    fn promote_candidate(
        &self,
        candidate: &ueberneon_domain::KnowledgeCandidate,
        source_pages: &[u32],
    ) -> anyhow::Result<(Concept, WikiPage)> {
        // Reuse an existing concept when the candidate was `matched`; otherwise
        // create one. Never silently merge into an unrelated concept.
        let concept = match &candidate.matched_concept_id {
            Some(id) => self
                .store
                .get_concept(id)?
                .ok_or_else(|| anyhow::anyhow!("候选指向的概念已不存在: {id}"))?,
            None => self.ensure_concept(&candidate.title)?,
        };

        // One page per concept by default; if the user already curated it, add
        // to that page instead of creating a second one.
        let existing_pages = self.store.pages_for_concept(&concept.id)?;
        let page = match existing_pages.into_iter().next() {
            Some(page) => page,
            None => self.create_page_for_concept(&concept.id, &concept.title)?,
        };

        // Append the candidate's meaning plus its provenance, once.
        //
        // The guard is the section heading, not the title: a double-click (or a
        // re-promotion) must not append the same block twice, and if the user
        // already wrote their own section for this concept, theirs wins.
        let mut body = self.store.page_body(&page)?;
        let heading = format!("### {}", candidate.title);
        if !body.contains(&heading) {
            let pages = if source_pages.is_empty() {
                "来源未记录".to_string()
            } else {
                format!(
                    "来源材料页码：{}",
                    source_pages
                        .iter()
                        .map(|p| p.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            if let Some(description) = &candidate.description {
                body.push_str(&format!(
                    "\n\n### {}\n\n{}\n\n{}\n",
                    candidate.title, description, pages
                ));
            }
            self.store.save_page_body(&page, &body)?;
        }

        // 晋升把候选的依据搬过来，但**不做「转正式」**：那是人工动作（A1）。
        self.store
            .copy_candidate_evidence(&candidate.id, &concept.id)?;
        self.store.set_candidate_status(
            &candidate.id,
            ueberneon_domain::CandidateStatus::Accepted,
            Some(&concept.id),
        )?;

        let page = self.store.get_page(&page.id)?.unwrap_or(page);
        let concept = self.store.get_concept(&concept.id)?.unwrap_or(concept);
        Ok((concept, page))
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

    fn list_pages(&self) -> anyhow::Result<Vec<WikiPage>> {
        self.store.list_pages()
    }

    fn pages_for_concept(&self, concept_id: &str) -> anyhow::Result<Vec<WikiPage>> {
        self.store.pages_for_concept(concept_id)
    }

    fn get_page_content(&self, page_id: &str) -> anyhow::Result<String> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        self.store.page_body(&page)
    }

    fn save_page_content(&self, page_id: &str, body: &str) -> anyhow::Result<i64> {
        let page = self
            .store
            .get_page(page_id)?
            .ok_or_else(|| anyhow::anyhow!("页面不存在: {page_id}"))?;
        self.store.save_page_body(&page, body)
    }

    fn learner_state(&self, concept_id: &str) -> anyhow::Result<Option<LearnerState>> {
        self.store.get_learner_state(concept_id)
    }

    fn proposed_relations(&self) -> anyhow::Result<Vec<ProposedRelationRow>> {
        self.store.list_proposed_relations()
    }

    fn proposed_relation_count(&self) -> anyhow::Result<i64> {
        self.store.proposed_relation_total()
    }

    fn accept_relation(&self, relation_id: &str) -> anyhow::Result<()> {
        // Accepting a relation is what makes it part of the learning path, so it
        // must fail loudly if the relation is not actually pending.
        self.require_pending(relation_id)?;
        self.store
            .set_relation_status(relation_id, RelationStatus::Accepted)
    }

    fn reject_relation(&self, relation_id: &str) -> anyhow::Result<()> {
        // Rejected relations are kept (history + evidence), just excluded from
        // traversal. Deleting would destroy the record of a considered decision.
        self.require_pending(relation_id)?;
        self.store
            .set_relation_status(relation_id, RelationStatus::Rejected)
    }
}

impl SqliteKnowledgeService {
    /// Test/diagnostic helper: create a provisional concept.
    pub fn create_concept_full_svc(&self, title: &str) -> anyhow::Result<Concept> {
        self.store
            .create_concept_full(title, None, None, &[], ConceptStatus::Editing)
    }

    fn require_pending(&self, relation_id: &str) -> anyhow::Result<()> {
        let proposed = self.store.list_proposed_relations()?;
        if proposed.iter().any(|r| r.id == relation_id) {
            Ok(())
        } else {
            anyhow::bail!("关系不存在或已处理: {relation_id}")
        }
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

    /// Aliases exist so the same entity does not become three concepts when a
    /// second material names it differently.
    #[test]
    fn ensure_concept_resolves_through_aliases() {
        let svc = service();
        let concept = svc
            .create_concept("线性映射", None, Some("math/linalg"))
            .unwrap();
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
        let base = svc.create_concept("向量空间", None, None).unwrap();
        let derived = svc.create_concept("基", None, None).unwrap();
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

#[cfg(test)]
mod promotion_tests {
    use super::*;
    use std::sync::Arc;
    use ueberneon_domain::{CandidateStatus, CandidateType, KnowledgeCandidate};
    use ueberneon_storage::Store;

    fn service() -> SqliteKnowledgeService {
        SqliteKnowledgeService::new(Arc::new(Store::open_in_memory().unwrap()))
    }

    fn candidate(title: &str, matched: Option<&str>) -> KnowledgeCandidate {
        KnowledgeCandidate {
            id: "cand-1".into(),
            material_id: "m-1".into(),
            candidate_type: CandidateType::Concept,
            title: title.into(),
            description: Some("来自教材的解释".into()),
            confidence: Some(0.9),
            status: CandidateStatus::Extracted,
            matched_concept_id: matched.map(|s| s.to_string()),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    /// The only path candidate -> curated: explicit promotion by the user.
    #[test]
    fn promote_creates_concept_page_and_records_source_pages() {
        let svc = service();
        let c = candidate("特征值", None);
        let (concept, page) = svc.promote_candidate(&c, &[125, 126]).unwrap();

        assert_eq!(concept.title, "特征值");
        assert_eq!(
            concept.status,
            ConceptStatus::Editing,
            "晋升只复制依据，转正式要人点（A1）"
        );
        assert_eq!(page.title, "特征值");

        let body = svc.get_page_content(&page.id).unwrap();
        assert!(
            body.contains("来自教材的解释"),
            "description must be carried over"
        );
        assert!(
            body.contains("125, 126"),
            "provenance must be recorded: {body}"
        );
        assert!(body.contains("## Definition"), "template sections stay");
    }

    /// Promoting a matched candidate must extend the existing concept, not
    /// create a near-duplicate.
    #[test]
    fn promote_matched_candidate_reuses_existing_concept() {
        let svc = service();
        let existing = svc
            .create_concept("线性映射", Some("原有描述"), None)
            .unwrap();
        let page = svc
            .create_page_for_concept(&existing.id, "线性映射")
            .unwrap();
        svc.save_page_content(&page.id, "# 线性映射\n\n手写内容\n")
            .unwrap();

        let c = candidate("线性变换", Some(&existing.id));
        let (concept, promoted_page) = svc.promote_candidate(&c, &[42]).unwrap();

        assert_eq!(concept.id, existing.id, "must reuse the matched concept");
        assert_eq!(promoted_page.id, page.id, "must reuse the existing page");
        assert_eq!(
            svc.list_concepts().unwrap().len(),
            1,
            "no duplicate concept"
        );

        let body = svc.get_page_content(&page.id).unwrap();
        assert!(body.contains("手写内容"), "user's text must survive");
        assert!(body.contains("42"), "source page appended");
    }

    #[test]
    fn promote_is_idempotent_enough_for_double_clicks() {
        let svc = service();
        let c = candidate("矩阵", None);
        let (_, page) = svc.promote_candidate(&c, &[3]).unwrap();
        let after_first = svc.get_page_content(&page.id).unwrap();

        // Clicking again must not duplicate the concept or spawn a second page.
        let (concept, page2) = svc.promote_candidate(&c, &[3]).unwrap();
        assert_eq!(page2.id, page.id);
        assert_eq!(svc.list_concepts().unwrap().len(), 1);
        assert_eq!(concept.title, "矩阵");
        assert_eq!(after_first, svc.get_page_content(&page.id).unwrap());
    }
}

#[cfg(test)]
mod relation_review_tests {
    use super::*;
    use std::sync::Arc;
    use ueberneon_domain::{ConceptStatus, KnowledgeRelationType, RelationStatus};
    use ueberneon_storage::Store;

    fn service() -> SqliteKnowledgeService {
        SqliteKnowledgeService::new(Arc::new(Store::open_in_memory().unwrap()))
    }

    fn pair(svc: &SqliteKnowledgeService) -> (Concept, Concept) {
        let a = svc.create_concept("行列式", None, None).unwrap();
        let b = svc.create_concept("特征值", None, None).unwrap();
        (a, b)
    }

    fn propose(svc: &SqliteKnowledgeService, from: &Concept, to: &Concept) -> String {
        svc.store()
            .add_relation_full(
                &from.id,
                &to.id,
                KnowledgeRelationType::PrerequisiteOf,
                Some(0.86),
                RelationStatus::Proposed,
                &[],
            )
            .unwrap()
            .id
    }

    #[test]
    fn pending_relations_are_visible_with_titles() {
        let svc = service();
        let (a, b) = pair(&svc);
        propose(&svc, &a, &b);

        let pending = svc.proposed_relations().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].source_title, "行列式");
        assert_eq!(pending[0].target_title, "特征值");
        assert_eq!(
            pending[0].relation_type,
            KnowledgeRelationType::PrerequisiteOf
        );
        assert_eq!(pending[0].confidence, Some(0.86));
        assert_eq!(svc.proposed_relation_count().unwrap(), 1);
    }

    /// The whole point: pending edges are not part of the learning path until
    /// accepted, and accepting is what adds them.
    #[test]
    fn accept_puts_the_relation_into_the_learning_path() {
        let svc = service();
        let (a, b) = pair(&svc);
        let id = propose(&svc, &a, &b);

        assert_eq!(svc.get_prerequisites(&b.id).unwrap().len(), 0);

        svc.accept_relation(&id).unwrap();
        let prerequisites = svc.get_prerequisites(&b.id).unwrap();
        assert_eq!(prerequisites.len(), 1);
        assert_eq!(prerequisites[0].title, "行列式");
        assert!(svc.proposed_relations().unwrap().is_empty());
        assert_eq!(svc.proposed_relation_count().unwrap(), 0);
    }

    #[test]
    fn reject_keeps_the_row_but_excludes_it_from_the_graph() {
        let svc = service();
        let (a, b) = pair(&svc);
        let id = propose(&svc, &a, &b);

        svc.reject_relation(&id).unwrap();
        assert!(svc.proposed_relations().unwrap().is_empty());
        assert_eq!(
            svc.get_prerequisites(&b.id).unwrap().len(),
            0,
            "rejected edges must not be traversed"
        );

        // The decision is recorded, not erased.
        let status: String = svc.store().with_conn(|conn| {
            conn.query_row(
                "SELECT status FROM knowledge_relations WHERE id = ?1",
                [&id],
                |r| r.get(0),
            )
            .unwrap()
        });
        assert_eq!(status, "rejected");
    }

    /// Reviewing twice must fail loudly instead of silently re-applying a
    /// decision the user already made.
    #[test]
    fn reviewing_an_already_handled_relation_is_an_error() {
        let svc = service();
        let (a, b) = pair(&svc);
        let id = propose(&svc, &a, &b);

        svc.accept_relation(&id).unwrap();
        assert!(svc.accept_relation(&id).is_err());
        assert!(svc.reject_relation(&id).is_err());

        // Still exactly one edge, still accepted.
        assert_eq!(svc.get_prerequisites(&b.id).unwrap().len(), 1);
    }

    #[test]
    fn unknown_relation_id_is_an_error() {
        let svc = service();
        assert!(svc.accept_relation("nope").is_err());
        assert!(svc.reject_relation("nope").is_err());
    }

    #[test]
    fn proposed_relations_survive_a_restart() {
        let tmp = std::env::temp_dir().join(format!("ueberneon-relrev-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&tmp);

        let id = {
            let ws = ueberneon_storage::filesystem::Workspace::open(&tmp).unwrap();
            let svc = SqliteKnowledgeService::new(Arc::new(Store::open(ws).unwrap()));
            let (a, b) = pair(&svc);
            propose(&svc, &a, &b)
        };

        let ws = ueberneon_storage::filesystem::Workspace::open(&tmp).unwrap();
        let svc = SqliteKnowledgeService::new(Arc::new(Store::open(ws).unwrap()));
        let pending = svc.proposed_relations().unwrap();
        assert_eq!(pending.len(), 1, "pending review must survive a restart");
        assert_eq!(pending[0].id, id);

        // And it is still actionable after the restart.
        svc.accept_relation(&id).unwrap();
        assert_eq!(svc.proposed_relation_count().unwrap(), 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn concept_status_is_independent_of_relation_review() {
        let svc = service();
        let a = svc.create_concept_full_svc("临时概念").unwrap();
        assert_eq!(a.status, ConceptStatus::Editing);
        // Reviewing relations must not implicitly publish concepts.
        let b = svc.create_concept("正式概念", None, None).unwrap();
        let id = propose(&svc, &a, &b);
        svc.accept_relation(&id).unwrap();
        assert_eq!(
            svc.get_concept(&a.id).unwrap().unwrap().status,
            ConceptStatus::Editing
        );
    }
}
