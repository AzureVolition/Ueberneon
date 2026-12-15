-- 文件元数据按页面隔离，保留历史关联供旧会话定位。
ALTER TABLE wiki_pages ADD COLUMN file_english TEXT;
ALTER TABLE wiki_pages ADD COLUMN file_description TEXT;
ALTER TABLE wiki_pages ADD COLUMN file_state TEXT NOT NULL DEFAULT 'editing';
UPDATE wiki_pages SET file_state='saved' WHERE id IN (
 SELECT pc.page_id FROM page_concepts pc JOIN concepts c ON c.id=pc.concept_id WHERE c.status='saved'
);
