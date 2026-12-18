//! Storage layer — SQLite + Markdown + filesystem.
//!
//! Authority rules (see `docs/archive/refactor-plan.md`):
//! - Markdown is the authority for Wiki *body text*.
//! - SQLite is the authority for structure, learner state and indexes.
//! - Vector / full-text indexes are rebuildable derived data.

pub mod filesystem;
pub mod learning;
pub mod markdown;
pub mod sqlite;
pub mod store;
pub mod watch;
pub mod wiki;

pub use store::Store;

/// Schema migrations, embedded at compile time.
///
/// **Append-only.** Never edit a migration that has shipped: add a new file
/// instead. `0001` is written to be fully idempotent (`CREATE ... IF NOT
/// EXISTS`) so pre-tracking databases can re-run it harmlessly; every later
/// migration may use `ALTER TABLE` and relies on `schema_migrations` to run
/// exactly once.
pub const MIGRATIONS: &[(&str, &str)] = &[
    (
        "0001_init",
        include_str!("../../../migrations/0001_init.sql"),
    ),
    (
        "0002_prd_alignment",
        include_str!("../../../migrations/0002_prd_alignment.sql"),
    ),
    (
        "0003_sections_and_fts",
        include_str!("../../../migrations/0003_sections_and_fts.sql"),
    ),
    (
        "0004_agent_workspace",
        include_str!("../../../migrations/0004_agent_workspace.sql"),
    ),
    (
        "0005_learner_wiki",
        include_str!("../../../migrations/0005_learner_wiki.sql"),
    ),
    (
        "0006_derivations",
        include_str!("../../../migrations/0006_derivations.sql"),
    ),
    (
        "0007_learning_space",
        include_str!("../../../migrations/0007_learning_space.sql"),
    ),
    (
        "0008_lookup_indexes",
        include_str!("../../../migrations/0008_lookup_indexes.sql"),
    ),
    (
        "0009_unique_titles_and_hashes",
        include_str!("../../../migrations/0009_unique_titles_and_hashes.sql"),
    ),
    (
        "0010_proposal_undo",
        include_str!("../../../migrations/0010_proposal_undo.sql"),
    ),
    (
        "0011_concept_evidence",
        include_str!("../../../migrations/0011_concept_evidence.sql"),
    ),
    (
        "0012_message_trace",
        include_str!("../../../migrations/0012_message_trace.sql"),
    ),
    (
        "0013_session_scope_and_message_raw_content",
        include_str!("../../../migrations/0013_session_scope_and_message_raw_content.sql"),
    ),
    (
        "0014_drop_request_rows_and_raw_content",
        include_str!("../../../migrations/0014_drop_request_rows_and_raw_content.sql"),
    ),
    (
        "0015_material_folders",
        include_str!("../../../migrations/0015_material_folders.sql"),
    ),
    (
        "0016_material_progress",
        include_str!("../../../migrations/0016_material_progress.sql"),
    ),
    (
        "0017_drop_candidate_tables",
        include_str!("../../../migrations/0017_drop_candidate_tables.sql"),
    ),
    (
        "0018_drop_proposals",
        include_str!("../../../migrations/0018_drop_proposals.sql"),
    ),
    (
        "0019_projects",
        include_str!("../../../migrations/0019_projects.sql"),
    ),
    (
        "0020_wiki_pages_per_project_path",
        include_str!("../../../migrations/0020_wiki_pages_per_project_path.sql"),
    ),
    (
        "0021_drop_concepts_domain",
        include_str!("../../../migrations/0021_drop_concepts_domain.sql"),
    ),
    (
        "0022_agent_sessions_project",
        include_str!("../../../migrations/0022_agent_sessions_project.sql"),
    ),
    (
        "0023_agent_session_projects",
        include_str!("../../../migrations/0023_agent_session_projects.sql"),
    ),
    (
        "0024_session_concept_edits",
        include_str!("../../../migrations/0024_session_concept_edits.sql"),
    ),
    (
        "0025_session_concepts",
        include_str!("../../../migrations/0025_session_concepts.sql"),
    ),
    (
        "0026_concept_english_name",
        include_str!("../../../migrations/0026_concept_english_name.sql"),
    ),
    (
        "0027_wiki_file_index",
        include_str!("../../../migrations/0027_wiki_file_index.sql"),
    ),
];

