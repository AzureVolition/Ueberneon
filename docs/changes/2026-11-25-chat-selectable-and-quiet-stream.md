# 对话与上下文可选中复制；流式期间不再渲染思考正文

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「让对话、上下文内容可以选中复制；思考中的内容就不要渲染了」

## 0. 一句话

**能看见的字都能选中复制（对话正文、思考、上下文里的每一步）；流式期间过程块只留一行标题，
不再把还在长的思考原文铺出来。**

## 1. 现状（逐条 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 对话正文/思考已经走 `TextView::markdown(...).selectable(true)`，理论上可选 | `apps/desktop/src/app/mod.rs:490`（`chat_markdown_element`） |
| S2 | **上下文视图的每一步都是裸 `div().child(body)`**，没有可选中能力 | `apps/desktop/src/app/mod.rs:8445`（`trace_timeline`）、`:8490`–`:8495` |
| S3 | 上下文里有两类等宽内容：模型收到的输入原文、工具调用的参数/返回 | `apps/desktop/src/app/mod.rs:8458`、`:8460`–`:8473` |
| S4 | 流式期间过程块展开时会把思考原文逐字铺出来 | `apps/desktop/src/app/mod.rs:6205` 附近（`LiveBlock::Process` 的 `if !collapsed` 分支） |
| S5 | 落地后的过程块已经有「点开看全文」，用的是同一份 `process_steps_view` | `apps/desktop/src/app/mod.rs:6334` |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 上下文怎么变可选 | 每一步的正文改用 `TextView::markdown(...).selectable(true)`，与对话同一套 | 仓库里唯一能选中复制的文本元素就是它；引第二个渲染器没有意义 |
| D2 | 等宽步骤怎么处理 | 「输入原文」「工具调用」与 D7 的思考一样包成代码块再喂 markdown | 直接喂会被 markdown 重排（JSON 里的 `*` `_` 会被当成语法），代码块既保持原样又照样能选 |
| D3 | 流式期间的思考 | **只留一行标题**，不再渲染思考正文：标题就是状态（`过程 · 思考中… 128 字` / `过程 · 调用 WebSearch · 运行中…`） | 用户明确要求；流式正文此时还是半截 markdown，铺出来既晃眼又难看 |
| D4 | 流式期间的工具行 | 也只在标题里体现（当前那一步），完整清单等回答落地后点开过程块看 | 与 D3 一致：流式阶段只有"一行状态"，没有可读的长内容 |
| D5 | 落地后的过程块 | 不变：默认收起，点开看按顺序的思考（markdown）与工具行 | 上一轮已经定过 |
| D6 | 标题文案 | 抽一个 `process_title(steps, collapsed)`，流式与落地共用 | 两处各写一遍文案迟早不一致 |
| D7 | 思考内容怎么渲染 | **当纯文本，用代码块围起来**（`fenced_markdown`），不跑 markdown 语法、不跑公式 | 模型爱在思考里写 `$$`、`*`、`- ` 这类草稿记号：被当语法渲染会误排，`$$` 还会触发公式子进程（截图里"没输出 latex 只输出 `$$` 就渲染"就是这一类）。代码块还有一个额外保险：`latex::split` 遇到围栏整段跳过（`crates/math/src/latex.rs:31`），等于双保险 |

## 3. 范围

**做**：

1. `trace_timeline` 的正文改 `TextView::markdown(...).selectable(true)`；等宽步骤包代码块
2. 抽 `trace_body_markdown(step) -> String`（等宽包代码块，散文原样）+ 测试
3. 抽 `process_title(steps, collapsed)`，流式与落地共用 + 测试
4. `live_block` 的 `Process` 分支去掉 `if !collapsed` 的正文，只画标题

**不做**：

- 整条消息"复制"按钮 / 复制为 Markdown
- 表格、图片等富内容的选择性复制（走 TextView 默认行为）
- 引用 chip、工具行等短标签的可选中（它们是元数据，不是内容）

