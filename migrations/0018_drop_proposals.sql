-- 提案体系下线（用户 2026-12-04：不再有提案这个概念）。
--
-- 概念在对话里诞生，那一刻它就是「修改中」；人点保存才「已保存」。
-- 「Agent 改已保存的知识」不再是"提一条提案等审批"，而是"先退回修改中"。
--
-- 两件事：
--   1. 留一代快照（取证用；旧数据本身用户已说不用留，但快照是零成本的）。
--   2. 重建 derivations，去掉指向 change_proposals 的外键——
--      否则外键指向被删的表，任何对 derivations 的写入都会报
--      `no such table: main.change_proposals`（0017 踩过一次）。

CREATE TABLE IF NOT EXISTS change_proposals_backup AS
    SELECT * FROM change_proposals;

CREATE TABLE derivations_new (
    id                  TEXT PRIMARY KEY,
    concept_id          TEXT NOT NULL REFERENCES concepts(id),
    premises_json       TEXT NOT NULL DEFAULT '[]',
    steps_json          TEXT NOT NULL DEFAULT '[]',
    conclusion          TEXT NOT NULL DEFAULT '',
    verification_status TEXT NOT NULL DEFAULT 'unverified',
    verifier            TEXT,
    created_at          TEXT NOT NULL
);

INSERT INTO derivations_new (id, concept_id, premises_json, steps_json, conclusion,
                             verification_status, verifier, created_at)
SELECT id, concept_id, premises_json, steps_json, conclusion,
       verification_status, verifier, created_at
  FROM derivations;

DROP TABLE derivations;
ALTER TABLE derivations_new RENAME TO derivations;

DROP TABLE IF EXISTS proposal_operations;
DROP TABLE IF EXISTS change_proposals;
