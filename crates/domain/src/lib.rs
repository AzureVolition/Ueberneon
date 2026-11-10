//! Core domain model for Personal Knowledge OS.
//!
//! This crate is UI-agnostic, DB-agnostic and model-agnostic. It expresses
//! business meaning (enums) rather than storage representation (strings), so
//! higher layers never deal with invalid states or misspellings.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub type Id = String;
pub type Timestamp = DateTime<Utc>;
pub type Confidence = f64;

// ── Knowledge Wiki ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Concept {
    pub id: Id,
    pub title: String,
    pub description: Option<String>,
    pub domain: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WikiPage {
    pub id: Id,
    pub title: String,
    pub path: String,
    pub page_type: String,
    pub status: String,
    pub version: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeRelationType {
    PrerequisiteOf,
    DerivedFrom,
    RelatedTo,
    PartOf,
    Contradicts,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KnowledgeRelation {
    pub id: Id,
    pub source_id: Id,
    pub target_id: Id,
    pub relation_type: KnowledgeRelationType,
    pub confidence: Option<Confidence>,
    pub created_at: Timestamp,
}

// ── Learner Wiki ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearnerStatus {
    Unknown,
    Introduced,
    Understanding,
    Proficient,
    Mastered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ability {
    Recognize,
    Explain,
    Derive,
    Apply,
    Transfer,
}

impl Ability {
    pub const ALL: [Ability; 5] = [
        Ability::Recognize,
        Ability::Explain,
        Ability::Derive,
        Ability::Apply,
        Ability::Transfer,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Ability::Recognize => "recognize",
            Ability::Explain => "explain",
            Ability::Derive => "derive",
            Ability::Apply => "apply",
            Ability::Transfer => "transfer",
        }
    }
}

/// A per-ability score. `score == None` means "no evidence" (NOT "weak"):
/// this is critical to avoid the Agent mistaking an unobserved ability for a
/// weak one.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AbilityScore {
    pub ability: Ability,
    pub score: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearnerState {
    pub id: Id,
    pub concept_id: Id,
    pub status: LearnerStatus,
    pub confidence: Option<Confidence>,
    pub abilities: Vec<AbilityScore>,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceType {
    Exercise,
    Explanation,
    Derivation,
    Conversation,
    UserConfirmation,
}

/// Historical evidence; never overwritten when state changes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearningEvidence {
    pub id: Id,
    pub concept_id: Id,
    pub evidence_type: EvidenceType,
    pub content: String,
    pub source_id: Option<Id>,
    pub created_at: Timestamp,
}

// ── Knowledge Candidate (Progressive Ingestion) ────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateStatus {
    Extracted,
    Matched,
    Proposed,
    Uncertain,
    Accepted,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateType {
    Concept,
    Proposition,
    Relation,
    Derivation,
}

/// A piece of provisional knowledge extracted by the Agent. Candidates are
/// queryable and retrievable but NOT part of the curated Wiki until promoted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KnowledgeCandidate {
    pub id: Id,
    pub material_id: Id,
    pub candidate_type: CandidateType,
    pub title: String,
    pub description: Option<String>,
    pub confidence: Option<Confidence>,
    pub status: CandidateStatus,
    pub matched_concept_id: Option<Id>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

// ── Change Proposal (collaboration mode) ───────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Pending,
    Approved,
    Rejected,
    Applied,
    Conflict,
}

/// A proposed change to the curated Wiki. Unlike candidates, proposals require
/// explicit approval before they are applied.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChangeProposal {
    pub id: Id,
    pub proposal_type: String,
    pub status: ProposalStatus,
    pub payload: serde_json::Value,
    pub base_version: Option<i64>,
    pub created_at: Timestamp,
    pub reviewed_at: Option<Timestamp>,
}

// ── Gap analysis ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapClassification {
    Known,
    Derivable,
    Missing,
    Uncertain,
}

// ── Derivation ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    Unverified,
    Verified,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DerivationStep {
    pub index: usize,
    pub statement: String,
    pub rule: String,
    pub source_concept_ids: Vec<Id>,
}

/// A first-class derivation entity (not buried in chat history), so the system
/// can track which steps the user completed and whether it was verified.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Derivation {
    pub id: Id,
    pub target_concept_id: Id,
    pub premises: Vec<String>,
    pub steps: Vec<DerivationStep>,
    pub conclusion: String,
    pub verification_status: VerificationStatus,
}
