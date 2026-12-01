# 材料库与阅读窗口

日期：2026-12-01
状态：**已完成并合并**（2026-12-01 用户亲手验证：「都可以」）
分支：`agent/material-library-reader-window`
worktree：`.worktrees/material-library-reader-window`

## 1. 一句话

材料从「平铺列表 + 挤在标签区里的阅读器」变成**两级东西**：主窗口是
**材料库**（用户自建分组树 + 封面墙 + 预览），阅读整体搬到**独立的阅读窗口**
（多材料页签、大纲、检索、划词与引用都在那里）。

## 2. 目标与验收标准

1. 库里材料能按**用户自建的分组树**组织：新建/重命名/删除分组、把材料拖进分组、
   把材料从分组拖回「未分组」。删除分组**不删材料、不碰原件**。
2. 材料列表不再是纯文本行，而是**封面墙**：每张卡显示第 1 页缩略图、标题、页数、
   读到第几页；封面在**导入时预生成**。
3. **阅读窗口**：独立窗口，内有材料页签（可多开几本）、大纲、页级检索、正文渲染、
   划词选区与操作栏、材料详情栏。阅读窗口里**没有**左导航、没有 Agent 面板、没有状态栏。
4. 主窗口材料页**不再渲染阅读正文**：选中材料只看到封面/缩略图、元数据、处理状态。
   双击封面 → 在阅读窗口打开（阅读窗口已在则加一个页签并激活）。
5. 阅读位置（页码 / 缩放 / 页内滚动）**存库**，关窗重开、重启后都回到原处；
   阅读窗口开着的页签列表也恢复。
6. 阅读窗口里划词 → **发送到对话**：主窗口 Agent 输入框出现一条待发送引用
   （材料标题 + 页码 + 选区文本），用户自己按发送。
7. 阅读能力按 **`MaterialViewer`** 分派：PDF 一个实现，网页快照（文字段落）一个实现；
   以后 pptx / txt 只是新实现，不改窗口与页签逻辑。

## 3. 现状（每条都核过，带 path:line）

### 3.1 材料库是平的

- 左侧材料面板就是把 `self.materials` 顺序铺开，无层级、无折叠：
  `apps/desktop/src/app/mod.rs:4989`。
- `materials` 表只有 `id / title / material_type / created_at / updated_at`：
  `migrations/0001_init.sql:91-98`。`0001`–`0014` 没加过任何分组/集合/标签列。

### 3.2 阅读空间被四层挤

- 页内固定 264px 材料列表：`apps/desktop/src/app/pages/materials.rs:49`。
- 页内可选大纲栏：`apps/desktop/src/app/pages/materials.rs:234`。
- 页内可选右栏两个：材料详情 `pages/materials.rs:335`、知识上下文 `pages/materials.rs:506`。
- 外壳还有左导航与 Agent 面板：`apps/desktop/src/app/shell/mod.rs:965`。
- 剩下的正文才是 `material_view`（`apps/desktop/src/app/mod.rs:7444`）、
  `reader_page_slot`（`:7588`）、`selection_bar`（`:7618`）。

### 3.3 阅读已经是"带着标签状态的一大坨"，但边界还算清楚

- 每份材料是一个标签：`TabKind::Material { material_id }`，`apps/desktop/src/app/mod.rs:102-104`。
- 页码是标签自己的字段 `DocTab.page_index`：`apps/desktop/src/app/mod.rs:149`。
- 跳页与页码↔偏移换算：`jump_to_page`（`mod.rs:4161`）、`page_for_offset`（`mod.rs:8102`）。
- 选区与坐标换算的大头已经在独立模块 `apps/desktop/src/reader.rs`（1848 行，
  `hit_test` / `selected_text` / `selection_rects` / `crop_selection_png` / `page_cache`）。
  要搬的 UI 是 `material_view` + `reader_page_slot` + `selection_bar` 这一族，不是整个 12000 行的 `mod.rs`。

### 3.4 已经有两件"看起来像要做的事"，但都不是这个

- 专注模式 `cmd-shift-f` 收起导航与 Agent：`apps/desktop/src/app/shell/mod.rs:955`。
- 拖标签拆窗：`tear_off_tab` `apps/desktop/src/app/shell/mod.rs:447`；
  但 `set_single_tab`（`:498`）只是打了个 `is_secondary_window = true`（`:504`），
  副窗口仍是完整 shell（导航 + Agent + 状态栏），不会自动变宽。

### 3.5 阅读位置现在存在 UI 偏好文件里，两窗口会互相覆盖

- 字段：`reading_positions`（`apps/desktop/src/app/mod.rs:880`），恢复自
  `ui_prefs.positions`（`mod.rs:1271`）；读写点在
  `apps/desktop/src/app/shell/mod.rs:581`（读）、`:701`（写）。
- 偏好文件定义：`apps/desktop/src/app/prefs.rs:61`（`positions`）、`:63`（`outline_collapsed`）。
- 落盘：`persist_ui`（`mod.rs:5845`）在副窗口只写布局/主题（`:5848` 起），
  主窗口**整文件重写**（`:5878` 写入 `positions`）。两个窗口同时开着 = 后写覆盖前写。

### 3.6 选区动作已经有一组，但入口是常驻选区条

