//! UeberNeon core domain model.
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

/// 概念的生命周期：只有**修改中**与**已保存**两个状态。
///
/// 见 `docs/decisions/0009-knowledge-grows-in-conversation.md`。`Editing` 是人和 Agent
/// 都还能改的；`Saved` 是定稿了、它就是现在的话。没有第三态——不要了的概念直接删
/// （`AGENTS.md` §2.1 规定 Agent 不许把任何概念置成 `Saved`）。
///
/// 依据（evidence）是属性，**不是**定稿的闸门：没有依据的概念照样可以被保存。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConceptStatus {
    Editing,
    Saved,
}

impl ConceptStatus {
    /// 写进数据库的字符串。
    ///
    /// 用 `editing` / `saved`，不沿用旧的 `provisional` / `active`：旧词说的是
    /// "准不准"，新词说的是"定稿没有"。语义换过一次，名字就该跟着换。
    pub fn as_str(self) -> &'static str {
        match self {
            ConceptStatus::Editing => "editing",
            ConceptStatus::Saved => "saved",
        }
    }

    /// 读旧库里写过的值：迁移之前落盘的 `provisional` / `active` / `deprecated`
    /// 都要能读回来（`deprecated` 归 `saved`——它曾经是正式知识）。
    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "editing" | "provisional" => ConceptStatus::Editing,
            _ => ConceptStatus::Saved,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Concept {
    pub id: Id,
    pub title: String,
    pub description: Option<String>,
    pub domain: Option<String>,
    /// Alternative names for the same entity ("线性变换" / "linear
    /// transformation"). Without these the same concept gets re-extracted as
    /// several duplicates the moment a second material names it differently.
    pub aliases: Vec<String>,
    pub status: ConceptStatus,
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
    SupportedBy,
    Contradicts,
    AppliedIn,
    /// "concept X is represented by matrix M" — used when a material introduces
    /// a representation rather than a new concept.
    RepresentedBy,
}

impl KnowledgeRelationType {
    pub fn as_str(self) -> &'static str {
        match self {
            KnowledgeRelationType::PrerequisiteOf => "prerequisite_of",
            KnowledgeRelationType::DerivedFrom => "derived_from",
            KnowledgeRelationType::RelatedTo => "related_to",
            KnowledgeRelationType::PartOf => "part_of",
            KnowledgeRelationType::SupportedBy => "supported_by",
            KnowledgeRelationType::Contradicts => "contradicts",
            KnowledgeRelationType::AppliedIn => "applied_in",
            KnowledgeRelationType::RepresentedBy => "represented_by",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "derived_from" => KnowledgeRelationType::DerivedFrom,
            "related_to" => KnowledgeRelationType::RelatedTo,
            "part_of" => KnowledgeRelationType::PartOf,
            "supported_by" => KnowledgeRelationType::SupportedBy,
            "contradicts" => KnowledgeRelationType::Contradicts,
            "applied_in" => KnowledgeRelationType::AppliedIn,
            "represented_by" => KnowledgeRelationType::RepresentedBy,
            _ => KnowledgeRelationType::PrerequisiteOf,
        }
    }
}

/// Whether a relation is part of the curated graph.
///
/// **Only `Accepted` relations are traversed** by prerequisite queries and the
/// knowledge graph. A `Proposed` relation is Agent output awaiting review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationStatus {
    Proposed,
    Accepted,
    Rejected,
}

impl RelationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RelationStatus::Proposed => "proposed",
            RelationStatus::Accepted => "accepted",
            RelationStatus::Rejected => "rejected",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "proposed" => RelationStatus::Proposed,
            "rejected" => RelationStatus::Rejected,
            _ => RelationStatus::Accepted,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KnowledgeRelation {
    pub id: Id,
    pub source_id: Id,
    pub target_id: Id,
    pub relation_type: KnowledgeRelationType,
    pub confidence: Option<Confidence>,
    /// Documentation blocks that justify this relation. An important relation
    /// must be traceable to text, not just to an Agent's opinion.
    pub evidence_ids: Vec<Id>,
    pub status: RelationStatus,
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

/// What kind of learning event produced this evidence.
///
/// The ordering matters: reading is the weakest evidence, transfer the
/// strongest. The distinction exists so a page view is never mistaken for
/// mastery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceType {
    /// 只是读过。最弱的证据，不能证明理解。
    Reading,
    SelfAssessment,
    Conversation,
    Exercise,
    Explanation,
    Derivation,
    Application,
    /// 在新问题里用上了。最强的证据。
    Transfer,
    UserConfirmation,
}

