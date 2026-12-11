-- 0024: 对话里改过的概念，等下一轮送进上下文
--
-- 用户 2026-12-10：只有「在对话内打开的概念里做的编辑」要送进上下文，
-- 知识页或独立阅读窗口里的修改不送。
--
-- 所以这不是"基线快照"，而是**一次性事件**：面板在对话里保存时插一行，
-- 下一轮提问把它读走并删除（`take_session_concept_edits`）。
-- 存成前后两份正文，是因为送进上下文时要的是 diff，而不是"现在长什么样"。

CREATE TABLE IF NOT EXISTS session_concept_edits (
    id          TEXT PRIMARY KEY,
    -- 不挂外键：草稿对话（还没落库的 id）里也可能立刻改概念，
    -- 挂了外键这些改动会被静默丢掉。清理由 `delete_session` 显式做。
    session_id  TEXT NOT NULL,
    page_id     TEXT NOT NULL,
    title       TEXT NOT NULL,
    before_body TEXT NOT NULL,
    after_body  TEXT NOT NULL,
    created_at  TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_session_concept_edits_session
    ON session_concept_edits(session_id);
