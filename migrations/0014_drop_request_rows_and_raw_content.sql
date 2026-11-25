-- 0014: 检索结果独立成一条 message；删掉 request 快照行与 raw_content
--
-- 1) `request` 行（整份请求 JSON）是不合理的第二份真相：同样的内容已经在
--    message 行里各存一份，每次请求还把 system 与整段历史再复制一遍。
--    **这一步删除数据、不可恢复**：老会话"当时检索到哪几段材料"从此查不到。
-- 2) `raw_content` 只是 `content` 的一层包装（原话是 content 的子串）：
--    user 行的 `content` 从此就是用户敲的原话，检索结果另成一条 `role='context'`。

DELETE FROM agent_messages WHERE role = 'request';

ALTER TABLE agent_messages DROP COLUMN raw_content;
