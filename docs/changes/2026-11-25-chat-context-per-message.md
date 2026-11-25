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
| D1 | 展示单位 | **一条 message 一块，直接读库里真实的 message 行**：`user` / `assistant` / `tool`（旧的 `input` 行也当一条）。**`request` 行不进列表** | 用户 2026-11-25 追加：「用数据库的内容，要的是 message 记录，而不是每次的 request」。`request` 是"这次请求发了什么"的日志，每次都带整段历史，列出来就是重复 |
| D2 | 默认状态 | 全部**收起**，只留一行：`标签 · 预览（≤60 字，单行）· HH:MM:SS` | 用户要求；一屏能扫过整条会话 |
| D3 | 谁可以展开 | 每行点标题展开该条的**全文**；展开状态存 `ChatState.context_open: HashSet<String>`（key = 消息 id 或 `{request_id}-m{ix}`） | 与对话里的过程块同一套手感，不落偏好 |
| D4 | 正文怎么渲染 | 回答正文走 Markdown（公式照旧）；思考 / 模型收到的输入 / 工具参数与返回**围栏成代码块**（`fenced_markdown`）；用户提问按 Markdown | 与上一轮刚定的规则一致：记录类内容原样，文章类内容排版 |
| D5 | 轮次导航 | **删掉** `←` / `→` / 「第 N / M 轮」，头部只留「共 N 条 · 点一行展开」+「回到对话」 | 平铺之后没有"当前轮"，留着就是死交互 |
| D5b | 每行的时间 | 显示 `HH:MM:SS`（本地时区） | 平铺之后时间线感更强；消息本来就有 `created_at` |
| D6 | 随之删除的东西 | `chat_rounds` / `TraceRound` / `TraceStep` / `trace_timeline` / `trace_body_markdown` / `steps_from_request` / `pick_context_turn` / `ChatState.context_turn` 及只服务它们的测试 | 全部变成孤儿；留着就是第二个真相源 |
| D7 | 长会话 | 不做虚拟化：默认收起时每条只有一行，量级可接受；真到几百条再说 | 与"先能用"一致，记进未做 |

## 3. 范围

**做**：

1. `ContextEntry { key, label, preview, body, with_math, at }` + `context_entries(messages) -> Vec<ContextEntry>`（纯函数）
2. `chat_context_view` 改成"头部 + 滚动列表"，每块一行标题 + 按需展开正文
3. 删掉 D6 列的东西；`fenced_markdown` 继续用（思考 / 输入 / 工具返回 / 工具参数）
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

## 8. 已定（用户 2026-11-25 回复）

- **只显示库里的 message 记录，不显示每次的 `request`**（D1 按此改）。
- 时间是 D5b：显示 `HH:MM:SS`。

## 9. 收尾（实际改动 / 偏差 / 验证）

**实现摘要**：

| 层 | 内容 |
|---|---|
| 数据 | `ContextEntry { key, label, preview, body, with_math, at }`；`context_entries(messages)`（跳过 `request`/`system`，`input` 当一条）；`preview_line`（单行 ≤60 字）、`hhmmss` |
| 视图 | `chat_context_view` 改成"头部（N 条消息 + 回到对话）+ 滚动列表"；每块一行 `▸ 标签 · 预览 · 时间`，点开 480 高内部滚动 |
| 状态 | `ChatState.context_open: HashSet<String>` + `toggle_context`（默认全收起，不落偏好） |
| 删除 | `chat_rounds` / `TraceRound` / `TraceStep` / `steps_from_request` / `trace_timeline` / `trace_body_markdown` / `pick_context_turn` / `ChatState.context_turn` 及两条只服务它们的测试 |
| 文档 | `capabilities.md` 新增「上下文按 message 平铺」，并修掉「可选中复制」那行里已删除符号的引用 |

**偏差**：

1. **`with_math` 按"有没有正文"决定**，不是 agent 行一律 true：纯思考/工具回合没有正文可排，跑公式纯浪费。
2. **`preview_line` 用 `truncate(line, 59)`**：`truncate` 把省略号算在长度里，写 60 会得到 61 字。

**验证结果**：

- `cargo test -p ueberneon-desktop` → 173 passed（新 4 条：一条一块、预览单行、围栏与公式、默认收起点开能画）
- `capabilities_evidence` / `docs_hygiene` 通过；`cargo check` 无 warning
- 删掉的旧测试：`chat_rounds_group_flat_messages_into_turns`、`the_context_pane_defaults_to_the_latest_turn`（它们断言的是已下线的轮次视图）

**仍未验证（只有人能做）**：平铺之后长会话的观感、展开 480 高度够不够、时间戳是否要看——所以能力表停在 `半通`。

**未做**：列表虚拟化、按 role 过滤、"复制整条"按钮。

## 10. 追加（2026-11-25）：一条 assistant 拆成子条目

用户问「上下文中，思考和正文怎么在一个块里了」。原因：一条 assistant message
在库里就是**一行**，`reasoning_content` 与 `content` 同属它；我最初把两者（以及
`tool_calls`）拼进同一个展开块。

改为在视图层拆子条目，**仍然隶属同一条 message**：

| 子条目 | 触发条件 | key | 渲染 |
|---|---|---|---|
| `思考 · N 字` | 有 `reasoning_content` | `{id}-think` | 围栏、不跑公式 |
| `工具调用 · name` | `tool_calls_json` 里每次调用一条 | `{id}-tool-{ix}` | 围栏 |
| `Agent`（正文） | `content` 非空 | `{id}` | Markdown、跑公式 |

展开状态各自独立（`-think` / `-tool-N` 后缀不撞）；测试
`context_entries_list_one_block_per_message` 改成钉住这四条标签与 key 的独立性。
