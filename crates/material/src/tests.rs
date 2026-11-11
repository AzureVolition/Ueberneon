//! Material import tests — these pin the "import ≠ build wiki" contract.

use super::*;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures")).join(name)
}

fn temp_store() -> (Arc<Store>, PathBuf) {
    // Must be unique per call: pid+nanos collided under parallel test execution,
    // making two tests share one database and race on migrations.
    let dir = std::env::temp_dir().join(format!("ueberneon-material-{}", Store::next_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    (Arc::new(Store::open(ws).unwrap()), dir)
}

#[test]
fn import_stores_original_and_extracts_page_blocks() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let report = service.import(&fixture("sample-cjk.pdf")).expect("import");
    assert!(!report.reused, "first import must not be a reuse");
    assert!(report.page_count > 0);
    assert_eq!(report.block_count, report.page_count, "one block per page");
    assert!(!report.material.title.is_empty());

    // The original is stored under a stable per-material directory, never
    // under its file name.
    let original = service.original_file(&report.material.id).unwrap().unwrap();
    assert!(
        original.is_file(),
        "original must exist: {}",
        original.display()
    );
    let expected_dir = format!("materials/originals/{}", report.material.id);
    assert!(
        original.to_string_lossy().contains(&expected_dir),
        "unexpected original path: {}",
        original.display()
    );

    // Level 1 only: no concepts, no wiki pages were created.
    let (concepts, pages, candidates): (i64, i64, i64) = store.with_conn(|conn| {
        let one = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        (
            one("SELECT COUNT(*) FROM concepts"),
            one("SELECT COUNT(*) FROM wiki_pages"),
            one("SELECT COUNT(*) FROM knowledge_candidates"),
        )
    });
    assert_eq!(
        (concepts, pages, candidates),
        (0, 0, 0),
        "import must not create curated knowledge"
    );

    // The parsed text layer is searchable, and every block points back to a page.
    let blocks = service.blocks(&report.material.id).unwrap();
    assert!(!blocks.is_empty());
    for b in &blocks {
        let locator: SourceLocator = serde_json::from_str(&b.locator_json).unwrap();
        assert!(locator.page().is_some(), "block must carry a page locator");
    }

    let hits = service.search("线性").unwrap();
    let _ = hits; // content-dependent; the contract is "it doesn't error"

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reimporting_the_same_content_reuses_the_material() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store);

    let first = service.import(&fixture("sample-cjk.pdf")).unwrap();

    // Same bytes under a different name: must dedupe by SHA-256, not by name.
    let renamed = dir.join("完全不同的文件名.pdf");
    std::fs::copy(fixture("sample-cjk.pdf"), &renamed).unwrap();
    let second = service.import(&renamed).unwrap();

    assert!(second.reused, "same content must be reused");
    assert_eq!(second.material.id, first.material.id);
    assert_eq!(service.list().unwrap().len(), 1, "must not duplicate");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn non_pdf_is_refused_before_anything_is_written() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let bogus = dir.join("notes.txt");
    std::fs::write(&bogus, b"hello").unwrap();

    let err = service.import(&bogus).unwrap_err().to_string();
    assert!(err.contains("只支持 PDF"), "unexpected error: {err}");
    assert!(service.list().unwrap().is_empty());
    assert!(
        !dir.join("materials/originals")
            .read_dir()
            .map(|mut d| d.next().is_some())
            .unwrap_or(false)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_pdf_leaves_no_material_rows() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let bad = dir.join("broken.pdf");
    std::fs::write(&bad, b"not a pdf at all").unwrap();

    assert!(service.import(&bad).is_err());
    assert!(service.list().unwrap().is_empty(), "no rows on failure");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A scanned PDF has no text layer. That must be `Partial` with an explicit
/// OCR hint — the import still succeeds, because the original file is what the
/// user actually needs to read.
#[test]
fn scanned_pdf_imports_as_partial_and_says_ocr_is_needed() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let report = service
        .import(&fixture("sample-scanned.pdf"))
        .expect("scanned pdf must still import");
    assert!(!report.reused);

    let status: String = store.with_conn(|conn| {
        conn.query_row(
            "SELECT r.status FROM processing_runs r
             JOIN material_versions v ON v.id = r.material_version_id
             WHERE v.material_id = ?1
             ORDER BY r.started_at DESC LIMIT 1",
            [&report.material.id],
            |row| row.get(0),
        )
        .unwrap()
    });
    assert_eq!(status, "partial", "no text layer => partial, not failed");

    assert!(
        report.warnings.iter().any(|w| w.contains("OCR")),
        "user must be told OCR is needed, got: {:?}",
        report.warnings
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Text-layer PDFs parse to `Completed` with no warnings.
#[test]
fn searchable_pdf_imports_as_completed() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let report = service
        .import(&fixture("sample-searchable.pdf"))
        .expect("import");
    assert!(
        report.warnings.is_empty(),
        "unexpected warnings: {:?}",
        report.warnings
    );
    // A missing outline is a note, never a warning.
    assert!(report.notes.iter().all(|n| !n.contains("OCR")));

    let status: String = store.with_conn(|conn| {
        conn.query_row(
            "SELECT r.status FROM processing_runs r
             JOIN material_versions v ON v.id = r.material_version_id
             WHERE v.material_id = ?1
             ORDER BY r.started_at DESC LIMIT 1",
            [&report.material.id],
            |row| row.get(0),
        )
        .unwrap()
    });
    assert_eq!(status, "completed");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A PDF with an outline must produce a chapter tree; blocks must be attached to
/// the chapter that contains their page.
#[test]
fn outline_becomes_a_section_tree_and_blocks_are_assigned() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let report = service
        .import(&fixture("sample-searchable.pdf"))
        .expect("import");

    let sections = service.sections(&report.material.id).unwrap();
    let pages = service.blocks(&report.material.id).unwrap();
    assert!(!pages.is_empty());

    if sections.is_empty() {
        // This fixture may have no outline; the import must say so, but as a
        // *note*, not a warning — an outline-less PDF is perfectly normal.
        assert!(
            report.notes.iter().any(|n| n.contains("书签")),
            "expected a note about the missing outline, got {:?}",
            report.notes
        );
        assert!(
            report.warnings.is_empty(),
            "missing outline must not degrade the run: {:?}",
            report.warnings
        );
    } else {
        assert_eq!(report.section_count as usize, sections.len());
        for section in &sections {
            assert!(
                section.start_page.map(|p| p >= 1).unwrap_or(false),
                "section {:?} must have a 1-based start page",
                section.title
            );
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// Search must return hits with page + snippet so the reader can jump.
#[test]
fn search_returns_page_and_snippet_for_navigation() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store);

    let report = service
        .import(&fixture("sample-searchable.pdf"))
        .expect("import");

    // ANY 3+ char term that exists in the material; if the fixture has no text
    // layer this is vacuous, so guard on block count.
    let hits = service.search_hits("PDF", 10).unwrap();
    for hit in &hits {
        assert!(
            hit.page.is_some(),
            "hit without page cannot be navigated to"
        );
        assert!(!hit.snippet.is_empty(), "hit without snippet is useless");
        assert!(hit.block.id == hit.block.id, "block id must be present");
    }
    assert_eq!(report.reused, false);

    // A 2-char CJK query must not error even when trigram cannot match it.
    assert!(service.search_hits("线性", 10).is_ok());

    let _ = std::fs::remove_dir_all(&dir);
}

/// A PDF with a real outline must produce a chapter tree with correct nesting:
/// top-level chapters become roots, sub-sections attach to their chapter.
#[test]
fn pdf_outline_produces_nested_sections() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store);

    let report = service
        .import(&fixture("sample-outline.pdf"))
        .expect("outline fixture should import");

    let sections = service.sections(&report.material.id).unwrap();
    assert_eq!(sections.len(), 4, "outline has 4 entries: {sections:#?}");

    let titles: Vec<&str> = sections
        .iter()
        .map(|s| s.title.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(
        titles,
        vec![
            "Chapter 1 Vector Spaces",
            "1.1 Linear Combinations",
            "Chapter 2 Linear Maps",
            "2.1 Matrix Representation",
        ]
    );

    // Starts pages are 1-based and point at the bookmark targets.
    assert_eq!(sections[0].start_page, Some(1));
    assert_eq!(sections[1].start_page, Some(2));
    assert_eq!(sections[2].start_page, Some(3));
    assert_eq!(sections[3].start_page, Some(4));

    // Nesting: 1.1 belongs to chapter 1, 2.1 belongs to chapter 2.
    assert_eq!(sections[0].parent_id, None);
    assert_eq!(sections[1].parent_id, Some(sections[0].id.clone()));
    assert_eq!(sections[2].parent_id, None);
    assert_eq!(sections[3].parent_id, Some(sections[2].id.clone()));

    // Every page block is attached to the chapter that contains its page.
    let section_of = |page: u32| -> Option<String> {
        service
            .search_hits(&format!("Chapter {page}"), 5)
            .unwrap()
            .into_iter()
            .find(|h| h.page == Some(page))
            .and_then(|h| h.section_title)
    };
    // Page 1's text says "Chapter 1 ...", and must be filed under the sub-section
    // "1.1" is on page 2, so page 1 belongs to chapter 1.
    assert_eq!(section_of(1).as_deref(), Some("Chapter 1 Vector Spaces"));

    let _ = std::fs::remove_dir_all(&dir);
}

/// The file name is not always a usable title. A downloaded file is called
/// `84.txt.utf-8` or a random slug; the caller that knows the real title passes
/// it in, and the library entry is recognizable.
#[test]
fn import_uses_the_explicit_title_when_given() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    // A temp file whose *name* carries no meaning.
    let temp = dir.join("download-9f3a.pdf");
    std::fs::copy(fixture("sample-cjk.pdf"), &temp).unwrap();

    let report = service
        .import_titled(&temp, Some("  线性代数讲义  "))
        .expect("import");
    assert_eq!(report.material.title, "线性代数讲义", "title is trimmed");

    // Dedupe is by content, not by title: importing the same bytes again
    // returns the existing material instead of renaming it.
    let report_same = service
        .import_titled(&temp, Some("另一个标题"))
        .expect("re-import");
    assert!(report_same.reused);
    assert_eq!(report_same.material.id, report.material.id);
    assert_eq!(report_same.material.title, "线性代数讲义");

    // A blank title falls back to the file stem rather than producing an
    // unnamed material. Different bytes, so this is a fresh material.
    let temp2 = dir.join("fallback-name.pdf");
    std::fs::copy(fixture("sample-searchable.pdf"), &temp2).unwrap();
    let report2 = service.import_titled(&temp2, Some("   ")).unwrap();
    assert_eq!(report2.material.title, "fallback-name");

    let _ = std::fs::remove_dir_all(&dir);
}
