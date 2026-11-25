# 材料读取工具与引用工具（照老世界的引用语义）

日期：2026-11-25
分支：`agent/material-tools`
worktree：`.worktrees/material-tools`
来源：用户「现在agent有读取pdf的工具吗」→「能把老工具迁移过来吗」→ grilling 七轮 →「实现老世界的做法」

## 0. 这件事不是「迁移」，是「按新权威重写」

老三个工具（`ReadBook` / `SearchBook` / `CiteBook`）可复用的只有**骨架**，而骨架已经在新 crate 里：

| 骨架 | 位置 |
|---|---|
| `check() → run()` 流程 | `crates/agent-loop/src/tools/internal/common/checkable_tool.rs` |
| schema 注册与派生 | `crates/agent-loop/src/tools/registry.rs`；样板见 `crates/agent-loop/src/tools/web_fetch.rs:22`–`:32` |
| `ToolMetaImpl` + `schemars` | `crates/agent-loop/src/tools/web_search.rs`、`web_fetch.rs` |

不能复用 body 的原因：老工具的正文读的是**老书库**——`crate::db` + `crate::books`
（`src/tools/internal/read_book.rs:74`–`:96`、`src/books.rs:357`–`:362`），正文在
`<书目录>/pages/NNNN.md`（`src/pdf/mod.rs:437`–`:462`）；新世界的权威是
`Store` 里的 `document_blocks`（`crates/storage/src/store.rs:2269`）。

## 1. 现状（`rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 桌面对话只注册两个网络工具；注释写明「别的不属于这个对话」 | `apps/desktop/src/app/agent_loop.rs:168`–`:175` |
| S2 | 有测试把「只有两个工具」锁死 | `apps/desktop/src/app/agent_loop.rs:323`（`the_conversation_registers_exactly_the_two_web_tools`） |
| S3 | `agent-loop` 不依赖 storage / domain / material | `crates/agent-loop/Cargo.toml`（依赖只有 llm / providers / reqwest / …） |
| S4 | `ToolContext` 里没有 Store，工具拿不到材料 | `crates/agent-loop/src/agent/mod.rs:261`–`:276` |
| S5 | `crates/agent` 已依赖 storage / domain / material，但**没有** agent-loop 依赖 | `crates/agent/Cargo.toml` |
| S6 | PDF 是 Level 1 抽取：**一页一个块**，段落切分被明确推迟 | `crates/material/src/lib.rs:649`–`:655` |
| S7 | 行几何随块落进 locator（导入期） | `crates/material/src/lib.rs:548`、`:552`；`LineBox{rect,text}` 见 `:92`–`:97` |
| S8 | 空页也建块，`content` 为 `NULL`；扫描页导入时就有告警 | `crates/material/src/lib.rs:544`、`:551`、`:562` |
| S9 | `page_text` 是「一页文本」的唯一入口，但**有副作用**：没有文字层就调 OCR provider 并回填页块 | `crates/material/src/page_text.rs:1`–`:9`；`crates/material/src/lib.rs:722`–`:760` |
| S10 | 回填只填 `content` 为空的块，绝不覆盖文字层 | `crates/material/src/lib.rs:683`–`:708` |
| S11 | 块查询与搜索 API 现成：`blocks_in_page` / `search_block_hits_in` | `crates/storage/src/store.rs:2269`、`:2844` |
| S12 | 检索是 FTS5 trigram + LIKE 回落，两字中文只能走 LIKE | `crates/storage/src/store.rs:2834`–`:2869`；`migrations/0003_sections_and_fts.sql:14`–`:18` |
| S13 | `BlockHit` 没有 offset，只有带 `[` `]` 的片段 | `crates/storage/src/store.rs:2742`–`:2755` |
| S14 | 现在的引用＝正文里的 `[n]`：解析成 `reply.cited` → 落成 message 的 `citations_json` → 渲染成 chip | `crates/agent/src/chat.rs:454`–`:465`；`apps/desktop/src/app/agent_loop.rs:3824`–`:3827`；`apps/desktop/src/app/mod.rs:6773`–`:6820` |
| S15 | chip 点击只跳页，没有高亮 | `apps/desktop/src/app/mod.rs:3949`–`:3954` |
| S16 | 精确高亮的现成结构：`HitHighlight{material_id, page, rects}`（pt、原点左上） | `apps/desktop/src/app/mod.rs:509`–`:515`；用它的地方 `:4019`–`:4045` |
| S17 | 提示词要求「每条结论后面标 [1][2]」 | `crates/agent/src/chat.rs:308`–`:321` |
| S18 | `ContextSource` 没有块 id / 区间 / 矩形字段 | `crates/agent/src/chat.rs:52`–`:61` |
| S19 | 老世界引用＝**一次工具调用**：`CiteBook` 校验后返回 `{page, quote, rects}`，正文里没有 `[n]` | `src/tools/internal/cite_book.rs:52`–`:86`；`src/quote_locator.rs:90`–`:110`；`src/book_chat.rs:23`；`src/ui/components/chat_panel.rs:301`–`:345` |
| S20 | 老世界 id 的来源是搜索结果行尾的 `[start-end]` | `src/tools/internal/read_book.rs:243`–`:245`、`:357`–`:376` |
| S21 | 老世界的两处不一致：提示里承诺的 `start`/`end` 参数不存在（`start_id/end_id` 是必填 u32）；选区是纯文本、不含 id | `src/book_chat.rs:23` vs `src/tools/internal/cite_book.rs:23`–`:42`；`src/book_chat.rs:63` |
| S22 | 老世界越界是静默 clamp 的 | `src/quote_locator.rs:50`–`:51` |
| S23 | 一轮跑完后可以从 `core.messages` 里读出工具调用与结果（`tool_calls` / `tool_call_id` / `tool_name`） | `src/llm/src/provider.rs:27`–`:46` |
| S24 | `capabilities.md` 里**没有**「Agent 读材料」这一行；最近的是网页获取 | `docs/capabilities.md:77` |

