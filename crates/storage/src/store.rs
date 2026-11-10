//! `Store` — the local data access layer.
//!
//! Design notes:
//!
//! * **Synchronous by design.** Local SQLite reads/writes are sub-millisecond;
//!   wrapping them in `async` would only force `rusqlite::Connection` (which is
//!   `Send` but not `Sync`) through `Send` future gymnastics for no benefit.
//!   The LLM/Agent layer stays async and calls into this store synchronously.
//! * **One `Mutex<Connection>`** — single-user local app, WAL mode. Contention
//!   is not a concern and correctness is much easier to reason about.
//! * **Markdown is authority for page body**, SQLite for structure. A page row
//!   stores the path; the bytes live on disk and are written atomically.

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow};
use rusqlite::{Connection, OptionalExtension, params};
use ueberneon_domain::{
    Ability, AbilityScore, Concept, EvidenceType, Id, KnowledgeRelation, KnowledgeRelationType,
    LearnerState, LearnerStatus, LearningEvidence, Timestamp, WikiPage,
};

use crate::filesystem::Workspace;
use crate::markdown;

fn now() -> Timestamp {
    chrono::Utc::now()
}

fn ts(t: Timestamp) -> String {
    t.to_rfc3339()
}

fn parse_ts(s: &str) -> Timestamp {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&chrono::Utc))
        .unwrap_or_else(|_| chrono::Utc::now())
}

fn new_id(prefix: &str) -> Id {
    format!("{prefix}-{}", uuid_v4())
}

/// Minimal RFC-4122 v4 generator (no extra dependency).
fn uuid_v4() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hex = String::with_capacity(32);
    for round in 0..2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        hasher.write_usize(round);
        hasher.write_u32(std::process::id());
        hex.push_str(&format!("{:016x}", hasher.finish()));
    }
    hex.truncate(32);
    format!(
        "{}-{}-4{}-a{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[13..16],
        &hex[17..20],
        &hex[20..32]
    )
}

/// Relation semantics: **`source` is a prerequisite of `target`**.
pub struct Store {
    conn: Mutex<Connection>,
    workspace: Workspace,
}

