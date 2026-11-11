-- 0009: 概念标题与内容哈希的唯一约束
--
-- 0008 只建了普通索引。去重的语义必须由数据库强制，否则应用层的
-- 「先查再插」在并发下仍然会造出同名概念或重复版本行（应用层那道事务只是
-- 缩小窗口，不是保证）。
--
-- 加唯一索引前必须先清理历史数据：CREATE UNIQUE INDEX 遇到重复行会直接失败，
-- 那样应用会在启动时报错，比没有约束更糟。两个清理都刻意做到「不静默丢知识」。

-- ── 1. 概念标题 ────────────────────────────────────────────────────────────
--
-- 同名概念全部保留（它们可能各自挂着学习者状态、关系、页面），只给除最早一条
-- 之外的重复项追加 id 后缀。改名是可逆的：用户可以在 UI 里改回想要的名字，
-- 而删行会带走指向它的外键数据。
CREATE TEMP TABLE _dup_concepts AS
SELECT c.id AS id, c.title AS title
FROM concepts c
WHERE EXISTS (
    SELECT 1 FROM concepts earlier
    WHERE earlier.title = c.title COLLATE NOCASE
      AND earlier.rowid < c.rowid
);

UPDATE concepts
SET title = (
        SELECT d.title || ' #' || substr(d.id, -6)
        FROM _dup_concepts d
        WHERE d.id = concepts.id
    ),
    updated_at = strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now')
WHERE id IN (SELECT id FROM _dup_concepts);

DROP TABLE _dup_concepts;

-- ── 2. 材料版本哈希 ────────────────────────────────────────────────────────
--
-- 同样的字节就是同一份材料（导入按 sha256 去重），所以重复版本行本身是冗余的。
-- 但只有「没有任何 processing_run 引用」的重复行才可以删：被引用的行底下挂着
-- 解析出来的章节、正文块和证据，删掉等于丢知识。
--
-- 如果确实存在被引用的重复行，下面的唯一索引会失败并把这件事暴露出来 ——
-- 那种数据需要人工合并，静默保留两份相同内容反而会一直错下去。
DELETE FROM material_versions
WHERE rowid NOT IN (
        SELECT MIN(rowid) FROM material_versions GROUP BY sha256
    )
  AND id NOT IN (SELECT material_version_id FROM processing_runs);

-- ── 3. 索引 ────────────────────────────────────────────────────────────────
--
-- 唯一索引以同样的表达式开头，可以完全取代 0008 建的普通索引，不必维护两份。
DROP INDEX IF EXISTS idx_concepts_title;
DROP INDEX IF EXISTS idx_material_versions_sha256;

CREATE UNIQUE INDEX IF NOT EXISTS idx_concepts_title_unique
    ON concepts(title COLLATE NOCASE);

CREATE UNIQUE INDEX IF NOT EXISTS idx_material_versions_sha256_unique
    ON material_versions(sha256);