## 2. 拍板

grilling 期间定下的，逐条可追溯。

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | 迁哪些 | 只做读材料 + 引用，**bash / 文件编辑不迁** | S1 的注释与 S2 的测试已经把「不属于这个对话」写死；改它要有新理由 |
| D2 | 几个工具 | 三个：`ReadMaterial` / `SearchMaterial` / `CiteMaterial` | 老 `read_book` 的「page 与 query 只能二选一」（`src/tools/internal/read_book.rs:108`）是模型踩空过的形状，老世界自己也是拆了 `search_book` 补救 |
| D3 | 材料范围 | 工作区全部材料；参数接受 id 或标题；**歧义报错并列候选**，不猜 | 只给当前材料无法交叉引用；不校验会出现「读了另一本书的第 42 页」（`apps/desktop/src/app/mod.rs:3998`–`:4004` 的注释防的就是这件事） |
| D4 | 覆盖度 | 每次读取返回一行「共 N 页 / 有文本 M 页 / K 页待 OCR；上次解析：状态」 | 模型要区分「材料里没提到」与「这页没解析」——这是 §2.2「解析不完整必须标记」在工具层的落点 |
| D5 | 读取期 OCR | **不触发**。读取工具纯只读，不写库、不花钱 | §2.2 的 OCR 是花钱买来的派生数据，不该由「读一次」触发 |
| D6 | 读取路径 | 给 `MaterialService` 加显式只读入口 `parsed_page()`；`page_text` 保持原样服务阅读器 | S9 的「唯一入口」不能破，但它的副作用（OCR + 回填）与人 Q4 的决定冲突；两个入口各自命名显式，把「要不要花钱」放到调用点上 |
| D7 | 代码归属 | 放 `crates/agent`（新增 `ueberneon-agent-loop` 依赖），工具持 `Arc<Store>` | `crates/agent` 自描述就是 "tools, workflows"，且已依赖 storage/domain/material（S5）；让 agent-loop 依赖 storage 会污染那个「不认识数据库」的共用循环；塞进 `apps/desktop` 则无法单独测试 |
| D8 | 引用坐标 | `CiteMaterial(block_id, start, end)`，`start`/`end` 是**块正文内的字符下标**（Unicode scalar，非字节），半开区间 `[start, end)`：`start` 含、`end` 不含 | 用户明确要求「让模型填入块内的开头结束的 index」；这与老世界「传一个区间」的形状一致（S19/S20） |
| D9 | 越界与对齐失败 | **一律报错**，不 clamp；报错文案与 UI 现有说法一致 | S22 的静默 clamp 是老世界指错地方的根因；S16 那条路上 UI 已经会说「该材料没有行级位置信息（重新扫描后可高亮命中）」 |
| D10 | 引用权威 | **工具调用即引用**（老世界语义）：`CiteMaterial` 的调用记录是引用的唯一来源，正文**不再要求** `[n]` | 用户「实现老世界的做法」；老世界的引用本来就与正文标记无关（S19） |
| D11 | 引用的几何 | 工具结果里带 `rects`（页面 pt、原点左上），与 `HitHighlight` 同一单位 | 老世界也是 cite 时把 rects 算好塞进结果里（S19），这样渲染期不碰数据库——`src/ui/components/chat_panel.rs:326`–`:333` 的教训 |
| D12 | 老工具处置 | `src/` 里三个老工具**不动** | AGENTS §3：没有明确要求不删不重写遗留系统 |
| D13 | 段落 | 不落盘。引用粒度是「块 + 字符区间」，段落仍按需推算 | 老世界的「段落」也只是阅读器现算的行区间（`src/ui/components/reader_panel.rs:2268`–`:2296`），两边本来就一致；把段落变成持久结构要动 `parser_version` 并重扫 |
| D14 | 术语 | 工具名用「材料」不用「书」；`GLOSSARY.md` 的「依据」那条要改（已改） | `GLOSSARY.md` 的领域词是「材料 (Material)」，`_Avoid_: 资源, 文档, 文献`；材料已不只 PDF（`crates/material/src/lib.rs:100`–`:126`） |
| D15 | 正文还要不要 `[n]` | **不要**（用户拍板 P1）。`cited_sources` 只留给无工具的 `chat::ask` | 老世界的引用与正文编号无关（S19）；两套指针会互相打架 |
| D16 | chip 编号顺序 | 按 `CiteMaterial` 的调用顺序 1..n（用户拍板 P3） | 它反映模型实际的论证顺序，且与老世界一致 |

