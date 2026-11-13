-- 0011: 概念的依据
--
-- 「正式概念必须有依据」在数据层没有任何落点：依据只挂在候选（candidate_evidence）
-- 与关系（knowledge_relation_evidence）上，概念本身一片空白。这张表补上它，
-- 并且与那两张表同构：依据 = 指向解析出来的原文块（document_blocks），不是一段自由文本。
--
-- 概念的状态闸门（暂定 → 正式）也靠它：转正式前必须至少有一条依据。

CREATE TABLE IF NOT EXISTS concept_evidence (
    concept_id TEXT NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    block_id   TEXT NOT NULL REFERENCES document_blocks(id),
    created_at TEXT NOT NULL,
    PRIMARY KEY (concept_id, block_id)
);

CREATE INDEX IF NOT EXISTS idx_concept_evidence_block
    ON concept_evidence(block_id);