impl EvidenceType {
    pub const ALL: [EvidenceType; 9] = [
        EvidenceType::Reading,
        EvidenceType::SelfAssessment,
        EvidenceType::Conversation,
        EvidenceType::Exercise,
        EvidenceType::Explanation,
        EvidenceType::Derivation,
        EvidenceType::Application,
        EvidenceType::Transfer,
        EvidenceType::UserConfirmation,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            EvidenceType::Reading => "reading",
            EvidenceType::SelfAssessment => "self_assessment",
            EvidenceType::Conversation => "conversation",
            EvidenceType::Exercise => "exercise",
            EvidenceType::Explanation => "explanation",
            EvidenceType::Derivation => "derivation",
            EvidenceType::Application => "application",
            EvidenceType::Transfer => "transfer",
            EvidenceType::UserConfirmation => "user_confirmation",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "reading" => EvidenceType::Reading,
            "self_assessment" => EvidenceType::SelfAssessment,
            "conversation" => EvidenceType::Conversation,
            "explanation" => EvidenceType::Explanation,
            "derivation" => EvidenceType::Derivation,
            "application" => EvidenceType::Application,
            "transfer" => EvidenceType::Transfer,
            "user_confirmation" => EvidenceType::UserConfirmation,
            _ => EvidenceType::Exercise,
        }
    }

    /// 中文标签，给 UI 用。
    pub fn label(self) -> &'static str {
        match self {
            EvidenceType::Reading => "阅读",
            EvidenceType::SelfAssessment => "自评",
            EvidenceType::Conversation => "对话",
            EvidenceType::Exercise => "练习",
            EvidenceType::Explanation => "讲解",
            EvidenceType::Derivation => "推导",
            EvidenceType::Application => "应用",
            EvidenceType::Transfer => "迁移",
            EvidenceType::UserConfirmation => "确认",
        }
    }

    /// How much this kind of evidence can support a mastery claim, 0..=1.
    /// Used to keep "read it once" from looking like "can derive it".
    pub fn weight(self) -> f64 {
        match self {
            EvidenceType::Reading => 0.15,
            EvidenceType::SelfAssessment => 0.35,
            EvidenceType::Conversation => 0.45,
            EvidenceType::Exercise => 0.7,
            EvidenceType::Explanation => 0.75,
            EvidenceType::Derivation => 0.9,
            EvidenceType::Application => 0.85,
            EvidenceType::Transfer => 1.0,
            EvidenceType::UserConfirmation => 0.6,
        }
    }
}

/// Historical evidence; never overwritten when state changes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearningEvidence {
    pub id: Id,
    pub concept_id: Id,
    pub evidence_type: EvidenceType,
    pub content: String,
    pub source_id: Option<Id>,
    /// Which ability this evidence speaks to, when it is that specific.
    pub ability: Option<Ability>,
    /// Observed score for that ability, if the evidence is quantitative.
    pub score: Option<f64>,
    /// How much to trust this evidence, 0..=1.
    pub confidence: Option<f64>,
    pub source_material_id: Option<Id>,
    pub source_block_id: Option<Id>,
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
    /// The page changed after the proposal was generated.
    Conflict,
    /// Applied and then undone: the page is back to the pre-apply body, as a
    /// *new* version. Reverted is a terminal state — history is not rewritten.
    Reverted,
}

impl ProposalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ProposalStatus::Pending => "pending",
            ProposalStatus::Approved => "approved",
            ProposalStatus::Rejected => "rejected",
            ProposalStatus::Applied => "applied",
            ProposalStatus::Conflict => "conflict",
            ProposalStatus::Reverted => "reverted",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "approved" => ProposalStatus::Approved,
            "rejected" => ProposalStatus::Rejected,
            "applied" => ProposalStatus::Applied,
            "conflict" => ProposalStatus::Conflict,
            "reverted" => ProposalStatus::Reverted,
            _ => ProposalStatus::Pending,
        }
    }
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

// ── Material ───────────────────────────────────────────────────────────────

/// A logical material (a book, a paper, a set of notes). The original file is
/// versioned under `material_versions`; parse output always hangs off a
/// specific version, so re-OCRing a file never rewrites its identity.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Material {
    pub id: Id,
    pub title: String,
    pub material_type: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// 一份材料的阅读进度。
