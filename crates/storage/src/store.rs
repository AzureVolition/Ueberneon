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
    Ability, AbilityScore, CandidateStatus, CandidateType, Concept, ConceptStatus, EvidenceType,
    Id, KnowledgeCandidate, KnowledgeRelation, KnowledgeRelationType, LearnerState, LearnerStatus,
    LearningEvidence, MaterialFolder, MaterialProgress, ProposalStatus, RelationStatus, Timestamp,
    WikiPage,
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

fn row_to_progress(row: &rusqlite::Row<'_>) -> rusqlite::Result<MaterialProgress> {
    Ok(MaterialProgress {
        material_id: row.get(0)?,
        page_index: row.get::<_, i64>(1)? as u32,
        scale: row.get::<_, f64>(2)? as f32,
        scroll_offset: row.get::<_, f64>(3)? as f32,
        updated_at: parse_ts(&row.get::<_, String>(4)?),
    })
}

/// 分组必须存在。外键会把"父分组不存在"报成一条难读的约束错误，这里给人话。
fn require_folder(conn: &Connection, id: &str) -> Result<()> {
    let exists: bool = conn
        .query_row(
            "SELECT 1 FROM material_folders WHERE id = ?1",
            params![id],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);
    if !exists {
        return Err(anyhow!("分组不存在: {id}"));
    }
    Ok(())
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

/// Escape a user query for `LIKE ... ESCAPE '\'` and wrap it in `%…%`.
///
/// Backslash **must be escaped first**: it is the escape character itself, so a
/// query like `a\b` would otherwise be read as "escaped b" and match `ab`.
fn like_pattern(query: &str) -> String {
    let escaped = query
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// Title lookup shared by `find_concept_by_title` and `find_or_create_concept`,
/// so the two can never disagree about what "already exists" means.
///
/// Exact title wins over an alias match (`ORDER BY`), because an alias hit is a
/// guess and an exact title is not.
const FIND_CONCEPT_BY_TITLE_SQL: &str = "\
SELECT id,title,description,domain,aliases,status,created_at,updated_at
 FROM concepts
 WHERE title = ?1 COLLATE NOCASE
    OR aliases LIKE ?2 ESCAPE '\\' COLLATE NOCASE
 ORDER BY (title = ?1 COLLATE NOCASE) DESC
 LIMIT 1";

thread_local! {
    /// True while this thread holds a `Store` connection guard.
    static HOLDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// RAII wrapper that clears the reentrancy flag on drop.
pub(crate) struct ConnGuard<'a> {
    guard: std::sync::MutexGuard<'a, Connection>,
}

impl std::ops::Deref for ConnGuard<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.guard
    }
}

impl Drop for ConnGuard<'_> {
    fn drop(&mut self) {
        HOLDING.with(|flag| flag.set(false));
    }
}

/// Relation semantics: **`source` is a prerequisite of `target`**.
pub struct Store {
    conn: Mutex<Connection>,
    workspace: Workspace,
    /// Set only by [`Store::open_in_memory`]: the throwaway directory to remove
    /// when the store goes away. `None` for real workspaces — dropping a `Store`
    /// must never delete a user's knowledge base.
    scratch_root: Option<PathBuf>,
}