- 动作：复制 `copy_selection`（`mod.rs:4541`）、识别公式 `recognize_formula`（`:4556`）、
  让 Agent 解释 `explain_selection`（`:4630`）、翻译 `translate_selection`（`:4662`）、
  按选区搜索（`:4770`，会跳知识空间）。
- 按钮渲染在 `selection_bar`（`mod.rs:7618`，复制 `:7722`、解释 `:7742`、翻译 `:7748`）。
- 选区 → 对话的通道已经存在：`ensure_chat_tab`（`mod.rs:3403`）+ 预设提示（`mod.rs:618`）。

### 3.7 类型分派是内联 match，不是缝

- 正文里就地判断网页快照并走 `snapshot_view`（`mod.rs:7448-7458` → `snapshot_view` `:7353`）。
- 服务直接持有 PDF 解析器：`MaterialService { store, parser: PdfParser }`
  `crates/material/src/lib.rs:896-899`；导入入口 `import`（`:1058`），
  网页快照 `import_web_snapshot`（`:1283`）。
- `docs/capabilities.md:80` 已经把「解析器选择收口点」记为 `不存在`；
  `:78` 把「网页快照作为材料」记为 `偏移`（解析与导入都在，没有入口调用）。

## 4. 已拍板的判断（本轮 grill 的结论）

| # | 问题 | 结论 |
|---|---|---|
| Q1 | 「太小」与「文件夹」各自对应什么 | 痛点是**阅读窗格窄**；分组是为了**书多到翻不动**；多本同时读靠**页签**；树由用户自建，**不镜像磁盘** |
| Q2 | 新窗口形态 | 专用阅读窗口（近 B），阅读能力**整体搬过去**，主窗口只留预览；**不复制**实现 |
| Q3 | 两个窗口共享什么 | 共享页码与选区；依据采集在阅读窗口，提问在主窗口 |
| Q4 | 分组形状 | **单父树**，命名「分组」；嵌套不设硬限，UI 默认展开两层 |
| Q5 | 库树放哪 | 只在主窗口；阅读窗口给一个**快速打开**（不依赖层级的跳转） |
| Q6 | 主窗口"预览"形态 | **封面墙**（第 1 页缩略图 + 标题/页数/进度）+ 详情栏 |
| Q7 | 阅读窗口内容清单 | 页签、大纲、检索、页码/缩放、选区与操作栏、详情栏；**无**导航/Agent/状态栏。非材料标签的拖拽拆窗**保留**；阅读窗口**单例** |
| Q8 | 类型缝 | 定义 `MaterialViewer`，并且**现在就接第二种实现**（网页快照文字视图） |
| Q9 | 阅读进度落在哪 | **存表**，且**不改 `materials` 表结构** |
| Q10 | 是否开 ADR | 开 `docs/decisions/0007-reading-window.md` |
| Q11 | 两个右栏归属 | 材料详情 → 阅读窗口（去掉重复的「目录」段）；知识上下文 → 留主窗口 |
| Q12 | 分组关系落表 | **独立关联表**（主键在 `material_id`），不动 `materials` |
| Q13 | 进度表形状 | 见 §6.2；防抖写 + 关窗兜底；`positions` 从 prefs 迁出 |
| Q14 | 封面墙代价 | **导入时预生成**封面（不做懒渲染） |
| Q15 | 主窗口材料标签 | **删掉每材料标签**，主窗口只留一个「材料库」页；阅读页签落 prefs |
| Q16 | 选区 → 对话 | **发送到对话但不自动发送**；引用/依据只在阅读窗口产生 |
| Q17 | 交付节奏 | P1 材料库 → P2 阅读窗口 → P3 类型缝，分别提交合并 |

Q16 的补充要求：**PDF 阅读区支持右键唤出操作栏**（现有选区条保留，右键是第二个入口）。

## 5. 领域词增补（写进 `GLOSSARY.md`）

- **材料库 (Material library)**：用户自己组织的容器，把材料摆成组。它只描述"怎么摆"，
  不改变任何材料的内容，也不是依据的来源。
  _Avoid_: 书架, 知识库, 图书馆
- **分组 (Folder)**：材料库里的一个节点，单父、可嵌套。删分组只让里面的材料回到「未分组」。
  _Avoid_: 文件夹, 目录, 分类, 标签
- **阅读窗口 (Reader window)**：只用来读材料的独立窗口，内有材料页签；不带导航与对话。
  _Avoid_: 材料窗口, 独立窗口, 弹窗
- **预览 (Preview)**：主窗口里对一份材料的缩略展示（封面、页数、处理状态）。
  它不产生选区，也不产生依据。
  _Avoid_: 缩略图, 小窗, 试读

术语冲突要先记一笔：「材料」在 `GLOSSARY.md` 里是**单份原件**，本次**不改**这条；
"材料是个知识库"这句口语落成领域里两件东西——`材料库`（容器）与 `材料`（原件）。

## 6. 数据与迁移

迁移只追加（`AGENTS.md` §2.8），已提交的迁移不改。两个新文件、分两次落地。

### 6.1 `migrations/0015_material_folders.sql`（P1）

