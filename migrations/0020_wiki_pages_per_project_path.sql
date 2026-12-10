-- 0020: 页面路径的唯一性按项目算，不再全局唯一
--
-- `wiki_pages.path` 原来是相对 `knowledge/` 的 `pages/page-<id>.md`，天然全局唯一。
-- 改成「相对项目根」之后就合法了：两个项目各有一份 `README.md` 是正常情况。
-- 所以 `UNIQUE(path)` 必须换成 `UNIQUE(project_id, path)`。
--
-- SQLite 改不了内联 UNIQUE，只能重建表。重建会连带触发引用它的外键（DROP TABLE 的
-- 隐式 DELETE + ON DELETE CASCADE），所以先把两个子表的内容抄到临时表里，
-- 重建完再放回去——整个迁移在一个事务里，失败就整体回滚。
--
-- 老数据（project_id 为 NULL）保持原路径；NULL 在 UNIQUE 里互不相等，
-- 多行同名老页面不会被拦。

CREATE TABLE wiki_pages_new (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL,
    path       TEXT NOT NULL,
    page_type  TEXT NOT NULL DEFAULT 'knowledge',
    status     TEXT NOT NULL DEFAULT 'active',
    version    INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
    UNIQUE(project_id, path)
);

INSERT INTO wiki_pages_new (id,title,path,page_type,status,version,created_at,updated_at,project_id)
SELECT id,title,path,page_type,status,version,created_at,updated_at,project_id FROM wiki_pages;

CREATE TEMP TABLE _page_concepts_backup AS SELECT * FROM page_concepts;
CREATE TEMP TABLE _material_references_backup AS SELECT * FROM material_references;

DROP TABLE page_concepts;
DROP TABLE material_references;
DROP TABLE wiki_pages;

ALTER TABLE wiki_pages_new RENAME TO wiki_pages;
CREATE INDEX IF NOT EXISTS idx_wiki_pages_project ON wiki_pages(project_id);

CREATE TABLE page_concepts (
    page_id       TEXT NOT NULL REFERENCES wiki_pages(id) ON DELETE CASCADE,
    concept_id    TEXT NOT NULL REFERENCES concepts(id) ON DELETE CASCADE,
    relation_type TEXT NOT NULL DEFAULT 'describes',
    PRIMARY KEY (page_id, concept_id)
);

CREATE TABLE material_references (
    page_id     TEXT NOT NULL REFERENCES wiki_pages(id),
    material_id TEXT NOT NULL REFERENCES materials(id),
    locator     TEXT,
    PRIMARY KEY (page_id, material_id)
);

INSERT INTO page_concepts (page_id, concept_id, relation_type)
SELECT page_id, concept_id, relation_type FROM _page_concepts_backup;

INSERT INTO material_references (page_id, material_id, locator)
SELECT page_id, material_id, locator FROM _material_references_backup;

DROP TABLE _page_concepts_backup;
DROP TABLE _material_references_backup;
