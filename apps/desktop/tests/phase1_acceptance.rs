//! Phase 1 acceptance: the exact call sequence the workbench UI performs.
//!
//! Acceptance criteria (from docs/refactor-plan.md):
//!   "手动建立一套线性代数知识库，能建前置关系，并能从某个概念反向查询前置知识，
//!    重启后数据仍在。"

use std::sync::Arc;

use ueberneon_domain::LearnerStatus;
use ueberneon_knowledge::{KnowledgeService, SqliteKnowledgeService};
use ueberneon_learner::{LearnerService, SqliteLearnerService};
use ueberneon_storage::Store;

fn temp_ws() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "pkos-phase1-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn open(path: &std::path::Path) -> (Arc<dyn KnowledgeService>, Arc<dyn LearnerService>) {
    let ws = ueberneon_storage::filesystem::Workspace::open(path).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    (
        Arc::new(SqliteKnowledgeService::new(store.clone())),
        Arc::new(SqliteLearnerService::new(store)),
    )
}

#[test]
fn builds_a_linear_algebra_wiki_and_survives_restart() {
    let dir = temp_ws();

    {
        let (knowledge, learner) = open(&dir);

        // 1. Create the concepts the plan lists as the Phase 1 target set.
        let names = ["向量空间", "线性相关", "线性无关", "基", "维数", "线性映射"];
        let mut ids = std::collections::HashMap::new();
        for name in names {
            let c = knowledge
                .create_concept(name, None, Some("math/linalg"))
                .unwrap();
            ids.insert(name, c.id.clone());
            // Every concept gets its own page from the standard template.
            let page = knowledge.create_page_for_concept(&c.id, name).unwrap();
            assert!(knowledge.get_page_content(&page.id).unwrap().contains("# "));
        }

        // 2. Duplicate titles must be refused (Concept = stable identity).
        assert!(knowledge.create_concept("线性映射", None, None).is_err());

        // 3. Build the prerequisite chain:
        //    向量空间 -> 基 -> 维数
        //    向量空间 -> 线性相关 -> 线性无关
        //    线性映射 requires 向量空间
        knowledge
            .add_prerequisite(&ids["向量空间"], &ids["基"])
            .unwrap();
        knowledge
            .add_prerequisite(&ids["基"], &ids["维数"])
            .unwrap();
        knowledge
            .add_prerequisite(&ids["向量空间"], &ids["线性相关"])
            .unwrap();
        knowledge
            .add_prerequisite(&ids["线性相关"], &ids["线性无关"])
            .unwrap();
        knowledge
            .add_prerequisite(&ids["向量空间"], &ids["线性映射"])
            .unwrap();

        // 4. Reverse query from a concept back to its prerequisites.
        let direct = knowledge.get_prerequisites(&ids["线性无关"]).unwrap();
        assert_eq!(direct.len(), 1);
        assert_eq!(direct[0].title, "线性相关");

        let chain = knowledge
            .get_prerequisite_chain(&ids["线性无关"], 8)
            .unwrap();
        let titles: Vec<&str> = chain.iter().map(|(c, _)| c.title.as_str()).collect();
        assert_eq!(titles, vec!["线性相关", "向量空间"]);

        // 5. Editing a page persists to Markdown and bumps the version.
        let pages = knowledge.pages_for_concept(&ids["线性映射"]).unwrap();
        assert_eq!(pages.len(), 1);
        let page_id = pages[0].id.clone();
        assert_eq!(pages[0].version, 1);

        let edited = "# 线性映射\n\n## Definition\n\n保持线性结构的映射。\n";
        assert_eq!(knowledge.save_page_content(&page_id, edited).unwrap(), 2);
        assert_eq!(knowledge.get_page_content(&page_id).unwrap(), edited);

        // 6. Learner state starts unknown; no badge until evidence exists.
        assert!(knowledge.learner_state(&ids["线性映射"]).unwrap().is_none());
        learner
            .set_status(&ids["线性映射"], LearnerStatus::Understanding, Some(0.5))
            .unwrap();
    }

    // ── Restart: a fresh Store over the same workspace directory ──
    {
        let (knowledge, learner) = open(&dir);

        let concepts = knowledge.list_concepts().unwrap();
        assert_eq!(concepts.len(), 6, "concepts should survive restart");

        let lm = concepts.iter().find(|c| c.title == "线性映射").unwrap();

        let chain = knowledge.get_prerequisite_chain(&lm.id, 8).unwrap();
        assert!(
            chain.iter().any(|(c, _)| c.title == "向量空间"),
            "relations should survive restart"
        );

        let pages = knowledge.pages_for_concept(&lm.id).unwrap();
        assert_eq!(pages[0].version, 2, "page version should survive restart");
        assert!(
            knowledge
                .get_page_content(&pages[0].id)
                .unwrap()
                .contains("保持线性结构的映射"),
            "markdown body should survive restart"
        );

        let state = learner.get_state(&lm.id).unwrap().expect("state survives");
        assert_eq!(state.status, LearnerStatus::Understanding);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn search_and_ensure_concept_behave_for_cjk() {
    let dir = temp_ws();
    let (knowledge, _) = open(&dir);

    knowledge.create_concept("特征值", None, None).unwrap();
    knowledge.create_concept("特征向量", None, None).unwrap();
    knowledge.create_concept("矩阵", None, None).unwrap();

    let hits = knowledge.search_concepts("特征").unwrap();
    assert_eq!(hits.len(), 2);

    // ensure_concept is idempotent — used by "add prerequisite by name".
    let a = knowledge.ensure_concept("行列式").unwrap();
    let b = knowledge.ensure_concept("行列式").unwrap();
    assert_eq!(a.id, b.id);
    assert_eq!(knowledge.list_concepts().unwrap().len(), 4);

    let _ = std::fs::remove_dir_all(&dir);
}
