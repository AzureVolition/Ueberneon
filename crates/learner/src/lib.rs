//! Learner Wiki service — the "user" half of the dual-Wiki system.
//!
//! The Agent never updates `LearnerState` directly: it submits an assessment
//! proposal that the user approves before the state changes. What lives here is
//! the *record* layer used by the application (and, after approval, by the
//! proposal applier).
//!
//! Synchronous by design — see `ueberneon_storage::store`.

use std::sync::Arc;

use ueberneon_domain::{
    Ability, AbilityScore, EvidenceType, LearnerState, LearnerStatus, LearningEvidence,
};
use ueberneon_storage::Store;

pub trait LearnerService: Send + Sync {
    fn get_state(&self, concept_id: &str) -> anyhow::Result<Option<LearnerState>>;
    fn set_status(
        &self,
        concept_id: &str,
        status: LearnerStatus,
        confidence: Option<f64>,
    ) -> anyhow::Result<()>;
    fn set_ability(
        &self,
        concept_id: &str,
        ability: Ability,
        score: Option<f64>,
    ) -> anyhow::Result<()>;
    fn abilities(&self, concept_id: &str) -> anyhow::Result<Vec<AbilityScore>>;

    fn record_evidence(
        &self,
        concept_id: &str,
        evidence_type: EvidenceType,
        content: &str,
        source_id: Option<&str>,
    ) -> anyhow::Result<LearningEvidence>;
    fn get_evidence(&self, concept_id: &str) -> anyhow::Result<Vec<LearningEvidence>>;
}

pub struct SqliteLearnerService {
    store: Arc<Store>,
}

impl SqliteLearnerService {
    pub fn new(store: Arc<Store>) -> Self {
        Self { store }
    }
}

impl LearnerService for SqliteLearnerService {
    fn get_state(&self, concept_id: &str) -> anyhow::Result<Option<LearnerState>> {
        self.store.get_learner_state(concept_id)
    }

    fn set_status(
        &self,
        concept_id: &str,
        status: LearnerStatus,
        confidence: Option<f64>,
    ) -> anyhow::Result<()> {
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        self.store
            .set_learner_status(concept_id, status, confidence)
    }

    fn set_ability(
        &self,
        concept_id: &str,
        ability: Ability,
        score: Option<f64>,
    ) -> anyhow::Result<()> {
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        self.store.set_ability(concept_id, ability, score)
    }

    fn abilities(&self, concept_id: &str) -> anyhow::Result<Vec<AbilityScore>> {
        Ok(self
            .store
            .get_learner_state(concept_id)?
            .map(|s| s.abilities)
            .unwrap_or_default())
    }

    fn record_evidence(
        &self,
        concept_id: &str,
        evidence_type: EvidenceType,
        content: &str,
        source_id: Option<&str>,
    ) -> anyhow::Result<LearningEvidence> {
        if content.trim().is_empty() {
            anyhow::bail!("学习证据内容不能为空");
        }
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        self.store
            .add_evidence(concept_id, evidence_type, content, source_id)
    }

    fn get_evidence(&self, concept_id: &str) -> anyhow::Result<Vec<LearningEvidence>> {
        self.store.list_evidence(concept_id)
    }
}