```sql
CREATE TABLE IF NOT EXISTS material_folders (
    id         TEXT PRIMARY KEY,
    parent_id  TEXT REFERENCES material_folders(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_material_folders_parent ON material_folders(parent_id);

CREATE TABLE IF NOT EXISTS material_folder_items (
    material_id TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
    folder_id   TEXT REFERENCES material_folders(id) ON DELETE SET NULL,
    sort_order  INTEGER NOT NULL DEFAULT 0,
    added_at    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_material_folder_items_folder ON material_folder_items(folder_id);
```

要点：

- 主键在 `material_id` 上 → 结构上就是单父；`folder_id` 为 NULL 或没有行 = 未分组。
- 删分组 `ON DELETE SET NULL`：材料留在库里；`ON DELETE CASCADE` 只用于父删子组。
- **不碰 `materials` 表**。
- 成环保护与 `AGENTS.md` §2.6 同理：`parent_id` 指到自己或后代必须在服务层拒绝（有测试）。

### 6.2 `migrations/0016_material_progress.sql`（P2）

```sql
CREATE TABLE IF NOT EXISTS material_progress (
    material_id   TEXT PRIMARY KEY REFERENCES materials(id) ON DELETE CASCADE,
    page_index    INTEGER NOT NULL,
    scale         REAL NOT NULL,
    scroll_offset REAL NOT NULL,
    updated_at    TEXT NOT NULL
);
```

要点：

- **没有行 = 没读过**；读过第 1 页是 `page_index = 0`。两者不混（`AGENTS.md` §2.3 的同一条精神）。
- 写入：翻页/滚动**防抖 ~500ms** + 关窗兜底；不逐帧写。
- prefs 的 `positions`（`prefs.rs:61`）在启动时**一次性迁入本表**；
  迁移当次**先不删 prefs 字段**（回退 P2 也不丢页码），确认稳定后的一个 docs/refactor commit 再删。
- `outline_collapsed`（`prefs.rs:63`）留在 prefs——它是界面习惯，不是领域状态。

## 7. 计划步骤

每一阶段内部按"一件事一个 commit"拆，阶段之间独立可合并可用。

### P1 材料库（不改阅读器）

1. `schema(storage): 材料分组两张表` — 0015 + `Store` 的分组 CRUD 与"材料→分组"移动；
   测试：移动往返、删组回未分组且材料行不变、父子成环被拒。
2. `feat(desktop): 材料库分组树` — 主窗口材料页左树（新建/重命名/删除/拖拽）；
   材料行显示所属分组；空库与空组各有空状态。
3. `feat(desktop): 封面墙与导入时预生成封面` — 卡片网格（缩略图/标题/页数/进度）、
   右侧详情栏（元数据 + 处理状态 + 相关知识）；导入完成后渲染第 1 页缩略图写入
   `page_cache`（固定宽度 360pt）；存量材料首次进库页时后台补；渲染失败只显示占位，
   **不影响导入成功**。
4. `docs: 能力表与规格同步` — `capabilities.md` 新增「材料分组」行（`半通`，
   agent 最多只能标到这里）、`docs/product/capabilities-spec.md` 增补。

### P2 阅读窗口

1. `refactor(desktop): 阅读状态收拢成 ReaderSession` — 把 `material_view` /
   `reader_page_slot` / `selection_bar` / `jump_to_page` / `page_for_offset` 及其依赖的
   视图字段收进一个 `ReaderSession`，**行为不变**，现有测试全绿后才往下走。
2. `feat(desktop): 专用阅读窗口` — 新 view（页签/大纲/检索/详情/正文）+ 单例窗口 +
   双击封面进入 + 阅读页签落 prefs（`reader_tabs`）+ 关闭标签与关窗语义。
3. `schema(storage): 阅读进度表` — 0016 + 读写 + 防抖 + prefs 一次性迁移；
   测试：重启后仍在、防抖只写一次、没读过就是没有行。
4. `feat(desktop): 共享会话与发送到对话` — 进程内共享的 `ReadingSession`（材料/页码/选区），
   经 `WindowHandle::update` 把待发送引用推到主窗口 Agent 输入框
   （`WindowHandle::update` 在 `gpui-pre-0.3.12/src/window.rs:7709`，不需要自建事件总线）。
5. `feat(desktop): 右键操作栏` — PDF 阅读区右键唤出与选区条同一组动作。
6. `docs: ADR 0007 + 能力表` — `docs/decisions/0007-reading-window.md`；
   `capabilities.md` 行 73/76/78/80 的证据路径改到阅读窗口；新增「阅读窗口」与「阅读进度记忆」两行。

### P3 类型缝

1. `refactor(material): MaterialViewer 收口` — trait（`supports` / 渲染 / 检索 / 引用定位）
   + PDF 实现 + 网页快照实现；把 `mod.rs:7448-7458` 的内联 match 与
   `MaterialService` 里的 `PdfParser` 具体类型一并收口（`capabilities.md:80` 从 `不存在` 往上挪）。
2. `feat(desktop): 网页快照入口` — 材料页「从网址导入」（`import_web_snapshot`，
   `crates/material/src/lib.rs:1283` 已有实现）；`capabilities.md:78` 更新状态与缺口说明。
3. `docs: 类型缝与入口的证据` — 补测试名与路径。