impl Store {
    pub fn open(workspace: Workspace) -> Result<Self> {
        let conn = workspace.open_db()?;
        Ok(Self {
            conn: Mutex::new(conn),
            workspace,
        })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = crate::sqlite::open_in_memory()?;
        let tmp = std::env::temp_dir().join(format!("ueberneon-store-{}", uuid_v4()));
        std::fs::create_dir_all(&tmp)?;
        Ok(Self {
            conn: Mutex::new(conn),
            workspace: Workspace::open(tmp)?,
        })
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// Generate an id with the given prefix. Public so callers can build
    /// paths (e.g. `materials/originals/<id>/`) *before* inserting a row.
    pub fn next_id(prefix: &str) -> String {
        new_id(prefix)
    }

    /// Run a closure against the connection. Used by callers that need a query
    /// this layer does not expose (tests, one-off admin queries).
    pub fn with_conn<R>(&self, f: impl FnOnce(&Connection) -> R) -> R {
        f(&self.conn())
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ── Concepts ───────────────────────────────────────────────────────────

    pub fn create_concept(
        &self,
        title: &str,
        description: Option<&str>,
        domain: Option<&str>,
    ) -> Result<Concept> {
        let title = title.trim();
        if title.is_empty() {
            return Err(anyhow!("concept title must not be empty"));
        }
        let concept = Concept {
            id: new_id("concept"),
            title: title.to_string(),
            description: description.map(|s| s.to_string()),
            domain: domain.map(|s| s.to_string()),
            created_at: now(),
            updated_at: now(),
        };
        self.conn().execute(
            "INSERT INTO concepts (id,title,description,domain,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                concept.id,
                concept.title,
                concept.description,
                concept.domain,
                ts(concept.created_at),
                ts(concept.updated_at),
            ],
        )?;
        Ok(concept)
    }

    pub fn get_concept(&self, id: &str) -> Result<Option<Concept>> {
        let conn = self.conn();
        let c = conn
            .query_row(
                "SELECT id,title,description,domain,created_at,updated_at FROM concepts WHERE id=?1",
                params![id],
                row_to_concept,
            )
            .optional()?;
        Ok(c)
    }

    pub fn find_concept_by_title(&self, title: &str) -> Result<Option<Concept>> {
        let conn = self.conn();
        let c = conn
            .query_row(
                "SELECT id,title,description,domain,created_at,updated_at
                 FROM concepts WHERE title = ?1 COLLATE NOCASE",
                params![title.trim()],
                row_to_concept,
            )
            .optional()?;
        Ok(c)
    }

    pub fn list_concepts(&self) -> Result<Vec<Concept>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,description,domain,created_at,updated_at
             FROM concepts ORDER BY title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map([], row_to_concept)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Substring search over title/description.
    ///
    /// Uses `LIKE` rather than FTS5: FTS5's `trigram` tokenizer needs a
    /// minimum query length and `unicode61` tokenizes CJK poorly, so `LIKE` is
    /// both simpler and *more correct* for Chinese at this data volume. FTS5 is
    /// reserved for `document_blocks`, where the text volume justifies it.
    pub fn search_concepts(&self, query: &str) -> Result<Vec<Concept>> {
        let q = query.trim();
        if q.is_empty() {
            return self.list_concepts();
        }
        let pattern = format!("%{}%", q.replace('%', "\\%").replace('_', "\\_"));
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,description,domain,created_at,updated_at
             FROM concepts
             WHERE title LIKE ?1 ESCAPE '\\' COLLATE NOCASE
                OR description LIKE ?1 ESCAPE '\\' COLLATE NOCASE
             ORDER BY title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![pattern], row_to_concept)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── Relations ──────────────────────────────────────────────────────────

    /// Add `source --prerequisite_of--> target` (source is a prerequisite).
    pub fn add_relation(
        &self,
        source_id: &str,
        target_id: &str,
        relation_type: KnowledgeRelationType,
        confidence: Option<f64>,
    ) -> Result<KnowledgeRelation> {
        if source_id == target_id {
            return Err(anyhow!("a relation cannot point a concept at itself"));
        }
        for id in [source_id, target_id] {
            if self.get_concept(id)?.is_none() {
                return Err(anyhow!("concept not found: {id}"));
            }
        }
        let rel = KnowledgeRelation {
            id: new_id("rel"),
            source_id: source_id.to_string(),
            target_id: target_id.to_string(),
            relation_type,
            confidence,
            created_at: now(),
        };
        self.conn().execute(
            "INSERT INTO knowledge_relations
                (id,source_id,target_id,relation_type,confidence,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                rel.id,
                rel.source_id,
                rel.target_id,
                relation_type_str(rel.relation_type),
                rel.confidence,
                ts(rel.created_at),
            ],
        )?;
        Ok(rel)
    }

    /// Direct prerequisites of `concept_id` (one hop).
    pub fn direct_prerequisites(&self, concept_id: &str) -> Result<Vec<Concept>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT c.id,c.title,c.description,c.domain,c.created_at,c.updated_at
             FROM knowledge_relations r
             JOIN concepts c ON c.id = r.source_id
             WHERE r.target_id = ?1 AND r.relation_type = 'prerequisite_of'
             ORDER BY c.title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![concept_id], row_to_concept)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Transitive prerequisites with depth, nearest first.
    ///
    /// `UNION` (not `UNION ALL`) plus a depth guard keeps this terminating even
    /// if the graph contains a cycle.
    pub fn transitive_prerequisites(
        &self,
        concept_id: &str,
        max_depth: i64,
    ) -> Result<Vec<(Concept, i64)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "WITH RECURSIVE pre(id, depth) AS (
                 SELECT source_id, 1
                 FROM knowledge_relations
                 WHERE target_id = ?1 AND relation_type = 'prerequisite_of'
                 UNION
                 SELECT r.source_id, pre.depth + 1
                 FROM knowledge_relations r
                 JOIN pre ON r.target_id = pre.id
                 WHERE r.relation_type = 'prerequisite_of' AND pre.depth < ?2
             )
             SELECT c.id,c.title,c.description,c.domain,c.created_at,c.updated_at,
                    MIN(pre.depth) AS d
             FROM pre JOIN concepts c ON c.id = pre.id
             GROUP BY c.id
             ORDER BY d, c.title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![concept_id, max_depth], |row| {
                Ok((row_to_concept(row)?, row.get::<_, i64>(6)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── Wiki pages ─────────────────────────────────────────────────────────

    /// Create a page row plus its Markdown file.
    ///
    /// The file is written first; if the DB insert fails the file is removed so
    /// we never leave a page row pointing at missing content.
    pub fn create_page(&self, title: &str, body: &str, page_type: &str) -> Result<WikiPage> {
        let title = title.trim();
        if title.is_empty() {
            return Err(anyhow!("page title must not be empty"));
        }
        let id = new_id("page");
        let rel_path = PathBuf::from("pages").join(format!("{id}.md"));
        let abs_path = self.workspace.knowledge_dir().join(&rel_path);

        let id_comment = format!("---\nid: {id}\ntitle: {title}\n---\n\n");
        markdown::write_page_atomic(&abs_path, &format!("{id_comment}{body}"))
            .context("failed to write page markdown")?;

        let page = WikiPage {
            id,
            title: title.to_string(),
            path: rel_path.to_string_lossy().to_string(),
            page_type: page_type.to_string(),
            status: "active".into(),
            version: 1,
            created_at: now(),
            updated_at: now(),
        };

        let insert = self.conn().execute(
            "INSERT INTO wiki_pages (id,title,path,page_type,status,version,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                page.id,
                page.title,
                page.path,
                page.page_type,
                page.status,
                page.version,
                ts(page.created_at),
                ts(page.updated_at),
            ],
        );
        if let Err(e) = insert {
            let _ = std::fs::remove_file(&abs_path);
            return Err(e.into());
        }
        Ok(page)
    }

    pub fn get_page(&self, id: &str) -> Result<Option<WikiPage>> {
        let conn = self.conn();
        let p = conn
            .query_row(
                "SELECT id,title,path,page_type,status,version,created_at,updated_at
                 FROM wiki_pages WHERE id=?1",
                params![id],
                row_to_page,
            )
            .optional()?;
        Ok(p)
    }

    pub fn list_pages(&self) -> Result<Vec<WikiPage>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,path,page_type,status,version,created_at,updated_at
             FROM wiki_pages WHERE status='active' ORDER BY title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map([], row_to_page)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn pages_for_concept(&self, concept_id: &str) -> Result<Vec<WikiPage>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT p.id,p.title,p.path,p.page_type,p.status,p.version,p.created_at,p.updated_at
             FROM wiki_pages p
             JOIN page_concepts pc ON pc.page_id = p.id
             WHERE pc.concept_id = ?1 AND p.status='active'
             ORDER BY p.title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![concept_id], row_to_page)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn link_page_concept(&self, page_id: &str, concept_id: &str, relation: &str) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO page_concepts (page_id,concept_id,relation_type)
             VALUES (?1,?2,?3)",
            params![page_id, concept_id, relation],
        )?;
        Ok(())
    }

    /// Read page body from disk (frontmatter stripped).
    pub fn page_body(&self, page: &WikiPage) -> Result<String> {
        let abs = self.workspace.knowledge_dir().join(&page.path);
        let raw = markdown::read_page(&abs)?;
        let (_, body) = markdown::split_frontmatter(&raw);
        Ok(body.trim_start_matches('\n').to_string())
    }

    /// Write page body, keeping frontmatter, and bump the version.
    pub fn save_page_body(&self, page: &WikiPage, body: &str) -> Result<i64> {
        let abs = self.workspace.knowledge_dir().join(&page.path);
        let front = format!("---\nid: {}\ntitle: {}\n---\n\n", page.id, page.title);
        markdown::write_page_atomic(&abs, &format!("{front}{body}"))?;

        let conn = self.conn();
        conn.execute(
            "UPDATE wiki_pages SET version = version + 1, updated_at = ?2 WHERE id = ?1",
            params![page.id, ts(now())],
        )?;
        let version: i64 = conn.query_row(
            "SELECT version FROM wiki_pages WHERE id=?1",
            params![page.id],
            |r| r.get(0),
        )?;
        Ok(version)
    }

    // ── Learner ────────────────────────────────────────────────────────────

    /// Create or fetch the learner state row for a concept.
    fn ensure_state(&self, concept_id: &str) -> Result<String> {
        let conn = self.conn();
        if let Some(id) = conn
            .query_row(
                "SELECT id FROM learner_states WHERE concept_id=?1",
                params![concept_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(id);
        }
        let id = new_id("state");
        conn.execute(
            "INSERT INTO learner_states (id,concept_id,status,confidence,updated_at)
             VALUES (?1,?2,'unknown',NULL,?3)",
            params![id, concept_id, ts(now())],
        )?;
        Ok(id)
    }

    pub fn get_learner_state(&self, concept_id: &str) -> Result<Option<LearnerState>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT id,concept_id,status,confidence,updated_at
                 FROM learner_states WHERE concept_id=?1",
                params![concept_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<f64>>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, concept_id, status, confidence, updated_at)) = row else {
            return Ok(None);
        };

        let mut stmt = conn.prepare(
            "SELECT ability, score FROM learner_abilities
             WHERE learner_state_id=?1 ORDER BY ability",
        )?;
        let abilities = stmt
            .query_map(params![id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<f64>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(Some(LearnerState {
            id,
            concept_id,
            status: status_from_str(&status),
            confidence,
            abilities: abilities
                .into_iter()
                .filter_map(|(a, score)| {
                    ability_from_str(&a).map(|ability| AbilityScore { ability, score })
                })
                .collect(),
            updated_at: parse_ts(&updated_at),
        }))
    }

    pub fn set_learner_status(
        &self,
        concept_id: &str,
        status: LearnerStatus,
        confidence: Option<f64>,
    ) -> Result<()> {
        let state_id = self.ensure_state(concept_id)?;
        self.conn().execute(
            "UPDATE learner_states SET status=?2, confidence=?3, updated_at=?4 WHERE id=?1",
            params![state_id, status_str(status), confidence, ts(now())],
        )?;
        Ok(())
    }

    /// Set one ability score. `None` means "no evidence" and is stored as NULL,
    /// which is deliberately distinct from `Some(0.0)`.
    pub fn set_ability(
        &self,
        concept_id: &str,
        ability: Ability,
        score: Option<f64>,
    ) -> Result<()> {
        if let Some(s) = score
            && !(0.0..=1.0).contains(&s)
        {
            return Err(anyhow!("ability score must be within 0..=1, got {s}"));
        }
        let state_id = self.ensure_state(concept_id)?;
        self.conn().execute(
            "INSERT INTO learner_abilities (id,learner_state_id,ability,score)
             VALUES (?1,?2,?3,?4)
             ON CONFLICT(learner_state_id, ability) DO UPDATE SET score = excluded.score",
            params![new_id("abil"), state_id, ability.as_str(), score],
        )?;
        Ok(())
    }

    pub fn add_evidence(
        &self,
        concept_id: &str,
        evidence_type: EvidenceType,
        content: &str,
        source_id: Option<&str>,
    ) -> Result<LearningEvidence> {
        let ev = LearningEvidence {
            id: new_id("ev"),
            concept_id: concept_id.to_string(),
            evidence_type,
            content: content.to_string(),
            source_id: source_id.map(|s| s.to_string()),
            created_at: now(),
        };
        self.conn().execute(
            "INSERT INTO learning_evidence (id,concept_id,evidence_type,content,source_id,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                ev.id,
                ev.concept_id,
                evidence_str(ev.evidence_type),
                ev.content,
                ev.source_id,
                ts(ev.created_at),
            ],
        )?;
        Ok(ev)
    }

    pub fn list_evidence(&self, concept_id: &str) -> Result<Vec<LearningEvidence>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,concept_id,evidence_type,content,source_id,created_at
             FROM learning_evidence WHERE concept_id=?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map(params![concept_id], |row| {
                Ok(LearningEvidence {
                    id: row.get(0)?,
                    concept_id: row.get(1)?,
                    evidence_type: evidence_from_str(&row.get::<_, String>(2)?),
                    content: row.get(3)?,
                    source_id: row.get(4)?,
                    created_at: parse_ts(&row.get::<_, String>(5)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

// ── Row mapping ────────────────────────────────────────────────────────────

fn row_to_concept(row: &rusqlite::Row<'_>) -> rusqlite::Result<Concept> {
    Ok(Concept {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        domain: row.get(3)?,
        created_at: parse_ts(&row.get::<_, String>(4)?),
        updated_at: parse_ts(&row.get::<_, String>(5)?),
    })
}

fn row_to_page(row: &rusqlite::Row<'_>) -> rusqlite::Result<WikiPage> {
    Ok(WikiPage {
        id: row.get(0)?,
        title: row.get(1)?,
        path: row.get(2)?,
        page_type: row.get(3)?,
        status: row.get(4)?,
        version: row.get(5)?,
        created_at: parse_ts(&row.get::<_, String>(6)?),
        updated_at: parse_ts(&row.get::<_, String>(7)?),
    })
}

// ── Enum <-> string ────────────────────────────────────────────────────────

fn relation_type_str(t: KnowledgeRelationType) -> &'static str {
    match t {
        KnowledgeRelationType::PrerequisiteOf => "prerequisite_of",
        KnowledgeRelationType::DerivedFrom => "derived_from",
        KnowledgeRelationType::RelatedTo => "related_to",
        KnowledgeRelationType::PartOf => "part_of",
        KnowledgeRelationType::Contradicts => "contradicts",
    }
}

fn status_str(s: LearnerStatus) -> &'static str {
    match s {
        LearnerStatus::Unknown => "unknown",
        LearnerStatus::Introduced => "introduced",
        LearnerStatus::Understanding => "understanding",
        LearnerStatus::Proficient => "proficient",
        LearnerStatus::Mastered => "mastered",
    }
}

fn status_from_str(s: &str) -> LearnerStatus {
    match s {
        "introduced" => LearnerStatus::Introduced,
        "understanding" => LearnerStatus::Understanding,
        "proficient" => LearnerStatus::Proficient,
        "mastered" => LearnerStatus::Mastered,
        _ => LearnerStatus::Unknown,
    }
}

fn ability_from_str(s: &str) -> Option<Ability> {
    Ability::ALL.into_iter().find(|a| a.as_str() == s)
}

fn evidence_str(t: EvidenceType) -> &'static str {
    match t {
        EvidenceType::Exercise => "exercise",
        EvidenceType::Explanation => "explanation",
        EvidenceType::Derivation => "derivation",
        EvidenceType::Conversation => "conversation",
        EvidenceType::UserConfirmation => "user_confirmation",
    }
}

fn evidence_from_str(s: &str) -> EvidenceType {
    match s {
        "explanation" => EvidenceType::Explanation,
        "derivation" => EvidenceType::Derivation,
        "conversation" => EvidenceType::Conversation,
        "user_confirmation" => EvidenceType::UserConfirmation,
        _ => EvidenceType::Exercise,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn concept_page_and_markdown_persist_on_disk() {
        let s = store();
        let c = s
            .create_concept("线性映射", Some("保持线性结构"), Some("math/linalg"))
            .unwrap();
        let page = s
            .create_page(
                "线性映射",
                "## Definition\n\n保持线性结构的映射。",
                "knowledge",
            )
            .unwrap();
        s.link_page_concept(&page.id, &c.id, "describes").unwrap();

        // The body is read back from the Markdown file, not from SQLite.
        assert_eq!(
            s.page_body(&page).unwrap().trim(),
            "## Definition\n\n保持线性结构的映射。"
        );

        // Saving bumps version and replaces the body.
        let v = s
            .save_page_body(&page, "## Definition\n\n更新后的定义。")
            .unwrap();
        assert_eq!(v, 2);
        let reloaded = s.get_page(&page.id).unwrap().unwrap();
        assert_eq!(reloaded.version, 2);
        assert!(s.page_body(&reloaded).unwrap().contains("更新后的定义"));

        // Frontmatter is preserved with a stable id.
        let abs = s.workspace().knowledge_dir().join(&page.path);
        let raw = crate::markdown::read_page(&abs).unwrap();
        assert!(raw.starts_with(&format!("---\nid: {}", page.id)));

        let pages = s.pages_for_concept(&c.id).unwrap();
        assert_eq!(pages.len(), 1);
    }

    #[test]
    fn prerequisites_resolve_transitively_and_survive_cycles() {
        let s = store();
        let set = s.create_concept("集合", None, None).unwrap();
        let vs = s.create_concept("向量空间", None, None).unwrap();
        let lt = s.create_concept("线性映射", None, None).unwrap();
        let ev = s.create_concept("特征值", None, None).unwrap();

        // 集合 → 向量空间 → 线性映射 → 特征值
        s.add_relation(&set.id, &vs.id, KnowledgeRelationType::PrerequisiteOf, None)
            .unwrap();
        s.add_relation(&vs.id, &lt.id, KnowledgeRelationType::PrerequisiteOf, None)
            .unwrap();
        s.add_relation(&lt.id, &ev.id, KnowledgeRelationType::PrerequisiteOf, None)
            .unwrap();

        let direct = s.direct_prerequisites(&ev.id).unwrap();
        assert_eq!(direct.len(), 1);
        assert_eq!(direct[0].title, "线性映射");

        let all = s.transitive_prerequisites(&ev.id, 10).unwrap();
        let titles: Vec<&str> = all.iter().map(|(c, _)| c.title.as_str()).collect();
        assert_eq!(titles, vec!["线性映射", "向量空间", "集合"]);
        assert_eq!(all[0].1, 1);
        assert_eq!(all[2].1, 3);

        // Depth limit stops the walk.
        let shallow = s.transitive_prerequisites(&ev.id, 1).unwrap();
        assert_eq!(shallow.len(), 1);

        // Introducing a cycle must not hang or duplicate.
        s.add_relation(&ev.id, &set.id, KnowledgeRelationType::PrerequisiteOf, None)
            .unwrap();
        let with_cycle = s.transitive_prerequisites(&ev.id, 20).unwrap();
        let mut ids: Vec<&str> = with_cycle.iter().map(|(c, _)| c.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), with_cycle.len(), "cycle produced duplicates");
    }

    #[test]
    fn self_relation_and_unknown_concept_are_rejected() {
        let s = store();
        let a = s.create_concept("A", None, None).unwrap();
        assert!(
            s.add_relation(&a.id, &a.id, KnowledgeRelationType::PrerequisiteOf, None)
                .is_err()
        );
        assert!(
            s.add_relation(&a.id, "nope", KnowledgeRelationType::PrerequisiteOf, None)
                .is_err()
        );
    }

    #[test]
    fn learner_null_ability_differs_from_zero() {
        let s = store();
        let c = s.create_concept("线性无关", None, None).unwrap();

        // No state yet.
        assert!(s.get_learner_state(&c.id).unwrap().is_none());

        s.set_learner_status(&c.id, LearnerStatus::Understanding, Some(0.6))
            .unwrap();
        s.set_ability(&c.id, Ability::Explain, Some(0.0)).unwrap(); // weak, with evidence
        s.set_ability(&c.id, Ability::Derive, None).unwrap(); // no evidence

        let st = s.get_learner_state(&c.id).unwrap().unwrap();
        assert_eq!(st.status, LearnerStatus::Understanding);
        assert_eq!(st.confidence, Some(0.6));

        let explain = st
            .abilities
            .iter()
            .find(|a| a.ability == Ability::Explain)
            .unwrap();
        assert_eq!(explain.score, Some(0.0));
        let derive = st
            .abilities
            .iter()
            .find(|a| a.ability == Ability::Derive)
            .unwrap();
        assert_eq!(derive.score, None, "no evidence must be NULL, not 0");

        // Out-of-range scores are rejected.
        assert!(s.set_ability(&c.id, Ability::Apply, Some(1.5)).is_err());
    }

    #[test]
    fn evidence_is_append_only_history() {
        let s = store();
        let c = s.create_concept("矩阵乘法", None, None).unwrap();
        s.add_evidence(&c.id, EvidenceType::Derivation, "独立完成推导", None)
            .unwrap();
        s.add_evidence(&c.id, EvidenceType::Exercise, "练习 3.2 正确", None)
            .unwrap();
        let ev = s.list_evidence(&c.id).unwrap();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].evidence_type, EvidenceType::Exercise);
    }

    #[test]
    fn search_finds_cjk_substrings() {
        let s = store();
        s.create_concept("线性映射", None, None).unwrap();
        s.create_concept("线性无关", None, None).unwrap();
        s.create_concept("向量空间", None, None).unwrap();

        let hits = s.search_concepts("线性").unwrap();
        assert_eq!(hits.len(), 2);

        // A shorter-than-trigram query still works (this is why we use LIKE).
        let hits = s.search_concepts("空间").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "向量空间");

        // LIKE wildcards in the query are escaped, not interpreted.
        assert!(s.search_concepts("%").unwrap().is_empty());
    }
}

