# 对话里的思考过程：边流边看，思考结束自动折叠

日期：2026-11-25
分支：`agent/ui-chat-tabs`（继续叠）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「思考展示出来，然后流式输出，思考结束、工具调用结束后自动折叠，像老项目的逻辑那样」

## 0. 一句话

**推理不再只是一个「思考中…（N 字）」的计数器：它按流式顺序把思考、工具调用、正文排出来；
一段思考后面来了正文或工具，就自己折起来；回答落地后，那份思考还在，只是默认收起。**

## 1. 现状（逐条 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 流式块把 segments 压平：文本拼一起、思考只数字数、工具只留名字，**顺序信息丢掉** | `apps/desktop/src/app/mod.rs:6043`、`:6056`–`:6069` |
| S2 | 思考内容本身是有的：`StreamSegment::Reasoning(String)` | `crates/agent-loop/src/model.rs:111` |
| S3 | 落库时思考挂在 assistant 行的 `reasoning_content` 上（每一轮 LLM 调用一行） | `crates/agent-loop/src/agent/running.rs:357`；`migrations/0012_message_trace.sql:12` |
| S4 | 对话视图只保留「没有 tool_calls 的 assistant 行」，且 `RenderedTurn` 里**没有思考字段** → 回答落地后思考完全不可见 | `apps/desktop/src/app/mod.rs:495`、`:3123` |
| S5 | 「上下文」视图已经能看到思考，但那是另一个视图，不是对话里 | `apps/desktop/src/app/mod.rs:7990`、`:8004` |
| S6 | 老项目的做法：推理片段攒进 `buf`，遇到正文或工具就 flush 成一个 `<details class="think-watch" open={streaming}>`；工具调用各自一个 `<details>`，默认收起、展开状态存在一个 `HashSet` 里 | `src/ui/components/chat_panel.rs:266`、`:285`–`:291`、`:379`；`src/ui/components/style.css:3120` |
| S7 | 工具调用状态齐全（`Running/Success/Failed/Denied/AwaitingApproval/Pending`） | `crates/agent-loop/src/model.rs:21` |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 流式期间长什么样 | 按 segments 的**原顺序**渲染：思考块（实时文字，展开）→ 工具调用行 → 正文（流式追加）。不再是"计数器" | 用户明确要「思考展示出来，然后流式输出」；顺序本身就是信息（先想什么、再调什么、最后答什么） |
| D2 | 思考什么时候折叠 | 一段思考后面出现**正文或工具调用**，这一段立刻折起来；最后那段（还在想）保持展开 | 用户要的就是「思考结束、工具调用结束后自动折叠」；老项目把 open 绑在整体 streaming 上，这里按"一段一段"更贴近描述 |
| D3 | 工具调用怎么显示 | 流式期间一行：`WebSearch · 运行中/完成/失败`；不展开参数与结果 | 参数与结果在「上下文」视图里已经是完整轨迹（S5），对话里再摊一遍只会盖住正文 |
| D4 | 回答落地后 | 回答上方显示「思考过程 · N 字」，默认**收起**，点标题展开/收起；内容取自该回答行的 `reasoning_content` | 落库后思考还在一行里（S3），不该因为"回答完了"就消失 |
| D5 | 展开状态存哪 | 视图内存里一个 `HashSet<String>`（key = 消息 id），**不持久化** | 老项目同样只存内存（S6 的 `expanded_tc`）；重启后默认全收起才是想要的手感 |
| D6 | 一段思考的边界 | 同一段连续的 `Reasoning` 片段算一段；中间夹任何 Text/ToolCall 就切开 | 与老项目的 flush 规则一致（S6），也便于测试 |
| D7 | 空思考 | 没有 reasoning 的回答不显示任何「思考过程」头 | 大多数快速回答没有思考，硬塞一个空折叠块是噪音 |

## 3. 范围

**做**：

1. 纯函数 `live_blocks(&[StreamSegment]) -> Vec<LiveBlock>`：把 stream 切成
   `Thinking { text, collapsed }` / `Text(String)` / `Tool { name, status }`
2. 流式块改用 `live_blocks` 渲染：思考实时逐字、工具一行、正文流式
3. `RenderedTurn` 加 `reasoning: Option<String>`（从 `ChatMessageRecord.reasoning` 填）
4. 对话视图里回答上方的「思考过程 · N 字」折叠块 + 点击展开（内存 `HashSet`）
5. 测试：`live_blocks` 的 4 条分组/折叠断言；`chat_history` 带出 reasoning；展开状态只影响那一轮