## 8. 涉及的文件 / crate

- `migrations/0015_material_folders.sql`、`migrations/0016_material_progress.sql`
- `crates/storage/src/store.rs`（分组 CRUD、进度读写、迁移辅助）
- `crates/domain/src/lib.rs`（`MaterialFolder`、`MaterialProgress` 模型；`material_type` 是否改枚举在 P3 定）
- `crates/material/src/lib.rs`（`MaterialViewer` 缝，P3）
- `apps/desktop/src/app/mod.rs`（材料页、`WorkspaceView` 字段；P2 起大幅减重）
- `apps/desktop/src/app/pages/materials.rs`（库页：树 + 封面墙 + 详情；详情栏去「目录」段）
- 新模块 `apps/desktop/src/app/pages/reader_window.rs`（P2）
- `apps/desktop/src/app/shell/mod.rs`（拆窗分支、`fork_services`、`persist_ui`）
- `apps/desktop/src/app/prefs.rs`（`reader_tabs`；`positions` 迁出后删字段）
- `apps/desktop/src/reader.rs`（随迁，保持独立可测）
- `docs/capabilities.md`、`docs/product/capabilities-spec.md`、`GLOSSARY.md`、`docs/decisions/0007-reading-window.md`

## 9. 风险与回滚

| 风险 | 处置 |
|---|---|
| 阅读器搬迁改动面大（`material_view` 一族 + 视图字段） | P2 第 1 步只做**机械搬迁**、行为不变，现有测试（`page_offset_roundtrip` `mod.rs:11468`、`a_web_snapshot_is_read_as_paragraphs_not_as_pdf_pages` `mod.rs:8694`）全绿才继续 |
| 两窗口写 prefs 互相覆盖 | 进度进库；副窗口继续只写布局（`mod.rs:5848`）；`positions` 迁出后 prefs 不再有它 |
| 封面预生成拖慢导入 | 渲染失败只落占位，不失败导入；缩略图走 `page_cache`（`reader.rs:1354/1365`），有 `MAX_PAGES` 上限 |
| 删分组误删材料 | 外键 `ON DELETE SET NULL` + 服务层拒绝成环；测试锁住"删组后材料行与原件仍在" |
| 阶段回退 | P1/P2/P3 各自可单独 revert；迁移只追加，回退代码后新表留着无害 |

## 10. 验证命令

```bash
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-storage && cargo test -p ueberneon-storage   # 迁移/约束/分组/进度
cargo check -p ueberneon-desktop && cargo test -p ueberneon-desktop   # UI + 既有验收
cargo check -p ueberneon                                              # 旧代码不回归
cargo test  -p ueberneon-desktop --test docs_hygiene                  # 文档卫生
cargo test  -p ueberneon-desktop --test capabilities_evidence         # 证据列机械校验
```

要加的测试（都要"在 bug 形状下会红"）：

- `material_moves_between_folders_and_back_to_unfiled`
- `deleting_a_folder_keeps_the_material_and_its_original_file`
- `a_folder_cannot_be_its_own_ancestor`
- `progress_survives_a_restart`
- `progress_is_not_written_on_every_scroll_frame`（防抖）
- `never_read_material_has_no_progress_row`（`NULL ≠ 0` 的同族断言）
- `reader_tabs_are_restored_after_restart`
- `cover_is_written_at_import_and_failure_degrades_to_placeholder`

## 11. 需要你拍板的剩余小决定（括号内是我的默认）

- **D1 右键无选区时**：取指针所在行作为作用对象；连行几何都没有（未 OCR 的扫描页）
  就只给「发送到对话（带页码）」。（默认如此）
- **D2「按选区搜索」**：它要跳知识空间，阅读窗口里**去掉**，只在主窗口保留。（默认去掉）
- **D3「让 Agent 解释」**：在阅读窗口改名为**「发送到对话」**，复用现有 pending 提示通道
  （`mod.rs:618` `:3403`），不自动发送。（默认如此）
- **D4 关窗页签**：保留，重启恢复；提供「关闭全部页签」。（默认保留）
- **D5 封面规格**：固定 360pt 宽、缓存在 `page_cache` 的 `p1@s<scale>` 文件里。（默认）
- **D6 存量材料补封面**：首次进库页时后台补，不阻塞界面。（默认）
- **D7「重新解析」入口**：跟着材料详情进阅读窗口。（默认跟过去）
- **D8 分组层数**：不设硬限，UI 默认展开两层。（默认）

## 12. 进度

（实现过程中逐条更新：做了什么、与计划的偏差、测试结果、未做项。）

### P1-1 分组两张表（2026-12-01）

- 落地 `migrations/0015_material_folders.sql`：`material_folders` + `material_folder_items`，
  `material_id` 为主键（单父），`materials` 表一字未动。
- `Store` 新增：`create_material_folder` / `rename_material_folder` /
  `move_material_folder` / `delete_material_folder` / `list_material_folders` /
  `set_material_folder` / `material_folder_of` / `material_folder_items`。
- 成环挡住的位置：`move_material_folder` 一次取出全部分组后在内存上溯，
  不在循环里逐条查（`conn()` 不可重入，`AGENTS.md` §2.7）。
