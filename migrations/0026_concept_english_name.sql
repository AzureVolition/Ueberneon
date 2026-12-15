-- Markdown 文件头中英文名的派生检索字段，旧概念允许为空。
ALTER TABLE concepts ADD COLUMN english_name TEXT;