## 3. 范围

**做**：

1. `crates/material`：新增 `map_span_to_lines(text, lines, start, end)`（纯函数）与 `MaterialService::parsed_page()`
2. `crates/agent`：新增三个工具 + 引用派生；给 `ContextSource` 补块/区间/矩形字段
3. `apps/desktop`：注册三个工具；chip 点击带高亮
4. 提示词：`CHAT_SYSTEM` 规则 1 改成「引用材料内容必须调 CiteMaterial」，不再要求 `[n]`
5. 测试：见 §7
6. `docs/capabilities.md` 新增一行（初始 `半通`：代码在、未经人手验证）

**不做**：

- 不迁 bash / `read_file` / `edit_file` / `write_file` / `task` / plan 类工具
- 不做读取期公式 OCR（老 `include_formulas`）
- 不把段落落成 `paragraph` 块（D13）
- 不改 `src/` 里的老工具
- 不删 `[n]` 的解析代码——`chat::ask`（无工具路径）仍在用 `cited_sources`
- 不承诺 `ReadMaterial` 能读未 OCR 的扫描页（那是阅读器打开该页的副作用，不是工具能做的）

## 4. 工具契约

### 4.1 `ReadMaterial`

```
material   : String   // id 或标题；歧义（含同名）报错并列候选
page       : u32      // 1-based
max_chars  : usize    // 默认 6000
```

返回（文本）：

```
材料《代数》共 812 页 / 有文本 790 页 / 22 页待 OCR；上次解析：completed
[block: 3f9c…] 第 42 页（正文 4821 字）
<正文…>
```

- `content` 为 `NULL` → 明确回「第 42 页没有文字层（可能是扫描页，需要 OCR）」，**不是**空字符串
- 超过 `max_chars` 截断并写明「已截断，本页共 M 字」；`start/end` 始终相对**完整**正文

### 4.2 `SearchMaterial`

```
material   : String
query      : String
max_results: usize    // 默认 40
max_chars  : usize    // 默认 6000
```

返回每条：`[block: …] #1 第 42 页 [120-148]` + 命中上下文（`[` `]` 标出命中）。
`[120-148]` 就是可以直接拷进 `CiteMaterial` 的字符区间——模型判「引哪一段」，不负责数。

同一个词在一页里出现多次时**全部列出**（每块最多 5 处，并注明「本块内 N 处，按出现顺序」）：
只报第一处等于替模型指了另一个地方。

### 4.3 `CiteMaterial`

```
material   : String
block_id   : String
start      : usize    // 含
end        : usize    // 不含；start < end
quote      : Option<String>
```

校验顺序（任一失败即报错，不 clamp）：

1. 材料解析（歧义 → 列候选）
2. 块存在且属于该材料（`blocks_in_page` 按 id 过滤）
3. `start < end` 且都落在正文的**字符**边界上
4. 用 `map_span_to_lines` 把区间对齐到 `locator.lines`；没有 lines → 报「该材料没有行级位置信息（重新扫描后可高亮命中）」

结果（JSON，与老 `CiteBook` 的 payload 同形 + 新字段）：

```json
{"material_id":"…","page":42,"block_id":"…","start":120,"end":148,
 "quote":"…","rects":[{"x":0,"y":0,"width":0,"height":0}]}
```

## 5. 引用派生（老世界语义的落点）

