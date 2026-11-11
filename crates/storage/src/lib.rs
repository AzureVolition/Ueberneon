//! Storage layer — SQLite + Markdown + filesystem.
//!
//! Authority rules (see `docs/refactor-plan.md`):
//! - Markdown is the authority for Wiki *body text*.
//! - SQLite is the authority for structure, learner state and indexes.
//! - Vector / full-text indexes are rebuildable derived data.

pub mod filesystem;
pub mod learning;
pub mod markdown;
pub mod sqlite;
pub mod store;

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
            "knowledge_relations",
            "learner_states",
            "learner_abilities",
            "learning_evidence",
            "materials",
            "material_versions",
            "processing_runs",
            "document_sections",
            "document_blocks",
            "knowledge_candidates",
            "candidate_relations",
            "candidate_evidence",
            "analysis_jobs",
            "analysis_profiles",
            "change_proposals",
            "audit_logs",
        ] {
            assert!(
                tables.iter().any(|t| t == expected),
                "missing table: {expected}"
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
        for expected in [
            "idx_concepts_title",
            "idx_material_versions_sha256",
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