impl Drop for Store {
    fn drop(&mut self) {
        if let Some(dir) = self.scratch_root.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl Store {
    pub fn open(workspace: Workspace) -> Result<Self> {
        let conn = workspace.open_db()?;
        Ok(Self {
            conn: Mutex::new(conn),
            workspace,
            scratch_root: None,
        })
    }

    /// An in-memory database with a throwaway workspace on disk.
    ///
    /// The directory is removed by `Drop`: Markdown pages are files, so the
    /// workspace cannot be purely in memory, and leaving one temp directory
    /// behind per store added up fast across a test run.
    pub fn open_in_memory() -> Result<Self> {
        let conn = crate::sqlite::open_in_memory()?;
        let tmp = std::env::temp_dir().join(format!("ueberneon-store-{}", uuid_v4()));
        std::fs::create_dir_all(&tmp)?;
        Ok(Self {
            conn: Mutex::new(conn),
            workspace: Workspace::open(&tmp)?,
            scratch_root: Some(tmp),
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

    /// Acquire the connection guard.
    ///
    /// `std::sync::Mutex` is **not reentrant**: locking twice on the same thread
    /// blocks forever with no output. That cost real debugging time twice here
    /// (`list_materials`, `proposed_relations`), so reentrancy is detected with a
    /// thread-local flag and turned into an immediate, actionable panic.
    ///
    /// Cross-thread **contention is normal and must block**: the Agent scan runs
    /// on a background thread while the UI thread reads, both through the same
    /// `Arc<Store>`. (An earlier `try_lock` version wrongly panicked on that.)
    pub(crate) fn conn(&self) -> ConnGuard<'_> {
        let reentrant = HOLDING.with(|flag| flag.get());
        assert!(
            !reentrant,
            "reentrant Store lock: a method locked the connection while already \
             holding it on the same thread. Scope the inner block (or drop the \
             guard) before calling a lock-taking method."
        );
        let guard = self
            .conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        HOLDING.with(|flag| flag.set(true));
        ConnGuard { guard }
    }

    // ── Concepts ───────────────────────────────────────────────────────────

    /// Convenience: a **provisional** concept with no aliases (A1：没有依据不能是正式)。
    pub fn create_concept(
        &self,
        title: &str,
        description: Option<&str>,
        domain: Option<&str>,
    ) -> Result<Concept> {
        // 没有依据的新概念只能是暂定；转正式要人工做，且要 ≥1 条依据（0011 + 闸门）。
        self.create_concept_full(title, description, domain, &[], ConceptStatus::Provisional)
    }

    pub fn create_concept_full(
        &self,
        title: &str,
        description: Option<&str>,
        domain: Option<&str>,
        aliases: &[String],
        status: ConceptStatus,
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
            aliases: aliases.to_vec(),
            status,
            created_at: now(),
            updated_at: now(),
        };
        self.conn().execute(
            "INSERT INTO concepts (id,title,description,domain,aliases,status,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                concept.id,
                concept.title,
                concept.description,
                concept.domain,
                aliases_json(&concept.aliases),
                concept.status.as_str(),
                ts(concept.created_at),
                ts(concept.updated_at),
            ],
        )?;
        Ok(concept)
    }

    /// The concept with this title, or a newly created one — atomically.
    ///
    /// `find_concept_by_title` followed by `create_concept` is a read-modify-write
    /// across two lock acquisitions, so two callers can both miss and both
    /// insert. `concepts.title` has no UNIQUE index (existing databases may
    /// already hold duplicates, and title uniqueness would not cover aliases
    /// anyway — see migration 0008), so the transaction is what stops the
    /// duplicate: the loser fails with a busy/write error instead of silently
    /// inventing a second "线性映射".
    pub fn find_or_create_concept(&self, title: &str) -> Result<Concept> {
        let title = title.trim();
        if title.is_empty() {
            return Err(anyhow!("concept title must not be empty"));
        }
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        if let Some(existing) = tx
            .query_row(
                FIND_CONCEPT_BY_TITLE_SQL,
                params![title, like_pattern(title)],
                row_to_concept,
            )
            .optional()?
        {
            // No writes happened; dropping the transaction rolls it back.
            return Ok(existing);
        }

        let concept = Concept {
            id: new_id("concept"),
            title: title.to_string(),
            description: None,
            domain: None,
            aliases: Vec::new(),
            // 与 `create_concept` 一致：没有依据的新概念只能是暂定。
            status: ConceptStatus::Provisional,
            created_at: now(),
            updated_at: now(),
        };
        tx.execute(
            "INSERT INTO concepts (id,title,description,domain,aliases,status,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                concept.id,
                concept.title,
                concept.description,
                concept.domain,
                aliases_json(&concept.aliases),
                concept.status.as_str(),
                ts(concept.created_at),
                ts(concept.updated_at),
            ],
        )?;
        tx.commit()?;
        Ok(concept)
    }

    /// Replace a concept's alias list.
    pub fn set_concept_aliases(&self, concept_id: &str, aliases: &[String]) -> Result<()> {
        self.conn().execute(
            "UPDATE concepts SET aliases = ?2, updated_at = ?3 WHERE id = ?1",
            params![concept_id, aliases_json(aliases), ts(now())],
        )?;
        Ok(())
    }

    /// 给概念挂一条依据。依据必须指向真实的段落块（外键会拒绝伪造的 id）。
    pub fn add_concept_evidence(&self, concept_id: &str, block_id: &str) -> Result<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO concept_evidence (concept_id, block_id, created_at)
             VALUES (?1, ?2, ?3)",
            params![concept_id, block_id, ts(now())],
        )?;
        Ok(())
    }

    /// 把某候选的依据复制到概念上（晋升时用）。重复调用是幂等的。
    pub fn copy_candidate_evidence(&self, candidate_id: &str, concept_id: &str) -> Result<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO concept_evidence (concept_id, block_id, created_at)
             SELECT ?1, block_id, ?2 FROM candidate_evidence WHERE candidate_id = ?3",
            params![concept_id, ts(now()), candidate_id],
        )?;
        Ok(())
    }

    /// 概念的依据列表，连带材料标题、页码与原文片段（界面直接用）。
    pub fn concept_evidence(&self, concept_id: &str) -> Result<Vec<ConceptEvidenceRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT e.block_id, m.id, m.title,
                    CAST(json_extract(b.locator_json, '$.page') AS INTEGER),
                    b.content
               FROM concept_evidence e
               JOIN document_blocks b   ON b.id = e.block_id
               JOIN processing_runs r   ON r.id = b.processing_run_id
               JOIN material_versions v ON v.id = r.material_version_id
               JOIN materials m         ON m.id = v.material_id
              WHERE e.concept_id = ?1
              ORDER BY e.created_at",
        )?;
        let rows = stmt.query_map([concept_id], |row| {
            Ok(ConceptEvidenceRow {
                block_id: row.get(0)?,
                material_id: row.get(1)?,
                material_title: row.get(2)?,
                page: row.get::<_, Option<i64>>(3)?.map(|p| p as u32),
                content: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 每个概念有几条依据（列表页一次问完，避免逐行查询）。
    pub fn concept_evidence_counts(&self) -> Result<std::collections::HashMap<String, usize>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT concept_id, COUNT(*) FROM concept_evidence GROUP BY concept_id")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
        })?;
        let mut out = std::collections::HashMap::new();
        for row in rows {
            let (id, n) = row?;
            out.insert(id, n);
        }
        Ok(out)
    }

    /// 转正式：**先数依据再改状态**，两件事在同一个事务里。
    ///
    /// 这是人工动作（`KnowledgeService` 的文档里会写明），Agent 不得调用。
    pub fn promote_concept_if_evidenced(&self, concept_id: &str) -> Result<()> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM concept_evidence WHERE concept_id = ?1",
            [concept_id],
            |row| row.get(0),
        )?;
        if count == 0 {
            return Err(anyhow!("概念「{concept_id}」还没有依据，不能转正式"));
        }
        let changed = tx.execute(
            "UPDATE concepts SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![concept_id, ConceptStatus::Active.as_str(), ts(now())],
        )?;
        if changed == 0 {
            return Err(anyhow!("概念不存在: {concept_id}"));
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_concept_status(&self, concept_id: &str, status: ConceptStatus) -> Result<()> {
        self.conn().execute(
            "UPDATE concepts SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![concept_id, status.as_str(), ts(now())],
        )?;
        Ok(())
    }

    pub fn get_concept(&self, id: &str) -> Result<Option<Concept>> {
        let conn = self.conn();
        let c = conn
            .query_row(
                "SELECT id,title,description,domain,aliases,status,created_at,updated_at FROM concepts WHERE id=?1",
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
                FIND_CONCEPT_BY_TITLE_SQL,
                params![title.trim(), like_pattern(title.trim())],
                row_to_concept,
            )
            .optional()?;
        Ok(c)
    }

    pub fn list_concepts(&self) -> Result<Vec<Concept>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,description,domain,aliases,status,created_at,updated_at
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
        let pattern = like_pattern(q);
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,description,domain,aliases,status,created_at,updated_at
             FROM concepts
             WHERE title LIKE ?1 ESCAPE '\\' COLLATE NOCASE
                OR description LIKE ?1 ESCAPE '\\' COLLATE NOCASE
                OR aliases LIKE ?1 ESCAPE '\\' COLLATE NOCASE
             ORDER BY title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![pattern], row_to_concept)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── Relations ──────────────────────────────────────────────────────────

    /// Convenience: an accepted relation with no recorded evidence.
    pub fn add_relation(
        &self,
        source_id: &str,
        target_id: &str,
        relation_type: KnowledgeRelationType,
    ) -> Result<KnowledgeRelation> {
        self.add_relation_full(
            source_id,
            target_id,
            relation_type,
            None,
            RelationStatus::Accepted,
            &[],
        )
    }

    /// Add a relation. `status` decides whether it is part of the curated
    /// graph: only `Accepted` relations are traversed by prerequisite queries.
    pub fn add_relation_full(
        &self,
        source_id: &str,
        target_id: &str,
        relation_type: KnowledgeRelationType,
        confidence: Option<f64>,
        status: RelationStatus,
        evidence_ids: &[String],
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
            evidence_ids: evidence_ids.to_vec(),
            status,
            created_at: now(),
        };

        {
            let conn = self.conn();
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO knowledge_relations
                    (id,source_id,target_id,relation_type,confidence,status,created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    rel.id,
                    rel.source_id,
                    rel.target_id,
                    rel.relation_type.as_str(),
                    rel.confidence,
                    rel.status.as_str(),
                    ts(rel.created_at),
                ],
            )?;
            for block_id in evidence_ids {
                tx.execute(
                    "INSERT OR IGNORE INTO knowledge_relation_evidence
                        (relation_id,block_id,created_at)
                     VALUES (?1,?2,?3)",
                    params![rel.id, block_id, ts(rel.created_at)],
                )?;
            }
            tx.commit()?;
        }
        Ok(rel)
    }

    /// Accept / reject a proposed relation. Accepting is what makes it traversable.
    pub fn set_relation_status(&self, relation_id: &str, status: RelationStatus) -> Result<()> {
        self.conn().execute(
            "UPDATE knowledge_relations SET status = ?2 WHERE id = ?1",
            params![relation_id, status.as_str()],
        )?;
        Ok(())
    }

    /// Relations still awaiting review, newest first.
    pub fn proposed_relations(&self) -> Result<Vec<KnowledgeRelation>> {
        // The guard must be gone before the evidence lookups below, or the
        // second `self.conn()` re-locks and deadlocks.
        let rows = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT id,source_id,target_id,relation_type,confidence,status,created_at
                 FROM knowledge_relations WHERE status = 'proposed'
                 ORDER BY created_at DESC",
            )?;
            stmt.query_map([], |row| {
                Ok(KnowledgeRelation {
                    id: row.get(0)?,
                    source_id: row.get(1)?,
                    target_id: row.get(2)?,
                    relation_type: KnowledgeRelationType::from_str_lossy(&row.get::<_, String>(3)?),
                    confidence: row.get(4)?,
                    evidence_ids: Vec::new(),
                    status: RelationStatus::from_str_lossy(&row.get::<_, String>(5)?),
                    created_at: parse_ts(&row.get::<_, String>(6)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut out = Vec::with_capacity(rows.len());
        for mut rel in rows {
            rel.evidence_ids = self.relation_evidence(&rel.id)?;
            out.push(rel);
        }
        Ok(out)
    }

    pub fn relation_evidence(&self, relation_id: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT block_id FROM knowledge_relation_evidence WHERE relation_id = ?1")?;
        let rows = stmt
            .query_map(params![relation_id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Direct prerequisites of `concept_id` (one hop).
    pub fn direct_prerequisites(&self, concept_id: &str) -> Result<Vec<Concept>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT c.id,c.title,c.description,c.domain,c.aliases,c.status,c.created_at,c.updated_at
             FROM knowledge_relations r
             JOIN concepts c ON c.id = r.source_id
             WHERE r.target_id = ?1
               AND r.relation_type = 'prerequisite_of'
               AND r.status = 'accepted'
             ORDER BY c.title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![concept_id], row_to_concept)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Concepts that directly depend on this one (reverse prerequisite edges).
    ///
    /// Same status rule as forward traversal: only `accepted` edges count, so a
    /// proposed edge cannot make a concept look like it is already a basis for
    /// something else.
    pub fn direct_dependents(&self, concept_id: &str) -> Result<Vec<Concept>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT c.id,c.title,c.description,c.domain,c.aliases,c.status,c.created_at,c.updated_at
             FROM knowledge_relations r
             JOIN concepts c ON c.id = r.target_id
             WHERE r.source_id = ?1
               AND r.relation_type = 'prerequisite_of'
               AND r.status = 'accepted'
             ORDER BY c.title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![concept_id], row_to_concept)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Source pages attached to this concept's accepted prerequisite edges.
    ///
    /// Returns `(material_id, material_title, page)`, de-duplicated. An empty
    /// list means provenance was never recorded — it must not be rendered as
    /// "no sources exist".
    pub fn prerequisite_sources(&self, concept_id: &str) -> Result<Vec<(Id, String, u32)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT v.material_id, m.title,
                    CAST(json_extract(b.locator_json,'$.page') AS INTEGER)
             FROM knowledge_relations r
             JOIN knowledge_relation_evidence e ON e.relation_id = r.id
             JOIN document_blocks b ON b.id = e.block_id
             JOIN processing_runs p ON p.id = b.processing_run_id
             JOIN material_versions v ON v.id = p.material_version_id
             JOIN materials m ON m.id = v.material_id
             WHERE r.target_id = ?1
               AND r.relation_type = 'prerequisite_of'
               AND r.status = 'accepted'
               AND json_extract(b.locator_json,'$.page') IS NOT NULL
             GROUP BY 1, 2, 3
             ORDER BY m.title COLLATE NOCASE, 3",
        )?;
        let rows = stmt
            .query_map(params![concept_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|(id, title, page)| (id, title, page.max(0) as u32))
            .collect())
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
                   AND status = 'accepted'
                 UNION
                 SELECT r.source_id, pre.depth + 1
                 FROM knowledge_relations r
                 JOIN pre ON r.target_id = pre.id
                 WHERE r.relation_type = 'prerequisite_of'
                   AND r.status = 'accepted'
                   AND pre.depth < ?2
             )
             SELECT c.id,c.title,c.description,c.domain,c.aliases,c.status,c.created_at,c.updated_at,
                    MIN(pre.depth) AS d
             FROM pre JOIN concepts c ON c.id = pre.id
             GROUP BY c.id
             ORDER BY d, c.title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![concept_id, max_depth], |row| {
                Ok((row_to_concept(row)?, row.get::<_, i64>(8)?))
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

    /// Remove Markdown files under `knowledge/pages/` that have no matching
    /// `wiki_pages` row.
    ///
    /// This is the reconciliation half of the atomic write: a crash between
    /// "file written" and "DB transaction committed" leaves an orphan file,
    /// which is harmless but should not accumulate. Safe to run at startup.
    pub fn sweep_orphan_pages(&self) -> Result<usize> {
        let pages_dir = self.workspace.knowledge_dir().join("pages");
        if !pages_dir.is_dir() {
            return Ok(0);
        }
        let conn = self.conn();
        let mut removed = 0usize;
        for entry in std::fs::read_dir(&pages_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let exists: bool = conn
                .query_row(
                    "SELECT 1 FROM wiki_pages WHERE id = ?1 LIMIT 1",
                    params![id],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if !exists {
                std::fs::remove_file(&path)?;
                removed += 1;
            }
        }
        Ok(removed)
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

    /// Record a piece of learning evidence.
    ///
    /// Evidence is append-only history: recording new evidence never edits or
    /// deletes older evidence, and the learner state is a *derived* estimate.
    pub fn add_evidence_full(&self, input: NewEvidence<'_>) -> Result<LearningEvidence> {
        let ev = LearningEvidence {
            id: new_id("ev"),
            concept_id: input.concept_id.to_string(),
            evidence_type: input.evidence_type,
            content: input.content.to_string(),
            source_id: input.source_id.map(|s| s.to_string()),
            ability: input.ability,
            score: input.score,
            confidence: input.confidence,
            source_material_id: input.source_material_id.map(|s| s.to_string()),
            source_block_id: input.source_block_id.map(|s| s.to_string()),
            created_at: now(),
        };
        self.conn().execute(
            "INSERT INTO learning_evidence
                (id,concept_id,evidence_type,content,source_id,ability,score,confidence,
                 source_material_id,source_block_id,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                ev.id,
                ev.concept_id,
                ev.evidence_type.as_str(),
                ev.content,
                ev.source_id,
                ev.ability.map(|a| a.as_str()),
                ev.score,
                ev.confidence,
                ev.source_material_id,
                ev.source_block_id,
                ts(ev.created_at),
            ],
        )?;
        Ok(ev)
    }

    /// Convenience for the common case (self-assessment, no material link).
    pub fn add_evidence(
        &self,
        concept_id: &str,
        evidence_type: EvidenceType,
        content: &str,
        source_id: Option<&str>,
    ) -> Result<LearningEvidence> {
        self.add_evidence_full(NewEvidence {
            concept_id,
            evidence_type,
            content,
            source_id,
            ability: None,
            score: None,
            confidence: None,
            source_material_id: None,
            source_block_id: None,
        })
    }

    pub fn list_evidence(&self, concept_id: &str) -> Result<Vec<LearningEvidence>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,concept_id,evidence_type,content,source_id,ability,score,confidence,
                    source_material_id,source_block_id,created_at
             FROM learning_evidence WHERE concept_id=?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map(params![concept_id], |row| {
                Ok(LearningEvidence {
                    id: row.get(0)?,
                    concept_id: row.get(1)?,
                    evidence_type: EvidenceType::from_str_lossy(&row.get::<_, String>(2)?),
                    content: row.get(3)?,
                    source_id: row.get(4)?,
                    ability: row
                        .get::<_, Option<String>>(5)?
                        .and_then(|a| ability_from_str(&a)),
                    score: row.get(6)?,
                    confidence: row.get(7)?,
                    source_material_id: row.get(8)?,
                    source_block_id: row.get(9)?,
                    created_at: parse_ts(&row.get::<_, String>(10)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

// ── Row mapping ────────────────────────────────────────────────────────────

fn row_to_concept(row: &rusqlite::Row<'_>) -> rusqlite::Result<Concept> {
    let aliases: String = row.get(4)?;
    Ok(Concept {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        domain: row.get(3)?,
        aliases: aliases_from_json(&aliases),
        status: ConceptStatus::from_str_lossy(&row.get::<_, String>(5)?),
        created_at: parse_ts(&row.get::<_, String>(6)?),
        updated_at: parse_ts(&row.get::<_, String>(7)?),
    })
}

/// Row shape shared by `proposals()` and `get_proposal()`.
fn row_to_proposal(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProposalRow> {
    let payload: String = row.get(3)?;
    Ok(ProposalRow {
        id: row.get(0)?,
        proposal_type: row.get(1)?,
        status: ProposalStatus::from_str_lossy(&row.get::<_, String>(2)?),
        // A payload that no longer parses must not hide the proposal from the
        // review queue: an empty value is visible, a missing row is not.
        payload: serde_json::from_str(&payload).unwrap_or(serde_json::Value::Null),
        base_version: row.get(4)?,
        created_at: parse_ts(&row.get::<_, String>(5)?),
        reviewed_at: row.get::<_, Option<String>>(6)?.map(|s| parse_ts(&s)),
        page_id: row.get(7)?,
        error: row.get(8)?,
        page_title: row.get(9)?,
        current_version: row.get(10)?,
    })
}

fn aliases_json(aliases: &[String]) -> String {
    serde_json::to_string(aliases).unwrap_or_else(|_| "[]".to_string())
}

fn aliases_from_json(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    /// 从某一轮分叉：只复制到该轮结束，tool 配对整体带过去，原会话一字不动。
    #[test]
    fn forking_at_a_round_copies_up_to_that_round_only() {
        let s = store();
        let session = s.new_session("测试").unwrap();
        // 第一轮：user → assistant(tool_calls) → tool → assistant
        // （`request` 行是历史遗留的请求 JSON，已经不进 `messages()`，测试不再造它）
        let u1 = s.append_message(&session, "user", "问题一", None).unwrap();
        s.append_traced_message(
            &session,
            "assistant",
            "",
            None,
            None,
            Some(
                r#"[{"id":"c1","name":"WebSearch","arguments":"{}","diff":"","added":0,"removed":0}]"#,
            ),
            None,
            None,
        )
        .unwrap();
        s.append_traced_message(
            &session,
            "tool",
            "结果",
            None,
            None,
            None,
            Some("c1"),
            Some("WebSearch"),
        )
        .unwrap();
        s.append_message(&session, "assistant", "回答一", None)
            .unwrap();
        // 第二轮
        let u2 = s.append_message(&session, "user", "问题二", None).unwrap();
        s.append_message(&session, "assistant", "回答二", None)
            .unwrap();
        assert_eq!(s.messages(&session).unwrap().len(), 6);

        let fork = s
            .fork_session_at(&session, &u1.id)
            .unwrap()
            .expect("有轮次就该分得出来");
        let source = s.messages(&session).unwrap();
        let copied = s.messages(&fork).unwrap();

        assert_eq!(source.len(), 6, "分叉不能动原会话");
        let roles: Vec<&str> = copied.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(
            roles,
            vec!["user", "assistant", "tool", "assistant"],
            "第一轮整轮带走，第二轮的不要"
        );
        assert_eq!(copied[0].content, "问题一");
        assert!(
            copied.iter().all(|m| source.iter().all(|o| o.id != m.id)),
            "新行要新 id"
        );
        let stamps: Vec<_> = copied.iter().map(|m| m.created_at).collect();
        let origin: Vec<_> = source[..copied.len()]
            .iter()
            .map(|m| m.created_at)
            .collect();
        assert_eq!(stamps, origin, "时间戳照抄，顺序才靠得住");
        assert!(
            copied[1]
                .tool_calls_json
                .as_deref()
                .is_some_and(|j| j.contains("c1")),
            "tool 调用要进分支"
        );
        assert_eq!(
            copied[2].tool_call_id.as_deref(),
            Some("c1"),
            "配对整体搬过去"
        );

        let title: String = s.with_conn(|conn| {
            conn.query_row(
                "SELECT title FROM agent_sessions WHERE id = ?1",
                [&fork],
                |r| r.get(0),
            )
            .unwrap()
        });
        assert_eq!(title, "测试 · 分支");
        let rows = s.list_agent_sessions(10).unwrap();
        assert_eq!(rows[0].id, fork, "分支的 updated_at 是现在，排最前");
        assert_eq!(rows[0].messages, 4);
        assert!(
            rows.iter().any(|r| r.id == session && r.messages == 6),
            "原会话的行数没变"
        );

        // 锚在第二轮：从**会话开头**截到第二轮结束——不是只复制锚点那一轮。
        let tail = s
            .fork_session_at(&session, &u2.id)
            .unwrap()
            .expect("第二轮也能分叉");
        assert_eq!(s.messages(&tail).unwrap().len(), 6, "两轮都在，一条不少");
    }

    /// 锚点不存在 / 会话还没轮次：不分叉，也不多出空会话。
    #[test]
    fn forking_without_a_round_creates_nothing() {
        let s = store();
        let empty = s.new_session("空对话").unwrap();
        assert!(s.fork_session_at(&empty, "msg-nope").unwrap().is_none());
        assert_eq!(s.list_agent_sessions(10).unwrap().len(), 1);

        // 只有提问、没有 request 行也能分叉（老数据与测试里常见的形状）。
        let user = s.append_message(&empty, "user", "问", None).unwrap();
        let fork = s
            .fork_session_at(&empty, &user.id)
            .unwrap()
            .expect("一条提问就是一轮");
        assert_eq!(s.messages(&fork).unwrap().len(), 1);
    }

    /// 删整个会话：它的消息一起走（CASCADE），别的会话不受影响。
    #[test]
    fn deleting_a_session_takes_its_messages_with_it() {
        let s = store();
        let doomed = s.new_session("要删的").unwrap();
        s.append_message(&doomed, "user", "问题", None).unwrap();
        s.append_message(&doomed, "assistant", "回答", None)
            .unwrap();
        let kept = s.new_session("留着的").unwrap();
        s.append_message(&kept, "user", "别的问题", None).unwrap();

        assert_eq!(
            s.delete_session(&doomed).unwrap(),
            Some(2),
            "返回值是连带删掉的消息数"
        );
        assert!(s.messages(&doomed).unwrap().is_empty());
        assert!(
            s.list_agent_sessions(10)
                .unwrap()
                .iter()
                .all(|r| r.id != doomed),
            "会话行也要没"
        );
        assert_eq!(s.messages(&kept).unwrap().len(), 1, "别的会话不受影响");
        // 空会话删掉是 Some(0) 而不是 None：0 条消息 ≠ 不存在。
        let blank = s.new_session("空的").unwrap();
        assert_eq!(s.delete_session(&blank).unwrap(), Some(0));
        assert_eq!(
            s.delete_session("session-nope").unwrap(),
            None,
            "不存在的会话给 None"
        );
    }

    /// 0013：会话不再挂材料，`agent_sessions` 里没有 `material_id`。
    #[test]
    fn migrations_drop_the_material_link() {
        let s = store();
        let columns: Vec<String> = s.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT name FROM pragma_table_info('agent_sessions')")
                .unwrap();
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            rows
        });
        assert!(
            !columns.iter().any(|c| c == "material_id"),
            "会话不该再挂材料：{columns:?}"
        );
        // 同一段对话可以开两段，不再被"一份材料一个会话"的唯一索引挡住。
        let a = s.new_session("第一段").unwrap();
        let b = s.new_session("第二段").unwrap();
        assert_ne!(a, b);
    }

    /// user 行就是你敲的原话；候选材料另成一条 `context` 行。
    #[test]
    fn the_user_row_is_the_question_and_context_is_its_own_message() {
        let s = store();
        let session = s.new_session("测试").unwrap();
        s.append_message(&session, role::CONTEXT, "【候选材料】\n材料 p.3", None)
            .unwrap();
        s.append_message(&session, role::USER, "什么是向量空间", None)
            .unwrap();

        let rows = s.messages(&session).unwrap();
        let roles: Vec<&str> = rows.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(roles, vec!["context", "user"], "顺序：先候选材料，再提问");
        assert_eq!(rows[1].content, "什么是向量空间", "user 行没有包装");
        assert!(rows[0].content.contains("【候选材料】"));
    }

    /// fork 把 `context` 归给它下面那一轮：从第 2 轮分叉只带走 context2。
    #[test]
    fn forking_keeps_context_rows_with_their_turn() {
        let s = store();
        let session = s.new_session("测试").unwrap();
        let _sys = s
            .append_message(&session, role::SYSTEM, "系统", None)
            .unwrap();
        let ctx1 = s
            .append_message(&session, role::CONTEXT, "来源一", None)
            .unwrap();
        let u1 = s
            .append_message(&session, role::USER, "问题一", None)
            .unwrap();
        s.append_message(&session, role::ASSISTANT, "回答一", None)
            .unwrap();
        let _ctx2 = s
            .append_message(&session, role::CONTEXT, "来源二", None)
            .unwrap();
        let u2 = s
            .append_message(&session, role::USER, "问题二", None)
            .unwrap();
        s.append_message(&session, role::ASSISTANT, "回答二", None)
            .unwrap();

        // 从第一轮分叉：带走 system + context1 + 第一轮，最后不带 context2。
        let first = s
            .fork_session_at(&session, &u1.id)
            .unwrap()
            .expect("能分叉");
        let roles: Vec<String> = s
            .messages(&first)
            .unwrap()
            .iter()
            .map(|m| m.role.clone())
            .collect();
        assert_eq!(
            roles,
            vec!["system", "context", "user", "assistant"],
            "第一轮连同它的来源与系统提示一起走，第二轮的 context 不进"
        );

        // 从第二轮分叉：会话开头一直到第二轮结束，两条来源都在。
        let second = s
            .fork_session_at(&session, &u2.id)
            .unwrap()
            .expect("能分叉");
        let copied = s.messages(&second).unwrap();
        assert_eq!(copied.len(), 7, "system + ctx1 + u1 + a1 + ctx2 + u2 + a2");
        assert_eq!(copied[4].content, "来源二", "第二轮自己的来源跟过去");
        assert!(
            copied.iter().any(|m| m.id == ctx1.id) == false,
            "行要重建，不能共用 id"
        );
    }

    /// 系统提示只在"没有过"或"文本变了"时落一行。
    #[test]
    fn the_system_prompt_is_a_message_row_once() {
        let s = store();
        let session = s.new_session("测试").unwrap();
        assert!(s.ensure_system_message(&session, "你是学习助手").unwrap());
        assert!(
            !s.ensure_system_message(&session, "你是学习助手").unwrap(),
            "文本没变不重复写"
        );
        assert!(
            s.ensure_system_message(&session, "你是学习助手 v2")
                .unwrap(),
            "变了才写"
        );

        let roles: Vec<&str> = s
            .messages(&session)
            .unwrap()
            .iter()
            .map(|m| m.role.clone())
            .collect::<Vec<_>>()
            .iter()
            .map(|r| Box::leak(r.clone().into_boxed_str()) as &str)
            .collect();
        assert_eq!(roles, vec!["system", "system"], "两行，第二行是变过的那份");
    }

    /// 草稿对话落库：id 由界面先算好，重复落库不该多出一行、也不该改标题。
    #[test]
    fn a_session_can_be_created_with_a_chosen_id_once() {
        let s = store();
        let id = Store::next_id("session");
        s.create_session(&id, "新对话").unwrap();
        s.create_session(&id, "别的标题").unwrap();

        let rows = s.list_agent_sessions(10).unwrap();
        assert_eq!(rows.len(), 1, "同一个 id 只有一行");
        assert_eq!(rows[0].id, id);
        assert_eq!(rows[0].title, "新对话", "已存在就什么都不做");
        assert_eq!(rows[0].messages, 0, "刚落库的空会话也列得出来");

        // 落库之后消息才写得进去：外键要的就是这一行。
        s.append_message(&id, "user", "第一问", None).unwrap();
        assert_eq!(s.messages(&id).unwrap().len(), 1);
    }

    /// `session_exists` 只看库：草稿的 id 必须报 `false`。
    #[test]
    fn session_exists_reports_only_what_is_in_the_db() {
        let s = store();
        let draft = Store::next_id("session");
        assert!(!s.session_exists(&draft).unwrap(), "草稿还没落库");
        s.create_session(&draft, "新对话").unwrap();
        assert!(s.session_exists(&draft).unwrap());
        assert!(!s.session_exists("session-nope").unwrap());
    }

    /// 会话列表：最近更新的在前，带消息数（空会话也列出来）。
    #[test]
    fn sessions_are_listed_by_recency_with_message_counts() {
        let s = store();
        let old = s.new_session("老对话").unwrap();
        s.append_message(&old, "user", "旧问题", None).unwrap();
        let fresh = s.new_session("新对话").unwrap();

        let rows = s.list_agent_sessions(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, fresh, "最近更新的在前（新会话在列表首）");
        assert_eq!(rows[0].messages, 0, "空会话也列出来，但看得出是空的");
        assert_eq!(rows[1].id, old);
        assert_eq!(rows[1].messages, 1);
    }

    /// 引用挂到**最近一条** assistant 上：引用是跑完才知道的，
    /// 而消息是逐条落库的，所以补一次更新。
    #[test]
    fn citations_attach_to_the_latest_answer() {
        let s = store();
        let session = s.new_session("测试").unwrap();
        s.append_message(&session, "user", "问题一", None).unwrap();
        s.append_message(&session, "assistant", "回答一", None)
            .unwrap();
        s.append_message(&session, "user", "问题二", None).unwrap();
        s.append_message(&session, "assistant", "回答二", None)
            .unwrap();

        s.attach_citations(&session, r#"[{"index":1,"title":"来源"}]"#)
            .unwrap();
        let rows = s.messages(&session).unwrap();
        assert_eq!(rows[1].citations_json, "[]", "前一条回答不该被动到");
        assert!(
            rows[3].citations_json.contains("来源"),
            "引用要挂到最后一条回答上：{}",
            rows[3].citations_json
        );
    }

    /// 轨迹存在消息行里：思考 / 工具调用 / tool 配对 id 都要能读回来。
    #[test]
    fn traced_messages_round_trip_and_sessions_can_be_renamed() {
        let s = store();
        let session = s.new_session("新对话").unwrap();
        s.append_message(&session, "user", "什么是向量空间", None)
            .unwrap();
        s.append_traced_message(
            &session,
            "assistant",
            "",
            None,
            Some("先看库里有没有相关页"),
            Some(r#"[{"id":"c1","name":"WebSearch","arguments":"{}","diff":"","added":0,"removed":0}]"#),
            None,
            None,
        )
        .unwrap();
        s.append_traced_message(
            &session,
            "tool",
            "3 条结果",
            None,
            None,
            None,
            Some("c1"),
            Some("WebSearch"),
        )
        .unwrap();

        let rows = s.messages(&session).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].reasoning.as_deref(), Some("先看库里有没有相关页"));
        assert!(
            rows[1]
                .tool_calls_json
                .as_deref()
                .unwrap()
                .contains("WebSearch")
        );
        assert_eq!(rows[2].tool_call_id.as_deref(), Some("c1"));
        assert_eq!(rows[2].tool_name.as_deref(), Some("WebSearch"));
        // 普通消息没有轨迹字段。
        assert!(rows[0].reasoning.is_none());

        s.rename_session(&session, "向量空间").unwrap();
        let title: String = s
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT title FROM agent_sessions WHERE id = ?1",
                    [&session],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(title, "向量空间");
    }

    /// Two writers must not both create "线性映射".
    ///
    /// `concepts.title` deliberately has no UNIQUE index (existing databases may
    /// already hold duplicates, and alias matches are not covered by it anyway),
    /// so the transaction in `find_or_create_concept` is the only thing preventing
    /// a duplicate. The loser may fail with a busy error — an error is fine, a
    /// second concept with the same title is not.
    #[test]
    fn find_or_create_concept_never_duplicates_a_title() {
        let dir = std::env::temp_dir().join(format!("ueberneon-upsert-{}", new_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = crate::filesystem::Workspace::open(&dir).unwrap();

        for round in 0..10 {
            let title = format!("线性映射 {round}");
            let a = Store::open(ws.clone()).unwrap();
            let b = Store::open(ws.clone()).unwrap();
            let (ta, tb) = (title.clone(), title.clone());
            let ha = std::thread::spawn(move || {
                let _ = a.find_or_create_concept(&ta);
            });
            let hb = std::thread::spawn(move || {
                let _ = b.find_or_create_concept(&tb);
            });
            ha.join().unwrap();
            hb.join().unwrap();

            let check = Store::open(ws.clone()).unwrap();
            let count: i64 = check.with_conn(|conn| {
                conn.query_row(
                    "SELECT COUNT(*) FROM concepts WHERE title = ?1",
                    [&title],
                    |r| r.get(0),
                )
                .unwrap()
            });
            assert_eq!(count, 1, "round {round}: duplicated concept {title}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A throwaway workspace must not survive the store that made it.
    #[test]
    fn in_memory_store_removes_its_scratch_directory() {
        let root = {
            let s = Store::open_in_memory().unwrap();
            let root = s.workspace().root().to_path_buf();
            // Pages are real files, so the directory has to exist while in use.
            assert!(
                root.is_dir(),
                "scratch dir should exist: {}",
                root.display()
            );
            root
        };
        assert!(
            !root.exists(),
            "scratch dir leaked after drop: {}",
            root.display()
        );
    }

    /// A real workspace is not scratch space: dropping the store must leave it
    /// (and the user's pages) untouched.
    #[test]
    fn dropping_a_file_backed_store_keeps_the_workspace() {
        let dir = std::env::temp_dir().join(format!("ueberneon-keep-{}", new_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        {
            let ws = crate::filesystem::Workspace::open(&dir).unwrap();
            let s = Store::open(ws).unwrap();
            s.create_page("保留", "# 保留\n", "knowledge").unwrap();
        }
        assert!(dir.is_dir(), "workspace must survive the store");
        let _ = std::fs::remove_dir_all(&dir);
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
    fn sweep_removes_orphan_page_files_but_keeps_live_ones() {
        let s = store();
        let c = s.create_concept("x", None, None).unwrap();
        let page = s.create_page("x", "# x\n", "knowledge").unwrap();
        s.link_page_concept(&page.id, &c.id, "describes").unwrap();

        // An orphan file: on disk, but no wiki_pages row.
        let pages_dir = s.workspace().knowledge_dir().join("pages");
        std::fs::create_dir_all(&pages_dir).unwrap();
        let orphan = pages_dir.join("orphan-123.md");
        std::fs::write(&orphan, "---\nid: orphan-123\n---\n\n").unwrap();

        let removed = s.sweep_orphan_pages().unwrap();
        assert_eq!(removed, 1);
        assert!(!orphan.exists(), "orphan file must be removed");
        assert!(s.get_page(&page.id).unwrap().is_some(), "live page stays");
        let abs = s.workspace().knowledge_dir().join(&page.path);
        assert!(abs.exists(), "live page file stays");

        // A second sweep is a no-op.
        assert_eq!(s.sweep_orphan_pages().unwrap(), 0);
    }

    #[test]
    fn prerequisites_resolve_transitively_and_survive_cycles() {
        let s = store();
        let set = s.create_concept("集合", None, None).unwrap();
        let vs = s.create_concept("向量空间", None, None).unwrap();
        let lt = s.create_concept("线性映射", None, None).unwrap();
        let ev = s.create_concept("特征值", None, None).unwrap();

        // 集合 → 向量空间 → 线性映射 → 特征值
        s.add_relation(&set.id, &vs.id, KnowledgeRelationType::PrerequisiteOf)
            .unwrap();
        s.add_relation(&vs.id, &lt.id, KnowledgeRelationType::PrerequisiteOf)
            .unwrap();
        s.add_relation(&lt.id, &ev.id, KnowledgeRelationType::PrerequisiteOf)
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
        s.add_relation(&ev.id, &set.id, KnowledgeRelationType::PrerequisiteOf)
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
            s.add_relation(&a.id, &a.id, KnowledgeRelationType::PrerequisiteOf,)
                .is_err()
        );
        assert!(
            s.add_relation(&a.id, "nope", KnowledgeRelationType::PrerequisiteOf,)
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

pub use ueberneon_domain::MaterialBlock as BlockRecord;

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

    /// 一份材料的元数据；不存在返回 `None`。
    pub fn material(&self, material_id: &str) -> Result<Option<Material>> {
        let conn = self.conn();
        let material = conn
            .query_row(
                "SELECT id,title,material_type,created_at,updated_at
                 FROM materials WHERE id = ?1",
                params![material_id],
                |row| {
                    Ok(Material {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        material_type: row.get(2)?,
                        created_at: parse_ts(&row.get::<_, String>(3)?),
                        updated_at: parse_ts(&row.get::<_, String>(4)?),
                    })
                },
            )
            .optional()?;
        Ok(material)
    }

    pub fn list_materials(&self) -> Result<Vec<(Material, u32, i64)>> {
        // (material, page count, block count) so the UI can show what was parsed.
        //
        // Both aggregates are computed inside the same statement. Fetching the
        // material rows first and then running one page-count query per material
        // meant N extra round trips, each re-acquiring the connection lock.
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT m.id,m.title,m.material_type,m.created_at,m.updated_at,
                    (SELECT COUNT(*) FROM document_blocks b
                       JOIN processing_runs r ON r.id = b.processing_run_id
                       JOIN material_versions v2 ON v2.id = r.material_version_id
                      WHERE v2.material_id = m.id) AS blocks,
                    (SELECT COALESCE(MAX(CAST(json_extract(b2.locator_json, '$.page') AS INTEGER)), 0)
                       FROM document_blocks b2
                       JOIN processing_runs r2 ON r2.id = b2.processing_run_id
                       JOIN material_versions v3 ON v3.id = r2.material_version_id
                      WHERE v3.material_id = m.id) AS pages
             FROM materials m
             ORDER BY m.created_at DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    Material {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        material_type: row.get(2)?,
                        created_at: parse_ts(&row.get::<_, String>(3)?),
                        updated_at: parse_ts(&row.get::<_, String>(4)?),
                    },
                    row.get::<_, i64>(6)? as u32,
                    row.get::<_, i64>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── 材料库分组 ────────────────────────────────────────────────────────
    //
    //「怎么摆」不是「是什么」：分组全在这两张新表里，`materials` 一行不动。

    /// 新建分组。`parent` 为 `None` 时是顶层分组；同一父下的 `sort_order` 顺延。
    pub fn create_material_folder(
        &self,
        parent: Option<&str>,
        name: &str,
    ) -> Result<MaterialFolder> {
        let name = name.trim();
        if name.is_empty() {
            return Err(anyhow!("分组名不能为空"));
        }
        let conn = self.conn();
        if let Some(parent_id) = parent {
            require_folder(&conn, parent_id)?;
        }
        let sort_order: i64 = conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM material_folders
              WHERE parent_id IS ?1",
            params![parent],
            |row| row.get(0),
        )?;
        let folder = MaterialFolder {
            id: new_id("mfold"),
            parent_id: parent.map(|p| p.to_string()),
            name: name.to_string(),
            sort_order,
            created_at: now(),
        };
        conn.execute(
            "INSERT INTO material_folders (id,parent_id,name,sort_order,created_at)
             VALUES (?1,?2,?3,?4,?5)",
            params![
                folder.id,
                folder.parent_id,
                folder.name,
                folder.sort_order,
                ts(folder.created_at),
            ],
        )?;
        Ok(folder)
    }

    pub fn rename_material_folder(&self, id: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(anyhow!("分组名不能为空"));
        }
        let changed = self.conn().execute(
            "UPDATE material_folders SET name = ?1 WHERE id = ?2",
            params![name, id],
        )?;
        if changed == 0 {
            return Err(anyhow!("分组不存在: {id}"));
        }
        Ok(())
    }

    /// 把分组挂到另一个分组下面。成环必须在这里挡住：`parent_id` 只保证外键存在，
    /// 不保证无环。
    pub fn move_material_folder(&self, id: &str, parent: Option<&str>) -> Result<()> {
        if parent == Some(id) {
            return Err(anyhow!("分组不能成为自己的父分组"));
        }
        // 一次取出全部分组再在内存里上溯：`conn()` 不可重入（`AGENTS.md` §2.7），
        // 循环里逐条查父会 panic。
        let folders = self.list_material_folders()?;
        let parent_of = |target: &str| {
            folders
                .iter()
                .find(|f| f.id == target)
                .map(|f| f.parent_id.clone())
        };
        if !folders.iter().any(|f| f.id == id) {
            return Err(anyhow!("分组不存在: {id}"));
        }
        if let Some(target) = parent {
            if !folders.iter().any(|f| f.id == target) {
                return Err(anyhow!("父分组不存在: {target}"));
            }
            let mut cursor = Some(target.to_string());
            let mut steps = 0;
            while let Some(current) = cursor {
                if current == id {
                    return Err(anyhow!("不能把分组移进它自己的子分组"));
                }
                steps += 1;
                if steps > folders.len() + 1 {
                    return Err(anyhow!("分组父子关系成环"));
                }
                cursor = parent_of(&current).flatten();
            }
        }
        self.conn().execute(
            "UPDATE material_folders SET parent_id = ?1 WHERE id = ?2",
            params![parent, id],
        )?;
        Ok(())
    }

    /// 删分组。子分组跟着走（外键 CASCADE），里面的材料退回未分组（SET NULL）。
    /// **材料行与磁盘原件都不动。**
    pub fn delete_material_folder(&self, id: &str) -> Result<()> {
        let changed = self
            .conn()
            .execute("DELETE FROM material_folders WHERE id = ?1", params![id])?;
        if changed == 0 {
            return Err(anyhow!("分组不存在: {id}"));
        }
        Ok(())
    }

    pub fn list_material_folders(&self) -> Result<Vec<MaterialFolder>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,parent_id,name,sort_order,created_at FROM material_folders
             ORDER BY parent_id, sort_order, name",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(MaterialFolder {
                    id: row.get(0)?,
                    parent_id: row.get(1)?,
                    name: row.get(2)?,
                    sort_order: row.get(3)?,
                    created_at: parse_ts(&row.get::<_, String>(4)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 把材料放进分组；`folder` 为 `None` 表示退回未分组。
    pub fn set_material_folder(&self, material_id: &str, folder: Option<&str>) -> Result<()> {
        let conn = self.conn();
        let material_exists: bool = conn
            .query_row(
                "SELECT 1 FROM materials WHERE id = ?1",
                params![material_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !material_exists {
            return Err(anyhow!("材料不存在: {material_id}"));
        }
        if let Some(folder_id) = folder {
            require_folder(&conn, folder_id)?;
        }
        conn.execute(
            "INSERT INTO material_folder_items (material_id,folder_id,sort_order,added_at)
             VALUES (?1,?2,0,?3)
             ON CONFLICT(material_id) DO UPDATE SET
                 folder_id = excluded.folder_id,
                 added_at = excluded.added_at",
            params![material_id, folder, ts(now())],
        )?;
        Ok(())
    }

    pub fn material_folder_of(&self, material_id: &str) -> Result<Option<Id>> {
        let conn = self.conn();
        let folder = conn
            .query_row(
                "SELECT folder_id FROM material_folder_items WHERE material_id = ?1",
                params![material_id],
                |row| row.get::<_, Option<Id>>(0),
            )
            .optional()?
            .flatten();
        Ok(folder)
    }

    // ── 阅读进度 ──────────────────────────────────────────────────────────
    //
    // 没有行 = 从来没读过；读过第 1 页是 `page_index = 0`。两者不混。

    /// 记下读到哪儿。同一份材料只有一行，后写覆盖前写。
    pub fn set_material_progress(
        &self,
        material_id: &str,
        page_index: u32,
        scale: f32,
        scroll_offset: f32,
    ) -> Result<()> {
        let conn = self.conn();
        let exists: bool = conn
            .query_row(
                "SELECT 1 FROM materials WHERE id = ?1",
                params![material_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !exists {
            return Err(anyhow!("材料不存在: {material_id}"));
        }
        conn.execute(
            "INSERT INTO material_progress (material_id,page_index,scale,scroll_offset,updated_at)
             VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(material_id) DO UPDATE SET
                 page_index = excluded.page_index,
                 scale = excluded.scale,
                 scroll_offset = excluded.scroll_offset,
                 updated_at = excluded.updated_at",
            params![
                material_id,
                page_index as i64,
                scale as f64,
                scroll_offset as f64,
                ts(now()),
            ],
        )?;
        Ok(())
    }

    pub fn material_progress(&self, material_id: &str) -> Result<Option<MaterialProgress>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT material_id,page_index,scale,scroll_offset,updated_at
                   FROM material_progress WHERE material_id = ?1",
                params![material_id],
                row_to_progress,
            )
            .optional()?;
        Ok(row)
    }

    /// 全部进度。界面启动时一次性读进内存，避免每份材料查一次。
    pub fn all_material_progress(&self) -> Result<Vec<MaterialProgress>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT material_id,page_index,scale,scroll_offset,updated_at FROM material_progress",
        )?;
        let rows = stmt
            .query_map([], row_to_progress)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 把界面偏好里遗留的页码搬进表。**先到先得**：表里已有记录就不覆盖，
    /// 否则每次启动都会用旧偏好把更近的进度冲掉。
    pub fn adopt_legacy_positions(&self, positions: &[(String, u32)]) -> Result<usize> {
        let conn = self.conn();
        let mut moved = 0;
        for (material_id, page_index) in positions {
            let exists: bool = conn
                .query_row(
                    "SELECT 1 FROM materials WHERE id = ?1",
                    params![material_id],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
            if !exists {
                continue;
            }
            let inserted = conn.execute(
                "INSERT OR IGNORE INTO material_progress
                     (material_id,page_index,scale,scroll_offset,updated_at)
                 VALUES (?1,?2,1.5,0,?3)",
                params![material_id, *page_index as i64, ts(now())],
            )?;
            moved += inserted;
        }
        Ok(moved)
    }

    /// 全部「材料 → 分组」关系。界面一次性建索引，不要每份材料查一次
    /// （`AGENTS.md` §2.7：循环里逐条查附加数据会撞上不可重入的锁）。
    /// `folder_id` 为 `None` 的行是「明确放在未分组」，与「从来没有关系行」同义。
    pub fn material_folder_items(&self) -> Result<Vec<(Id, Option<Id>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT material_id, folder_id FROM material_folder_items ORDER BY sort_order, added_at",
        )?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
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

    /// 按 id 取一个块，同时告诉调用方它属于哪份材料、哪一页。
    pub fn block(&self, id: &str) -> Result<Option<OwnedBlock>> {
        let conn = self.conn();
        let found = conn
            .query_row(
                "SELECT b.id,b.processing_run_id,b.block_type,b.content,b.locator_json,b.block_order,
                        v.material_id
                   FROM document_blocks b
                   JOIN processing_runs r ON r.id = b.processing_run_id
                   JOIN material_versions v ON v.id = r.material_version_id
                  WHERE b.id = ?1",
                params![id],
                |row| {
                    Ok((
                        MaterialBlock {
                            id: row.get(0)?,
                            processing_run_id: row.get(1)?,
                            block_type: row.get(2)?,
                            content: row.get(3)?,
                            locator_json: row.get(4)?,
                            block_order: row.get(5)?,
                        },
                        row.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?;
        Ok(found.map(|(block, material_id)| OwnedBlock {
            page: page_of(&block.locator_json),
            block,
            material_id,
        }))
    }

    /// 一份材料的覆盖度：页块数、其中有正文的页数、最近一次解析的状态。
    ///
    /// 「有正文」按 `content IS NOT NULL AND TRIM(content) <> ''` 算——扫描页导入时
    /// 是 `NULL`，而空白页可能存成空串，两者都不是可读正文（`NULL ≠ 0` 的同一
    /// 条规矩落在材料层）。
    pub fn material_coverage(&self, material_id: &str) -> Result<MaterialCoverage> {
        let conn = self.conn();
        let (page_blocks, pages_with_text): (i64, i64) = conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN b.content IS NOT NULL AND TRIM(b.content) <> ''
                                      THEN 1 ELSE 0 END), 0)
               FROM document_blocks b
               JOIN processing_runs r ON r.id = b.processing_run_id
               JOIN material_versions v ON v.id = r.material_version_id
              WHERE v.material_id = ?1 AND b.block_type = 'page'
                -- 只看当前这一版：一份材料可以有多个版本，把它们加在一起会把
                -- 「待 OCR 页数」抹成 0（两版都解析过，旧版也还在表里）。
                AND v.id = (SELECT id FROM material_versions
                             WHERE material_id = ?1
                             ORDER BY version_number DESC LIMIT 1)",
            params![material_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let last_run_status: Option<String> = conn
            .query_row(
                "SELECT r.status FROM processing_runs r
                 JOIN material_versions v ON v.id = r.material_version_id
                 WHERE v.id = (SELECT id FROM material_versions
                                WHERE material_id = ?1
                                ORDER BY version_number DESC LIMIT 1)
                 ORDER BY r.started_at DESC LIMIT 1",
                params![material_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(MaterialCoverage {
            page_blocks: page_blocks as u32,
            pages_with_text: pages_with_text as u32,
            last_run_status,
        })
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

    /// Insert every block of a parse in **one transaction**.
    ///
    /// A block per transaction is one fsync per page: a 5400-page book paid 5400
    /// of them. One transaction makes the import a single disk barrier.
    pub fn add_blocks(&self, processing_run_id: &str, blocks: &[NewBlock<'_>]) -> Result<usize> {
        if blocks.is_empty() {
            return Ok(0);
        }
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO document_blocks
                    (id,processing_run_id,section_id,parent_id,block_type,content,locator_json,block_order)
                 VALUES (?1,?2,NULL,NULL,?3,?4,?5,?6)",
            )?;
            for block in blocks {
                stmt.execute(params![
                    new_id("block"),
                    processing_run_id,
                    block.block_type,
                    block.content,
                    block.locator_json,
                    block.block_order,
                ])?;
            }
        }
        tx.commit()?;
        Ok(blocks.len())
    }

    /// Runs of a material version that never finished.
    ///
    /// `completed` and `partial` are finished states; `partial` means some pages
    /// failed, not that the import was interrupted — re-parsing it would throw
    /// away usable output.
    pub fn incomplete_runs(&self, material_version_id: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id FROM processing_runs
              WHERE material_version_id = ?1 AND status IN ('pending','running','failed')
              ORDER BY started_at",
        )?;
        let ids = stmt
            .query_map(params![material_version_id], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(ids)
    }

    /// Throw away a run's derived output so the same version can be parsed again.
    ///
    /// Blocks and sections are derived data — the original file and the material
    /// row are untouched. Deleting them is the only way to repair a half-written
    /// import: the content hash says "already imported", so a fresh import would
    /// otherwise be refused forever.
    pub fn discard_run(&self, run_id: &str) -> Result<()> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM document_blocks WHERE processing_run_id = ?1",
            params![run_id],
        )?;
        tx.execute(
            "DELETE FROM document_sections WHERE processing_run_id = ?1",
            params![run_id],
        )?;
        // `cancelled`, not `failed`: this run was superseded, so it must not look
        // like an unfinished import that still needs repairing.
        tx.execute(
            "UPDATE processing_runs
                SET status='cancelled', error_message=?2, completed_at=?3
              WHERE id = ?1",
            params![run_id, "重新导入：上一次运行未完成", ts(now())],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Close out runs left `running` by a process that died mid-import.
    ///
    /// Without this, a crash or a closed window during a long parse leaves a row
    /// that claims to still be running forever, and the next start has no way to
    /// tell it apart from real work. Single process per workspace is assumed:
    /// two instances importing at once would fight over this.
    pub fn fail_stale_runs(&self) -> Result<usize> {
        let affected = self.conn().execute(
            "UPDATE processing_runs
                SET status='failed', error_message=?1, completed_at=?2
              WHERE status='running'",
            params!["进程在导入完成前退出", ts(now())],
        )?;
        Ok(affected)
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

    /// Blocks belonging to one page of a material, in reading order.
    ///
    /// Separate from `list_blocks` on purpose: the Agent's chat context only
    /// needs the page the user is looking at, and materialising an entire book
    /// (hundreds of pages of text) to filter it in Rust is the difference
    /// between a quick question and a multi-megabyte read.
    ///
    /// The `json_extract` expression must stay spelled exactly like this to hit
    /// `idx_blocks_page` (see migration 0008).
    pub fn blocks_in_page(&self, material_id: &str, page: u32) -> Result<Vec<MaterialBlock>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT b.id,b.processing_run_id,b.block_type,b.content,b.locator_json,b.block_order
             FROM document_blocks b
             JOIN processing_runs r ON r.id = b.processing_run_id
             JOIN material_versions v ON v.id = r.material_version_id
             WHERE v.material_id = ?1
               AND json_extract(b.locator_json, '$.page') = ?2
             ORDER BY b.block_order",
        )?;
        let rows = stmt
            .query_map(params![material_id, page], |row| {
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

    /// 替换一个块的内容与定位。
    ///
    /// `only_if_empty` 决定「能不能覆盖已有文本」这条**策略**——storage 只负责
    /// 按调用方的要求执行，不替上层判断哪种来源更权威（OCR?重新解析?）。
    /// 策略条件放进 SQL 而不是先查后写，避免两个写者之间的竞态。
    ///
    /// 内容变更后 `document_blocks_fts_au` 触发器会重建倒排索引。
    /// 返回是否真的写了（`only_if_empty` 挡住或块不存在时为 false）。
    pub fn replace_block_content(
        &self,
        block_id: &str,
        content: &str,
        locator_json: &str,
        only_if_empty: bool,
    ) -> Result<bool> {
        let guard = if only_if_empty {
            "AND (content IS NULL OR trim(content) = '')"
        } else {
            ""
        };
        let written = self.conn().execute(
            &format!(
                "UPDATE document_blocks
                        SET content = ?2, locator_json = ?3
                      WHERE id = ?1 {guard}"
            ),
            params![block_id, content, locator_json],
        )?;
        Ok(written > 0)
    }

    /// Substring search over parsed block text (CJK-safe; see `search_concepts`).
    ///
    /// Bounded on purpose: a common word in a long book matches thousands of
    /// blocks, and returning all of them loads the whole text into memory to be
    /// rendered as a list the user will never scroll to the end of. Use
    /// [`Self::search_block_hits`] when a specific limit and ranking matter.
    pub fn search_blocks(&self, query: &str, limit: usize) -> Result<Vec<MaterialBlock>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = like_pattern(q);
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,processing_run_id,block_type,content,locator_json,block_order
             FROM document_blocks
             WHERE content LIKE ?1 ESCAPE '\\' COLLATE NOCASE
             ORDER BY block_order
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![pattern, limit.max(1) as i64], |row| {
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

#[cfg(test)]
mod prd_alignment_tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn aliases_are_matched_by_lookup_and_search() {
        let s = store();
        let c = s
            .create_concept_full(
                "线性映射",
                None,
                Some("math/linalg"),
                &["线性变换".to_string(), "linear transformation".to_string()],
                ConceptStatus::Active,
            )
            .unwrap();

        // Chinese alias resolves to the same concept.
        let found = s.find_concept_by_title("线性变换").unwrap().unwrap();
        assert_eq!(found.id, c.id, "alias must resolve to the concept");

        // Latin alias, case-insensitively.
        let found = s
            .find_concept_by_title("Linear Transformation")
            .unwrap()
            .unwrap();
        assert_eq!(found.id, c.id);

        // Search finds it through the alias too.
        let hits = s.search_concepts("线性变换").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, c.id);

        // Round-trip: aliases survive a reload.
        let reloaded = s.get_concept(&c.id).unwrap().unwrap();
        assert_eq!(reloaded.aliases.len(), 2);
        assert_eq!(reloaded.status, ConceptStatus::Active);
    }

    #[test]
    fn concept_status_round_trips() {
        let s = store();
        let c = s
            .create_concept_full("特征空间", None, None, &[], ConceptStatus::Provisional)
            .unwrap();
        assert_eq!(
            s.get_concept(&c.id).unwrap().unwrap().status,
            ConceptStatus::Provisional
        );

        s.set_concept_status(&c.id, ConceptStatus::Deprecated)
            .unwrap();
        assert_eq!(
            s.get_concept(&c.id).unwrap().unwrap().status,
            ConceptStatus::Deprecated
        );
    }

    /// The whole point of relation status: a proposed relation must not leak
    /// into prerequisite traversal, or the Agent's guesses would silently
    /// rewrite the user's learning path.
    #[test]
    fn only_accepted_relations_are_traversed() {
        let s = store();
        let a = s.create_concept("向量空间", None, None).unwrap();
        let b = s.create_concept("线性映射", None, None).unwrap();
        let c = s.create_concept("特征值", None, None).unwrap();

        s.add_relation(&a.id, &b.id, KnowledgeRelationType::PrerequisiteOf)
            .unwrap();
        let proposed = s
            .add_relation_full(
                &b.id,
                &c.id,
                KnowledgeRelationType::PrerequisiteOf,
                Some(0.52),
                RelationStatus::Proposed,
                &[],
            )
            .unwrap();

        // Proposed relation is invisible to prerequisite queries.
        assert_eq!(s.direct_prerequisites(&c.id).unwrap().len(), 0);
        let chain = s.transitive_prerequisites(&c.id, 5).unwrap();
        assert!(chain.is_empty(), "proposed edges must not be traversed");

        // But it is visible as something awaiting review.
        let pending = s.proposed_relations().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, proposed.id);

        // Accepting it makes it part of the graph.
        s.set_relation_status(&proposed.id, RelationStatus::Accepted)
            .unwrap();
        assert_eq!(s.direct_prerequisites(&c.id).unwrap().len(), 1);
        let chain = s.transitive_prerequisites(&c.id, 5).unwrap();
        let titles: Vec<&str> = chain.iter().map(|(x, _)| x.title.as_str()).collect();
        assert_eq!(titles, vec!["线性映射", "向量空间"]);
    }

    /// 「能不能覆盖已有文本」是调用方的策略，storage 只按 flag 执行；
    /// 写入后倒排索引必须自动跟上。
    #[test]
    fn replace_block_content_honours_the_only_if_empty_flag() {
        let s = store();
        let (material, version) = s
            .create_material(
                &Store::next_id("material"),
                "扫描书",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/x/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "feedface",
                },
            )
            .unwrap();
        let run = s.start_processing_run(&version.id, "test", None).unwrap();

        let scanned = s
            .add_block(&run, "page", None, r#"{"type":"pdf","page":1}"#, 0)
            .unwrap();
        let text_layer = s
            .add_block(
                &run,
                "page",
                Some("原始文字层"),
                r#"{"type":"pdf","page":2}"#,
                1,
            )
            .unwrap();

        let locator = r#"{"type":"pdf","page":1,"lines":[{"rect":{"x":0.0,"y":0.0,"width":1.0,"height":1.0},"text":"Hello OCR"}]}"#;
        assert!(
            s.replace_block_content(&scanned.id, "Hello OCR", locator, true)
                .unwrap(),
            "空块应被写入"
        );
        // 幂等：同一个块第二次不再写（content 已非空）。
        assert!(
            !s.replace_block_content(&scanned.id, "另一次", locator, true)
                .unwrap(),
            "重复回填不应覆盖"
        );
        assert!(
            !s.replace_block_content(&text_layer.id, "OCR 覆盖", locator, true)
                .unwrap(),
            "有文字层的块绝不被覆盖"
        );
        // 策略由调用方决定：`only_if_empty=false` 时必须能覆盖。
        let locator_page_two = r#"{"type":"pdf","page":2}"#;
        assert!(
            s.replace_block_content(&text_layer.id, "重新解析的文字", locator_page_two, false)
                .unwrap(),
            "only_if_empty=false 时必须能覆盖"
        );

        let blocks = s.blocks_in_page(&material.id, 1).unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].content.as_deref(), Some("Hello OCR"));
        assert!(blocks[0].locator_json.contains("\"lines\""));

        // 触发器必须已经重建了倒排索引。
        let hits = s.search_blocks("Hello", 10).unwrap();
        assert!(
            hits.iter().any(|h| h.id == scanned.id),
            "回填后应能被全文检索命中"
        );

        let rewritten = s.blocks_in_page(&material.id, 2).unwrap();
        assert_eq!(rewritten[0].content.as_deref(), Some("重新解析的文字"));
    }

    #[test]
    fn relation_evidence_is_recorded_and_read_back() {
        let s = store();
        let a = s.create_concept("行列式", None, None).unwrap();
        let b = s.create_concept("特征方程", None, None).unwrap();

        // Fabricate two parsed blocks to point at.
        let (material, version) = s
            .create_material(
                &Store::next_id("material"),
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/x/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "deadbeef",
                },
            )
            .unwrap();
        let run = s.start_processing_run(&version.id, "test", None).unwrap();
        let block = s
            .add_block(
                &run,
                "page",
                Some("|A - λI| = 0"),
                r#"{"type":"pdf","page":88}"#,
                0,
            )
            .unwrap();

        let rel = s
            .add_relation_full(
                &a.id,
                &b.id,
                KnowledgeRelationType::DerivedFrom,
                Some(0.9),
                RelationStatus::Accepted,
                std::slice::from_ref(&block.id),
            )
            .unwrap();

        assert_eq!(
            s.relation_evidence(&rel.id).unwrap(),
            vec![block.id.clone()]
        );
        assert_eq!(rel.evidence_ids, vec![block.id]);
        assert_eq!(material.id, version.material_id);

        // Prerequisite edges carry the same provenance to the UI.
        s.add_relation_full(
            &a.id,
            &b.id,
            KnowledgeRelationType::PrerequisiteOf,
            Some(0.9),
            RelationStatus::Accepted,
            &rel.evidence_ids,
        )
        .unwrap();
        assert_eq!(
            s.prerequisite_sources(&b.id).unwrap(),
            vec![(material.id.clone(), "线性代数".to_string(), 88)]
        );
        assert!(
            s.prerequisite_sources(&a.id).unwrap().is_empty(),
            "no incoming prerequisite edge, no sources"
        );
    }

    /// `schema_migrations` must make ALTER-based migrations run exactly once.
    #[test]
    fn migrations_run_once_even_when_they_use_alter_table() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let first = crate::apply_migrations(&conn).unwrap();
        // Don't hardcode the list: assert against the source of truth so adding
        // a migration never silently breaks this test.
        let expected: Vec<&str> = crate::MIGRATIONS.iter().map(|(name, _)| *name).collect();
        assert_eq!(first, expected);

        // Second run must execute nothing — otherwise `ALTER TABLE ADD COLUMN`
        // would fail with "duplicate column name".
        let second = crate::apply_migrations(&conn).unwrap();
        assert!(second.is_empty(), "migrations must be recorded: {second:?}");

        // And the columns from 0002 really exist.
        let cols: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT name FROM pragma_table_info('concepts')")
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert!(cols.contains(&"aliases".to_string()));
        assert!(cols.contains(&"status".to_string()));
    }
}

// ── Sections & full-text search ────────────────────────────────────────────

/// A chapter/section node of a parsed material.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentSection {
    pub id: Id,
    pub processing_run_id: Id,
    pub parent_id: Option<Id>,
    pub title: Option<String>,
    pub order: i64,
    /// 1-based page where this section starts, derived from its first block.
    pub start_page: Option<u32>,
}

/// A search hit: the block plus enough context to render and to jump to it.
#[derive(Debug, Clone)]
pub struct BlockHit {
    pub block: MaterialBlock,
    /// Which material this block belongs to. **Required for navigation**: a
    /// global search spans every material, so a page number alone is not a
    /// location — 42 in one book is a different place than 42 in another.
    pub material_id: Id,
    pub page: Option<u32>,
    pub section_title: Option<String>,
    /// Matched text with `[` `]` markers, or a plain prefix for LIKE fallback.
    pub snippet: String,
    /// BM25 score (lower is better); `None` for the LIKE fallback.
    pub score: Option<f64>,
    pub matched_by: SearchMode,
}

/// 一个块 + 它属于哪份材料、哪一页。
///
/// 引用只拿得到一个 `block_id`：块必须能自己交代它属于谁，
/// 否则「引了另一份材料的块」这类错就无法被校验。
#[derive(Debug, Clone)]
pub struct OwnedBlock {
    pub block: MaterialBlock,
    pub material_id: Id,
    pub page: Option<u32>,
}

/// 一份材料解析到什么程度。
///
/// 三个数放在一起才有意义：`page_blocks` 是「这轮解析产出多少页」，
/// `pages_with_text` 是「其中多少页真的有字」（扫描页是 `NULL`），
/// `last_run_status` 是「上次解析的整体结论」（`partial` 表示有阶段失败但产物可用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialCoverage {
    pub page_blocks: u32,
    pub pages_with_text: u32,
    pub last_run_status: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    /// FTS5 trigram: ranked, snippet with highlight.
    FullText,
    /// `LIKE`: used for 1–2 character CJK queries, which trigram cannot match
    /// at all (trigram needs ≥ 3 characters).
    Substring,
}

/// Minimum query length for the trigram index. Anything shorter *must* fall
/// back to `LIKE`, otherwise 中文两字词（"空间"）silently return nothing.
pub const FTS_MIN_CHARS: usize = 3;

impl Store {
    /// Insert the section tree for a parse run, returning it with generated ids.
    /// `parents` indexes into `input` (None = top level).
    pub fn insert_sections(
        &self,
        processing_run_id: &str,
        input: &[(Option<String>, Option<usize>)],
    ) -> Result<Vec<DocumentSection>> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let mut out: Vec<DocumentSection> = Vec::with_capacity(input.len());
        for (order, (title, parent_index)) in input.iter().enumerate() {
            let parent_id = parent_index.and_then(|i| out.get(i)).map(|s| s.id.clone());
            let section = DocumentSection {
                id: new_id("section"),
                processing_run_id: processing_run_id.to_string(),
                parent_id,
                title: title.clone(),
                order: order as i64,
                start_page: None,
            };
            tx.execute(
                "INSERT INTO document_sections
                    (id,processing_run_id,parent_id,title,section_order)
                 VALUES (?1,?2,?3,?4,?5)",
                params![
                    section.id,
                    section.processing_run_id,
                    section.parent_id,
                    section.title,
                    section.order,
                ],
            )?;
            out.push(section);
        }
        tx.commit()?;
        Ok(out)
    }

    /// Attach page blocks to sections: each block belongs to the deepest
    /// section that starts at or before its page.
    pub fn assign_blocks_to_sections(
        &self,
        processing_run_id: &str,
        sections: &[DocumentSection],
        section_start_pages: &[(String, u32)],
    ) -> Result<usize> {
        if sections.is_empty() {
            return Ok(0);
        }
        // Ordered by page so "last section that started at or before this page"
        // is a simple scan.
        let mut starts: Vec<(u32, String)> = section_start_pages
            .iter()
            .map(|(id, page)| (*page, id.clone()))
            .collect();
        starts.sort_by_key(|(page, _)| *page);

        let blocks = self.list_blocks_by_run(processing_run_id)?;
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let mut updated = 0usize;
        for block in blocks {
            let Some(page) = serde_json::from_str::<serde_json::Value>(&block.locator_json)
                .ok()
                .and_then(|v| v.get("page").and_then(|p| p.as_u64()))
                .map(|p| p as u32)
            else {
                continue;
            };
            let owning = starts
                .iter()
                .filter(|(start, _)| *start <= page)
                .max_by_key(|(start, _)| *start)
                .map(|(_, id)| id.clone());
            if let Some(section_id) = owning {
                tx.execute(
                    "UPDATE document_blocks SET section_id = ?2 WHERE id = ?1",
                    params![block.id, section_id],
                )?;
                updated += 1;
            }
        }
        tx.commit()?;
        Ok(updated)
    }

    pub fn list_sections(&self, material_id: &str) -> Result<Vec<DocumentSection>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT s.id,s.processing_run_id,s.parent_id,s.title,s.section_order,
                    (SELECT MIN(CAST(json_extract(b.locator_json,'$.page') AS INTEGER))
                       FROM document_blocks b WHERE b.section_id = s.id)
             FROM document_sections s
             JOIN processing_runs r ON r.id = s.processing_run_id
             JOIN material_versions v ON v.id = r.material_version_id
             WHERE v.material_id = ?1
             ORDER BY s.section_order",
        )?;
        let rows = stmt
            .query_map(params![material_id], |row| {
                Ok(DocumentSection {
                    id: row.get(0)?,
                    processing_run_id: row.get(1)?,
                    parent_id: row.get(2)?,
                    title: row.get(3)?,
                    order: row.get(4)?,
                    start_page: row.get::<_, Option<i64>>(5)?.map(|p| p.max(0) as u32),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    fn list_blocks_by_run(&self, processing_run_id: &str) -> Result<Vec<MaterialBlock>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,processing_run_id,block_type,content,locator_json,block_order
             FROM document_blocks WHERE processing_run_id = ?1 ORDER BY block_order",
        )?;
        let rows = stmt
            .query_map(params![processing_run_id], |row| {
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

    /// Hybrid search over every material's blocks (used by the Agent context).
    pub fn search_block_hits(&self, query: &str, limit: usize) -> Result<Vec<BlockHit>> {
        self.search_block_hits_in(None, query, limit)
    }

    /// Hybrid full-text search over material blocks.
    ///
    /// * query length >= [`FTS_MIN_CHARS`] → FTS5 trigram, BM25 ranked, snippet
    ///   with `[highlight]`.
    /// * shorter → `LIKE`. This is not an optimisation fallback: trigram
    ///   **cannot** match a 2-character CJK term at all.
    ///
    /// `Some(material_id)` is what the reader's search bar wants: a hit carries
    /// only a page number, which is meaningless without knowing which book it
    /// came from.
    pub fn search_block_hits_in(
        &self,
        material_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<BlockHit>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.max(1) as i64;
        let chars = q.chars().count();

        if chars >= FTS_MIN_CHARS {
            match self.search_blocks_fts(material_id, q, limit) {
                Ok(hits) if !hits.is_empty() => return Ok(hits),
                // A very short but >=3-char query can still miss in trigram
                // (e.g. punctuation-heavy); fall through rather than return
                // an empty result the user cannot explain.
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!("FTS5 查询失败，回落 LIKE: {e}");
                }
            }
        }
        self.search_blocks_like(material_id, q, limit)
    }

    /// Rebuild the block full-text index from `document_blocks`.
    ///
    /// The FTS table is external-content, so it holds no text of its own and is
    /// fully rebuildable. Triggers keep it in sync during normal operation; this
    /// is the repair path for the cases they cannot cover (an interrupted write,
    /// a restored backup, a rowid shuffle).
    pub fn rebuild_search_index(&self) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO document_blocks_fts(document_blocks_fts) VALUES('rebuild')",
            [],
        )?;
        Ok(())
    }

    fn search_blocks_fts(
        &self,
        material_id: Option<&str>,
        query: &str,
        limit: i64,
    ) -> Result<Vec<BlockHit>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT b.id,b.processing_run_id,b.block_type,b.content,b.locator_json,b.block_order,
                    snippet(document_blocks_fts, 0, '[', ']', '…', 12),
                    bm25(document_blocks_fts),
                    s.title,
                    v.material_id
             FROM document_blocks_fts
             JOIN document_blocks b ON b.rowid = document_blocks_fts.rowid
             JOIN processing_runs r ON r.id = b.processing_run_id
             JOIN material_versions v ON v.id = r.material_version_id
             LEFT JOIN document_sections s ON s.id = b.section_id
             WHERE document_blocks_fts MATCH ?1
               AND (?2 IS NULL OR v.material_id = ?2)
             ORDER BY bm25(document_blocks_fts)
             LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![quote_fts_query(query), material_id, limit], |row| {
                let block = MaterialBlock {
                    id: row.get(0)?,
                    processing_run_id: row.get(1)?,
                    block_type: row.get(2)?,
                    content: row.get(3)?,
                    locator_json: row.get(4)?,
                    block_order: row.get(5)?,
                };
                let snippet: String = row.get(6)?;
                let score: f64 = row.get(7)?;
                let section_title: Option<String> = row.get(8)?;
                Ok(BlockHit {
                    page: page_of(&block.locator_json),
                    block,
                    material_id: row.get(9)?,
                    section_title,
                    snippet,
                    score: Some(score),
                    matched_by: SearchMode::FullText,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    fn search_blocks_like(
        &self,
        material_id: Option<&str>,
        query: &str,
        limit: i64,
    ) -> Result<Vec<BlockHit>> {
        let pattern = like_pattern(query);
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT b.id,b.processing_run_id,b.block_type,b.content,b.locator_json,b.block_order,
                    s.title,
                    v.material_id
             FROM document_blocks b
             JOIN processing_runs r ON r.id = b.processing_run_id
             JOIN material_versions v ON v.id = r.material_version_id
             LEFT JOIN document_sections s ON s.id = b.section_id
             WHERE b.content LIKE ?1 ESCAPE '\\' COLLATE NOCASE
               AND (?2 IS NULL OR v.material_id = ?2)
             ORDER BY b.block_order
             LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![pattern, material_id, limit], |row| {
                let block = MaterialBlock {
                    id: row.get(0)?,
                    processing_run_id: row.get(1)?,
                    block_type: row.get(2)?,
                    content: row.get(3)?,
                    locator_json: row.get(4)?,
                    block_order: row.get(5)?,
                };
                let section_title: Option<String> = row.get(6)?;
                let snippet = make_snippet(block.content.as_deref().unwrap_or(""), query);
                Ok(BlockHit {
                    page: page_of(&block.locator_json),
                    block,
                    material_id: row.get(7)?,
                    section_title,
                    snippet,
                    score: None,
                    matched_by: SearchMode::Substring,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

fn page_of(locator_json: &str) -> Option<u32> {
    serde_json::from_str::<serde_json::Value>(locator_json)
        .ok()
        .and_then(|v| v.get("page").and_then(|p| p.as_u64()))
        .map(|p| p as u32)
}

/// Wrap the query as an FTS5 string literal so user input cannot inject
/// operators (`AND`, `NEAR`, `*`, `:`) and break the query.
fn quote_fts_query(query: &str) -> String {
    format!("\"{}\"", query.replace('"', "\"\""))
}

/// LIKE fallback has no snippet() support, so build one by hand.
fn make_snippet(text: &str, query: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let needle: Vec<char> = query.chars().collect();
    if needle.is_empty() || chars.is_empty() {
        return String::new();
    }
    let hit = chars
        .windows(needle.len())
        .position(|w| w.iter().eq(needle.iter()));
    let Some(hit) = hit else {
        return chars.iter().take(60).collect();
    };
    let start = hit.saturating_sub(20);
    let end = (hit + needle.len() + 20).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..hit]);
    out.push('[');
    out.extend(&chars[hit..hit + needle.len()]);
    out.push(']');
    out.extend(&chars[hit + needle.len()..end]);
    if end < chars.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod search_tests {
    use super::*;

    struct Fixture {
        store: Store,
        dir: PathBuf,
        material_id: String,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn fixture() -> Fixture {
        let dir = std::env::temp_dir().join(format!("ueberneon-search-{}", new_id("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let ws = crate::filesystem::Workspace::open(&dir).unwrap();
        let store = Store::open(ws).unwrap();

        let material_id = Store::next_id("material");
        let (material, version) = store
            .create_material(
                &material_id,
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/x/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "cafe",
                },
            )
            .unwrap();
        let run = store
            .start_processing_run(&version.id, "test", None)
            .unwrap();

        // Chapters, then pages, like a real book.
        let sections = store
            .insert_sections(
                &run,
                &[
                    (Some("第 1 章 向量空间".into()), None),
                    (Some("第 2 章 线性映射".into()), None),
                ],
            )
            .unwrap();

        let pages: [&str; 4] = [
            "第1章 向量空间：设 V 是一个向量空间，其中的元素称为向量。",
            "第1章 向量空间：线性组合与线性无关是向量空间的基本概念。",
            "第2章 线性映射：设 T: V → W 满足加法性和数乘性，则称 T 为线性映射。",
            "第2章 线性映射：线性映射的核与像都是子空间，这是秩-零化度定理的基础。",
        ];
        for (i, text) in pages.iter().enumerate() {
            store
                .add_block(
                    &run,
                    "page",
                    Some(text),
                    &format!(r#"{{"type":"pdf","page":{}}}"#, i + 1),
                    i as i64,
                )
                .unwrap();
        }

        store
            .assign_blocks_to_sections(
                &run,
                &sections,
                &[(sections[0].id.clone(), 1), (sections[1].id.clone(), 3)],
            )
            .unwrap();

        Fixture {
            store,
            dir,
            material_id: material.id,
        }
    }

    #[test]
    fn sections_are_extracted_and_blocks_assigned() {
        let f = fixture();
        let sections = f.store.list_sections(&f.material_id).unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].title.as_deref(), Some("第 1 章 向量空间"));
        assert_eq!(sections[0].start_page, Some(1));
        assert_eq!(sections[1].start_page, Some(3));

        // Page 2 (before chapter 2 starts) belongs to chapter 1.
        let blocks = f.store.list_blocks(&f.material_id).unwrap();
        let page2 = blocks
            .iter()
            .find(|b| b.locator_json.contains("\"page\":2"))
            .unwrap();
        let section_id: Option<String> = f.store.with_conn(|conn| {
            conn.query_row(
                "SELECT section_id FROM document_blocks WHERE id = ?1",
                [&page2.id],
                |r| r.get(0),
            )
            .unwrap()
        });
        assert_eq!(section_id, Some(sections[0].id.clone()));
    }

    #[test]
    fn long_query_uses_ranked_full_text_search() {
        let f = fixture();
        let hits = f.store.search_block_hits("线性映射", 10).unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].matched_by, SearchMode::FullText);
        assert!(hits[0].score.is_some(), "FTS5 must produce a BM25 score");
        // Snippet marks the match for highlighting.
        assert!(
            hits[0].snippet.contains("[线性映射]"),
            "snippet should highlight: {}",
            hits[0].snippet
        );
        // Each hit knows its page and chapter, so the UI can jump there.
        // BM25 decides which of pages 3/4 ranks first — both are valid.
        let pages: Vec<Option<u32>> = hits.iter().map(|h| h.page).collect();
        assert!(pages.contains(&Some(3)), "expected page 3 in {pages:?}");
        assert!(pages.contains(&Some(4)), "expected page 4 in {pages:?}");
        for hit in &hits {
            assert_eq!(
                hit.section_title.as_deref(),
                Some("第 2 章 线性映射"),
                "all hits are from chapter 2"
            );
        }
    }

    /// The reason the fallback exists: trigram cannot match 2-character CJK.
    #[test]
    fn short_cjk_query_falls_back_to_substring_search() {
        let f = fixture();

        // Guard the premise: the trigram index really does fail here.
        let raw_fts = f
            .store
            .search_blocks_fts(None, "空间", 10)
            .map(|h| h.len())
            .unwrap_or(0);
        assert_eq!(raw_fts, 0, "trigram must not match a 2-char CJK query");

        // And the public API still returns correct results.
        let hits = f.store.search_block_hits("空间", 10).unwrap();
        assert!(!hits.is_empty(), "2-char CJK query must still work");
        assert_eq!(hits[0].matched_by, SearchMode::Substring);
        assert!(hits[0].snippet.contains("[空间]"), "{}", hits[0].snippet);
    }

    #[test]
    fn fts_index_stays_in_sync_with_blocks() {
        let f = fixture();
        let before = f.store.search_block_hits("秩-零化度", 10).unwrap().len();
        assert!(before > 0);

        // Update a block's text; the trigger must remove the old terms.
        f.store.with_conn(|conn| {
            conn.execute(
                "UPDATE document_blocks SET content = '无关内容' WHERE locator_json LIKE '%\"page\":4%'",
                [],
            )
            .unwrap();
        });
        assert_eq!(
            f.store.search_block_hits("秩-零化度", 10).unwrap().len(),
            0,
            "stale FTS entries after UPDATE"
        );
        assert_eq!(f.store.search_block_hits("无关内容", 10).unwrap().len(), 1);
    }

    /// A page number is only a location once you know which book it is in.
    ///
    /// This is the regression for "search in book A, click a hit from book B,
    /// land on page N of book A".
    #[test]
    fn hits_carry_their_material_and_can_be_scoped() {
        let f = fixture();

        // A second material whose pages reuse the same numbers and the same
        // search term.
        let other_id = Store::next_id("material");
        let (other, other_version) = f
            .store
            .create_material(
                &other_id,
                "抽象代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/y/original.pdf",
                    file_name: "y.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "beef",
                },
            )
            .unwrap();
        let other_run = f
            .store
            .start_processing_run(&other_version.id, "test", None)
            .unwrap();
        f.store
            .add_block(
                &other_run,
                "page",
                Some("第1章 群：线性映射在这里不存在，但这句话提到过线性映射。"),
                r#"{"type":"pdf","page":1}"#,
                0,
            )
            .unwrap();

        // Global search sees both materials and labels each hit correctly.
        let all = f.store.search_block_hits("线性映射", 20).unwrap();
        let from_other = all.iter().filter(|h| h.material_id == other.id).count();
        let from_first = all
            .iter()
            .filter(|h| h.material_id == f.material_id)
            .count();
        assert!(from_other > 0, "expected a hit in the second material");
        assert!(from_first > 0, "expected a hit in the first material");

        // Scoped search returns only the second material — including through the
        // LIKE fallback, which has its own query.
        for query in ["线性映射", "群"] {
            let scoped = f
                .store
                .search_block_hits_in(Some(&other.id), query, 20)
                .unwrap();
            assert!(!scoped.is_empty(), "scoped query {query:?} found nothing");
            assert!(
                scoped.iter().all(|h| h.material_id == other.id),
                "scoped search leaked another material for {query:?}"
            );
        }

        // And scoping to an unknown material yields nothing rather than everything.
        let none = f
            .store
            .search_block_hits_in(Some("material-does-not-exist"), "线性映射", 20)
            .unwrap();
        assert!(none.is_empty(), "unknown material must not match rows");
    }

    /// The FTS index is derived data: losing it must be repairable without
    /// touching the material.
    #[test]
    fn the_full_text_index_can_be_rebuilt() {
        let f = fixture();
        let indexed = |store: &Store| -> usize {
            store
                .search_blocks_fts(None, "线性映射", 10)
                .map(|h| h.len())
                .unwrap_or(0)
        };
        assert!(indexed(&f.store) > 0);

        // Simulate a drifted index. `delete-all` is the FTS5 command for an
        // external-content table; a plain DELETE would consult the content table.
        f.store.with_conn(|conn| {
            conn.execute(
                "INSERT INTO document_blocks_fts(document_blocks_fts) VALUES('delete-all')",
                [],
            )
            .unwrap();
        });
        assert_eq!(indexed(&f.store), 0, "precondition: index is now empty");

        // A drifted index degrades to the substring fallback rather than
        // returning nothing at all.
        assert!(
            !f.store
                .search_block_hits("线性映射", 10)
                .unwrap()
                .is_empty()
        );

        f.store.rebuild_search_index().unwrap();
        assert!(
            indexed(&f.store) > 0,
            "rebuild must restore the index from document_blocks"
        );
    }

    /// `LIKE` treats `%` and `_` as wildcards and `\` as the escape character.
    /// All three must be neutralised, or a search for `50%` matches everything
    /// and `a\b` matches `ab`.
    #[test]
    fn like_wildcards_and_backslash_are_escaped() {
        assert_eq!(like_pattern("50%"), "%50\\%%");
        assert_eq!(like_pattern("a_b"), "%a\\_b%");
        assert_eq!(like_pattern("a\\b"), "%a\\\\b%");

        let s = Store::open_in_memory().unwrap();
        s.create_concept("增长率 50%", None, None).unwrap();
        s.create_concept("增长率 500%", None, None).unwrap();
        s.create_concept(r"反斜杠 a\b", None, None).unwrap();

        let hits = s.search_concepts("50%").unwrap();
        assert_eq!(
            hits.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(),
            vec!["增长率 50%"],
            "percent must be literal, not a wildcard"
        );

        // The alias lookup goes through the same escaping.
        let found = s.find_concept_by_title(r"反斜杠 a\b").unwrap();
        assert_eq!(found.map(|c| c.title), Some(r"反斜杠 a\b".to_string()));
        // `_` would otherwise match exactly one character.
        assert!(s.search_concepts("增长率 5_0%").unwrap().is_empty());
    }

    /// User input must not be able to inject FTS5 operators.
    #[test]
    fn query_operators_are_escaped_not_executed() {
        let f = fixture();
        for hostile in ["AND", "线性映射 OR 无关", "\"", "线性*", "NEAR(线性映射)"] {
            let hits = f.store.search_block_hits(hostile, 10);
            assert!(hits.is_ok(), "query {hostile:?} should not error: {hits:?}");
        }
        // A quoted phrase is treated as literal text, not as an operator.
        assert!(f.store.search_block_hits("线性映射 AND 核", 10).is_ok());
    }
}

// ── Analysis jobs & knowledge candidates (Progressive Ingestion) ───────────

/// A stored candidate together with what the UI needs to judge it:
/// how many text blocks back it, and the first page it appears on.
#[derive(Debug, Clone)]
pub struct CandidateRow {
    pub candidate: KnowledgeCandidate,
    pub evidence_count: i64,
    pub first_page: Option<u32>,
    pub section_title: Option<String>,
}

/// Result of applying extracted concepts, so the caller can report it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApplyOutcome {
    pub created: usize,
    pub updated: usize,
    pub matched_existing: usize,
    pub rejected_duplicates: usize,
}

impl Store {
    /// Latest parse run of a material — candidates hang off the run that
    /// produced the blocks they cite.
    pub fn latest_processing_run(&self, material_id: &str) -> Result<Option<String>> {
        let conn = self.conn();
        let id = conn
            .query_row(
                "SELECT r.id FROM processing_runs r
                 JOIN material_versions v ON v.id = r.material_version_id
                 WHERE v.material_id = ?1
                 ORDER BY r.started_at DESC LIMIT 1",
                params![material_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(id)
    }

    /// Map of `page -> block_id` for a material, used to attach evidence.
    pub fn block_ids_by_page(
        &self,
        material_id: &str,
    ) -> Result<std::collections::HashMap<u32, String>> {
        let blocks = self.list_blocks(material_id)?;
        let mut map = std::collections::HashMap::new();
        for block in blocks {
            if let Some(page) = page_of(&block.locator_json) {
                map.entry(page).or_insert(block.id);
            }
        }
        Ok(map)
    }

    // ── analysis_jobs ──────────────────────────────────────────────────────

    pub fn start_analysis_job(
        &self,
        material_id: &str,
        job_type: &str,
        depth: u32,
        target_section_id: Option<&str>,
    ) -> Result<String> {
        let id = new_id("job");
        self.conn().execute(
            "INSERT INTO analysis_jobs
                (id,material_id,job_type,depth_level,target_section_id,status,progress,started_at)
             VALUES (?1,?2,?3,?4,?5,'running',0,?6)",
            params![
                id,
                material_id,
                job_type,
                depth,
                target_section_id,
                ts(now())
            ],
        )?;
        Ok(id)
    }

    pub fn set_analysis_progress(&self, job_id: &str, progress: f64) -> Result<()> {
        self.conn().execute(
            "UPDATE analysis_jobs SET progress = ?2 WHERE id = ?1",
            params![job_id, progress],
        )?;
        Ok(())
    }

    pub fn finish_analysis_job(
        &self,
        job_id: &str,
        status: &str,
        result_json: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE analysis_jobs SET status = ?2, result_json = ?3, completed_at = ?4 WHERE id = ?1",
            params![job_id, status, result_json, ts(now())],
        )?;
        Ok(())
    }

    pub fn analysis_jobs(&self, material_id: &str) -> Result<Vec<(String, String, String, f64)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,job_type,status,COALESCE(progress,0) FROM analysis_jobs
             WHERE material_id = ?1 ORDER BY started_at DESC",
        )?;
        let rows = stmt
            .query_map(params![material_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── knowledge_candidates ───────────────────────────────────────────────

    /// Insert or update one candidate, keyed by `(material_id, title)`.
    ///
    /// Re-scanning a book must not duplicate candidates, and must not reset a
    /// candidate the user already accepted or rejected — that would silently
    /// undo their decisions.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_candidate(
        &self,
        material_id: &str,
        processing_run_id: &str,
        candidate_type: &str,
        title: &str,
        description: Option<&str>,
        confidence: Option<f64>,
        matched_concept_id: Option<&str>,
    ) -> Result<(KnowledgeCandidate, bool)> {
        let title = title.trim();
        if title.is_empty() {
            return Err(anyhow!("candidate title must not be empty"));
        }
        let existing: Option<(String, String)> = {
            let conn = self.conn();
            conn.query_row(
                "SELECT id,status FROM knowledge_candidates
                 WHERE material_id = ?1 AND title = ?2 COLLATE NOCASE",
                params![material_id, title],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        };

        if let Some((id, status)) = existing {
            // `proposed` belongs here too: a pending `create_concept` proposal is
            // an open decision. Re-scanning the material used to reset such a
            // candidate to `extracted`, so the review UI lost track of a
            // promotion the user was in the middle of approving.
            let settled = matches!(status.as_str(), "accepted" | "rejected" | "proposed");
            let conn = self.conn();
            if settled {
                // Only refresh the description/confidence, leave the decision.
                conn.execute(
                    "UPDATE knowledge_candidates
                     SET description = COALESCE(?2, description), confidence = ?3, updated_at = ?4
                     WHERE id = ?1",
                    params![id, description, confidence, ts(now())],
                )?;
            } else {
                let new_status = if matched_concept_id.is_some() {
                    "matched"
                } else {
                    "extracted"
                };
                conn.execute(
                    "UPDATE knowledge_candidates
                     SET description = COALESCE(?2, description), confidence = ?3,
                         status = ?5, matched_concept_id = COALESCE(?6, matched_concept_id),
                         updated_at = ?4
                     WHERE id = ?1",
                    params![
                        id,
                        description,
                        confidence,
                        ts(now()),
                        new_status,
                        matched_concept_id
                    ],
                )?;
            }
            drop(conn);
            let candidate = self
                .get_candidate(&id)?
                .ok_or_else(|| anyhow!("candidate vanished: {id}"))?;
            return Ok((candidate, false));
        }

        let candidate = KnowledgeCandidate {
            id: new_id("cand"),
            material_id: material_id.to_string(),
            candidate_type: CandidateType::from_str_lossy(candidate_type),
            title: title.to_string(),
            description: description.map(|s| s.to_string()),
            confidence,
            status: if matched_concept_id.is_some() {
                CandidateStatus::Matched
            } else {
                CandidateStatus::Extracted
            },
            matched_concept_id: matched_concept_id.map(|s| s.to_string()),
            created_at: now(),
            updated_at: now(),
        };
        self.conn().execute(
            "INSERT INTO knowledge_candidates
                (id,material_id,processing_run_id,candidate_type,title,description,
                 confidence,status,matched_concept_id,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                candidate.id,
                candidate.material_id,
                processing_run_id,
                candidate.candidate_type.as_str(),
                candidate.title,
                candidate.description,
                candidate.confidence,
                candidate.status.as_str(),
                candidate.matched_concept_id,
                ts(candidate.created_at),
                ts(candidate.updated_at),
            ],
        )?;
        Ok((candidate, true))
    }

    pub fn get_candidate(&self, id: &str) -> Result<Option<KnowledgeCandidate>> {
        let conn = self.conn();
        let c = conn
            .query_row(
                "SELECT id,material_id,candidate_type,title,description,confidence,status,
                        matched_concept_id,created_at,updated_at
                 FROM knowledge_candidates WHERE id = ?1",
                params![id],
                row_to_candidate,
            )
            .optional()?;
        Ok(c)
    }

    pub fn set_candidate_status(
        &self,
        id: &str,
        status: CandidateStatus,
        matched_concept_id: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE knowledge_candidates
             SET status = ?2, matched_concept_id = COALESCE(?3, matched_concept_id), updated_at = ?4
             WHERE id = ?1",
            params![id, status.as_str(), matched_concept_id, ts(now())],
        )?;
        Ok(())
    }

    /// 全库「还没处理」的候选知识条数（`status = 'extracted'`）。
    ///
    /// 导航徽标要用一个**全局**数字：`list_candidates` 是按材料的，拿它当徽标
    /// 会只数当前这份书里的候选。这是一条 COUNT，走 `idx_candidates_material`
    /// 的 status 列；数据量在这个产品里始终是几千行级别。
    pub fn candidate_count(&self) -> Result<i64> {
        let conn = self.conn();
        let count = conn.query_row(
            "SELECT COUNT(*) FROM knowledge_candidates WHERE status = 'extracted'",
            [],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    /// Candidates of a material, open ones first, best-confidence first.
    pub fn list_candidates(&self, material_id: &str) -> Result<Vec<CandidateRow>> {
        let rows = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT c.id,c.material_id,c.candidate_type,c.title,c.description,c.confidence,
                        c.status,c.matched_concept_id,c.created_at,c.updated_at,
                        (SELECT COUNT(*) FROM candidate_evidence e WHERE e.candidate_id = c.id),
                        (SELECT MIN(CAST(json_extract(b.locator_json,'$.page') AS INTEGER))
                           FROM candidate_evidence e JOIN document_blocks b ON b.id = e.block_id
                          WHERE e.candidate_id = c.id),
                        (SELECT s.title
                           FROM candidate_evidence e
                           JOIN document_blocks b ON b.id = e.block_id
                           LEFT JOIN document_sections s ON s.id = b.section_id
                          WHERE e.candidate_id = c.id LIMIT 1)
                 FROM knowledge_candidates c
                 WHERE c.material_id = ?1
                 ORDER BY (c.status IN ('accepted','rejected')) ASC,
                          c.confidence DESC, c.title COLLATE NOCASE",
            )?;
            stmt.query_map(params![material_id], |row| {
                Ok((
                    row_to_candidate(row)?,
                    row.get::<_, i64>(10)?,
                    row.get::<_, Option<i64>>(11)?.map(|p| p.max(0) as u32),
                    row.get::<_, Option<String>>(12)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        Ok(rows
            .into_iter()
            .map(
                |(candidate, evidence_count, first_page, section_title)| CandidateRow {
                    candidate,
                    evidence_count,
                    first_page,
                    section_title,
                },
            )
            .collect())
    }

    /// Link a candidate to the block it was extracted from (idempotent).
    pub fn add_candidate_evidence(
        &self,
        candidate_id: &str,
        block_id: &str,
        evidence_type: &str,
    ) -> Result<bool> {
        let changed = self.conn().execute(
            "INSERT OR IGNORE INTO candidate_evidence (id,candidate_id,block_id,evidence_type,created_at)
             VALUES (?1,?2,?3,?4,?5)",
            params![new_id("cev"), candidate_id, block_id, evidence_type, ts(now())],
        )?;
        Ok(changed > 0)
    }

    /// Pages backing a candidate, for "show me where this came from".
    pub fn candidate_evidence_pages(&self, candidate_id: &str) -> Result<Vec<u32>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT CAST(json_extract(b.locator_json,'$.page') AS INTEGER)
             FROM candidate_evidence e
             JOIN document_blocks b ON b.id = e.block_id
             WHERE e.candidate_id = ?1 AND json_extract(b.locator_json,'$.page') IS NOT NULL
             ORDER BY 1",
        )?;
        let rows = stmt
            .query_map(params![candidate_id], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().map(|p| p.max(0) as u32).collect())
    }
}

fn row_to_candidate(row: &rusqlite::Row<'_>) -> rusqlite::Result<KnowledgeCandidate> {
    Ok(KnowledgeCandidate {
        id: row.get(0)?,
        material_id: row.get(1)?,
        candidate_type: CandidateType::from_str_lossy(&row.get::<_, String>(2)?),
        title: row.get(3)?,
        description: row.get(4)?,
        confidence: row.get(5)?,
        status: CandidateStatus::from_str_lossy(&row.get::<_, String>(6)?),
        matched_concept_id: row.get(7)?,
        created_at: parse_ts(&row.get::<_, String>(8)?),
        updated_at: parse_ts(&row.get::<_, String>(9)?),
    })
}

#[cfg(test)]
mod concurrency_tests {
    use super::*;
    use std::sync::Arc;

    /// Cross-thread access is *normal*: the Agent scan runs on a background
    /// thread while the UI thread reads. It must block, never panic.
    ///
    /// (An earlier `try_lock` implementation panicked here — this test is the
    /// regression guard for that.)
    #[test]
    fn contented_access_from_two_threads_blocks_instead_of_panicking() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let mut handles = Vec::new();
        for worker in 0..4 {
            let store = store.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..25 {
                    store
                        .create_concept(&format!("概念-{worker}-{i}"), None, None)
                        .expect("concurrent create must not fail");
                    store
                        .list_concepts()
                        .expect("concurrent read must not fail");
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker thread must not panic");
        }
        assert_eq!(store.list_concepts().unwrap().len(), 100);
    }

    /// Reentrancy on one thread is a bug, and must fail loudly instead of
    /// hanging the whole application.
    #[test]
    fn reentrant_access_is_detected_and_panics() {
        let store = Store::open_in_memory().unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            store.with_conn(|_| {
                // Nested acquisition while already holding the guard.
                store.with_conn(|_| ());
            });
        }));
        let err = result.expect_err("reentrant lock must panic");
        let msg = err
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        assert!(
            msg.contains("reentrant"),
            "panic message must explain the cause, got: {msg}"
        );

        // The flag must be cleared by unwinding, so the store stays usable.
        assert!(
            store.create_concept("恢复可用", None, None).is_ok(),
            "store must remain usable after a caught reentrancy panic"
        );
    }
}

// ── Chapter-scoped reading (Level 2) ───────────────────────────────────────

/// A candidate-to-candidate relation, as discovered inside one chapter.
#[derive(Debug, Clone, PartialEq)]
pub struct CandidateRelationRow {
    pub id: Id,
    pub source_candidate_id: Id,
    pub target_candidate_id: Id,
    pub source_title: String,
    pub target_title: String,
    pub relation_type: String,
    pub confidence: Option<f64>,
}

impl Store {
    /// Blocks belonging to one chapter, in reading order.
    pub fn blocks_in_section(&self, section_id: &str) -> Result<Vec<MaterialBlock>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,processing_run_id,block_type,content,locator_json,block_order
             FROM document_blocks WHERE section_id = ?1 ORDER BY block_order",
        )?;
        let rows = stmt
            .query_map(params![section_id], |row| {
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

    pub fn get_section(&self, section_id: &str) -> Result<Option<DocumentSection>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT s.id,s.processing_run_id,s.parent_id,s.title,s.section_order,
                        (SELECT MIN(CAST(json_extract(b.locator_json,'$.page') AS INTEGER))
                           FROM document_blocks b WHERE b.section_id = s.id)
                 FROM document_sections s WHERE s.id = ?1",
                params![section_id],
                |row| {
                    Ok(DocumentSection {
                        id: row.get(0)?,
                        processing_run_id: row.get(1)?,
                        parent_id: row.get(2)?,
                        title: row.get(3)?,
                        order: row.get(4)?,
                        start_page: row.get::<_, Option<i64>>(5)?.map(|p| p.max(0) as u32),
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Insert a candidate→candidate relation (idempotent on the triple).
    pub fn add_candidate_relation(
        &self,
        source_candidate_id: &str,
        target_candidate_id: &str,
        relation_type: &str,
        confidence: Option<f64>,
    ) -> Result<bool> {
        if source_candidate_id == target_candidate_id {
            return Ok(false);
        }
        let changed = self.conn().execute(
            "INSERT INTO candidate_relations
                (id,source_candidate_id,target_candidate_id,relation_type,confidence,created_at)
             SELECT ?1,?2,?3,?4,?5,?6
             WHERE NOT EXISTS (
                SELECT 1 FROM candidate_relations
                 WHERE source_candidate_id = ?2 AND target_candidate_id = ?3
                   AND relation_type = ?4
             )",
            params![
                new_id("crel"),
                source_candidate_id,
                target_candidate_id,
                relation_type,
                confidence,
                ts(now())
            ],
        )?;
        Ok(changed > 0)
    }

    /// Candidate relations touching any candidate of this material.
    pub fn candidate_relations(&self, material_id: &str) -> Result<Vec<CandidateRelationRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT r.id,r.source_candidate_id,r.target_candidate_id,
                    s.title,t.title,r.relation_type,r.confidence
             FROM candidate_relations r
             JOIN knowledge_candidates s ON s.id = r.source_candidate_id
             JOIN knowledge_candidates t ON t.id = r.target_candidate_id
             WHERE s.material_id = ?1
             ORDER BY r.confidence DESC, s.title",
        )?;
        let rows = stmt
            .query_map(params![material_id], |row| {
                Ok(CandidateRelationRow {
                    id: row.get(0)?,
                    source_candidate_id: row.get(1)?,
                    target_candidate_id: row.get(2)?,
                    source_title: row.get(3)?,
                    target_title: row.get(4)?,
                    relation_type: row.get(5)?,
                    confidence: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Find a candidate of this material by title (case-insensitive).
    pub fn find_candidate_by_title(
        &self,
        material_id: &str,
        title: &str,
    ) -> Result<Option<KnowledgeCandidate>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT id,material_id,candidate_type,title,description,confidence,status,
                        matched_concept_id,created_at,updated_at
                 FROM knowledge_candidates
                 WHERE material_id = ?1 AND title = ?2 COLLATE NOCASE",
                params![material_id, title.trim()],
                row_to_candidate,
            )
            .optional()?;
        Ok(row)
    }

    /// Relations proposed by the Agent that await review.
    pub fn proposed_relation_count(&self) -> Result<i64> {
        let count = self.conn().query_row(
            "SELECT COUNT(*) FROM knowledge_relations WHERE status = 'proposed'",
            [],
            |r| r.get(0),
        )?;
        Ok(count)
    }
}

// ── Reviewing proposed relations ───────────────────────────────────────────

/// A proposed relation, resolved for review: concept titles instead of ids, and
/// the原文 pages that justify it.
#[derive(Debug, Clone)]
pub struct ProposedRelationRow {
    pub id: Id,
    pub source_id: Id,
    pub source_title: String,
    pub target_id: Id,
    pub target_title: String,
    pub relation_type: KnowledgeRelationType,
    pub confidence: Option<f64>,
    pub created_at: Timestamp,
    /// `(material_id, page)` pairs, so the reviewer can jump to the source.
    pub evidence: Vec<(Id, u32)>,
}

impl Store {
    /// Proposed relations with titles and evidence pages, newest first.
    pub fn list_proposed_relations(&self) -> Result<Vec<ProposedRelationRow>> {
        let rows = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT r.id,r.source_id,s.title,r.target_id,t.title,r.relation_type,
                        r.confidence,r.created_at
                 FROM knowledge_relations r
                 JOIN concepts s ON s.id = r.source_id
                 JOIN concepts t ON t.id = r.target_id
                 WHERE r.status = 'proposed'
                 ORDER BY r.created_at DESC",
            )?;
            stmt.query_map([], |row| {
                Ok(ProposedRelationRow {
                    id: row.get(0)?,
                    source_id: row.get(1)?,
                    source_title: row.get(2)?,
                    target_id: row.get(3)?,
                    target_title: row.get(4)?,
                    relation_type: KnowledgeRelationType::from_str_lossy(&row.get::<_, String>(5)?),
                    confidence: row.get(6)?,
                    created_at: parse_ts(&row.get::<_, String>(7)?),
                    evidence: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut out = Vec::with_capacity(rows.len());
        for mut relation in rows {
            relation.evidence = self.relation_evidence_pages(&relation.id)?;
            out.push(relation);
        }
        Ok(out)
    }

    /// `(material_id, page)` for each evidence block of a relation.
    pub fn relation_evidence_pages(&self, relation_id: &str) -> Result<Vec<(Id, u32)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT v.material_id, CAST(json_extract(b.locator_json,'$.page') AS INTEGER)
             FROM knowledge_relation_evidence e
             JOIN document_blocks b ON b.id = e.block_id
             JOIN processing_runs r ON r.id = b.processing_run_id
             JOIN material_versions v ON v.id = r.material_version_id
             WHERE e.relation_id = ?1
               AND json_extract(b.locator_json,'$.page') IS NOT NULL
             ORDER BY 2",
        )?;
        let rows = stmt
            .query_map(params![relation_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|(m, p)| (m, p.max(0) as u32))
            .collect())
    }

    pub fn proposed_relation_total(&self) -> Result<i64> {
        let count = self.conn().query_row(
            "SELECT COUNT(*) FROM knowledge_relations WHERE status = 'proposed'",
            [],
            |r| r.get(0),
        )?;
        Ok(count)
    }
}

// ── Agent conversations ────────────────────────────────────────────────────

/// 会话列表的一行。
#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    pub id: Id,
    pub title: String,
    pub updated_at: Timestamp,
    pub messages: i64,
}

/// One turn in a conversation.
#[derive(Debug, Clone)]
pub struct ChatMessageRecord {
    pub id: Id,
    pub role: String,
    /// 这一条 message 的内容。`user` 行就是用户敲的原话；检索结果不在这里，
    /// 它是紧跟其后的 `role="context"` 那一行。
    pub content: String,
    /// Sources this turn cites; stored as returned so chips stay clickable
    /// after a restart.
    pub citations_json: String,
    /// 轨迹就存在消息行里（照老库 `messages` 的做法，不另开表）：
    /// 思考、工具调用、以及 tool 结果与调用方的配对 id。
    pub reasoning: Option<String>,
    pub tool_calls_json: Option<String>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub created_at: Timestamp,
}

impl Store {
    /// 开一段新对话。会话**不挂材料**：材料是组请求时引入的上下文，可能几份，
    /// 不该在库里绑死一段对话（见 migration 0013）。
    pub fn new_session(&self, title: &str) -> Result<Id> {
        let id = new_id("session");
        self.create_session(&id, title)?;
        Ok(id)
    }

    /// 用调用方给的 id 建会话——「草稿对话」落库那一刻走这里。
    ///
    /// id 由界面侧先用 [`Store::next_id`] 算好：页签、偏好、消息都按它寻址，
    /// 真要落库时不能再换一个 id。已经存在就什么都不做（幂等），不覆盖标题。
    pub fn create_session(&self, id: &str, title: &str) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO agent_sessions (id,title,created_at,updated_at)
             VALUES (?1,?2,?3,?3)
             ON CONFLICT(id) DO NOTHING",
            params![id, title, ts(now())],
        )?;
        Ok(())
    }

    /// 库里有没有这个会话行。**只看库**：草稿对话的 id 这里必然是 `false`，
    /// 界面靠它区分「还没落库的草稿」与「重启后恢复的真会话」。
    pub fn session_exists(&self, session_id: &str) -> Result<bool> {
        let conn = self.conn();
        let found: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM agent_sessions WHERE id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    /// 写一条带轨迹的消息（思考 / 工具调用 / tool 结果）。
    ///
    /// 「上下文」视图直接读这张表，所以轨迹必须落在这里；不另开表，也不在内存里
    /// 留第二份（两份会漂）。形制照老库 `messages` 表：每条消息自己带
    /// `reasoning_content` 与 `tool_calls`。
    #[allow(clippy::too_many_arguments)]
    pub fn append_traced_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        citations_json: Option<&str>,
        reasoning: Option<&str>,
        tool_calls_json: Option<&str>,
        tool_call_id: Option<&str>,
        tool_name: Option<&str>,
    ) -> Result<ChatMessageRecord> {
        let record = ChatMessageRecord {
            id: new_id("msg"),
            role: role.to_string(),
            content: content.to_string(),
            citations_json: citations_json.unwrap_or("[]").to_string(),
            reasoning: reasoning.map(str::to_string),
            tool_calls_json: tool_calls_json.map(str::to_string),
            tool_call_id: tool_call_id.map(str::to_string),
            tool_name: tool_name.map(str::to_string),
            created_at: now(),
        };
        {
            let conn = self.conn();
            conn.execute(
                "INSERT INTO agent_messages
                   (id,session_id,role,content,citations_json,created_at,
                    reasoning_content,tool_calls_json,tool_call_id,tool_name)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    record.id,
                    session_id,
                    record.role,
                    record.content,
                    record.citations_json,
                    ts(record.created_at),
                    record.reasoning,
                    record.tool_calls_json,
                    record.tool_call_id,
                    record.tool_name,
                ],
            )?;
            conn.execute(
                "UPDATE agent_sessions SET updated_at = ?1 WHERE id = ?2",
                params![ts(now()), session_id],
            )?;
        }
        Ok(record)
    }

    /// 把引用挂到**最近一条** assistant 消息上。
    ///
    /// 引用是跑完才有的（模型回答里引了哪些来源），而消息是逐条落库的——
    /// 所以补一次更新，而不是把整轮重写一遍。
    pub fn attach_citations(&self, session_id: &str, citations_json: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE agent_messages SET citations_json = ?1
              WHERE id = (SELECT id FROM agent_messages
                           WHERE session_id = ?2 AND role = 'assistant'
                           ORDER BY created_at DESC, rowid DESC LIMIT 1)",
            params![citations_json, session_id],
        )?;
        Ok(())
    }

    /// 会话改名（页签标题回写：不然库里一排「新对话」）。
    pub fn rename_session(&self, session_id: &str, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Ok(());
        }
        self.conn().execute(
            "UPDATE agent_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, ts(now()), session_id],
        )?;
        Ok(())
    }

    /// 会话里的系统提示：**文本没变就不重复写**。
    ///
    /// 每问一次都写一遍同一段提示词只是噪音；"变过"这件事才值得留痕。
    /// 返回是否真的写了一行。
    pub fn ensure_system_message(&self, session_id: &str, text: &str) -> Result<bool> {
        let latest: Option<String> = {
            let conn = self.conn();
            conn.query_row(
                "SELECT content FROM agent_messages
                  WHERE session_id = ?1 AND role = 'system'
                  ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()?
        };
        if latest.as_deref() == Some(text) {
            return Ok(false);
        }
        self.append_message(session_id, "system", text, None)?;
        Ok(true)
    }

    pub fn append_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        citations_json: Option<&str>,
    ) -> Result<ChatMessageRecord> {
        let record = ChatMessageRecord {
            id: new_id("msg"),
            role: role.to_string(),
            content: content.to_string(),
            citations_json: citations_json.unwrap_or("[]").to_string(),
            reasoning: None,
            tool_calls_json: None,
            tool_call_id: None,
            tool_name: None,
            created_at: now(),
        };
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO agent_messages (id,session_id,role,content,citations_json,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                record.id,
                session_id,
                record.role,
                record.content,
                record.citations_json,
                ts(record.created_at),
            ],
        )?;
        tx.execute(
            "UPDATE agent_sessions SET updated_at = ?2 WHERE id = ?1",
            params![session_id, ts(record.created_at)],
        )?;
        tx.commit()?;
        Ok(record)
    }

    /// 删掉**整个会话**：会话行 + 它的全部消息。
    ///
    /// 消息靠 `agent_messages.session_id` 的 `ON DELETE CASCADE` 一起走——连接上
    /// 开了 `PRAGMA foreign_keys=ON`（见 `crate::sqlite`），所以不必手动删两遍。
    ///
    /// 返回 `Some(连带删掉的消息行数)`；会话不存在返回 `None`。**硬删，不可撤销。**
    ///
    /// 不用 `0` 表示"不存在"：空会话删掉也是 0 条消息，两者会混成一个值。
    pub fn delete_session(&self, session_id: &str) -> Result<Option<usize>> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let messages: i64 = tx.query_row(
            "SELECT COUNT(*) FROM agent_messages WHERE session_id = ?1",
            params![session_id],
            |r| r.get(0),
        )?;
        let removed = tx.execute(
            "DELETE FROM agent_sessions WHERE id = ?1",
            params![session_id],
        )?;
        tx.commit()?;
        Ok(if removed == 0 {
            None
        } else {
            Some(messages as usize)
        })
    }

    /// 从**某一轮**分叉：把会话开头到该轮结束的那一段复制进一个新会话。
    ///
    /// `anchor` 是该轮里任意一行的 id（对话里传提问那条）。轮次边界只定义一次
    /// （见 `round_bounds`）：回退到该轮的 `user`、往前带上紧邻的 `request`，
    /// 切点在本轮结束、下一轮开始之前。
    ///
    /// 为什么按轮而不是按条：assistant 的 `tool_calls` 与 `tool` 结果是**配对**的，
    /// 切在配对的中间会留下 provider 会拒的形状（见 `llm::repair::sanitize_tool_pairing`）。
    /// 原会话**一字不动**——分叉的用处就是"保留这段历史、从这儿另开一条线"。
    ///
    /// 消息按原 `created_at` 复制（顺序靠它排序），新会话的 `updated_at` 取当前时间，
    /// 所以分支在会话列表里排在最前。标题是 `原标题 · 分支`。
    ///
    /// 锚点不存在、或会话里没有可归的轮次时返回 `None`（不建空会话）。
    pub fn fork_session_at(&self, session_id: &str, anchor: &str) -> Result<Option<Id>> {
        let rows: Vec<(Id, String)> = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT id, role FROM agent_messages
                  WHERE session_id = ?1 ORDER BY created_at, rowid",
            )?;
            stmt.query_map(params![session_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        // 用这一轮的**结束**当切点；起点永远是会话开头（分叉不是只复制那一轮）。
        let Some((_, end)) = round_bounds(&rows, anchor) else {
            return Ok(None);
        };
        let copied_ids: Vec<&str> = rows[..end].iter().map(|(id, _)| id.as_str()).collect();

        let source_title: Option<String> = {
            let conn = self.conn();
            conn.query_row(
                "SELECT title FROM agent_sessions WHERE id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()?
        };
        let Some(source_title) = source_title else {
            return Ok(None);
        };
        let source_title = source_title.trim();
        let title = if source_title.is_empty() {
            "新对话 · 分支".to_string()
        } else {
            format!("{source_title} · 分支")
        };

        let fork_id = new_id("session");
        let at = now();
        {
            let conn = self.conn();
            let tx = conn.unchecked_transaction()?;
            // 会话不挂材料（migration 0013）：分支就是另一段对话。
            tx.execute(
                "INSERT INTO agent_sessions (id,title,created_at,updated_at)
                 VALUES (?1,?2,?3,?3)",
                params![fork_id, title, ts(at)],
            )?;
            for source_id in copied_ids {
                tx.execute(
                    "INSERT INTO agent_messages
                       (id,session_id,role,content,citations_json,created_at,
                        reasoning_content,tool_calls_json,tool_call_id,tool_name)
                     SELECT ?1,?2,role,content,citations_json,created_at,
                            reasoning_content,tool_calls_json,tool_call_id,tool_name
                       FROM agent_messages WHERE id = ?3",
                    params![new_id("msg"), fork_id, source_id],
                )?;
            }
            tx.commit()?;
        }
        Ok(Some(fork_id))
    }

    /// 会话列表：最近更新的在前。
    ///
    /// 只给「打开过哪些对话」用，所以带消息数——空会话（建了没问）也该看得见，
    /// 但一眼能看出它是空的。
    pub fn list_agent_sessions(&self, limit: usize) -> Result<Vec<SessionRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.title, s.updated_at,
                    (SELECT COUNT(*) FROM agent_messages m WHERE m.session_id = s.id)
               FROM agent_sessions s
              ORDER BY s.updated_at DESC
              LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.max(1) as i64], |row| {
                Ok(SessionRow {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    updated_at: parse_ts(&row.get::<_, String>(2)?),
                    messages: row.get::<_, i64>(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Full history of a session, oldest first.
    pub fn messages(&self, session_id: &str) -> Result<Vec<ChatMessageRecord>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,role,content,citations_json,created_at,
                    reasoning_content,tool_calls_json,tool_call_id,tool_name
             FROM agent_messages WHERE session_id = ?1 ORDER BY created_at, rowid",
        )?;
        let rows = stmt
            .query_map(params![session_id], |row| {
                Ok(ChatMessageRecord {
                    id: row.get(0)?,
                    role: row.get(1)?,
                    content: row.get(2)?,
                    citations_json: row.get(3)?,
                    created_at: parse_ts(&row.get::<_, String>(4)?),
                    reasoning: row.get(5)?,
                    tool_calls_json: row.get(6)?,
                    tool_call_id: row.get(7)?,
                    tool_name: row.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Drop a conversation (used when the user wants a clean slate).
    pub fn clear_session(&self, session_id: &str) -> Result<()> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM agent_messages WHERE session_id = ?1",
            params![session_id],
        )?;
        tx.execute(
            "UPDATE agent_sessions SET updated_at = ?2 WHERE id = ?1",
            params![session_id, ts(now())],
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// 消息角色。库里的 `role` 是自由文本（SQLite 没有枚举，老行里还有 `input`），
/// 这里把**新代码会写的**取值收在一处，免得各处拼字符串。
pub mod role {
    /// 系统提示：会话里只留"首份 + 变化过的那几份"。
    pub const SYSTEM: &str = "system";
    /// 这次的候选材料（`【候选材料】…`），紧跟在同一轮提问之前。
    pub const CONTEXT: &str = "context";
    /// 用户说的话（原话）。
    pub const USER: &str = "user";
    /// 模型说的话（可能带 reasoning / tool_calls）。
    pub const ASSISTANT: &str = "assistant";
    /// 工具返回。
    pub const TOOL: &str = "tool";
}

/// 锚点所在那一轮的边界：`[start, end)`。
///
/// 一轮 = `user` 行（前面紧跟 `request` 行时一起带上）到下一个 `user` / `request` 之前。
/// 锚点可以落在这一轮的任何一行上；落在 `request` 上的锚点属于它**下面**那一轮。
///
/// 只写一遍：以后再有"按轮做点什么"的需求也走它，两份实现迟早会漂成两种切法。
fn round_bounds(rows: &[(Id, String)], anchor: &str) -> Option<(usize, usize)> {
    let roles: Vec<&str> = rows.iter().map(|(_, role)| role.as_str()).collect();
    let pos = rows.iter().position(|(id, _)| id == anchor)?;
    // 轮次的开端是 `user`；`context` 是这次提问的检索结果，落在 `user` **之前**，
    // 所以锚在 `context` 上也归到它下面那一轮。
    let mut head = pos;
    while head > 0 && roles[head] != role::USER && roles[head] != role::CONTEXT {
        head -= 1;
    }
    let user_pos = if roles[head] == role::CONTEXT {
        (head..roles.len()).find(|&ix| roles[ix] == role::USER)?
    } else {
        head
    };
    if roles[user_pos] != role::USER {
        return None;
    }
    // 紧邻的 `context` / `system` 行属于这一轮：fork 时上下文要跟着走。
    let mut start = user_pos;
    while start > 0 && (roles[start - 1] == role::CONTEXT || roles[start - 1] == role::SYSTEM) {
        start -= 1;
    }
    // 下一轮的起点：下一条 `context`（它属于下一轮的检索结果）或 `user`。
    let mut end = roles.len();
    for (ix, role) in roles.iter().enumerate().skip(user_pos + 1) {
        if *role == role::USER || *role == role::CONTEXT {
            end = ix;
            break;
        }
    }
    Some((start, end))
}

/// Input for recording evidence.
pub struct NewEvidence<'a> {
    pub concept_id: &'a str,
    pub evidence_type: EvidenceType,
    pub content: &'a str,
    pub source_id: Option<&'a str>,
    pub ability: Option<Ability>,
    pub score: Option<f64>,
    pub confidence: Option<f64>,
    pub source_material_id: Option<&'a str>,
    pub source_block_id: Option<&'a str>,
}

// ── Learner dashboard ──────────────────────────────────────────────────────

/// One concept's learner snapshot, for the dashboard and the self-assessment
/// panel.
#[derive(Debug, Clone)]
pub struct LearnerRow {
    pub concept_id: Id,
    pub title: String,
    pub status: LearnerStatus,
    pub confidence: Option<f64>,
    pub abilities: Vec<AbilityScore>,
    pub evidence_count: i64,
    pub last_reviewed_at: Option<Timestamp>,
    pub next_review_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl LearnerRow {
    /// Has this concept ever been assessed? `false` means "no evidence yet",
    /// which is deliberately different from "weak".
    pub fn is_assessed(&self) -> bool {
        self.status != LearnerStatus::Unknown
            || !self.abilities.is_empty()
            || self.evidence_count > 0
    }

    /// Ability with a recorded score below 0.5. `None` scores are *not* weak —
    /// there is simply no evidence for them.
    pub fn weakest_ability(&self) -> Option<AbilityScore> {
        self.abilities
            .iter()
            .filter(|a| a.score.map(|s| s < 0.5).unwrap_or(false))
            .min_by(|a, b| {
                a.score
                    .partial_cmp(&b.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .cloned()
    }
}

#[derive(Debug, Clone, Default)]
pub struct LearnerOverview {
    pub assessed: usize,
    pub unassessed: usize,
    pub weak: usize,
    pub stale: usize,
    pub rows: Vec<LearnerRow>,
}

impl Store {
    /// Snapshot of every concept's learner state.
    ///
    /// One query, not one-per-concept: the dashboard reloads this on every
    /// visit, and the previous shape acquired the connection lock once per
    /// concept (N+1 round trips plus N re-locks). Abilities come back as
    /// extra rows for the same concept and are folded here — the LEFT JOIN
    /// keeps concepts that have no abilities at all.
    pub fn learner_overview(&self) -> Result<LearnerOverview> {
        let mut rows: Vec<LearnerRow> = Vec::new();
        {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT c.id, c.title, COALESCE(s.status,'unknown'), s.confidence,
                        s.last_reviewed_at, s.next_review_at, s.updated_at,
                        (SELECT COUNT(*) FROM learning_evidence e WHERE e.concept_id = c.id),
                        a.ability, a.score
                 FROM concepts c
                 LEFT JOIN learner_states s ON s.concept_id = c.id
                 LEFT JOIN learner_abilities a ON a.learner_state_id = s.id
                 WHERE c.status <> 'deprecated'
                 ORDER BY (s.last_reviewed_at IS NULL), s.last_reviewed_at DESC,
                          c.title COLLATE NOCASE, a.ability",
            )?;
            let mut cursor = stmt.query([])?;
            while let Some(row) = cursor.next()? {
                let concept_id: String = row.get(0)?;
                let ability = row
                    .get::<_, Option<String>>(8)?
                    .and_then(|name| ability_from_str(&name));
                let score: Option<f64> = row.get(9)?;

                // Rows for one concept are adjacent thanks to the ORDER BY.
                if let Some(last) = rows.last_mut()
                    && last.concept_id == concept_id
                {
                    if let Some(ability) = ability {
                        last.abilities.push(AbilityScore { ability, score });
                    }
                    continue;
                }

                rows.push(LearnerRow {
                    concept_id,
                    title: row.get(1)?,
                    status: status_from_str(&row.get::<_, String>(2)?),
                    confidence: row.get(3)?,
                    abilities: ability
                        .map(|ability| vec![AbilityScore { ability, score }])
                        .unwrap_or_default(),
                    evidence_count: row.get(7)?,
                    last_reviewed_at: row.get::<_, Option<String>>(4)?.map(|s| parse_ts(&s)),
                    next_review_at: row.get::<_, Option<String>>(5)?.map(|s| parse_ts(&s)),
                    updated_at: row.get::<_, Option<String>>(6)?.map(|s| parse_ts(&s)),
                });
            }
        }

        let now = chrono::Utc::now();
        let stale_before = now - chrono::Duration::days(30);
        let overview = LearnerOverview {
            assessed: rows.iter().filter(|r| r.is_assessed()).count(),
            unassessed: rows.iter().filter(|r| !r.is_assessed()).count(),
            weak: rows
                .iter()
                .filter(|r| r.weakest_ability().is_some())
                .count(),
            stale: rows
                .iter()
                .filter(|r| match r.last_reviewed_at {
                    Some(at) => at < stale_before,
                    // Assessed once but never dated counts as stale too.
                    None => r.is_assessed(),
                })
                .count(),
            rows,
        };
        Ok(overview)
    }

    /// Mark a state as reviewed now, and schedule the next review.
    pub fn mark_reviewed(&self, concept_id: &str, next_in_days: i64) -> Result<()> {
        let state_id = self.ensure_state(concept_id)?;
        let now = chrono::Utc::now();
        let next = now + chrono::Duration::days(next_in_days.max(1));
        self.conn().execute(
            "UPDATE learner_states SET last_reviewed_at = ?2, next_review_at = ?3,
                    updated_at = ?2 WHERE id = ?1",
            params![state_id, ts(now), ts(next)],
        )?;
        Ok(())
    }

    /// Clear one ability back to "no evidence" (distinct from score 0).
    pub fn clear_ability(&self, concept_id: &str, ability: Ability) -> Result<()> {
        let state_id = self.ensure_state(concept_id)?;
        self.conn().execute(
            "DELETE FROM learner_abilities WHERE learner_state_id = ?1 AND ability = ?2",
            params![state_id, ability.as_str()],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod learner_dashboard_tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn overview_separates_unassessed_from_weak() {
        let s = store();
        let untouched = s.create_concept("未接触概念", None, None).unwrap();
        let weak = s.create_concept("薄弱概念", None, None).unwrap();
        let strong = s.create_concept("已掌握概念", None, None).unwrap();

        // Untouched: no state at all.
        // Weak: has evidence, and one ability is low.
        s.set_learner_status(&weak.id, LearnerStatus::Understanding, Some(0.4))
            .unwrap();
        s.set_ability(&weak.id, Ability::Derive, Some(0.2)).unwrap();
        s.set_ability(&weak.id, Ability::Explain, Some(0.8))
            .unwrap();
        s.add_evidence(&weak.id, EvidenceType::Exercise, "练习做错", None)
            .unwrap();

        // Strong: one ability high, one unevaluated.
        s.set_learner_status(&strong.id, LearnerStatus::Proficient, Some(0.9))
            .unwrap();
        s.set_ability(&strong.id, Ability::Derive, Some(0.9))
            .unwrap();
        s.set_ability(&strong.id, Ability::Transfer, None).unwrap();

        let overview = s.learner_overview().unwrap();
        assert_eq!(overview.rows.len(), 3);
        assert_eq!(overview.assessed, 2);
        assert_eq!(overview.unassessed, 1);
        assert_eq!(overview.weak, 1, "only the low-scored ability counts");

        let row = |id: &str| {
            overview
                .rows
                .iter()
                .find(|r| r.concept_id == id)
                .unwrap()
                .clone()
        };
        assert!(!row(&untouched.id).is_assessed());
        let weak_row = row(&weak.id);
        assert!(weak_row.is_assessed());
        assert_eq!(
            weak_row.weakest_ability().map(|a| a.ability),
            Some(Ability::Derive)
        );
        // NULL is not weak.
        let strong_row = row(&strong.id);
        assert_eq!(strong_row.weakest_ability(), None);
        assert_eq!(strong_row.abilities.len(), 2);
    }

    #[test]
    fn null_ability_is_never_reported_as_weak_or_zero() {
        let s = store();
        let c = s.create_concept("某概念", None, None).unwrap();
        s.set_ability(&c.id, Ability::Apply, None).unwrap();

        let overview = s.learner_overview().unwrap();
        let row = overview.rows.iter().find(|r| r.concept_id == c.id).unwrap();
        let apply = row
            .abilities
            .iter()
            .find(|a| a.ability == Ability::Apply)
            .unwrap();
        assert_eq!(apply.score, None);
        assert_eq!(row.weakest_ability(), None, "no evidence is not weakness");
        assert_eq!(overview.weak, 0);
    }

    #[test]
    fn clearing_an_ability_returns_it_to_unevaluated() {
        let s = store();
        let c = s.create_concept("某概念", None, None).unwrap();
        s.set_ability(&c.id, Ability::Apply, Some(0.1)).unwrap();
        assert!(
            s.learner_overview().unwrap().rows[0]
                .weakest_ability()
                .is_some()
        );

        s.clear_ability(&c.id, Ability::Apply).unwrap();
        let row = &s.learner_overview().unwrap().rows[0];
        assert_eq!(row.weakest_ability(), None);
        assert!(
            row.abilities.iter().all(|a| a.score.is_some()),
            "cleared ability must be removed, not set to 0"
        );
    }

    #[test]
    fn review_dates_are_recorded_and_stale_ones_counted() {
        let s = store();
        let c = s.create_concept("某概念", None, None).unwrap();
        s.set_learner_status(&c.id, LearnerStatus::Understanding, Some(0.5))
            .unwrap();

        // Assessed but never dated → counts as stale.
        assert_eq!(s.learner_overview().unwrap().stale, 1);

        s.mark_reviewed(&c.id, 7).unwrap();
        let overview = s.learner_overview().unwrap();
        assert_eq!(overview.stale, 0, "freshly reviewed is not stale");
        let row = &overview.rows[0];
        assert!(row.last_reviewed_at.is_some());
        assert!(row.next_review_at.is_some());
        assert!(
            row.next_review_at > row.last_reviewed_at,
            "next review must be after last review"
        );
    }

    #[test]
    fn evidence_carries_ability_score_and_material_anchor() {
        let s = store();
        let c = s.create_concept("行列式", None, None).unwrap();
        s.add_evidence_full(NewEvidence {
            concept_id: &c.id,
            evidence_type: EvidenceType::Derivation,
            content: "独立推出 |A-λI|=0",
            source_id: None,
            ability: Some(Ability::Derive),
            score: Some(0.85),
            confidence: Some(0.9),
            source_material_id: Some("material-1"),
            source_block_id: Some("block-9"),
        })
        .unwrap();

        let evidence = s.list_evidence(&c.id).unwrap();
        assert_eq!(evidence.len(), 1);
        let e = &evidence[0];
        assert_eq!(e.evidence_type, EvidenceType::Derivation);
        assert_eq!(e.ability, Some(Ability::Derive));
        assert_eq!(e.score, Some(0.85));
        assert_eq!(e.confidence, Some(0.9));
        assert_eq!(e.source_material_id.as_deref(), Some("material-1"));
        assert_eq!(e.source_block_id.as_deref(), Some("block-9"));
    }

    /// Reading is the weakest evidence; transfer the strongest. This ordering is
    /// what stops "I skimmed it" from looking like mastery.
    #[test]
    fn evidence_weights_are_ordered_from_reading_to_transfer() {
        assert!(EvidenceType::Reading.weight() < EvidenceType::Exercise.weight());
        assert!(EvidenceType::Exercise.weight() < EvidenceType::Derivation.weight());
        assert!(EvidenceType::Derivation.weight() <= EvidenceType::Transfer.weight());
        assert_eq!(EvidenceType::Transfer.weight(), 1.0);
        // Every type is addressable by its stored string.
        for kind in EvidenceType::ALL {
            assert_eq!(EvidenceType::from_str_lossy(kind.as_str()), kind);
        }
    }
}

// ── Change proposals & derivations (Level 3) ───────────────────────────────

/// A pending (or decided) change to a curated page.
#[derive(Debug, Clone)]
pub struct ProposalRow {
    pub id: Id,
    pub proposal_type: String,
    pub status: ProposalStatus,
    pub page_id: Option<Id>,
    pub page_title: Option<String>,
    pub payload: serde_json::Value,
    pub base_version: Option<i64>,
    pub current_version: Option<i64>,
    pub created_at: Timestamp,
    pub reviewed_at: Option<Timestamp>,
    pub error: Option<String>,
}

impl ProposalRow {
    /// The page changed since the proposal was generated; applying it would
    /// silently discard the user's edits.
    pub fn is_stale(&self) -> bool {
        match (self.base_version, self.current_version) {
            (Some(base), Some(current)) => current != base,
            _ => false,
        }
    }
}

/// One block to insert, borrowed so callers do not clone their parse output.
pub struct NewBlock<'a> {
    pub block_type: &'a str,
    pub content: Option<&'a str>,
    pub locator_json: &'a str,
    pub block_order: i64,
}

/// 概念的一条依据：指向某个材料的某一段原文。
#[derive(Debug, Clone, PartialEq)]
pub struct ConceptEvidenceRow {
    pub block_id: String,
    pub material_id: String,
    pub material_title: String,
    /// 页码（`SourceLocator::Pdf.page`）。非 PDF 材料为 `None`。
    pub page: Option<u32>,
    /// 原文片段；扫描件在 OCR 之前为 `None` —— 显示成「页级依据（原文未解析）」。
    pub content: Option<String>,
}

/// Result of applying a proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyReport {
    pub page_id: Id,
    pub new_version: i64,
    pub derivations_saved: usize,
}

/// Result of undoing an applied proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct UndoReport {
    pub page_id: Id,
    /// Version the restore created (always one ahead).
    pub new_version: i64,
    /// Version the proposal had produced, i.e. what is being undone.
    pub restored_version: i64,
}

/// Result of applying a `create_concept` proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateConceptReport {
    pub concept_id: Id,
    pub page_id: Id,
}

impl Store {
    /// Create a proposal. `base_version` is the page version the content was
    /// generated from, so a later edit can be detected instead of overwritten.
    #[allow(clippy::too_many_arguments)]
    pub fn create_proposal(
        &self,
        proposal_type: &str,
        page_id: Option<&str>,
        payload: &serde_json::Value,
        base_version: Option<i64>,
        reason: &str,
    ) -> Result<Id> {
        let id = new_id("proposal");
        let mut payload = payload.clone();
        if let Some(map) = payload.as_object_mut() {
            map.insert(
                "reason".to_string(),
                serde_json::Value::String(reason.to_string()),
            );
        }
        self.conn().execute(
            "INSERT INTO change_proposals
                (id,proposal_type,status,payload_json,base_version,created_at,page_id)
             VALUES (?1,?2,'pending',?3,?4,?5,?6)",
            params![
                id,
                proposal_type,
                payload.to_string(),
                base_version,
                ts(now()),
                page_id
            ],
        )?;
        Ok(id)
    }

    /// Propose promoting a candidate into a formal concept + wiki page.
    ///
    /// The Agent may propose, never write: the concept is only created when the
    /// user applies the proposal. The candidate is marked `proposed` so it is
    /// clearly "in review" and not silently re-extracted.
    pub fn propose_concept_from_candidate(
        &self,
        candidate_id: &str,
        plan_id: Option<&str>,
        reason: &str,
    ) -> Result<Id> {
        let candidate = self
            .get_candidate(candidate_id)?
            .ok_or_else(|| anyhow!("候选知识不存在: {candidate_id}"))?;
        if candidate.status == CandidateStatus::Accepted {
            return Err(anyhow!("该候选已经晋升为概念"));
        }
        let body = candidate.description.clone().unwrap_or_default();
        let body = if body.trim().is_empty() {
            format!("# {}\n", candidate.title)
        } else {
            format!("# {}\n\n{}", candidate.title, body)
        };
        let payload = serde_json::json!({
            "candidate_id": candidate_id,
            "plan_id": plan_id,
            "title": candidate.title,
            "body": body,
        });
        let id = self.create_proposal("create_concept", None, &payload, None, reason)?;
        self.set_candidate_status(candidate_id, CandidateStatus::Proposed, None)?;
        Ok(id)
    }

    pub fn proposals(&self, only_pending: bool) -> Result<Vec<ProposalRow>> {
        let conn = self.conn();
        let sql = if only_pending {
            "SELECT p.id,p.proposal_type,p.status,p.payload_json,p.base_version,
                    p.created_at,p.reviewed_at,p.page_id,p.error,w.title,w.version
             FROM change_proposals p
             LEFT JOIN wiki_pages w ON w.id = p.page_id
             WHERE p.status = 'pending'
             ORDER BY p.created_at DESC"
        } else {
            "SELECT p.id,p.proposal_type,p.status,p.payload_json,p.base_version,
                    p.created_at,p.reviewed_at,p.page_id,p.error,w.title,w.version
             FROM change_proposals p
             LEFT JOIN wiki_pages w ON w.id = p.page_id
             ORDER BY p.created_at DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt
            .query_map([], row_to_proposal)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// One proposal by id.
    ///
    /// Queried directly rather than filtering `proposals(false)`: every apply
    /// path calls this, and reading (and deserialising) every proposal in the
    /// database to find one row is wasted work that grows with history.
    pub fn get_proposal(&self, id: &str) -> Result<Option<ProposalRow>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT p.id,p.proposal_type,p.status,p.payload_json,p.base_version,
                        p.created_at,p.reviewed_at,p.page_id,p.error,w.title,w.version
                 FROM change_proposals p
                 LEFT JOIN wiki_pages w ON w.id = p.page_id
                 WHERE p.id = ?1",
                params![id],
                row_to_proposal,
            )
            .optional()?;
        Ok(row)
    }

    /// Apply a proposal: write the page body (atomic file write first), then
    /// bump the version, save derivations and mark the proposal applied — all
    /// in one SQLite transaction. The single transaction is what prevents the
    /// crash window where the page changed but the proposal is still `pending`;
    /// that state would then look stale and refuse a re-apply.
    ///
    /// Refuses when the page moved on since the proposal was generated —
    /// overwriting a fresh user edit with stale model output is exactly the
    /// failure mode the proposal flow exists to prevent.
    pub fn apply_proposal(&self, id: &str) -> Result<ApplyReport> {
        let proposal = self
            .get_proposal(id)?
            .ok_or_else(|| anyhow!("提案不存在: {id}"))?;
        if proposal.status != ProposalStatus::Pending {
            return Err(anyhow!("提案已处理: {}", proposal.status.as_str()));
        }
        if proposal.is_stale() {
            let msg = format!(
                "页面已更新（提案基于 v{}，当前 v{}），请重新生成",
                proposal.base_version.unwrap_or(0),
                proposal.current_version.unwrap_or(0)
            );
            self.conn().execute(
                "UPDATE change_proposals SET status='conflict', error=?2 WHERE id=?1",
                params![id, msg],
            )?;
            return Err(anyhow!(msg));
        }

        let Some(page_id) = proposal.page_id.clone() else {
            return Err(anyhow!("提案没有关联页面"));
        };
        let body = proposal
            .payload
            .get("body")
            .and_then(|b| b.as_str())
            .ok_or_else(|| anyhow!("提案缺少 body"))?;
        let page = self
            .get_page(&page_id)?
            .ok_or_else(|| anyhow!("页面不存在: {page_id}"))?;
        let concept_id = page_concept_of(&page_id, self)?;

        // Keep the body being replaced: undo has to restore exactly what the
        // user had, and reconstructing it from a diff would be a guess.
        let previous_body = self.page_body(&page)?;

        // File first: Markdown is the authoritative body. Atomic temp+rename.
        // If the transaction below fails, the file is at most "one version
        // ahead" of the DB — re-applying is safe because the version only
        // moves inside the transaction.
        let abs = self.workspace.knowledge_dir().join(&page.path);
        let front = format!("---\nid: {}\ntitle: {}\n---\n\n", page.id, page.title);
        markdown::write_page_atomic(&abs, &format!("{front}{body}"))?;

        // One transaction for every DB write.
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let t = ts(now());
        tx.execute(
            "UPDATE wiki_pages SET version = version + 1, updated_at = ?2 WHERE id = ?1",
            params![page_id, t],
        )?;
        let new_version: i64 = tx.query_row(
            "SELECT version FROM wiki_pages WHERE id = ?1",
            params![page_id],
            |r| r.get(0),
        )?;

        // Derivations carried by the proposal become first-class records.
        let mut saved = 0usize;
        if let Some(derivations) = proposal
            .payload
            .get("derivations")
            .and_then(|d| d.as_array())
        {
            for derivation in derivations {
                if insert_derivation(&tx, &concept_id, Some(id), derivation)? {
                    saved += 1;
                }
            }
        }

        tx.execute(
            "UPDATE change_proposals
                SET status='applied', reviewed_at=?2, applied_version=?3, previous_body=?4
              WHERE id=?1 AND status='pending'",
            params![id, t, new_version, previous_body],
        )?;
        // The `AND status='pending'` above is the real guard, not the check at
        // the top of this function: that one reads through a separate query, so
        // two appliers (a second process, or a future caller off the UI thread)
        // can both pass it. Only one of them wins the row; the loser rolls the
        // whole transaction back so derivations are not duplicated and the page
        // version is not bumped twice.
        let claimed = tx.changes();
        if claimed == 0 {
            return Err(anyhow!("提案已被其它进程处理: {id}"));
        }
        tx.execute(
            "INSERT INTO audit_logs (id,operation,target_id,created_at)
             VALUES (?1,'apply_proposal',?2,?3)",
            params![new_id("audit"), id, t],
        )?;
        tx.commit()?;

        Ok(ApplyReport {
            page_id,
            new_version,
            derivations_saved: saved,
        })
    }

    pub fn reject_proposal(&self, id: &str) -> Result<()> {
        let affected = self.conn().execute(
            "UPDATE change_proposals SET status='rejected', reviewed_at=?2
             WHERE id=?1 AND status='pending'",
            params![id, ts(now())],
        )?;
        if affected == 0 {
            return Err(anyhow!("提案不存在或已处理: {id}"));
        }
        Ok(())
    }

    /// Undo an applied page proposal: put back the body it replaced.
    ///
    /// **Goes forward, never rewrites.** The restored body becomes a new version
    /// (v+1) rather than deleting the version the proposal created. Anything that
    /// read the applied version — a citation, a screenshot, the audit log — still
    /// refers to a version that exists.
    ///
    /// Refuses when the page moved on after the apply: the user edited it, and
    /// silently replacing their edit with an older body is exactly the class of
    /// mistake the proposal flow exists to prevent.
    pub fn undo_proposal(&self, id: &str) -> Result<UndoReport> {
        let (status, page_id, previous_body, applied_version) = {
            let conn = self.conn();
            conn.query_row(
                "SELECT status, page_id, previous_body, applied_version
                 FROM change_proposals WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| anyhow!("提案不存在: {id}"))?
        };

        if status != ProposalStatus::Applied.as_str() {
            return Err(anyhow!("只有已应用的提案可以撤销（当前状态：{}）", status));
        }
        let page_id = page_id.ok_or_else(|| anyhow!("提案没有关联页面"))?;
        let previous_body =
            previous_body.ok_or_else(|| anyhow!("提案没有保存应用前的正文，无法撤销"))?;
        let page = self
            .get_page(&page_id)?
            .ok_or_else(|| anyhow!("页面不存在: {page_id}"))?;
        if let Some(applied) = applied_version
            && page.version != applied
        {
            return Err(anyhow!(
                "页面在应用之后又被修改（应用时 v{applied}，现在 v{}），撤销会覆盖这些修改",
                page.version
            ));
        }

        let abs = self.workspace.knowledge_dir().join(&page.path);
        let front = format!("---\nid: {}\ntitle: {}\n---\n\n", page.id, page.title);
        markdown::write_page_atomic(&abs, &format!("{front}{previous_body}"))?;

        let t = ts(now());
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE wiki_pages SET version = version + 1, updated_at = ?2 WHERE id = ?1",
            params![page_id, t],
        )?;
        let new_version: i64 = tx.query_row(
            "SELECT version FROM wiki_pages WHERE id = ?1",
            params![page_id],
            |r| r.get(0),
        )?;
        let claimed = tx.execute(
            "UPDATE change_proposals SET status='reverted', reviewed_at=?2
             WHERE id=?1 AND status='applied'",
            params![id, t],
        )?;
        // Same guard shape as `apply_proposal`: the status check above reads a
        // separate query, so only the conditional UPDATE can actually claim the
        // row. Losing that race must roll the version bump back too.
        if claimed == 0 {
            return Err(anyhow!("提案已被其它进程处理: {id}"));
        }
        tx.execute(
            "INSERT INTO audit_logs (id,operation,target_id,created_at)
             VALUES (?1,'undo_proposal',?2,?3)",
            params![new_id("audit"), id, t],
        )?;
        tx.commit()?;

        Ok(UndoReport {
            page_id,
            new_version,
            restored_version: applied_version.unwrap_or(page.version),
        })
    }

    /// Apply a `create_concept` proposal atomically.
    ///
    /// Two media are involved (the Markdown body and SQLite), so one SQL
    /// transaction cannot cover both. The order that keeps the invariant safe:
    ///
    /// 1. **Write the Markdown body first** (atomic temp+rename). If anything
    ///    later fails, the leftover is an orphan *file* without a page row —
    ///    harmless and invisible, since the system reads pages from SQLite.
    /// 2. **Run every SQLite write in one transaction** — concept, page row,
    ///    page↔concept link, candidate status, plan re-point, proposal status,
    ///    audit — so the database is never left half-written.
    /// 3. On transaction failure, remove the file we just wrote (compensation).
    ///
    /// The opposite order (DB first, file second) is the one to avoid: a
    /// committed page row with no body file breaks "Markdown is the authority".
    pub fn apply_create_concept_proposal(&self, id: &str) -> Result<CreateConceptReport> {
        // ── Read phase: no writes. ──
        let proposal = self
            .get_proposal(id)?
            .ok_or_else(|| anyhow!("提案不存在: {id}"))?;
        if proposal.proposal_type != "create_concept" {
            return Err(anyhow!("不是创建概念的提案"));
        }
        if proposal.status != ProposalStatus::Pending {
            return Err(anyhow!("提案已处理: {}", proposal.status.as_str()));
        }
        let candidate_id = proposal
            .payload
            .get("candidate_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("提案缺少 candidate_id"))?
            .to_string();
        let plan_id = proposal
            .payload
            .get("plan_id")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let title = proposal
            .payload
            .get("title")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("提案缺少 title"))?
            .to_string();
        let body = proposal
            .payload
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let candidate = self
            .get_candidate(&candidate_id)?
            .ok_or_else(|| anyhow!("候选知识不存在: {candidate_id}"))?;

        // Concept: reuse an already-matched one, else a new id (the page file's
        // frontmatter needs the id before the transaction).
        let (concept_id, concept_is_new) = match &candidate.matched_concept_id {
            Some(cid) => {
                self.get_concept(cid)?
                    .ok_or_else(|| anyhow!("已匹配的概念不存在: {cid}"))?;
                (cid.clone(), false)
            }
            None => (new_id("concept"), true),
        };

        // Page: reuse the concept's existing page, else write a fresh body file.
        let existing_page = self.pages_for_concept(&concept_id)?.into_iter().next();
        let (page_id, page_is_new, new_file) = match &existing_page {
            Some(page) => (page.id.clone(), false, None),
            None => {
                let page_id = new_id("page");
                let rel_path = PathBuf::from("pages").join(format!("{page_id}.md"));
                let abs_path = self.workspace.knowledge_dir().join(&rel_path);
                let front = format!("---\nid: {page_id}\ntitle: {title}\n---\n\n");
                markdown::write_page_atomic(&abs_path, &format!("{front}{body}"))
                    .context("写入 Wiki 页面失败")?;
                (
                    page_id,
                    true,
                    Some((rel_path.to_string_lossy().to_string(), abs_path)),
                )
            }
        };

        // ── Write phase: one SQLite transaction for every DB write. ──
        let tx_outcome = (|| -> Result<CreateConceptReport> {
            let conn = self.conn();
            let tx = conn.unchecked_transaction()?;
            let t = ts(now());
            if concept_is_new {
                tx.execute(
                    "INSERT INTO concepts (id,title,description,domain,aliases,status,created_at,updated_at)
                     VALUES (?1,?2,?3,NULL,'[]',?5,?4,?4)",
                    params![
                        concept_id,
                        title,
                        candidate.description,
                        t,
                        ConceptStatus::Provisional.as_str()
                    ],
                )?;
            }
            // 晋升的语义只到"把候选的依据搬过来"，不替人做「转正式」。
            // 注意：这条 SQL 与 `copy_candidate_evidence` 是同一条语句——那边不能在这里
            // 复用，因为它要 `&self.conn()`，而本处已在事务里（重入会 panic，见 AGENTS §2.7）。
            // 改一处必须改两处。
            tx.execute(
                "INSERT OR IGNORE INTO concept_evidence (concept_id, block_id, created_at)
                 SELECT ?1, block_id, ?2 FROM candidate_evidence WHERE candidate_id = ?3",
                params![concept_id, t, candidate_id],
            )?;
            if page_is_new {
                tx.execute(
                    "INSERT INTO wiki_pages (id,title,path,page_type,status,version,created_at,updated_at)
                     VALUES (?1,?2,?3,'knowledge','active',1,?4,?4)",
                    params![
                        page_id,
                        title,
                        new_file.as_ref().map(|(p, _)| p.as_str()).unwrap_or(""),
                        t
                    ],
                )?;
            }
            tx.execute(
                "INSERT OR IGNORE INTO page_concepts (page_id,concept_id,relation_type)
                 VALUES (?1,?2,'describes')",
                params![page_id, concept_id],
            )?;
            tx.execute(
                "UPDATE knowledge_candidates SET status='accepted', matched_concept_id=?2, updated_at=?3
                 WHERE id=?1",
                params![candidate_id, concept_id, t],
            )?;
            if let Some(plan_id) = &plan_id {
                tx.execute(
                    "UPDATE plan_knowledge SET concept_id=?2, candidate_id=NULL, updated_at=?3
                     WHERE plan_id=?1 AND candidate_id=?4",
                    params![plan_id, concept_id, t, candidate_id],
                )?;
            }
            tx.execute(
                "UPDATE change_proposals SET status='applied', reviewed_at=?2
                 WHERE id=?1 AND status='pending'",
                params![id, t],
            )?;
            // Same guard as `apply_proposal`: the read-phase status check is not
            // atomic, so the update itself must be conditional. Losing here
            // rolls back the concept/page inserts above.
            if tx.changes() == 0 {
                return Err(anyhow!("提案已被其它进程处理: {id}"));
            }
            tx.execute(
                "INSERT INTO audit_logs (id,operation,target_id,created_at)
                 VALUES (?1,'apply_create_concept_proposal',?2,?3)",
                params![new_id("audit"), id, t],
            )?;
            tx.commit()?;
            Ok(CreateConceptReport {
                concept_id,
                page_id,
            })
        })();

        // ── Compensation: remove the file we wrote if the DB rejected us. ──
        match tx_outcome {
            Ok(report) => Ok(report),
            Err(e) => {
                if let Some((_, abs)) = &new_file {
                    let _ = std::fs::remove_file(abs);
                }
                Err(e)
            }
        }
    }

    /// Persist one derivation. Only structurally valid ones are stored, and the
    /// status starts at `unverified`: a model-written proof is not a proof.
    pub fn save_derivation(
        &self,
        concept_id: &str,
        proposal_id: Option<&str>,
        derivation: &serde_json::Value,
    ) -> Result<bool> {
        let conn = self.conn();
        insert_derivation(&conn, concept_id, proposal_id, derivation)
    }

    /// Derivations of a concept, newest first.
    pub fn derivations(&self, concept_id: &str) -> Result<Vec<serde_json::Value>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,premises_json,steps_json,conclusion,verification_status,created_at
             FROM derivations WHERE concept_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map(params![concept_id], |row| {
                Ok(serde_json::json!({
                    "id": row.get::<_, String>(0)?,
                    "premises": serde_json::from_str::<serde_json::Value>(
                        &row.get::<_, String>(1)?).unwrap_or_default(),
                    "steps": serde_json::from_str::<serde_json::Value>(
                        &row.get::<_, String>(2)?).unwrap_or_default(),
                    "conclusion": row.get::<_, String>(3)?,
                    "verification_status": row.get::<_, String>(4)?,
                    "created_at": row.get::<_, String>(5)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Record a verification verdict for a derivation (e.g. after a human
    /// checked it, or a CAS/Lean run confirmed it).
    pub fn set_derivation_status(
        &self,
        derivation_id: &str,
        status: &str,
        verifier: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE derivations SET verification_status=?2, verifier=?3 WHERE id=?1",
            params![derivation_id, status, verifier],
        )?;
        Ok(())
    }
}

/// Insert one derivation on an existing connection/transaction. Extracted so
/// `apply_proposal` can run it inside the same transaction as the version bump.
fn insert_derivation(
    conn: &Connection,
    concept_id: &str,
    proposal_id: Option<&str>,
    derivation: &serde_json::Value,
) -> Result<bool> {
    let steps = derivation
        .get("steps")
        .and_then(|s| s.as_array())
        .cloned()
        .unwrap_or_default();
    if steps.is_empty() {
        return Ok(false);
    }
    let conclusion = derivation
        .get("conclusion")
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();
    let premises = derivation
        .get("premises")
        .cloned()
        .unwrap_or_else(|| serde_json::Value::Array(Vec::new()));

    // The verdict, when present, comes from the verifier that ran during
    // generation. Absent → `unverified`, never a silent "verified".
    let status = derivation
        .get("verification_status")
        .and_then(|s| s.as_str())
        .filter(|s| {
            matches!(
                *s,
                "unverified" | "partially_verified" | "verified_algebraic" | "rejected"
            )
        })
        .unwrap_or("unverified");
    let verifier = derivation
        .get("verifier")
        .and_then(|v| v.as_str())
        .unwrap_or("none");

    conn.execute(
        "INSERT INTO derivations
            (id,concept_id,proposal_id,premises_json,steps_json,conclusion,
             verification_status,verifier,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            new_id("deriv"),
            concept_id,
            proposal_id,
            premises.to_string(),
            serde_json::Value::Array(steps).to_string(),
            conclusion,
            status,
            verifier,
            ts(now()),
        ],
    )?;
    Ok(true)
}

fn page_concept_of(page_id: &str, store: &Store) -> Result<String> {
    let concept = store.with_conn(|conn| {
        conn.query_row(
            "SELECT concept_id FROM page_concepts WHERE page_id = ?1 LIMIT 1",
            [page_id],
            |row| row.get::<_, String>(0),
        )
        .ok()
    });
    concept.ok_or_else(|| anyhow!("页面没有关联概念: {page_id}"))
}

#[cfg(test)]
mod proposal_tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    /// 全局待处理候选数：只数 `extracted`（还没人的决定的）。
    ///
    /// 一旦被「沉淀到 Wiki」（→ proposed）或拒绝（→ rejected），它就不再是待办，
    /// 所以徽标不该把它算进去。
    #[test]
    fn candidate_count_only_counts_undecided_ones() {
        let s = store();
        let material_id = Store::next_id("material");
        let (material, version) = s
            .create_material(
                &material_id,
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/m/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "cc1",
                },
            )
            .unwrap();
        let run = s.start_processing_run(&version.id, "test", None).unwrap();
        assert_eq!(s.candidate_count().unwrap(), 0);

        let (kept, _) = s
            .upsert_candidate(
                &material.id,
                &run,
                "concept",
                "向量空间",
                None,
                Some(0.9),
                None,
            )
            .unwrap();
        s.upsert_candidate(
            &material.id,
            &run,
            "concept",
            "线性映射",
            None,
            Some(0.9),
            None,
        )
        .unwrap();
        assert_eq!(s.candidate_count().unwrap(), 2, "两条都还没人管");

        s.set_candidate_status(&kept.id, CandidateStatus::Rejected, None)
            .unwrap();
        assert_eq!(s.candidate_count().unwrap(), 1, "拒掉的不算待办");
    }

    fn page_with_concept(store: &Store) -> (String, String) {
        let concept = store.create_concept("特征值", None, None).unwrap();
        let page = store
            .create_page("特征值", "# 特征值\n\n原内容\n", "knowledge")
            .unwrap();
        store
            .link_page_concept(&page.id, &concept.id, "describes")
            .unwrap();
        (page.id, concept.id)
    }

    #[test]
    fn apply_writes_the_body_and_bumps_version() {
        let s = store();
        let (page_id, _) = page_with_concept(&s);
        let payload = serde_json::json!({"body": "# 特征值\n\n新的严格定义\n"});
        let id = s
            .create_proposal(
                "deepen_concept",
                Some(&page_id),
                &payload,
                Some(1),
                "Level 3 深度整理",
            )
            .unwrap();

        let report = s.apply_proposal(&id).unwrap();
        assert_eq!(report.new_version, 2);
        let page = s.get_page(&page_id).unwrap().unwrap();
        assert_eq!(page.version, 2);
        assert!(
            s.page_body(&page).unwrap().contains("新的严格定义"),
            "body must be written"
        );

        // Applying twice is refused.
        assert!(s.apply_proposal(&id).is_err());
    }

    /// One transaction for the whole parse: a 5400-page book used to pay 5400
    /// separate commits.
    #[test]
    fn blocks_are_inserted_in_one_batch_in_order() {
        let s = store();
        let (page_id, _) = page_with_concept(&s);
        let _ = page_id;
        let (material, version) = s
            .create_material(
                "mat-batch",
                "批量",
                "pdf",
                MaterialVersionInput {
                    original_path: "p/original.pdf",
                    file_name: "original.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "batch",
                },
            )
            .unwrap();
        let _ = material;
        let run = s.start_processing_run(&version.id, "test", None).unwrap();

        let rows: Vec<NewBlock<'_>> = (0..50)
            .map(|index| NewBlock {
                block_type: "page",
                content: Some("page text"),
                locator_json: "{\"type\":\"pdf\",\"page\":1,\"rect\":null}",
                block_order: index,
            })
            .collect();
        assert_eq!(s.add_blocks(&run, &rows).unwrap(), 50);
        assert_eq!(
            s.add_blocks(&run, &[]).unwrap(),
            0,
            "empty batch is a no-op"
        );

        let blocks = s.list_blocks_by_run(&run).unwrap();
        assert_eq!(blocks.len(), 50);
        let orders: Vec<i64> = blocks.iter().map(|b| b.block_order).collect();
        assert_eq!(orders, (0..50).collect::<Vec<_>>(), "order is preserved");
        assert!(blocks.iter().all(|b| b.locator_json.contains("pdf")));
    }

    /// A process that dies mid-import leaves `running`; only a startup sweep can
    /// close it, and it must not touch finished work.
    #[test]
    fn stale_runs_are_failed_and_finished_ones_untouched() {
        let s = store();
        let (_, version) = s
            .create_material(
                "mat-stale",
                "僵死",
                "pdf",
                MaterialVersionInput {
                    original_path: "p/original.pdf",
                    file_name: "original.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "stale",
                },
            )
            .unwrap();
        let stale = s.start_processing_run(&version.id, "test", None).unwrap();
        let done = s.start_processing_run(&version.id, "test", None).unwrap();
        s.finish_processing_run(&done, ProcessingStatus::Completed, None)
            .unwrap();

        assert_eq!(
            s.fail_stale_runs().unwrap(),
            1,
            "only the running one flips"
        );
        let status_of = |id: &str| -> String {
            s.conn()
                .query_row(
                    "SELECT status FROM processing_runs WHERE id = ?1",
                    rusqlite::params![id],
                    |r| r.get(0),
                )
                .unwrap()
        };
        assert_eq!(status_of(&stale), "failed");
        assert_eq!(status_of(&done), "completed");
        assert_eq!(s.fail_stale_runs().unwrap(), 0, "second sweep is a no-op");
    }

    /// Undo puts the replaced body back — as a *new* version, so nothing that
    /// refers to the applied version starts pointing at content that changed
    /// under it.
    #[test]
    fn undo_restores_the_previous_body_as_a_new_version() {
        let s = store();
        let (page_id, _) = page_with_concept(&s);
        let before = {
            let page = s.get_page(&page_id).unwrap().unwrap();
            s.page_body(&page).unwrap()
        };
        let id = s
            .create_proposal(
                "deepen_concept",
                Some(&page_id),
                &serde_json::json!({"body": "# 特征值\n\nAgent 写的版本\n"}),
                Some(1),
                "r",
            )
            .unwrap();
        s.apply_proposal(&id).unwrap();

        let report = s.undo_proposal(&id).unwrap();
        assert_eq!(report.new_version, 3, "undo moves forward, not back");
        assert_eq!(report.restored_version, 2);

        let page = s.get_page(&page_id).unwrap().unwrap();
        assert_eq!(page.version, 3);
        let body = s.page_body(&page).unwrap();
        assert_eq!(body.trim_end(), before.trim_end(), "body must be restored");
        assert!(
            !body.contains("Agent 写的版本"),
            "the proposal body is gone"
        );

        let proposal = s.get_proposal(&id).unwrap().unwrap();
        assert_eq!(proposal.status, ProposalStatus::Reverted);

        // The audit trail keeps both decisions.
        let operations: Vec<String> = {
            let conn = s.conn();
            let mut stmt = conn
                .prepare("SELECT operation FROM audit_logs WHERE target_id = ?1 ORDER BY operation")
                .unwrap();
            stmt.query_map(rusqlite::params![id], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<String>>>()
                .unwrap()
        };
        assert_eq!(operations, vec!["apply_proposal", "undo_proposal"]);

        // Reverting twice is refused rather than flipping the page again.
        assert!(s.undo_proposal(&id).is_err());
    }

    /// If the user edited the page after the apply, undo would silently discard
    /// that edit — the same mistake as applying a stale proposal.
    #[test]
    fn undo_refuses_when_the_page_changed_after_applying() {
        let s = store();
        let (page_id, _) = page_with_concept(&s);
        let id = s
            .create_proposal(
                "deepen_concept",
                Some(&page_id),
                &serde_json::json!({"body": "# 特征值\n\nAgent 写的版本\n"}),
                Some(1),
                "r",
            )
            .unwrap();
        s.apply_proposal(&id).unwrap();

        let page = s.get_page(&page_id).unwrap().unwrap();
        s.save_page_body(&page, "# 特征值\n\n用户在应用之后的手写内容\n")
            .unwrap();

        let err = s.undo_proposal(&id).unwrap_err().to_string();
        assert!(err.contains("又被修改"), "unexpected error: {err}");

        let page = s.get_page(&page_id).unwrap().unwrap();
        assert!(
            s.page_body(&page)
                .unwrap()
                .contains("用户在应用之后的手写内容"),
            "a refused undo must not touch the page"
        );
        assert_eq!(
            s.get_proposal(&id).unwrap().unwrap().status,
            ProposalStatus::Applied,
            "a refused undo leaves the proposal applied"
        );
    }

    #[test]
    fn undo_refuses_a_pending_proposal() {
        let s = store();
        let (page_id, _) = page_with_concept(&s);
        let id = s
            .create_proposal(
                "deepen_concept",
                Some(&page_id),
                &serde_json::json!({"body": "x"}),
                Some(1),
                "r",
            )
            .unwrap();
        let err = s.undo_proposal(&id).unwrap_err().to_string();
        assert!(err.contains("只有已应用"), "unexpected error: {err}");
    }

    /// The failure mode the proposal flow exists to prevent: model output based
    /// on v1 silently overwriting the user's v2 edit.
    #[test]
    fn apply_refuses_when_the_page_moved_on() {
        let s = store();
        let (page_id, _) = page_with_concept(&s);
        let payload = serde_json::json!({"body": "基于 v1 的内容"});
        let id = s
            .create_proposal("deepen_concept", Some(&page_id), &payload, Some(1), "r")
            .unwrap();

        // User edits the page meanwhile.
        let page = s.get_page(&page_id).unwrap().unwrap();
        s.save_page_body(&page, "# 特征值\n\n用户手写的新内容\n")
            .unwrap();

        let err = s.apply_proposal(&id).unwrap_err().to_string();
        assert!(err.contains("已更新"), "unexpected error: {err}");

        // Content is untouched and the proposal is marked as conflicted.
        let page = s.get_page(&page_id).unwrap().unwrap();
        assert!(s.page_body(&page).unwrap().contains("用户手写的新内容"));
        let proposal = s.get_proposal(&id).unwrap().unwrap();
        assert_eq!(proposal.status, ProposalStatus::Conflict);
    }

    /// Applying a proposal is claimed by exactly one caller.
    ///
    /// Two `Store` handles on the same database stand for "a second process"
    /// (a repeated click is already serialised by the UI thread). The loser must
    /// fail *without* bumping the page version or duplicating derivations.
    #[test]
    fn a_proposal_can_only_be_applied_once_across_connections() {
        let dir = std::env::temp_dir().join(format!("ueberneon-proposal-{}", new_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = crate::filesystem::Workspace::open(&dir).unwrap();
        let a = Store::open(ws.clone()).unwrap();
        let b = Store::open(ws).unwrap();

        let concept = a.create_concept("特征值", None, None).unwrap();
        let page = a.create_page("特征值", "# 特征值\n", "knowledge").unwrap();
        a.link_page_concept(&page.id, &concept.id, "describes")
            .unwrap();
        let payload = serde_json::json!({
            "body": "# 特征值\n\n新内容\n",
            "derivations": [{
                "premises": ["Av = λv"],
                "steps": [{"statement": "det(A-λI)=0", "rule": "行列式为零"}],
                "conclusion": "λ 是特征值"
            }]
        });
        let id = a
            .create_proposal("deepen_concept", Some(&page.id), &payload, Some(1), "r")
            .unwrap();

        let first = a.apply_proposal(&id).expect("first apply wins");
        assert_eq!(first.new_version, 2);
        assert_eq!(first.derivations_saved, 1);

        let second = b.apply_proposal(&id);
        assert!(second.is_err(), "a second applier must be refused");

        // Nothing was applied twice.
        let page = b.get_page(&page.id).unwrap().unwrap();
        assert_eq!(page.version, 2, "version bumped exactly once");
        assert_eq!(
            b.derivations(&concept.id).unwrap().len(),
            1,
            "derivations must not be duplicated"
        );
        assert_eq!(
            b.get_proposal(&id).unwrap().unwrap().status,
            ProposalStatus::Applied
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reject_marks_the_proposal_and_keeps_the_page() {
        let s = store();
        let (page_id, _) = page_with_concept(&s);
        let payload = serde_json::json!({"body": "不要这个"});
        let id = s
            .create_proposal("deepen_concept", Some(&page_id), &payload, Some(1), "r")
            .unwrap();

        s.reject_proposal(&id).unwrap();
        assert!(s.proposals(true).unwrap().is_empty());
        let page = s.get_page(&page_id).unwrap().unwrap();
        assert_eq!(page.version, 1, "rejection must not touch the page");
        // Rejecting twice is an error, not a silent no-op.
        assert!(s.reject_proposal(&id).is_err());
    }

    #[test]
    fn proposal_carries_its_reason() {
        let s = store();
        let (page_id, _) = page_with_concept(&s);
        let payload = serde_json::json!({"body": "x"});
        let id = s
            .create_proposal(
                "deepen_concept",
                Some(&page_id),
                &payload,
                Some(1),
                "因为需要",
            )
            .unwrap();
        let proposal = s.get_proposal(&id).unwrap().unwrap();
        assert_eq!(
            proposal.payload.get("reason").and_then(|r| r.as_str()),
            Some("因为需要")
        );
    }

    /// Derivations start `unverified`. A model-written proof is a draft, not a
    /// proof — the status column is what keeps that distinction queryable.
    #[test]
    fn applying_saves_derivations_as_unverified() {
        let s = store();
        let (page_id, concept_id) = page_with_concept(&s);
        let payload = serde_json::json!({
            "body": "# 特征值\n\n含推导\n",
            "derivations": [{
                "premises": ["Av = λv"],
                "steps": [
                    {"statement": "det(A-λI)=0", "rule": "行列式为零"},
                    {"statement": "解出 λ", "rule": "特征方程"}
                ],
                "conclusion": "λ 是特征值"
            }]
        });
        let id = s
            .create_proposal("deepen_concept", Some(&page_id), &payload, Some(1), "r")
            .unwrap();
        let report = s.apply_proposal(&id).unwrap();
        assert_eq!(report.derivations_saved, 1);

        let derivations = s.derivations(&concept_id).unwrap();
        assert_eq!(derivations.len(), 1);
        assert_eq!(
            derivations[0]
                .get("verification_status")
                .and_then(|v| v.as_str()),
            Some("unverified")
        );
        assert_eq!(
            derivations[0].get("conclusion").and_then(|c| c.as_str()),
            Some("λ 是特征值")
        );
        assert_eq!(
            derivations[0]
                .get("steps")
                .and_then(|s| s.as_array())
                .map(|a| a.len()),
            Some(2)
        );
    }

    /// A "derivation" with no steps is not a derivation.
    #[test]
    fn empty_derivations_are_not_stored() {
        let s = store();
        let c = s.create_concept("x", None, None).unwrap();
        assert!(
            !s.save_derivation(&c.id, None, &serde_json::json!({"steps": []}))
                .unwrap()
        );
        assert!(s.derivations(&c.id).unwrap().is_empty());
    }

    #[test]
    fn derivation_status_can_be_recorded_with_a_verifier() {
        let s = store();
        let c = s.create_concept("x", None, None).unwrap();
        s.save_derivation(
            &c.id,
            None,
            &serde_json::json!({"steps": [{"statement": "s"}], "conclusion": "c"}),
        )
        .unwrap();
        let id = s.derivations(&c.id).unwrap()[0]
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string();

        s.set_derivation_status(&id, "verified", Some("human"))
            .unwrap();
        let after = &s.derivations(&c.id).unwrap()[0];
        assert_eq!(
            after.get("verification_status").and_then(|v| v.as_str()),
            Some("verified")
        );
    }

    /// Re-scanning a material must not undo a decision the user is in the
    /// middle of making.
    ///
    /// `propose_concept_from_candidate` marks the candidate `proposed` while the
    /// approval sits in the queue. A second scan used to flip it back to
    /// `extracted`, which made the pending promotion look lost.
    #[test]
    fn rescanning_keeps_a_candidate_that_is_under_review() {
        let s = store();
        let (material, version) = s
            .create_material(
                "mat",
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/mat/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "x",
                },
            )
            .unwrap();
        let run = s.start_processing_run(&version.id, "test", None).unwrap();
        let (candidate, _) = s
            .upsert_candidate(
                &material.id,
                &run,
                "concept",
                "线性映射",
                Some("向量空间之间的线性函数"),
                Some(0.9),
                None,
            )
            .unwrap();

        s.propose_concept_from_candidate(&candidate.id, None, "值得沉淀")
            .unwrap();
        assert_eq!(
            s.get_candidate(&candidate.id).unwrap().unwrap().status,
            CandidateStatus::Proposed
        );

        // The second scan sees the same title again.
        let (again, created) = s
            .upsert_candidate(
                &material.id,
                &run,
                "concept",
                "线性映射",
                Some("更精确的描述"),
                Some(0.95),
                None,
            )
            .unwrap();
        assert!(!created, "the candidate must be updated, not duplicated");
        assert_eq!(again.id, candidate.id);
        assert_eq!(
            again.status,
            CandidateStatus::Proposed,
            "a pending promotion must survive a re-scan"
        );
        // Refreshing the description is still allowed.
        assert_eq!(again.description.as_deref(), Some("更精确的描述"));
    }

    /// 造一份材料 + 一个段落块，返回 block_id（依据必须挂到真实块上）。
    fn block_for_evidence(s: &Store) -> String {
        let (_material, version) = s
            .create_material(
                "mat",
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/mat/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "x",
                },
            )
            .unwrap();
        let run = s
            .start_processing_run(&version.id, "test", Some("1"))
            .unwrap();
        s.add_block(
            &run,
            "paragraph",
            Some("线性映射保持加法"),
            r#"{"type":"pdf","page":42}"#,
            0,
        )
        .unwrap()
        .id
    }

    #[test]
    fn new_concepts_start_provisional() {
        let s = store();
        let c = s.create_concept("线性映射", None, None).unwrap();
        assert_eq!(
            c.status,
            ueberneon_domain::ConceptStatus::Provisional,
            "没有依据的新概念只能是暂定"
        );
    }

    #[test]
    fn deleting_a_concept_takes_its_evidence_with_it() {
        let s = store();
        let c = s.create_concept("线性映射", None, None).unwrap();
        let block = block_for_evidence(&s);
        s.add_concept_evidence(&c.id, &block).unwrap();
        assert_eq!(s.concept_evidence(&c.id).unwrap().len(), 1);

        s.conn()
            .execute("DELETE FROM concepts WHERE id = ?1", [&c.id])
            .unwrap();
        assert!(
            s.concept_evidence(&c.id).unwrap().is_empty(),
            "概念的 ON DELETE CASCADE 必须把它的依据一起带走"
        );
    }

    #[test]
    fn concept_evidence_rejects_an_unknown_block() {
        let s = store();
        let c = s.create_concept("线性映射", None, None).unwrap();
        assert!(
            s.add_concept_evidence(&c.id, "block-does-not-exist")
                .is_err(),
            "依据必须指向真实的段落块"
        );
    }

    #[test]
    fn promoting_without_evidence_is_refused() {
        let s = store();
        let c = s.create_concept("线性映射", None, None).unwrap();
        assert!(s.promote_concept_if_evidenced(&c.id).is_err());
        let after = s.get_concept(&c.id).unwrap().unwrap();
        assert_eq!(after.status, ueberneon_domain::ConceptStatus::Provisional);
    }

    #[test]
    fn promoting_with_evidence_switches_to_active() {
        let s = store();
        let c = s.create_concept("线性映射", None, None).unwrap();
        let block = block_for_evidence(&s);
        s.add_concept_evidence(&c.id, &block).unwrap();
        assert_eq!(s.concept_evidence(&c.id).unwrap().len(), 1);

        s.promote_concept_if_evidenced(&c.id).unwrap();
        let after = s.get_concept(&c.id).unwrap().unwrap();
        assert_eq!(after.status, ueberneon_domain::ConceptStatus::Active);
    }

    #[test]
    fn promoting_a_candidate_copies_evidence_and_stays_provisional() {
        let s = store();
        let (material, version) = s
            .create_material(
                "mat",
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/mat/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "x",
                },
            )
            .unwrap();
        let run = s
            .start_processing_run(&version.id, "test", Some("1"))
            .unwrap();
        let block = s
            .add_block(
                &run,
                "paragraph",
                Some("线性映射保持加法"),
                r#"{"type":"pdf","page":42}"#,
                0,
            )
            .unwrap();
        let (candidate, _) = s
            .upsert_candidate(
                &material.id,
                &run,
                "concept",
                "线性映射",
                Some("向量空间之间的线性函数"),
                Some(0.9),
                None,
            )
            .unwrap();
        s.add_candidate_evidence(&candidate.id, &block.id, "quote")
            .unwrap();

        let prop = s
            .propose_concept_from_candidate(&candidate.id, None, "晋升")
            .unwrap();
        let report = s.apply_create_concept_proposal(&prop).unwrap();

        let concept = s.get_concept(&report.concept_id).unwrap().unwrap();
        assert_eq!(
            concept.status,
            ueberneon_domain::ConceptStatus::Provisional,
            "晋升只复制依据，不替人做「转正式」"
        );
        let ev = s.concept_evidence(&concept.id).unwrap();
        assert_eq!(ev.len(), 1, "候选的依据必须跟着概念一起过来");
        assert_eq!(ev[0].block_id, block.id);
        assert_eq!(ev[0].material_title, "线性代数");
        assert_eq!(ev[0].page, Some(42));
    }

    #[test]
    fn create_concept_proposal_promotes_a_candidate_into_the_wiki() {
        let s = store();
        // A material with one candidate, as the scan flow would leave it.
        let (material, version) = s
            .create_material(
                "mat",
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/mat/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "x",
                },
            )
            .unwrap();
        let run = s.start_processing_run(&version.id, "test", None).unwrap();
        let (candidate, _) = s
            .upsert_candidate(
                &material.id,
                &run,
                "concept",
                "线性映射",
                Some("向量空间之间的线性函数"),
                Some(0.9),
                None,
            )
            .unwrap();

        // A plan references the candidate.
        let goal = ueberneon_domain::LearningGoal {
            topic: "线性代数".into(),
            description: None,
            outcomes: Vec::new(),
            constraints: ueberneon_domain::GoalConstraints::default(),
        };
        let plan = s
            .create_plan(
                "线性代数系统学习",
                None,
                &goal,
                ueberneon_domain::PlanStatus::Active,
            )
            .unwrap();
        s.add_plan_candidate(
            &plan.id,
            &candidate.id,
            ueberneon_domain::PlanKnowledgeRole::Target,
            0,
        )
        .unwrap();

        // Propose → apply.
        let prop = s
            .propose_concept_from_candidate(&candidate.id, Some(&plan.id), "晋升为正式概念")
            .unwrap();
        let report = s.apply_create_concept_proposal(&prop).unwrap();

        let concept = s.get_concept(&report.concept_id).unwrap().unwrap();
        assert_eq!(concept.title, "线性映射");
        let page = s.get_page(&report.page_id).unwrap().unwrap();
        assert!(s.page_body(&page).unwrap().contains("线性映射"));

        let candidate_after = s.get_candidate(&candidate.id).unwrap().unwrap();
        assert_eq!(
            candidate_after.status,
            ueberneon_domain::CandidateStatus::Accepted
        );
        assert_eq!(
            candidate_after.matched_concept_id.as_deref(),
            Some(concept.id.as_str())
        );

        // The plan now references the concept, not the candidate.
        let rows = s.plan_knowledge(&plan.id).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].concept_id.as_deref(), Some(concept.id.as_str()));
        assert_eq!(rows[0].candidate_id, None);

        // Applying twice is refused.
        assert!(s.apply_create_concept_proposal(&prop).is_err());
    }

    /// A candidate already matched to an existing concept must not spawn a
    /// duplicate page — the existing page is reused.
    #[test]
    fn create_concept_proposal_reuses_an_existing_page() {
        let s = store();
        let (material, version) = s
            .create_material(
                "mat",
                "线性代数",
                "pdf",
                MaterialVersionInput {
                    original_path: "materials/originals/mat/original.pdf",
                    file_name: "x.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1,
                    sha256: "x",
                },
            )
            .unwrap();
        let run = s.start_processing_run(&version.id, "test", None).unwrap();

        // Concept + page already exist.
        let concept = s.create_concept("线性映射", None, None).unwrap();
        let page = s
            .create_page("线性映射", "# 线性映射\n", "knowledge")
            .unwrap();
        s.link_page_concept(&page.id, &concept.id, "describes")
            .unwrap();

        // A candidate the scan matched to that concept.
        let (candidate, _) = s
            .upsert_candidate(
                &material.id,
                &run,
                "concept",
                "线性映射",
                Some("向量空间之间的线性函数"),
                Some(0.9),
                Some(&concept.id),
            )
            .unwrap();

        let goal = ueberneon_domain::LearningGoal {
            topic: "线性代数".into(),
            description: None,
            outcomes: Vec::new(),
            constraints: ueberneon_domain::GoalConstraints::default(),
        };
        let plan = s
            .create_plan("p", None, &goal, ueberneon_domain::PlanStatus::Active)
            .unwrap();
        s.add_plan_candidate(
            &plan.id,
            &candidate.id,
            ueberneon_domain::PlanKnowledgeRole::Target,
            0,
        )
        .unwrap();

        let prop = s
            .propose_concept_from_candidate(&candidate.id, Some(&plan.id), "r")
            .unwrap();
        let report = s.apply_create_concept_proposal(&prop).unwrap();

        // Same concept, no duplicate page.
        assert_eq!(report.concept_id, concept.id);
        assert_eq!(s.pages_for_concept(&concept.id).unwrap().len(), 1);

        // Candidate accepted + plan re-pointed to the concept.
        let candidate_after = s.get_candidate(&candidate.id).unwrap().unwrap();
        assert_eq!(
            candidate_after.status,
            ueberneon_domain::CandidateStatus::Accepted
        );
        let rows = s.plan_knowledge(&plan.id).unwrap();
        assert_eq!(rows[0].concept_id.as_deref(), Some(concept.id.as_str()));
    }
}

#[cfg(test)]
mod derivation_verdict_tests {
    use super::*;

    #[test]
    fn derivation_status_comes_from_the_proposal() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_concept("x", None, None).unwrap();

        s.save_derivation(
            &c.id,
            None,
            &serde_json::json!({
                "steps": [{"statement": "s"}],
                "conclusion": "c",
                "verification_status": "verified_algebraic",
                "verifier": "sympy 1.14.0",
            }),
        )
        .unwrap();

        let row: (String, Option<String>) = s.with_conn(|conn| {
            conn.query_row(
                "SELECT verification_status, verifier FROM derivations WHERE concept_id = ?1",
                [&c.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        });
        assert_eq!(row.0, "verified_algebraic");
        assert_eq!(row.1.as_deref(), Some("sympy 1.14.0"));
    }

    /// An unknown or missing status must never become "verified".
    #[test]
    fn unknown_status_falls_back_to_unverified() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_concept("x", None, None).unwrap();
        for payload in [
            serde_json::json!({"steps": [{"statement": "s"}], "conclusion": "c"}),
            serde_json::json!({
                "steps": [{"statement": "s"}], "conclusion": "c",
                "verification_status": "probably_fine"
            }),
        ] {
            s.save_derivation(&c.id, None, &payload).unwrap();
        }
        let statuses: Vec<String> = s.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT verification_status FROM derivations WHERE concept_id = ?1")
                .unwrap();
            stmt.query_map([&c.id], |r| r.get::<_, String>(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        });
        assert_eq!(statuses, vec!["unverified", "unverified"]);
    }
}

#[cfg(test)]
mod folder_tests {
    use super::*;

    /// 一份最小材料：`materials` 一行 + `material_versions` 一行 + 磁盘上一个原件文件。
    fn material_with_original(s: &Store, title: &str) -> (String, String, std::path::PathBuf) {
        let id = Store::next_id("material");
        let rel = format!("materials/originals/{id}/original.pdf");
        let abs = s.workspace().root().join(&rel);
        std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
        std::fs::write(&abs, b"%PDF-1.4 original bytes").unwrap();
        s.create_material(
            &id,
            title,
            "pdf",
            MaterialVersionInput {
                original_path: &rel,
                file_name: "original.pdf",
                mime_type: Some("application/pdf"),
                file_size: 22,
                sha256: "feedface",
            },
        )
        .unwrap();
        (id, rel, abs)
    }

    #[test]
    fn material_moves_between_folders_and_back_to_unfiled() {
        let s = Store::open_in_memory().unwrap();
        let (material, _, _) = material_with_original(&s, "线性代数");
        let algebra = s.create_material_folder(None, "代数").unwrap();
        let linear = s.create_material_folder(Some(&algebra.id), "线性").unwrap();

        assert_eq!(s.material_folder_of(&material).unwrap(), None, "默认未分组");

        s.set_material_folder(&material, Some(&algebra.id)).unwrap();
        assert_eq!(
            s.material_folder_of(&material).unwrap(),
            Some(algebra.id.clone())
        );

        // 移到子分组：单父，不产生第二行。
        s.set_material_folder(&material, Some(&linear.id)).unwrap();
        assert_eq!(
            s.material_folder_of(&material).unwrap(),
            Some(linear.id.clone())
        );
        assert_eq!(s.material_folder_items().unwrap().len(), 1);

        // 退回未分组。
        s.set_material_folder(&material, None).unwrap();
        assert_eq!(s.material_folder_of(&material).unwrap(), None);
    }

    #[test]
    fn deleting_a_folder_keeps_the_material_and_its_original_file() {
        let s = Store::open_in_memory().unwrap();
        let (material, _, abs) = material_with_original(&s, "线性代数");
        let folder = s.create_material_folder(None, "代数").unwrap();
        s.set_material_folder(&material, Some(&folder.id)).unwrap();
        let before = s.material(&material).unwrap().unwrap();
        let version_before = s.latest_version(&material).unwrap().unwrap();

        s.delete_material_folder(&folder.id).unwrap();

        assert!(
            s.material(&material).unwrap().is_some(),
            "删分组不能删材料行"
        );
        assert_eq!(s.material(&material).unwrap().unwrap(), before);
        assert_eq!(
            s.latest_version(&material).unwrap().unwrap(),
            version_before
        );
        assert!(abs.exists(), "原件文件必须原地留着");
        assert_eq!(s.material_folder_of(&material).unwrap(), None, "退回未分组");
    }

    #[test]
    fn deleting_a_parent_group_takes_the_child_folder_but_not_its_materials() {
        let s = Store::open_in_memory().unwrap();
        let (material, _, _) = material_with_original(&s, "线性代数");
        let parent = s.create_material_folder(None, "代数").unwrap();
        let child = s.create_material_folder(Some(&parent.id), "线性").unwrap();
        s.set_material_folder(&material, Some(&child.id)).unwrap();

        s.delete_material_folder(&parent.id).unwrap();

        assert!(
            s.list_material_folders().unwrap().is_empty(),
            "子分组跟着父分组走"
        );
        assert!(s.material(&material).unwrap().is_some());
        assert_eq!(s.material_folder_of(&material).unwrap(), None);
    }

    #[test]
    fn a_folder_cannot_be_its_own_ancestor() {
        let s = Store::open_in_memory().unwrap();
        let a = s.create_material_folder(None, "A").unwrap();
        let b = s.create_material_folder(Some(&a.id), "B").unwrap();

        assert!(s.move_material_folder(&a.id, Some(&a.id)).is_err());
        let err = s.move_material_folder(&a.id, Some(&b.id)).unwrap_err();
        assert!(format!("{err}").contains("子分组"), "错误要说清原因: {err}");
        // 拒绝之后树没被改坏。
        let folders = s.list_material_folders().unwrap();
        let a_now = folders.iter().find(|f| f.id == a.id).unwrap();
        assert_eq!(a_now.parent_id, None);
    }

    #[test]
    fn moving_a_folder_under_a_sibling_is_allowed() {
        let s = Store::open_in_memory().unwrap();
        let a = s.create_material_folder(None, "A").unwrap();
        let b = s.create_material_folder(None, "B").unwrap();
        s.move_material_folder(&a.id, Some(&b.id)).unwrap();
        let folders = s.list_material_folders().unwrap();
        let a_now = folders.iter().find(|f| f.id == a.id).unwrap();
        assert_eq!(a_now.parent_id.as_deref(), Some(b.id.as_str()));
    }

    #[test]
    fn an_empty_folder_name_is_refused() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.create_material_folder(None, "   ").is_err());
        let f = s.create_material_folder(None, "代数").unwrap();
        assert!(s.rename_material_folder(&f.id, "").is_err());
        assert_eq!(
            s.list_material_folders().unwrap()[0].name,
            "代数",
            "拒绝之后名字没被改成空"
        );
    }

    #[test]
    fn filing_a_missing_material_or_into_a_missing_folder_is_refused() {
        let s = Store::open_in_memory().unwrap();
        let (material, _, _) = material_with_original(&s, "线性代数");
        assert!(s.set_material_folder("material-nope", None).is_err());
        assert!(
            s.set_material_folder(&material, Some("mfold-nope"))
                .is_err()
        );
        assert_eq!(
            s.material_folder_of(&material).unwrap(),
            None,
            "失败的移动不能留下半行"
        );
    }

    /// 分组与「材料放在哪个分组」必须扛得住重启：关掉库再打开，树还在。
    #[test]
    fn folders_and_filing_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("pkos-folders-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let folder_id = {
            let store = Store::open(Workspace::open(&dir).unwrap()).unwrap();
            let (material, _, _) = material_with_original(&store, "线性代数");
            let folder = store.create_material_folder(None, "代数").unwrap();
            store
                .set_material_folder(&material, Some(&folder.id))
                .unwrap();
            folder.id.clone()
        };

        let reopened = Store::open(Workspace::open(&dir).unwrap()).unwrap();
        let folders = reopened.list_material_folders().unwrap();
        assert_eq!(folders.len(), 1, "分组要落盘，不是内存里的临时树");
        assert_eq!(folders[0].id, folder_id);
        let items = reopened.material_folder_items().unwrap();
        assert_eq!(items.len(), 1, "材料与分组的关系也要落盘");
        assert_eq!(items[0].1.as_ref(), Some(&folder_id));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sort_order_follows_creation_within_one_parent() {
        let s = Store::open_in_memory().unwrap();
        let a = s.create_material_folder(None, "A").unwrap();
        let b = s.create_material_folder(None, "B").unwrap();
        let child = s.create_material_folder(Some(&a.id), "A1").unwrap();
        assert_eq!((a.sort_order, b.sort_order), (0, 1));
        assert_eq!(child.sort_order, 0, "层数不同各自从 0 起");
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    fn material(s: &Store, id: &str) {
        s.create_material(
            id,
            "线性代数",
            "pdf",
            MaterialVersionInput {
                original_path: "materials/originals/x/original.pdf",
                file_name: "x.pdf",
                mime_type: Some("application/pdf"),
                file_size: 1,
                sha256: "abc",
            },
        )
        .unwrap();
    }

    #[test]
    fn never_read_material_has_no_progress_row() {
        let s = Store::open_in_memory().unwrap();
        material(&s, "m1");
        assert!(
            s.material_progress("m1").unwrap().is_none(),
            "没读过就是没有行，不写 0"
        );
        s.set_material_progress("m1", 0, 1.5, 0.0).unwrap();
        assert_eq!(
            s.material_progress("m1").unwrap().unwrap().page_index,
            0,
            "读过第 1 页是 0，与「没读过」不是一回事"
        );
    }

    #[test]
    fn progress_overwrites_and_keeps_scale_and_offset() {
        let s = Store::open_in_memory().unwrap();
        material(&s, "m1");
        s.set_material_progress("m1", 3, 1.5, 0.0).unwrap();
        s.set_material_progress("m1", 9, 2.0, 120.0).unwrap();
        let all = s.all_material_progress().unwrap();
        assert_eq!(all.len(), 1, "一份材料只有一行");
        assert_eq!(all[0].page_index, 9);
        assert!((all[0].scale - 2.0).abs() < 1e-6);
        assert!((all[0].scroll_offset - 120.0).abs() < 1e-6);
    }

    #[test]
    fn progress_needs_a_real_material() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.set_material_progress("nope", 1, 1.0, 0.0).is_err());
    }

    #[test]
    fn progress_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("pkos-progress-{}", Store::next_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let store = Store::open(Workspace::open(&dir).unwrap()).unwrap();
            material(&store, "m1");
            store.set_material_progress("m1", 42, 1.75, 60.0).unwrap();
        }
        let reopened = Store::open(Workspace::open(&dir).unwrap()).unwrap();
        let p = reopened.material_progress("m1").unwrap().unwrap();
        assert_eq!(p.page_index, 42, "读到第几页要落盘");
        assert!((p.scale - 1.75).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 旧界面偏好里的页码搬一次；表里已有记录时**不覆盖**，
    /// 否则每次启动都会用旧偏好把更近的进度冲掉。
    #[test]
    fn legacy_positions_are_adopted_only_when_missing() {
        let s = Store::open_in_memory().unwrap();
        material(&s, "m1");
        let legacy = vec![("m1".to_string(), 7u32), ("missing".to_string(), 3u32)];

        assert_eq!(s.adopt_legacy_positions(&legacy).unwrap(), 1);
        assert_eq!(
            s.material_progress("m1").unwrap().unwrap().page_index,
            7,
            "不存在的材料跳过，存在的搬进来"
        );

        s.set_material_progress("m1", 12, 1.5, 0.0).unwrap();
        assert_eq!(
            s.adopt_legacy_positions(&legacy).unwrap(),
            0,
            "已经读过的不该被旧偏好冲掉"
        );
        assert_eq!(s.material_progress("m1").unwrap().unwrap().page_index, 12);
    }
}
