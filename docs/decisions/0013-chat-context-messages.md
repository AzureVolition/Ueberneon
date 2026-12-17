# 0013 · 上下文一条一类，不合成一条

日期：2026-12-12
状态：**已拍板**（用户：`docs/changes/2026-12-12-chat-concept-strip.md` §10 D1）

## 决定

发给模型的上下文按**种类**拆成各自一条 system message：

| message | 装什么 | 谁产生 |
|---|---|---|
| `【对话阅读器书单】` | 仅变化时发送有序书名和材料 ID，清空也发 | `apps/desktop/src/app/chat.rs:16` |
| `【本轮改动】` | 这段对话里刚被改过的概念（清单 + 一小段带行号的 diff），最多一条 | 人保存正文（`session_concept_edits`） |
| `【你引用的原文】` | 人亲手选中的原文段落（材料、页、块内字符区间） | 右键「引用到对话」 |
| `【材料片段】` | 检索候选：当前学习计划、wiki 概念 | `crates/agent/src/chat.rs:200` |

按表中顺序发送 0–4 条。书单不编号，其余三组有内容才发送，`[n]` 编号跨 message 连续唯一
（`ChatContext::renumber`）。宿主按 `ChatContext::message_count()` 落 `context` 行，
**一条组一行**，于是「上下文」视图回放的就是这一轮真的发了什么。

2026-12-18 补充：对话不再查询或附加学习者能力状态，保留旧记录的可读性（`crates/agent/src/chat.rs:32`、`crates/agent/src/chat.rs:1584`）。

2026-12-18 补充：书单以成功回答时确认的发送快照为准（`apps/desktop/src/app/chat.rs:666`），单独计数并加围栏（`crates/agent/src/chat.rs:379`、`crates/agent/src/chat.rs:458`）。没有变化时不重复发送，代价是后续追问可能缺少书单。

## 为什么

- 三者**可信度不同**：引用是人挑的、改动是人刚写过的、候选是检索猜的。合成一条之后，
  系统提示只能写下这句：「【材料片段】里**只有**学习计划、wiki 概念、学习者档案；
  **材料正文一律不在里面**」——而引用（`SourceKind::MaterialPage`，正文）和改动就塞在
  同一条里。提示词在跟模型说假话，这是 2026-12-12 grill 时发现的。
- 拆开之后那句话**一个字都不用改**就重新成立：材料正文只出现在 `【你引用的原文】`。
  换句话说，这次不是"加一条规则"，是"让已有的规则变成真的"。
- 界面上"概念与材料混在一起"和这件事同一个根：一个动作（挑材料）和一个状态（改过概念）
  共用一个容器。两处一起拆，语义才对齐。

## 代价

- **请求形状变了**：从前是 `system → context(一条) → 历史 → user`，现在是
  `system → context(0–4 条) → 历史 → user`。按位置取上下文的代码（`agent_loop` 里
  "第二条必须是材料片段"那句 `debug_assert`）跟着改成按条数取。
- **`context` 行会变多**：一轮最多四行。`fork` 归轮次、`context_entries` 的排序都按行走，
  行数变了只是列表更长，不改语义。
- **空上下文不再留占位语**：旧的「本次没有自动带入材料候选」被删掉——它和
  「材料里没有检索到」是同一个毛病，都在暗示这一轮跑过检索。
- 三组来源的**切分点只有一个**（`ChatContext`），但渲染、编号、落库三处都得知道它；
  加第四类来源（比如将来的「Agent 引入的概念」）要动这三处。

## 守着它的事实

- `crates/agent/src/chat.rs::ChatContext`、`::push_context_message`、`::renumber`、
  `::message_count`；`CONTEXT_EDITS` / `CONTEXT_QUOTES` / `CONTEXT_MATERIAL` 三个标签
  只在这里定义一次。
- `each_context_kind_gets_its_own_message`：三组 = 三条 message、顺序固定、编号跨 message 唯一。
- `quotes_no_longer_ride_in_the_material_message`：引用只在 `【你引用的原文】` 里，
  `【材料片段】` 一个字都不许有（否则规则 1 又变成假话）。
- `apps/desktop/src/app/agent_loop.rs::ask_with_provider`：
  `a_run_keeps_what_was_sent_and_what_came_back` 守"发出去的真的落成了 context 行"。

## 未决

- **`【你引用的原文】` 要不要免掉 `CiteMaterial`**：现在引用里的原文若被模型直接使用，
  回答里没有 citation（引用只从 `CiteMaterial` 的调用记录里来）。要不要让"引用"自动带一条
  引用记录，另开一轮。
- **第四类来源**：Agent 引入概念（`GLOSSARY.md`「引入」）还没做；做的时候它应该落在
  `ChatContext` 的哪一组，等那件事开工时再定。
