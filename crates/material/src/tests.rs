//! Material import tests — these pin the "import ≠ build wiki" contract.

use super::*;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures")).join(name)
}

fn temp_store() -> (Arc<Store>, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "ueberneon-material-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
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
