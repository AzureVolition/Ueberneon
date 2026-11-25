# 上下文视图改成「一条 message 一块」，默认折叠只露一行

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「上下文我不希望是按轮展示，而是按和 llm 交互的 message 展示，每个默认折叠展示一小部分」

## 0. 一句话

**上下文不再"一轮一块 + 上一轮/下一轮"，而是把会话里每一条 message 平铺成一行：
默认收起、只露一行预览（谁说的 + 开头一小段 + 时间），点哪条展开哪条。**

## 1. 现状（逐条 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 上下文视图按**轮**分组：`chat_rounds(messages)` 产出 `TraceRound`，一次只显示一轮 | `apps/desktop/src/app/mod.rs:6360`（`chat_context_view`）、`:8425`（`chat_rounds`） |
| S2 | 轮次导航（`←` / `→` / 「第 N / M 轮」）靠 `ChatState.context_turn` + `pick_context_turn` | `apps/desktop/src/app/mod.rs:8166`、`:6400`–`:6450` |
| S3 | 一轮内的步骤由 `trace_timeline` 竖线时间线渲染，所有步骤同时展开 | `apps/desktop/src/app/mod.rs:8480` |
| S4 | `request` 行里存着"这次发给模型的完整 messages"，现在被 `steps_from_request` 摊成步骤 | `apps/desktop/src/app/mod.rs:8457` |
| S5 | `TraceStep` 只服务这条轮次视图（`System/History/Input/Thinking/Tool/Answer`） | `apps/desktop/src/app/mod.rs:8173` |
| S6 | 每条消息有 `created_at`，够撑"一条一行 + 时间" | `crates/storage/src/store.rs`（`ChatMessageRecord.created_at`） |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 展示单位 | **一条 message 一块**：`request` 行展开成它包含的每条 message（系统提示 / 历史 · 你 / 历史 · Agent / 输入），`assistant`、`tool`、`user` 行各一块 | 用户明确要"和 LLM 交互的 message"；`request` 行本来就是"这次发了哪些 message"，拆开才是逐条 |
| D2 | 默认状态 | 全部**收起**，只留一行：`标签 · 预览（≤60 字，单行）· HH:MM:SS` | 用户要求；一屏能扫过整条会话 |
| D3 | 谁可以展开 | 每行点标题展开该条的**全文**；展开状态存 `ChatState.context_open: HashSet<String>`（key = 消息 id 或 `{request_id}-m{ix}`） | 与对话里的过程块同一套手感，不落偏好 |
| D4 | 正文怎么渲染 | 回答正文走 Markdown（公式照旧）；思考 / 模型收到的输入 / 工具参数与返回**围栏成代码块**（`fenced_markdown`）；用户提问按 Markdown | 与上一轮刚定的规则一致：记录类内容原样，文章类内容排版 |
| D5 | 轮次导航 | **删掉** `←` / `→` / 「第 N / M 轮」，头部只留「共 N 条 · 点一行展开」+「回到对话」 | 平铺之后没有"当前轮"，留着就是死交互 |
| D6 | 随之删除的东西 | `chat_rounds` / `TraceRound` / `TraceStep` / `trace_timeline` / `trace_body_markdown` / `pick_context_turn` / `ChatState.context_turn` 及只服务它们的测试 | 全部变成孤儿；留着就是第二个真相源 |
| D7 | 长会话 | 不做虚拟化：默认收起时每条只有一行，量级可接受；真到几百条再说 | 与"先能用"一致，记进未做 |

## 3. 范围

**做**：

1. `ContextEntry { key, label, preview, body, with_math, at }` + `context_entries(messages) -> Vec<ContextEntry>`（纯函数）
2. `chat_context_view` 改成"头部 + 滚动列表"，每块一行标题 + 按需展开正文
3. `steps_from_request` 改成产出 `ContextEntry`（保留"哪条是本次输入"的判定）
4. 删掉 D6 列的东西；`fenced_markdown` 继续用
5. 测试：分组、预览单行截断、思考围栏、answer 才带公式、展开状态

**不做**：

- 上下文列表虚拟化
- 按 role 过滤 / 搜索上下文
- 「复制整条」按钮（现有 TextView 选中复制已经够）

## 4. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `feat(desktop): 上下文按 message 平铺，默认折叠露一行` | `ContextEntry` + `context_entries` + 新视图 + 删旧轮次视图 | 桌面测试 |
| 3 | `docs: 能力表与变更文档收尾` | `capabilities.md` | `capabilities_evidence` + `docs_hygiene` |

## 5. 涉及的文件

| 文件 | 改动 |
|---|---|
| `apps/desktop/src/app/mod.rs` | 新 `ContextEntry`/`context_entries`/`chat_context_view`；删轮次视图与 `chat_rounds` 家族；`ChatState.context_turn` → `context_open` |
| `docs/capabilities.md` | 「上下文视图」相关行 |

**无 migration、无新依赖。**

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 每次 `request` 都重复整段历史 → 条目变多 | 这是"模型到底收到了什么"的事实；默认收起时每条一行，且标题带 `请求 #k` 前缀，能看出重复来自哪次调用 |
| 删 `chat_rounds` 后若别处还在用 | 先 `rg` 确认；已知调用点只有 `chat_context_view` 与它自己的测试 |
| 展开状态 key 冲突 | `request` 内的 message 用 `{request_id}-m{ix}`，其余用消息 id，天然不撞 |
| 一屏几十行渲染成本 | 收起时每行只有 label + preview 两个文本，不建 `TextView`；展开才建 |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
cargo fmt -p ueberneon-desktop
cargo test -p ueberneon-desktop
cargo check -p ueberneon-desktop
```

新测试：

| 测试 | 断言（bug 形状下会红） |
|---|---|
| `context_entries_list_one_block_per_message` | `request(3 条 messages) / assistant(思考+工具) / tool / user / assistant` → 7 块，顺序与标签正确 |
| `context_entries_preview_is_one_short_line` | 长正文 → 预览 ≤ 60 字、不含换行 |
| `context_entries_fence_records_and_keep_answers_rich` | 思考/输入/工具块 body 以 ``` 开头且 `with_math = false`；回答块 `with_math = true` |

手动验证（用户）：`scripts/dev-desktop.sh` —— 上下文里每条 message 一行，点哪条展开哪条。

## 8. 需要你拍板的点

1. **`request` 要不要拆成它里面的每条 message**（D1 选"拆"）。拆了会看到同一段历史在每次请求里重复出现——这是事实，也可以只在展开时展示（收起时一行 `请求 #3 · 12 条消息`）。你更想要哪种？
   - 拆：一条 message 一行，重复出现；
   - 不拆：一次请求一行，展开后才是它内部的 message 列表。
2. 每行要不要显示时间（`HH:MM:SS`）。
