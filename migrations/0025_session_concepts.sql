-- 0025: 一条对话动过哪些概念（Agent 建过/改过，或人在对话里打开过）
--
-- 用户 2026-12-10：对话里要有一个"agent 修改、创建过的概念"列表，点开看/改；
-- 在这里改的东西，下一轮再告诉 agent。
--
-- 所以「哪条概念属于这段对话」要落库：Agent 的工具在成功之后写一行
-- （`ctx.main_conversation_id` 就是会话 id），人在对话里打开一条也写一行。

CREATE TABLE IF NOT EXISTS session_concepts (
    session_id TEXT NOT NULL,
    concept_id TEXT NOT NULL,
    page_id    TEXT,
    title      TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (session_id, concept_id)
);

CREATE INDEX IF NOT EXISTS idx_session_concepts_session
    ON session_concepts(session_id, updated_at DESC);
