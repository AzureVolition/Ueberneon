-- 0016: 阅读进度
--
-- 「读到第几页」此前存在界面偏好文件（`.app/ui.json` 的 `positions`）里，两个窗口
-- 同时开着会互相覆盖，而且它不是界面习惯——是领域状态（关掉再开还要回到原处）。
-- 所以搬到这里。
--
-- 没有行 = 从来没读过；读过第 1 页是 `page_index = 0`。两者不混（与 `NULL ≠ 0`
-- 同一条精神）。`materials` 表不因此多一列。

CREATE TABLE IF NOT EXISTS material_progress (
    material_id   TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
    page_index    INTEGER NOT NULL,
    scale         REAL NOT NULL,
    scroll_offset REAL NOT NULL,
    updated_at    TEXT NOT NULL
);
