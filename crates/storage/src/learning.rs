//! Learning Space persistence.
//!
//! A plan is a *project*, not a course table: stages hold tasks, tasks have
//! explicit dependencies (so they can run in parallel), and progress is derived
//! rather than stored — a cached counter drifts the moment a task is reopened.

use anyhow::{Result, anyhow};
use rusqlite::{OptionalExtension, params};
use ueberneon_domain::{
    GoalConstraints, Id, LearningGoal, LearningOutcome, LearningPlan, LearningSession,
    LearningStage, LearningTask, PlanKnowledgeRole, PlanKnowledgeStatus, PlanStatus, SessionEvent,
    SessionEventType, StageStatus, TaskStatus, TaskType, Timestamp, WorkingNote,
};

use crate::store::Store;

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

/// Derived progress for a plan (or one stage).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

impl Progress {
    /// Integer percentage. A plan with no tasks reads as 0% rather than
    /// dividing by zero.
    pub fn percent(self) -> u32 {
        (self.done * 100).checked_div(self.total).unwrap_or(0) as u32
    }

    pub fn is_complete(self) -> bool {
        self.total > 0 && self.done == self.total
    }
}

impl Store {
    // ── plans ──────────────────────────────────────────────────────────────

    pub fn create_plan(
        &self,
        title: &str,
        description: Option<&str>,
        goal: &LearningGoal,
        status: PlanStatus,
    ) -> Result<LearningPlan> {
        let title = title.trim();
        if title.is_empty() {
            return Err(anyhow!("计划标题不能为空"));
        }
        let plan = LearningPlan {
            id: Store::next_id("plan"),
            title: title.to_string(),
            description: description.map(|d| d.to_string()),
            goal: goal.clone(),
            status,
            start_date: None,
            target_date: None,
            created_at: now(),
            updated_at: now(),
        };
        let goal_json = serde_json::to_string(&serde_json::json!({
            "schema_version": 1,
            "goal": plan.goal,
        }))?;
        self.conn().execute(
            "INSERT INTO learning_plans
                (id,title,description,goal_json,status,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                plan.id,
                plan.title,
                plan.description,
                goal_json,
                plan.status.as_str(),
                ts(plan.created_at),
                ts(plan.updated_at),
            ],
        )?;
        Ok(plan)
    }

    pub fn get_plan(&self, id: &str) -> Result<Option<LearningPlan>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT id,title,description,goal_json,status,start_date,target_date,
                        created_at,updated_at
                 FROM learning_plans WHERE id = ?1",
                params![id],
                row_to_plan,
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_plans(&self) -> Result<Vec<LearningPlan>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,description,goal_json,status,start_date,target_date,
                    created_at,updated_at
             FROM learning_plans
             WHERE status <> 'archived'
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt
            .query_map([], row_to_plan)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn set_plan_status(&self, plan_id: &str, status: PlanStatus) -> Result<()> {
        self.conn().execute(
            "UPDATE learning_plans SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![plan_id, status.as_str(), ts(now())],
        )?;
        Ok(())
    }

    pub fn update_plan_goal(&self, plan_id: &str, goal: &LearningGoal) -> Result<()> {
        let goal_json = serde_json::to_string(&serde_json::json!({
            "schema_version": 1,
            "goal": goal,
        }))?;
        self.conn().execute(
            "UPDATE learning_plans SET goal_json = ?2, updated_at = ?3 WHERE id = ?1",
            params![plan_id, goal_json, ts(now())],
        )?;
        Ok(())
    }

    /// Deleting a plan removes the plan and its tasks/stages. Curated knowledge,
    /// learning evidence and materials are untouched: the plan referenced them,
    /// it did not own them.
    pub fn delete_plan(&self, plan_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM learning_plans WHERE id = ?1", params![plan_id])?;
        Ok(())
    }

    // ── stages ─────────────────────────────────────────────────────────────

