-- 0015: 材料库分组
--
-- 材料库此前是平铺列表（`list_materials` 按导入时间倒序）。书一多就翻不动，
-- 而「怎么摆」与「材料是什么」是两件事：`materials` 一行代表这份原件在库里，
-- 分组是用户自己的组织。所以分组不落在 `materials` 上，另起两张表。
--
-- 两条结构约束：
--   * `material_folder_items` 主键在 `material_id` 上 —— 一份材料只在一个分组里
--     （单父树）。没有行或 `folder_id` 为 NULL 就是「未分组」。
--   * 删分组只删分组：子分组跟着走（CASCADE），里面的材料退回未分组
--     （SET NULL）。材料行与磁盘原件都不动。

CREATE TABLE IF NOT EXISTS material_folders (
    id         TEXT PRIMARY KEY,
    parent_id  TEXT REFERENCES material_folders(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_material_folders_parent
    ON material_folders(parent_id);

CREATE TABLE IF NOT EXISTS material_folder_items (
    material_id TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
    folder_id   TEXT REFERENCES material_folders(id) ON DELETE SET NULL,
    sort_order  INTEGER NOT NULL DEFAULT 0,
    added_at    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_material_folder_items_folder
    ON material_folder_items(folder_id);