///
/// 没有这个结构就是"从来没读过"；读过第 1 页是 `page_index == 0`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialProgress {
    pub material_id: Id,
    /// 0-based，与阅读器一致。
    pub page_index: u32,
    /// 阅读缩放，回来时不该跳。
    pub scale: f32,
    /// 页内滚动偏移（连续滚动模式下必需）。
    pub scroll_offset: f32,
    pub updated_at: Timestamp,
}

/// 材料库里的一个分组。单父、可嵌套；它只描述「怎么摆」，不改变任何材料。
///
/// 材料与分组的关系不在 `materials` 上，见 `material_folder_items`：一份材料只属于
/// 一个分组（主键在 `material_id` 上），没有关系行就是「未分组」。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MaterialFolder {
    pub id: Id,
    pub parent_id: Option<Id>,
    pub name: String,
    pub sort_order: i64,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaterialVersion {
    pub id: Id,
    pub material_id: Id,
    pub version_number: i64,
    /// Path relative to the workspace root; originals are never modified.
    pub original_path: String,
    pub file_name: String,
    pub mime_type: Option<String>,
    pub file_size: i64,
    pub sha256: String,
    pub created_at: Timestamp,
}

/// One content unit produced by a parse run, stored verbatim with its
/// format-specific locator so a citation can jump back to the exact place.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MaterialBlock {
    pub id: Id,
    pub processing_run_id: Id,
    pub block_type: String,
    pub content: Option<String>,
    pub locator_json: String,
    pub block_order: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessingStatus {
    Pending,
    Running,
    Completed,
    /// Some stages failed but usable output exists (e.g. OCR failed, text ok).
    Partial,
    Failed,
    Cancelled,
}

impl ProcessingStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ProcessingStatus::Pending => "pending",
            ProcessingStatus::Running => "running",
            ProcessingStatus::Completed => "completed",
            ProcessingStatus::Partial => "partial",
            ProcessingStatus::Failed => "failed",
            ProcessingStatus::Cancelled => "cancelled",
        }
    }
}

// ── Candidate evidence ─────────────────────────────────────────────────────

/// Why a candidate was extracted: which text block it came from.
///
/// This is not optional bookkeeping — a candidate without evidence is an
/// unverifiable LLM opinion, and must not be promotable.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CandidateEvidence {
    pub id: Id,
    pub candidate_id: Id,
    pub block_id: Id,
    pub evidence_type: String,
    pub created_at: Timestamp,
}

impl CandidateStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CandidateStatus::Extracted => "extracted",
            CandidateStatus::Matched => "matched",
            CandidateStatus::Proposed => "proposed",
            CandidateStatus::Uncertain => "uncertain",
            CandidateStatus::Accepted => "accepted",
            CandidateStatus::Rejected => "rejected",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "matched" => CandidateStatus::Matched,
            "proposed" => CandidateStatus::Proposed,
            "uncertain" => CandidateStatus::Uncertain,
            "accepted" => CandidateStatus::Accepted,
            "rejected" => CandidateStatus::Rejected,
            _ => CandidateStatus::Extracted,
        }
    }

    /// Candidates the user can still act on.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            CandidateStatus::Extracted
                | CandidateStatus::Matched
                | CandidateStatus::Proposed
                | CandidateStatus::Uncertain
        )
    }
}

impl CandidateType {
    pub fn as_str(self) -> &'static str {
        match self {
            CandidateType::Concept => "concept",
            CandidateType::Proposition => "proposition",
            CandidateType::Relation => "relation",
            CandidateType::Derivation => "derivation",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "proposition" => CandidateType::Proposition,
            "relation" => CandidateType::Relation,
            "derivation" => CandidateType::Derivation,
            _ => CandidateType::Concept,
        }
    }
}

/// Analysis job depth. Matches the three levels of progressive ingestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisDepth {
    /// Whole-book scan: chapters, keywords, first-pass concept candidates.
    Scan = 1,
    /// Chapter analysis, on demand.
    Chapter = 2,
    /// Deep curation of one important concept.
    Deepen = 3,
}

impl AnalysisDepth {
    pub fn as_i64(self) -> i64 {
        self as i64
    }
}

// ── Learning Space ─────────────────────────────────────────────────────────

/// Lifecycle of a learning plan. A plan is a *dynamic* project, not a course
/// table: goals and tasks are expected to change as understanding changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    Draft,
    Planning,
    Ready,
    Active,
    Paused,
    Completed,
    Archived,
}