    pub fn add_stage(
        &self,
        plan_id: &str,
        title: &str,
        objective: &str,
        description: Option<&str>,
    ) -> Result<LearningStage> {
        if self.get_plan(plan_id)?.is_none() {
            return Err(anyhow!("计划不存在: {plan_id}"));
        }
        let order: i64 = self
            .conn()
            .query_row(
                "SELECT COALESCE(MAX(stage_order), -1) + 1 FROM learning_stages WHERE plan_id = ?1",
                params![plan_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let stage = LearningStage {
            id: Store::next_id("stage"),
            plan_id: plan_id.to_string(),
            title: title.trim().to_string(),
            description: description.map(|d| d.to_string()),
            objective: objective.trim().to_string(),
            order,
            status: if order == 0 {
                StageStatus::Active
            } else {
                StageStatus::Locked
            },
        };
        self.conn().execute(
            "INSERT INTO learning_stages
                (id,plan_id,title,description,objective,stage_order,status,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?8)",
            params![
                stage.id,
                stage.plan_id,
                stage.title,
                stage.description,
                stage.objective,
                stage.order,
                stage.status.as_str(),
                ts(now()),
            ],
        )?;
        Ok(stage)
    }

    pub fn stages(&self, plan_id: &str) -> Result<Vec<LearningStage>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,plan_id,title,description,objective,stage_order,status
             FROM learning_stages WHERE plan_id = ?1 ORDER BY stage_order",
        )?;
        let rows = stmt
            .query_map(params![plan_id], |row| {
                Ok(LearningStage {
                    id: row.get(0)?,
                    plan_id: row.get(1)?,
                    title: row.get(2)?,
                    description: row.get(3)?,
                    objective: row.get(4)?,
                    order: row.get(5)?,
                    status: StageStatus::from_str_lossy(&row.get::<_, String>(6)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── tasks ──────────────────────────────────────────────────────────────

    pub fn add_task(
        &self,
        plan_id: &str,
        stage_id: Option<&str>,
        title: &str,
        task_type: TaskType,
        description: Option<&str>,
        estimated_minutes: Option<i64>,
    ) -> Result<LearningTask> {
        if self.get_plan(plan_id)?.is_none() {
            return Err(anyhow!("计划不存在: {plan_id}"));
        }
        let order: i64 = self
            .conn()
            .query_row(
                "SELECT COALESCE(MAX(task_order), -1) + 1 FROM learning_tasks WHERE plan_id = ?1",
                params![plan_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let task = LearningTask {
            id: Store::next_id("task"),
            plan_id: plan_id.to_string(),
            stage_id: stage_id.map(|s| s.to_string()),
            title: title.trim().to_string(),
            description: description.map(|d| d.to_string()),
            task_type,
            status: TaskStatus::Available,
            estimated_minutes,
            order,
            depends_on: Vec::new(),
        };
        self.conn().execute(
            "INSERT INTO learning_tasks
                (id,plan_id,stage_id,title,description,task_type,status,estimated_minutes,
                 task_order,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10)",
            params![
                task.id,
                task.plan_id,
                task.stage_id,
                task.title,
                task.description,
                task.task_type.as_str(),
                task.status.as_str(),
                task.estimated_minutes,
                task.order,
                ts(now()),
            ],
        )?;
        Ok(task)
    }

    pub fn tasks(&self, plan_id: &str) -> Result<Vec<LearningTask>> {
        let tasks = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT id,plan_id,stage_id,title,description,task_type,status,
                        estimated_minutes,task_order
                 FROM learning_tasks WHERE plan_id = ?1 ORDER BY task_order",
            )?;
            stmt.query_map(params![plan_id], |row| {
                Ok(LearningTask {
                    id: row.get(0)?,
                    plan_id: row.get(1)?,
                    stage_id: row.get(2)?,
                    title: row.get(3)?,
                    description: row.get(4)?,
                    task_type: TaskType::from_str_lossy(&row.get::<_, String>(5)?),
                    status: TaskStatus::from_str_lossy(&row.get::<_, String>(6)?),
                    estimated_minutes: row.get(7)?,
                    order: row.get(8)?,
                    depends_on: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut out = Vec::with_capacity(tasks.len());
        for mut task in tasks {
            task.depends_on = self.task_dependencies(&task.id)?;
            out.push(task);
        }
        Ok(out)
    }

    pub fn task_dependencies(&self, task_id: &str) -> Result<Vec<Id>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT depends_on_task_id FROM task_dependencies WHERE task_id = ?1")?;
        let rows = stmt
            .query_map(params![task_id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Add a dependency, refusing cycles.
    ///
    /// A cycle would make the plan uncompletable with no visible cause, so it is
    /// rejected at write time with the offending chain in the message.
    pub fn add_task_dependency(&self, task_id: &str, depends_on: &str) -> Result<()> {
        if task_id == depends_on {
            return Err(anyhow!("任务不能依赖自己"));
        }
        // Reject if `depends_on` already (transitively) depends on `task_id`.
        if self.depends_transitively(depends_on, task_id)? {
            return Err(anyhow!(
                "这个依赖会造成循环：{depends_on} 已经（直接或间接）依赖 {task_id}"
            ));
        }
        self.conn().execute(
            "INSERT OR IGNORE INTO task_dependencies (task_id,depends_on_task_id)
             VALUES (?1,?2)",
            params![task_id, depends_on],
        )?;
        Ok(())
    }

    /// Does `from` depend on `target`, following the chain?
    pub fn depends_transitively(&self, from: &str, target: &str) -> Result<bool> {
        let conn = self.conn();
        let found: Option<i64> = conn
            .query_row(
                "WITH RECURSIVE deps(id) AS (
                     SELECT depends_on_task_id FROM task_dependencies WHERE task_id = ?1
                     UNION
                     SELECT d.depends_on_task_id FROM task_dependencies d
                     JOIN deps ON d.task_id = deps.id
                 )
                 SELECT 1 FROM deps WHERE id = ?2 LIMIT 1",
                params![from, target],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn set_task_status(&self, task_id: &str, status: TaskStatus) -> Result<()> {
        let completed_at = status.is_done().then(|| ts(now()));
        self.conn().execute(
            "UPDATE learning_tasks SET status = ?2, completed_at = ?3, updated_at = ?4
             WHERE id = ?1",
            params![task_id, status.as_str(), completed_at, ts(now())],
        )?;
        Ok(())
    }

    /// Tasks whose dependencies are all done — what the user can pick up now.
    pub fn actionable_tasks(&self, plan_id: &str) -> Result<Vec<LearningTask>> {
        let tasks = self.tasks(plan_id)?;
        // Owned keys: the filter below consumes `tasks`.
        let done: std::collections::HashMap<String, bool> = tasks
            .iter()
            .map(|t| (t.id.clone(), t.status.is_done()))
            .collect();
        Ok(tasks
            .into_iter()
            .filter(|task| {
                !task.status.is_done()
                    && task
                        .depends_on
                        .iter()
                        .all(|dep| done.get(dep).copied().unwrap_or(false))
            })
            .collect())
    }

    // ── progress ───────────────────────────────────────────────────────────

    pub fn plan_progress(&self, plan_id: &str) -> Result<Progress> {
        let conn = self.conn();
        let (done, total): (i64, i64) = conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN status IN ('completed','skipped') THEN 1 ELSE 0 END), 0),
                COUNT(*)
             FROM learning_tasks WHERE plan_id = ?1",
            params![plan_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Progress {
            done: done as usize,
            total: total as usize,
        })
    }

    pub fn stage_progress(&self, stage_id: &str) -> Result<Progress> {
        let conn = self.conn();
        let (done, total): (i64, i64) = conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN status IN ('completed','skipped') THEN 1 ELSE 0 END), 0),
                COUNT(*)
             FROM learning_tasks WHERE stage_id = ?1",
            params![stage_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Progress {
            done: done as usize,
            total: total as usize,
        })
    }
}

impl Store {
    /// Record a recommended resource. `material_id` stays NULL until the user
    /// actually imports the file — recommending is not acquiring.
    pub fn add_plan_resource(
        &self,
        plan_id: &str,
        title: &str,
        resource_type: &str,
        source_hint: Option<&str>,
        usage: Option<&str>,
    ) -> Result<String> {
        if self.get_plan(plan_id)?.is_none() {
            return Err(anyhow!("计划不存在: {plan_id}"));
        }
        let id = Store::next_id("resource");
        self.conn().execute(
            "INSERT INTO plan_resources
                (id,plan_id,title,resource_type,source_url,acquisition_status,usage,created_at)
             VALUES (?1,?2,?3,?4,?5,'discovered',?6,?7)",
            params![
                id,
                plan_id,
                title.trim(),
                resource_type,
                source_hint,
                usage,
                ts(now()),
            ],
        )?;
        Ok(id)
    }

    /// Link an imported material to a plan, idempotently.
    ///
    /// If the plan already references this material, the existing row is marked
    /// `imported` instead of creating a duplicate. The caller is expected to
    /// have already imported the file through `MaterialService::import`.
    pub fn link_plan_material(
        &self,
        plan_id: &str,
        material_id: &str,
        title: &str,
        resource_type: &str,
        source_url: Option<&str>,
        usage: Option<&str>,
    ) -> Result<String> {
        let conn = self.conn();
        let existing = conn
            .query_row(
                "SELECT id FROM plan_resources WHERE plan_id = ?1 AND material_id = ?2",
                params![plan_id, material_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        if let Some(id) = existing {
            conn.execute(
                "UPDATE plan_resources
                    SET acquisition_status = 'imported', title = ?2, source_url = ?3
                 WHERE id = ?1",
                params![id, title.trim(), source_url],
            )?;
            return Ok(id);
        }
        let id = Store::next_id("resource");
        conn.execute(
            "INSERT INTO plan_resources
                (id,plan_id,material_id,title,resource_type,source_url,acquisition_status,usage,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,'imported',?7,?8)",
            params![
                id,
                plan_id,
                material_id,
                title.trim(),
                resource_type,
                source_url,
                usage,
                ts(now()),
            ],
        )?;
        Ok(id)
    }

    pub fn plan_resources(&self, plan_id: &str) -> Result<Vec<PlanResourceRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title,resource_type,source_url,acquisition_status,usage,material_id
             FROM plan_resources WHERE plan_id = ?1 ORDER BY created_at",
        )?;
        let rows = stmt
            .query_map(params![plan_id], |row| {
                Ok(PlanResourceRow {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    resource_type: row.get(2)?,
                    source_hint: row.get(3)?,
                    acquisition_status: row.get(4)?,
                    usage: row.get(5)?,
                    material_id: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// A recommended or imported resource of a plan.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanResourceRow {
    pub id: Id,
    pub title: String,
    pub resource_type: String,
    /// Where to find it — never a download link for copyrighted files.
    pub source_hint: Option<String>,
    pub acquisition_status: String,
    pub usage: Option<String>,
    pub material_id: Option<Id>,
}

impl Store {
    // ── plan knowledge ────────────────────────────────────────────────────
    //
    // A plan *references* the global concept / candidate; it never owns a copy.
    // Exactly one of concept_id / candidate_id is set (DB CHECK enforces it).

    /// Link an existing global concept to a plan with a role.
    pub fn add_plan_concept(
        &self,
        plan_id: &str,
        concept_id: &str,
        role: PlanKnowledgeRole,
        priority: i64,
    ) -> Result<String> {
        if self.get_plan(plan_id)?.is_none() {
            return Err(anyhow!("计划不存在: {plan_id}"));
        }
        if self.get_concept(concept_id)?.is_none() {
            return Err(anyhow!("概念不存在: {concept_id}"));
        }
        // Re-adding the same concept+role is a no-op, not a duplicate.
        let existing: Option<String> = self
            .conn()
            .query_row(
                "SELECT id FROM plan_knowledge WHERE plan_id=?1 AND concept_id=?2 AND role=?3",
                params![plan_id, concept_id, role.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        let id = Store::next_id("pknow");
        let now = ts(now());
        self.conn().execute(
            "INSERT INTO plan_knowledge
                (id,plan_id,concept_id,candidate_id,role,priority,status,created_at,updated_at)
             VALUES (?1,?2,?3,NULL,?4,?5,'not_started',?6,?6)",
            params![id, plan_id, concept_id, role.as_str(), priority, now],
        )?;
        Ok(id)
    }

    /// Link a knowledge candidate to a plan (before it is promoted to a concept).
    pub fn add_plan_candidate(
        &self,
        plan_id: &str,
        candidate_id: &str,
        role: PlanKnowledgeRole,
        priority: i64,
    ) -> Result<String> {
        if self.get_plan(plan_id)?.is_none() {
            return Err(anyhow!("计划不存在: {plan_id}"));
        }
        let exists: Option<String> = self
            .conn()
            .query_row(
                "SELECT id FROM knowledge_candidates WHERE id = ?1",
                params![candidate_id],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(anyhow!("候选知识不存在: {candidate_id}"));
        }
        let existing: Option<String> = self
            .conn()
            .query_row(
                "SELECT id FROM plan_knowledge WHERE plan_id=?1 AND candidate_id=?2 AND role=?3",
                params![plan_id, candidate_id, role.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        let id = Store::next_id("pknow");
        let now = ts(now());
        self.conn().execute(
            "INSERT INTO plan_knowledge
                (id,plan_id,concept_id,candidate_id,role,priority,status,created_at,updated_at)
             VALUES (?1,?2,NULL,?3,?4,?5,'not_started',?6,?6)",
            params![id, plan_id, candidate_id, role.as_str(), priority, now],
        )?;
        Ok(id)
    }

    /// The plan's knowledge scope, with titles resolved from the referenced
    /// concept or candidate.
    pub fn plan_knowledge(&self, plan_id: &str) -> Result<Vec<PlanKnowledgeRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT pk.id, pk.concept_id, pk.candidate_id, pk.role, pk.priority, pk.status,
                    COALESCE(c.title, kc.title, '')
             FROM plan_knowledge pk
             LEFT JOIN concepts c ON c.id = pk.concept_id
             LEFT JOIN knowledge_candidates kc ON kc.id = pk.candidate_id
             WHERE pk.plan_id = ?1
             ORDER BY pk.priority DESC, pk.role, pk.created_at",
        )?;
        let rows = stmt
            .query_map(params![plan_id], |row| {
                Ok(PlanKnowledgeRow {
                    id: row.get(0)?,
                    concept_id: row.get(1)?,
                    candidate_id: row.get(2)?,
                    role: PlanKnowledgeRole::from_str_lossy(&row.get::<_, String>(3)?),
                    priority: row.get(4)?,
                    status: PlanKnowledgeStatus::from_str_lossy(&row.get::<_, String>(5)?),
                    title: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn set_plan_knowledge_status(
        &self,
        pk_id: &str,
        status: PlanKnowledgeStatus,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE plan_knowledge SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![pk_id, status.as_str(), ts(now())],
        )?;
        Ok(())
    }

    pub fn remove_plan_knowledge(&self, pk_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM plan_knowledge WHERE id = ?1", params![pk_id])?;
        Ok(())
    }

    // ── working notes ─────────────────────────────────────────────────────
    //
    // Free-form study notes. Not structured knowledge: the user writes, the
    // Agent can later help turn notes into candidates or proposals.

    pub fn add_working_note(
        &self,
        plan_id: &str,
        title: Option<&str>,
        content: &str,
    ) -> Result<WorkingNote> {
        if self.get_plan(plan_id)?.is_none() {
            return Err(anyhow!("计划不存在: {plan_id}"));
        }
        let content = content.trim();
        if content.is_empty() {
            return Err(anyhow!("笔记内容不能为空"));
        }
        let note = WorkingNote {
            id: Store::next_id("note"),
            plan_id: plan_id.to_string(),
            title: title
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            content: content.to_string(),
            created_at: now(),
            updated_at: now(),
        };
        let t = ts(now());
        self.conn().execute(
            "INSERT INTO working_notes (id,plan_id,title,content,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?5)",
            params![note.id, note.plan_id, note.title, note.content, t],
        )?;
        Ok(note)
    }

    pub fn working_notes(&self, plan_id: &str) -> Result<Vec<WorkingNote>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,plan_id,title,content,created_at,updated_at
             FROM working_notes WHERE plan_id = ?1 ORDER BY updated_at DESC",
        )?;
        let rows = stmt
            .query_map(params![plan_id], |row| {
                Ok(WorkingNote {
                    id: row.get(0)?,
                    plan_id: row.get(1)?,
                    title: row.get(2)?,
                    content: row.get(3)?,
                    created_at: parse_ts(&row.get::<_, String>(4)?),
                    updated_at: parse_ts(&row.get::<_, String>(5)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn update_working_note(
        &self,
        note_id: &str,
        title: Option<&str>,
        content: &str,
    ) -> Result<()> {
        let content = content.trim();
        if content.is_empty() {
            return Err(anyhow!("笔记内容不能为空"));
        }
        self.conn().execute(
            "UPDATE working_notes SET title = ?2, content = ?3, updated_at = ?4 WHERE id = ?1",
            params![
                note_id,
                title.map(str::trim).filter(|s| !s.is_empty()),
                content,
                ts(now()),
            ],
        )?;
        Ok(())
    }

    pub fn delete_working_note(&self, note_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM working_notes WHERE id = ?1", params![note_id])?;
        Ok(())
    }

    // ── learning sessions ─────────────────────────────────────────────────

    /// Start a study session. A plan can only have one running session at a
    /// time; starting a new one while one is open is refused.
    pub fn start_session(&self, plan_id: &str, task_id: Option<&str>) -> Result<LearningSession> {
        if self.get_plan(plan_id)?.is_none() {
            return Err(anyhow!("计划不存在: {plan_id}"));
        }
        if let Some(active) = self.active_session(plan_id)? {
            return Err(anyhow!("已有进行中的会话，先结束它（{}）", active.id));
        }
        let session = LearningSession {
            id: Store::next_id("session"),
            plan_id: plan_id.to_string(),
            task_id: task_id.map(str::to_string),
            started_at: now(),
            ended_at: None,
            summary: None,
            notes: None,
            created_at: now(),
        };
        let t = ts(session.started_at);
        self.conn().execute(
            "INSERT INTO learning_sessions
                (id,plan_id,task_id,started_at,ended_at,summary,notes,created_at)
             VALUES (?1,?2,?3,?4,NULL,NULL,NULL,?4)",
            params![session.id, session.plan_id, session.task_id, t],
        )?;
        Ok(session)
    }

    /// Close the running session for a plan.
    pub fn end_session(
        &self,
        session_id: &str,
        summary: Option<&str>,
        notes: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE learning_sessions
                SET ended_at = ?2, summary = ?3, notes = ?4
             WHERE id = ?1",
            params![session_id, ts(now()), summary, notes],
        )?;
        Ok(())
    }

    /// The still-running session of a plan, if any.
    pub fn active_session(&self, plan_id: &str) -> Result<Option<LearningSession>> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT id,plan_id,task_id,started_at,ended_at,summary,notes,created_at
                 FROM learning_sessions WHERE plan_id = ?1 AND ended_at IS NULL
                 ORDER BY started_at DESC LIMIT 1",
                params![plan_id],
                row_to_session,
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_sessions(&self, plan_id: &str) -> Result<Vec<LearningSession>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,plan_id,task_id,started_at,ended_at,summary,notes,created_at
             FROM learning_sessions WHERE plan_id = ?1 ORDER BY started_at DESC",
        )?;
        let rows = stmt
            .query_map(params![plan_id], row_to_session)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn record_session_event(
        &self,
        session_id: &str,
        event_type: SessionEventType,
        reference_id: Option<&str>,
        description: Option<&str>,
    ) -> Result<String> {
        let id = Store::next_id("sevent");
        self.conn().execute(
            "INSERT INTO session_events
                (id,session_id,event_type,reference_id,description,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                id,
                session_id,
                event_type.as_str(),
                reference_id,
                description,
                ts(now()),
            ],
        )?;
        Ok(id)
    }

    pub fn session_events(&self, session_id: &str) -> Result<Vec<SessionEvent>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,session_id,event_type,reference_id,description,created_at
             FROM session_events WHERE session_id = ?1 ORDER BY created_at",
        )?;
        let rows = stmt
            .query_map(params![session_id], |row| {
                Ok(SessionEvent {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    event_type: SessionEventType::from_str_lossy(&row.get::<_, String>(2)?),
                    reference_id: row.get(3)?,
                    description: row.get(4)?,
                    created_at: parse_ts(&row.get::<_, String>(5)?),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// One row of a plan's knowledge scope, with the referenced title resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanKnowledgeRow {
    pub id: Id,
    pub concept_id: Option<Id>,
    pub candidate_id: Option<Id>,
    pub role: PlanKnowledgeRole,
    pub priority: i64,
    pub status: PlanKnowledgeStatus,
    pub title: String,
}

fn row_to_plan(row: &rusqlite::Row<'_>) -> rusqlite::Result<LearningPlan> {
    let goal_json: String = row.get(3)?;
    let goal = parse_goal(&goal_json);
    Ok(LearningPlan {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        goal,
        status: PlanStatus::from_str_lossy(&row.get::<_, String>(4)?),
        start_date: row.get(5)?,
        target_date: row.get(6)?,
        created_at: parse_ts(&row.get::<_, String>(7)?),
        updated_at: parse_ts(&row.get::<_, String>(8)?),
    })
}

fn row_to_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<LearningSession> {
    let ended: Option<String> = row.get(4)?;
    Ok(LearningSession {
        id: row.get(0)?,
        plan_id: row.get(1)?,
        task_id: row.get(2)?,
        started_at: parse_ts(&row.get::<_, String>(3)?),
        ended_at: ended.map(|s| parse_ts(&s)),
        summary: row.get(5)?,
        notes: row.get(6)?,
        created_at: parse_ts(&row.get::<_, String>(7)?),
    })
}

/// Tolerate both the versioned envelope and a bare goal object, so an older or
/// hand-edited database does not become unreadable.
fn parse_goal(raw: &str) -> LearningGoal {
    let fallback = LearningGoal {
        topic: String::new(),
        description: None,
        outcomes: Vec::new(),
        constraints: GoalConstraints::default(),
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return fallback;
    };
    let goal_value = value.get("goal").cloned().unwrap_or(value);
    serde_json::from_value::<LearningGoal>(goal_value).unwrap_or(fallback)
}

/// Convenience used by the Agent when materializing a generated plan.
pub fn goal_from_parts(
    topic: &str,
    description: Option<String>,
    outcomes: Vec<(String, Option<ueberneon_domain::Ability>)>,
    constraints: GoalConstraints,
) -> LearningGoal {
    LearningGoal {
        topic: topic.to_string(),
        description,
        outcomes: outcomes
            .into_iter()
            .map(|(description, target_ability)| LearningOutcome {
                description,
                target_ability,
            })
            .collect(),
        constraints,
    }
}

// Re-exported for callers that only need the type.
pub use ueberneon_domain::LearningGoal as Goal;

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    fn goal(topic: &str) -> LearningGoal {
        goal_from_parts(topic, None, Vec::new(), GoalConstraints::default())
    }

    #[test]
    fn plan_round_trips_with_its_goal() {
        let s = store();
        let goal = LearningGoal {
            topic: "线性代数".into(),
            description: Some("系统学习".into()),
            outcomes: vec![LearningOutcome {
                description: "能解释线性映射".into(),
                target_ability: Some(ueberneon_domain::Ability::Explain),
            }],
            constraints: GoalConstraints {
                available_time_per_week: Some(6),
                preferred_depth: Some("intermediate".into()),
                current_level: Some("有微积分基础".into()),
            },
        };
        let plan = s
            .create_plan(
                "线性代数系统学习",
                Some("从基础到特征值"),
                &goal,
                PlanStatus::Draft,
            )
            .unwrap();

        let reloaded = s.get_plan(&plan.id).unwrap().unwrap();
        assert_eq!(reloaded.title, "线性代数系统学习");
        assert_eq!(reloaded.goal.topic, "线性代数");
        assert_eq!(reloaded.goal.outcomes.len(), 1);
        assert_eq!(
            reloaded.goal.outcomes[0].target_ability,
            Some(ueberneon_domain::Ability::Explain)
        );
        assert_eq!(reloaded.goal.constraints.available_time_per_week, Some(6));
        assert_eq!(reloaded.status, PlanStatus::Draft);
    }

    #[test]
    fn stages_are_ordered_and_the_first_is_active() {
        let s = store();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Draft)
            .unwrap();
        let a = s.add_stage(&plan.id, "基础", "掌握向量空间", None).unwrap();
        let b = s.add_stage(&plan.id, "进阶", "掌握线性映射", None).unwrap();

        assert_eq!(a.order, 0);
        assert_eq!(b.order, 1);
        assert_eq!(a.status, StageStatus::Active);
        assert_eq!(b.status, StageStatus::Locked, "later stages start locked");

        let stages = s.stages(&plan.id).unwrap();
        assert_eq!(stages.len(), 2);
        assert_eq!(stages[1].title, "进阶");
    }

    #[test]
    fn progress_is_derived_not_stored() {
        let s = store();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Active)
            .unwrap();
        let t1 = s
            .add_task(&plan.id, None, "读第 1 章", TaskType::Read, None, Some(30))
            .unwrap();
        let t2 = s
            .add_task(&plan.id, None, "做练习", TaskType::Exercise, None, Some(45))
            .unwrap();

        assert_eq!(
            s.plan_progress(&plan.id).unwrap(),
            Progress { done: 0, total: 2 }
        );

        s.set_task_status(&t1.id, TaskStatus::Completed).unwrap();
        let p = s.plan_progress(&plan.id).unwrap();
        assert_eq!(p, Progress { done: 1, total: 2 });
        assert_eq!(p.percent(), 50);

        // Skipping counts as done: otherwise a plan can never finish.
        s.set_task_status(&t2.id, TaskStatus::Skipped).unwrap();
        let p = s.plan_progress(&plan.id).unwrap();
        assert!(p.is_complete());
        assert_eq!(p.percent(), 100);
    }

    #[test]
    fn dependencies_gate_actionable_tasks() {
        let s = store();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Active)
            .unwrap();
        let a = s
            .add_task(&plan.id, None, "A", TaskType::Read, None, None)
            .unwrap();
        let b = s
            .add_task(&plan.id, None, "B", TaskType::Read, None, None)
            .unwrap();
        s.add_task_dependency(&b.id, &a.id).unwrap();

        let actionable = s.actionable_tasks(&plan.id).unwrap();
        assert_eq!(actionable.len(), 1);
        assert_eq!(actionable[0].id, a.id, "B is blocked by A");

        s.set_task_status(&a.id, TaskStatus::Completed).unwrap();
        let actionable = s.actionable_tasks(&plan.id).unwrap();
        assert_eq!(actionable.len(), 1);
        assert_eq!(actionable[0].id, b.id);
    }

    /// A cycle makes the plan silently uncompletable, so it must be refused.
    #[test]
    fn dependency_cycles_are_rejected() {
        let s = store();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Active)
            .unwrap();
        let a = s
            .add_task(&plan.id, None, "A", TaskType::Read, None, None)
            .unwrap();
        let b = s
            .add_task(&plan.id, None, "B", TaskType::Read, None, None)
            .unwrap();
        let c = s
            .add_task(&plan.id, None, "C", TaskType::Read, None, None)
            .unwrap();

        s.add_task_dependency(&b.id, &a.id).unwrap();
        s.add_task_dependency(&c.id, &b.id).unwrap();

        let err = s.add_task_dependency(&a.id, &c.id).unwrap_err().to_string();
        assert!(err.contains("循环"), "unexpected error: {err}");
        // Self-dependency too.
        assert!(s.add_task_dependency(&a.id, &a.id).is_err());

        // The valid chain still works: A has no deps, so it is actionable.
        assert_eq!(s.actionable_tasks(&plan.id).unwrap()[0].id, a.id);
    }

    #[test]
    fn deleting_a_plan_leaves_curated_knowledge_alone() {
        let s = store();
        let concept = s.create_concept("向量空间", None, None).unwrap();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Draft)
            .unwrap();
        s.add_task(&plan.id, None, "读", TaskType::Read, None, None)
            .unwrap();
        s.add_evidence(
            &concept.id,
            ueberneon_domain::EvidenceType::Reading,
            "读过",
            None,
        )
        .unwrap();

        s.delete_plan(&plan.id).unwrap();
        assert!(s.get_plan(&plan.id).unwrap().is_none());
        assert!(s.tasks(&plan.id).unwrap().is_empty(), "tasks cascade");
        assert!(
            s.get_concept(&concept.id).unwrap().is_some(),
            "concepts are not owned by the plan"
        );
        assert_eq!(
            s.list_evidence(&concept.id).unwrap().len(),
            1,
            "evidence survives"
        );
    }

    #[test]
    fn missing_plan_is_an_error_not_a_silent_noop() {
        let s = store();
        assert!(s.add_stage("nope", "t", "o", None).is_err());
        assert!(
            s.add_task("nope", None, "t", TaskType::Read, None, None)
                .is_err()
        );
    }

    #[test]
    fn linking_a_material_is_idempotent() {
        let s = store();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Draft)
            .unwrap();
        let (material, _) = s
            .create_material(
                "mat-1",
                "线性代数（OpenStax）",
                "pdf",
                crate::store::MaterialVersionInput {
                    original_path: "materials/originals/mat-1/original.pdf",
                    file_name: "linear-algebra.pdf",
                    mime_type: Some("application/pdf"),
                    file_size: 1234,
                    sha256: "abc",
                },
            )
            .unwrap();

        let id1 = s
            .link_plan_material(
                &plan.id,
                &material.id,
                "线性代数（OpenStax）",
                "book",
                Some("https://openstax.org/books/college-algebra-2e"),
                Some("主教材"),
            )
            .unwrap();
        let id2 = s
            .link_plan_material(
                &plan.id,
                &material.id,
                "线性代数（OpenStax）",
                "book",
                Some("https://openstax.org/books/college-algebra-2e"),
                Some("主教材"),
            )
            .unwrap();
        assert_eq!(id1, id2, "same material links to one resource");

        let resources = s.plan_resources(&plan.id).unwrap();
        assert_eq!(resources.len(), 1);
        assert_eq!(
            resources[0].material_id.as_deref(),
            Some(material.id.as_str())
        );
        assert_eq!(resources[0].acquisition_status, "imported");
    }

    #[test]
    fn plan_knowledge_links_global_concepts_with_roles() {
        let s = store();
        let concept = s.create_concept("向量空间", None, None).unwrap();
        let concept2 = s.create_concept("线性映射", None, None).unwrap();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Draft)
            .unwrap();

        let id1 = s
            .add_plan_concept(&plan.id, &concept.id, PlanKnowledgeRole::Prerequisite, 10)
            .unwrap();
        let id1_again = s
            .add_plan_concept(&plan.id, &concept.id, PlanKnowledgeRole::Prerequisite, 10)
            .unwrap();
        assert_eq!(id1, id1_again, "same concept + role is a no-op");
        s.add_plan_concept(&plan.id, &concept.id, PlanKnowledgeRole::Target, 0)
            .unwrap();
        s.add_plan_concept(&plan.id, &concept2.id, PlanKnowledgeRole::Target, 0)
            .unwrap();

        let rows = s.plan_knowledge(&plan.id).unwrap();
        assert_eq!(rows.len(), 3);
        // Higher priority sorts first.
        assert_eq!(rows[0].role, PlanKnowledgeRole::Prerequisite);
        assert_eq!(rows[0].title, "向量空间");
        assert_eq!(rows[0].status, PlanKnowledgeStatus::NotStarted);

        s.set_plan_knowledge_status(&rows[0].id, PlanKnowledgeStatus::Verified)
            .unwrap();
        let rows = s.plan_knowledge(&plan.id).unwrap();
        assert_eq!(rows[0].status, PlanKnowledgeStatus::Verified);

        s.remove_plan_knowledge(&rows[1].id).unwrap();
        assert_eq!(s.plan_knowledge(&plan.id).unwrap().len(), 2);
    }

    #[test]
    fn plan_knowledge_rejects_unknown_concepts_and_candidates() {
        let s = store();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Draft)
            .unwrap();
        assert!(
            s.add_plan_concept(&plan.id, "nope", PlanKnowledgeRole::Target, 0)
                .is_err()
        );
        assert!(
            s.add_plan_candidate(&plan.id, "nope", PlanKnowledgeRole::Target, 0)
                .is_err()
        );
    }

    #[test]
    fn working_notes_round_trip_and_cascade_with_the_plan() {
        let s = store();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Draft)
            .unwrap();

        let note = s
            .add_working_note(
                &plan.id,
                Some("对特征值的理解"),
                "特征值描述线性变换对某个特殊方向的缩放。",
            )
            .unwrap();
        assert_eq!(note.title.as_deref(), Some("对特征值的理解"));

        let notes = s.working_notes(&plan.id).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].content, "特征值描述线性变换对某个特殊方向的缩放。");

        s.update_working_note(
            &note.id,
            Some("对特征值的理解"),
            "修正：特征值是标量，不是方向。",
        )
        .unwrap();
        let notes = s.working_notes(&plan.id).unwrap();
        assert_eq!(notes[0].content, "修正：特征值是标量，不是方向。");

        s.delete_working_note(&note.id).unwrap();
        assert!(s.working_notes(&plan.id).unwrap().is_empty());

        // Empty content is refused.
        assert!(s.add_working_note(&plan.id, None, "  ").is_err());

        // Deleting the plan cascades its notes away.
        let n2 = s.add_working_note(&plan.id, None, "临时").unwrap();
        let _ = n2;
        s.delete_plan(&plan.id).unwrap();
        assert!(s.working_notes(&plan.id).unwrap().is_empty());
    }

    #[test]
    fn sessions_run_one_at_a_time_and_record_events() {
        let s = store();
        let plan = s
            .create_plan("p", None, &goal("t"), PlanStatus::Active)
            .unwrap();
        let task = s
            .add_task(&plan.id, None, "读第 1 章", TaskType::Read, None, None)
            .unwrap();

        let session = s.start_session(&plan.id, Some(&task.id)).unwrap();
        assert_eq!(session.task_id.as_deref(), Some(task.id.as_str()));
        assert!(s.active_session(&plan.id).unwrap().is_some());

        // A second session is refused while one is open.
        assert!(s.start_session(&plan.id, None).is_err());

        s.record_session_event(
            &session.id,
            SessionEventType::Reading,
            None,
            Some("读了第 1 页"),
        )
        .unwrap();
        s.record_session_event(
            &session.id,
            SessionEventType::Question,
            None,
            Some("什么是向量空间"),
        )
        .unwrap();
        let events = s.session_events(&session.id).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].event_type, SessionEventType::Question);

        s.end_session(&session.id, Some("读完第 1 章"), None)
            .unwrap();
        assert!(s.active_session(&plan.id).unwrap().is_none());
        let sessions = s.list_sessions(&plan.id).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].summary.as_deref(), Some("读完第 1 章"));
        assert!(sessions[0].ended_at.is_some());
    }
}
