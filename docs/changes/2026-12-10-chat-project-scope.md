# 2026-12-10 · 对话绑定知识库项目：概念检索只在这个项目里

- 分支：`agent/chat-project-scope`
- 状态：**待确认**（用户：对话里需选择知识库项目，概念查询就在项目范围内进行）
- 上游：`docs/decisions/0012-project-as-directory.md`（项目即目录：D1/D2/D8）

## 0. 一句话

今天「对话用哪个项目」取的是**界面全局状态** `current_project`——
你在知识页切了项目，所有对话的概念检索就跟着换，而对话本身不记得自己属于谁。
这一票把项目绑到**会话**上：一个对话属于一个项目，概念检索、建概念、改概念都在它里面。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 会话记得自己的项目 | `agent_sessions.project_id` 有值；重开应用还是它 | `a_session_remembers_its_project` |
| 新对话必须选项目 | 草稿对话没选项目时不能发第一句（或默认落当前项目并显示出来） | `a_new_chat_needs_a_project` |
| 检索按会话项目走 | Agent 的 `SearchConcepts` / `ReadConcept` 用 `search_concepts_in_project` | `the_agent_searches_inside_the_session_project` |
| 预检索也按项目 | `build_context` 不再全库 `search_concepts` | `context_only_pulls_the_session_project` |
| 改别的项目的概念会被拒 | `EditConcept` 目标是别的项目 → 报错并说明去哪儿改 | `editing_outside_the_project_is_refused` |
| 切项目不重写历史 | 切换只影响后续消息，已有消息不重写 | `switching_project_keeps_history` |
| 老会话不炸 | `project_id` 为 NULL 的老会话仍能对话，头部标「未绑定项目」 | `a_legacy_session_without_project_still_works` |

## 2. 设计

- **迁移 `0022_agent_sessions_project.sql`**：
  ```sql
  ALTER TABLE agent_sessions ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE SET NULL;
  CREATE INDEX IF NOT EXISTS idx_agent_sessions_project ON agent_sessions(project_id);
  ```
  `ON DELETE SET NULL`：删项目只删登记（`0012` D6），对话不该跟着消失。
- **真相**：范围由 `agent_sessions.project_id` 决定。`RunInput.project_id`
  （`apps/desktop/src/app/agent_loop.rs:118-119`）改从会话读，不再用
  `self.current_project`（`apps/desktop/src/app/chat.rs:417-418`）。
- **界面**：
  - 新对话草稿：头部一行「项目：<当前项目>」可点开选择；不选就不许发第一句。
  - 已有会话：会话 `⋯` 菜单加「切换项目」，点了只改 `project_id`，历史消息不动。
  - 头部常显当前项目名（`chat_header_title` 旁），避免"我以为在问这本书所属的库"。
- **材料不受影响**：材料不挂项目（`0012` D8），`ListMaterials` / `ReadMaterial` 等照旧全局。
- **跨项目只读**：前置知识可以跨项目（`0012` D2），所以 `ReadConcept` 读到别项目的概念**允许**，
  但只在头信息里标注「（在项目 X）」，且不参与搜索命中。
- **老会话（NULL）**：行为 = 不加项目限制（跟今天一样）+ 头部标「未绑定项目」+
  菜单里给「绑定到当前项目」。不自动迁移，因为无法猜用户指的是哪个项目。

## 3. 范围 / 非目标

**范围内**：`migrations/0022_*`、`crates/storage/src/store.rs`（session 的 project 读写）、
`crates/domain`（若 `Session` 类型在此）、`crates/agent/src/chat.rs`（`build_context` 按项目）、
`crates/agent/src/tools/concept.rs`（范围限制）、`apps/desktop/src/app/{chat,chat_tabs}.rs`（选择与显示）、
`docs/capabilities.md` 一行、`docs/decisions/0012`（补「对话属于一个项目」）。

**非目标**：

- 材料挂项目（仍是 `0012` D8 的非目标）。
- 一个对话跨多个项目（要跨项目就开另一个对话）。
- 迁移时给老会话猜项目。
- 项目级权限 / 多人协作。

