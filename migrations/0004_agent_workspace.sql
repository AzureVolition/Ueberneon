-- 0004: Agent 会话与消息
--
-- PRD §9.2 的 Agent Domain。会话挂在材料上（同一份材料复用同一个会话），
-- 这样「问这本书」和「问那本书」的上下文不会串。
--
-- citations_json 保存本轮回答引用的来源（材料页码 / Wiki 概念），
-- 结构由应用层定义：引用必须能落回原文，否则回答就是不可验证的。

CREATE TABLE IF NOT EXISTS agent_sessions (
    id         TEXT PRIMARY KEY,
    -- 为空表示跨材料的通用会话（例如只问 Wiki）。
    material_id TEXT REFERENCES materials(id),
    title      TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_agent_sessions_material
    ON agent_sessions(material_id) WHERE material_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS agent_messages (
    id            TEXT PRIMARY KEY,
    session_id    TEXT NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    role          TEXT NOT NULL,
    content       TEXT NOT NULL,
    -- 本轮使用的来源，便于回答后仍能点击跳转。
    citations_json TEXT NOT NULL DEFAULT '[]',
    created_at    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_agent_messages_session
    ON agent_messages(session_id, created_at);
