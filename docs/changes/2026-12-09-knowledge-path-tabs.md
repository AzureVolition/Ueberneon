# 2026-12-09 · 知识页：项目即目录，路径即地址（含实时文件监控）

## 目标与验收标准

1. **知识页分两级**：项目列表 → 点进项目。项目是一等对象，对应磁盘上一个**真实目录**
   （允许在库外，如 `~/notes/algebra`）。
2. **路径即地址**：概念的正文就是项目目录里的 `.md` 文件，子目录就是分组。地址条显示真实
   路径，可改；改地址 = 移动文件，改标题 = 改名文件，两者是同一种操作。
3. **知识页自带页签**：打开的概念在知识页自己的页签条里；窗口级页签条在知识页**不画**。
   关掉最后一个概念页签 → 空态。
4. **去掉详情**：右栏属性检查器（前置知识 / 前置链 / 学习证据）与顶栏「详情」按钮一起删；
   `依据` 仍在正文下方。
5. **导入 / 新建对话不在知识页**：知识页顶栏只留全局搜索与 `⋯`。
6. **实时文件监控**：在 Finder 或外部编辑器里增 / 删 / 改名 / 改内容，界面跟着变；应用
   自己的写入不能触发回环。

**验收**：上面 6 条在真实界面里逐条可点；§「验证」里的测试全绿。

## 决定（对话中已定）

| # | 决定 |
|---|---|
| D1 | 项目 = `projects` 表里的一行 + 磁盘上一个真实根目录；一个目录只能被一个项目登记 |
| D2 | 概念属于**恰好一个**项目；跨项目复用走前置关系与链接，不靠同一份文件出现在两处 |
| D3 | 知识页两级：项目列表 → 项目内；左栏顶部是项目切换的返回，不引入第三个页面 |
| D4 | 删掉 `concepts.domain`；分组从 `wiki_pages.path` 推 |
| D5 | 改标题 = 改名文件；改地址 = 移动文件；概念 id 不变 |
| D6 | 删项目 = 只删库里的登记，不动磁盘；按钮文案写明 |
| D7 | 外部目录的改动**实时**同步（监控 + 去抖），不是打开项目才扫 |
| D8 | 材料与对话本轮**不挂**项目（材料仍在库内 `materials/`，对话仍不属于任何材料/概念） |
| D9 | 布局用变体 3：左栏 `[搜索][＋]` 一行 + 文件夹树；中间下划线页签 + 地址靠右；无右栏 |
| D10 | **未保存的编辑写在同目录隐藏文件 `<文件名>.swp`（vim 式）**；保存 = 原子写 `.md` + 删 swp；打开时发现 swp 就问「恢复 / 丢弃」。库不记草稿——崩溃恢复靠它，而不是靠 SQLite |

## 现状核对（`path:line`，全部 `rg` 过）

- 概念"分组"只是一个自由字符串：`concepts.domain TEXT`（`migrations/0001_init.sql:11`）、
  `Concept.domain: Option<String>`（`crates/domain/src/lib.rs:57`）。
- **创建之后没有任何写入路径**：`concepts` 的 UPDATE 只有 `aliases`（`crates/storage/src/store.rs:350`）
  与 `status`（`:411`）。界面新建时传的正是 `None`（`apps/desktop/src/app/knowledge.rs:406`），
  所以今天从界面建的概念一律在"未分类"。
- 左栏"分组"是渲染时按字符串首次出现现切的（`apps/desktop/src/app/knowledge.rs:11-25`）；
  面包屑按 `/` 切开显示（`apps/desktop/src/app/pages/knowledge.rs:171`）。
- 正文文件按 id 命名：`pages/page-<id>.md`（`crates/storage/src/store.rs:689`），
  `wiki_pages.path` 是相对 `knowledge/` 的路径（`:690`），`path` 有 UNIQUE 约束
  （`migrations/0001_init.sql:16-25`）。
- **`sweep_orphan_pages`（`crates/storage/src/store.rs:810`）会删掉 `knowledge/pages/` 下
  不在 `wiki_pages` 里的 `.md`** —— 改成真路径后它必须先删掉，否则会删用户的文件。
