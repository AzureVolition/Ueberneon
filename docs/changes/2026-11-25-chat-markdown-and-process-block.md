# 对话正文与思考走 Markdown；工具调用收进「一轮一个过程块」

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「正文思考渲染我觉得是必要的。还有 2 是我想要的，多个思考块、工具块堆叠不好看」

## 0. 一句话

**正文和思考都按 Markdown 渲染（公式落地后出图）；工具调用回到对话里，但不再一块一块堆——
一轮只有一个「过程」折叠块，展开才是按顺序的思考段与工具行。**

## 1. 现状（逐条 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 对话里的正文与思考都是**纯文本**：`div().child(turn.content)` / `div().child(text)`，没有 markdown、没有公式 | `apps/desktop/src/app/mod.rs:6427`（正文）、`:6120`–`:6128`（流式思考） |
| S2 | Wiki 页已经有一条完整的 markdown+公式管线：`LaTeX 切分 → MathjaxRenderer(子进程) → ![](math://key) → TextView::markdown` + `image_source` 解析 | `apps/desktop/src/app/mod.rs:4824`–`:4885`；`gpui-component-0.9.1/src/text/compat.rs:68`、`:94` |
| S3 | 公式渲染是**同步子进程**往返（sidecar 有缓存），注释明确说它按"每页一次"的量级设计 | `apps/desktop/src/app/mod.rs:4813`–`:4823` |
| S4 | 落地后思考只有一个 `reasoning: Option<String>`；带 `tool_calls` 的中间 assistant 行被 `chat_history` 过滤掉 → 工具调用在对话里彻底消失 | `apps/desktop/src/app/mod.rs:3123`、`:496` |
| S5 | 流式期间思考按「一段一块」切，工具各占一行：段多了就是一行行堆着 | `apps/desktop/src/app/mod.rs:7995`（`live_blocks`）、`:8039` |
| S6 | 老项目的工具行有参数摘要（`tool_args_summary`），参数/结果放在可展开区 | `src/ui/components/chat_panel.rs:372`、`:411` |
| S7 | 「上下文」视图已经有整轮轨迹（系统提示 / 历史 / 提问 / 思考 / 工具 / 回答） | `apps/desktop/src/app/mod.rs:8130`、`:8193` |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 正文渲染 | 正文与思考都走 `TextView::markdown`，与 Wiki 页同一条管线 | 用户明确要；代码里已经有现成的，不新写渲染器 |
| D2 | 公式 | 落地后把 LaTeX 渲染成图（复用 S2 的切分 + 缓存）；**流式期间不跑 sidecar**，先显示 LaTeX 原文，答完替换成图 | S3：子进程按 60ms 一帧调用会把 UI 拖死；打字打一半的 `\frac{` 半截公式也没法渲染 |
| D3 | 堆叠 | **一轮一个「过程」块**：标题 `过程 · N 段思考 · M 次工具`，默认收起；展开后按时间顺序列思考段与工具行，整块限高 + 内部滚动 | 用户要的就是"不要多个块堆着"；一轮里无论几次思考几次工具，永远只占一行 |
| D4 | 数据形状 | `RenderedTurn.reasoning: Option<String>` → `process: Vec<ProcessStep>`（`Thinking { text }` / `Tool { name, status, summary }`），由 `chat_history` 按轮分组填 | 一个字符串装不下"思考 → 工具 → 再思考"的顺序 |
| D5 | 流式期间 | 过程块展开、条目实时追加；**一旦出现正文增量**，过程块立刻收起成一行标题，正文在下面流 | 想完开始答了，过程就不是当前焦点了；与 D6 落地后的形状一致，不跳变 |
| D6 | 工具行的摘要 | `名字 · 状态 · 一行参数摘要`（`query` / `url` / `path` 之类短字段），取不到就只显示名字与状态 | S6 的做法；参数与结果全文仍归「上下文」视图（D8） |
| D7 | 展开状态 | 沿用内存 `chat_thinking_open`（改叫 `chat_process_open`），key = 这一轮回答的消息 id，不落偏好 | 重启后全收起是想要的默认 |
| D8 | 不做的 | 工具参数/结果的展开（仍归上下文视图）、键盘可达（用户明确暂不考虑）、流式期间跑公式渲染 | 见 §3 |

## 3. 范围

**做**：

1. `chat_markdown(text, math)` 纯函数 + 每轮渲染缓存：正文、思考、过程条目都用 markdown
2. 公式：落地渲染成图（含缓存），流式保留 LaTeX 原文
3. `ProcessStep` + `chat_history` 按轮分组（思考段与工具行按库里的顺序）
4. 一轮一个「过程」块：流式与落地同一形状，默认收起、点标题展开
5. `live_blocks` 改成"过程块 + 正文块"，出现正文即封口
6. 测试：`chat_history` 分组、`live_blocks` 单块、markdown/公式分流

**不做**：

- 工具参数/结果在对话里的展开（D8，上下文视图已有）
- 键盘可达（用户明确说暂不考虑）
- 流式期间渲染公式（D2）
- markdown 的数学宏、自定义扩展（用 gpui-component 默认）

## 4. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `feat(desktop): 对话正文与思考走 Markdown（公式落地渲染）` | `chat_markdown` + 缓存 + 正文/思考改用 `TextView::markdown` | 桌面测试 |
| 3 | `feat(desktop): 一轮一个「过程」块，工具调用回对话` | `ProcessStep`、`chat_history` 分组、`live_blocks` 改形、过程块渲染 | 桌面测试 |
| 4 | `docs: 能力表与变更文档收尾` | `capabilities.md` | `capabilities_evidence` + `docs_hygiene` |

