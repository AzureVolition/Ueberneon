-- 0013: 会话不再挂材料；消息表补 raw_content（用户原话）
--
-- 材料是"组请求时引入的上下文"，可能一份、也可能几份，挂在会话上就变成
-- 「一份材料只能开一段对话」的硬约束（唯一索引）。删掉这一列与它的索引。
--
-- 注意：SQLite 的 DROP COLUMN 不会顺手删掉 CREATE TABLE 里的注释行，所以
-- 表定义里可能还留着「为空表示跨材料的通用会话」这句注释。那是历史文本，
-- 语义以本文件为准（这一列已经不存在）。
--
-- `raw_content`：user 行的 `content` 存的是**模型真正收到的那段**（含【来源】），
-- 用户在气泡里看到的原话放这一列。老行留 NULL，读取时回退到 `content`。

DROP INDEX IF EXISTS idx_agent_sessions_material;

ALTER TABLE agent_sessions DROP COLUMN material_id;

ALTER TABLE agent_messages ADD COLUMN raw_content TEXT;