## 4. 现状核对（`path:line`，全部 `rg` 过）

- `agent_sessions` 只有 `material_id`，没有 `project_id`：`migrations/0004_agent_workspace.sql:9-16`。
- `RunInput.project_id` 的来源是界面全局：`apps/desktop/src/app/agent_loop.rs:118-119`
  ← `apps/desktop/src/app/chat.rs:417-418` 的 `self.current_project`。
- `current_project` 是 `WorkspaceView` 的一个字段（`apps/desktop/src/app/mod.rs:1078`），
  存在界面偏好里（`mod.rs:1367` 读、`mod.rs:1830` 写）。
- 知识页切项目只改这个全局字段：`apps/desktop/src/app/knowledge_actions.rs:128-131`。
- 只有 `CreateConcept` 用到项目：`crates/agent/src/tools/concept.rs:155-170`；
  `EditConcept` 的解析是全库的（`concept.rs:29-59`）。
- 预检索是全库概念：`crates/agent/src/chat.rs:189`（`knowledge.search_concepts`）。
- 项目内检索现成：`crates/knowledge/src/lib.rs:28`（`search_concepts_in_project`）→
  `crates/storage/src/store.rs:570`。
- 页面已按项目唯一：`migrations/0020_wiki_pages_per_project_path.sql:23-24`。

## 5. 计划步骤

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): 对话绑定项目` |
| 2 | `0021`+1 迁移 + session 项目读写 + 测试 | `schema(sessions): 会话属于一个项目` |
| 3 | `RunInput.project_id` 改由会话决定 | `feat(desktop): 对话的项目来自会话` |
| 4 | 新对话选项目 + 头部显示 + 菜单切换 | `feat(desktop): 对话里选项目` |
| 5 | `build_context` 按项目检索 | `feat(agent): 预检索收进会话项目` |
| 6 | 概念工具按项目收口（`EditConcept` 拒绝跨项目） | `feat(agent): 概念工具只在本项目内` |
| 7 | 文档：ADR 0012 补一条、capabilities 一行 | `docs: 对话属于一个项目` |

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 老会话 NULL 变成「能看到所有项目」 | 明确标「未绑定项目」，并给一键绑定；不静默选一个 |
| 用户在知识页切项目后，对话里的项目没变 → 困惑 | 对话头部常显项目名；切换只在菜单里显式做 |
| 概念在 A 项目、前置在 B 项目 | `ReadConcept` 允许只读跨项目，搜索不跨 |
| 删项目让对话失去项目 | `ON DELETE SET NULL` + 回到「未绑定」状态 |

回滚：`project_id` 列可留（NULL 即旧行为），撤掉读取与界面即可。

## 7. 待确认的小决定

1. **新对话不选项目能不能发第一句**：推荐「不能」——第一句就写库，之后补项目要回头改历史语义。
2. **切换项目是否清 `agent_seen` 基线**（那一票已归档：`docs/archive/2026-12-10-chat-sees-edits.md`）：推荐**不清**，
   基线按 (session, page) 存，切换项目后那些页面依然是「Agent 见过的」。
3. **头部显示位置**：与标题同一行右侧（推荐），不新开一行。

## 8. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-project-scope
cargo fmt --all
cargo check --workspace
cargo test  -p ueberneon-storage -p ueberneon-agent -p ueberneon-desktop
```

