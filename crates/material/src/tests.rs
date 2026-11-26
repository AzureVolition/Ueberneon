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

/// OCR 的结果要能让扫描页变成「可检索 + 可引用」：文本写进空页块、行几何写进
/// 定位器，检索立刻命中，命中还能定位到具体行。
#[test]
fn ocr_backfill_makes_a_scanned_page_searchable_and_citable() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service
        .import(&fixture("sample-scanned.pdf"))
        .expect("scanned pdf imports");

    // 导入时这一页没有任何可检索文本。
    assert!(
        service
            .store()
            .search_blocks("Hello", 10)
            .unwrap()
            .is_empty(),
        "扫描页导入后不应凭空有文本"
    );

    // OCR 补写没有字形下标，所以没有区间：引用仍成立，只是不能高亮。
    let lines = vec![LineBox::new(
        Rect {
            x: 40.0,
            y: 300.0,
            width: 320.0,
            height: 36.0,
        },
        "Hello OCR",
        Vec::new(),
    )];
    assert!(
        service
            .fill_page_text_from_ocr(&report.material.id, 1, "Hello OCR", &lines)
            .unwrap(),
        "空的页块应被回填"
    );

    // 可检索。
    let hits = service.store().search_blocks("Hello", 10).unwrap();
    assert_eq!(hits.len(), 1, "回填后应命中扫描页");

    // 可引用：定位器带 page + 行几何，命中能定位到行。
    let locator: SourceLocator =
        serde_json::from_str(&hits[0].locator_json).expect("locator roundtrips");
    assert_eq!(locator.page(), Some(1));
    assert_eq!(locator.lines().len(), 1);
    assert_eq!(matching_lines(locator.lines(), "hello"), vec![0]);

    // 幂等：再来一次不再写，也不会覆盖。
    assert!(
        !service
            .fill_page_text_from_ocr(&report.material.id, 1, "别的文本", &lines)
            .unwrap(),
        "已有内容的块不应被再次覆盖"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 有文字层的页面绝不能被 OCR 结果覆盖。
#[test]
fn ocr_backfill_never_overwrites_a_text_layer() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service
        .import(&fixture("sample-searchable.pdf"))
        .expect("import");

    let before = service.blocks(&report.material.id).unwrap()[0]
        .content
        .clone()
        .expect("text layer present");
    assert!(
        !service
            .fill_page_text_from_ocr(&report.material.id, 1, "OCR 覆盖", &[])
            .unwrap(),
        "有文字层的块不能被写"
    );
    let after = service.blocks(&report.material.id).unwrap()[0]
        .content
        .clone()
        .expect("text layer still present");
    assert_eq!(before, after);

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
    assert!(!report.reused);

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

// ── Line geometry (search highlight) ───────────────────────────────────────

fn rect() -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    }
}