impl PlanStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanStatus::Draft => "draft",
            PlanStatus::Planning => "planning",
            PlanStatus::Ready => "ready",
            PlanStatus::Active => "active",
            PlanStatus::Paused => "paused",
            PlanStatus::Completed => "completed",
            PlanStatus::Archived => "archived",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "planning" => PlanStatus::Planning,
            "ready" => PlanStatus::Ready,
            "active" => PlanStatus::Active,
            "paused" => PlanStatus::Paused,
            "completed" => PlanStatus::Completed,
            "archived" => PlanStatus::Archived,
            _ => PlanStatus::Draft,
        }
    }

    /// A plan the user can study from.
    pub fn is_studyable(self) -> bool {
        matches!(
            self,
            PlanStatus::Ready | PlanStatus::Active | PlanStatus::Paused
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    Locked,
    Available,
    Active,
    Completed,
}

impl StageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            StageStatus::Locked => "locked",
            StageStatus::Available => "available",
            StageStatus::Active => "active",
            StageStatus::Completed => "completed",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "locked" => StageStatus::Locked,
            "active" => StageStatus::Active,
            "completed" => StageStatus::Completed,
            _ => StageStatus::Available,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Available,
    InProgress,
    Completed,
    Skipped,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Pending => "pending",
            TaskStatus::Available => "available",
            TaskStatus::InProgress => "in_progress",
            TaskStatus::Completed => "completed",
            TaskStatus::Skipped => "skipped",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "available" => TaskStatus::Available,
            "in_progress" => TaskStatus::InProgress,
            "completed" => TaskStatus::Completed,
            "skipped" => TaskStatus::Skipped,
            _ => TaskStatus::Pending,
        }
    }

    /// Done for progress purposes. `Skipped` counts as done: a plan that cannot
    /// finish because a task was deliberately skipped is a broken plan.
    pub fn is_done(self) -> bool {
        matches!(self, TaskStatus::Completed | TaskStatus::Skipped)
    }
}

/// What kind of activity a task is. Mirrors the ability dimensions so a task can
/// later map onto learner evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskType {
    Read,
    Understand,
    Explain,
    Derive,
    Exercise,
    Review,
    WikiCuration,
    Research,
}

impl TaskType {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskType::Read => "read",
            TaskType::Understand => "understand",
            TaskType::Explain => "explain",
            TaskType::Derive => "derive",
            TaskType::Exercise => "exercise",
            TaskType::Review => "review",
            TaskType::WikiCuration => "wiki_curation",
            TaskType::Research => "research",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "understand" => TaskType::Understand,
            "explain" => TaskType::Explain,
            "derive" => TaskType::Derive,
            "exercise" => TaskType::Exercise,
            "review" => TaskType::Review,
            "wiki_curation" => TaskType::WikiCuration,
            "research" => TaskType::Research,
            _ => TaskType::Read,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TaskType::Read => "阅读",
            TaskType::Understand => "理解",
            TaskType::Explain => "讲解",
            TaskType::Derive => "推导",
            TaskType::Exercise => "练习",
            TaskType::Review => "复习",
            TaskType::WikiCuration => "整理 Wiki",
            TaskType::Research => "研究",
        }
    }
}

/// A desired capability, not a topic. "Understand eigenvalues" is a goal;
/// "read chapter 7" is a task.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearningGoal {
    pub topic: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub outcomes: Vec<LearningOutcome>,
    #[serde(default)]
    pub constraints: GoalConstraints,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearningOutcome {
    pub description: String,
    #[serde(default)]
    pub target_ability: Option<Ability>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GoalConstraints {
    #[serde(default)]
    pub current_level: Option<String>,
    #[serde(default)]
    pub available_time_per_week: Option<u32>,
    #[serde(default)]
    pub preferred_depth: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearningPlan {
    pub id: Id,
    pub title: String,
    pub description: Option<String>,
    pub goal: LearningGoal,
    pub status: PlanStatus,
    pub start_date: Option<String>,
    pub target_date: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearningStage {
    pub id: Id,
    pub plan_id: Id,
    pub title: String,
    pub description: Option<String>,
    pub objective: String,
    pub order: i64,
    pub status: StageStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearningTask {
    pub id: Id,
    pub plan_id: Id,
    pub stage_id: Option<Id>,
    pub title: String,
    pub description: Option<String>,
    pub task_type: TaskType,
    pub status: TaskStatus,
    pub estimated_minutes: Option<i64>,
    pub order: i64,
    /// Titles (not ids) as generated; resolved to ids when stored.
    pub depends_on: Vec<Id>,
}

/// How a concept relates to a plan. The plan *references* the global concept;
/// it never owns a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanKnowledgeRole {
    Target,
    Prerequisite,
    Supporting,
    Optional,
}

impl PlanKnowledgeRole {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanKnowledgeRole::Target => "target",
            PlanKnowledgeRole::Prerequisite => "prerequisite",
            PlanKnowledgeRole::Supporting => "supporting",
            PlanKnowledgeRole::Optional => "optional",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "prerequisite" => PlanKnowledgeRole::Prerequisite,
            "supporting" => PlanKnowledgeRole::Supporting,
            "optional" => PlanKnowledgeRole::Optional,
            _ => PlanKnowledgeRole::Target,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PlanKnowledgeRole::Target => "目标",
            PlanKnowledgeRole::Prerequisite => "前置",
            PlanKnowledgeRole::Supporting => "支撑",
            PlanKnowledgeRole::Optional => "可选",
        }
    }
}

/// Where the user is with a piece of plan knowledge. `NotStarted` is the
/// default; `Verified` means the user demonstrated it (exercise, explanation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanKnowledgeStatus {
    NotStarted,
    Learning,
    Understood,
    Verified,
}

