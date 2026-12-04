# Agent 写概念：两个工具、看得到改动、概念永不悄悄定稿

- 分支：`agent/ui-refactor`
- 日期：2026-12-04
- 状态：**已确认，实施中**（用户：Agent 可以写，写完是修改中；要提供和原来的变化；
  已保存的也可以改，改完变成修改中）
- 上游：`docs/decisions/0009-knowledge-grows-in-conversation.md`

## 0. 一句话

补上"知识在对话里生长"的后半截：Agent 能建、能改概念，但**任何一次写都落在
「修改中」**，并且把改动以 diff 的形式带回对话。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| Agent 能建概念 | 对话里说"记下这个概念"，库里出现一条 `editing` 概念 + 它的 md 页面 | `create_concept_from_the_conversation` |
| Agent 能改概念 | 改完正文变了，状态是 `editing` | `editing_a_saved_concept_drops_it_back_to_editing` |
| 改已保存的会退回修改中 | `saved` → 改 → `editing`，不是拒绝 | 同上 |
| 改动看得见 | 工具返回里带增删行数与逐行 diff 摘要 | `the_tool_result_carries_the_diff` |
| 不能悄悄定稿 | 两个工具都不写 `saved` | `no_tool_writes_the_saved_status` |

## 2. 工具

| 工具 | 入参 | 行为 |
|---|---|---|
| `CreateConcept` | `title`、`body`、`domain?` | 建概念（`editing`）+ 建页面写 `body`；同名已存在则报错并给出现有 id |
| `EditConcept` | `concept_id` 或 `title`、`body` | 写页面正文；若概念是 `saved`，先退回 `editing`；返回 diff |

两个工具都**只写 `editing`**。工具结果里带：

```
已更新「Galois 群」（状态：修改中）
+3 −1 行
--- / +++ 摘要...
```

## 3. 范围 / 非目标

**范围内**：`crates/domain`（删 `RelationStatus`）、`crates/storage`（关系 API 收口、
术语）、`crates/agent`（两个新工具）、`apps/desktop/src/app/agent_loop.rs`（注册）、
`AGENTS.md §2.1`、`docs/capabilities.md`。

**非目标**：

- 不做"对话里内联展示 md 编辑器"，改动以 diff 文本呈现，正文在知识页里看。
- 不做概念删除工具（删是不可逆动作，先只给人做）。
- 不动学习计划。

## 4. 兼容与术语

1. **`RelationStatus` 删掉**：界面早就不处理它了（关系审核已删），关系一律是图里的事实。
   `knowledge_relations.status` 这一列留在库里（迁移只追加），代码不再读也不再写，
   由数据库默认值 `accepted` 兜底。
2. **术语残留清理**：`CandidateCreated` → `SnippetCreated` 之类的展示词改成
   "材料片段"；serde 值保留旧字符串，旧库能读回来。
3. **最近的会话列表保留**：计划里"删掉左栏会话列表"那条作废——删了就没有
   "回到上个月那个对话"的路。

## 5. 步骤

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): Agent 写概念` |
| 2 | 删 `RelationStatus`：domain / storage / knowledge | `refactor: 关系不再有状态` |
| 3 | 术语残留：`CandidateCreated` / 「候选材料」 | `refactor(domain): 术语去候选` |
| 4 | `CreateConcept` / `EditConcept` 两个工具 + diff | `feat(agent): 能写概念的两个工具` |
| 5 | 注册进对话 + 测试清单跟着改 | `feat(desktop): 对话里注册写概念工具` |
| 6 | 文档：`AGENTS.md §2.1`、capabilities 行 | `docs: Agent 写概念的边界` |

## 6. 风险

| 风险 | 处理 |
|---|---|
| Agent 写坏一条已保存的概念 | 改完退回 `editing`，`saved` 必须人再点一次；md 历史在页面版本里 |
| 两个工具绕过 `KnowledgeService` | 工具只调服务层方法，不直接写 store |
| diff 太长淹掉对话 | 结果里只给「+N −M 行」与前 20 行，其余提示去知识页看 |
| 同名建重复概念 | `CreateConcept` 先查同名，命中就报错并返回 id，让模型改用 `EditConcept` |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-refactor
cargo fmt --all && cargo check --workspace && cargo test --workspace
```

## 8. 进度（实现后回写）

| commit | 内容 |
|---|---|
| `0ee8156` | 术语去候选 |
| `f0b5ac5` | 关系不再有状态 |
| `6a20009` | 两个写概念的工具 |
| `fd60a64` | AGENTS §2.1 的权限表 |

### 与计划的偏差

1. **`CreateConcept` 先建模板页再写正文**：这样页面版本历史里能看到"从模板开始"，
   而不是凭空一版。多一次写入，换来可追溯。
2. **diff 摘要只回前 20 行变化**，超出部分提示去知识页。计划里没定数量。
3. **`ProposalCreated` 这个历史事件值没改名**：它已经是纯历史值，改名不带来任何
   真实的清晰度，只在 `from_str_lossy` 里保留兼容。
4. **工具注册在 `ask_with_provider` 与 `tool_names` 两处**：后者是给测试与调用方看的
   清单，两处必须同步，测试断言七个工具名。

### 验证

- `cargo test --workspace`：629 passed / 0 failed
- `cargo check --workspace`：零 warning
- 新增 5 条工具测试（建 / 重名 / 改已保存退回 / 没变化 / 不写 saved）