只能人眼看的：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-project-scope
scripts/dev-desktop.sh
```

建两个项目各写一条同名概念（`0012` 允许同名，路径按项目唯一）→ 对话 A 绑项目一、对话 B 绑项目二 →
分别问「我这个概念写了什么」，看两边回答是否各是各的；再在知识页切项目，看对话里的项目名有没有跟着乱跑。

## 9. 实际结果（实施后回写）

| commit | 内容 |
|---|---|
| `91e83f9` | `0022` 迁移 + `session_project` / `set_session_project` + 测试 |
| `be8ba98` | 对话绑定项目：检索、写概念、界面、发送守门 |

### 落地形状

- **`RunInput.project_id` 删掉**：`ask_with_provider` 每次现读 `store.session_project(session_id)`。
  留着这个字段就等于把「范围」拷进请求里，两处真相迟早不同步。
- **`chat::build_context` 多一个 `project_id: Option<&str>`**：有项目就
  `search_concepts_in_project`，没有就维持全局（老会话的行为）。
- **`EditConcept` 也进项目**：`resolve_concept` 先在本项目里认 id / 标题 / 别名；
  找不到再查全局，查到就报「「X」在项目「代数」里，不在这个对话的项目里」。
  两条测试：同名不许串项目、跨项目按 id 也改不动。
- **界面**：头部「项目：代数 / 未绑定」；会话菜单「绑定当前项目」；没绑项目
  **不许发**（问题留在输入框、不进入思考）。新对话草稿从知识页当前项目起步，
  第一次落库时把项目写进 `agent_sessions`。

### 一个被证伪的前提（写进文档，免得下次又按它设计）

变更文档 §1 原先写着「两个项目各写一条同名概念」——**做不到**：概念标题在库里
是**全局唯一**（`0009_unique_titles_and_hashes`），按项目唯一的只有页面路径。
所以「两个项目各有一条伽罗瓦群」这种场景不存在，跨项目的差异只能体现在**页面/路径**上。
测试改成「A 有伽罗瓦群、B 有基本群」，再验「在 B 的对话里按名字找 A 的概念会被拒」。

### 与计划的偏差

1. **不做「切换项目」的独立选择器**：会话菜单里的「绑定当前项目」就是切换入口，
   项目从知识页选——多的那个下拉框只会和知识页的当前项目打架。
2. **老会话（NULL）不自动绑**：保持全局检索 + 头部标「未绑定」+ 菜单里补绑。

### 验证

```
cargo test --workspace      752 passed / 0 failed
```

新增测试：`a_session_remembers_its_project`（含删项目只解绑）、
`editing_is_scoped_to_the_session_project`、`editing_a_concept_from_another_project_is_refused`、
`an_unbound_chat_refuses_to_send`。

**只能人眼看**：两个项目各开一个对话，看头部项目名、看两边问「我库里有什么概念」是否各答各的。

## 10. 用户拍回两条之后的改法（2026-12-10）

### ① 项目在对话里选，可以多选（原来的设计被推翻）

| 原来 | 现在 |
|---|---|
| `agent_sessions.project_id` 单值；项目从知识页的「当前项目」来 | `agent_session_projects` 联结表；对话头部「＋项目」多选，**知识页的当前项目只决定新建对话的默认值** |
| `session_project(session_id) -> Option<String>` | `session_projects(session_id) -> Vec<String>` / `set_session_projects(..)`（整体替换，先校验项目存在） |
| `build_context(.., project_id: Option<&str>)` | `build_context(.., project_ids: &[String])`：在所有选定项目里检索，按概念 id 去重 |
| `EditConcept` 单项目认人 | 在一整组项目里认人；别处的概念拒绝并说出它在哪个项目 |
| `CreateConcept` 沿用会话项目 | 新增 `project` 参数：只选一个可省，选多个必须指定（不猜） |

`0022` 已经在本机跑过，所以不重写它：`0023` 建联结表、搬旧值、删 `project_id` 列。

### ② 材料正文不进上下文（推翻 0005 §1 的「当前页/选区」）

- `build_context` 里注入「当前页整页正文」的整段删掉，`store` 参数也随之删掉。
- 读材料只有一条路：模型自己调 `SearchMaterial` / `ReadMaterial`。
- 用户亲手挑的引用（`chat_quotes`）仍在——那是人给的，不是检索。
- `docs/decisions/0005` 加了「补充（2026-12-10）」一节记这次收窄。

被改写的测试（行为变了，不是放宽）：`materials_never_enter_the_context`（替换
`context_puts_the_focused_page_first` / `selection_replaces_the_page_text`）、
`the_first_round_carries_no_material_hits` 的后半段；`apps/desktop/tests/phase3_import.rs`
的引用链改成用 wiki 概念当来源。

### 验证

```
cargo check --workspace      0 error
cargo test  --workspace      751 passed / 0 failed
```