**不做**：

- 流式期间的工具参数/结果展开（上下文视图已有）
- 思考内容的编辑、导出、搜索
- 把流式 token 落库（仍是"回答落地才有一行"）
- 改 `agent-loop`（对话端只消费它已有的 segments）

## 4. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `feat(desktop): 流式按 segments 顺序渲染思考与工具` | `live_blocks` + `live_block` 重写 + 测试 | 桌面测试 |
| 3 | `feat(desktop): 回答上方显示折叠的思考过程` | `RenderedTurn.reasoning` + 折叠块 + 展开集合 | 桌面测试 |
| 4 | `docs: 能力表与变更文档收尾` | `capabilities.md` | `capabilities_evidence` + `docs_hygiene` |

## 5. 涉及的文件

| 文件 | 改动 |
|---|---|
| `apps/desktop/src/app/mod.rs` | `LiveBlock`/`live_blocks`、`live_block` 重写、`RenderedTurn.reasoning`、`chat_history`、`chat_view` 折叠块、`chat_thinking_open` 集合、测试 |
| `docs/capabilities.md` | 「Agent 对话与引用 chip」行补证据；需要时新增一行 |

**无 migration、无新依赖、不动 `agent-loop`。**

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 每 60ms 重建一次 blocks，思考很长时字符串复制变多 | 只复制到渲染需要的那一份；量级是"一次回答几千字"，与现有整段 `text` 拼接同阶 |
| 折叠块把正文挤走 | 折叠后只占一行标题（D2/D4）；展开是明确点击才发生 |
| 思考来自模型、可能很长，撑爆一屏 | 展开时给最大高度 + 内部滚动 |
| 老消息没有 `reasoning` | `None` → 不显示折叠块（D7） |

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
| `live_blocks_split_thinking_at_text_and_tools` | `R1,T1,R2,Tool,Text` → 5 块，顺序原样，前两段 Thinking `collapsed=true` |
| `live_blocks_keep_the_last_thought_open` | 末尾是 `Reasoning` → 该块 `collapsed=false`（还在想，别折） |
| `live_blocks_merge_consecutive_reasoning` | `R1,R2` 合成一段，不是两块 |
| `chat_history_keeps_the_thinking_of_an_answer` | 库里回答行带 reasoning → `RenderedTurn.reasoning` 有值；空串 → `None` |

手动验证（用户）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
scripts/dev-desktop.sh
```

看三件事：问一个会思考的问题，思考先逐字出现、随后自己折起来、正文接着流；工具调用那一行在思考之后出现；答完后回答上方仍有一个收起的「思考过程」，点开能看全文。

## 8. 收尾（实际改动 / 偏差 / 验证）

**实现摘要**：

| 层 | 内容 |
|---|---|
| 纯函数 | `LiveBlock`（`Thinking{collapsed}` / `Text` / `Tool`）、`live_blocks`、`tool_status_label` |
| 流式视图 | `live_block` 改走 `live_blocks`：思考实时文字（展开、max_h 240 内置滚动）、工具一行、正文流式 |
| 落地视图 | `RenderedTurn.reasoning`（空串归 `None`）、回答上方折叠块、`chat_thinking_open` + `toggle_thinking` |
| 文档 | `capabilities.md` 新增「思考过程：流式可见、结束自动折叠、答完仍可展开」 |

**偏差**：无。D1..D7 全部按计划落地；`agent-loop` 一行没改。

**验证结果**：

- `cargo test -p ueberneon-desktop` → 168 passed（+5：4 条 `live_blocks` + 1 条思考落地）
- `capabilities_evidence` / `docs_hygiene` 通过
- `cargo check -p ueberneon-desktop` 无 warning

**仍未验证**：真机上"思考先逐字出现 → 自己折起 → 正文接着流"的观感，只有用户能确认；
所以能力表停在 `半通`，`可用` 等留痕。

**未做 / 留待以后**：

- 流式期间手动展开已折叠的思考段（自动折叠后只看得到标题；要回看就等答完点开）
- 思考内容的搜索 / 导出
- 折叠标题里显示工具调用数量（信息在轨迹视图）

## 9. 需要你拍板的点

D1..D7 是照着这次的一句话要求 + 老项目做法定的。特别说明两处可能与你的想象不同：

1. **D3**：流式期间工具调用只显示一行，不展开参数/结果（完整轨迹在「上下文」视图）。
2. **D4/D5**：答完后思考默认收起、点标题展开，且展开状态不持久化（重启全收）。

有异议直接说，我改文档再动手。
