-- 0022: 会话属于一个知识库项目
--
-- 用户 2026-12-10：对话里要先选知识库项目，概念查询只在这个项目范围内进行。
--
-- 为什么绑在会话上、不绑在界面的「当前项目」上：`current_project` 是全局 UI 状态，
-- 在知识页切一下项目，所有对话的检索范围就跟着换，而对话本身不记得自己属于谁。
--
-- `ON DELETE SET NULL`：删项目只删登记、不删磁盘（`docs/decisions/0012` D6），
-- 对话不该跟着消失，它退化成「未绑定项目」。
--
-- 旧会话保持 NULL = 不加项目限制（与今天的行为一致）。不自动猜——猜错了比不绑更糟。

ALTER TABLE agent_sessions ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_agent_sessions_project ON agent_sessions(project_id);
