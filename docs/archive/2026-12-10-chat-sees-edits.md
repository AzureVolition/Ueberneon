# 2026-12-10 · 对话看得见「你改了什么」：同会话内的正文基线（已归档）

> **已被取代，不要按它实现。** 现行做法在
> `docs/changes/2026-12-10-reader-concept-pages.md`：
> 不做「Agent 已见版本」的基线快照，改成**一次性事件**——
> 只有「对话自己的阅读面板里改过概念」才记一行（`session_concept_edits`），
> 下一轮提问取走，变成一条带行号的 diff 清单；知识页与独立窗口的编辑一个字都不记。
>
> 取代的原因：基线快照要回答「什么时候算看过」，而读的路径有五条
> （`ReadConcept` / `EditConcept` / 预检索 / 人自己打开 / 外部编辑器改文件），
> 每条都要在同一条基线上对账，成本远大于收益；用户真正要的只是
> 「我刚在对话里改的东西，下一轮它得知道」。

- 分支：`agent/chat-sees-edits`（从未合并，文档归档）
- 原状态：待确认

## 0. 一句话

现在 Agent 只在你**发消息那一刻**按关键词捞概念正文（`crates/agent/src/chat.rs:198-215`），
它不知道「你刚才把第三节改了」。而库里**没有正文历史**——`save_page_body` 只把
`version` 加一（`crates/storage/src/store.rs:1517-1533`），旧正文没留。
这一票加一张只属于会话的「Agent 已见版本」表：Agent 读过或改过之后，你一旦再改，
下一条消息就把**你改后的正文**连同**Agent 最后一次看到的那版**一起送进上下文。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| Agent 读过就记基线 | `ReadConcept` 成功后 `agent_seen` 有该页全文 | `reading_records_what_the_agent_saw` |
| Agent 改过也记基线 | `EditConcept` 成功后基线 = 改后的正文 | `editing_updates_what_the_agent_saw` |
| 你改了才发 | 基线 = 当前正文 → 什么都不附 | `no_edit_no_extra_source` |
| 改动小给 diff | 差 ≤ 60 行 → 附 `diff` 摘要（复用 `ueberneon_knowledge::diff`） | `a_small_edit_arrives_as_a_diff` |
| 改动大给全文 | 差 > 60 行 → 附改后全文，标「这是他改后的全文」 | `a_large_edit_arrives_as_the_whole_body` |
| 不跨会话 | 另一个会话里读同一条概念，不共享基线、不串消息 | `another_session_does_not_see_the_edit` |
| 会话删了基线也删 | 删会话后 `agent_seen` 无残留 | `deleting_a_session_drops_its_baselines` |

## 2. 设计

**表**（迁移 `0022_agent_seen.sql`）

```sql
CREATE TABLE IF NOT EXISTS agent_seen (
    session_id TEXT NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    page_id    TEXT NOT NULL REFERENCES wiki_pages(id)  ON DELETE CASCADE,
    body       TEXT NOT NULL,
    at         TEXT NOT NULL,
    PRIMARY KEY (session_id, page_id)
);
```

**写**：`ReadConcept`、`EditConcept` 成功后各写一次（`INSERT ... ON CONFLICT DO UPDATE`）。
读也算「已见」——你可能在它读完就把那节改了，那正是它最需要知道的变化。

**发**：`ask_with_provider` 拼完常规 sources 之后（`apps/desktop/src/app/agent_loop.rs:155-171`），
对**本会话** `agent_seen` 里每一条与当前正文不同的页，生成一条
`ContextSource { kind: SourceKind::ConceptEdited, .. }`：

- 差异行数 ≤ 60：`snippet` = `diff::lines` 摘要（与 `concept.rs:67` 同一个工具）+「以上是你上次看到之后他改的」。
- 差异 > 60 行：`snippet` = 改后的完整正文（剥掉 frontmatter）+「这是他改后的全文，你上次看到的是旧版」。
- 只附**本次提问点到或上文出现过**的概念？不——用户的要求是「我改了你得知道」，
  所以**全部**附上，但按改动时间倒序、最多 3 条，超出只在末尾列「另外还有 N 个页面改过」。

**不发**：别的会话不共享（`session_id` 是主键的一部分）；跨对话需求没提，不做。

**不参与权限**：`agent_seen` 不提供写权限、不参与审批，只是上下文。