- 测试：`crates/storage/src/store.rs::folder_tests` 8 条全绿；`cargo test -p ueberneon-storage` 99 条全绿。
- 反向验证（把 bug 写回去会红）：
  1. `delete_material_folder` 里加一句 `DELETE FROM materials` → `deleting_a_folder_keeps_the_material_and_its_original_file`
     与 `deleting_a_parent_group_takes_the_child_folder_but_not_its_materials` 都红。
  2. 删掉上溯里的 `current == id` 判断 → `a_folder_cannot_be_its_own_ancestor` 红。
- 事实修正：把 `ON DELETE SET NULL` 改成 `CASCADE` **不会**让测试变红，因为两者对界面是同一个结果
  （材料回到未分组）。所以测试锁住的是「材料行与原件不动」这条，不锁 "SET NULL 还是 CASCADE"——
  保留 `SET NULL` 只是因为留一行"明确放在未分组"的痕。

### P1-2 材料库分组树（2026-12-01）

- 材料页左栏从平铺列表变成「分组树 + 过滤后的材料列表」：全部材料 / 自建分组（可嵌套、
  可折叠）/ 未分组。分组行显示直接数与子树总数（`3` / `2/4`）。
- 新建（在选中的分组下）、重命名、删除（**两次点击**，第一次说清后果）都在一栏里完成；
  材料可拖到分组行或「未分组」行上。
- 落地 `MaterialService` 的 `folders` / `folder_items` / `create_folder` / `rename_folder` /
  `move_folder` / `delete_folder` / `file_material`，界面只经服务层。
- 纯函数 `folder_rows`（先序 + 折叠）与 `material_passes_filter`（子树过滤）单独可测。
- 测试：`folder_rows_are_preorder_and_collapsing_hides_children`、
  `filtering_by_folder_takes_the_whole_subtree_only`、
  `filing_a_material_moves_it_between_groups`、
  `deleting_a_folder_needs_a_second_click_and_keeps_the_material`；
  `folders_and_filing_survive_a_restart`（storage，文件库关掉再开）。
  `cargo test -p ueberneon-desktop` 192 条全绿，`-p ueberneon-storage` 100 条全绿。
- 反向验证：
  1. 把「第一次点击只警告」改成直接删 → `deleting_a_folder_needs_...` 红。
  2. 把 `file_material` 改成不落库 → `filing_a_material_moves_it_between_groups` 红。
- 踩到的坑：`gpui-pre` 里 `div()` 要挂 `on_click` 必须先 `.id(...)`
  （无 id 的 `Div` 上解析不到 `InteractiveElement::on_click`），行的点击挂在
  `h_flex()` + `.id()` 上。
- 未做（P1-3）：封面墙、导入时预生成封面、详情栏。列表目前仍是标题行。

### P1-3 材料封面（2026-12-01）

- 封面 = 第 1 页按固定宽度 160pt 渲染的 PNG，落在 `page_cache` 的 `cover.png`；
  它与页面缓存共用 `prepare()` 的源文件指纹，**原件一换封面一起作废**。
  代码：`apps/desktop/src/reader.rs::generate_cover` / `load_cover`，
  `page_cache::{save_cover,load_cover}`。
- 导入完成 → `reload_materials` → `ensure_covers` 排队，后台线程渲染，界面不阻塞；
  已导入但没封面的材料在第一次进库时补齐。失败只记在 `cover_failed` 里不重试。
- 列表行现在是「缩略图 + 标题 + 页数/块数或读到第几页」，缩略图高宽比从 PNG 的
  `IHDR` 读出（`png_size`），不把 A4 和信纸压成同一个比例。
- 测试：`importing_a_pdf_writes_a_cover_right_away`、
  `materials_without_pages_get_no_cover_and_are_not_retried`。
  反向验证：`ensure_covers` 开头加 `return` → 前者红。
- **与计划的偏差**：计划里 P1-3 写的是「封面墙（网格）」。P1 阶段中央区仍被阅读器占着
  （P2 才搬走），所以在 264px 左栏里放网格没有意义。本步先落「列表缩略图 + 进度」，
  **网格形式的封面墙放到 P2**，与「中央区改成库页」同一步做。这一点已在 P2 计划里注明。
- 详情栏：现有 `detail_panel`（`apps/desktop/src/app/pages/materials.rs:335`）已覆盖
  「元数据 + 处理状态 + 相关知识」，本阶段没有重复造；「去掉重复的目录段」按计划留在 P2
  （因为那时大纲才和详情同处一个窗口）。

### P2-1 阅读窗口外壳（2026-12-01）

- 新增 `ViewChrome { Full, Reader }`：同一个 `WorkspaceView` 换外壳。`Reader` 时
  `render` 走 `apps/desktop/src/app/shell/reader.rs`（材料页签条 + 正文），
  **没有**左导航、Agent 面板、状态栏；状态消息贴在页签条右端。
- 正文区新增 `pages::materials::render_reader`：与库页共用 toolbar / 页级检索 / 大纲 /
  详情 / 正文构件，只是去掉 264px 材料库栏。
- 入口：`WorkspaceView::open_in_reader_window`，**单例**——已开着就加页签并激活窗口，
  关掉了才新开；主窗口用 `reader_window: Option<WindowHandle<WorkspaceView>>` 记句柄。
