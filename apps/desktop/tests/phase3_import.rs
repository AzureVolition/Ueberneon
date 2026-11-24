//! Phase 3 slice acceptance: PDF import produces **Level 1 only**.
//!
//! Contract from docs/archive/refactor-plan.md:
//!   "导入是渐进式吸收的第一步。导入阶段只做自动抽取（原文、章节、全文索引、
//!    候选知识），不得自动生成正式 Wiki 页面。"

use std::sync::Arc;

use ueberneon_material::{MaterialService, SourceLocator};
use ueberneon_storage::Store;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/sample-cjk.pdf"
);

fn temp_ws() -> std::path::PathBuf {
    // Unique per call: pid+nanos collided under parallel test execution.
    let p = std::env::temp_dir().join(format!("pkos-phase3-{}", Store::next_id("t")));
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn import_is_a_level_one_operation() {
    let dir = temp_ws();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let service = MaterialService::new(store.clone());

    let report = service
        .import(std::path::Path::new(FIXTURE))
        .expect("fixture should import");

    // Level 1 output: original + page blocks.
    assert!(report.page_count > 0);
    assert_eq!(report.block_count, report.page_count);
    assert!(
        service
            .original_file(&report.material.id)
            .unwrap()
            .is_some(),
        "original must be stored"
    );

    // No curated knowledge was created — this is the core contract.
    let (concepts, pages, candidates, relations) = store.with_conn(|conn| {
        let one = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        (
            one("SELECT COUNT(*) FROM concepts"),
            one("SELECT COUNT(*) FROM wiki_pages"),
            one("SELECT COUNT(*) FROM knowledge_candidates"),
            one("SELECT COUNT(*) FROM knowledge_relations"),
        )
    });
    assert_eq!(
        (concepts, pages, candidates, relations),
        (0, 0, 0, 0),
        "import must not build the wiki"
    );

    // Every block carries a 1-based page locator so a citation can jump back.
    let blocks = service.blocks(&report.material.id).unwrap();
    let mut pages_seen: Vec<u32> = Vec::new();
    for block in &blocks {
        let locator: SourceLocator =
            serde_json::from_str(&block.locator_json).expect("locator must parse");
        let page = locator.page().expect("pdf locator must carry a page");
        assert!(page >= 1, "page numbers are 1-based");
        pages_seen.push(page);
    }
    pages_seen.sort_unstable();
    assert_eq!(pages_seen.first(), Some(&1));
    assert_eq!(pages_seen.last(), Some(&report.page_count));

    // The material survives a reopen of the same workspace.
    drop(service);
    drop(store);
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let service = MaterialService::new(store);
    let listed = service.list().unwrap();
    assert_eq!(listed.len(), 1, "material should survive restart");
    assert_eq!(listed[0].0.id, report.material.id);
    assert_eq!(listed[0].1, report.page_count);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Search + jump must work end to end: a hit carries the page number the reader
/// needs, and the chapter it belongs to.
#[test]
fn search_hits_are_navigable() {
    let dir = temp_ws();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let service = MaterialService::new(store);

    let report = service
        .import(std::path::Path::new(FIXTURE))
        .expect("import");

    // Anything present in the text layer must be findable and navigable.
    let hits = service.search_hits("PDF", 20).unwrap();
    for hit in &hits {
        assert!(
            hit.page.is_some(),
            "a hit without a page cannot be jumped to"
        );
        assert!(!hit.snippet.is_empty());
    }

    // Short CJK queries must not error (trigram excludes them; LIKE covers them).
    assert!(service.search_hits("线性", 20).is_ok());
    assert!(service.search_hits("向量", 20).is_ok());

    // The chapter tree is exposed even when the PDF has no outline.
    let sections = service.sections(&report.material.id).unwrap();
    assert!(sections.len() <= report.section_count as usize);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Phase 4 contract: the scan machinery never touches curated knowledge on its
/// own. Without an LLM we can still verify the pieces that do not need network:
/// planning units and applying results produce candidates + evidence only.
#[test]
fn scan_applies_candidates_without_curating_knowledge() {
    use ueberneon_agent::scan::{ExtractedConcept, apply_extracted, plan_scan_units};

    let dir = temp_ws();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let service = MaterialService::new(store.clone());

    let report = service
        .import(std::path::Path::new(FIXTURE))
        .expect("import");
    let run_id = store
        .latest_processing_run(&report.material.id)
        .unwrap()
        .unwrap();

    // Units come from the parsed pages.
    let units = plan_scan_units(&store, &report.material.id, 6000).unwrap();
    assert!(!units.is_empty(), "there must be text to scan");

    // Simulate an extraction result, exactly as the LLM step would produce it.
    let blocks = store.block_ids_by_page(&report.material.id).unwrap();
    let page = *blocks.keys().min().unwrap();
    let concepts = vec![ExtractedConcept {
        title: "PDF 测试概念".into(),
        description: Some("来自材料".into()),
        candidate_type: None,
        confidence: Some(0.9),
        page: Some(page),
    }];
    let outcome = apply_extracted(
        &store,
        &report.material.id,
        &run_id,
        &blocks,
        &concepts,
        0.5,
    )
    .unwrap();
    assert_eq!(outcome.created, 1);

    // Candidates exist and carry evidence...
    let candidates = store.list_candidates(&report.material.id).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].evidence_count, 1);
    // ...but no curated knowledge was created by the scan.
    let (concepts_n, pages_n) = store.with_conn(|conn| {
        let one = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        (
            one("SELECT COUNT(*) FROM concepts"),
            one("SELECT COUNT(*) FROM wiki_pages"),
        )
    });
    assert_eq!((concepts_n, pages_n), (0, 0), "scan must not curate");

    let _ = std::fs::remove_dir_all(&dir);
}

/// End-to-end review of an Agent-proposed relation: a proposed prerequisite is
/// invisible to the learning path until the user accepts it.
#[test]
fn proposed_relations_are_reviewable_end_to_end() {
    use ueberneon_domain::KnowledgeRelationType;
    use ueberneon_knowledge::{KnowledgeService, SqliteKnowledgeService};

    let dir = temp_ws();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let material = MaterialService::new(store.clone());
    let knowledge = SqliteKnowledgeService::new(store.clone());

    // Import so we have a real block to attach as evidence.
    let report = material
        .import(std::path::Path::new(FIXTURE))
        .expect("import");
    let block = material.blocks(&report.material.id).unwrap()[0].clone();

    let determinant = knowledge.create_concept("行列式", None, None).unwrap();
    let eigenvalue = knowledge.create_concept("特征值", None, None).unwrap();

    // The Agent proposes; nothing is accepted.
    store
        .add_relation_full(
            &determinant.id,
            &eigenvalue.id,
            KnowledgeRelationType::PrerequisiteOf,
            Some(0.9),
            ueberneon_domain::RelationStatus::Proposed,
            std::slice::from_ref(&block.id),
        )
        .unwrap();

    // Pending list shows titles and a jumpable page.
    let pending = knowledge.proposed_relations().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].source_title, "行列式");
    assert_eq!(pending[0].target_title, "特征值");
    assert_eq!(pending[0].evidence.len(), 1);
    assert_eq!(pending[0].evidence[0].0, report.material.id);
    assert!(pending[0].evidence[0].1 >= 1, "1-based page");

    // Not in the learning path yet.
    assert_eq!(
        knowledge.get_prerequisites(&eigenvalue.id).unwrap().len(),
        0
    );

    // Accept → appears; pending list empties.
    knowledge.accept_relation(&pending[0].id).unwrap();
    assert_eq!(
        knowledge.get_prerequisites(&eigenvalue.id).unwrap().len(),
        1
    );
    assert!(knowledge.proposed_relations().unwrap().is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

/// Phase 5 contract: a conversation turn persists with clickable citations, and
/// the answer's citation indices match the chips the UI renders.
#[test]
fn chat_turns_persist_with_clickable_citations() {
    use ueberneon_agent::chat::{
        ChatReply, ContextOptions, Focus, SourceKind, build_context, cited_sources,
        parse_citations, save_turn,
    };
    use ueberneon_knowledge::SqliteKnowledgeService;

    let dir = temp_ws();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let material = MaterialService::new(store.clone());
    let knowledge = SqliteKnowledgeService::new(store.clone());

    let report = material
        .import(std::path::Path::new(FIXTURE))
        .expect("import");

    // Context: the page the user is looking at must be source #1.
    let focus = Focus {
        material_id: Some(report.material.id.clone()),
        material_title: Some(report.material.title.clone()),
        page: Some(1),
        selection: None,
        learning_context: None,
    };
    let sources = build_context(
        &store,
        &knowledge,
        "这页讲了什么",
        &focus,
        &ContextOptions::default(),
    )
    .unwrap();
    assert!(!sources.is_empty(), "imported material must yield context");
    assert_eq!(sources[0].page, Some(1));
    assert_eq!(sources[0].kind, SourceKind::MaterialPage);

    // A model answer citing only source #2 is renumbered to chip 1.
    let answer = if sources.len() > 1 {
        "结论…[2]"
    } else {
        "结论…[1]"
    };
    let cited = cited_sources(answer, &sources);
    assert_eq!(cited.len(), 1);
    assert_eq!(cited[0].index, 1, "chips are renumbered for the UI");
    assert!(cited[0].page.is_some(), "chip must be able to jump");
    assert_eq!(parse_citations(answer).len(), 1);

    // Persist the turn; citations survive as JSON.
    let session = store
        .get_or_create_session(Some(&report.material.id), &report.material.title)
        .unwrap();
    let reply = ChatReply {
        answer: answer.into(),
        sources: sources.clone(),
        cited: cited.clone(),
        used_all_sources: sources.len(),
        fetched: Vec::new(),
    };
    save_turn(&store, &session, "这页讲了什么", &reply).unwrap();

    let messages = store.messages(&session).unwrap();
    assert_eq!(messages.len(), 2);
    let stored: Vec<ueberneon_agent::chat::ContextSource> =
        serde_json::from_str(&messages[1].citations_json).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].material_id.as_deref(),
        Some(report.material.id.as_str())
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Phase 7 acceptance (PRD §14): the system must be able to answer
/// 「哪些有证据 / 哪些未评估 / 哪些有薄弱环节 / 上次评估什么时候」.
#[test]
fn learner_dashboard_answers_the_four_questions() {
    use ueberneon_domain::{Ability, EvidenceType, LearnerStatus};
    use ueberneon_knowledge::KnowledgeService;
    use ueberneon_learner::{LearnerService, SqliteLearnerService};

    let dir = temp_ws();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let knowledge = ueberneon_knowledge::SqliteKnowledgeService::new(store.clone());
    let learner = SqliteLearnerService::new(store.clone());

    // 1. 哪些有证据  → assessed
    let with_evidence = knowledge.create_concept("线性映射", None, None).unwrap();
    learner
        .set_status(&with_evidence.id, LearnerStatus::Understanding, Some(0.6))
        .unwrap();
    learner
        .record_evidence(
            &with_evidence.id,
            EvidenceType::Derivation,
            "独立推出线性映射的核是子空间",
            Some(Ability::Derive),
            Some(0.8),
            None,
        )
        .unwrap();

    // 2. 哪些未评估  → unassessed (a bare concept, no state at all)
    knowledge.create_concept("尚未接触", None, None).unwrap();

    // 3. 哪些有薄弱环节 → weak (recorded low score, not NULL)
    let weak = knowledge.create_concept("特征值", None, None).unwrap();
    learner
        .set_ability(&weak.id, Ability::Apply, Some(0.2))
        .unwrap();
    learner
        .set_ability(&weak.id, Ability::Recognize, None)
        .unwrap();

    let overview = learner.overview().unwrap();
    assert_eq!(overview.rows.len(), 3);
    assert_eq!(overview.assessed, 2);
    assert_eq!(overview.unassessed, 1);
    assert_eq!(overview.weak, 1, "only the recorded-low ability counts");

    // 4. 上次评估什么时候 → last_reviewed_at
    let row = overview
        .rows
        .iter()
        .find(|r| r.concept_id == with_evidence.id)
        .unwrap();
    assert!(
        row.last_reviewed_at.is_some(),
        "recording evidence must stamp a review time"
    );
    assert!(row.next_review_at.is_some());

    // The weak concept's NULL ability must not be mistaken for weakness.
    let weak_row = overview
        .rows
        .iter()
        .find(|r| r.concept_id == weak.id)
        .unwrap();
    let recognize = weak_row
        .abilities
        .iter()
        .find(|a| a.ability == Ability::Recognize)
        .unwrap();
    assert_eq!(recognize.score, None);
    assert_eq!(
        weak_row.weakest_ability().map(|a| a.ability),
        Some(Ability::Apply)
    );

    // Evidence history is intact and carries its dimension + confidence.
    let history = learner.get_evidence(&with_evidence.id).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].ability, Some(Ability::Derive));
    assert_eq!(history[0].score, Some(0.8));
    assert!(history[0].confidence.is_some(), "evidence has a weight");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Level 3 acceptance: deep curation files a proposal, never writes the Wiki,
