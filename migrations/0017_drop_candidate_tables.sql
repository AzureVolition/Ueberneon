-- 候选知识下线（docs/decisions/0009-knowledge-grows-in-conversation.md）。
--
-- 顺序不能换，一共五步：
--   1. concepts.status 归一成两值（editing / saved）。
--   2. 三张候选表留一代备份快照。
--   3. 重建 plan_knowledge：**去掉 candidate_id 和它的外键**。
--      这一步必须在 drop 之前——外键指向一张被删掉的表时，任何对 plan_knowledge 的
--      INSERT/DELETE 都会报 `no such table: main.knowledge_candidates`（踩过）。
--   4. drop 三张候选表。
--   5. 清掉三级扫描留下的作业行。
--
-- 关于 deprecated：它曾经是正式知识，归 `saved` 而不是删行。删行等于替用户删知识。

-- ── 1. concepts.status 归一 ──────────────────────────────────────────────
UPDATE concepts SET status = 'editing' WHERE status = 'provisional';
UPDATE concepts SET status = 'saved'   WHERE status IN ('active', 'deprecated');
-- 兜底：任何没见过的值都按 `saved` 收，不留第三种状态。
UPDATE concepts SET status = 'saved'   WHERE status NOT IN ('editing', 'saved');

-- ── 2. 候选三表：留一代备份 ────────────────────────────────────────────
-- 备份表故意不带索引与外键：它是取证用的快照，不是活的表。下个版本再删。
CREATE TABLE IF NOT EXISTS knowledge_candidates_backup AS
    SELECT * FROM knowledge_candidates;
CREATE TABLE IF NOT EXISTS candidate_relations_backup AS
    SELECT * FROM candidate_relations;
CREATE TABLE IF NOT EXISTS candidate_evidence_backup AS
    SELECT * FROM candidate_evidence;

-- ── 3. 重建 plan_knowledge（去掉 candidate_id）──────────────────────────
-- 只挂候选、没挂概念的行没法转成概念（概念要标题，候选标题这时还在，但那条
-- 迁移路径已经不存在了），所以它们随候选一起消失。
CREATE TABLE plan_knowledge_new (
    id         TEXT PRIMARY KEY,
    plan_id    TEXT NOT NULL REFERENCES learning_plans(id) ON DELETE CASCADE,
    concept_id TEXT NOT NULL REFERENCES concepts(id),
    role       TEXT NOT NULL DEFAULT 'target',
    priority   INTEGER NOT NULL DEFAULT 0,
    status     TEXT NOT NULL DEFAULT 'not_started',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO plan_knowledge_new (id, plan_id, concept_id, role, priority, status, created_at, updated_at)
SELECT id, plan_id, concept_id, role, priority, status, created_at, updated_at
  FROM plan_knowledge
 WHERE concept_id IS NOT NULL;

DROP TABLE plan_knowledge;
ALTER TABLE plan_knowledge_new RENAME TO plan_knowledge;

CREATE INDEX IF NOT EXISTS idx_plan_knowledge_plan
    ON plan_knowledge(plan_id, role);

-- ── 4. drop 三张候选表 ─────────────────────────────────────────────────
DROP TABLE IF EXISTS candidate_evidence;
DROP TABLE IF EXISTS candidate_relations;
DROP TABLE IF EXISTS knowledge_candidates;

-- ── 5. 扫描作业行 ──────────────────────────────────────────────────────
-- analysis_jobs 表留着（导入流程还在用它记作业），只清掉三级扫描的作业。
DELETE FROM analysis_jobs WHERE job_type IN ('scan_book', 'analyze_chapter', 'deepen_concept');