- 库里的材料行：**单击 = 选中看详情，双击 = 进阅读窗口**（`ClickEvent::click_count()`）。
- 测试：`the_reader_window_is_a_singleton_with_material_tabs_only`（句柄不变、只有材料页签、
  真的落到那份材料上、能画出一帧）。

**与计划的偏差**：原计划 P2 第 1 步是「把阅读状态抽成独立的 `ReaderSession`」。实际做的是
**同一个视图换外壳**：阅读状态本来就集中在 `WorkspaceView` 的一组字段里，抽成独立 Entity
意味着把 `cx.listener` 的上下文一起搬家（目前有 40+ 处挂在 `WorkspaceView` 上），
代价远大于收益；而"读者只在阅读窗口里出现阅读器"这个目标由渲染分支就达成了。
`ReaderSession`（共享的页码/选区）仍按 Q3=2 在 P2-4 落地，但它只承载**跨窗口共享的那一份状态**，
不再承担"把阅读器搬到一个新视图里"的职责。

**未做（本步之后继续）**：主窗口材料页仍是「库栏 + 阅读器」，P2-2 才把它换成
「树 + 封面墙 + 详情」；进度落库、共享会话、右键操作栏仍未开始。

### P2-2 主窗口材料页改成库页（2026-12-01）

- `pages::materials::render` 现在是「树 + 封面墙 + 详情」：左栏只剩导入与分组树
  （材料列表挪走了），中间是封面墙卡片（缩略图 / 标题 / 页数或读到第几页），
  右侧详情/知识上下文按 `MaterialPanel` 开关。
- `library_grid`：单击选中看详情，双击进阅读窗口；卡片宽 104pt，封面高按真实比例
  （`cover_height_for_width`），没有封面给占位块。
- **阅读不再进主窗口**：`open_material` / `open_material_at` 都改道阅读窗口；
  证据与命中跳转因此落在阅读窗口的对应页上。修了一处真实的 off-by-one：
  `open_material_at` 的入参是 1-based 页码，要减一才是 `page_index`。
- 阅读窗口内部跳转（`jump_to_hit` → `open_evidence` → `open_material_at`）不再嵌套开新窗口：
  `open_in_reader_window` 在 `ViewChrome::Reader` 下走就地开页签 `open_material_tab_at`。
- 测试更新（行为契约随之改，不是放宽断言）：
  `jumping_to_a_hit_switches_to_the_materials_book` 改到阅读窗口里搜/跳/断言，
  并改成在同一帧断言"请求的加载区间"（加载完成后 `reader_loading_range` 会被清空）；
  `evidence_in_a_proposal_opens_the_material_page` 改成断言阅读窗口打开了那份材料；
  新增 `the_main_window_library_does_not_grow_reader_tabs`。
  `cargo test -p ueberneon-desktop` 196 条全绿。

### P2-3 阅读进度落库（2026-12-01）

- `migrations/0016_material_progress.sql`：`material_id` 主键，`page_index` / `scale` /
  `scroll_offset` / `updated_at`。**没有行 = 没读过**，读过第 1 页是 `page_index = 0`。
- `Store`：`set_material_progress` / `material_progress` / `all_material_progress` /
  `adopt_legacy_positions`（先到先得，表里已有就不覆盖）。`MaterialService` 透传。
- 界面：启动时先把 `ui.json` 的 `positions` 搬进表，再整表读进内存
  （`reading_positions` 仍是内存缓存，用于恢复页签页码）。
- `record_progress` 在 `jump_to_page` 落点写库；同值不重复写（`progress_last`）。
  `persist_ui` 不再把 `positions` 写回偏好文件——两个窗口同时开也不会互相覆盖。
- 测试：storage `progress_tests` 5 条（没有行 ≠ 第 1 页、覆盖与字段、材料必须存在、
  重启后仍在、旧偏好先到先得）；UI `reading_position_lands_in_the_library_not_in_ui_prefs`。
  `cargo test -p ueberneon-storage` 105 条、`-p ueberneon-desktop` 197 条全绿。
- **与计划的偏差**：计划里写「翻页/滚动防抖 ~500ms + 关窗兜底」。实际只在
  **页码真的变了**时写一次（`record_progress` 同值不写），滚动只记页内比例、且随下一次
  页码变化一起落库。理由：写库是亚毫秒级，防抖反而要引入定时任务与"关窗兜底"两处
  额外状态；而每帧写才是真的贵——那不是事件，是渲染。**滚动停止后的落库仍未做**
  （见 §12 未做项）。

### P2-6 ADR 与能力表（2026-12-01）

- `docs/decisions/0007-reading-window.md`：库与阅读分家、进度落库、分组不动 `materials`，
  连同代价（阅读窗口没有 Agent、不做跨窗口广播）与未决项一起记下。
- `docs/capabilities.md` 新增两行：`阅读窗口`、`阅读进度记忆`，状态都是 `半通`
  （agent 最多只能标到这里；`可用` 要用户亲手跑一遍再填）。
- `capabilities_evidence` 与 `docs_hygiene` 两个校验测试都绿。

## 13. 本阶段的收尾状态（待用户验证）

