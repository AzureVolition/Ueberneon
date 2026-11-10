//! Phase 3 slice acceptance: PDF import produces **Level 1 only**.
//!
//! Contract from docs/refactor-plan.md:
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
    let p = std::env::temp_dir().join(format!(
        "pkos-phase3-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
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
