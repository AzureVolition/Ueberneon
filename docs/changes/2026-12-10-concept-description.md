# 2026-12-10 · 概念摘要（description）随正文归 Markdown

- 分支：`agent/concept-description`
- 状态：**待确认**
- 上游：`docs/decisions/0012-project-as-directory.md`（三种权威的分界）、`AGENTS.md §2.2`

## 0. 一句话

概念现在有一列 `description`，但**全库都是 `NULL`**（建概念时写死 `None`），
所以「按描述搜」对 Agent 和人建的概念从来没生效过。这一票把摘要变成**正文的一部分**
——写进 `.md` 的 frontmatter，由它当权威，SQLite 那列降为派生索引，
于是搜索、对话上下文、列表摘要都用同一个来源。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 摘要落在 md 里 | 保存后 `.md` 的 frontmatter 有 `description:` 键，值就是人/Agent 写的那句 | `saving_writes_the_description_into_frontmatter` |
| md 是权威 | 手改 frontmatter 的 `description` → 对账后 SQLite 那列跟着变 | `scan_reads_the_description_back_into_sqlite` |
| 摘要在搜索里生效 | `search_concepts("群")` 命中「标题不含群但描述含群」的概念 | `searching_hits_the_description` |
| 空摘要不编造 | 不填就是空，界面与工具都显示「没有摘要」，不拿正文首段冒充 | `an_empty_description_stays_empty` |
| 存量回填只进库 | 老概念（md 无该键、库为空）对账后库里有了取自正文首段的摘要，**md 不被改写** | `backfill_never_rewrites_the_markdown` |
| 摘要不进渲染 | 阅读页/预览里看不到 frontmatter | 现有 `rendered_page_never_contains_its_frontmatter`（`apps/desktop/src/app/ui_tests.rs:4444`） |

## 2. 设计

- **存储**：`.md` frontmatter 多一个键：
  ```
  ---
  id: c-3f2a
  title: 伽罗瓦群
  description: 一个域扩张的自同构群，衡量该扩张「有多对称」
  ---
  ```
- **权威**：frontmatter 的 `description` 为权威，`concepts.description` 为派生索引。
  `crates/storage/src/markdown.rs:1-6` 现在写的是「元数据以 SQLite 为权威，frontmatter 只是镜像」，
  这条要改成「正文与摘要归 md，结构（id / 路径 / 状态 / 关系）归 SQLite」——ADR 0012 补一段。
- **写路径唯一**：`save_page_body` 现在是 `frontmatter(id,title) + body`
  （`crates/storage/src/store.rs:1517-1520`），改成接受摘要一并写出；
  文件写成功后同一条路径 UPDATE `concepts.description`。两处写不能分叉。
- **读路径**：`scan_project` 已经解析 frontmatter 的 `title` / `id`（`store.rs:1366-1380`），
  加一行解析 `description` 回填即可；watcher 对账走的就是它，外部编辑器改了也会同步。
- **存量回填**：md 里没有这个键、库里也为空时，取正文**第一个非标题段落**、截 120 字符，
  **只写库，不回写 md**——不替用户改文件。
- **界面**：知识页正文上方加一行「摘要」单行输入，与正文一起保存；新建概念对话框加一个可选摘要。
- **Agent**：`CreateConcept` 增加可选 `description`；`EditConcept` 也加可选 `description`
  （缺省 = 不改摘要）。不加这个参数的话，Agent 建的概念永远是空摘要。
- **搜索**：`search_concepts` 已经在 LIKE `description`（`store.rs:598-614`），本票落地后自动生效，
  SQL 一行不改。

## 3. 范围 / 非目标

**范围内**：`crates/storage/src/store.rs`（`save_page_body` 签名、`scan_project` 解析、回填）、
`crates/knowledge/src/lib.rs`（`save_page_content` 透传摘要）、
`crates/domain`（无字段变化）、`crates/agent/src/tools/concept.rs`（两个工具加参数）、
`apps/desktop/src/app/knowledge.rs`（摘要输入行）、`docs/decisions/0012`（权威分界补一句）、
`docs/capabilities.md` 一行。