- 右栏检查器：`apps/desktop/src/app/pages/knowledge.rs:172`（前置/链/依赖/依据/学习证据），
  「详情」按钮 `:138`，右栏条件 `:151-168`。
- 顶栏按钮：`apps/desktop/src/app/shell/app_bar.rs:143-155`（新对话 / 导入材料），无按页隐藏。
- 窗口页签：`TabKind::Knowledge { concept_id }`（`apps/desktop/src/app/mod.rs:94-96`），
  `sub.id()`（`:178`）、`tab_key`（`:167`），在 `shell/mod.rs:527/532/545/815/859` 多处被读。
- 依赖：`notify` 不在任何 crate 的直接依赖里（`rg notify crates/*/Cargo.toml apps/desktop/Cargo.toml` 无命中），
  但 `notify 8.2.2` 已在 `Cargo.lock` 里（传递依赖）。本轮把它提为直接依赖，不新增下载。
- 最后一个 migration 是 `0018_drop_proposals.sql`。

## 编辑草稿：vim 式交换文件

- 第一次改动时写 `<同名>.swp`（与 `.md` 同目录，隐藏文件）：内容是 front-matter + 当前正文
  + 原始文件 `mtime`（判定"磁盘上的文件在外部被改过"）。
- 保存 = `write_page_atomic` 写 `.md` + 删 `.swp`（写已经是原子替换，见
  `crates/storage/src/markdown.rs`）。
- 打开一份有 `.swp` 的文件：弹「上次有未保存的修改 —— 恢复 / 丢弃」，默认不静默覆盖。
- 崩溃恢复因此不依赖数据库：**SQLite 不再需要记草稿**（现在也没记正文，只记内存里的 dirty）。
- watcher 必须忽略 `*.swp` 与所有隐藏文件，否则自己一编辑就触发一次对账。

## 数据结构与迁移

**`migrations/0019_projects.sql`**（已落地，commit `c8aa460`）

```sql
CREATE TABLE IF NOT EXISTS projects (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    root_path   TEXT NOT NULL UNIQUE,   -- 绝对路径；一个目录只能一个项目
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
ALTER TABLE wiki_pages ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE CASCADE;
-- path 语义改为「相对项目根」。
ALTER TABLE concepts DROP COLUMN domain;
```

- 不做数据搬迁：本地库里只有两条测试数据（用户 2026-12-09 明确），开工时手工删掉
  `~/.ueberneon/knowledge-os/knowledge/pages/*.md` 与库里那两行。
- `concepts.domain` 直接 drop：它是唯一一处"重复真相"，留着会有人继续往里写。
  **但它不能和项目表放同一条迁移**：0019 落地时 `concepts.domain` 仍有代码在读，
  先删列会导致这批代码当场读不到字段。所以 drop 列排到步骤 4 的 `0020_drop_concepts_domain.sql`，
  与删代码同一个 commit。

## 文件层规则

- **文件名** = 标题（保留中文与空格，只去掉 `/ \ : * ? " < > |` 与控制字符），冲突时
  依次试 `标题 2.md`、`标题 3.md`；`wiki_pages.path` 的 UNIQUE 是最后防线。
- **地址** = `<项目根>/<相对路径>/<文件名>.md`。地址条里显示的项目根用 `~` 缩写。
- **身份** = front-matter 里的 `id:`（现有 `split_frontmatter` 已能读，`crates/storage/src/markdown.rs`）。
  路径是位置，不是身份——这是改名/搬家能保住概念的原因。
- **移动**：`create_dir_all(目标父目录)` → `rename` 文件（同盘原子）→ 一个事务里更新
  `wiki_pages.path`（+ 必要时 `title`）；失败就把文件 rename 回原位并报错。旧目录空了就删（失败忽略）。

## 实时监控设计

