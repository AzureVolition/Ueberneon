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

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow};
use rusqlite::{Connection, OptionalExtension, params};
use ueberneon_domain::{
    Ability, AbilityScore, Concept, ConceptStatus, EvidenceType, Id, KnowledgeRelation,
    KnowledgeRelationType, LearnerState, LearnerStatus, LearningEvidence, MaterialFolder,
    MaterialProgress, Project, Timestamp, WikiPage,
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
SELECT id,title,description,aliases,status,created_at,updated_at,english_name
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
    wiki_writer: Mutex<()>,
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
            wiki_writer: Mutex::new(()),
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
            wiki_writer: Mutex::new(()),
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
    pub fn create_concept(&self, title: &str, description: Option<&str>) -> Result<Concept> {
        // 没有依据的新概念只能是暂定；转正式要人工做。
        self.create_concept_full(title, description, &[], ConceptStatus::Editing)
    }

    pub fn create_concept_full(
        &self,
        title: &str,
        description: Option<&str>,
        aliases: &[String],
        status: ConceptStatus,
    ) -> Result<Concept> {
        let title = title.trim();
        if title.is_empty() {
            return Err(anyhow!("concept title must not be empty"));
        }
        let concept = Concept {
            english_name: None,
            id: new_id("concept"),
            title: title.to_string(),
            description: description.map(|s| s.to_string()),
            aliases: aliases.to_vec(),
            status,
            created_at: now(),
            updated_at: now(),
        };
        self.conn().execute(
            "INSERT INTO concepts (id,title,description,aliases,status,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                concept.id,
                concept.title,
                concept.description,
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
            english_name: None,
            id: new_id("concept"),
            title: title.to_string(),
            description: None,
            aliases: Vec::new(),
            // 与 `create_concept` 一致：没有依据的新概念只能是暂定。
            status: ConceptStatus::Editing,
            created_at: now(),
            updated_at: now(),
        };
        tx.execute(
            "INSERT INTO concepts (id,title,description,aliases,status,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                concept.id,
                concept.title,
                concept.description,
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
    /// 改概念标题。**只改概念**；文件改名/搬家是 [`Self::move_page`] 的事，
    /// 上层（知识服务）负责把两者当成一个动作。
    pub fn set_concept_title(&self, concept_id: &str, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err(anyhow!("概念名称不能为空"));
        }
        let changed = self.conn().execute(
            "UPDATE concepts SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![concept_id, title, ts(now())],
        )?;
        if changed == 0 {
            return Err(anyhow!("概念不存在: {concept_id}"));
        }
        Ok(())
    }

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
                "SELECT id,title,description,aliases,status,created_at,updated_at,english_name FROM concepts WHERE id=?1",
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
            "SELECT id,title,description,aliases,status,created_at,updated_at,english_name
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
    /// 清掉**没有归属**的概念：它的正文页全都挂在项目之外（`project_id IS NULL`），
    /// 或者干脆没有正文页。
    ///
    /// 这些是"项目 = 目录"之前留下的东西：正文在 `knowledge/pages/page-<id>.md`，
    /// 不属于任何项目，任何项目视图都不该显示它们。留着只会让人问"这是谁的"。
    ///
    /// 连带删：关系、学习状态、证据、材料关联、推导、计划引用；页面行与
    /// `knowledge/pages/page-<id>.md` 文件也一起收掉。整个操作在一个事务里。
    pub fn sweep_orphan_concepts(&self) -> Result<usize> {
        let conn = self.conn();
        let orphans: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT c.id FROM concepts c
                 WHERE NOT EXISTS (
                     SELECT 1 FROM page_concepts pc
                     JOIN wiki_pages p ON p.id = pc.page_id
                     WHERE pc.concept_id = c.id AND p.project_id IS NOT NULL
                 )",
            )?;
            stmt.query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        if orphans.is_empty() {
            return Ok(0);
        }

        let tx = conn.unchecked_transaction()?;
        let mut files: Vec<String> = Vec::new();
        for id in &orphans {
            // 页面行先记下来：文件要跟着删，否则 `knowledge/pages/` 里留一堆孤儿。
            let mut stmt = tx.prepare(
                "SELECT p.path FROM wiki_pages p
                 JOIN page_concepts pc ON pc.page_id = p.id
                 WHERE pc.concept_id = ?1 AND p.project_id IS NULL",
            )?;
            for path in stmt.query_map(params![id], |row| row.get::<_, String>(0))? {
                files.push(path?);
            }
            tx.execute(
                "DELETE FROM knowledge_relations WHERE source_id=?1 OR target_id=?1",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM concept_evidence WHERE concept_id=?1",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM learner_states WHERE concept_id=?1",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM learning_evidence WHERE concept_id=?1",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM material_concepts WHERE concept_id=?1",
                params![id],
            )?;
            tx.execute("DELETE FROM derivations WHERE concept_id=?1", params![id])?;
            tx.execute(
                "DELETE FROM plan_knowledge WHERE concept_id=?1",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM material_references WHERE page_id IN
                    (SELECT page_id FROM page_concepts WHERE concept_id=?1)",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM wiki_pages WHERE id IN
                    (SELECT page_id FROM page_concepts WHERE concept_id=?1)",
                params![id],
            )?;
            tx.execute("DELETE FROM concepts WHERE id=?1", params![id])?;
        }
        tx.commit()?;
        for rel in files {
            let _ = std::fs::remove_file(self.workspace.knowledge_dir().join(rel));
        }
        Ok(orphans.len())
    }

    /// 某个项目里的概念（按正文路径排）。
    ///
    /// **项目视图只该看见这个项目的概念。** 用 `list_concepts` 会把别的项目
    /// （以及项目之前那些没有归属的老概念）一起端上来——新建一个空项目却看见
    /// 一堆别人的概念，就是这个 bug（2026-12-09 用户报）。
    pub fn concepts_for_project(&self, project_id: &str) -> Result<Vec<Concept>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT c.id,c.title,c.description,c.aliases,c.status,c.created_at,c.updated_at,c.english_name
             FROM concepts c
             JOIN page_concepts pc ON pc.concept_id = c.id
             JOIN wiki_pages p ON p.id = pc.page_id
             WHERE p.project_id = ?1 AND p.status = 'active'
             ORDER BY c.title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![project_id], row_to_concept)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 项目内的概念检索（中文走 LIKE；范围跟上一条一致）。
    pub fn search_concepts_in_project(
        &self,
        project_id: &str,
        query: &str,
    ) -> Result<Vec<Concept>> {
        let q = query.trim();
        if q.is_empty() {
            return self.concepts_for_project(project_id);
        }
        let pattern = like_pattern(q);
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT c.id,c.title,c.description,c.aliases,c.status,c.created_at,c.updated_at,c.english_name
             FROM concepts c
             JOIN page_concepts pc ON pc.concept_id = c.id
             JOIN wiki_pages p ON p.id = pc.page_id
             WHERE p.project_id = ?1 AND p.status = 'active'
               AND (c.title LIKE ?2 ESCAPE '\\' COLLATE NOCASE
                    OR c.description LIKE ?2 ESCAPE '\\' COLLATE NOCASE
                    OR c.english_name LIKE ?2 ESCAPE '\\' COLLATE NOCASE
                    OR c.aliases LIKE ?2 ESCAPE '\\' COLLATE NOCASE)
             ORDER BY c.title COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![project_id, pattern], row_to_concept)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn search_concepts(&self, query: &str) -> Result<Vec<Concept>> {
        let q = query.trim();
        if q.is_empty() {
            return self.list_concepts();
        }
        let pattern = like_pattern(q);
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,description,aliases,status,created_at,updated_at,english_name
             FROM concepts
             WHERE title LIKE ?1 ESCAPE '\\' COLLATE NOCASE
                OR description LIKE ?1 ESCAPE '\\' COLLATE NOCASE
                OR english_name LIKE ?1 ESCAPE '\\' COLLATE NOCASE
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
        self.add_relation_full(source_id, target_id, relation_type, None, &[])
    }

    /// Add a relation that is part of the graph from the moment it exists.
    ///
    /// 关系没有状态了（2026-12-04）：没有审核队列，也就没有"待审"。旧库里那列
    /// 还在，由数据库默认值 `accepted` 兜底，代码不再读写它。
    pub fn add_relation_full(
        &self,
        source_id: &str,
        target_id: &str,
        relation_type: KnowledgeRelationType,
        confidence: Option<f64>,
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
            created_at: now(),
        };

        {
            let conn = self.conn();
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO knowledge_relations
                    (id,source_id,target_id,relation_type,confidence,created_at)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                params![
                    rel.id,
                    rel.source_id,
                    rel.target_id,
                    rel.relation_type.as_str(),
                    rel.confidence,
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
            "SELECT c.id,c.title,c.description,c.aliases,c.status,c.created_at,c.updated_at,c.english_name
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
            "SELECT c.id,c.title,c.description,c.aliases,c.status,c.created_at,c.updated_at,c.english_name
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
             SELECT c.id,c.title,c.description,c.aliases,c.status,c.created_at,c.updated_at,c.english_name,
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

    // ── Projects ───────────────────────────────────────────────────────────

    /// 登记一个项目。`root_path` 必须是绝对路径（与 `Workspace` 的约定一致：
    /// 相对路径在换工作目录之后会指向别处，那不是一个地址）。
    ///
    /// 这里**不创建目录**：目录是用户的，建不建由上层决定（新建空项目 vs 指向已有目录）。
    /// `root_path` UNIQUE —— 一个目录只能被一个项目登记。
    pub fn create_project(&self, name: &str, root_path: &str) -> Result<Project> {
        let name = name.trim();
        if name.is_empty() {
            return Err(anyhow!("项目名不能为空"));
        }
        let root = root_path.trim();
        if root.is_empty() {
            return Err(anyhow!("项目目录不能为空"));
        }
        if !std::path::Path::new(root).is_absolute() {
            return Err(anyhow!("项目目录必须是绝对路径: {root}"));
        }
        let root = root.trim_end_matches('/');
        // 项目不许嵌套：内层目录里的每个 md 同时也在外层的树里，
        // 同一份文件就有了两个地址（两个项目各登记一次），删/改都会互相打脸。
        self.ensure_project_root_is_free(root)?;
        let project = Project {
            id: new_id("proj"),
            name: name.to_string(),
            root_path: root.to_string(),
            created_at: now(),
            updated_at: now(),
        };
        let inserted = self.conn().execute(
            "INSERT INTO projects (id,name,root_path,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5)",
            params![
                project.id,
                project.name,
                project.root_path,
                ts(project.created_at),
                ts(project.updated_at),
            ],
        );
        if let Err(error) = inserted {
            // 唯一约束是「一个目录一个项目」的最终防线：先撞上的是这里。
            if error.to_string().contains("UNIQUE") {
                return Err(anyhow!("这个目录已经被另一个项目登记了: {root}"));
            }
            return Err(error.into());
        }
        Ok(project)
    }

    /// 新项目的根不许和已有项目重叠（等于、在里面、或者把别人包在里面）。
    ///
    /// 只用字符串前缀不够：`/notes` 与 `/notes2` 不是包含关系，但 `starts_with` 会误判。
    /// 所以按路径组件比，能 canonicalize 的先 canonicalize（macOS 上 `/tmp` 是软链）。
    fn ensure_project_root_is_free(&self, candidate: &str) -> Result<()> {
        if let Some(problem) = self.project_root_problem(Path::new(candidate))? {
            return Err(anyhow!(problem));
        }
        Ok(())
    }

    /// 这个目录为什么不能当项目；能当就返回 `None`。
    ///
    /// 目录选择器要**提前**标出这些目录（点「创建」才报错太晚），而创建时要强制。
    /// 两处共用这一个判断，规则就不会走样。
    pub fn project_root_problem(&self, candidate: &Path) -> Result<Option<String>> {
        let wanted = normalize_root(candidate);
        // 工作区自己（以及它的祖先）不能当项目：那样 `knowledge/`、`materials/`
        // 会被当成人写的笔记扫进来，库与库套在一起。
        let workspace = normalize_root(self.workspace.root());
        if wanted == workspace || workspace.starts_with(&wanted) {
            return Ok(Some(format!(
                "工作区目录不能当项目（也不能用它的上级目录）: {}",
                workspace.display()
            )));
        }
        for project in self.list_projects()? {
            let existing = normalize_root(Path::new(&project.root_path));
            if wanted == existing {
                return Ok(Some(format!(
                    "这个目录已经被项目「{}」登记了",
                    project.name
                )));
            }
            if wanted.starts_with(&existing) {
                return Ok(Some(format!(
                    "不能在项目「{}」里面再建一个项目",
                    project.name
                )));
            }
            if existing.starts_with(&wanted) {
                return Ok(Some(format!(
                    "这个目录里已经有一个项目「{}」，项目不能嵌套",
                    project.name
                )));
            }
        }
        Ok(None)
    }

    pub fn list_projects(&self) -> Result<Vec<Project>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,name,root_path,created_at,updated_at FROM projects
             ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map([], row_to_project)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_project(&self, id: &str) -> Result<Option<Project>> {
        let conn = self.conn();
        let project = conn
            .query_row(
                "SELECT id,name,root_path,created_at,updated_at FROM projects WHERE id=?1",
                params![id],
                row_to_project,
            )
            .optional()?;
        Ok(project)
    }

    /// 删掉项目登记。**磁盘上的文件不动**——删目录不可逆，不该由应用代劳。
    /// 页面登记随 `ON DELETE CASCADE` 一起消失（`wiki_pages.project_id`），
    /// 概念不删：概念是身份，文件与位置走了它还在。
    pub fn delete_project(&self, id: &str) -> Result<()> {
        let changed = self
            .conn()
            .execute("DELETE FROM projects WHERE id=?1", params![id])?;
        if changed == 0 {
            return Err(anyhow!("项目不存在: {id}"));
        }
        Ok(())
    }

    /// 把一个页面挂到项目上（`wiki_pages.project_id`）。
    pub fn set_page_project(&self, page_id: &str, project_id: Option<&str>) -> Result<()> {
        let conn = self.conn();
        if let Some(project) = project_id {
            let exists: bool = conn
                .query_row(
                    "SELECT 1 FROM projects WHERE id=?1",
                    params![project],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
            if !exists {
                return Err(anyhow!("项目不存在: {project}"));
            }
        }
        let changed = conn.execute(
            "UPDATE wiki_pages SET project_id=?2, updated_at=?3 WHERE id=?1",
            params![page_id, project_id, ts(now())],
        )?;
        if changed == 0 {
            return Err(anyhow!("页面不存在: {page_id}"));
        }
        Ok(())
    }

    /// 某个项目下的页面（`path` 相对项目根）。
    pub fn pages_for_project(&self, project_id: &str) -> Result<Vec<WikiPage>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,path,page_type,status,version,created_at,updated_at,project_id
             FROM wiki_pages WHERE project_id=?1 AND status='active'
             ORDER BY path COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![project_id], row_to_page)?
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
            project_id: None,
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

    /// 页面在磁盘上的绝对路径。
    ///
    /// 有项目 → `<项目根>/<path>`（`path` 相对项目根）；
    /// 项目之前的页面（`project_id` 为空）→ `<knowledge_dir>/<path>`。
    pub fn page_abs_path(&self, page: &WikiPage) -> Result<PathBuf> {
        match page.project_id.as_deref() {
            Some(project_id) => {
                let project = self
                    .get_project(project_id)?
                    .ok_or_else(|| anyhow!("页面所属项目不存在: {project_id}"))?;
                project_file_path(Path::new(&project.root_path), Path::new(&page.path))
            }
            None => Ok(self.workspace.knowledge_dir().join(&page.path)),
        }
    }

    /// 在项目里的某个分组下新建页面，文件名由标题生成。
    ///
    /// `rel_dir` 是相对项目根的目录（`""` = 项目根）。目录不存在就建——
    /// 「在地址里写一个新分组」本来就是这个意思。
    ///
    /// 文件名保留中文与空格，只去掉路径分隔符与文件系统不认的字符；同名文件已存在时
    /// 依次试「标题 2」「标题 3」……。`wiki_pages.path` 的 UNIQUE 是最后防线，
    /// SQLite 拦下来也一样报错，不会写出两份同路径。
    pub fn create_page_in(
        &self,
        project_id: &str,
        rel_dir: &str,
        title: &str,
        body: &str,
        page_type: &str,
    ) -> Result<WikiPage> {
        let title = title.trim();
        if title.is_empty() {
            return Err(anyhow!("page title must not be empty"));
        }
        let project = self
            .get_project(project_id)?
            .ok_or_else(|| anyhow!("项目不存在: {project_id}"))?;
        let root = PathBuf::from(&project.root_path);
        let dir = clean_rel_dir(rel_dir)?;
        let id = new_id("page");

        let dir_abs = project_file_path(&root, &dir)?;
        std::fs::create_dir_all(&dir_abs)
            .with_context(|| format!("创建目录失败: {}", dir_abs.display()))?;

        let (file_name, rel_path) = self.free_page_path(&root, project_id, &dir, title, None)?;
        let abs_path = project_file_path(&root, &rel_path)?;
        let id_comment = markdown::update_header(
            None,
            &[
                ("id", Some(&id)),
                ("title", Some(title)),
                ("type", (page_type != "knowledge").then_some(page_type)),
            ],
        )?;
        markdown::write_page_atomic(&abs_path, &format!("{id_comment}\n{body}"))
            .context("failed to write page markdown")?;

        let page = WikiPage {
            id,
            title: title.to_string(),
            path: rel_path.to_string_lossy().to_string(),
            project_id: Some(project.id.clone()),
            page_type: page_type.to_string(),
            status: "active".into(),
            version: 1,
            created_at: now(),
            updated_at: now(),
        };
        let insert = self.conn().execute(
            "INSERT INTO wiki_pages
                (id,title,path,page_type,status,version,created_at,updated_at,project_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                page.id,
                page.title,
                page.path,
                page.page_type,
                page.status,
                page.version,
                ts(page.created_at),
                ts(page.updated_at),
                page.project_id,
            ],
        );
        if let Err(error) = insert {
            let _ = std::fs::remove_file(&abs_path);
            return Err(error.into());
        }
        let _ = file_name;
        Ok(page)
    }

    /// 移动页面：换分组、改标题，或两者一起。**这是同一个操作**——地址就是位置。
    ///
    /// 顺序固定：先 rename 文件（同盘原子），再更新行；行更新失败就把文件挪回去。
    /// 旧目录空了就删（失败忽略）。
    pub fn move_page(
        &self,
        page_id: &str,
        new_rel_dir: Option<&str>,
        new_title: Option<&str>,
    ) -> Result<WikiPage> {
        let _writer = self
            .wiki_writer
            .lock()
            .map_err(|_| anyhow!("Wiki 写入锁异常"))?;
        let page = self
            .get_page(page_id)?
            .ok_or_else(|| anyhow!("页面不存在: {page_id}"))?;
        let project_id = page
            .project_id
            .clone()
            .ok_or_else(|| anyhow!("这个页面还不属于任何项目，先把它挂到一个项目上"))?;
        let project = self
            .get_project(&project_id)?
            .ok_or_else(|| anyhow!("页面所属项目不存在: {project_id}"))?;
        let root = PathBuf::from(&project.root_path);

        let title = new_title.map(str::trim).filter(|t| !t.is_empty());
        let target_title = title.unwrap_or(&page.title).to_string();
        let dir = match new_rel_dir {
            Some(dir) => clean_rel_dir(dir)?,
            None => Path::new(&page.path)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default(),
        };

        let (_, new_rel) =
            self.free_page_path(&root, &project_id, &dir, &target_title, Some(&page.path))?;
        let old_abs = project_file_path(&root, Path::new(&page.path))?;
        let new_abs = project_file_path(&root, &new_rel)?;
        if old_abs != new_abs {
            if let Some(parent) = new_abs.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("创建目录失败: {}", parent.display()))?;
            }
            std::fs::rename(&old_abs, &new_abs).with_context(|| {
                format!(
                    "移动文件失败: {} → {}",
                    old_abs.display(),
                    new_abs.display()
                )
            })?;
        }

        let updated = self.conn().execute(
            "UPDATE wiki_pages SET path=?2, title=?3, updated_at=?4 WHERE id=?1",
            params![
                page.id,
                new_rel.to_string_lossy().to_string(),
                target_title,
                ts(now()),
            ],
        );
        if let Err(error) = updated {
            if old_abs != new_abs {
                let _ = std::fs::rename(&new_abs, &old_abs);
            }
            return Err(error.into());
        }

        if let Some(target_title) = title {
            rewrite_frontmatter_title(&new_abs, &page.id, target_title)?;
        }
        if old_abs != new_abs {
            remove_empty_dirs(
                root.join(
                    Path::new(&page.path)
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_default(),
                ),
            );
        }
        self.get_page(&page.id)?
            .ok_or_else(|| anyhow!("页面在移动后消失了: {}", page.id))
    }

    /// watcher 专用：把磁盘上扫到的 `.md` 登记成页面（不写文件——文件早就在了）。
    pub fn register_scanned_page(
        &self,
        project_id: &str,
        id: &str,
        title: &str,
        rel_path: &str,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO wiki_pages
                (id,title,path,page_type,status,version,created_at,updated_at,project_id)
             VALUES (?1,?2,?3,'knowledge','active',1,?4,?5,?6)",
            params![id, title, rel_path, ts(now()), ts(now()), project_id],
        )?;
        Ok(())
    }

    /// 只改页面登记里的路径（**不碰磁盘**）。
    ///
    /// 外部改名/搬家时文件已经挪好了，watcher 只把库追上；应用自己发起的移动走
    /// [`Self::move_page`]——那条路才是"先 rename 文件再改行"。
    pub fn adopt_page_path(&self, page_id: &str, new_path: &str) -> Result<()> {
        let changed = self.conn().execute(
            "UPDATE wiki_pages SET path=?2, status='active', updated_at=?3 WHERE id=?1",
            params![page_id, new_path, ts(now())],
        )?;
        if changed == 0 {
            return Err(anyhow!("页面不存在: {page_id}"));
        }
        Ok(())
    }

    /// 标记页面状态（`active` / `missing`）。
    ///
    /// 文件被外部删掉时**不删概念也不删行**：概念是身份，文件是位置。变成 `missing`
    /// 之后界面可以说"文件不在了"，而不用假装这份知识不存在。
    pub fn set_page_status(&self, page_id: &str, status: &str) -> Result<()> {
        let changed = self.conn().execute(
            "UPDATE wiki_pages SET status=?2, updated_at=?3 WHERE id=?1",
            params![page_id, status, ts(now())],
        )?;
        if changed == 0 {
            return Err(anyhow!("页面不存在: {page_id}"));
        }
        Ok(())
    }

    /// 按（项目，相对路径）找页面。watcher 对账时按路径认人。
    pub fn page_by_path(&self, project_id: &str, rel_path: &str) -> Result<Option<WikiPage>> {
        let conn = self.conn();
        let page = conn
            .query_row(
                "SELECT id,title,path,page_type,status,version,created_at,updated_at,project_id
                 FROM wiki_pages WHERE project_id=?1 AND path=?2",
                params![project_id, rel_path],
                row_to_page,
            )
            .optional()?;
        Ok(page)
    }

    /// 一个项目的全部页面，**含 `missing`**（对账要看全量，不能只看 active）。
    pub fn all_pages_for_project(&self, project_id: &str) -> Result<Vec<WikiPage>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,path,page_type,status,version,created_at,updated_at,project_id
             FROM wiki_pages WHERE project_id=?1 ORDER BY path COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![project_id], row_to_page)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 项目里有哪些分组（磁盘上的目录，相对项目根）。
    ///
    /// 空目录也算——"先建一个分类，再往里填概念"是正常用法。所以分组必须从磁盘
    /// 读，不能只从 `wiki_pages.path` 推（那样空分类永远不存在）。
    pub fn groups_for_project(&self, project_id: &str) -> Result<Vec<String>> {
        let project = self
            .get_project(project_id)?
            .ok_or_else(|| anyhow!("项目不存在: {project_id}"))?;
        let root = PathBuf::from(&project.root_path);
        if !root.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    continue;
                }
                if let Ok(rel) = path.strip_prefix(&root) {
                    out.push(rel.to_string_lossy().to_string());
                }
                stack.push(path);
            }
        }
        out.sort();
        Ok(out)
    }

    /// 建一个分组（= 在项目根下建目录）。已存在不算错——重复点不该报红。
    pub fn create_group(&self, project_id: &str, rel_dir: &str) -> Result<String> {
        let project = self
            .get_project(project_id)?
            .ok_or_else(|| anyhow!("项目不存在: {project_id}"))?;
        let dir = clean_rel_dir(rel_dir)?;
        let abs = project_file_path(Path::new(&project.root_path), &dir)?;
        // 同名分组要拒绝，不能当成功：`create_dir_all` 对已存在的目录是静默成功，
        // 于是「已建分组「math」」这句话会出现第二次、第三次（2026-12-10 用户报）。
        if abs.exists() {
            return Err(anyhow!("分组「{}」已经存在", dir.display()));
        }
        std::fs::create_dir_all(&abs).with_context(|| format!("建目录失败: {}", abs.display()))?;
        Ok(dir.to_string_lossy().to_string())
    }

    /// 扫一遍项目目录，把还没登记的 `.md` 收进库（不读正文，正文本来就是文件）。
    ///
    /// 跳过：隐藏文件/目录、`*.swp`（编辑中的交换文件）、非 `.md`。
    /// **不删任何文件**——这一条是硬要求：外部目录里的东西不是应用的地盘。
    pub fn scan_project(&self, project_id: &str) -> Result<usize> {
        let project = self
            .get_project(project_id)?
            .ok_or_else(|| anyhow!("项目不存在: {project_id}"))?;
        let root = PathBuf::from(&project.root_path);
        if !root.is_dir() {
            return Ok(0);
        }
        let mut known: Vec<String> = self
            .pages_for_project(project_id)?
            .into_iter()
            .map(|page| page.path)
            .collect();
        known.sort();

        let mut added = 0usize;
        for abs in markdown_files_under(&root) {
            let Ok(rel) = abs.strip_prefix(&root) else {
                continue;
            };
            let rel_path = rel.to_path_buf();
            let rel_str = rel_path.to_string_lossy().to_string();
            if known.binary_search(&rel_str).is_ok() {
                continue;
            }
            let raw = std::fs::read_to_string(&abs).unwrap_or_default();
            let (front, body) = markdown::split_frontmatter(&raw);
            let front = front.map(str::to_string);
            let title = front
                .as_deref()
                .and_then(|f| markdown::frontmatter_field(f, "title"))
                .or_else(|| {
                    rel_path
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| "未命名".to_string());
            let id = front
                .as_deref()
                .and_then(|f| markdown::frontmatter_field(f, "id"))
                .filter(|id| self.get_page(id).ok().flatten().is_none())
                .unwrap_or_else(|| new_id("page"));
            let _ = body;
            let inserted = self.conn().execute(
                "INSERT INTO wiki_pages
                    (id,title,path,page_type,status,version,created_at,updated_at,project_id)
                 VALUES (?1,?2,?3,'knowledge','active',1,?4,?5,?6)",
                params![id, title, rel_str, ts(now()), ts(now()), project_id,],
            );
            if inserted.is_ok() {
                let field = |name: &str| {
                    front
                        .as_deref()
                        .and_then(|f| markdown::frontmatter_field(f, name))
                };
                self.index_file_fields(
                    &id,
                    field("description").as_deref(),
                    field("english_name").as_deref(),
                )?;
                self.index_kind(
                    &id,
                    ueberneon_domain::WikiKind::from_header(
                        field("type").as_deref().unwrap_or_default(),
                    ),
                )?;
                known.push(rel_str);
                known.sort();
                added += 1;
            }
        }
        Ok(added)
    }

    /// 在当前目录里挑一个不撞车的文件名：`标题.md`、`标题 2.md`……
    /// `ignore` 是移动时要排除的自己那条路径。
    fn free_page_path(
        &self,
        root: &Path,
        project_id: &str,
        dir: &Path,
        title: &str,
        ignore: Option<&str>,
    ) -> Result<(String, PathBuf)> {
        let base = file_stem_for(title);
        let conn = self.conn();
        for attempt in 1..=100 {
            let file_name = if attempt == 1 {
                format!("{base}.md")
            } else {
                format!("{base} {attempt}.md")
            };
            let rel = dir.join(&file_name);
            let rel_str = rel.to_string_lossy().to_string();
            if ignore == Some(rel_str.as_str()) {
                return Ok((file_name, rel));
            }
            let taken_on_disk = root.join(&rel).exists();
            let taken_in_db: bool = conn
                .query_row(
                    "SELECT 1 FROM wiki_pages WHERE project_id=?1 AND path=?2 LIMIT 1",
                    params![project_id, rel_str],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
            if !taken_on_disk && !taken_in_db {
                return Ok((file_name, rel));
            }
        }
        Err(anyhow!("同名文件太多了: {base}"))
    }

    pub fn get_page(&self, id: &str) -> Result<Option<WikiPage>> {
        let conn = self.conn();
        let p = conn
            .query_row(
                "SELECT id,title,path,page_type,status,version,created_at,updated_at,project_id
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
            "SELECT id,title,path,page_type,status,version,created_at,updated_at,project_id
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
            "SELECT p.id,p.title,p.path,p.page_type,p.status,p.version,p.created_at,p.updated_at,p.project_id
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

    /// 这个页面是不是已经挂过概念（导入时用来去重）。
    pub fn page_has_concept(&self, page_id: &str) -> Result<bool> {
        let found: bool = self
            .conn()
            .query_row(
                "SELECT 1 FROM page_concepts WHERE page_id=?1 LIMIT 1",
                params![page_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        Ok(found)
    }

    /// 只删页面登记（不碰磁盘）。建概念失败时用它把半成品收回去。
    pub fn delete_page_row(&self, page_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM wiki_pages WHERE id=?1", params![page_id])?;
        Ok(())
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
    ///
    /// 路径走 `page_abs_path`：项目里的页面正文在**项目根**下，不是库里的
    /// `knowledge/`。曾经直接 `knowledge_dir().join(path)`，于是项目页面的读与写
    /// 都落在库里的一个影子文件上，项目目录里那份原件始终不变（2026-12-10 修）。
    pub fn page_body(&self, page: &WikiPage) -> Result<String> {
        let abs = self.page_abs_path(page)?;
        let raw = markdown::read_page(&abs)?;
        let (_, body) = markdown::split_frontmatter(&raw);
        Ok(body.trim_start_matches('\n').to_string())
    }

    /// 页面在 frontmatter 里写的摘要（`description:`）。没有就是 `None`。
    ///
    /// **md 是权威**：SQLite 的 `concepts.description` 只是它的派生索引
    /// （`docs/changes/2026-12-10-concept-description.md`）。
    pub fn page_description(&self, page: &WikiPage) -> Result<Option<String>> {
        let abs = self.page_abs_path(page)?;
        let raw = markdown::read_page(&abs)?;
        let (front, _) = markdown::split_frontmatter(&raw);
        Ok(front.and_then(|front| markdown::frontmatter_field(front, "description")))
    }

    pub fn page_english_name(&self, page: &WikiPage) -> Result<Option<String>> {
        let raw = markdown::read_page(&self.page_abs_path(page)?)?;
        Ok(markdown::split_frontmatter(&raw)
            .0
            .and_then(|f| markdown::frontmatter_field(f, "english_name")))
    }

    /// 提供给既有 UI 和 Agent 的兼容投影，身份始终是页面 id。
    pub fn wiki_files(
        &self,
        project: Option<&str>,
        id: Option<&str>,
        query: &str,
    ) -> Result<Vec<Concept>> {
        let conn = self.conn();
        let mut stmt=conn.prepare("SELECT id,title,file_description,'[]',file_state,created_at,updated_at,file_english
          FROM wiki_pages WHERE project_id IS NOT NULL AND status='active'
          AND (?1 IS NULL OR project_id=?1) AND (?2 IS NULL OR id=?2)
          AND (title LIKE ?3 ESCAPE '\\' OR file_description LIKE ?3 ESCAPE '\\' OR file_english LIKE ?3 ESCAPE '\\' OR path LIKE ?3 ESCAPE '\\')
          ORDER BY title COLLATE NOCASE,path")?;
        Ok(stmt
            .query_map(
                params![project, id, like_pattern(query.trim())],
                row_to_concept,
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn index_file_fields(
        &self,
        id: &str,
        description: Option<&str>,
        english: Option<&str>,
    ) -> Result<bool> {
        Ok(self.conn().execute("UPDATE wiki_pages SET file_description=?2,file_english=?3 WHERE id=?1 AND (file_description IS NOT ?2 OR file_english IS NOT ?3)",params![id,description,english])?>0)
    }

    pub fn mark_file_state(&self, id: &str, status: ConceptStatus) -> Result<bool> {
        let _writer = self
            .wiki_writer
            .lock()
            .map_err(|_| anyhow!("Wiki 写入锁异常"))?;
        if status == ConceptStatus::Saved
            && let Some(page) = self.get_page(id)?.filter(|p| p.project_id.is_some())
        {
            self.snapshot_page(&page, &markdown::read_page(&self.page_abs_path(&page)?)?)?;
        }
        self.update_file_state(id, status)
    }

    fn update_file_state(&self, id: &str, status: ConceptStatus) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE wiki_pages SET file_state=?2 WHERE id=?1 AND project_id IS NOT NULL",
            params![id, status.as_str()],
        )? > 0)
    }

    pub fn sync_english_name(&self, page: &WikiPage, value: Option<&str>) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE concepts SET english_name=?2 WHERE english_name IS NOT ?2
             AND id IN (SELECT concept_id FROM page_concepts WHERE page_id=?1) AND NOT EXISTS(SELECT 1 FROM page_concepts x WHERE x.concept_id=concepts.id AND x.page_id<>?1)",
            params![page.id, value],
        )? > 0)
    }

    /// Write page body, keeping frontmatter, and bump the version.
    ///
    /// **没改动就不是一次保存**：正文与摘要都与磁盘一致时什么也不写、版本号不升，
    /// 只把当前版本号还回去。否则每点一次「保存」版本就涨一格，版本号就不再
    /// 表示「改过几次」了（2026-12-10 用户报）。
    ///
    /// `description` 写进 frontmatter，并同步到 `concepts.description`（派生索引）。
    pub fn save_page_body(
        &self,
        page: &WikiPage,
        body: &str,
        description: Option<&str>,
    ) -> Result<i64> {
        self.save_page_metadata(page, body, description, None)
    }

    /// 英文名缺省时保留原值，显式传空字符串才移除。
    pub fn save_page_metadata(
        &self,
        page: &WikiPage,
        body: &str,
        description: Option<&str>,
        english_name: Option<&str>,
    ) -> Result<i64> {
        let _writer = self
            .wiki_writer
            .lock()
            .map_err(|_| anyhow!("Wiki 写入锁异常"))?;
        let raw = self.page_raw(page)?;
        Ok(self
            .write_metadata(page, &raw, body, description, english_name)?
            .0)
    }

    pub fn page_raw(&self, page: &WikiPage) -> Result<String> {
        markdown::read_page(&self.page_abs_path(page)?)
    }

    /// 编辑器与 Agent 共享完整文件基线，锁内只发布本次写出的字节。
    pub fn write_wiki_revision(
        &self,
        page_id: &str,
        edit: crate::wiki::WikiEdit<'_>,
    ) -> Result<(i64, String)> {
        let _writer = self
            .wiki_writer
            .lock()
            .map_err(|_| anyhow!("Wiki 写入锁异常"))?;
        let page = self.get_page(page_id)?.context("页面不存在")?;
        anyhow::ensure!(
            page.status == "active" && self.page_raw(&page)? == edit.original,
            "文件已在别处修改，请重新载入后核对草稿"
        );
        let result = self.write_metadata(
            &page,
            edit.original,
            edit.body,
            edit.description,
            edit.english,
        )?;
        if page.project_id.is_some() {
            if edit.status == ConceptStatus::Saved {
                self.snapshot_page(&page, &result.1)?;
            }
            self.update_file_state(page_id, edit.status)?;
        } else {
            self.set_concept_status(edit.concept_id, edit.status)?;
        }
        Ok(result)
    }

    fn write_metadata(
        &self,
        page: &WikiPage,
        raw: &str,
        body: &str,
        description: Option<&str>,
        english_name: Option<&str>,
    ) -> Result<(i64, String)> {
        let abs = self.page_abs_path(page)?;
        let (header, current) = markdown::split_frontmatter(raw);
        let field = |key: &str| header.and_then(|f| markdown::frontmatter_field(f, key));
        let current_description = field("description");
        let existing = field("english_name");
        let english = english_name
            .or(existing.as_deref())
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let wanted = description.map(str::trim).filter(|v| !v.is_empty());
        if current.trim_start_matches('\n') == body
            && current_description.as_deref() == wanted
            && existing.as_deref() == english
        {
            self.index_file_fields(&page.id, wanted, english)?;
            self.sync_english_name(page, english)?;
            // 还**库里**的版本号：调用方手里的 `page` 可能是旧快照，
            // 直接返回 `page.version` 会让界面看到"保存了但版本没动"。
            let conn = self.conn();
            let version: i64 = conn.query_row(
                "SELECT version FROM wiki_pages WHERE id=?1",
                params![page.id],
                |r| r.get(0),
            )?;
            return Ok((version, raw.to_owned()));
        }

        let front = markdown::update_header(
            header,
            &[
                ("id", Some(field("id").as_deref().unwrap_or(&page.id))),
                (
                    "title",
                    Some(field("title").as_deref().unwrap_or(&page.title)),
                ),
                ("english_name", english),
                ("description", wanted),
            ],
        )?;
        anyhow::ensure!(
            markdown::read_page(&abs)? == raw,
            "文件已在别处修改，请重新载入"
        );
        let written = format!("{front}\n{body}");
        markdown::write_page_atomic(&abs, &written)?;

        {
            let conn = self.conn();
            conn.execute(
                "UPDATE wiki_pages SET version = version + 1, updated_at = ?2,file_description=?3,file_english=?4 WHERE id = ?1",
                params![page.id, ts(now()),wanted,english],
            )?;
            // 派生索引跟着 md 走：一个页面可以挂在多个概念上，全都要对齐。
            conn.execute(
                "UPDATE concepts SET description = ?2, updated_at = ?3, english_name=?4
                 WHERE id IN (SELECT concept_id FROM page_concepts WHERE page_id = ?1) AND NOT EXISTS(SELECT 1 FROM page_concepts x WHERE x.concept_id=concepts.id AND x.page_id<>?1)",
                params![page.id, wanted, ts(now()), english],
            )?;
        }
        let conn = self.conn();
        let version: i64 = conn.query_row(
            "SELECT version FROM wiki_pages WHERE id=?1",
            params![page.id],
            |r| r.get(0),
        )?;
        Ok((version, written))
    }

    /// 把磁盘上的摘要同步进 `concepts.description`（派生索引），返回是否改过。
    ///
    /// - frontmatter 有摘要 → 以它为准。
    /// - frontmatter 没有、库里也没有 → **一次性回填**：取正文第一个非标题段落，
    ///   截到 120 字符（不足 20 字符不填）。**只写库，不回写 md**。
    /// - frontmatter 没有但库里有 → 不动（外部编辑器删了摘要，不代表要清空知识）。
    pub fn sync_concept_description(
        &self,
        page: &WikiPage,
        disk_description: Option<&str>,
    ) -> Result<bool> {
        let concept_ids: Vec<String> = {
            let conn = self.conn();
            let mut stmt =
                conn.prepare("SELECT concept_id FROM page_concepts pc WHERE page_id = ?1 AND NOT EXISTS(SELECT 1 FROM page_concepts x WHERE x.concept_id=pc.concept_id AND x.page_id<>?1)")?;
            let rows = stmt
                .query_map(params![page.id], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        if concept_ids.is_empty() {
            return Ok(false);
        }

        let wanted = match disk_description.map(str::trim).filter(|v| !v.is_empty()) {
            Some(description) => Some(description.to_string()),
            None => {
                let body = self.page_body(page).unwrap_or_default();
                derive_description(&body)
            }
        };
        let Some(wanted) = wanted else {
            return Ok(false);
        };

        let mut changed = false;
        for concept_id in concept_ids {
            let current = {
                let conn = self.conn();
                conn.query_row(
                    "SELECT description FROM concepts WHERE id = ?1",
                    params![concept_id],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
            };
            // 已经是它，或者库里有更具体的东西，就不覆盖。
            if current.as_deref() == Some(wanted.as_str()) || current.is_some() {
                continue;
            }
            let conn = self.conn();
            conn.execute(
                "UPDATE concepts SET description = ?2, updated_at = ?3 WHERE id = ?1",
                params![concept_id, wanted, ts(now())],
            )?;
            changed = true;
        }
        Ok(changed)
    }

    // ── 编辑草稿（vim 式 `.swp`） ─────────────────────────────────────────
    //
    // 草稿与正文同目录，不进 SQLite：崩溃恢复靠磁盘上那个文件，
    // 而不是靠一张表（`docs/changes/2026-12-10-editor-swp-draft.md`）。

    /// 页面的未保存草稿。没有交换文件时是 `None`（不是错误）。
    pub fn page_swap(&self, page: &WikiPage) -> Result<Option<markdown::SwapDraft>> {
        markdown::read_swap(&self.page_abs_path(page)?)
    }

    /// 页面正文的 mtime（毫秒）。写草稿时记进 `base-mtime`：
    /// 以后对不上就说明「打开期间磁盘上也被外部改过」。
    pub fn page_mtime_ms(&self, page: &WikiPage) -> Result<u64> {
        markdown::modified_ms(&self.page_abs_path(page)?)
    }

    /// 写草稿。只写 `.swp`，**不动** `.md`。
    pub fn write_page_swap(&self, page: &WikiPage, draft: &markdown::SwapDraft) -> Result<()> {
        markdown::write_swap(&self.page_abs_path(page)?, draft)
    }

    /// 删草稿。保存成功后调它；没有草稿也不算错。
    pub fn discard_page_swap(&self, page: &WikiPage) -> Result<()> {
        markdown::remove_swap(&self.page_abs_path(page)?)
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
    // 列序：id,title,description,aliases,status,created_at,updated_at
    let aliases: String = row.get(3)?;
    Ok(Concept {
        english_name: row.get(7)?,
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        aliases: aliases_from_json(&aliases),
        status: ConceptStatus::from_str_lossy(&row.get::<_, String>(4)?),
        created_at: parse_ts(&row.get::<_, String>(5)?),
        updated_at: parse_ts(&row.get::<_, String>(6)?),
    })
}

fn aliases_json(aliases: &[String]) -> String {
    serde_json::to_string(aliases).unwrap_or_else(|_| "[]".to_string())
}

fn aliases_from_json(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

// ── 路径与文件名 ───────────────────────────────────────────────────────────

/// 文件名里不许出现的字符（路径分隔符 + Windows 也不认的那几个）。
const FORBIDDEN_IN_NAME: &[char] = &['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// 标题 → 文件名主干。保留中文与空格（用户在 Finder 里也要看得懂），
/// 只把路径分隔符与控制字符换成 `-`；整串都被去掉时退回 `未命名`。
fn file_stem_for(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|ch| {
            if FORBIDDEN_IN_NAME.contains(&ch) || ch.is_control() {
                '-'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        "未命名".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 比较用的路径：存在就 canonicalize（解开软链），不存在就只去掉末尾 `/`。
fn normalize_root(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        let text = path.to_string_lossy();
        PathBuf::from(text.trim_end_matches('/'))
    })
}

/// 相对目录归一：去掉首尾 `/`，禁止 `..`（不能借地址跑出项目根）。
fn clean_rel_dir(rel: &str) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for part in rel.split('/') {
        let part = part.trim();
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(anyhow!("分组路径不能包含 `..`: {rel}"));
        }
        if part.contains(FORBIDDEN_IN_NAME) {
            return Err(anyhow!("分组名里有不允许的字符: {part}"));
        }
        out.push(part);
    }
    Ok(out)
}

/// 从 front-matter 的一段文本里取 `key: value`。
/// 从正文里取一句摘要：第一个非空、非标题、非分隔线的段落，截到 120 字符。
/// 不足 20 字符就不算摘要（「定义：」这种半句没有信息量）。
fn derive_description(body: &str) -> Option<String> {
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("---") {
            continue;
        }
        let text: String = line.chars().take(120).collect();
        return (text.chars().count() >= 20).then_some(text);
    }
    None
}

/// 重写 front-matter 里的标题（正文原样保留）。文件才是权威，改名要连里面一起改。
fn rewrite_frontmatter_title(abs: &Path, id: &str, title: &str) -> Result<()> {
    let raw =
        std::fs::read_to_string(abs).with_context(|| format!("读取页面失败: {}", abs.display()))?;
    let (header, body) = markdown::split_frontmatter(&raw);
    let head = markdown::update_header(header, &[("id", Some(id)), ("title", Some(title))])?;
    markdown::write_page_atomic(abs, &format!("{head}{body}"))
        .with_context(|| format!("写入页面失败: {}", abs.display()))
}

/// 即使页面在登记后被替换，也不允许经由符号链接读写。
pub fn project_file_path(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else {
            return Err(anyhow!("文件路径超出项目范围"));
        };
        path.push(name);
        match path.symlink_metadata() {
            Ok(m) if m.is_symlink() => return Err(anyhow!("项目内不跟随符号链接")),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(path)
}

/// 递归列出 `root` 下的 `.md`。跳过隐藏文件/目录与 `*.swp`——
/// 前者是系统垃圾，后者是正在编辑的草稿。
pub(crate) fn markdown_files_under(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_file() && !kind.is_dir() {
                continue;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let is_swp = name.ends_with(".swp") || name.ends_with(".swo");
            if is_swp {
                continue;
            }
            if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// 搬完之后把空掉的旧目录删掉（只在空的时候；失败忽略）。
fn remove_empty_dirs(mut dir: PathBuf) {
    while std::fs::remove_dir(&dir).is_ok() {
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => break,
        }
    }
}

fn row_to_project(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        root_path: row.get(2)?,
        created_at: parse_ts(&row.get::<_, String>(3)?),
        updated_at: parse_ts(&row.get::<_, String>(4)?),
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
        project_id: row.get(8)?,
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

    /// user 行就是你敲的原话；材料片段另成一条 `context` 行。
    #[test]
    fn the_user_row_is_the_question_and_context_is_its_own_message() {
        let s = store();
        let session = s.new_session("测试").unwrap();
        s.append_message(&session, role::CONTEXT, "【材料片段】\n材料 p.3", None)
            .unwrap();
        s.append_message(&session, role::USER, "什么是向量空间", None)
            .unwrap();

        let rows = s.messages(&session).unwrap();
        let roles: Vec<&str> = rows.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(roles, vec!["context", "user"], "顺序：先材料片段，再提问");
        assert_eq!(rows[1].content, "什么是向量空间", "user 行没有包装");
        assert!(rows[0].content.contains("【材料片段】"));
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

    /// 对话里改过的概念：攒着、取走即删。
    #[test]
    fn completing_a_reply_keeps_edits_made_while_streaming() {
        let s = store();
        let session = s.new_session("对话").unwrap();
        s.add_session_concept_edit(&session, "p", "群", "a", "b")
            .unwrap();
        let sent = s.peek_session_concept_edits(&session).unwrap();
        s.add_session_concept_edit(&session, "p", "群", "b", "c")
            .unwrap();
        s.acknowledge_concept_edits(&session, &sent).unwrap();
        let left = s.peek_session_concept_edits(&session).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].after_body, "c");
    }

    #[test]
    fn session_concept_edits_are_taken_once() {
        let s = store();
        let session = s.new_session("改概念").unwrap();
        assert!(s.take_session_concept_edits(&session).unwrap().is_empty());

        s.add_session_concept_edit(&session, "pg-1", "群", "旧", "新")
            .unwrap();
        let taken = s.take_session_concept_edits(&session).unwrap();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].title, "群");
        assert_eq!(taken[0].before_body, "旧");
        assert_eq!(taken[0].after_body, "新");
        assert!(
            s.take_session_concept_edits(&session).unwrap().is_empty(),
            "取走即删"
        );

        // 别的会话看不见。
        let other = s.new_session("另一个").unwrap();
        s.add_session_concept_edit(&session, "pg-1", "群", "旧", "新")
            .unwrap();
        assert!(s.take_session_concept_edits(&other).unwrap().is_empty());
        assert_eq!(s.take_session_concept_edits(&session).unwrap().len(), 1);
    }

    /// 会话可以绑多个项目；删项目只是少一个绑定，对话还在。
    #[test]
    fn a_session_remembers_its_projects() {
        let (s, dir, root) = project_store("session-projects");
        let a = s.create_project("代数", &root.to_string_lossy()).unwrap();
        let b_root = dir.join("topology");
        std::fs::create_dir_all(&b_root).unwrap();
        let b = s.create_project("拓扑", &b_root.to_string_lossy()).unwrap();
        let session = s.new_session("问代数与拓扑").unwrap();
        assert!(
            s.session_projects(&session).unwrap().is_empty(),
            "新会话未绑定"
        );

        s.set_session_projects(&session, &[a.id.clone(), b.id.clone()])
            .unwrap();
        assert_eq!(
            s.session_projects(&session).unwrap(),
            vec![a.id.clone(), b.id.clone()],
            "按项目名排序，两个都在"
        );

        // 不存在_的项目：拒绝，且不改掉原来的绑定。
        let error = s
            .set_session_projects(&session, &["project-nope".to_string()])
            .unwrap_err()
            .to_string();
        assert!(error.contains("项目不存在"), "{error}");
        assert_eq!(s.session_projects(&session).unwrap().len(), 2);

        // 整体替换：只留一个。
        s.set_session_projects(&session, &[b.id.clone()]).unwrap();
        assert_eq!(s.session_projects(&session).unwrap(), vec![b.id.clone()]);

        // 删项目：绑定跟着消失，会话还在。
        s.delete_project(&a.id).unwrap();
        assert!(s.session_exists(&session).unwrap(), "删项目不许删对话");
        assert_eq!(s.session_projects(&session).unwrap(), vec![b.id.clone()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_summary_counts_questions_and_searches_visible_text_after_restart() {
        let dir = std::env::temp_dir().join(format!("history-{}", new_id("history")));
        let ws = crate::filesystem::Workspace::open(&dir).unwrap();
        let s = Store::open(ws.clone()).unwrap();
        let id = s.new_session("线性代数").unwrap();
        for (role, body) in [
            ("user", "矩阵"),
            ("context", "内部检索"),
            ("assistant", ""),
            ("tool", "内部工具"),
            ("assistant", "可逆"),
            ("user", "第二问"),
            ("assistant", "答案 50%_"),
        ] {
            s.append_message(&id, role, body, None).unwrap();
        }
        s.touch_session_concept(&id, "c", Some("p"), "概念")
            .unwrap();
        s.touch_session_concept(&id, "c", Some("p"), "概念")
            .unwrap();
        s.new_session("空白").unwrap();
        drop(s);
        let s = Store::open(ws).unwrap();
        let rows = s.list_agent_sessions(usize::MAX).unwrap();
        let row = rows.iter().find(|r| r.id == id).unwrap();
        assert_eq!((row.messages, row.rounds, row.edited_count), (7, 2, 1));
        assert_eq!(row.latest_question, "第二问");
        assert_eq!(row.latest_answer, "答案 50%_");
        assert_eq!(rows.iter().find(|r| r.id != id).unwrap().rounds, 0);
        for q in ["代数", "矩阵", "可逆", "%_"] {
            assert_eq!(
                s.matching_session_ids(q).unwrap(),
                std::collections::HashSet::from([id.clone()])
            );
        }
        assert!(s.matching_session_ids("内部").unwrap().is_empty());
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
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

    /// 项目 = 磁盘上一个真实目录；一个目录只能被一个项目登记。
    #[test]
    fn a_project_is_its_root_directory_and_only_one_project_owns_it() {
        let s = store();
        let root = std::env::temp_dir().join(format!("ueberneon-proj-{}", new_id("t")));
        let root_path = root.to_string_lossy().to_string();

        let project = s.create_project("抽象代数", &root_path).unwrap();
        assert_eq!(project.name, "抽象代数");
        assert_eq!(project.root_path, root_path);
        assert_eq!(s.list_projects().unwrap().len(), 1);

        // 同一个目录再登记一次必须报「已经被登记」，不能悄悄生成第二个项目——
        // 否则同一份文件就有了两个地址。
        let again = s.create_project("另一个名字", &root_path).unwrap_err();
        assert!(again.to_string().contains("已经被项目"), "{again}");
        assert!(
            again.to_string().contains("抽象代数"),
            "报错要说清是谁占了它：{again}"
        );
        assert_eq!(s.list_projects().unwrap().len(), 1);
    }

    /// 相对路径不是地址：换个工作目录它就指向别处。
    #[test]
    fn a_project_root_must_be_absolute() {
        let s = store();
        let error = s.create_project("相对路径", "notes/algebra").unwrap_err();
        assert!(error.to_string().contains("绝对路径"), "{error}");
    }

    /// 删项目只删登记：页面行跟着走，**磁盘上的文件留着**。
    #[test]
    fn deleting_a_project_drops_its_rows_and_leaves_the_files_alone() {
        let dir = std::env::temp_dir().join(format!("ueberneon-delproj-{}", new_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = crate::filesystem::Workspace::open(&dir).unwrap();
        let s = Store::open(ws).unwrap();
        let project_root = dir.join("vault");
        std::fs::create_dir_all(&project_root).unwrap();
        let project = s
            .create_project("临时项目", &project_root.to_string_lossy())
            .unwrap();

        let page = s.create_page("伽罗瓦群", "正文", "knowledge").unwrap();
        s.set_page_project(&page.id, Some(&project.id)).unwrap();
        assert_eq!(s.pages_for_project(&project.id).unwrap().len(), 1);

        let abs = s.workspace().knowledge_dir().join(&page.path);
        assert!(abs.exists(), "页面文件要先存在：{}", abs.display());

        s.delete_project(&project.id).unwrap();
        assert!(s.get_page(&page.id).unwrap().is_none(), "页面登记要跟着走");
        assert!(abs.exists(), "删项目不许动磁盘上的文件");

        let _ = std::fs::remove_dir_all(&dir);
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

    /// 草稿落在正文旁边，且写草稿不碰正文。
    #[test]
    fn a_swap_sits_next_to_the_page_and_leaves_it_alone() {
        let (s, dir, root) = project_store("swap");
        let project = s.create_project("P", &root.to_string_lossy()).unwrap();
        let page = s
            .create_page_in(&project.id, "概念", "伽罗瓦群", "磁盘上的正文", "knowledge")
            .unwrap();

        assert!(s.page_swap(&page).unwrap().is_none(), "一开始没有草稿");
        let base = s.page_mtime_ms(&page).unwrap();

        let draft = crate::markdown::SwapDraft {
            english_name: None,
            base_mtime_ms: base,
            body: "改了一半\n".into(),
            description: None,
        };
        s.write_page_swap(&page, &draft).unwrap();

        let abs = s.page_abs_path(&page).unwrap();
        assert!(
            crate::markdown::swap_path_for(&abs).exists(),
            "草稿与正文同目录"
        );
        assert_eq!(s.page_swap(&page).unwrap(), Some(draft));
        assert_eq!(
            s.page_body(&page).unwrap().trim(),
            "磁盘上的正文",
            "写草稿不能碰正文"
        );

        s.discard_page_swap(&page).unwrap();
        assert!(s.page_swap(&page).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn english_name_survives_rename_restart_and_external_edits() {
        let (store, dir, root) = project_store("english");
        let project = store.create_project("P", &root.to_string_lossy()).unwrap();
        let page = store
            .create_page_in(&project.id, "", "群", "正文", "knowledge")
            .unwrap();
        let c = store.create_concept("群", None).unwrap();
        store
            .link_page_concept(&page.id, &c.id, "describes")
            .unwrap();
        let file = store.page_abs_path(&page).unwrap();
        let old = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            &file,
            old.replacen("---\n", "---\ncustom:\n  title: abc\n", 1),
        )
        .unwrap();
        let n = store
            .save_page_metadata(&page, "正文", Some("摘要"), Some("Group"))
            .unwrap();
        assert_eq!(
            store.save_page_body(&page, "正文", Some("摘要")).unwrap(),
            n
        );
        assert!(
            store
                .save_page_metadata(&page, "正文", None, Some("bad\nid: wrong"))
                .is_err()
        );
        let page = store.move_page(&page.id, None, Some("代数群")).unwrap();
        let file = store.page_abs_path(&page).unwrap();
        let raw = std::fs::read_to_string(&file).unwrap();
        assert!(raw.contains("custom:\n  title: abc"));
        assert!(raw.contains("english_name: Group"));
        assert!(raw.contains("description: 摘要"));
        drop(store);
        let store = Store::open(crate::filesystem::Workspace::open(&dir).unwrap()).unwrap();
        assert_eq!(
            store
                .search_concepts_in_project(&project.id, "group")
                .unwrap()[0]
                .id,
            c.id
        );
        assert!(
            store
                .search_concepts_in_project("other", "group")
                .unwrap()
                .is_empty()
        );
        assert!(store.search_concepts("%").unwrap().is_empty());
        std::fs::write(&file, raw.replace("Group", "Group Theory")).unwrap();
        crate::watch::reconcile_project(&store, &project).unwrap();
        assert_eq!(
            store.search_concepts("theory").unwrap()[0]
                .english_name
                .as_deref(),
            Some("Group Theory")
        );
        std::fs::write(&file, raw.replace("english_name: Group\n", "")).unwrap();
        crate::watch::reconcile_project(&store, &project).unwrap();
        assert!(store.search_concepts("group").unwrap().is_empty());
        assert_eq!(store.page_body(&page).unwrap(), "正文");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 摘要写进 frontmatter，并同步到派生列。
    #[test]
    fn saving_writes_the_description_into_frontmatter() {
        let (s, dir, root) = project_store("desc-save");
        let project = s.create_project("P", &root.to_string_lossy()).unwrap();
        let page = s
            .create_page_in(&project.id, "", "伽罗瓦群", "正文", "knowledge")
            .unwrap();
        let concept = s.create_concept("伽罗瓦群", None).unwrap();
        s.link_page_concept(&page.id, &concept.id, "describes")
            .unwrap();

        let version = s
            .save_page_body(&page, "正文", Some("衡量扩张「有多对称」"))
            .unwrap();
        assert_eq!(version, 2);

        let abs = s.page_abs_path(&page).unwrap();
        let raw = std::fs::read_to_string(&abs).unwrap();
        assert!(
            raw.contains("description: 衡量扩张「有多对称」"),
            "摘要要在 frontmatter 里：{raw}"
        );
        assert_eq!(
            s.page_description(&page).unwrap().as_deref(),
            Some("衡量扩张「有多对称」")
        );
        assert_eq!(
            s.get_concept(&concept.id)
                .unwrap()
                .unwrap()
                .description
                .as_deref(),
            Some("衡量扩张「有多对称」"),
            "派生列要跟着 md 变"
        );

        // 正文与摘要都没变：不写、不升版本。
        let again = s
            .save_page_body(&page, "正文", Some("衡量扩张「有多对称」"))
            .unwrap();
        assert_eq!(again, 2, "没有改动就不该升版本");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// md 是权威：外部把 frontmatter 的摘要改了，对账要读回来。
    #[test]
    fn reconcile_reads_the_description_back_into_sqlite() {
        let (s, dir, root) = project_store("desc-reconcile");
        let project = s.create_project("P", &root.to_string_lossy()).unwrap();
        let page = s
            .create_page_in(&project.id, "", "基", "正文", "knowledge")
            .unwrap();
        let concept = s.create_concept("基", None).unwrap();
        s.link_page_concept(&page.id, &concept.id, "describes")
            .unwrap();

        let abs = s.page_abs_path(&page).unwrap();
        std::fs::write(
            &abs,
            format!(
                "---\nid: {}\ntitle: 基\ndescription: 外部编辑器写的摘要\n---\n\n正文",
                page.id
            ),
        )
        .unwrap();

        let outcome = crate::watch::reconcile_project(&s, &project).unwrap();
        assert_eq!(outcome.added, 0, "路径没变，不算新增：{outcome:?}");
        assert_eq!(
            s.get_concept(&concept.id)
                .unwrap()
                .unwrap()
                .description
                .as_deref(),
            Some("外部编辑器写的摘要")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// frontmatter 没有摘要：用正文首段一次性回填进库，**不改 md**。
    #[test]
    fn a_missing_description_is_backfilled_into_sqlite_only() {
        let (s, dir, root) = project_store("desc-backfill");
        let project = s.create_project("P", &root.to_string_lossy()).unwrap();
        let page = s
            .create_page_in(
                &project.id,
                "",
                "群",
                "# 群\n\n群是一组元素再加上一个满足结合律的二元运算。\n\n更多。",
                "knowledge",
            )
            .unwrap();
        let concept = s.create_concept("群", None).unwrap();
        s.link_page_concept(&page.id, &concept.id, "describes")
            .unwrap();

        let abs = s.page_abs_path(&page).unwrap();
        let before = std::fs::read_to_string(&abs).unwrap();
        crate::watch::reconcile_project(&s, &project).unwrap();

        assert_eq!(
            s.get_concept(&concept.id)
                .unwrap()
                .unwrap()
                .description
                .as_deref(),
            Some("群是一组元素再加上一个满足结合律的二元运算。"),
            "回填取正文第一个非标题段落"
        );
        assert_eq!(
            std::fs::read_to_string(&abs).unwrap(),
            before,
            "回填只进库，不许改用户的文件"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 摘要参与检索。
    #[test]
    fn searching_hits_the_description() {
        let (s, dir, root) = project_store("desc-search");
        let project = s.create_project("P", &root.to_string_lossy()).unwrap();
        let page = s
            .create_page_in(&project.id, "", "G", "正文", "knowledge")
            .unwrap();
        let concept = s.create_concept("G", None).unwrap();
        s.link_page_concept(&page.id, &concept.id, "describes")
            .unwrap();
        s.save_page_body(&page, "正文", Some("对称性的度量"))
            .unwrap();

        let hits = s.search_concepts_in_project(&project.id, "对称").unwrap();
        assert_eq!(hits.len(), 1, "摘要要能搜到：{hits:?}");
        assert_eq!(hits[0].id, concept.id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 没改动点「保存」：不写盘、不升版本。
    #[test]
    fn saving_an_unchanged_body_keeps_the_version() {
        let (s, dir, root) = project_store("noop-save");
        let project = s.create_project("P", &root.to_string_lossy()).unwrap();
        let page = s
            .create_page_in(&project.id, "概念", "基", "正文\n", "knowledge")
            .unwrap();
        assert_eq!(page.version, 1);

        let same = s.save_page_body(&page, "正文\n", None).unwrap();
        assert_eq!(same, 1, "正文没变就不该升版本");
        assert_eq!(s.get_page(&page.id).unwrap().unwrap().version, 1);

        let bumped = s.save_page_body(&page, "改过\n", None).unwrap();
        assert_eq!(bumped, 2, "真改了才升");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 项目页面的正文读写必须落在**项目根**下。
    ///
    /// 2026-12-10 发现：`page_body` / `save_page_body` 曾经不看 `project_id`，
    /// 一律写进 `<workspace>/knowledge/<path>`。于是「保存」写的是一个影子文件，
    /// 项目目录里那份原件一直不变——崩溃草稿（`.swp`）也就无从谈起。
    #[test]
    fn a_project_page_reads_and_writes_inside_the_project_root() {
        let (s, dir, root) = project_store("page-io");
        let project = s.create_project("P", &root.to_string_lossy()).unwrap();
        let page = s
            .create_page_in(&project.id, "概念", "伽罗瓦群", "旧正文", "knowledge")
            .unwrap();

        let abs = s.page_abs_path(&page).unwrap();
        assert!(abs.starts_with(&root), "正文在项目根下：{}", abs.display());
        assert_eq!(s.page_body(&page).unwrap().trim(), "旧正文");

        s.save_page_body(&page, "新正文", None).unwrap();
        let raw = std::fs::read_to_string(&abs).unwrap();
        assert!(
            raw.contains("新正文"),
            "项目里的文件要变：{}",
            abs.display()
        );
        assert_eq!(s.page_body(&page).unwrap().trim(), "新正文");

        // 库里不该多出一份影子文件。
        let shadow = s.workspace().knowledge_dir().join(&page.path);
        assert!(
            !shadow.exists(),
            "正文不能在库里留影子：{}",
            shadow.display()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 同名分组要拒绝：目录已经在了就是「已存在」，不是「建好了」。
    #[test]
    fn creating_a_group_twice_is_refused() {
        let (s, dir, root) = project_store("group-dup");
        let project = s.create_project("P", &root.to_string_lossy()).unwrap();
        assert_eq!(
            s.create_group(&project.id, "math/algebra").unwrap(),
            "math/algebra"
        );

        let error = s
            .create_group(&project.id, "math/algebra")
            .expect_err("同名分组该被拒绝")
            .to_string();
        assert!(error.contains("已经存在"), "{error}");

        // 同名的**概念**不受影响：分组是目录，概念是文件。
        s.create_page_in(&project.id, "math/algebra", "基", "正文", "knowledge")
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concept_page_and_markdown_persist_on_disk() {
        let s = store();
        let c = s.create_concept("线性映射", Some("保持线性结构")).unwrap();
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
            .save_page_body(&page, "## Definition\n\n更新后的定义。", None)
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

    fn project_store(label: &str) -> (std::sync::Arc<Store>, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ueberneon-path-{label}-{}", new_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = crate::filesystem::Workspace::open(&dir).unwrap();
        let s = std::sync::Arc::new(Store::open(ws).unwrap());
        let root = dir.join("vault");
        std::fs::create_dir_all(&root).unwrap();
        (s, dir, root)
    }

    /// 标题直接变成文件名：用户要能在 Finder 里认出它。
    #[test]
    fn a_title_becomes_a_readable_file_name() {
        let (s, dir, root) = project_store("name");
        let project = s.create_project("几何", &root.to_string_lossy()).unwrap();

        let page = s
            .create_page_in(&project.id, "math/algebra", "伽罗瓦群", "正文", "knowledge")
            .unwrap();
        assert_eq!(page.path, "math/algebra/伽罗瓦群.md");
        let abs = root.join("math/algebra/伽罗瓦群.md");
        assert!(abs.exists(), "文件要真的落在项目目录里");

        let raw = crate::markdown::read_page(&abs).unwrap();
        assert!(raw.contains("title: 伽罗瓦群"), "{raw}");
        assert!(raw.contains(&format!("id: {}", page.id)), "{raw}");
        assert_eq!(s.page_abs_path(&page).unwrap(), abs);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 同名不覆盖：第二个叫「伽罗瓦群 2.md」。
    #[test]
    fn two_same_titles_get_two_paths() {
        let (s, dir, root) = project_store("dup");
        let project = s.create_project("几何", &root.to_string_lossy()).unwrap();
        let a = s
            .create_page_in(&project.id, "", "中心法则", "A", "knowledge")
            .unwrap();
        let b = s
            .create_page_in(&project.id, "", "中心法则", "B", "knowledge")
            .unwrap();
        assert_eq!(a.path, "中心法则.md");
        assert_eq!(b.path, "中心法则 2.md");
        assert_eq!(
            crate::markdown::read_page(&root.join(&b.path)).unwrap(),
            "---\nid: ".to_string() + &b.id + "\ntitle: 中心法则\n---\n\nB"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 两个项目各有一份同路径的文件（`UNIQUE(project_id, path)`）。
    #[test]
    fn two_projects_can_each_have_the_same_relative_path() {
        let (s, dir, root) = project_store("samepath");
        let a = s.create_project("A", &root.to_string_lossy()).unwrap();
        let other_root = dir.join("other");
        std::fs::create_dir_all(&other_root).unwrap();
        let b = s
            .create_project("B", &other_root.to_string_lossy())
            .unwrap();

        let pa = s
            .create_page_in(&a.id, "notes", "README", "A", "knowledge")
            .unwrap();
        let pb = s
            .create_page_in(&b.id, "notes", "README", "B", "knowledge")
            .unwrap();
        assert_eq!(pa.path, pb.path, "相对路径可以一样");
        assert_ne!(pa.project_id, pb.project_id);
        assert!(root.join("notes/README.md").exists());
        assert!(other_root.join("notes/README.md").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 改目录 + 改标题是同一次移动：文件挪过去、旧路径不在了、front-matter 跟着改。
    #[test]
    fn moving_a_page_renames_the_file_and_updates_the_path() {
        let (s, dir, root) = project_store("move");
        let project = s.create_project("几何", &root.to_string_lossy()).unwrap();
        let page = s
            .create_page_in(&project.id, "math/algebra", "伽罗瓦群", "正文", "knowledge")
            .unwrap();

        let moved = s
            .move_page(&page.id, Some("math/topology"), Some("基本群"))
            .unwrap();
        assert_eq!(moved.id, page.id, "移动不改身份");
        assert_eq!(moved.path, "math/topology/基本群.md");
        assert_eq!(moved.title, "基本群");

        assert!(
            !root.join("math/algebra/伽罗瓦群.md").exists(),
            "旧文件必须消失"
        );
        assert!(root.join("math/topology/基本群.md").exists());
        assert!(
            !root.join("math/algebra").exists(),
            "空掉的旧目录要顺手删掉"
        );
        let raw = crate::markdown::read_page(&root.join("math/topology/基本群.md")).unwrap();
        assert!(
            raw.contains("title: 基本群"),
            "front-matter 要跟着改：{raw}"
        );

        // 只改标题、不动目录。
        let renamed = s.move_page(&page.id, None, Some("同伦")).unwrap();
        assert_eq!(renamed.path, "math/topology/同伦.md");
        assert!(root.join("math/topology/同伦.md").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 地址不能借 `..` 跑出项目根。
    #[test]
    fn a_path_cannot_escape_the_project_root() {
        let (s, dir, root) = project_store("escape");
        let project = s.create_project("几何", &root.to_string_lossy()).unwrap();
        let error = s
            .create_page_in(&project.id, "../外面", "坏", "", "knowledge")
            .unwrap_err();
        assert!(error.to_string().contains("不能包含 `..`"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 项目不许嵌套：里面、外面、等于，三种都要挡。
    ///
    /// 内层目录里的每个 md 同时也在外层的树里——同一份文件两个地址，
    /// 两个项目各登记一次，改一个另一个就指向空气。
    #[test]
    fn projects_cannot_nest_inside_each_other() {
        let (s, dir, root) = project_store("nest");
        // 外层放在 `vault/deep`：这样它的父目录 `vault` 仍在工作区里，
        // 不会被"工作区不能当项目"那条先挡掉。
        let outer_root = root.join("deep");
        std::fs::create_dir_all(&outer_root).unwrap();
        s.create_project("外层", &outer_root.to_string_lossy())
            .unwrap();

        // 里面
        let inner = outer_root.join("algebra");
        std::fs::create_dir_all(&inner).unwrap();
        let error = s
            .create_project("内层", &inner.to_string_lossy())
            .unwrap_err();
        assert!(error.to_string().contains("不能在项目"), "{error}");

        // 外面（把已有项目包进来）：`vault` 是 `vault/deep` 的父目录。
        let error = s
            .create_project("更外层", &root.to_string_lossy())
            .unwrap_err();
        assert!(error.to_string().contains("不能嵌套"), "{error}");

        // 等于
        let error = s
            .create_project("重复", &outer_root.to_string_lossy())
            .unwrap_err();
        assert!(error.to_string().contains("已经被项目"), "{error}");

        // 前缀相似的兄弟目录不算嵌套：`vault2` 不是 `vault` 的子目录。
        let sibling = dir.join("vault2");
        std::fs::create_dir_all(&sibling).unwrap();
        s.create_project("兄弟", &sibling.to_string_lossy())
            .expect("同级的另一个目录可以建项目");

        // 带斜杠尾巴也一样拦。
        let error = s
            .create_project("带斜杠", &format!("{}/", outer_root.to_string_lossy()))
            .unwrap_err();
        assert!(error.to_string().contains("已经被项目"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 父目录也不能建：用户 2026-12-10「已经有项目的父目录也不能创建」。
    ///
    /// 与"里面"是同一条规则的两个方向，这里单独钉一遍——它们的报错文案不同，
    /// 用户看到的那句话必须说清楚是哪种情况。
    #[test]
    fn the_parent_of_a_project_cannot_become_a_project() {
        let (s, dir, root) = project_store("parent");
        let deep = root.join("a/b/c");
        std::fs::create_dir_all(&deep).unwrap();
        s.create_project("深层", &deep.to_string_lossy()).unwrap();

        // 逐级往上试：每一级都是"把已有项目包进来"。
        for parent in [root.join("a/b"), root.join("a"), root.clone()] {
            let error = s
                .create_project("父目录", &parent.to_string_lossy())
                .unwrap_err();
            assert!(
                error.to_string().contains("不能嵌套"),
                "{} 应该被拒：{error}",
                parent.display()
            );
        }

        // 工作区自己（及其祖先）也不行：`knowledge/` 会被当成笔记扫进来。
        let error = s
            .create_project("工作区", &dir.to_string_lossy())
            .unwrap_err();
        assert!(
            error.to_string().contains("工作区目录不能当项目"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 孤儿概念（没有归属项目的正文）要被收掉；项目里的概念一根汗毛都不许动。
    #[test]
    fn orphan_concepts_are_swept_and_project_ones_stay() {
        let (s, dir, root) = project_store("sweep-orphan");
        let project = s.create_project("几何", &root.to_string_lossy()).unwrap();

        // 项目里的概念：留着。
        let in_project = s
            .create_page_in(&project.id, "", "伽罗瓦群", "正文", "knowledge")
            .unwrap();
        let kept = s.create_concept("伽罗瓦群", None).unwrap();
        s.link_page_concept(&in_project.id, &kept.id, "describes")
            .unwrap();

        // 项目之外的（老路径）+ 完全没页面的：都要收掉。
        let legacy = s.create_page("甲", "正文", "knowledge").unwrap();
        let orphan = s.create_concept("甲", None).unwrap();
        s.link_page_concept(&legacy.id, &orphan.id, "describes")
            .unwrap();
        let pageless = s.create_concept("乙", None).unwrap();
        s.add_relation(&orphan.id, &kept.id, KnowledgeRelationType::PrerequisiteOf)
            .unwrap();

        let removed = s.sweep_orphan_concepts().unwrap();
        assert_eq!(removed, 2, "甲（老路径）与乙（没页面）都要走");
        assert!(
            s.get_concept(&kept.id).unwrap().is_some(),
            "项目里的概念不许动"
        );
        assert!(s.get_concept(&orphan.id).unwrap().is_none());
        assert!(s.get_concept(&pageless.id).unwrap().is_none());
        assert!(s.get_page(&legacy.id).unwrap().is_none(), "页面行也要走");
        assert!(
            !s.workspace().knowledge_dir().join(&legacy.path).exists(),
            "老路径的 md 文件也要收掉"
        );
        // 幂等：再扫一次什么都不做。
        assert_eq!(s.sweep_orphan_concepts().unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 先建分类再填概念：空目录也是一个分组。
    #[test]
    fn an_empty_group_exists_as_a_directory_and_is_listed() {
        let (s, dir, root) = project_store("group");
        let project = s.create_project("几何", &root.to_string_lossy()).unwrap();

        let created = s.create_group(&project.id, "math/algebra/").unwrap();
        assert_eq!(created, "math/algebra");
        assert!(root.join("math/algebra").is_dir());
        let groups = s.groups_for_project(&project.id).unwrap();
        assert!(groups.contains(&"math".to_string()), "{groups:?}");
        assert!(groups.contains(&"math/algebra".to_string()), "{groups:?}");

        // 再建一次要被拒（2026-12-10 用户：同名分组应该拒绝）。
        // 曾经这里是「目录已存在也不算错」——那句话让界面报两次「已建分组」。
        let error = s.create_group(&project.id, "math/algebra").unwrap_err();
        assert!(error.to_string().contains("已经存在"), "{error}");
        // 借 .. 跑出项目根要被拒。
        let error = s.create_group(&project.id, "../外面").unwrap_err();
        assert!(error.to_string().contains("不能包含 `..`"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 项目视图只列这个项目的概念。
    ///
    /// 用户 2026-12-09：新建一个空项目，左栏里却还列着别的概念。
    #[test]
    fn a_project_lists_only_its_own_concepts() {
        let (s, dir, root) = project_store("scope");
        let a = s.create_project("A", &root.to_string_lossy()).unwrap();
        let other_root = dir.join("other");
        std::fs::create_dir_all(&other_root).unwrap();
        let b = s
            .create_project("B", &other_root.to_string_lossy())
            .unwrap();

        let in_a = s
            .create_page_in(&a.id, "", "伽罗瓦群", "正文", "knowledge")
            .unwrap();
        let concept_a = s.create_concept("伽罗瓦群", None).unwrap();
        s.link_page_concept(&in_a.id, &concept_a.id, "describes")
            .unwrap();
        // B 里什么都没有；库里另有一个"没有归属"的概念。
        let orphan = s.create_concept("孤儿概念", None).unwrap();
        assert!(orphan.id != concept_a.id);

        let list_a = s.concepts_for_project(&a.id).unwrap();
        assert_eq!(list_a.len(), 1, "{list_a:?}");
        assert_eq!(list_a[0].id, concept_a.id);
        assert!(
            s.concepts_for_project(&b.id).unwrap().is_empty(),
            "空项目就是空的——不列别人的、也不列没有归属的"
        );
        assert_eq!(s.list_concepts().unwrap().len(), 2, "全局列表仍然是全量");

        // 检索也按项目收口。
        assert_eq!(
            s.search_concepts_in_project(&b.id, "伽罗瓦").unwrap().len(),
            0
        );
        assert_eq!(
            s.search_concepts_in_project(&a.id, "伽罗瓦").unwrap().len(),
            1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 应用**永远不删**项目目录里的文件。
    ///
    /// 上一版有个 `sweep_orphan_pages`：按 page id 删 `knowledge/pages/` 下没有登记的
    /// md。项目改成真实目录之后它就会删用户的笔记，所以整个删掉；这条测试守着
    /// 「扫描只加不减」。
    #[test]
    fn scanning_never_deletes_files_from_the_project() {
        let dir = std::env::temp_dir().join(format!("ueberneon-scan-{}", new_id("t")));
        let _ = std::fs::remove_dir_all(&dir);
        let ws = crate::filesystem::Workspace::open(&dir).unwrap();
        let s = Store::open(ws).unwrap();
        let root = dir.join("project");
        std::fs::create_dir_all(root.join("math/algebra")).unwrap();
        std::fs::write(
            root.join("math/algebra/伽罗瓦群.md"),
            "---\nid: keep-me\ntitle: 伽罗瓦群\n---\n\n正文\n",
        )
        .unwrap();
        // 没有登记的孤儿文件、非 md、交换文件：都不该被动。
        std::fs::write(root.join("孤儿.md"), "# 没人在库里提过\n").unwrap();
        std::fs::write(root.join("notes.txt"), "not markdown").unwrap();
        std::fs::write(root.join("伽罗瓦群.md.swp"), "swap").unwrap();

        let project = s.create_project("几何", &root.to_string_lossy()).unwrap();
        let added = s.scan_project(&project.id).unwrap();
        assert_eq!(added, 2, "两个 md 都要登记（孤儿也算，它是用户写的）");

        let pages = s.pages_for_project(&project.id).unwrap();
        assert_eq!(pages.len(), 2);
        assert!(
            pages
                .iter()
                .any(|page| page.path == "math/algebra/伽罗瓦群.md"),
            "路径要相对项目根：{pages:?}"
        );
        assert!(
            pages
                .iter()
                .any(|page| page.id == "keep-me" && page.title == "伽罗瓦群"),
            "front-matter 的 id 与 title 要认：{pages:?}"
        );

        // 再扫一次不重复登记。
        assert_eq!(s.scan_project(&project.id).unwrap(), 0);

        // 文件一个都不能少。
        for name in [
            "math/algebra/伽罗瓦群.md",
            "孤儿.md",
            "notes.txt",
            "伽罗瓦群.md.swp",
        ] {
            assert!(root.join(name).exists(), "扫描删掉了用户的文件：{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prerequisites_resolve_transitively_and_survive_cycles() {
        let s = store();
        let set = s.create_concept("集合", None).unwrap();
        let vs = s.create_concept("向量空间", None).unwrap();
        let lt = s.create_concept("线性映射", None).unwrap();
        let ev = s.create_concept("特征值", None).unwrap();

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
        let a = s.create_concept("A", None).unwrap();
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
        let c = s.create_concept("线性无关", None).unwrap();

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
        let c = s.create_concept("矩阵乘法", None).unwrap();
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
        s.create_concept("线性映射", None).unwrap();
        s.create_concept("线性无关", None).unwrap();
        s.create_concept("向量空间", None).unwrap();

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
                &["线性变换".to_string(), "linear transformation".to_string()],
                ConceptStatus::Saved,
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
        assert_eq!(reloaded.status, ConceptStatus::Saved);
    }

    #[test]
    fn concept_status_round_trips() {
        let s = store();
        let c = s
            .create_concept_full("特征空间", None, &[], ConceptStatus::Editing)
            .unwrap();
        assert_eq!(
            s.get_concept(&c.id).unwrap().unwrap().status,
            ConceptStatus::Editing
        );

        s.set_concept_status(&c.id, ConceptStatus::Saved).unwrap();
        assert_eq!(
            s.get_concept(&c.id).unwrap().unwrap().status,
            ConceptStatus::Saved
        );
    }

    /// 关系建立即进入图谱：没有"待审"这一步了。
    ///
    /// 以前这条测试盯的是"proposed 不进前置链"。审核队列删掉之后，
    /// 关系只有一种状态，这条测试改成盯住"建了就能遍历"。
    #[test]
    fn a_relation_is_in_the_graph_as_soon_as_it_exists() {
        let s = store();
        let a = s.create_concept("向量空间", None).unwrap();
        let b = s.create_concept("线性映射", None).unwrap();
        let c = s.create_concept("特征值", None).unwrap();

        s.add_relation(&a.id, &b.id, KnowledgeRelationType::PrerequisiteOf)
            .unwrap();
        s.add_relation(&b.id, &c.id, KnowledgeRelationType::PrerequisiteOf)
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
        let a = s.create_concept("行列式", None).unwrap();
        let b = s.create_concept("特征方程", None).unwrap();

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
        s.create_concept("增长率 50%", None).unwrap();
        s.create_concept("增长率 500%", None).unwrap();
        s.create_concept(r"反斜杠 a\b", None).unwrap();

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

// ── Analysis jobs ──────────────────────────────────────────────────────────

/// Result of applying extracted concepts, so the caller can report it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApplyOutcome {
    pub created: usize,
    pub updated: usize,
    pub matched_existing: usize,
    pub rejected_duplicates: usize,
}

impl Store {
    /// Latest parse run of a material — 块与段落都挂在产出它们的 run 上。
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
                        .create_concept(&format!("概念-{worker}-{i}"), None)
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
            store.create_concept("恢复可用", None).is_ok(),
            "store must remain usable after a caught reentrancy panic"
        );
    }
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

impl Store {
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
}

// ── Agent conversations ────────────────────────────────────────────────────

/// 会话列表的一行。
#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    pub id: Id,
    pub title: String,
    pub updated_at: Timestamp,
    pub messages: i64,
    pub rounds: i64,
    pub latest_question: String,
    pub latest_answer: String,
    pub edited_count: i64,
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

    // ── 这条对话动过哪些概念 ───────────────────────────────────────────────

    /// 记一条「这段对话碰过这个概念」（Agent 建/改，或人在对话里打开）。
    pub fn touch_session_concept(
        &self,
        session_id: &str,
        concept_id: &str,
        page_id: Option<&str>,
        title: &str,
    ) -> Result<()> {
        if session_id.is_empty() || concept_id.is_empty() {
            return Ok(());
        }
        let conn = self.conn();
        conn.execute(
            "INSERT INTO session_concepts (session_id,concept_id,page_id,title,updated_at)
             VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(session_id, concept_id) DO UPDATE SET
                page_id = COALESCE(excluded.page_id, session_concepts.page_id),
                title = excluded.title,
                updated_at = excluded.updated_at",
            params![session_id, concept_id, page_id, title, ts(now())],
        )?;
        Ok(())
    }

    /// 这段对话动过的概念（最近动过的在前）。
    pub fn session_concepts(&self, session_id: &str) -> Result<Vec<SessionConceptRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT concept_id,page_id,title FROM session_concepts
             WHERE session_id = ?1 ORDER BY updated_at DESC",
        )?;
        let rows = stmt
            .query_map(params![session_id], |row| {
                Ok(SessionConceptRow {
                    concept_id: row.get(0)?,
                    page_id: row.get(1)?,
                    title: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── 对话里改过的概念（一次性事件，下一轮送进上下文） ──────────────────

    /// 记一条「在对话里改了这条概念」。只由**对话内**的概念编辑器调。
    pub fn add_session_concept_edit(
        &self,
        session_id: &str,
        page_id: &str,
        title: &str,
        before_body: &str,
        after_body: &str,
    ) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO session_concept_edits
                (id,session_id,page_id,title,before_body,after_body,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                new_id("edit"),
                session_id,
                page_id,
                title,
                before_body,
                after_body,
                ts(now())
            ],
        )?;
        Ok(())
    }

    /// 这个会话攒下的改动，**不删**。请求失败时下一轮还能再带一遍。
    pub fn peek_session_concept_edits(&self, session_id: &str) -> Result<Vec<SessionConceptEdit>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT page_id,title,before_body,after_body,id FROM session_concept_edits
             WHERE session_id = ?1 ORDER BY created_at",
        )?;
        let rows = stmt
            .query_map(params![session_id], |row| {
                Ok(SessionConceptEdit {
                    id: row.get(4)?,
                    page_id: row.get(0)?,
                    title: row.get(1)?,
                    before_body: row.get(2)?,
                    after_body: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 这一轮真的发出去了，才把它们清掉（取走即删改成"成功才删"）。
    pub fn acknowledge_concept_edits(
        &self,
        session_id: &str,
        sent: &[SessionConceptEdit],
    ) -> Result<()> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        for edit in sent {
            tx.execute(
                "DELETE FROM session_concept_edits WHERE session_id=?1 AND id=?2",
                params![session_id, edit.id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 取走这个会话攒下的改动（取走即删：一次提问只带一遍）。
    pub fn take_session_concept_edits(&self, session_id: &str) -> Result<Vec<SessionConceptEdit>> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let rows = {
            let mut stmt = tx.prepare(
                "SELECT page_id,title,before_body,after_body,id FROM session_concept_edits
                 WHERE session_id = ?1 ORDER BY created_at",
            )?;
            stmt.query_map(params![session_id], |row| {
                Ok(SessionConceptEdit {
                    id: row.get(4)?,
                    page_id: row.get(0)?,
                    title: row.get(1)?,
                    before_body: row.get(2)?,
                    after_body: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        tx.execute(
            "DELETE FROM session_concept_edits WHERE session_id = ?1",
            params![session_id],
        )?;
        tx.commit()?;
        Ok(rows)
    }

    /// 这个会话绑了哪些项目（按名字排，稳定顺序）。空 = 未绑定。
    ///
    /// 用户 2026-12-10：项目在对话题里选，可以选多个——所以这里是一组，不是一个。
    pub fn session_projects(&self, session_id: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT p.id FROM agent_session_projects sp
             JOIN projects p ON p.id = sp.project_id
             WHERE sp.session_id = ?1
             ORDER BY p.name COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![session_id], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 重新设定这个会话绑定的项目（整体替换）。只影响后续消息，历史不重写。
    pub fn set_session_projects(&self, session_id: &str, project_ids: &[String]) -> Result<()> {
        // 先校验：不存在的项目不许悄悄写进去。
        for project in project_ids {
            if self.get_project(project)?.is_none() {
                return Err(anyhow!("项目不存在: {project}"));
            }
        }
        {
            let conn = self.conn();
            let exists: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM agent_sessions WHERE id = ?1",
                    params![session_id],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(anyhow!("会话不存在: {session_id}"));
            }
        }
        {
            let conn = self.conn();
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM agent_session_projects WHERE session_id = ?1",
                params![session_id],
            )?;
            for project in project_ids {
                tx.execute(
                    "INSERT OR IGNORE INTO agent_session_projects (session_id, project_id)
                     VALUES (?1, ?2)",
                    params![session_id, project],
                )?;
            }
            tx.execute(
                "UPDATE agent_sessions SET updated_at = ?2 WHERE id = ?1",
                params![session_id, ts(now())],
            )?;
            tx.commit()?;
        }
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
        // 这两张表没挂外键（草稿对话也能写），删会话时自己清。
        tx.execute(
            "DELETE FROM session_concept_edits WHERE session_id = ?1",
            params![session_id],
        )?;
        tx.execute(
            "DELETE FROM session_concepts WHERE session_id = ?1",
            params![session_id],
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
                    (SELECT COUNT(*) FROM agent_messages m WHERE m.session_id = s.id),
                    (SELECT COUNT(*) FROM agent_messages m WHERE m.session_id=s.id AND role='user'),
                    COALESCE((SELECT substr(content,1,180) FROM agent_messages m
                              WHERE m.session_id=s.id AND role='user'
                              ORDER BY created_at DESC,rowid DESC LIMIT 1),''),
                    COALESCE((SELECT substr(content,1,180) FROM agent_messages m
                              WHERE m.session_id=s.id AND role='assistant' AND trim(content)<>''
                              ORDER BY created_at DESC,rowid DESC LIMIT 1),''),
                    (SELECT COUNT(DISTINCT COALESCE(page_id,concept_id)) FROM session_concepts c WHERE c.session_id=s.id)
               FROM agent_sessions s
              ORDER BY s.updated_at DESC
              LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(
                params![i64::try_from(limit.max(1)).unwrap_or(i64::MAX)],
                |row| {
                    Ok(SessionRow {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        updated_at: parse_ts(&row.get::<_, String>(2)?),
                        messages: row.get::<_, i64>(3)?,
                        rounds: row.get(4)?,
                        latest_question: row.get(5)?,
                        latest_answer: row.get(6)?,
                        edited_count: row.get(7)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 只匹配用户可见的问答与标题。返回 ID，搜索不改变已加载会话和页签。
    pub fn matching_session_ids(&self, query: &str) -> Result<std::collections::HashSet<Id>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            r"SELECT s.id FROM agent_sessions s
              WHERE s.title LIKE ?1 ESCAPE '\' OR EXISTS(
                SELECT 1 FROM agent_messages m WHERE m.session_id=s.id
                AND m.role IN ('user','assistant') AND m.content LIKE ?1 ESCAPE '\')",
        )?;
        Ok(stmt
            .query_map([like_pattern(query.trim())], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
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
    /// 这次的材料片段（`【材料片段】…`），紧跟在同一轮提问之前。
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
        let untouched = s.create_concept("未接触概念", None).unwrap();
        let weak = s.create_concept("薄弱概念", None).unwrap();
        let strong = s.create_concept("已掌握概念", None).unwrap();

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
        let c = s.create_concept("某概念", None).unwrap();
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
        let c = s.create_concept("某概念", None).unwrap();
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
        let c = s.create_concept("某概念", None).unwrap();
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
        let c = s.create_concept("行列式", None).unwrap();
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

// ── Derivations ────────────────────────────────────────────────────────────

/// One block to insert, borrowed so callers do not clone their parse output.
pub struct NewBlock<'a> {
    pub block_type: &'a str,
    pub content: Option<&'a str>,
    pub locator_json: &'a str,
    pub block_order: i64,
}

/// 概念的一条依据：指向某个材料的某一段原文。
#[derive(Debug, Clone, PartialEq)]
/// 一段对话动过的一条概念。
pub struct SessionConceptRow {
    pub concept_id: String,
    pub page_id: Option<String>,
    pub title: String,
}

/// 对话里改过的一条概念（一次性事件，下一轮提问时被取走）。
pub struct SessionConceptEdit {
    pub id: String,
    pub page_id: String,
    pub title: String,
    pub before_body: String,
    pub after_body: String,
}

pub struct ConceptEvidenceRow {
    pub block_id: String,
    pub material_id: String,
    pub material_title: String,
    /// 页码（`SourceLocator::Pdf.page`）。非 PDF 材料为 `None`。
    pub page: Option<u32>,
    /// 原文片段；扫描件在 OCR 之前为 `None` —— 显示成「页级依据（原文未解析）」。
    pub content: Option<String>,
}

impl Store {
    /// Persist one derivation. Only structurally valid ones are stored, and the
    /// status starts at `unverified`: a model-written proof is not a proof.
    pub fn save_derivation(
        &self,
        concept_id: &str,
        derivation: &serde_json::Value,
    ) -> Result<bool> {
        let conn = self.conn();
        insert_derivation(&conn, concept_id, derivation)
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

/// Insert one derivation on an existing connection/transaction.
fn insert_derivation(
    conn: &Connection,
    concept_id: &str,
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
            (id,concept_id,premises_json,steps_json,conclusion,
             verification_status,verifier,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            new_id("deriv"),
            concept_id,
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

#[cfg(test)]
mod concept_status_tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn concept_evidence_rejects_an_unknown_block() {
        let s = store();
        let c = s.create_concept("线性映射", None).unwrap();
        assert!(
            s.add_concept_evidence(&c.id, "block-does-not-exist")
                .is_err(),
            "依据必须指向真实的段落块"
        );
    }

    /// 保存**不看依据**。
    ///
    /// 依据从闸门降成属性（`docs/decisions/0009`）：一个概念可以一处依据都没有，
    /// 人是它的作者，他按了保存就是保存。这条测试盯住"没有依据也能保存"，
    /// 以及"保存确实换了状态"。
    #[test]
    fn saving_is_not_gated_by_evidence() {
        let s = store();
        let c = s.create_concept("线性映射", None).unwrap();
        assert_eq!(s.concept_evidence(&c.id).unwrap().len(), 0);

        s.set_concept_status(&c.id, ueberneon_domain::ConceptStatus::Saved)
            .unwrap();
        let after = s.get_concept(&c.id).unwrap().unwrap();
        assert_eq!(after.status, ueberneon_domain::ConceptStatus::Saved);
    }

    /// 新概念从 `Editing` 开始，人点保存才变 `Saved`。
    #[test]
    fn a_new_concept_starts_editing() {
        let s = store();
        let c = s.create_concept("线性映射", None).unwrap();
        assert_eq!(c.status, ueberneon_domain::ConceptStatus::Editing);
    }
}

#[cfg(test)]
mod derivation_verdict_tests {
    use super::*;

    #[test]
    fn derivation_status_comes_from_the_verifier() {
        let s = Store::open_in_memory().unwrap();
        let c = s.create_concept("x", None).unwrap();

        s.save_derivation(
            &c.id,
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
        let c = s.create_concept("x", None).unwrap();
        for payload in [
            serde_json::json!({"steps": [{"statement": "s"}], "conclusion": "c"}),
            serde_json::json!({
                "steps": [{"statement": "s"}], "conclusion": "c",
                "verification_status": "probably_fine"
            }),
        ] {
            s.save_derivation(&c.id, &payload).unwrap();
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