**非目标**：

- **不搜正文**（另记缺口）。摘要只是让「搜得到」多一点面，不改变检索能力的本质。
- 不做摘要自动生成（不调模型写摘要）。
- 不加迁移：`concepts.description` 列本来就存在（`migrations/0001_init.sql:11` 一带），
  `0021` 只删了 `domain`。
- 不动 `build_context` 的「正文优先于摘要」顺序（`crates/agent/src/chat.rs:198-215`）。

## 4. 现状核对（`path:line`，全部 `rg` 过）

- 列在：`concepts.description`（`migrations/0001_init.sql`）；领域字段 `Concept.description`
  （`crates/domain/src/lib.rs:56`）。
- **没人写**：`create_concept_in` 传死 `None`（`crates/knowledge/src/lib.rs:353`）；
  界面新建对话框没有摘要字段（`apps/desktop/src/app/knowledge.rs:240-270` 的创建分支）；
  Agent 的 `CreateConceptParams` 只有 `title` / `body`（`crates/agent/src/tools/concept.rs:103-110`）。
- frontmatter 只写 id 与 title：`crates/storage/src/store.rs:1517-1520`。
- 对账已能读回 frontmatter 的 title / id：`store.rs:1366-1380`（`scan_project`）。
- 搜索已经 LIKE 描述列：`store.rs:598-614`。
- 对话上下文「正文优先，摘要兜底」：`crates/agent/src/chat.rs:198-215`。

## 5. 计划步骤

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): 概念摘要归 md` |
| 2 | `save_page_body` 写/读摘要 + 测试（含「md 是权威」） | `feat(storage): 摘要写进 frontmatter` |
| 3 | `scan_project` 解析摘要 + 存量回填（只进库） | `feat(storage): 摘要对账与回填` |
| 4 | `save_page_content` 透传摘要 | `feat(knowledge): 保存带摘要` |
| 5 | 知识页摘要输入行 + 新建对话框字段 | `feat(desktop): 概念的摘要输入` |
| 6 | `CreateConcept` / `EditConcept` 的 `description?` | `feat(agent): 建与改概念时带摘要` |
| 7 | 文档：ADR 0012 权威分界、capabilities 一行 | `docs: 摘要是正文的一部分` |

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 两处写（md 与 SQL）不同步 | 只有一条写路径 `save_page_body`；写盘成功后才 UPDATE 库 |
| 外部编辑器删掉摘要键 | 对账把它当作「空摘要」，不猜、不回填（回填只做一次性的存量场景） |
| frontmatter 被渲染进正文 | 已有测试守着（`ui_tests.rs:4444`） |
| 改 `save_page_body` 签名波及多处 | 一次改完，`cargo check --workspace` 兜住 |

回滚：摘要在 md 里，回滚只影响解析侧；`.md` 里多出的键对旧代码无影响（`split_frontmatter` 忽略未知键）。

## 7. 待确认的小决定

1. **摘要长度上限**：建议 200 字符（超出报错，不做截断）。
2. **回填阈值**：正文首段不足 20 字符就不填（「定义：」这种半句没有摘要价值）。
3. **`EditConcept` 的 `description` 缺省语义**：不传 = **不改**（不是清空）。

## 8. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/concept-description
cargo fmt -p ueberneon-storage -p ueberneon-knowledge -p ueberneon-agent -p ueberneon-desktop
cargo check --workspace
cargo test  -p ueberneon-storage -p ueberneon-knowledge -p ueberneon-agent -p ueberneon-desktop
```