一轮结束后扫 `core.messages`（S23）：

1. 收集 `assistant.tool_calls` 里 `name == "CiteMaterial"` 的调用 → `tool_call_id`
2. 用 `tool_call_id` 找对应的 tool 结果消息 → 解析上面的 JSON
3. 按出现顺序编号，产出 `Vec<ContextSource>`（`index` = 1..n），放进 `ChatReply.cited`

`ContextSource` 补字段：`block_id: Option<String>`、`start: Option<usize>`、`end: Option<usize>`、
`rects: Vec<Rect>`（`serde(default)`，老 `citations_json` 照样读得回来）。

## 6. 计划步骤

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope): 材料工具与引用工具的范围与现状核对` | 本文件 | — |
| 2 | `feat(material): 字符区间对齐行几何；只读的 parsed_page 入口` | `map_span_to_lines` + `parsed_page` + 测试 | `cargo test -p ueberneon-material` |
| 3 | `feat(agent): 读材料、搜材料、引用材料三个工具` | 三个工具 + `register_material_tools` + 标题解析 + 覆盖度 | `cargo test -p ueberneon-agent` |
| 4 | `feat(agent): 引用从 CiteMaterial 调用派生` | `citations_from_messages` + `ContextSource` 补字段 + `CHAT_SYSTEM` 改写 | `cargo test -p ueberneon-agent` |
| 5 | `feat(desktop): 对话注册材料工具；引用 chip 点击带高亮` | 注册 + chip → `HitHighlight` + 三条旧测试更新 | `cargo test -p ueberneon-desktop` |
| 6 | `docs: 能力表新增「Agent 读材料」；GLOSSARY 依据改口` | `capabilities.md`、`GLOSSARY.md` | `capabilities_evidence`、`docs_hygiene` |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/material-tools
cargo fmt -p ueberneon-material -p ueberneon-agent -p ueberneon-desktop
cargo test  -p ueberneon-material
cargo test  -p ueberneon-agent
cargo test  -p ueberneon-desktop
cargo check -p ueberneon
```

必须有的测试（AGENTS §6）：

| 测什么 | 形状 |
|---|---|
| 区间对齐 | 正文里有空行/行尾空格/中文紧排时，`map_span_to_lines` 仍落到正确行 |
| 越界 | `start >= end`、`end` 超长 → 报错（字符下标下不存在「落在字符中间」；换成字节下标才会有） |
| 无行几何 | locator 没有 lines → 报错文案含「重新扫描」 |
| `NULL ≠ 空串` | `content IS NULL` 的页读出来是「没有文字层」，不是空字符串 |
| 歧义标题 | 两个材料同前缀 → 报错并列候选，不选第一个 |
| 两字中文 | `SearchMaterial("空间")` 走 LIKE 也能命中（trigram 做不到） |
| 引用派生 | 一轮里有 `CiteMaterial` 调用 → `ChatReply.cited` 有序、`rects` 与块 locator 一致 |

## 8. 已拍板（用户「按推荐」）

| # | 问题 | 决定 |
|---|---|---|
| P1 | 正文里还要不要 `[n]` | 删——引用由 chip 承载；`[n]` 解析只留给无工具的 `chat::ask`（D15） |
| P2 | `GLOSSARY.md` 的「依据」 | 改成：块是材料派生的最小可引用单位；PDF 一页一块（Level 1）；段落是按需推算的行区间，不是块 |
| P3 | chip 编号顺序 | 按 `CiteMaterial` 调用顺序 1..n（D16） |

## 9. 风险与回滚

| 风险 | 处置 |
|---|---|
| 工具读的是派生层，可能落后于原件 | 覆盖度首行 + 报错文案都指向「重新扫描」；原件逃生口不受影响（§2.2） |
| 模型不会用三个工具、漏调 `CiteMaterial` | 漏调只是没有引用，回答仍成立；chip 区为空，不静默指错 |
| `crates/agent` 新增 agent-loop 依赖带来编译面变化 | 单向依赖（agent-loop 不依赖 agent），无环；`cargo check -p ueberneon` 验证旧代码 |
| 改提示词影响既有回答风格 | 单独一个 commit，可单独 revert |
| 越界报错让模型卡在重试 | 报错文案里给可用的区间范围（`本块正文共 M 字`），模型能自纠 |

回滚：全部 commit 都在 `agent/material-tools` 分支上，未合并前不动 `main`。

## 10. 实际改动（与计划的偏差）

