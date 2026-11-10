-- 0003: 章节树落地 + 材料正文 FTS5
--
-- 1. document_sections 此前一直是空表：没有章节树，Phase 4 的章节分析无处
--    落脚，搜索结果也没法归到章节。
-- 2. document_blocks 用 FTS5(trigram) 建倒排索引。
--
-- 为什么是 trigram：默认 unicode61 会把整句中文当成一个 token，搜不到词；
-- trigram 按 3 字符滑窗切，中文可用但要求查询 >= 3 字符。
-- 因此检索层必须对 1~2 字的查询回落 LIKE（见 Store::search_block_hits）。
--
-- 为什么用外部内容表（content='document_blocks'）：索引只存倒排，不复制
-- 正文。trigram 索引本身就比原文大很多，再复制一份正文没有必要。

CREATE VIRTUAL TABLE IF NOT EXISTS document_blocks_fts USING fts5(
    content,
    content='document_blocks',
    content_rowid='rowid',
    tokenize='trigram'
);

-- 触发器保持索引与正文同步：索引是可重建的派生数据，但漂移会让搜索结果
-- 静默出错，这类错误最难查。
CREATE TRIGGER IF NOT EXISTS document_blocks_fts_ai
AFTER INSERT ON document_blocks BEGIN
    INSERT INTO document_blocks_fts(rowid, content) VALUES (new.rowid, new.content);
END;

CREATE TRIGGER IF NOT EXISTS document_blocks_fts_ad
AFTER DELETE ON document_blocks BEGIN
    INSERT INTO document_blocks_fts(document_blocks_fts, rowid, content)
    VALUES ('delete', old.rowid, old.content);
END;

CREATE TRIGGER IF NOT EXISTS document_blocks_fts_au
AFTER UPDATE ON document_blocks BEGIN
    INSERT INTO document_blocks_fts(document_blocks_fts, rowid, content)
    VALUES ('delete', old.rowid, old.content);
    INSERT INTO document_blocks_fts(rowid, content) VALUES (new.rowid, new.content);
END;

-- 回填已存在的块（迁移只执行一次，因此这里不需要幂等保护）。
INSERT INTO document_blocks_fts(rowid, content)
SELECT rowid, content FROM document_blocks WHERE content IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_sections_run_order
    ON document_sections(processing_run_id, section_order);

CREATE INDEX IF NOT EXISTS idx_blocks_section
    ON document_blocks(section_id);