- 位置：`crates/storage/src/watch.rs`，用 `notify` v8（`RecommendedWatcher`，递归）。
- 每个项目一个 watcher：`start(project_id, root)` / `stop(project_id)`；项目列表变化时增删。
- 事件去抖 300ms，按路径合并；只处理 `.md`，忽略隐藏目录、`.git`、`*.tmp`、`~$*`。
- 一个事件 → 一次对账（reconcile）：
  - 新增路径 → 读 front-matter：有 `id` 且库里已有该 page → 当"搬进来"，更新 path；
    否则按新概念落库（概念 + page）。
  - 路径消失 → 查该 path 的 page：概念还在且没有别的 page → **保留概念**，把 page 标记
    为 `missing`（正文文件不在了），UI 显示"文件不在了"；不自动删概念。
    理由：概念是身份，文件是位置；删文件不该连带把身份删掉。
  - 内容变化 → 正文本来就以文件为权威，数据库不存正文；只需让界面重读。
- **回环抑制**：应用自己的写入（创建/移动/保存）先登记 `(path, 时间)`，watcher 在 800ms 内
  忽略同路径事件；否则一次改名会触发"新路径 + 旧路径消失"两次对账。
- 库里没有正文权威的副本，所以外部改内容不需要逐字同步；**需要同步的是路径、标题、存在性**。
- UI 收到变更后用现有的刷新入口重读（当前页签重渲染 + 左栏重列）。

## 计划步骤（一步一个 commit）

1. **`schema(projects)`**：0019 迁移 + `Project` 领域类型 + `list_projects`/`create_project`/
   `delete_project`（只删登记）+ `wiki_pages.project_id` 读写。
2. **`storage(page paths)`**：`path` 改成相对项目根；`create_page_in(project, rel_dir, title)`
   造文件名；`move_page(page_id, new_rel_path)`；删掉 `sweep_orphan_pages`；`scan_project`
   （把目录里现有 `.md` 登记成 page/概念）。
3. **`storage(watch)`**：`watch.rs`（notify + 去抖 + 回环抑制 + reconcile）+ 单元测试
   （临时目录里真的写文件）。
4. **`knowledge(concept path)`**：`create_concept_in(project, rel_dir, title)`、
   `rename_concept`（= 移动）、`move_concept`、`import_project(root)`；`domain` 相关代码全删。
5. **`desktop(tabs)`**：知识页自带页签（`open_concept_tabs` + active，进 `ui.json`）；
   窗口页签条在知识页不画；关掉最后一个 → 空态；`TabKind::Knowledge` 收成"一个知识页"。
6. **`desktop(layout)`**：项目列表页（卡片 + 新建/导入项目对话框）→ 项目内（左栏
   `[搜索][＋]`、文件夹树、变体 3 的页签/地址行）；删右栏与「详情」；知识页隐藏
   导入/新建对话；`＋` 对话框（名称 + 位置，实时显示完整地址）。
7. **`docs`**：`GLOSSARY` 加「项目 / 分组 / 地址」、ADR 0012、`capabilities.md` 三行、
   `AGENTS.md §2.2` 补一句"工作区不再是可整体备份的一个目录"、本文档收尾。

## 涉及的文件 / crate / 迁移

| 位置 | 改动 |
|---|---|
| `migrations/0019_projects_and_page_paths.sql` | 新表 + `project_id` + drop `concepts.domain` |
| `crates/domain` | `Project`；`Concept.domain` 删除 |
| `crates/storage/src/store.rs` | 项目 CRUD、page 路径语义、`move_page`、`scan_project`、删 `sweep_orphan_pages` |
| `crates/storage/src/watch.rs` | 新：notify watcher + reconcile |
| `crates/knowledge/src/lib.rs` | `create_concept_in` / `rename_concept` / `move_concept` / `import_project` |
| `apps/desktop/src/app/knowledge.rs` | 左栏、文件夹树、`＋` 对话框、概念页签状态 |
| `apps/desktop/src/app/pages/knowledge.rs` | 项目列表页、项目内布局、删右栏/详情 |
| `apps/desktop/src/app/shell/{mod,tabs,app_bar}.rs` | 知识页不画窗口页签、按页隐藏顶栏按钮 |
| `docs/*` | 见步骤 7 |

**无数据迁移**（用户：本地只有两条测试数据，手工删）。

## 风险与回滚

- **工作区边界变了**：正文权威从 `knowledge/pages/` 变成"每个项目的根"，备份/迁移不再是
  一个目录（`AGENTS.md §2.2` 要补一句）。这是本轮最大的不可逆代价。