## 4. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `feat(desktop): 上下文每一步可选中复制，流式不再渲染思考正文` | 上述 1–4 | 桌面测试 |
| 3 | `docs: 能力表与变更文档收尾` | `capabilities.md` | `capabilities_evidence` + `docs_hygiene` |

## 5. 涉及的文件

| 文件 | 改动 |
|---|---|
| `apps/desktop/src/app/mod.rs` | `trace_timeline`、`trace_body_markdown`、`process_title`、`live_block`、测试 |
| `docs/capabilities.md` | 「思考与工具」「正文与思考 markdown」两行描述/证据 |

**无 migration、无新依赖。**

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 上下文里步骤多，每步一个 `TextView`：比裸 div 重 | 上下文是"点开才看"的视图，一次只渲染一轮；量级可以接受 |
| 代码块里如果本身含 ``` 会提前闭合 | 工具返回是 JSON / 纯文本，实际不会；真出现就改用四个反引号围栏（先记在这里） |
| 选中的跨元素行为（对话里跨两条消息） | 不承诺：`TextView` 各自可选，跨消息多选不在本次范围 |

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
| `tool_and_input_steps_render_as_code_blocks` | `Input` / `Tool` 的 markdown 以 ``` 开头且有闭合；`Thinking` / `Answer` 原样透传 |
| `process_title_says_what_is_happening` | 只有思考且未收起 → 含「思考中」与字数；收起 → 「N 段思考 · M 次工具」；末步是工具 → 含工具名与状态 |
| `fenced_markdown_neutralises_thinking_syntax` | 含 `$$` / `*` / ``` 的文本整段被围栏包住；围栏比正文里最长的反引号串更长（不会被提前闭合） |

手动验证（用户）：`scripts/dev-desktop.sh` —— 上下文里拖选能复制；流式期间过程块只有一行、不再滚出思考原文。

## 8. 收尾（实际改动 / 偏差 / 验证）

**实现摘要**：

| 层 | 内容 |
|---|---|
| 上下文 | `trace_timeline` 改为方法，正文走 `chat_markdown` + `TextView::markdown(...).selectable(true)`；`trace_body_markdown` 决定"哪些围栏、要不要跑公式" |
| 思考 | `fenced_markdown`：整段围成代码块（围栏比正文里最长反引号串更长），markdown 与公式都关在外面 |
| 流式 | `live_block` 的 `Process` 只画一行标题；`process_title` 流式与落地共用 |
| 文档 | `capabilities.md` 新增「思考当纯文本渲染」「对话与上下文可选中复制」，过程块行改成"流式只留状态行" |

**偏差**：计划里没写的第 3 条——上下文缓存 key 原本用"提问前 24 字"，两轮同头会串内容，
改成轮次下标（`trace-{round_index}-{step}`）。这是实现时发现的隐患，不是新增需求。

**验证结果**：

- `cargo test -p ueberneon-desktop` → 171 passed（+2：`fenced_markdown_neutralises_thinking_syntax`、`process_title_says_what_is_happening`）
- `capabilities_evidence` / `docs_hygiene` 通过；`cargo check` 无 warning

**仍未验证（只有人能做）**：

- 拖选是否真的能选中并复制（无头测试测不了选区）：对话正文、过程块里的思考、上下文每一步
- 流式期间"只有一行状态"的实际观感

所以两条能力都停在 `半通`。

**未做**：

- 跨消息多选（每个 `TextView` 各自选各自的）
- "复制整条消息"按钮
- 思考里若有四个反引号串，围栏会继续加长——理论上仍可能撞上，但没有实际模型会这么写

## 9. 需要你拍板的点

D3/D4：流式期间**连工具行也不铺开**，只体现在那一行标题里（`过程 · 调用 WebSearch · 运行中…`）。
如果你希望流式期间工具调用单独列一行，说一声，我改成"只渲染工具行、不渲染思考"。