已完成并各自提交：P1-1 / P1-2 / P1-3 / P2-1 / P2-2 / P2-3 / P2-6。

**未做（下一步按此顺序）**：

1. **P2-4 共享会话与「发送到对话」**：进程内 `ReadingSession`（材料 / 页码 / 选区）+
   `WindowHandle::update` 把待发送引用推到主窗口 Agent 输入框；不自动发送。
2. **P2-5 右键操作栏**：PDF 阅读区右键唤出与常驻选区条同一组动作
   （无选区时取指针所在行；无行几何时只给「发送到对话（带页码）」）。
3. **P2 尾**：「按选区搜索」在阅读窗口去掉（它要跳知识空间）；
   `阅读窗口` 页签列表落 `ui.json`（现在关窗即丢，与计划的 D4 不一致）。
4. **P3 类型缝**：`MaterialViewer` 收口 + 网页快照入口；`capabilities.md` 行 78/80 随之上移。

**已知与计划的偏差**（都已写在上面对应小节）：阅读状态没有抽成独立 `ReaderSession`
实体（改为同一视图换外壳）；封面墙先以列表缩略图落地、网格在 P2-2 补齐；进度只在
页码变化时写库，滚动停止后的落库未做。

### P2-7 左右分工纠正（2026-12-01，用户指出）

用户指出：材料库的目录/组织还在主窗口，阅读才是新窗口——而实现里库页右栏还在画
`detail_panel`，里面的「目录」段与阅读窗口的大纲重复，等于把阅读的一部分留在了主窗口。

按 Q11 的结论纠正：

- 库页右栏**只**显示「知识上下文」（`rules`: `pages::materials::library_side`），
  开关移到库页头部（库页自己的工具栏已经移除）。
- 阅读窗口右栏**只**显示「材料详情」（`reader_side`），知识上下文不再出现在那里。
- `detail_panel` 删掉「目录」段：大纲在阅读窗口里已经有了。
- 测试 `library_shows_context_only_and_the_reader_shows_detail_only`：两边的分工用纯函数锁住，
  外加一条源码级断言（详情面板里不许再出现「目录」段）。
  反向验证：把 `side_section("目录")` 加回详情面板 → 该测试红。

### P2-8 修「点材料就弹阅读窗口」（2026-12-01，用户实测发现）

现象：点左侧导航的「材料」会直接弹出一个阅读窗口。

原因：`go_to(WorkspacePage::Materials)` 里还留着旧逻辑——"顺手打开当前材料，否则第一份"，
调的是 `open_material`；而 P2-2 把 `open_material` 改成"送进阅读窗口"，于是点导航就开窗。

修法：材料页 = 材料库，进这一页不需要打开任何材料，直接 `open_kind(Material { None })`。
测试 `opening_the_materials_page_does_not_pop_a_reader_window`；反向验证：把那句
"顺手打开第一份"写回去，测试红。

顺带：封面卡片补上 `on_drag`（否则网格里的材料拖不进分组，且 `MaterialDragPreview`
成了死代码，编译会告警）；`detail_panel` 去掉多余的 `mut`。

### P2-9 按 `mod.rs` 体积拆文件（2026-12-01，用户要求「先拆」）

`apps/desktop/src/app/mod.rs` 从 **14227 行**降到 **11989 行**（−2238，−16%）。
阅读器与材料库的代码搬到 `app` 的子模块，**纯搬迁**：函数体一字未改，只把可见性标成
`pub(in crate::app)`（就是它们原来在 `app` 里的可见范围）。

| 新文件 | 内容 | 行数 |
|---|---|---|
| `app/reading/load.rs` | 区间加载、跳页、缩放、翻页、进度记录 | 415 |
| `app/reading/view.rs` | 连续滚动页槽、页面位图与高亮、选区条 | 479 |
| `app/reading/selection.rs` | 拖动选区、复制、识别公式、翻译、问 Agent、按选区搜概念 | 330 |
| `app/reading/search.rs` | 材料检索、命中跳转、检索条、网页快照段落视图 | 296 |
| `app/reading/geometry.rs` | 页槽间距、页码步进、页码↔偏移、坐标换算（含 3 条纯测试） | 145 |
| `app/library.rs` | 分组树、封面墙、封面生成、导入与重解析入口 | 654 |

**没有**做计划里的 `ReaderSession` 实体，理由见 §12 P2-1 的偏差：那要改 59 处
`cx.listener` 的类型，而这次的目标是文件体积。字段仍留在 `WorkspaceView` 上，
子模块访问私有字段是合法的（可见性范围＝定义模块及其后代）。

能力表里的证据路径随搬迁同步（`jump_to_page`、`page_for_offset`、`ensure_covers`）——
`capabilities_evidence` 是机械校验，路径写错它当场红。

### P2-10 `mod.rs` 继续拆分（2026-12-01，用户：「现在做这个重构，mod 太大」）

`apps/desktop/src/app/mod.rs`：**14227 → 2612 行（−82%）**。仍然是纯搬迁，函数体一字未改，
只把可见性标成 `pub(in crate::app)`。