**`SourceKind`**：新增 `ConceptEdited`，`label()` 给「你改过的」，界面上与「Wiki」区分开
（`crates/agent/src/chat.rs:27-46`）。

## 3. 范围 / 非目标

**范围内**：`migrations/`（一张新表）、`crates/storage/src/store.rs`（`upsert_agent_seen` /
`agent_seen_of` / `clear_agent_seen`）、`crates/agent/src/chat.rs`（`SourceKind` + 拼装函数）、
`crates/agent/src/tools/concept.rs`（两个工具写基线）、
`apps/desktop/src/app/agent_loop.rs`（调用拼装）、`docs/capabilities.md` 一行。

**非目标**：

- 不做跨对话的改动通知。
- 不做「改动推送」（不主动给模型发消息，只在下一次提问时附上）。
- 不做正文版本历史（那是另一件事；本票只存「agent 已见」这一份）。
- 不动 `EditConcept` 的写语义与结构保护（在 `agent-read-concept`）。

## 4. 现状核对（`path:line`，全部 `rg` 过）

- 没有正文历史：`save_page_body` 只 `UPDATE wiki_pages SET version = version + 1`
  （`crates/storage/src/store.rs:1517-1533`）。
- 历史消息只带 `user` / `assistant`：`apps/desktop/src/app/agent_loop.rs:171-186`。
- 上下文拼装在 `chat::build_context`（`crates/agent/src/chat.rs:118-215`），
  概念正文按关键词注入（`:189-215`）。
- 请求组装 `build_chat_request`（`chat.rs:342-380`），sources 单独一条 message。
- `SourceKind` 只有四种：`WikiConcept` / `MaterialPage` / `LearnerState` / `LearningContext`
  （`chat.rs:27-46`）。
- 逐行 diff 已有：`ueberneon_knowledge::diff::lines`，`concept.rs:67` 在用。
- 会话删除会级联删消息：`DELETE FROM agent_messages`（`store.rs:5366` 起），
  新表沿用 `ON DELETE CASCADE`。

## 5. 计划步骤

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): 对话看得见编辑` |
| 2 | `0022` 迁移 + store 三个方法 + 测试 | `schema(agent_seen): agent 已见的正文` |
| 3 | `ReadConcept` / `EditConcept` 写基线 | `feat(agent): 读与改之后记下已见版本` |
| 4 | `SourceKind::ConceptEdited` + 拼装（diff / 全文） | `feat(agent): 把用户改后的正文送进上下文` |
| 5 | 接进 `ask_with_provider` + 测试 | `feat(desktop): 提问时附上被改过的概念` |
| 6 | 文档：capabilities 一行 | `docs: 对话看得见编辑` |

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 上下文被改动摘要灌爆 | 最多 3 条 + 其余只报数量；单条全文上限 4000 字符，超了退化成「改了 N 行，去知识页看」 |
| 基线过期（很久没说话） | 用 `at` 显示时间：「你在 2 小时前改过它」 |
| 模型把「用户改过的正文」当自己的主张 | source 标题写明「这是他改后的全文」，并且照旧套 UNTRUSTED 围栏（`chat.rs:342-356`） |
| 表随会话无限增长 | 每页一行，上限 = 会话内出现过的概念数；删会话级联清 |

回滚：`DROP TABLE` 一张表 + 撤掉三处调用，无数据含义变化。

## 7. 待确认的小决定

1. **附几条**：推荐最多 3 条（按改动时间倒序）。
2. **diff 与全文的门槛**：推荐 60 行。
3. **全文上限**：推荐 4000 字符，超了退化成「改了 N 行」。
4. **界面**：这一票不做可视化，只在模型的上下文里；用户看得见的效果是「Agent 知道我刚改了」。

## 8. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-sees-edits
cargo fmt -p ueberneon-storage -p ueberneon-agent -p ueberneon-desktop
cargo check --workspace
cargo test  -p ueberneon-storage -p ueberneon-agent -p ueberneon-desktop
```

只能人眼看的：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-sees-edits
scripts/dev-desktop.sh
```

对话里让 Agent 读一条概念 → 去知识页把那节的例子改掉 → 回到对话问「刚才那个例子对不对」，
看它有没有引用你**改后**的文字，而不是它上一次看到的旧版。
