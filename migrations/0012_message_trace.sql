-- 轨迹就存在消息里 —— 照老库 `messages` 表的做法。
--
-- 老库（`~/.ueberneon/data.db`）一张 `messages` 表就够：一行一条消息，
-- `reasoning_content` / `tool_calls` / `tool_call_id` / `tool_name` 各占一列。
-- 于是"上下文/轨迹"不需要第二张表，也不需要额外的概念：读消息表就有。
--
-- 新库这边当初只存了 role/content/citations，轨迹只能留在内存里，重开就没了。
-- 这次把老库那四列补上，`agent_messages` 重新成为唯一真相。
--
-- 只追加列；既有行保持 NULL（老对话没有轨迹，符合预期）。

ALTER TABLE agent_messages ADD COLUMN reasoning_content TEXT;
ALTER TABLE agent_messages ADD COLUMN tool_calls_json TEXT;
ALTER TABLE agent_messages ADD COLUMN tool_call_id TEXT;
ALTER TABLE agent_messages ADD COLUMN tool_name TEXT;