impl PlanKnowledgeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanKnowledgeStatus::NotStarted => "not_started",
            PlanKnowledgeStatus::Learning => "learning",
            PlanKnowledgeStatus::Understood => "understood",
            PlanKnowledgeStatus::Verified => "verified",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "learning" => PlanKnowledgeStatus::Learning,
            "understood" => PlanKnowledgeStatus::Understood,
            "verified" => PlanKnowledgeStatus::Verified,
            _ => PlanKnowledgeStatus::NotStarted,
        }
    }

    /// The next status in the natural progression, for a one-click advance.
    pub fn next(self) -> Self {
        match self {
            PlanKnowledgeStatus::NotStarted => PlanKnowledgeStatus::Learning,
            PlanKnowledgeStatus::Learning => PlanKnowledgeStatus::Understood,
            PlanKnowledgeStatus::Understood => PlanKnowledgeStatus::Verified,
            PlanKnowledgeStatus::Verified => PlanKnowledgeStatus::NotStarted,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PlanKnowledgeStatus::NotStarted => "未开始",
            PlanKnowledgeStatus::Learning => "学习中",
            PlanKnowledgeStatus::Understood => "已理解",
            PlanKnowledgeStatus::Verified => "已验证",
        }
    }
}

/// A free-form note captured during study. Not structured knowledge — the
/// Agent can later help turn it into candidates or proposals.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkingNote {
    pub id: Id,
    pub plan_id: Id,
    pub title: Option<String>,
    pub content: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// One actual study session on a plan. A session is the context container for
/// learning events; `ended_at = None` means it is still running.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LearningSession {
    pub id: Id,
    pub plan_id: Id,
    pub task_id: Option<Id>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub summary: Option<String>,
    pub notes: Option<String>,
    pub created_at: Timestamp,
}

/// What happened during a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionEventType {
    Reading,
    Question,
    Explanation,
    Exercise,
    Derivation,
    CandidateCreated,
    ProposalCreated,
    EvidenceRecorded,
}

impl SessionEventType {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionEventType::Reading => "reading",
            SessionEventType::Question => "question",
            SessionEventType::Explanation => "explanation",
            SessionEventType::Exercise => "exercise",
            SessionEventType::Derivation => "derivation",
            SessionEventType::CandidateCreated => "candidate_created",
            SessionEventType::ProposalCreated => "proposal_created",
            SessionEventType::EvidenceRecorded => "evidence_recorded",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "question" => SessionEventType::Question,
            "explanation" => SessionEventType::Explanation,
            "exercise" => SessionEventType::Exercise,
            "derivation" => SessionEventType::Derivation,
            "candidate_created" => SessionEventType::CandidateCreated,
            "proposal_created" => SessionEventType::ProposalCreated,
            "evidence_recorded" => SessionEventType::EvidenceRecorded,
            _ => SessionEventType::Reading,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SessionEventType::Reading => "阅读",
            SessionEventType::Question => "提问",
            SessionEventType::Explanation => "讲解",
            SessionEventType::Exercise => "练习",
            SessionEventType::Derivation => "推导",
            SessionEventType::CandidateCreated => "候选",
            SessionEventType::ProposalCreated => "提案",
            SessionEventType::EvidenceRecorded => "证据",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionEvent {
    pub id: Id,
    pub session_id: Id,
    pub event_type: SessionEventType,
    pub reference_id: Option<Id>,
    pub description: Option<String>,
    pub created_at: Timestamp,
}
