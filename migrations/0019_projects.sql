-- 0019: 项目 = 磁盘上一个真实目录
--
-- 概念的正文是项目目录里的 .md 文件，子目录就是分组（详见
-- `docs/changes/2026-12-09-knowledge-path-tabs.md`）。`root_path` 存绝对路径，
-- UNIQUE 保证「一个目录只能被一个项目登记」——否则同一份文件会有两个地址。
--
-- `wiki_pages.path` 的语义随之改成「相对项目根」。老数据（`pages/page-<id>.md`）
-- 不迁移：本地库里只有两条测试数据，开工时手工删掉。
--
-- `project_id` 可空：还没有归属项目的老页面仍然是合法行；新写入一律带项目。
-- 删项目用 `ON DELETE CASCADE` 带走页面登记——**磁盘上的文件不动**（删目录是不可逆的
-- 事，不该由应用代劳）。

CREATE TABLE IF NOT EXISTS projects (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    root_path  TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

ALTER TABLE wiki_pages ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS idx_wiki_pages_project ON wiki_pages(project_id);
