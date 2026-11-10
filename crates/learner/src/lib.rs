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

    /// Record evidence. `ability`/`score` are optional: reading or a
    /// conversation is evidence of *something* without naming a dimension.
    #[allow(clippy::too_many_arguments)]
    fn record_evidence(
        &self,
        concept_id: &str,
        evidence_type: EvidenceType,
        content: &str,
        ability: Option<Ability>,
        score: Option<f64>,
        source_material_id: Option<&str>,
    ) -> anyhow::Result<LearningEvidence>;

    /// Clear an ability back to "no evidence" (distinct from score 0).
    fn clear_ability(&self, concept_id: &str, ability: Ability) -> anyhow::Result<()>;

    /// Mark the concept reviewed now and schedule the next review.
    fn mark_reviewed(&self, concept_id: &str, next_in_days: i64) -> anyhow::Result<()>;

    /// Whole-library snapshot for the dashboard.
    fn overview(&self) -> anyhow::Result<ueberneon_storage::store::LearnerOverview>;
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
        ability: Option<Ability>,
        score: Option<f64>,
        source_material_id: Option<&str>,
    ) -> anyhow::Result<LearningEvidence> {
        if content.trim().is_empty() {
            anyhow::bail!("学习证据内容不能为空");
        }
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        if let Some(score) = score
            && !(0.0..=1.0).contains(&score)
        {
            anyhow::bail!("分数必须在 0..=1 之间");
        }
        // A score without an ability is meaningless: scores attach to dimensions.
        if score.is_some() && ability.is_none() {
            anyhow::bail!("给分时必须指定能力维度");
        }
        let evidence = self
            .store
            .add_evidence_full(ueberneon_storage::store::NewEvidence {
                concept_id,
                evidence_type,
                content,
                source_id: None,
                ability,
                score,
                confidence: Some(evidence_type.weight()),
                source_material_id,
                source_block_id: None,
            })?;

        // Recording evidence updates the current estimate, but only for the
        // dimension the evidence actually speaks to.
        if let (Some(ability), Some(score)) = (ability, score) {
            self.store.set_ability(concept_id, ability, Some(score))?;
        }
        self.store.mark_reviewed(concept_id, 7)?;
        Ok(evidence)
    }

    fn clear_ability(&self, concept_id: &str, ability: Ability) -> anyhow::Result<()> {
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        self.store.clear_ability(concept_id, ability)
    }

    fn mark_reviewed(&self, concept_id: &str, next_in_days: i64) -> anyhow::Result<()> {
        if self.store.get_concept(concept_id)?.is_none() {
            anyhow::bail!("概念不存在: {concept_id}");
        }
        self.store.mark_reviewed(concept_id, next_in_days)
    }

    fn overview(&self) -> anyhow::Result<ueberneon_storage::store::LearnerOverview> {
        self.store.learner_overview()
    }

    fn get_evidence(&self, concept_id: &str) -> anyhow::Result<Vec<LearningEvidence>> {
        self.store.list_evidence(concept_id)
    }
}
