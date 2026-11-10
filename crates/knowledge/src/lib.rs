//! Knowledge Wiki service — the "world" half of the dual-Wiki system.
//!
//! These are business service interfaces, NOT Agent-facing tools. The Agent
//! must go through the proposal interface; direct mutation here is reserved for
//! the application layer (a user editing their own knowledge base).
//!
//! **Synchronous by design** — see `ueberneon_storage::store` for the rationale.

use std::sync::Arc;

use ueberneon_domain::{Concept, KnowledgeRelation, KnowledgeRelationType, LearnerState, WikiPage};
use ueberneon_storage::Store;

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

    /// Create a Wiki page from the standard concept template and link it.
    fn create_page_for_concept(&self, concept_id: &str, title: &str) -> anyhow::Result<WikiPage>;

    fn list_pages(&self) -> anyhow::Result<Vec<WikiPage>>;
    fn pages_for_concept(&self, concept_id: &str) -> anyhow::Result<Vec<WikiPage>>;
    fn get_page_content(&self, page_id: &str) -> anyhow::Result<String>;

    /// Save page body and bump its version.
    fn save_page_content(&self, page_id: &str, body: &str) -> anyhow::Result<i64>;

    /// Learner state for the sidebar badge, if any.
    fn learner_state(&self, concept_id: &str) -> anyhow::Result<Option<LearnerState>>;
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
        if let Some(existing) = self.store.find_concept_by_title(title)? {
            return Ok(existing);
        }
        self.store.create_concept(title.trim(), None, None)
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
            None,
        )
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
}
