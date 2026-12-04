//! Agent Runtime — a single runtime driven by tools + workflows, not by chat.
//!
//! The boundary is deliberate: the Agent may read freely, and may create or edit
//! **修改中**（`editing`）的概念。把人确认过的「已保存」概念改掉不在这条路上——
//! 要改先退回修改中（`AGENTS.md` §2.1 / `docs/decisions/0009`）。
//!
//! Tools are synchronous (they wrap the local store), so a workflow step is a
//! plain call. The LLM client itself is async and lives in the legacy `llm`
//! crate; workflow orchestration joins the two.

pub mod chat;
pub mod json;
pub mod materials;
pub mod plan;
pub mod prompt;
pub mod tools;
use std::sync::Arc;

use ueberneon_domain::{Concept, LearnerState, LearningEvidence, WikiPage};
use ueberneon_knowledge::KnowledgeService;
use ueberneon_learner::LearnerService;

/// Everything the Agent is allowed to read. Cheap to clone (Arc inside).
#[derive(Clone)]
pub struct AgentTools {
    pub knowledge: Arc<dyn KnowledgeService>,
    pub learner: Arc<dyn LearnerService>,
}

impl AgentTools {
    pub fn new(knowledge: Arc<dyn KnowledgeService>, learner: Arc<dyn LearnerService>) -> Self {
        Self { knowledge, learner }
    }

    pub fn search_concepts(&self, query: &str) -> anyhow::Result<Vec<Concept>> {
        self.knowledge.search_concepts(query)
    }

    pub fn get_concept(&self, id: &str) -> anyhow::Result<Option<Concept>> {
        self.knowledge.get_concept(id)
    }

    pub fn get_prerequisites(&self, concept_id: &str) -> anyhow::Result<Vec<Concept>> {
        self.knowledge.get_prerequisites(concept_id)
    }

    pub fn get_prerequisite_chain(
        &self,
        concept_id: &str,
        max_depth: i64,
    ) -> anyhow::Result<Vec<(Concept, i64)>> {
        self.knowledge.get_prerequisite_chain(concept_id, max_depth)
    }

    pub fn get_page(&self, page_id: &str) -> anyhow::Result<Option<WikiPage>> {
        Ok(self
            .knowledge
            .list_pages()?
            .into_iter()
            .find(|p| p.id == page_id))
    }

    pub fn get_learner_state(&self, concept_id: &str) -> anyhow::Result<Option<LearnerState>> {
        self.learner.get_state(concept_id)
    }

    pub fn get_learning_evidence(&self, concept_id: &str) -> anyhow::Result<Vec<LearningEvidence>> {
        self.learner.get_evidence(concept_id)
    }
}