/// Apply all pending migrations, recording each one in `schema_migrations`.
///
/// Returns the names of the migrations that were actually executed.
pub fn apply_migrations(conn: &rusqlite::Connection) -> anyhow::Result<Vec<&'static str>> {
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version    TEXT PRIMARY KEY,
            applied_at TEXT NOT NULL
        );",
    )?;

    let mut applied = Vec::new();
    for (name, sql) in MIGRATIONS {
        let already: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
            [name],
            |row| row.get(0),
        )?;
        if already {
            continue;
        }
        // A migration and its bookkeeping row must land together.
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)
            .map_err(|e| anyhow::anyhow!("migration {name} failed: {e}"))?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            rusqlite::params![name, chrono::Utc::now().to_rfc3339()],
        )?;
        tx.commit()?;
        applied.push(*name);
    }
    Ok(applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0020 要重建 `wiki_pages`：重建会把引用它的子表连级删掉，
    /// 所以它先把 `page_concepts` / `material_references` 抄到临时表再放回去。
    /// 这条测试在半路（0019 之后）塞数据，再跑 0020，验证链接没丢、
    /// 而且两个项目可以各有一份同名路径。
    #[test]
    fn rebuilding_wiki_pages_keeps_links_and_scopes_paths_per_project() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        for (name, sql) in MIGRATIONS {
            if *name == "0020_wiki_pages_per_project_path" {
                break;
            }
            conn.execute_batch(sql).unwrap();
        }

        conn.execute_batch(
            "INSERT INTO concepts (id,title,aliases,status,created_at,updated_at)
                 VALUES ('c1','伽罗瓦群','[]','editing','2026-12-09T00:00:00Z','2026-12-09T00:00:00Z');
             INSERT INTO projects (id,name,root_path,created_at,updated_at)
                 VALUES ('p1','A','/tmp/a','2026-12-09T00:00:00Z','2026-12-09T00:00:00Z'),
                        ('p2','B','/tmp/b','2026-12-09T00:00:00Z','2026-12-09T00:00:00Z');
             INSERT INTO wiki_pages (id,title,path,page_type,status,version,created_at,updated_at,project_id)
                 VALUES ('pg1','伽罗瓦群','README.md','knowledge','active',1,'2026-12-09T00:00:00Z','2026-12-09T00:00:00Z','p1');
             INSERT INTO page_concepts (page_id,concept_id,relation_type) VALUES ('pg1','c1','describes');",
        )
        .unwrap();

        let sql_0020 = MIGRATIONS
            .iter()
            .find(|(name, _)| *name == "0020_wiki_pages_per_project_path")
            .map(|(_, sql)| *sql)
            .expect("0020 必须在迁移表里");
        conn.execute_batch(sql_0020)
            .expect("0020 要在有子表数据的库上跑得通");

        let links: i64 = conn
            .query_row("SELECT COUNT(*) FROM page_concepts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(links, 1, "重建表不许把 page_concepts 连级删掉");

        // 同一个相对路径，两个项目各一份：复合唯一键要放行。
        conn.execute(
            "INSERT INTO wiki_pages (id,title,path,page_type,status,version,created_at,updated_at,project_id)
             VALUES ('pg2','README','README.md','knowledge','active',1,'2026-12-09T00:00:00Z','2026-12-09T00:00:00Z','p2')",
            [],
        )
        .expect("不同项目可以有同名路径");
        // 同一项目里重复路径仍然要拦。
        let dup = conn.execute(
            "INSERT INTO wiki_pages (id,title,path,page_type,status,version,created_at,updated_at,project_id)
             VALUES ('pg3','README','README.md','knowledge','active',1,'2026-12-09T00:00:00Z','2026-12-09T00:00:00Z','p1')",
            [],
        );
        assert!(dup.is_err(), "同一项目里同路径必须被 UNIQUE 挡住");
    }

    #[test]
    fn migrations_apply_on_fresh_db() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        apply_migrations(&conn).expect("migrations should apply");

        // Applying twice must also be safe (startup path).
        apply_migrations(&conn).expect("migrations should be idempotent");

        let tables: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
                .unwrap();
            stmt.query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };

        for expected in [
            "concepts",
            "wiki_pages",
            "page_concepts",
            "concept_evidence",
            "knowledge_relations",
            "learner_states",
            "learner_abilities",
            "learning_evidence",
            "materials",
            "material_versions",
            "processing_runs",
            "document_sections",
            "document_blocks",
            "analysis_jobs",
            "analysis_profiles",
            "audit_logs",
        ] {
            assert!(
                tables.iter().any(|t| t == expected),
                "missing table: {expected}"
            );
        }

        // 候选三表在 0017 里被删掉（`docs/decisions/0009`）。新库上不该再有它们，
        // 备份表是取证用的快照，不是活的表。
        for gone in [
            "knowledge_candidates",
            "candidate_relations",
            "candidate_evidence",
        ] {
            assert!(
                !tables.iter().any(|t| t == gone),
                "{gone} 不该再存在（候选管线已删）"
            );
        }
    }

    /// Lookup indexes exist so these paths do not scan the whole table.
    #[test]
    fn lookup_indexes_are_created_and_used() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        apply_migrations(&conn).unwrap();

        let indexes: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master WHERE type='index' ORDER BY name")
                .unwrap();
            stmt.query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        // 0008 created plain lookup indexes; 0009 replaced the two that must be
        // unique. What matters is the end state.
        for expected in [
            "idx_concepts_title_unique",
            "idx_material_versions_sha256_unique",
            "idx_blocks_page",
        ] {
            assert!(
                indexes.iter().any(|i| i == expected),
                "missing index {expected}: {indexes:?}"
            );
        }

        // The page index is on an expression, not a column: it only helps if the
        // query spells the expression identically. Guard that.
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT 1 FROM document_blocks
                 WHERE json_extract(locator_json, '$.page') = ?1",
            )
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map([1i64], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(
            plan.iter().any(|p| p.contains("idx_blocks_page")),
            "json page lookup must use the expression index: {plan:?}"
        );
    }

    /// Apply only the first `upto` migrations, leaving the rest pending.
    ///
    /// Lets a test create the pre-migration data shape and then check what the
    /// next migration does to it.
    /// Apply everything *before* the named migration.
    ///
    /// By name, not by index: `MIGRATIONS.len() - 1` silently starts meaning a
    /// different migration the moment one is appended, and these tests are all
    /// about what a specific later migration does to pre-existing data.
    fn apply_before(conn: &rusqlite::Connection, name: &str) {
        let upto = MIGRATIONS
            .iter()
            .position(|(version, _)| *version == name)
            .unwrap_or_else(|| panic!("未知迁移: {name}"));
        apply_prefix(conn, upto);
    }

    fn apply_prefix(conn: &rusqlite::Connection, upto: usize) {
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version    TEXT PRIMARY KEY,
                applied_at TEXT NOT NULL
            );",
        )
        .unwrap();
        for (name, sql) in &MIGRATIONS[..upto] {
            conn.execute_batch(sql).unwrap();
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 'test')",
                [name],
            )
            .unwrap();
        }
    }

    #[test]
    fn english_name_upgrade_preserves_old_concepts() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        apply_before(&conn, "0026_concept_english_name");
        conn.execute(
            "INSERT INTO concepts (id,title,created_at,updated_at) VALUES ('c1','基','t','t')",
            [],
        )
        .unwrap();
        apply_migrations(&conn).unwrap();
        let pair: (String, Option<String>) = conn
            .query_row(
                "SELECT title,english_name FROM concepts WHERE id='c1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(pair, ("基".into(), None));
        assert!(apply_migrations(&conn).unwrap().is_empty());
    }

    /// Duplicate titles predate the unique index. The migration must make the
    /// table valid without dropping rows that other tables point at.
    #[test]
    fn unique_title_migration_renames_duplicates_and_keeps_them() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        apply_before(&conn, "0009_unique_titles_and_hashes");

        // Same title twice: allowed before 0009.
        for (id, created) in [
            ("c1", "2026-01-01T00:00:00+00:00"),
            ("c2", "2026-01-02T00:00:00+00:00"),
        ] {
            conn.execute(
                "INSERT INTO concepts (id,title,created_at,updated_at) VALUES (?1,'线性映射',?2,?2)",
                [id, created],
            )
            .unwrap();
        }
        // Data hangning off the duplicate must survive the migration.
        conn.execute(
            "INSERT INTO learner_states (id,concept_id,updated_at) VALUES ('s2','c2','n')",
            [],
        )
        .unwrap();

        apply_migrations(&conn).expect("0009 should apply");

        let rows: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare("SELECT id,title FROM concepts ORDER BY created_at")
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(rows.len(), 2, "no concept may be deleted");
        assert_eq!(
            rows[0],
            ("c1".to_string(), "线性映射".to_string()),
            "the oldest keeps its title"
        );
        assert!(
            rows[1].1.starts_with("线性映射 #"),
            "the duplicate is renamed, got {:?}",
            rows[1].1
        );

        // The learner state still points at the renamed concept.
        let state: Option<String> = conn
            .query_row(
                "SELECT concept_id FROM learner_states WHERE id='s2'",
                [],
                |r| r.get(0),
            )
            .ok();
        assert_eq!(state.as_deref(), Some("c2"));

        // And the constraint is now real.
        assert!(
            conn.execute(
                "INSERT INTO concepts (id,title,created_at,updated_at) VALUES ('c3','线性映射','n','n')",
                [],
            )
            .is_err(),
            "a duplicate title must be rejected after the migration"
        );
    }

    /// A duplicate material version with no parse output is pure redundancy: the
    /// migration drops it so the unique index can exist.
    #[test]
    fn unique_hash_migration_drops_unreferenced_duplicate_versions() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        apply_before(&conn, "0009_unique_titles_and_hashes");

        conn.execute(
            "INSERT INTO materials (id,title,material_type,created_at,updated_at)
             VALUES ('m1','线性代数','pdf','n','n')",
            [],
        )
        .unwrap();
        for (id, number) in [("v1", 1), ("v2", 2)] {
            conn.execute(
                "INSERT INTO material_versions
                    (id,material_id,version_number,original_path,file_name,file_size,sha256,created_at)
                 VALUES (?1,'m1',?2,'p/original.pdf','original.pdf',10,'samehash','n')",
                rusqlite::params![id, number],
            )
            .unwrap();
        }

        apply_migrations(&conn).expect("0009 should apply");

        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM material_versions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 1, "the redundant version row is removed");

        assert!(
            conn.execute(
                "INSERT INTO material_versions
                    (id,material_id,version_number,original_path,file_name,file_size,sha256,created_at)
                 VALUES ('v3','m1',3,'p/original.pdf','original.pdf',10,'samehash','n')",
                [],
            )
            .is_err(),
            "a duplicate content hash must be rejected after the migration"
        );
    }

    /// The one case the migration will not fix by itself: a duplicate version
    /// that already has parse output. Deleting it would throw away blocks and
    /// evidence, so the migration fails loudly instead — silently keeping two
    /// copies of the same content would be worse.
    #[test]
    fn unique_hash_migration_refuses_to_delete_parsed_duplicates() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        apply_before(&conn, "0009_unique_titles_and_hashes");

        conn.execute(
            "INSERT INTO materials (id,title,material_type,created_at,updated_at)
             VALUES ('m1','线性代数','pdf','n','n')",
            [],
        )
        .unwrap();
        for (id, number) in [("v1", 1), ("v2", 2)] {
            conn.execute(
                "INSERT INTO material_versions
                    (id,material_id,version_number,original_path,file_name,file_size,sha256,created_at)
                 VALUES (?1,'m1',?2,'p/original.pdf','original.pdf',10,'samehash','n')",
                rusqlite::params![id, number],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO processing_runs (id,material_version_id,parser_name,status)
             VALUES ('r2','v2','test','completed')",
            [],
        )
        .unwrap();

        let err = apply_migrations(&conn).expect_err("the index cannot be built");
        assert!(
            err.to_string().contains("0009"),
            "the failure must name the migration: {err}"
        );
        // Nothing was deleted on the way out.
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM material_versions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            left, 2,
            "a failed migration must not leave data half-cleaned"
        );
    }

    /// `score IS NULL` means "no evidence"; 0.0 means "evidence of weakness".
    #[test]
    fn ability_score_null_and_range_are_distinct() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        apply_migrations(&conn).unwrap();

        conn.execute(
            "INSERT INTO concepts (id,title,created_at,updated_at) VALUES ('c1','t','n','n')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO learner_states (id,concept_id,updated_at) VALUES ('s1','c1','n')",
            [],
        )
        .unwrap();

        // NULL = no evidence yet.
        conn.execute(
            "INSERT INTO learner_abilities (id,learner_state_id,ability) VALUES ('a1','s1','derive')",
            [],
        )
        .unwrap();
        // 0.0 = evidence that the ability is currently weak.
        conn.execute(
            "INSERT INTO learner_abilities (id,learner_state_id,ability,score) VALUES ('a2','s1','explain',0.0)",
            [],
        )
        .unwrap();

        // Out of range must be rejected by the CHECK constraint.
        assert!(
            conn.execute(
                "INSERT INTO learner_abilities (id,learner_state_id,ability,score) VALUES ('a3','s1','apply',1.5)",
                [],
            )
            .is_err(),
            "score > 1.0 should violate CHECK"
        );

        let none: Option<f64> = conn
            .query_row(
                "SELECT score FROM learner_abilities WHERE id='a1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(none, None);
    }

    /// A relation from a concept to itself must be rejected.
    #[test]
    fn knowledge_relation_rejects_self_loop() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        apply_migrations(&conn).unwrap();
        conn.execute(
            "INSERT INTO concepts (id,title,created_at,updated_at) VALUES ('c1','t','n','n')",
            [],
        )
        .unwrap();

        assert!(
            conn.execute(
                "INSERT INTO knowledge_relations (id,source_id,target_id,relation_type,created_at)
                 VALUES ('r1','c1','c1','prerequisite_of','n')",
                [],
            )
            .is_err(),
            "self relation should violate CHECK"
        );
    }
}
