# 2026-12-10 · Agent 读知识：SearchConcepts + ReadConcept（含按标题分页）

- 分支：`agent/agent-read-concept`
- 状态：**待确认**（用户：加一个读；过长让 agent 按标题分节读或按块读）
- 上游：`docs/wayfinder/tickets/WE-C-chat.md`（C 票剩下的三件之一：读知识的工具集）
- 前置：`agent/chat-project-scope`（会话绑定项目，本票所有检索都在会话的项目内）

## 0. 一句话

Agent 现在能**写**概念（`CreateConcept` / `EditConcept`），但**读不到**知识库：
要改一条概念，它只能靠 `EditConcept` 里的标题反查，拿不到正文也就没法「先读再改」。
这一票补上读的一侧，并且让长正文可以**按标题分节、按块分段**地读——
同时给 `EditConcept` 加一道结构保护，避免「只读了一节就整篇替换」把其余节删掉。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 只读工具在会话项目内检索 | 传的 `project_id` 是会话绑定的项目；查不到别的项目 | `searching_is_scoped_to_the_project` |
| 能按关键词搜概念 | 关键词 → 命中清单（标题 / 状态 / 地址 / id）；空关键词 = 列全部 | `searching_concepts_returns_the_hits` |
| 短正文一次读完 | ≤ 4000 字符直接给全文 + 头信息 | `reading_a_short_concept_returns_the_whole_body` |
| 长正文给目录 | > 4000 字符不给全文，给目录（标题 + 该节字符数）+ 第一节 | `reading_a_long_concept_returns_an_outline_first` |
| 按标题取一节 | `section` = 标题文本或序号 → 只返回那一节 | `reading_one_section_returns_only_that_section` |
| 单节过长再分块 | 一节 > 4000 字符 → 返回 `第 1/3 块`，`part` 取下一块 | `a_long_section_is_split_into_parts` |
| id / 标题 / 别名三级解析 | 与 `EditConcept` 共用 `resolve_concept`，不会「读得到改不到」 | 复用 `concept.rs:29-59` 现有测试 |
| 读不存在的概念会指路 | 「知识库里没有『X』，要新建用 CreateConcept」，不编内容 | `reading_a_missing_concept_points_at_create` |
| 歧义不猜 | 标题对上多条时返回全部 id 让人/模型选 | `an_ambiguous_title_lists_the_candidates` |
| 只读工具不弹审批 | 两个工具 `read_only() == true` | `the_read_tools_do_not_need_approval` |
| 整篇替换不许删未读节 | 提交正文缺了原有标题 → 报错列出缺的标题 | `editing_refuses_to_drop_a_heading` |

## 2. 工具

| 工具 | 入参 | 返回 |
|---|---|---|
| `SearchConcepts` | `query`（空 = 列全部） | `命中 N 条` + 每行 `标题（id，状态）— 地址`；0 条给「换同义词 / 换更短的词」 |
| `ReadConcept` | `concept`、`section?`、`part?` | 见下 |
| `EditConcept`（改造） | `concept`、`body`、`allow_removing_headings?` | 原 diff 摘要 + 结构保护 |

**`ReadConcept` 的三种返回**

1. 正文 ≤ `SECTION_LIMIT`（4000 字符）→ 头信息 + 全文。
2. 正文 > 4000 字符且**有标题** → 目录 + 第一节：
   ```
   「伽罗瓦群」（id: c-3f2a，状态：修改中，共 6 节 / 18300 字符）
   地址：概念/galois-group.md　依据：2 处　前置：3 条
   1. [H1] 伽罗瓦群 — 900 字符
   2. [H2] 定义 — 1240 字符
   3. [H2] 例子（3）— 2100 字符 ← 第 3 节超过 4000 字符，需要 part 再切
   ...
   ---
   <第一节正文>
   ```
3. 正文 > 4000 字符且**没有标题** → 按 4000 字符切块，返回 `第 1/N 块`，`part` 取下一块。

`section` 接受标题文本（精确或前缀）或序号；`part` 从 1 开始。两者一起给时先定位节再切块。

**`EditConcept` 的结构保护**：`EditConcept` 仍是整篇替换（`concept.rs:268-290`）。
保存前把原正文的一级/二级标题集合与提交正文比对，提交里少了任何一个 → 拒绝并列出缺的标题；
确实要删节就显式传 `allow_removing_headings: true`。理由：分页读让「没读到的节」变成真实风险，
而整篇替换会把它静默抹掉。

## 3. 范围 / 非目标

**范围内**：`crates/agent/src/tools/concept.rs`（两个新工具 + `EditConcept` 保护 + 标题解析）、
`crates/agent/src/tools/mod.rs`、`apps/desktop/src/app/agent_loop.rs`（注册 + 工具清单 9 → 11）、
`docs/capabilities.md` 一行、`docs/wayfinder/tickets/WE-C-chat.md` 进度。

**非目标**：

- **不搜正文**：`search_concepts` 仍只 LIKE `title` / `description` / `aliases`
  （`crates/storage/src/store.rs:598-614`）。正文搜索另记缺口（`docs/capabilities.md`）。
- 不给模型做「分页阅读器」：分页只解决长文取用，不做 UI。
- 不动写语义的其余部分：仍然整篇替换、仍然落「修改中」、仍然 `Decision::Allow`。
- 不加删除 / 改名 / 归档工具。
- 不删 `AgentTools`：那件事单独一个 `refactor(agent)` commit，不夹在本票里。

## 4. 现状核对（`path:line`，全部 `rg` 过）