只能人眼看的：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/concept-description
scripts/dev-desktop.sh
```

打开一个概念 → 填摘要 → 保存 → 用 `cat 概念/xxx.md` 看 frontmatter 里有没有那一行；
再用搜索框输摘要里的词，看能不能命中。

## 8. 实际结果（实施后回写）

| commit | 内容 |
|---|---|
| `e91a2e2` | `feat(storage)`：`save_page_body(page, body, description)`、`page_description`、`sync_concept_description`（对账 / 一次性回填）、watcher 读回 frontmatter 摘要 |
| `e2903e4` | `feat`：knowledge 透传摘要、知识页「摘要」一行、`CreateConcept`/`EditConcept` 的 `description?`、`ReadConcept` 头信息显示摘要 |

### 落地形状

- frontmatter 多一行 `description:`，**md 是权威**；`concepts.description` 是派生索引，
  保存与对账两条路都会同步。
- 无改动判定改成「正文 + 摘要都没变」→ 不写、不升版本。**顺带修掉一个坑**：
  原先无改动时返回调用方手里的 `page.version`（可能是旧快照），现在回库里查。
- 回填只进库、不改文件；md 里删掉摘要不会清空库里已有的（外部编辑≠要求清空）。
- 界面：知识页正文上方一行「摘要」，清空 = 去掉这个键。
- `EditConcept` 的 `description` 缺省 = 不改（不是清空）。

### 与计划的偏差

1. **`save_page_content` 的签名变了**（多一个 `Option<&str>`），计划里没写这么细；
   好处是「不改摘要」这件事在 API 上说清楚了，坏处是动了 trait 与 4 处调用。
2. **回填阈值仍是 20 字符**：测试里那句摘要 19 个汉字被跳过，改成更长的句子；
   想放宽就调 `derive_description` 一个数。

### 验证

```
cargo check --workspace      0 error
cargo test  --workspace      760 passed / 0 failed
```

**只能人眼看**：知识页填摘要 → `cat 概念/xxx.md` 看 frontmatter；用摘要里的词搜一次。

## 9. 顺带改：新建概念 / 新建分组都只要名字（2026-12-10）

用户：「无论新增概念还是分组都不需要地址了，输入名字就好，地址由选择的父分组决定」。

| 原来 | 现在 |
|---|---|
| 新建概念对话框要填「位置（项目内相对目录）」 | 只填名称；落点 = 左栏选中的分组，对话框里只显示「会落在 `<项目根>/<分组>/<名称>.md`」 |
| 新建分组对话框要填「分组路径」 | 只填名称；父分组 = 左栏选中的分组，显示「会建在「math」下面」 |
| `concept_path` 这个输入框兼做两者的地址 | 只剩「改地址」（移动概念）还在用它——那一件确实要地址 |

测试跟着改：新增 `create_group_via_dialog(view, window, cx, parent, name)` 辅助，
所有建分组的用例都改成「先选父分组、再填名字」；建概念同样先 `select_group` 再填名称。
`creating_a_group_lists_it_even_when_empty` 改成两层对话框建出 `math/algebra`。

## 10. 改摘要 = 一次改动：退回「修改中」＋提示保存（2026-12-10）

用户：「更了摘要是不是也要变成修改中啊,得提示用户保存」。是。

**为什么算改动**：摘要写在同一份 `.md` 的 frontmatter 里，它是概念的一部分。
「已保存」的意思是「这就是我确认过的那句话」（`docs/decisions/0009`），
改了两个字段中的任何一个，这句话就不再是原来那句。

**怎么实现（三处，各管一件事）**

1. **退回修改中**：`save_page` 里，保存**真的写盘了**（返回的版本号 ≠ 行上的版本号）
   且这一行原来是 `saved` → `set_concept_status(Editing)`，并把行里的状态改掉
   （徽标立刻变）。状态栏顺带说明：「已保存 v3（摘要或正文改过，已退回「修改中」）」。
   Agent 侧 `EditConcept` 早就是这个规矩，人自己改字同理。
2. **提示保存**：`page_dirty(cx)` = 正文脏过 **或** 摘要 ≠ 载入时的值。
   头部「未保存」与保存按钮都看它（`apps/desktop/src/app/pages/knowledge.rs:78-95`）。
3. **为什么不能只靠事件**：`InputState::set_value` **不发** `InputEvent::Change`
   （gpui-component `input/search.rs:148` 自己写了这句）。所以除了订阅事件
   （打字时立刻生效），还要比一次值——否则「程序里设的值」不会让保存按钮出现，
   测试也就测不到。

**草稿也带摘要**（用户 2026-12-10：「这样行为一致，代码干净些」）：
`SwapDraft` 扩成 `{ base_mtime_ms, body, description }`，摘要写进草稿的 frontmatter。
只保正文的话，崩溃恢复出来是「正文新的、摘要旧的」半新半旧文档。
旧草稿没有这个键 → 读回来 `None`，兼容。
顺带修掉一个同源的空洞：发现草稿的条件原先只比正文，只改摘要的草稿会被静默忽略。

测试：`typing_a_description_marks_the_page_unsaved`、
`changing_the_description_drops_a_saved_concept_to_editing`。

## 11. 「保存」有两个意思，界面把它们分开了（2026-12-10）

用户：「改了保存还是修改中」。这不是 bug，是**两个动作共用一个词**：

| 动作 | 在哪 | 做了什么 |
|---|---|---|
| **保存** | 正文页头部 | 写盘（md + 版本号）；**不改状态** |
| **定稿** | 行菜单，或徽标旁边的「定稿」 | 状态 `修改中` → `已保存`；**不写盘** |

「已保存」的含义是「这就是人确认过的那句话」（`docs/decisions/0009`），
所以写盘不该顺带定稿；但把定稿藏在行菜单里也不好找。

改动：`修改中` 徽标右边加一个 `定稿` 按钮（`concept-finalize`），
行菜单那一项从「保存」改名「定稿（标为已保存）」。

测试：`saving_the_text_keeps_the_concept_editing_until_finalized`。

## 12. 保存与定稿合成一个动作（2026-12-10）

用户：「这两个动作应该变成一个」。

- `save_page` 一次做完：写盘（md + 版本号）→ 若状态是 `修改中` 则 `mark_concept_saved`。
  **没改动时点保存也定稿**（Agent 写过的概念，人确认一次即可）。
- 删掉独立的「定稿」入口：徽标旁的按钮、行菜单里那一项都去掉；
  行菜单改成同一个动作「保存（写盘并定稿）」，作用在被点的那一行。
- `promote_concept_at` 随之删除（它只剩测试在调）。
- 状态栏四种组合都说清楚：改了并定稿 / 只写盘 / 没改动但定稿 / 都没发生。

行为契约跟着改（不是放宽）：
- `saving_writes_the_text_and_finalizes_in_one_action`（替换「写盘 ≠ 定稿」那条）
- `saving_a_description_change_keeps_it_saved`（替换「改摘要退回修改中」那条）
- `a_concept_is_saved_without_evidence`：没有依据也能保存 → 现在走同一条保存路径
- 行目标那条保留：`open_row_menu(1)` 之后保存，只作用于第 1 行

`docs/decisions/0009` 加了「补充（2026-12-10）」一节：人这一侧合成一个动作；
Agent 仍然不能定稿。

## 13. 列表里补一个「未保存」（2026-12-10）

用户：「列表中的修改中状态展示是没了吗,我改了文字没有变化」。

两件事被混在一起了：

| 界面上的东西 | 说的是什么 | 什么时候变 |
|---|---|---|
| 行里的**修改中**徽标 | **状态**：这句话是不是人确认过的 | 只在「保存」时变（保存 = 写盘 + 定稿） |
| 行里的**未保存**（新加） | **手里这段字还没写盘** | 打字立刻出现，保存 / 丢弃后消失 |

改字本身不改状态，所以打半天字列表里「一模一样」——这不是 bug，缺的是第二个标记。
现在行里多一个暖色「未保存」标签：它在 `knowledge_drafts` 里有草稿、或这一页
`page_dirty` 时出现。

顺带把 `page_dirty` 从「只看 `dirty` 标志」改成**比载入时的值**（`page_body_loaded` /
`page_description_loaded`）：`InputState::set_value` 不发 `InputEvent::Change`，
只靠事件标志会漏（这次就是它在测试里漏掉了）。

测试：`the_row_shows_unsaved_while_the_text_is_only_in_memory`。