## 5. 涉及的文件

| 文件 | 改动 |
|---|---|
| `apps/desktop/src/app/mod.rs` | `chat_markdown`/`ChatRender`/缓存、`ProcessStep`、`chat_history`、`live_blocks`、过程块渲染、测试 |
| `docs/capabilities.md` | 「思考过程」「Agent 对话与引用 chip」行补证据/更新描述 |

**无 migration、无新依赖（`TextView::markdown` 与 MathJax 管线都在）。**

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 每条消息一个 `TextView::markdown`，长会话变慢 | 只在内容变化时重建（像 `PageRender.body` 那样比对）；公式图按 `cache_key` 复用 |
| 流式每 60ms 重建 markdown | 流式那条只做纯 markdown（不跑公式），且只重建当前那一轮 |
| 公式渲染失败要保留原文 | 与 Wiki 页同一策略：渲染不出来就把 `$tex$` 原样留着，并可用状态栏说明 |
| 过程块把一轮的上下文藏起来 | 默认收起只占一行；标题带"N 段思考 · M 次工具"，一眼知道有多少内容 |
| 无最终回答的轮次（被取消） | `chat_history` 里给空 content 的一轮 + 过程块，不丢内容 |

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
| `chat_history_groups_a_round_into_one_process` | 库里 `user / assistant(思考+工具) / tool / assistant(回答+思考)` → 一个 turn，`process` 顺序为 思考→工具→思考 |
| `chat_process_counts_tools_and_thoughts` | 标题用的两个计数与 steps 一致（0 工具时只有思考） |
| `live_blocks_put_thinking_and_tools_in_one_block` | `R, Tool, R, Text` → 只有一个 Process（内含三段）+ 一个 Text，Process 已收起 |
| `live_blocks_keep_the_running_process_open` | 只有 `R` / `R, Tool` 时 Process 保持展开 |
| `markdown_keeps_math_source_until_the_answer_lands` | 流式中 `$x$` 原样；落地后变成 `![](math://…)`（无 MathJax 时保留原文） |

手动验证（用户）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
scripts/dev-desktop.sh
```

看四件事：回答里的列表/代码块/粗体真的排出来了；公式答完变成排版后的图；一轮里无论几次工具调用，对话里只有一行「过程 · N 段思考 · M 次工具」；点开它能看到按顺序的思考段与工具行。

## 8. 收尾（实际改动 / 偏差 / 验证）

**实现摘要**：

| 层 | 内容 |
|---|---|
| 共用管线 | 把 Wiki 页的 LaTeX→markdown+图 抽成 `markdown_with_formulas`，页面与对话共用 |
| Markdown | `chat_markdown`（按消息缓存、无 `$` 直接原样）+ `chat_markdown_element`（`TextView::markdown` + `math://` 解析）；正文/思考/流式正文全走它 |
| 过程块 | `ProcessStep`（Thinking / Tool{name,summary,status}）、`process_counts`、`tool_args_summary`；`chat_history` 按轮分组；一轮一个折叠块 |
| 流式 | `live_blocks` 只产 `Process` + `Text`，思考与工具追加进同一个 Process，出现正文即封口 |
| 文档 | `capabilities.md`：思考行改成「思考与工具：一轮一个过程块…」，新增「正文与思考按 Markdown 渲染」 |

**偏差**：

1. **多了一个 D8 之外的小改动**：被取消的轮次（只有过程、没有最终回答）不再画一个空气泡，只显示过程块；顺带 `chat_history` 把"上一轮残留的过程"在遇到下一条 `user` 前单独落一条，不并进新问题。
2. **落地过程的工具状态是 `None`**：库里只存调用本身（`tool_calls_json`），没有状态列。老项目在历史里硬写成 `Running`（读旧对话全是"运行中"），这里宁可不说——显示为 `WebSearch · 向量空间`，不带状态。

**验证结果**：

- `cargo test -p ueberneon-desktop` → 169 passed
- `cargo test -p ueberneon-storage` → 87 passed（未改）
- `capabilities_evidence` / `docs_hygiene` 通过；`cargo check` 无 warning

**仍未验证**：真机上 Markdown 的排版观感（列表、代码块、公式图）、以及"过程块只有一行"的实际手感——只有用户能确认，能力表停在 `半通`。

**未做**：

- 工具参数/结果在对话里展开（仍归「上下文」视图）
- 键盘可达（用户明确暂不考虑）
- 流式期间渲染公式（D2：同步子进程不能按帧调用）
- 长会话的消息虚拟化：每条消息一个 `TextView::markdown`，靠"内容变了才重建"控成本

## 9. 需要你拍板的点

1. **D3 的"一轮一个过程块"** 是我对"堆叠不好看"的解法。另一条路是"过程块直接跳上下文视图"（零新渲染，但要切视图）。我选前者。
2. **D2 流式期间公式显示 LaTeX 原文**（答完替换成图），因为同步子进程渲染不能按帧调用。如果你希望流式期间就看到排版后的公式，那需要把公式渲染挪到后台线程 + 每帧只画已有缓存——能做，但多一层异步状态。

有异议就说，我改文档再动手。
