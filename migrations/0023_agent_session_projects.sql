-- 0023: 一个对话可以绑多个项目
--
-- 用户 2026-12-10：项目应该在对话题里选，而且可以选多个。
--
-- 0022 是「一个会话一个 project_id」；这一版改成多对多。0022 已经跑过（本机库里有记录），
-- 所以这里不重写它：建联结表、把已有绑定搬进来、再把那一列删掉。
--
-- 外键都是 ON DELETE CASCADE：删会话时绑定跟着走；删项目时绑定也消失
-- （对话本身留着，退化成「少了一个项目」）。

CREATE TABLE IF NOT EXISTS agent_session_projects (
    session_id TEXT NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    PRIMARY KEY (session_id, project_id)
);

INSERT OR IGNORE INTO agent_session_projects (session_id, project_id)
SELECT id, project_id FROM agent_sessions WHERE project_id IS NOT NULL;

DROP INDEX IF EXISTS idx_agent_sessions_project;

ALTER TABLE agent_sessions DROP COLUMN project_id;