| 文件 | 内容 |
|---|---|
| `app/ui_tests.rs`（4675） | 界面测试（原先挤在 mod.rs 末尾） |
| `app/chat.rs`（1241） | 对话页：消息、过程块、上下文、提问 |
| `app/chat_tabs.rs` | 会话页签的开/关/复制 |
| `app/knowledge.rs`（988） | 知识空间页：列表、属性、正文编辑器、概念操作 |
| `app/learning.rs`（964） | 学习者与学习计划 |
| `app/library.rs`（672） | 材料库：分组树、封面墙、封面生成、导入 |
| `app/settings.rs`（606） | 模型路由、网页 provider、模型拉取 |
| `app/proposals.rs`（584） | 候选、待确认关系、提案审批 |
| `app/services.rs`（148） | 服务装配 |
| `app/reading/*`（1665） | 阅读器：加载、渲染、选区、检索、几何 |

`mod.rs` 剩下的就是该待着的：状态类型定义、`WorkspaceView::new`、`build()`、
`persist_ui` 这类横切方法，以及一批小工具函数。

**两次踩到的同一类坑**（值得记住）：

1. `capabilities.md` 的证据路径是**机械校验**的。每次搬文件，只要路径没跟着改，
   `capabilities_evidence` 立刻红。这轮用脚本按符号名反查新位置修了十几处，
   比手改可靠。
2. `jump_scroll_never_rereads_the_visible_page` 是**源码级守卫**，它 `include_str!` 的是
   `jump_to_page` 所在的文件。函数一搬家，守卫就会失效（找不到函数 → 红），
   必须把路径一起改到 `reading/load.rs`。

### P2-4′ 选段交接：取消；P2-5 右键操作栏：已做（2026-12-01）

用户先要「选段 → 发送到对话」，随后又撤回：「不要发送那个按钮，选区之类的保留」。
按此执行：

- **删掉**「让 Agent 解释 / 发送到对话」两处入口（阅读窗口选区条、材料页右栏）与
  `explain_selection` 方法。阅读窗口里没有对话面板，点了没有落点；跨窗口交接整条线
  （`Handoff`、窗口发现、草稿注入）**没有落地**，也不再留在代码里。
- **保留**选区、复制、识别公式、翻译、按选区搜概念——都是就地动作。
- **新增右键操作栏**：阅读区右键唤出与选区条同一组动作；没有选区时先整行选中
  （同一基线 ±0.6 倍行高，与渲染用的几何一致），点在空白处什么也不做；点空白收起菜单。
  实现：`app/reading/selection.rs::open_selection_menu` / `select_line_at`，
  菜单画在 `app/shell/reader.rs::selection_menu`（绝对定位在指针处 + 透明挡板）。
- 测试 `right_click_selects_the_line_under_the_pointer_and_opens_the_menu`：
  右键整行选中、已有选区时不覆盖、点空白收起。
  反向验证：把「扩到整行」改成只选一个字符 → 该测试红。

## 14. 后续三件全部落地（2026-12-01）

| 提交 | 内容 |
|---|---|
| `575b7e6` | **P3 类型缝**：`MaterialViewer` 注册表 + `ViewerKind::{Paged,Text}`；界面三处 `material_type == "web_snapshot"` 收口到 `MaterialService::viewer_kind`；没有实现的类型给逃生口提示 |
| `8dc27c2` | **阅读页签跨重启**：`ui.json` 记 `reader_tabs` / `reader_active`，开窗先恢复 |
| `c99f486` | **滚动停止后落进度**：滚轮 700ms 防抖 + 跨页立即写 |
| `74190d0` | **网页快照入口**：「从网址导入」接上 `fetch_page` + `import_web_snapshot` |

一路的坑：

- 给 `MaterialService` 加注册表时，`Vec<Box<dyn Viewer>>` 让 `Clone` 没了（agent 那边
  `service.clone()` 直接编译失败）；改成 `Vec<Arc<dyn Viewer>>` 并补回 `#[derive(Clone)]`。
- `VirtualList` 没有 `on_scroll_wheel`，滚轮监听要挂在外层容器上；`on_scroll_wheel` 已废弃，
  用 `on_scroll`。
- **磁盘满了**（剩 257MB）导致链接失败，报错看起来像代码问题，实际是 `ld` 写不出产物。
  删掉另一个 worktree 的 `target/`（纯构建缓存，8.5G，源码未动）才继续。
- 测试里想模拟"滚到第 3 页"做不到（无头环境没有真实偏移），改成测回退路径：
  页还没量出来时按可见页记；锚点本身由 `page_offset_roundtrip` 锁着。

## 15. 收尾（2026-12-01）

- 用户跑 `scripts/dev-desktop.sh` 亲手验证：材料库分组与封面、双击进阅读窗口、
  右键操作栏、关掉重开页签与页码、网址导入——「都可以」。
- 因此 `docs/capabilities.md` 的五行从 `半通` 升到 `可用`（材料分组、材料封面、
  阅读窗口、阅读进度记忆、网页快照作为材料）。`阅读方式收口点` 仍是 `半通`：
  它是架构项，没有对应的"点一下看到什么"，不靠这次验证升。
- 合并方式：`git merge --ff-only agent/material-library-reader-window` → main；
  合并后在 main 上重跑 `cargo check -p ueberneon`、`cargo test -p ueberneon-desktop`（203）、
  `cargo test -p ueberneon-storage`（105），全绿。
