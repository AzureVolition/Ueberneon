-- 0007: Learning Space
--
-- 学习计划是「共同编辑 Wiki 的计划」，不是课程表：它引用全局 Concept，
-- 不复制一份独立知识库。DELETE 计划不能带走已经产生的正式知识与证据
-- （见文件末尾的说明）。

CREATE TABLE IF NOT EXISTS learning_plans (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    description TEXT,
    -- 目标结构随版本演进，用 JSON 存但带 schema_version，便于迁移。
    goal_json   TEXT NOT NULL DEFAULT '{}',
    status      TEXT NOT NULL DEFAULT 'draft',
    start_date  TEXT,
    target_date TEXT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS learning_stages (
    id            TEXT PRIMARY KEY,
    plan_id       TEXT NOT NULL REFERENCES learning_plans(id) ON DELETE CASCADE,
    title         TEXT NOT NULL,
    description   TEXT,
    objective     TEXT NOT NULL DEFAULT '',
    stage_order   INTEGER NOT NULL,
    status        TEXT NOT NULL DEFAULT 'available',
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_stages_plan
    ON learning_stages(plan_id, stage_order);

CREATE TABLE IF NOT EXISTS learning_tasks (
    id                TEXT PRIMARY KEY,
    plan_id           TEXT NOT NULL REFERENCES learning_plans(id) ON DELETE CASCADE,
    stage_id          TEXT REFERENCES learning_stages(id) ON DELETE SET NULL,
    title             TEXT NOT NULL,
    description       TEXT,
    task_type         TEXT NOT NULL DEFAULT 'read',
    status            TEXT NOT NULL DEFAULT 'pending',
    estimated_minutes INTEGER,
    task_order        INTEGER NOT NULL DEFAULT 0,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    completed_at      TEXT
);

CREATE INDEX IF NOT EXISTS idx_tasks_plan
    ON learning_tasks(plan_id, task_order);

-- 依赖独立成表：任务可以并行，用 order 表达依赖是错的。
CREATE TABLE IF NOT EXISTS task_dependencies (
    task_id            TEXT NOT NULL REFERENCES learning_tasks(id) ON DELETE CASCADE,
    depends_on_task_id TEXT NOT NULL REFERENCES learning_tasks(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, depends_on_task_id),
    CHECK (task_id <> depends_on_task_id)
);

CREATE TABLE IF NOT EXISTS plan_resources (
    id                 TEXT PRIMARY KEY,
    plan_id            TEXT NOT NULL REFERENCES learning_plans(id) ON DELETE CASCADE,
    material_id        TEXT REFERENCES materials(id) ON DELETE SET NULL,
    title              TEXT NOT NULL,
    resource_type      TEXT NOT NULL DEFAULT 'book',
    source_url         TEXT,
    acquisition_status TEXT NOT NULL DEFAULT 'discovered',
    usage              TEXT,
    created_at         TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_resources_plan
    ON plan_resources(plan_id);

-- 计划 ↔ 全局知识的关联。同一个 Concept 在全局只有一份，
-- 多个计划通过这张表引用它。
CREATE TABLE IF NOT EXISTS plan_knowledge (
    id           TEXT PRIMARY KEY,
    plan_id      TEXT NOT NULL REFERENCES learning_plans(id) ON DELETE CASCADE,
    concept_id   TEXT REFERENCES concepts(id),
    candidate_id TEXT REFERENCES knowledge_candidates(id),
    role         TEXT NOT NULL DEFAULT 'target',
    priority     INTEGER NOT NULL DEFAULT 0,
    status       TEXT NOT NULL DEFAULT 'not_started',
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    -- 必须恰好指向一个：概念或候选，不能都指或都不指。
    CHECK (
        (concept_id IS NOT NULL AND candidate_id IS NULL)
        OR (concept_id IS NULL AND candidate_id IS NOT NULL)
    )
);

CREATE INDEX IF NOT EXISTS idx_plan_knowledge_plan
    ON plan_knowledge(plan_id, role);

CREATE TABLE IF NOT EXISTS learning_sessions (
    id         TEXT PRIMARY KEY,
    plan_id    TEXT NOT NULL REFERENCES learning_plans(id) ON DELETE CASCADE,
    task_id    TEXT REFERENCES learning_tasks(id) ON DELETE SET NULL,
    started_at TEXT NOT NULL,
    ended_at   TEXT,
    summary    TEXT,
    notes      TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS session_events (
    id           TEXT PRIMARY KEY,
    session_id   TEXT NOT NULL REFERENCES learning_sessions(id) ON DELETE CASCADE,
    event_type   TEXT NOT NULL,
    reference_id TEXT,
    description  TEXT,
    created_at   TEXT NOT NULL
);

-- 学习中尚未成熟的内容。不要求结构，用户随手记，Agent 帮忙整理。
CREATE TABLE IF NOT EXISTS working_notes (
    id         TEXT PRIMARY KEY,
    plan_id    TEXT NOT NULL REFERENCES learning_plans(id) ON DELETE CASCADE,
    title      TEXT,
    content    TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_working_notes_plan
    ON working_notes(plan_id, updated_at DESC);