- **`sweep_orphan_pages` 必须先删**：它按 page id 删 md；真路径下它会删掉用户的文件。
- **watcher 回环**：自家写入触发 reconcile 会自我放大（尤其改名 = 两步）。靠抑制窗口 +
  测试 `our_own_write_does_not_loop` 兜住。
- **外部删除**：不自动删概念，只标 `missing`——宁可留一个"文件不在了"的空壳，也不静默
  删掉身份。
- **同步盘 / iCloud**：事件会成风暴；去抖 + 忽略隐藏文件 + 单次 reconcile 全量对齐。
- **跨设备**：项目根在同步盘时两台机器同时写会打架（不处理，写进未做）。
- **回滚**：迁移可回滚程度低（drop 了 `concepts.domain`）。回滚 = drop `projects` 表 +
  手工重建 `domain` 列；只在本地库有意义。所以第 1 步就要把文档与代码对齐，别留半成品。

## 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/knowledge-path-tabs
cargo test -p ueberneon-storage     # 路径、移动、扫描、watcher
cargo test -p ueberneon-knowledge   # 建/改/搬概念
cargo test -p ueberneon-desktop --bin ueberneon-desktop
cargo test -p ueberneon-desktop --test capabilities_evidence
cargo fmt --all --check && cargo check --workspace
```

**要写的测试（先红）**

- 编辑：`an_unsaved_edit_lives_in_a_swap_file`、`saving_removes_the_swap_file`、
  `reopening_with_a_swap_file_asks_instead_of_overwriting`（`crates/knowledge` 或 `markdown.rs` 层）
- storage：`a_title_becomes_a_readable_file_name`、`two_same_titles_get_two_paths`、
  `creating_in_a_new_directory_makes_the_directory`、
  `moving_a_page_renames_the_file_and_updates_the_path`、
  `a_project_root_outside_the_workspace_holds_its_pages`、
  `scanning_a_folder_turns_markdown_into_pages`、
  `deleting_a_project_leaves_its_files_alone`、`sweeping_never_deletes_project_files`（新扫描器不碰项目目录）
- watch：`a_file_dropped_into_the_project_becomes_a_concept`、
  `an_external_rename_keeps_the_same_concept`、`an_external_delete_keeps_the_concept_but_marks_it_missing`、
  `our_own_write_does_not_loop`
- desktop：`the_knowledge_page_draws_no_window_tabs`、
  `closing_the_last_concept_tab_shows_the_empty_state`、
  `the_address_line_matches_the_file_on_disk`、
  `there_is_no_inspector_on_the_knowledge_page`、
  `import_and_new_chat_hide_on_the_knowledge_page`、
  `every_project_card_shows_its_real_path`

## 文档同步清单（开工时逐条落地）

- `GLOSSARY.md`：新增「项目 (Project)」「分组 (Group)」「地址 (Address)」；「概念」补一句
  "正文是项目目录里的一个 md 文件"。
- `docs/decisions/0012-knowledge-page-owns-its-tabs.md`：知识页有自己的页签、窗口页签只管空间；
  项目即目录、路径即地址给它带来的两个代价（备份边界、外部改动）。
- `docs/capabilities.md:64`「概念改名与归档」：改名从 `不存在` → `半通`（改名 = 移动文件），
  归档仍不存在；偏移列写清"只做了改名，没有归档"。
- `docs/capabilities.md` 新增一行「概念地址 = 磁盘路径，可改（= 移动文件）」。
- `AGENTS.md §2.2`：补"正文权威层是项目根目录，工作区不再能整体备份"。
- `docs/archive/2026-12-15-ui/ui-design-spec.md`：知识页从三栏改成项目列表 + 两栏（左树 / 正文）。

## 未做（写进能力表或本文档）

- 材料与对话挂项目（D8）。
- 双向同步的冲突处理（两台机器同时改同一个项目）。
- 归档（把概念移进 `archive/` 并隐藏）：只做了改名/搬家。
- 项目级设置（封面、排序、排除规则、忽略清单）。
- `.md` 里 front-matter 之外的结构（双链 `[[ ]]`、标签）不解析、不展示。

## 实际结果（全流程跑完，2026-12-09）

七个步骤全部落地，14 个 commit。与原计划的偏差按时间顺序记在这里：

| 偏差 | 原因 |
|---|---|
| 迁移拆成 `0019`（项目表）+ `0020`（路径按项目唯一）+ `0021`（删 `concepts.domain`） | 一次建表又删列会让"还在读 domain 的代码"当场失效；`UNIQUE(path)` 全局唯一在真路径下会挡住"两个项目各有一份 README.md" |
| `0020` 重建了 `wiki_pages` | SQLite 改不了内联 UNIQUE。重建会连级删掉 `page_concepts`/`material_references`，所以先抄到临时表再放回（有测试拿带数据的库跑它） |
| `sweep_orphan_pages` 整个删掉 | 它按 page id 删 `knowledge/pages/*.md`；真路径下会删用户的笔记 |
| `has_searchable_text` 这类小工具是计划外 | 计划里"块数=0 就标未解析"是错的：扫描件也有块，只是 `content` 为空 |
| `CreateConcept` 的 `domain` 参数删掉 | 字段没了；概念落在哪个目录由界面上的当前项目决定 |
| 知识页两级把窗口页签彻底收成一个 | 计划只说"知识页不画窗口页签"，实现上必须把 `TabKind::Knowledge` 收成单元变体 |
| `.swp` 交换文件（D10） | 用户追加的要求，中途加进计划。**当时只落了「忽略 `.swp`」那一半，写的半边没有实现**——这一行原先读起来像完成品，是错的；2026-12-10 补齐，见 `docs/changes/2026-12-10-editor-swp-draft.md` |

**全量验证（最后一遍）**

```
cargo test -p ueberneon-storage            101 passed
cargo test -p ueberneon-knowledge           13 passed
cargo test -p ueberneon-agent               70 passed
cargo test -p ueberneon-desktop --bin ueberneon-desktop   313 passed, 2 ignored
cargo test -p ueberneon-desktop --test capabilities_evidence / docs_hygiene  ok
cargo check --workspace / cargo fmt --all --check         干净
```

**只能人眼看的部分（未跑，等用户）**

- 项目列表卡片的长路径会不会撑破、`外部目录` 标记够不够显眼
- 左栏文件夹树两层缩进在 248px 宽度下的观感
- 文档头那一行（下划线页签 + 地址 + 改）在窄窗口会不会挤
- 新建 / 改地址两个对话框的位置与输入宽度

启动：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/knowledge-path-tabs
scripts/dev-desktop.sh
```

## 试用中报的两个 bug（已修）

1. **「新建一个项目还能看到甲乙两个概念」**：`reload` 用的是全局 `list_concepts()`，
   项目视图把别的项目、以及项目之前那些没有归属的老概念一起端上来了。
   修法：`concepts_for_project` / `search_concepts_in_project`（按 `page_concepts` →
   `wiki_pages.project_id` 收口），界面按"有没有当前项目"选路。
   测试：`a_project_lists_only_its_own_concepts`、`a_new_project_starts_with_an_empty_concept_list`。
2. **「不能创建分类」**：分组原来是"从概念路径推"的，所以没有入口建一个空分类，
   空目录也永远不出现在树里。修法：`create_group`（建目录）+ `groups_for_project`
   （从磁盘读目录，含空目录），左栏底部加「＋ 新建分组」，弹框里输多级路径。
   测试：`an_empty_group_exists_as_a_directory_and_is_listed`、
   `creating_a_group_lists_it_even_when_empty`。

**未做（能力表都停在 `半通`，等亲手验）**

- 归档：只做了改名/搬家。
- 跨项目搬动概念：地址条只能改项目内的目录。
- ~~Agent 建的概念仍落在"项目外"~~（已修）：`RunInput.project_id` → `register_concept_tools`
  → `CreateConcept` 走 `create_concept_in`；老路径留下的孤儿概念由
  `sweep_orphan_concepts` 在启动时清掉（`orphan_concepts_are_swept_and_project_ones_stay`）。
- 同步盘 / 多机同时写同一个项目目录的冲突处理。
- `.md` 里的双链 `[[ ]]`、标签不解析、不展示。
