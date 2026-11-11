-- 0008: 查询热路径的索引
--
-- 三处都是「每次都要查、每次都全表扫」的地方：
--
-- 1. concepts(title) —— find_concept_by_title 是每次 ensure_concept /
--    创建概念 / 候选匹配都要走的热路径。注意这里建的是**普通索引**而不是
--    UNIQUE：老库可能已经因为并发 find-then-create 存了同名概念，UNIQUE 会
--    让应用直接启动失败；而且 find_concept_by_title 还要匹配 aliases 里的
--    别名，单靠 title 唯一也挡不住语义重复。去重语义留给应用层。
--
-- 2. material_versions(sha256) —— 导入去重（find_version_by_sha256）按内容
--    哈希查版本，没有索引就是扫全表。同理不建 UNIQUE：历史数据可能已经有
--    重复版本行，唯一索引会让迁移失败；而且哈希去重已经在 MaterialService
--    里做，这里先保证查得快。
--
-- 3. document_blocks 的页码 —— 页码不是独立列，而是 locator_json 里的字段。
--    SQLite 支持对确定性表达式建索引，所以这里直接索引 json_extract 的结果，
--    让「取第 N 页的块」和 page_count 的 MAX() 都不必扫描整本书。
--    查询里必须写成完全相同的表达式才会命中这个索引。

CREATE INDEX IF NOT EXISTS idx_concepts_title
    ON concepts(title COLLATE NOCASE);

CREATE INDEX IF NOT EXISTS idx_material_versions_sha256
    ON material_versions(sha256);

CREATE INDEX IF NOT EXISTS idx_blocks_page
    ON document_blocks(json_extract(locator_json, '$.page'));