/// and the derivations it saves are `unverified`.
#[test]
fn level3_curation_produces_a_reviewable_proposal() {
    use ueberneon_agent::deep::{
        ConceptDeepening, DerivationDraft, DerivationStep, Evidence, parse_deepening,
    };
    use ueberneon_domain::ConceptStatus;
    use ueberneon_knowledge::{KnowledgeService, SqliteKnowledgeService};

    let dir = temp_ws();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let knowledge = SqliteKnowledgeService::new(store.clone());

    // A curated concept with a page, at version 1.
    let concept = knowledge
        .create_concept("特征值", None, Some("math/linalg"))
        .unwrap();
    let page = knowledge
        .create_page_for_concept(&concept.id, "特征值")
        .unwrap();
    knowledge
        .save_page_content(&page.id, "# 特征值\n\n（待整理）\n")
        .unwrap();
    let page = knowledge.pages_for_concept(&concept.id).unwrap()[0].clone();
    assert_eq!(page.version, 2);

    // Simulate the Agent's parsed output (network is not part of this contract).
    let raw = r#"{
      "definition": "若 Av = λv（v≠0），则 λ 是特征值",
      "intuition": "某个方向上的伸缩倍数",
      "properties": ["特征值与基的选择无关"],
      "derivations": [{
        "premises": ["Av = λv"],
        "steps": [
          {"statement": "Av - λv = 0", "rule": "移项"},
          {"statement": "det(A-λI)=0", "rule": "存在非零解"}
        ],
        "conclusion": "λ 满足特征方程"
      }],
      "misconceptions": ["特征值一定是实数"],
      "open_questions": ["复特征值的几何解释"],
      "conflicts": ["教材甲与教材乙定义不同"]
    }"#;
    let deepening: ConceptDeepening = parse_deepening(raw).unwrap();
    let evidence = vec![Evidence {
        material_id: "m1".into(),
        material_title: "线性代数".into(),
        page: 125,
        section: "第 7 章".into(),
        text: "…".into(),
    }];
    let body = deepening.to_markdown("特征值", &evidence);

    // The proposal carries the body, the derivations, and the base version.
    let payload = serde_json::json!({
        "body": body,
        "derivations": deepening.derivations.iter().map(|d: &DerivationDraft| {
            serde_json::json!({
                "premises": d.premises,
                "steps": d.steps.iter().map(|s: &DerivationStep| serde_json::json!({
                    "statement": s.statement, "rule": s.rule
                })).collect::<Vec<_>>(),
                "conclusion": d.conclusion,
            })
        }).collect::<Vec<_>>(),
        "open_questions": deepening.open_questions,
    });
    let proposal_id = store
        .create_proposal(
            "deepen_concept",
            Some(&page.id),
            &payload,
            Some(page.version),
            "Level 3",
        )
        .unwrap();

    // Nothing is written yet.
    assert!(
        knowledge
            .get_page_content(&page.id)
            .unwrap()
            .contains("待整理"),
        "proposal must not touch the page before approval"
    );
    assert_eq!(
        knowledge.pages_for_concept(&concept.id).unwrap()[0].version,
        2
    );

    // Approve.
    let report = store.apply_proposal(&proposal_id).unwrap();
    assert_eq!(report.new_version, 3);
    assert_eq!(report.derivations_saved, 1);

    let body_now = knowledge.get_page_content(&page.id).unwrap();
    assert!(body_now.contains("## Definition"));
    assert!(
        body_now.contains("特征方程"),
        "derivation must be in the page"
    );
    assert!(
        body_now.contains("尚未验证"),
        "page must mark it unverified"
    );
    assert!(
        body_now.contains("《线性代数》第 125 页"),
        "sources recorded"
    );
    assert!(body_now.contains("## 待确认"), "open questions preserved");

    // Derivation rows start unverified — a draft is not a proof.
    let derivations = store.derivations(&concept.id).unwrap();
    assert_eq!(derivations.len(), 1);
    assert_eq!(
        derivations[0]
            .get("verification_status")
            .and_then(|v| v.as_str()),
        Some("unverified")
    );

    // Re-applying is refused; the page is not silently rewritten twice.
    assert!(store.apply_proposal(&proposal_id).is_err());
    let _ = ConceptStatus::Active;

    let _ = std::fs::remove_dir_all(&dir);
}
