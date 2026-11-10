-- 0002: 与 PRD V1.0 对齐
--
-- 1. concepts 补 aliases / status（别名不补，Agent 抽取候选时会把
--    「线性变换 / 线性映射 / linear transformation」抽成 3 个重复概念）
-- 2. knowledge_relations 补 status / evidence（文档要求：重要关系必须保留
--    证据，不能只存 Agent 的推断结果）
--
-- 注意：本文件使用 ALTER TABLE，必须且只能执行一次，
-- 因此 migration runner 会记录已执行的版本。

ALTER TABLE concepts ADD COLUMN aliases TEXT NOT NULL DEFAULT '[]';
ALTER TABLE concepts ADD COLUMN status TEXT NOT NULL DEFAULT 'active';

ALTER TABLE knowledge_relations ADD COLUMN status TEXT NOT NULL DEFAULT 'accepted';

-- 关系的证据：指向解析出的原文块，而不是一段自由文本。
CREATE TABLE IF NOT EXISTS knowledge_relation_evidence (
    relation_id TEXT NOT NULL REFERENCES knowledge_relations(id) ON DELETE CASCADE,
    block_id    TEXT NOT NULL REFERENCES document_blocks(id),
    created_at  TEXT NOT NULL,
    PRIMARY KEY (relation_id, block_id)
);

CREATE INDEX IF NOT EXISTS idx_relation_evidence_block
    ON knowledge_relation_evidence(block_id);

-- 只有 accepted 关系才参与前置知识遍历与图谱查询，这个索引是热路径。
CREATE INDEX IF NOT EXISTS idx_relations_status
    ON knowledge_relations(status, relation_type);
