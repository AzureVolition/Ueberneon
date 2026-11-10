//! Storage layer — SQLite + Markdown + filesystem.
//!
//! Authority rules (see `docs/refactor-plan.md`):
//! - Markdown is the authority for Wiki *body text*.
//! - SQLite is the authority for structure, learner state and indexes.
//! - Vector / full-text indexes are rebuildable derived data.

pub mod filesystem;
pub mod markdown;
pub mod sqlite;
pub mod store;

pub use store::Store;

/// Schema migrations, embedded at compile time.
pub const MIGRATIONS: &[(&str, &str)] = &[(
    "0001_init",
    include_str!("../../../migrations/0001_init.sql"),
)];

/// Apply all embedded migrations in order.
///
/// Every statement is idempotent (`CREATE TABLE IF NOT EXISTS`), so this is
/// safe to run on every startup. It only touches the Personal Knowledge OS
/// tables; legacy ueberneon tables are untouched.
pub fn apply_migrations(conn: &rusqlite::Connection) -> anyhow::Result<()> {
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    for (name, sql) in MIGRATIONS {
        conn.execute_batch(sql)
            .map_err(|e| anyhow::anyhow!("migration {name} failed: {e}"))?;
    }
    Ok(())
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
