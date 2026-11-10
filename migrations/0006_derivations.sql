-- 0006: Level 3 深度整理
--
-- 1. 推导成为一等实体（PRD §3 / §4.5 提到 derivation 要被追踪，而不是埋在
--    聊天记录里）。步骤以 JSON 保存，但 verification_status 是独立列，
--    因为「这个证明是否被验证过」是查询条件，不是附注。
-- 2. change_proposals 增加 base_version 之外的两列：应用时必须能核对
--    「提案是基于哪个版本的页面写的」，否则会用旧内容覆盖用户的新编辑。

ALTER TABLE change_proposals ADD COLUMN page_id TEXT;
ALTER TABLE change_proposals ADD COLUMN applied_version INTEGER;
ALTER TABLE change_proposals ADD COLUMN error TEXT;

CREATE TABLE IF NOT EXISTS derivations (
    id                  TEXT PRIMARY KEY,
    concept_id          TEXT NOT NULL REFERENCES concepts(id),
    proposal_id         TEXT REFERENCES change_proposals(id),
    premises_json       TEXT NOT NULL DEFAULT '[]',
    steps_json          TEXT NOT NULL DEFAULT '[]',
    conclusion          TEXT NOT NULL DEFAULT '',
    -- unverified / verified / rejected。Level 3 的产物默认 unverified：
    -- 模型写出的推导不能算「已证明」。
    verification_status TEXT NOT NULL DEFAULT 'unverified',
    verifier            TEXT,
    created_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_derivations_concept
    ON derivations(concept_id, created_at DESC);
