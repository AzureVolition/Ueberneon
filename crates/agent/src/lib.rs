//! Agent Runtime — a single runtime driven by tools + workflows, not by chat.
//!
//! The boundary is deliberate: the Agent may read freely and *propose*, but it
//! may not write to the curated Wiki or Learner state directly. Writes go
//! through `ProposalService` and are applied only after approval.
//!
//! Tools are synchronous (they wrap the local store), so a workflow step is a
//! plain call. The LLM client itself is async and lives in the legacy `llm`
//! crate; workflow orchestration joins the two.

pub mod chat;
pub mod deep;
pub mod deepen;
pub mod json;
pub mod materials;
pub mod plan;
pub mod prompt;
pub mod scan;
pub mod tools;
use std::sync::Arc;

use ueberneon_domain::{ChangeProposal, Concept, LearnerState, LearningEvidence, WikiPage};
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

/// Input for a change proposal.
#[derive(Debug, Clone)]
pub struct NewProposal {
    pub proposal_type: String,
    pub payload: serde_json::Value,
    pub base_version: Option<i64>,
}

/// The only write path for the Agent.
pub trait ProposalService: Send + Sync {
    fn create_proposal(&self, proposal: NewProposal) -> anyhow::Result<ChangeProposal>;
    fn approve_proposal(&self, proposal_id: &str) -> anyhow::Result<()>;
    fn reject_proposal(&self, proposal_id: &str) -> anyhow::Result<()>;
}

// ── Curation policy ────────────────────────────────────────────────────────

/// How much human intervention an Agent action needs. The policy exists so the
/// Agent does not constantly interrupt the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterventionLevel {
    /// Pure material organization / high-confidence extraction.
    None,
    /// Save as candidate; review only when actually used.
    Deferred,
    /// Major ambiguity, conflict, or a change to the curated Wiki.
    Immediate,
}

/// Signals the curation policy looks at. Kept explicit so the decision is
/// inspectable instead of hidden inside a prompt.
#[derive(Debug, Clone, Copy)]
pub struct CurationSignal {
    /// 0.0..=1.0 estimate from the extraction step.
    pub confidence: f64,
    /// Does this touch the curated Wiki (promotion, edit, relation change)?
    pub writes_curated: bool,
    /// Does this change the prerequisite structure of existing knowledge?
    pub alters_prerequisite_structure: bool,
    /// How many times the user has actually opened/used this knowledge.
    pub usage_count: u32,
}

/// The one place that decides whether the Agent may act silently.
pub fn decide(signal: CurationSignal) -> InterventionLevel {
    if signal.alters_prerequisite_structure || signal.writes_curated {
        return InterventionLevel::Immediate;
    }
    if signal.confidence < 0.6 {
        return InterventionLevel::Immediate;
    }
    if signal.confidence < 0.85 || signal.usage_count >= 3 {
        // Low confidence is deferred (keep as candidate), and frequently used
        // knowledge is *suggested* for curation rather than auto-promoted.
        return InterventionLevel::Deferred;
    }
    InterventionLevel::None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(confidence: f64, writes_curated: bool, alters: bool, usage: u32) -> CurationSignal {
        CurationSignal {
            confidence,
            writes_curated,
            alters_prerequisite_structure: alters,
            usage_count: usage,
        }
    }

    #[test]
    fn high_confidence_extraction_is_silent() {
        assert_eq!(decide(sig(0.95, false, false, 0)), InterventionLevel::None);
    }

    #[test]
    fn anything_touching_curated_wiki_needs_immediate_review() {
        assert_eq!(
            decide(sig(0.99, true, false, 0)),
            InterventionLevel::Immediate
        );
        assert_eq!(
            decide(sig(0.99, false, true, 0)),
            InterventionLevel::Immediate
        );
    }

    #[test]
    fn low_confidence_and_usage_are_deferred_or_immediate() {
        assert_eq!(
            decide(sig(0.70, false, false, 0)),
            InterventionLevel::Deferred
        );
        assert_eq!(
            decide(sig(0.40, false, false, 0)),
            InterventionLevel::Immediate
        );
        // Frequently used knowledge gets suggested for curation, not silently promoted.
        assert_eq!(
            decide(sig(0.90, false, false, 5)),
            InterventionLevel::Deferred
        );
    }
}