- 对话注册 9 个工具，读的全是**材料**：`apps/desktop/src/app/agent_loop.rs:188-207`；
  清单测试 `agent_loop.rs:376-391` 把这 9 个名字钉死。
- 写概念两个工具：`crates/agent/src/tools/concept.rs:215-232`（`CreateConcept`）、
  `concept.rs:321-338`（`EditConcept`）；`EditConcept` 的执行体在 `concept.rs:268-290`。
- 概念解析只有「id / 精确标题 / 别名」，无模糊：`concept.rs:29-59`。
- 概念正文取第一页，没有分节概念：`concept.rs:50-56`。
- 服务层已有读能力：`search_concepts`（`crates/knowledge/src/lib.rs:36`）、
  `search_concepts_in_project`（`lib.rs:28`，实现 `:213`，SQL 在 `store.rs:570`）、
  `get_concept`（`:34`）、`pages_for_concept`（`:125`，实现 `:437`）、
  `get_page_content`（`:126`，实现 `:441`）、`concept_evidence`（`:76`，实现 `:303`）、
  `get_prerequisites`（`:39`，实现 `:233`）。
- 现在 `CreateConcept` 已经会用会话项目落盘：`concept.rs:155-170`。
- `crates/agent/src/lib.rs:25-55` 的 `AgentTools` 无任何调用点（`rg AgentTools` 只命中定义）。

## 5. 计划步骤

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): Agent 读知识` |
| 2 | 标题解析（`headings` / `section_of` / `sections_of`）+ 测试 | `feat(agent): 概念正文的标题分节` |
| 3 | `SearchConcepts`（项目内）+ 测试 | `feat(agent): SearchConcepts` |
| 4 | `ReadConcept`（目录 / 按节 / 按块）+ 测试 | `feat(agent): ReadConcept` |
| 5 | `EditConcept` 结构保护 + 测试 | `feat(agent): 整篇替换不许删标题` |
| 6 | 注册 + 工具清单测试（9 → 11） | `feat(desktop): 对话里注册读知识工具` |
| 7 | 文档：`capabilities.md` 一行、WE-C 进度 | `docs: 读知识工具` |

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 模型只读一节就整篇替换 → 删节 | §2 的结构保护（缺标题即拒绝），并有测试 |
| 目录里的字符数与实际不符 | 目录由同一份解析结果生成，不另算一遍 |
| 分页让模型多跑几轮 | 短正文（≤4000）不分页，绝大多数概念仍是一次读完 |
| 与 `EditConcept` 的解析不一致 | 共用 `resolve_concept` |
| 读工具变成写路径 | 两个新工具 `read_only() == true` + 审批测试 |

回滚：撤掉注册即回到 9 个工具；无迁移、无数据变更。

## 7. 已定 / 待定

**已定（用户）**：两个工具都做；搜索只到标题/描述/别名；分页只在工具侧；
project 范围以会话绑定的项目为准（依赖 `chat-project-scope`）；工具不截断全文，靠分节分块。

**剩余小决定（我按下列默认值走，没人反对就照此实现）**：

1. `SECTION_LIMIT = 4000` 字符，`part` 切块同样 4000。
2. 目录只列 **H1/H2/H3**；更深层标题留在节内正文里，不单独成节。
3. `section` 同时接受序号与标题文本（前缀匹配，多条命中则报歧义）。
4. 结构保护只比对 **H1/H2** 标题，不比对深层标题（太细会天天误报）。

## 8. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/agent-read-concept
cargo fmt -p ueberneon-agent -p ueberneon-desktop
cargo check -p ueberneon-agent -p ueberneon-desktop
cargo test  -p ueberneon-agent -p ueberneon-desktop
```

只能人眼看的（交付时请你跑）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/agent-read-concept
scripts/dev-desktop.sh
```

问一句「知识库里关于伽罗瓦群写了什么」，看它是否先 `SearchConcepts` 再 `ReadConcept`；
拿一篇三千字以上的长概念，看它是先拿目录再按节读，而不是一口气把整篇倒出来。

## 9. 实际结果（实施后回写）

一个 `feat(agent)` commit 落完：两个读工具 + `EditConcept` 的结构保护 + 工具清单。

| 位置 | 改动 |
|---|---|
| `crates/agent/src/tools/concept.rs` | `sections()` / `parse_heading()` / `outline()` / `cut_part()`；`SearchConcepts`、`ReadConcept`；`EditConcept` 的 `allow_removing_headings` |
| `crates/agent/src/chat.rs` | 系统提示第 1 条改成「材料正文一律不在上下文里」，与 2026-12-10 的收窄对齐 |
| `apps/desktop/src/app/agent_loop.rs` | 工具清单 9 → 11（`ReadConcept` / `SearchConcepts`） |

### 分工

- ≤4000 字符 → 全文。
- 更长且**有标题** → 目录（H1–H3，带每节字数）+ 第一节；`section` 取某一节（标题或序号）。
- 单节 >4000 字符 → `第 k/N 块`，`part` 取下一块。
- 更长且**没标题** → 整篇按 4000 字符切块。
- 目录只列到 H3；更深的标题留在节内正文里。

### 与计划的偏差

1. **`EditConcept` 的结构保护只比对 H1/H2**（计划里写 H1/H2，落地一致）。
2. **`SearchConcepts` 一次最多列 30 条**，其余只报总数（计划里没定）。
3. **`ReadConcept` 的 `section` 同时接受序号与标题**（计划里两种都提了，实现都收）。

### 验证

```
cargo check --workspace      0 error
cargo test  --workspace      756 passed / 0 failed
```