// ── Material ───────────────────────────────────────────────────────────────

use ueberneon_domain::{Material, MaterialBlock, MaterialVersion, ProcessingStatus};

impl Store {
    /// Absolute path of a material's original file.
    pub fn original_path(&self, version: &MaterialVersion) -> PathBuf {
        self.workspace.root().join(&version.original_path)
    }

    /// Find an already-imported file by content hash (dedupe across renames).
    pub fn find_version_by_sha256(
        &self,
        sha256: &str,
    ) -> Result<Option<(Material, MaterialVersion)>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT m.id,m.title,m.material_type,m.created_at,m.updated_at,
                        v.id,v.material_id,v.version_number,v.original_path,v.file_name,
                        v.mime_type,v.file_size,v.sha256,v.created_at
                 FROM material_versions v
                 JOIN materials m ON m.id = v.material_id
                 WHERE v.sha256 = ?1
                 ORDER BY v.version_number DESC
                 LIMIT 1",
                params![sha256],
                |row| {
                    Ok((
                        Material {
                            id: row.get(0)?,
                            title: row.get(1)?,
                            material_type: row.get(2)?,
                            created_at: parse_ts(&row.get::<_, String>(3)?),
                            updated_at: parse_ts(&row.get::<_, String>(4)?),
                        },
                        MaterialVersion {
                            id: row.get(5)?,
                            material_id: row.get(6)?,
                            version_number: row.get(7)?,
                            original_path: row.get(8)?,
                            file_name: row.get(9)?,
                            mime_type: row.get(10)?,
                            file_size: row.get(11)?,
                            sha256: row.get(12)?,
                            created_at: parse_ts(&row.get::<_, String>(13)?),
                        },
                    ))
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Create a material and its first version row.
    ///
    /// `id` is supplied by the caller because the original file is stored under
    /// `materials/originals/<id>/`, which must be known *before* the row exists.
    /// Generating a second id here would silently separate the directory from
    /// the row.
    pub fn create_material(
        &self,
        id: &str,
        title: &str,
        material_type: &str,
        version: MaterialVersionInput<'_>,
    ) -> Result<(Material, MaterialVersion)> {
        let material = Material {
            id: id.to_string(),
            title: title.to_string(),
            material_type: material_type.to_string(),
            created_at: now(),
            updated_at: now(),
        };
        let version = MaterialVersion {
            id: new_id("mver"),
            material_id: material.id.clone(),
            version_number: 1,
            original_path: version.original_path.to_string(),
            file_name: version.file_name.to_string(),
            mime_type: version.mime_type.map(|s| s.to_string()),
            file_size: version.file_size,
            sha256: version.sha256.to_string(),
            created_at: now(),
        };

        let conn = self.conn();
        conn.execute(
            "INSERT INTO materials (id,title,material_type,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5)",
            params![
                material.id,
                material.title,
                material.material_type,
                ts(material.created_at),
                ts(material.updated_at),
            ],
        )?;
        conn.execute(
            "INSERT INTO material_versions
                (id,material_id,version_number,original_path,file_name,mime_type,file_size,sha256,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                version.id,
                version.material_id,
                version.version_number,
                version.original_path,
                version.file_name,
                version.mime_type,
                version.file_size,
                version.sha256,
                ts(version.created_at),
            ],
        )?;
        Ok((material, version))
    }

    pub fn list_materials(&self) -> Result<Vec<(Material, u32, i64)>> {
        // (material, page count, block count) so the UI can show what was parsed.
        // The connection guard must be dropped before the per-material page
        // count: `std::sync::Mutex` is not reentrant, and re-locking from the
        // same thread would deadlock.
        let rows = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT m.id,m.title,m.material_type,m.created_at,m.updated_at,
                        (SELECT COUNT(*) FROM document_blocks b
                           JOIN processing_runs r ON r.id = b.processing_run_id
                           JOIN material_versions v2 ON v2.id = r.material_version_id
                          WHERE v2.material_id = m.id) AS blocks
                 FROM materials m
                 ORDER BY m.created_at DESC",
            )?;
            stmt.query_map([], |row| {
                let material = Material {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    material_type: row.get(2)?,
                    created_at: parse_ts(&row.get::<_, String>(3)?),
                    updated_at: parse_ts(&row.get::<_, String>(4)?),
                };
                let blocks: i64 = row.get(5)?;
                Ok((material, blocks))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut out = Vec::with_capacity(rows.len());
        for (material, blocks) in rows {
            let pages = self.page_count_inner(&material.id)?;
            out.push((material, pages, blocks));
        }
        Ok(out)
    }

    /// Page count derived from the parsed page blocks (no stored counter, so it
    /// can never drift from the actual parse output).
    fn page_count_inner(&self, material_id: &str) -> Result<u32> {
        let conn = self.conn();
        let max_page: Option<i64> = conn
            .query_row(
                "SELECT MAX(CAST(json_extract(b.locator_json, '$.page') AS INTEGER))
                 FROM document_blocks b
                 JOIN processing_runs r ON r.id = b.processing_run_id
                 JOIN material_versions v ON v.id = r.material_version_id
                 WHERE v.material_id = ?1",
                params![material_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(max_page.map(|p| p as u32).unwrap_or(0))
    }

    pub fn page_count(&self, material_id: &str) -> Result<u32> {
        self.page_count_inner(material_id)
    }

    /// Latest original file for a material.
    pub fn latest_version(&self, material_id: &str) -> Result<Option<MaterialVersion>> {
        let conn = self.conn();
        let v = conn
            .query_row(
                "SELECT id,material_id,version_number,original_path,file_name,
                        mime_type,file_size,sha256,created_at
                 FROM material_versions WHERE material_id = ?1
                 ORDER BY version_number DESC LIMIT 1",
                params![material_id],
                |row| {
                    Ok(MaterialVersion {
                        id: row.get(0)?,
                        material_id: row.get(1)?,
                        version_number: row.get(2)?,
                        original_path: row.get(3)?,
                        file_name: row.get(4)?,
                        mime_type: row.get(5)?,
                        file_size: row.get(6)?,
                        sha256: row.get(7)?,
                        created_at: parse_ts(&row.get::<_, String>(8)?),
                    })
                },
            )
            .optional()?;
        Ok(v)
    }

    pub fn start_processing_run(
        &self,
        material_version_id: &str,
        parser_name: &str,
        parser_version: Option<&str>,
    ) -> Result<String> {
        let id = new_id("run");
        self.conn().execute(
            "INSERT INTO processing_runs
                (id,material_version_id,parser_name,parser_version,status,started_at)
             VALUES (?1,?2,?3,?4,'running',?5)",
            params![
                id,
                material_version_id,
                parser_name,
                parser_version,
                ts(now())
            ],
        )?;
        Ok(id)
    }

    pub fn finish_processing_run(
        &self,
        run_id: &str,
        status: ProcessingStatus,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE processing_runs SET status=?2, error_message=?3, completed_at=?4 WHERE id=?1",
            params![run_id, status.as_str(), error, ts(now())],
        )?;
        Ok(())
    }

    pub fn add_block(
        &self,
        processing_run_id: &str,
        block_type: &str,
        content: Option<&str>,
        locator_json: &str,
        block_order: i64,
    ) -> Result<MaterialBlock> {
        let block = MaterialBlock {
            id: new_id("block"),
            processing_run_id: processing_run_id.to_string(),
            block_type: block_type.to_string(),
            content: content.map(|s| s.to_string()),
            locator_json: locator_json.to_string(),
            block_order,
        };
        self.conn().execute(
            "INSERT INTO document_blocks
                (id,processing_run_id,section_id,parent_id,block_type,content,locator_json,block_order)
             VALUES (?1,?2,NULL,NULL,?3,?4,?5,?6)",
            params![
                block.id,
                block.processing_run_id,
                block.block_type,
                block.content,
                block.locator_json,
                block.block_order,
            ],
        )?;
        Ok(block)
    }

    /// Blocks of a material ordered by their position in the original document.
    pub fn list_blocks(&self, material_id: &str) -> Result<Vec<MaterialBlock>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT b.id,b.processing_run_id,b.block_type,b.content,b.locator_json,b.block_order
             FROM document_blocks b
             JOIN processing_runs r ON r.id = b.processing_run_id
             JOIN material_versions v ON v.id = r.material_version_id
             WHERE v.material_id = ?1
             ORDER BY b.block_order",
        )?;
        let rows = stmt
            .query_map(params![material_id], |row| {
                Ok(MaterialBlock {
                    id: row.get(0)?,
                    processing_run_id: row.get(1)?,
                    block_type: row.get(2)?,
                    content: row.get(3)?,
                    locator_json: row.get(4)?,
                    block_order: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Substring search over parsed block text (CJK-safe; see `search_concepts`).
    pub fn search_blocks(&self, query: &str) -> Result<Vec<MaterialBlock>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!("%{}%", q.replace('%', "\\%").replace('_', "\\_"));
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,processing_run_id,block_type,content,locator_json,block_order
             FROM document_blocks
             WHERE content LIKE ?1 ESCAPE '\\' COLLATE NOCASE
             ORDER BY block_order",
        )?;
        let rows = stmt
            .query_map(params![pattern], |row| {
                Ok(MaterialBlock {
                    id: row.get(0)?,
                    processing_run_id: row.get(1)?,
                    block_type: row.get(2)?,
                    content: row.get(3)?,
                    locator_json: row.get(4)?,
                    block_order: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// Input for creating the first version of a material.
pub struct MaterialVersionInput<'a> {
    pub original_path: &'a str,
    pub file_name: &'a str,
    pub mime_type: Option<&'a str>,
    pub file_size: i64,
    pub sha256: &'a str,
}
