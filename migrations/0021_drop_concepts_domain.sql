-- 0021: 删掉 `concepts.domain`
--
-- 它曾经是概念的"分组"：一个自由字符串（`math/algebra`）。项目改成磁盘上的真实目录
-- 之后，分组就是**目录**，地址就是路径（`docs/changes/2026-12-09-knowledge-path-tabs.md`）。
-- 同一个事实不能有两个来源：`concepts.domain` 与 `wiki_pages.path` 同时存在，
-- 迟早会有人只改一边。
--
-- 不迁移数据：本地库里只有两条测试数据，用户 2026-12-09 明确不做搬迁。

ALTER TABLE concepts DROP COLUMN domain;
