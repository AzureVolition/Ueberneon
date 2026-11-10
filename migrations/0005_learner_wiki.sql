-- 0005: Learner Wiki 对齐 PRD §4
--
-- 1. learner_states 补复习字段：状态不是永久的，需要记录「上次评估」
--    和「下次该复习」。
-- 2. learning_evidence 补能力维度、分数、置信度和材料定位。
--    证据是 Learner Wiki 的立身之本：只说「学过线性映射」没有意义，
--    要能说清是「能解释」还是「能推导」，以及依据是什么。

ALTER TABLE learner_states ADD COLUMN last_reviewed_at TEXT;
ALTER TABLE learner_states ADD COLUMN next_review_at TEXT;

ALTER TABLE learning_evidence ADD COLUMN ability TEXT;
ALTER TABLE learning_evidence ADD COLUMN score REAL;
ALTER TABLE learning_evidence ADD COLUMN confidence REAL;
ALTER TABLE learning_evidence ADD COLUMN source_material_id TEXT;
ALTER TABLE learning_evidence ADD COLUMN source_block_id TEXT;

-- 仪表盘要按「最近评估」排序，并统计哪些概念长期没人碰。
CREATE INDEX IF NOT EXISTS idx_learner_states_reviewed
    ON learner_states(last_reviewed_at);

-- 按能力维度统计薄弱项（apply < 0.5 之类）。
CREATE INDEX IF NOT EXISTS idx_learner_abilities_ability
    ON learner_abilities(ability, score);