| # | 计划 | 实际 | 为什么 |
|---|---|---|---|
| 1 | `CiteMaterial` 校验用 `blocks_in_page` 按 id 过滤 | 新增 `Store::block(id) -> OwnedBlock`（块 + 材料 id + 页） | 按 id 过滤得先知道页；而「这个块属于哪份材料」只能由 SQL 回答，不能让调用方猜 |
| 2 | `ContextSource` 直接加 `block_id`/`start`/`end`/`rects` 四个字段 | 加**一个** `span: Option<MaterialSpan>` | 四个字段会散布在 9 处构造点上，且它们是一件事：精确位置。`span` 为 `None` 就表示「只到页」，语义更清楚 |
| 3 | `SearchMaterial` 每条 `[block: …] 第 42 页 [120-148]:` | `[block: …] #1 第 42 页 [11-13]` | 命中编号对模型有用（回答里说「第 2 条命中」），块 id 仍是最先出现的那一段 |
| 4 | 未提 | 新增 `ueberneon_material::find_span`（命中片段 → 字符区间） | 检索只给片段，模型要的是区间；把它做成纯函数，能单独测 |
| 5 | 未提 | 新增 `Store::material_coverage` | 覆盖度要一次 SQL 答完（页块数 / 有正文页数 / 最近 run 状态），不能把 800 页的正文全拉进内存 |
| 6 | 未提 | `tool_names()` 改成接收 `Arc<Store>`；测试改名 `the_conversation_registers_web_and_material_tools_only` | 材料工具需要库；能力表的证据必须指向真实存在的测试名 |
| 7 | `SearchMaterial` 报第一处命中 | `find_spans` 报**全部**出现位置（每块最多 5 处） | 双轴审查 P1：同一个词出现两次时只报第一处＝指错地方 |
| 8 | `resolve_material` 精确标题唯一 | 精确标题也走歧义检查（`materials` 没有唯一标题约束，0009 只覆盖 concepts） | 审查 P2：同名会被静默取第一份 |
| 9 | `material_coverage` 按材料聚合 | 只聚合**当前版本**的页块 | 审查 P2：两版都解析过时「待 OCR」会被抹成 0 |
| 10 | 未提 | `chat::ask` 补一条 `NO_TOOLS_CITATION_RULE` | 审查 P2：无工具路径上 `CHAT_SYSTEM` 叫模型别写编号，可那里没有 `CiteMaterial` 可调，`cited` 会永远为空 |
| 11 | 未提 | 引用结果多带 `title`；`ReadMaterial` 先查 `page_count`；同块同区间去重 | 契约外的实现细节，补记以免下次当成 bug |
| 12 | 未提 | 模块文档（`apps/desktop/src/app/agent_loop.rs:8`–`:31`）列出五个工具 | 审查 P2（硬）：文档仍写「两个网络工具」 |

## 11. 结论

**做了什么**（六个 commit）：

1. `docs(scope)` —— 本文件
2. `feat(material)` —— `map_span_to_lines` + `find_span` + `MaterialService::parsed_page` + `Store::material_coverage`
3. `feat(agent)` —— `ReadMaterial` / `SearchMaterial` / `CiteMaterial` + `register_material_tools`
4. `feat(agent)` —— `citations_from_messages` + `ContextSource::span` + 提示词改写
5. `feat(desktop)` —— 注册三个工具 + chip 高亮 + 能力表/GLOSSARY

**测试**：`ueberneon-material` 33 通过、`ueberneon-storage` 91 通过、`ueberneon-agent` 93 通过、
`ueberneon-desktop` 185 通过（含 `capabilities_evidence`、`docs_hygiene`）；`cargo check --workspace` 通过。

**交付门**：`/skill:code-review`（Standards + Spec 双轴）已跑，报告在
`docs/reviews/2026-11-25-material-tools.md`。它找出的 P1（搜索报第一处区间）与三个 P2
（同名材料静默取第一份、覆盖度跨版本聚合、无工具路径引用规则冲突）已在本分支修掉并补了测试。

**未做**：

- 段落没有落成 `paragraph` 块（D13）。引用粒度是「块 + 字符区间」，段落仍按需推算。
- `ReadMaterial` 不直接给「可引用的字符锚点」：模型要先 `SearchMaterial` 才能拿到区间。
  这是保守选择——给出锚点等于替模型决定引哪一段，而那段判断本来就该它做。
- 老工具 `src/tools/internal/{read_book,search_book,cite_book}` 原样保留（D12）。

**未验证**（要人来）：UI 上的真实问答——模型会不会在合适的时机调 `CiteMaterial`、
chip 高亮是否落在正确的那几行。能力表那行因此是 `半通`。

**质量闸门**：`crapper` / `dryer` / `mutator` **未验证**（未安装，`docs/decisions/0003-process.md:49`）。