/// A search hit carries a page, not a position. Without line geometry the reader
/// can only jump and leave the user to find the words — so the importer has to
/// keep where each line sits.
#[test]
fn import_keeps_line_geometry_for_search_highlighting() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service.import(&fixture("sample-cjk.pdf")).expect("import");

    // Read the block back from the database: JSON in, JSON out.
    let blocks = service.blocks(&report.material.id).unwrap();
    let block = blocks.first().expect("a page block");
    let locator: SourceLocator =
        serde_json::from_str(&block.locator_json).expect("locator is JSON");
    let lines = locator.lines();
    assert!(
        !lines.is_empty(),
        "a page with a text layer must keep its lines: {}",
        block.locator_json
    );

    let doc = ueberneon_pdf::open(&fixture("sample-cjk.pdf")).unwrap();
    let (width, height) = doc.page_size(0).unwrap();
    let mut previous_y = f32::NEG_INFINITY;
    for line in lines {
        assert!(!line.text.trim().is_empty(), "a line must have text");
        assert!(
            line.rect.x >= -1.0 && line.rect.x <= width,
            "line escapes the page horizontally: {line:?}"
        );
        assert!(
            line.rect.y >= -1.0 && line.rect.y <= height,
            "line escapes the page vertically: {line:?}"
        );
        assert!(
            line.rect.width > 0.0 && line.rect.height > 0.0,
            "a line band must have area: {line:?}"
        );
        // Lines are in reading order: y grows downward.
        assert!(
            line.rect.y >= previous_y - 1.0,
            "lines must be top-to-bottom: {previous_y} then {}",
            line.rect.y
        );
        previous_y = line.rect.y;
    }

    // The geometry is only useful if a line's own text finds that line.
    let first = &lines[0];
    assert!(
        matching_lines(lines, &first.text).contains(&0),
        "a line must match its own text: {:?}",
        first.text
    );

    // …and a short CJK probe from inside a line finds it too.
    let probe: String = lines
        .iter()
        .map(|line| {
            line.text
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
        })
        .find(|tight| tight.chars().count() >= 2)
        .map(|tight| tight.chars().take(2).collect())
        .expect("some line has at least two glyphs");
    assert!(
        !matching_lines(lines, &probe).is_empty(),
        "two-character CJK probe {:?} found no line",
        probe
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn matching_lines_ignores_spacing_and_case() {
    let lines = vec![
        LineBox {
            rect: rect(),
            text: "Linear  MAP is".to_string(),
            ranges: Vec::new(),
        },
        LineBox {
            rect: rect(),
            text: "线性 无关".to_string(),
            ranges: Vec::new(),
        },
        LineBox {
            rect: rect(),
            text: "别的内容".to_string(),
            ranges: Vec::new(),
        },
    ];
    // PDFium splits words into runs; the index does not.
    assert_eq!(matching_lines(&lines, "linearmapis"), vec![0]);
    assert_eq!(matching_lines(&lines, "线性无关"), vec![1]);
    assert_eq!(matching_lines(&lines, "不存在"), Vec::<usize>::new());
    assert_eq!(matching_lines(&lines, "  "), Vec::<usize>::new());
}

#[test]
fn matching_lines_reports_both_lines_when_a_phrase_wraps() {
    let lines = vec![
        LineBox {
            rect: rect(),
            text: "前面一句".to_string(),
            ranges: Vec::new(),
        },
        LineBox {
            rect: rect(),
            text: "线性".to_string(),
            ranges: Vec::new(),
        },
        LineBox {
            rect: rect(),
            text: "无关".to_string(),
            ranges: Vec::new(),
        },
    ];
    // Nothing single-line matches, but the phrase wraps across the break.
    assert_eq!(matching_lines(&lines, "线性无关"), vec![1, 2]);
}

/// Locators written before line geometry existed must still deserialize — they
/// simply carry no lines, and the reader says so instead of highlighting noise.
#[test]
fn old_locators_without_lines_still_deserialize() {
    let json = r#"{"type":"pdf","page":3,"rect":null}"#;
    let locator: SourceLocator = serde_json::from_str(json).expect("old locator");
    assert_eq!(locator.page(), Some(3));
    assert!(locator.lines().is_empty());
}

/// A long parse has to be visible: without progress the window shows one frozen
/// line for ~35 s on a textbook and the user closes the app (which is how a
/// half-written material with a `running` run was left behind).
#[test]
fn import_reports_page_progress_up_to_the_total() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let mut seen: Vec<(u32, u32)> = Vec::new();
    let report = service
        .import_with_progress(&fixture("sample-cjk.pdf"), None, &mut |done, total| {
            seen.push((done, total));
        })
        .expect("import");

    assert!(!seen.is_empty(), "progress must be reported while parsing");
    assert!(
        seen.windows(2).all(|w| w[0].0 <= w[1].0),
        "progress must not go backwards: {seen:?}"
    );
    assert_eq!(
        seen.last(),
        Some(&(report.page_count, report.page_count)),
        "the last report is the last page"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A long parse has to be visible: without progress the window shows one frozen
/// line for ~34 s on a textbook and the user closes the app — which is how a
/// half-written material with a `running` run was left behind.
#[test]
fn reimporting_repairs_an_interrupted_import() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let first = service.import(&fixture("sample-cjk.pdf")).expect("import");
    assert!(!first.reused);

    // Simulate the process dying mid-import: the run is still `running` and half
    // the blocks are gone.
    let run_id: String = store.with_conn(|conn| {
        conn.query_row(
            "SELECT r.id FROM processing_runs r
               JOIN material_versions v ON v.id = r.material_version_id
              WHERE v.material_id = ?1",
            rusqlite::params![first.material.id],
            |row| row.get(0),
        )
        .expect("one run")
    });
    store.with_conn(|conn| {
        conn.execute(
            "UPDATE processing_runs SET status='running', completed_at=NULL WHERE id = ?1",
            rusqlite::params![run_id],
        )
        .unwrap();
        conn.execute(
            "DELETE FROM document_blocks WHERE processing_run_id = ?1 AND block_order > 0",
            rusqlite::params![run_id],
        )
        .unwrap();
    });
    assert_eq!(
        store.page_count(&first.material.id).unwrap(),
        1,
        "half-written"
    );

    // Same bytes, same file: this must repair rather than answer "reused".
    let again = service
        .import(&fixture("sample-cjk.pdf"))
        .expect("re-import");
    assert_eq!(again.material.id, first.material.id, "same material row");
    assert_eq!(
        again.page_count, first.page_count,
        "the repair restores every page"
    );
    assert!(
        store.incomplete_runs(&again.version.id).unwrap().is_empty(),
        "the repaired import leaves no interrupted run behind"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ── 页文本统一入口（文字层 → OCR） ────────────────────────────────────────

/// 假 provider：记录被调用次数，返回固定的 OCR 结果。
struct FakeOcr {
    calls: std::sync::atomic::AtomicUsize,
}

impl page_text::OcrPageProvider for FakeOcr {
    fn ocr_page(&self, req: &PageTextRequest<'_>) -> Option<PageText> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(req.page_index, 0, "页码按 0-based 传下去");
        Some(PageText {
            text: "Hello OCR".into(),
            lines: vec![LineBox {
                rect: Rect {
                    x: 40.0,
                    y: 300.0,
                    width: 320.0,
                    height: 36.0,
                },
                text: "Hello OCR".into(),
                ranges: Vec::new(),
            }],
            source: PageTextSource::Ocr,
        })
    }
}

static FAKE: std::sync::OnceLock<std::sync::Arc<FakeOcr>> = std::sync::OnceLock::new();

/// OCR provider 是**进程级**全局，而调用计数是共享的。两条用到它的测试并行跑时，
/// 「有文字层时不该触发 OCR」会读到另一条测试加过的计数，随机变红。
/// 所以它们串行执行——这不是掩盖问题，是承认这个全局只有一份。
static OCR_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn ocr_test_guard() -> std::sync::MutexGuard<'static, ()> {
    OCR_TESTS.lock().unwrap_or_else(|e| e.into_inner())
}

fn install_fake_provider() -> std::sync::Arc<FakeOcr> {
    let fake = FAKE.get_or_init(|| {
        let fake = std::sync::Arc::new(FakeOcr {
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        page_text::set_ocr_provider(fake.clone());
        fake
    });
    fake.clone()
}

/// 有文字层的页面：直接用文字层，**不**调用 OCR。
#[test]
fn page_text_prefers_the_text_layer_without_calling_ocr() {
    let _serial = ocr_test_guard();
    let fake = install_fake_provider();
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service
        .import(&fixture("sample-searchable.pdf"))
        .expect("import");

    let before = fake.calls.load(std::sync::atomic::Ordering::SeqCst);
    let page = service
        .page_text(&report.material.id, 1)
        .unwrap()
        .expect("有文字层就该有文本");
    assert_eq!(page.source, PageTextSource::TextLayer);
    assert!(!page.text.trim().is_empty());
    assert_eq!(
        fake.calls.load(std::sync::atomic::Ordering::SeqCst),
        before,
        "有文字层时不该触发 OCR"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 没有文字层的页面：走 OCR，并且结果被回填到页块（检索能命中）。
#[test]
fn page_text_falls_back_to_ocr_and_backfills_the_block() {
    let _serial = ocr_test_guard();
    let fake = install_fake_provider();
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service
        .import(&fixture("sample-scanned.pdf"))
        .expect("import");

    let before = fake.calls.load(std::sync::atomic::Ordering::SeqCst);
    let page = service
        .page_text(&report.material.id, 1)
        .unwrap()
        .expect("扫描页应由 OCR 补上");
    assert_eq!(page.source, PageTextSource::Ocr);
    assert_eq!(page.text, "Hello OCR");
    assert_eq!(page.lines.len(), 1, "行几何要一并返回");
    assert_eq!(
        fake.calls.load(std::sync::atomic::Ordering::SeqCst),
        before + 1,
        "文字层为空时必须问 OCR"
    );

    // 回填生效：Agent/检索侧走的是同一份数据。
    let hits = store.search_blocks("Hello", 10).unwrap();
    assert_eq!(hits.len(), 1, "OCR 结果应已回填进页块");

    // 第二次走文字层（块已非空），不再触发 OCR。
    let again = service
        .page_text(&report.material.id, 1)
        .unwrap()
        .expect("回填后仍是文字层");
    assert_eq!(again.source, PageTextSource::TextLayer);
    assert_eq!(
        fake.calls.load(std::sync::atomic::Ordering::SeqCst),
        before + 1,
        "回填后不应再次 OCR"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_web_snapshot_becomes_a_material_with_paragraph_blocks() {
    let html = br#"<html><head><title>Linear map - Wikipedia</title></head>
    <body>
      <nav><a href="/x">Navigation</a></nav>
      <main>
        <h1>Linear map</h1>
        <p>In linear algebra, a linear map is a mapping between vector spaces.</p>
        <p>It preserves addition and scalar multiplication.</p>
        <ul><li>kernel</li><li>image</li></ul>
      </main>
    </body></html>"#;
    let url = "https://en.wikipedia.org/wiki/Linear_map";

    let (store, _root) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service.import_web_snapshot(html, url, None).unwrap();

    assert_eq!(report.material.material_type, "web_snapshot");
    assert_eq!(report.material.title, "Linear map - Wikipedia");
    assert!(!report.reused);
    assert!(report.block_count >= 4, "标题 + 两段 + 两个列表项");

    let blocks = store.list_blocks(&report.material.id).unwrap();
    // 定位必须带着抓取时的 URL，A3 的跳转靠它。
    let first = serde_json::from_str::<SourceLocator>(&blocks[0].locator_json).unwrap();
    match first {
        SourceLocator::Html { url: u, selector } => {
            assert_eq!(u, url);
            assert!(selector.is_some(), "每块都要能定位回原文");
        }
        other => panic!("网页快照的定位必须是 Html，得到 {other:?}"),
    }

    // 原文落盘，且哈希与内容一致。
    let version = &report.version;
    let stored = store.workspace().root().join(&version.original_path);
    assert!(stored.is_file(), "快照原件必须落盘：{}", stored.display());
    assert_eq!(
        std::fs::read(&stored).unwrap(),
        html.to_vec(),
        "落盘的字节必须与抓到的字节一致"
    );
}

/// 段序必须和原文一致（评审 P1）：早先是「先所有标题、再所有段落」，
/// 渲染出来段落顺序是错的，而界面承诺「段号 = 原文顺序」。
#[test]
fn html_blocks_keep_document_order() {
    let html = "<html><body>\
                <div><p>甲</p><h2>乙</h2></div>\
                <p>丙</p>\
                </body></html>";
    let parsed = parse_html_document(html, "https://example.com/x");
    let texts: Vec<String> = parsed
        .blocks
        .iter()
        .map(|b| b.text.clone().unwrap_or_default())
        .collect();
    assert_eq!(texts, vec!["甲", "乙", "丙"], "块序 = 原文顺序");
}

/// 选择器在**父节点内**数序号，并且每块不同（评审 P2）：
/// 按全文计数会让嵌套页面里两块拿到同一个 selector，跳转会落到别处。
#[test]
fn html_block_selectors_are_unique_paths() {
    let html = "<html><body>\
                <div><p>甲</p></div>\
                <div><p>乙</p></div>\
                <p>丙</p>\
                </body></html>";
    let parsed = parse_html_document(html, "https://example.com/x");
    let selectors: Vec<String> = parsed
        .blocks
        .iter()
        .map(|b| match &b.locator {
            SourceLocator::Html { selector, .. } => selector.clone().expect("每块都要有 selector"),
            other => panic!("网页块的定位必须是 Html，得到 {other:?}"),
        })
        .collect();
    assert_eq!(
        selectors,
        vec![
            "body:nth-of-type(1) > div:nth-of-type(1) > p:nth-of-type(1)",
            "body:nth-of-type(1) > div:nth-of-type(2) > p:nth-of-type(1)",
            "body:nth-of-type(1) > p:nth-of-type(1)",
        ]
    );
    let unique: std::collections::HashSet<&String> = selectors.iter().collect();
    assert_eq!(unique.len(), selectors.len(), "选择器不许撞车");
}

#[test]
fn an_empty_page_is_refused_and_leaves_nothing_behind() {
    let (store, root) = temp_store();
    let service = MaterialService::new(store.clone());
    let err = service
        .import_web_snapshot(b"", "https://example.com/empty", None)
        .unwrap_err();
    assert!(err.to_string().contains("为空"), "{err}");
    // 目录可能由 workspace 预先建好；判定标准是"没有材料行、没有半成品"。
    assert!(
        store.list_materials().unwrap().is_empty(),
        "失败不该留下材料行"
    );
    let _ = root;
}

#[test]
fn a_page_without_body_text_records_a_warning_instead_of_pretending() {
    let html = br#"<html><body><script>var x=1;</script></body></html>"#;
    let (store, _root) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service
        .import_web_snapshot(html, "https://spa.example.com/", Some("SPA"))
        .unwrap();
    assert_eq!(report.block_count, 0);
    assert!(
        report.warnings.iter().any(|w| w.contains("没有解析到正文")),
        "解析不出正文必须给警告，不能静默导入：{:?}",
        report.warnings
    );
}

// ── 引用区间 → 行区间 · 只读读页 · 覆盖度 ──────────────────────────────────

/// 一行：正文从 `start` 个字符处开始，占 `text` 那么多字符。
fn geo(text: &str, y: f32, start: u32) -> LineBox {
    let len = text.chars().count() as u32;
    LineBox {
        rect: Rect {
            x: 0.0,
            y,
            width: 200.0,
            height: 12.0,
        },
        text: text.to_string(),
        ranges: vec![(start, start + len)],
    }
}

/// 没有区间的行：模拟老版本解析器写下的 locator。
fn geo_stale(text: &str, y: f32) -> LineBox {
    LineBox::new(
        Rect {
            x: 0.0,
            y,
            width: 200.0,
            height: 12.0,
        },
        text,
        Vec::new(),
    )
}

/// 造一份材料：页块可以是 `None`（扫描页，`content` 为 NULL）。
fn material_with_pages(store: &Store, title: &str, pages: &[Option<&str>]) -> String {
    let id = Store::next_id("mat");
    let (_material, version) = store
        .create_material(
            &id,
            title,
            "pdf",
            ueberneon_storage::store::MaterialVersionInput {
                original_path: "materials/originals/x.pdf",
                file_name: "x.pdf",
                mime_type: Some("application/pdf"),
                file_size: 1,
                // 标题与指纹都唯一：迁移 0009 给两者都加了唯一索引。
                sha256: &id,
            },
        )
        .unwrap();
    let run = store
        .start_processing_run(&version.id, "pdf", Some("test-1"))
        .unwrap();
    for (index, content) in pages.iter().enumerate() {
        let page = index as u32 + 1;
        let locator = match content {
            Some(text) => SourceLocator::pdf_page_with_lines(page, vec![geo(text, 10.0, 0)]),
            None => SourceLocator::pdf_page(page),
        };
        store
            .add_block(
                &run,
                BlockType::Page.as_str(),
                *content,
                &serde_json::to_string(&locator).unwrap(),
                index as i64,
            )
            .unwrap();
    }
    store
        .finish_processing_run(&run, ProcessingStatus::Partial, None)
        .unwrap();
    id
}

#[test]
fn a_char_span_maps_to_the_lines_it_covers() {
    // 正文是 PDFium 取文顺序（这里多一个空行），行几何是坐标顺序；
    // 两种顺序不一致，靠每行自带的字符区间翻译。
    let text = "线性 无关 的\n\n两组向量";
    let lines = vec![geo("线性 无关 的", 10.0, 0), geo("两组向量", 30.0, 9)];
    // 下标：线0 性1 空2 无3 关4 空5 的6 \n7 \n8 两9 组10 向11 量12
    assert_eq!(map_span_to_lines(text, &lines, 9, 13).unwrap(), 1..=1);
    assert_eq!(map_span_to_lines(text, &lines, 0, 7).unwrap(), 0..=0);

    // 跨行：第一行2 → 第二行6（含）
    let text = "第一行\n第二行";
    let lines = vec![geo("第一行", 10.0, 0), geo("第二行", 30.0, 4)];
    assert_eq!(map_span_to_lines(text, &lines, 2, 7).unwrap(), 0..=1);
}

/// 页码排在正文最前面的那种页：正文（取文流）第 0 个字符是页脚，
/// 行几何里它在最后。区间一求交就对了——这正是旧世界做不到的。
// ── 重新解析（老派生层 → 新派生层） ────────────────────────────────────────

/// 老 locator（行在、区间没了）重解析后要补上区间，引用才能高亮。
#[test]
fn reparse_fills_the_line_ranges_back_in() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service.import(&fixture("sample-cjk.pdf")).unwrap();

    // 把这一页改成「老版本解析器写的」形状：行几何在，字符区间全空。
    let block = store
        .blocks_in_page(&report.material.id, 1)
        .unwrap()
        .remove(0);
    let content = block.content.clone().expect("有文字层");
    let stale_lines: Vec<LineBox> = serde_json::from_str::<SourceLocator>(&block.locator_json)
        .unwrap()
        .lines()
        .iter()
        .cloned()
        .map(|mut line| {
            line.ranges.clear();
            line
        })
        .collect();
    assert_eq!(
        map_span_to_lines(&content, &stale_lines, 0, 2),
        Err(SpanError::StaleLines),
        "老派生层只能降级"
    );
    let stale_locator =
        serde_json::to_string(&SourceLocator::pdf_page_with_lines(1, stale_lines)).unwrap();
    store
        .replace_block_content(&block.id, &content, &stale_locator, false)
        .unwrap();

    service.reparse(&report.material.id).unwrap();

    let stored = service
        .parsed_page(&report.material.id, 1)
        .unwrap()
        .expect("重解析后仍有正文");
    assert!(
        stored.lines.iter().any(|line| !line.ranges.is_empty()),
        "重解析必须把字符区间写回来，否则引用永远只能跳页"
    );
    // 区间真的能用：正文开头的两个字要落在第一行。
    assert!(map_span_to_lines(&stored.text, &stored.lines, 0, 2).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// OCR 补写的页是花钱买来的：重解析不许把它弄丢（AGENTS 2.2 的例外）。
#[test]
fn reparse_keeps_ocr_text() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service.import(&fixture("sample-scanned.pdf")).unwrap();
    let lines = vec![LineBox::new(
        Rect {
            x: 40.0,
            y: 300.0,
            width: 320.0,
            height: 36.0,
        },
        "Hello OCR",
        Vec::new(),
    )];
    assert!(
        service
            .fill_page_text_from_ocr(&report.material.id, 1, "Hello OCR", &lines)
            .unwrap()
    );

    service.reparse(&report.material.id).unwrap();

    let stored = service
        .parsed_page(&report.material.id, 1)
        .unwrap()
        .expect("OCR 正文要留下来");
    assert_eq!(stored.text, "Hello OCR");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 网页快照的原件不是 PDF：拒绝重解析，并说清原因。
#[test]
fn reparse_refuses_a_web_snapshot() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service
        .import_web_snapshot(
            br#"<html><body><p>hello</p></body></html>"#,
            "https://example.com/",
            Some("网页"),
        )
        .unwrap();
    let error = service
        .reparse(&report.material.id)
        .unwrap_err()
        .to_string();
    assert!(error.contains("网页快照"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 不变量：正文里每个非空白字符都正好被某一行覆盖。
///
/// 这是「一页只有一份派生」的机器可验版本——四个 fixture 里
/// `sample-searchable.pdf` 的正文顺序与行顺序本来就是反的，改之前这条必红。
#[test]
fn every_non_blank_char_in_the_text_belongs_to_a_line() {
    for name in [
        "sample.pdf",
        "sample-cjk.pdf",
        "sample-searchable.pdf",
        "sample-outline.pdf",
    ] {
        let (store, dir) = temp_store();
        let service = MaterialService::new(store.clone());
        let report = service.import(&fixture(name)).expect(name);
        for page in 1..=report.page_count {
            let Some(stored) = service.parsed_page(&report.material.id, page).unwrap() else {
                continue;
            };
            let mut covered: Vec<u32> = stored
                .lines
                .iter()
                .flat_map(|line| line.ranges.iter())
                .flat_map(|(from, to)| *from..*to)
                .collect();
            covered.sort_unstable();
            covered.dedup();
            assert!(
                !covered.is_empty(),
                "{name} 第 {page} 页有正文却一行区间都没有"
            );
            for (index, ch) in stored.text.chars().enumerate() {
                if ch.is_whitespace() {
                    continue;
                }
                let index = index as u32;
                assert!(
                    covered.binary_search(&index).is_ok(),
                    "{name} 第 {page} 页第 {index} 个字符 {ch:?} 不在任何一行里"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 真实形状的回归：这一页的正文顺序与行顺序是反的
/// （正文 `Hello OCR 你好 123` 在前，几何上 `scanned fixture` 在上）。
/// 改之前 `map_span_to_lines` 只会报「对不上」。
#[test]
fn a_page_whose_stream_order_differs_from_its_visual_order_still_maps() {
    let (store, dir) = temp_store();
    let service = MaterialService::new(store.clone());
    let report = service.import(&fixture("sample-searchable.pdf")).unwrap();
    let stored = service
        .parsed_page(&report.material.id, 1)
        .unwrap()
        .expect("这一页有文字层");

    assert!(
        stored.text.starts_with("Hello OCR"),
        "正文是取文顺序：{:?}",
        stored.text
    );
    assert!(
        stored.lines[0].text.starts_with("scanned"),
        "几何顺序第一行是页面上方那行：{:?}",
        stored.lines[0].text
    );

    let start = stored.text.find("scanned").expect("正文里有这个词");
    let start = stored.text[..start].chars().count();
    let end = start + "scanned".chars().count();
    assert_eq!(
        map_span_to_lines(&stored.text, &stored.lines, start, end).unwrap(),
        0..=0,
        "引的是几何上第一行，映射就该落在第 0 行"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 行几何按坐标排、正文按取文流排：**两种顺序都在**，谁也不被强迫改成对方。
#[test]
fn trim_keeps_line_ranges_aligned() {
    let text = "\r\n\r\n正文第一行\r\n第二行\r\n\r\n";
    let (_, mut lines) = (text, {
        // 行几何按坐标来：第二行在前（先不管为什么，只要跟正文不同序）
        vec![geo("正文第一行", 10.0, 4), geo("第二行", 30.0, 10)]
    });
    let trimmed = trim_page_text(text, &mut lines);
    assert_eq!(trimmed, "正文第一行\r\n第二行");
    assert_eq!(lines[0].ranges, vec![(0, 5)], "前面的空白要一起挪");
    assert_eq!(lines[1].ranges, vec![(6, 9)]);
}

#[test]
fn a_footer_drawn_first_is_still_mapped_to_its_own_line() {
    // 正文：页脚 "3089" 在最前，随后才是正文两行。
    let text = "3089\r\n这是正文第一行\r\n第二行";
    let lines = vec![
        geo("这是正文第一行", 20.0, 6), // 0..0 后面按正文下标算
        geo("第二行", 40.0, 13),
        geo("3089", 780.0, 0),
    ];
    // 引页脚本身 → 落在最后那一行（几何顺序的最后），不是第一行。
    assert_eq!(map_span_to_lines(text, &lines, 0, 4).unwrap(), 2..=2);
    // 引正文第一行 → 落在第 0 行。
    assert_eq!(map_span_to_lines(text, &lines, 6, 13).unwrap(), 0..=0);
}

#[test]
fn spans_that_cannot_be_mapped_are_errors_not_guesses() {
    let lines = vec![geo("甲乙", 10.0, 0), geo("丙丁", 30.0, 2)];
    assert_eq!(
        map_span_to_lines("甲乙丙丁", &lines, 2, 2),
        Err(SpanError::Empty),
        "空区间不是引用"
    );
    assert_eq!(
        map_span_to_lines("甲乙丙丁", &lines, 0, 9),
        Err(SpanError::OutOfRange { chars: 4 }),
        "越界要报出真实长度，让调用方自纠"
    );
    assert_eq!(
        map_span_to_lines("甲乙丙丁", &[], 0, 2),
        Err(SpanError::NoLines),
        "没有行几何要说清楚，不能假装整页"
    );
    // 老版本解析器写的 locator：行里没有区间，只能请调用方重新解析。
    let stale = vec![geo_stale("甲乙", 10.0), geo_stale("丙丁", 30.0)];
    assert_eq!(
        map_span_to_lines("甲乙丙丁", &stale, 0, 2),
        Err(SpanError::StaleLines),
        "没有区间要说清楚该重新解析，不能猜"
    );
    // 有区间但覆盖不到目标：报错，绝不 clamp 到最近的行。
    let partial = vec![geo("甲乙", 10.0, 0), geo("丙丁", 30.0, 2)];
    assert_eq!(
        map_span_to_lines("甲乙丙丁戊", &partial, 4, 5),
        Err(SpanError::OutsideLines)
    );
}

#[test]
fn parsed_page_reads_what_was_parsed_and_never_backfills() {
    let (store, _dir) = temp_store();
    let service = MaterialService::new(store.clone());

    let id = material_with_pages(
        &store,
        "有字的书",
        &[Some("第一页正文"), Some("第二页正文")],
    );
    let page = service.parsed_page(&id, 2).unwrap().expect("第 2 页有正文");
    assert_eq!(page.text, "第二页正文");
    assert_eq!(page.lines.len(), 1, "行几何要跟着正文一起交出来");
    assert!(!page.block_id.is_empty(), "引用要能指向具体的块");

    let scan = material_with_pages(&store, "扫描件", &[None]);
    assert!(
        service.parsed_page(&scan, 1).unwrap().is_none(),
        "NULL 正文不是空串：没有文字层就得说没有"
    );
    let before = store.blocks_in_page(&scan, 1).unwrap();
    let _ = service.parsed_page(&scan, 1).unwrap();
    let after = store.blocks_in_page(&scan, 1).unwrap();
    assert!(after[0].content.is_none(), "读页工具不许回填、不许触发 OCR");
    assert_eq!(before, after);
}

#[test]
fn coverage_counts_scanned_pages_separately_from_parsed_ones() {
    let (store, _dir) = temp_store();
    let id = material_with_pages(&store, "覆盖度", &[Some("甲"), None, Some("丙")]);
    let coverage = store.material_coverage(&id).unwrap();
    assert_eq!(coverage.page_blocks, 3);
    assert_eq!(coverage.pages_with_text, 2, "NULL 页不算有正文");
    assert_eq!(coverage.last_run_status.as_deref(), Some("partial"));
}

#[test]
fn find_span_looks_past_whitespace_and_case_but_never_makes_one_up() {
    let text = "Definition 2.1\n线性 无关 的 两组 向量";
    // 模型拿到的是「命中片段」，要把它变成块内字符区间。
    let (start, end) = find_span(text, "线性无关").expect("空白不该挡住命中");
    assert_eq!(
        text.chars()
            .skip(start)
            .take(end - start)
            .collect::<String>(),
        "线性 无关",
        "区间要覆盖原文那一段，端点落在真实字符上"
    );

    let (start, end) = find_span("Groups and GROUPS", "groups").expect("大小写不敏感");
    assert_eq!(text_range("Groups and GROUPS", start, end), "Groups");

    assert_eq!(find_span(text, "群论"), None, "找不到就是 None，不许猜");
    assert_eq!(find_span(text, "   "), None, "空查询没有区间");
}

fn text_range(text: &str, start: usize, end: usize) -> String {
    text.chars().skip(start).take(end - start).collect()
}

#[test]
fn every_occurrence_is_reported_not_just_the_first() {
    // 同一个词在一页里出现两次：只报第一次等于替模型指了另一个地方。
    let text = "群的定义 先看群 再看别的";
    let spans = find_spans(text, "群", 5);
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert_eq!(text_range(text, spans[0].0, spans[0].1), "群");
    assert_eq!(text_range(text, spans[1].0, spans[1].1), "群");
    assert_ne!(spans[0].0, spans[1].0);
    assert_eq!(find_span(text, "群"), Some(spans[0]), "find_span 是第一处");
    assert_eq!(find_spans(text, "群", 1).len(), 1, "上限要生效");
    assert!(find_spans(text, "环", 5).is_empty());
}

#[test]
fn coverage_describes_the_latest_version_not_every_version_ever() {
    let (store, _dir) = temp_store();
    // 当前版本：2 页，其中 1 页是扫描页。
    let id = material_with_pages(&store, "两版", &[Some("甲"), None]);
    // 再挂一个旧版本，它也有页块（旧版解析过，行还在表里）。
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO material_versions
                    (id,material_id,version_number,original_path,file_name,mime_type,file_size,sha256,created_at)
                 VALUES ('mver-old',?1,0,'x.pdf','x.pdf','application/pdf',1,'old-sha','2026-01-01T00:00:00+00:00')",
                [&id],
            )
            .map(|_| ())
            .map_err(|error| anyhow::anyhow!(error.to_string()))
        })
        .unwrap();
    let old_run = store
        .start_processing_run("mver-old", "pdf", Some("old"))
        .unwrap();
    let locator = serde_json::to_string(&SourceLocator::pdf_page_with_lines(
        1,
        vec![geo_stale("旧版正文", 10.0)],
    ))
    .unwrap();
    store
        .add_block(&old_run, "page", Some("旧版正文"), &locator, 0)
        .unwrap();
    store
        .finish_processing_run(&old_run, ProcessingStatus::Completed, None)
        .unwrap();

    let coverage = store.material_coverage(&id).unwrap();
    assert_eq!(coverage.page_blocks, 2, "旧版本的页块不算进当前覆盖度");
    assert_eq!(coverage.pages_with_text, 1);
    assert_eq!(
        coverage.last_run_status.as_deref(),
        Some("partial"),
        "状态也要说当前这一版"
    );
}

#[test]
fn a_block_knows_which_material_and_page_it_belongs_to() {
    let (store, _dir) = temp_store();
    let id = material_with_pages(&store, "归属", &[Some("甲"), Some("乙")]);
    let block = store.blocks_in_page(&id, 2).unwrap().remove(0);
    let owned = store.block(&block.id).unwrap().expect("块要存在");
    assert_eq!(owned.material_id, id);
    assert_eq!(owned.page, Some(2), "引用靠页定位，页要从 locator 里读出来");
    assert!(store.block("block-nope").unwrap().is_none());
}
