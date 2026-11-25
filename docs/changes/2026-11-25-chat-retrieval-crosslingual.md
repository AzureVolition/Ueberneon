# 对话检索跨语言：候选材料由模型去取，不由原话机械匹配

worktree：`.worktrees/chat-retrieval-crosslingual`　分支：`agent/chat-retrieval-crosslingual`

日期：2026-11-25

## 目标与验收标准

**目标**：中文提问时，模型能真正读到英文材料（反之亦然），并且**在读过之前不敢说「材料里没有」**。

验收标准：

1. 中文问 Lehninger（英文材料）里的一处内容，模型的回答里有该材料原文的 `CiteMaterial` 引用，
   而不是「材料里没有提到」。
2. 候选材料为空、模型也没去检索时，**不允许**出现「材料里没有提到 / 材料里只有…」这类断言。
3. 说话算话：读代码就能看出「检索什么词」这个决定属于模型（`SearchMaterial` 的 `query`），
   不属于 `build_context`（它只带确定性上下文）。
4. `cargo test -p ueberneon-agent`、`-p ueberneon-storage`、`-p ueberneon-desktop` 全绿；
   HEAD 可编译。

## 范围 / 非目标

**范围内**：对话路径的预检索、`CHAT_SYSTEM` 提示词、`SearchMaterial` 工具描述、
`【来源】` 改名为 `【候选材料】`、对应测试与文档。

**非目标**（明确不做，将来要做得先读这份文档）：

- 向量检索 / embedding（新依赖、重建链路全变）。
- 给材料块建中英双份索引（派生层翻倍，译文会随原件/解析器版本过期）。
- 用一次小 LLM 调用把问题翻译成检索词再机械检索（Q1 的备选 b，被否）。
- 老世界 `src/` 的任何改动。
- 阅读器命中列表（`search_block_hits_in(Some(id))`）与 `SearchMaterial` 的匹配规则：
  多词仍是「精确短语」，本次**不动**，只在本文档记下这条限制。

## 已拍板的决策（2026-11-25 grill，Q1–Q4「按推荐」）

| # | 决定 | 为什么 |
|---|---|---|
| D1 | 查询词由**模型**写；`build_context` 只留确定性上下文（学习计划、当前页/选区、wiki 概念、学习者档案） | 跨语言那一层从来不在检索器里，在写查询的模型身上。老库有实证：中文问「本书的群是怎么定义的」→ `SearchBook {"query":"Definition of a group"}`（`~/.ueberneon/data.db` 消息 1007→1008） |
| D2 | 空候选材料的语义拆三态：**未检索** / **查了没命中** / **查到了但不足以支撑**；只有后两种才允许说材料没有 | 现在提示词把「检索失败」和「材料缺失」合并成同一句话（见下节 V3），等于教模型撒谎 |
| D3 | `【来源】` 改名 `【候选材料】`，并在 GLOSSARY 里与「依据」划清 | `GLOSSARY.md:43` 把「来源」列为「依据」的**禁用词**，而 prompt 里的 `【来源】` 正是候选命中——一词两义 |
| D4 | 只改对话路径，阅读器命中列表与 `SearchMaterial` 的匹配规则不动 | 一次改三处会连带阅读器那批 `可用` 证据全部重验，收益不成比例 |

## 现状核对（每句都核过）

材料语言是双向的，不是单向问题（`~/.ueberneon/knowledge-os/.app/database.sqlite`，含中文的块 / 总块）：

| 材料 | 含中文块 / 总块 |
|---|---|
| Lehninger Principles of Biochemistry | 0 / 5064 |
| 园林设计 | 846 / 884 |
| Refactoring UI 中文版 | 175 / 178 |

| # | 现状 | 证据 |
|---|---|---|
| V1 | 对话的预检索把**用户原话整句**当查询串 | `crates/agent/src/chat.rs:219` `store.search_block_hits(question, options.max_sources)` |
| V2 | 该匹配器对整串是「精确短语」（FTS）或「连续子串」（LIKE 回落） | `crates/storage/src/store.rs:2943`（入口）、`:3093`（`quote_fts_query` 加引号）、`:82`（`like_pattern` 包 `%…%`） |
| V3 | 提示词第 2 条教模型说「材料里没有提到」 | `crates/agent/src/chat.rs:339` |
| V4 | 提示词第 1 条只说「优先使用给定的【来源】」，从不要求模型自己去搜 | `crates/agent/src/chat.rs:336` |
| V5 | 模型**有能力**自己搜：材料工具已注册 | `apps/desktop/src/app/agent_loop.rs:183` `register_material_tools`；工具实现 `crates/agent/src/tools/material.rs:355-361` |
| V6 | `SearchMaterial` 的 `query` 是模型写的自由字符串 | `crates/agent/src/tools/material.rs:319-320` |
| V7 | 同一 crate 里已有「按词不按整句」的先例 | `crates/agent/src/deep.rs:283-295` `gather_evidence` 用概念标题 + 别名逐个 `search_block_hits(&term, …)` |
| V8 | 上下文消息落库靠文本前缀识别 | `apps/desktop/src/app/agent_loop.rs:219-228`，判定在 `:225` `starts_with("【来源】")` |
| V9 | 上下文视图把它显示成「检索结果」 | `apps/desktop/src/app/mod.rs:8340-8348`（`label: "检索结果"`） |
| V10 | 空来源时写占位符 | `crates/agent/src/chat.rs:350-353` `render_sources` |
| V11 | 围栏与规则 | `crates/agent/src/prompt.rs:15`（`UNTRUSTED_RULE`）、`:26`（`untrusted`） |
| V12 | 能力行现状 | `docs/capabilities.md:113`（半通） |

## 计划步骤（每步一个小 commit）

| 步 | 做什么 | 落点 |
|---|---|---|
| S1 | `build_context` 删掉「按原话做材料全文检索」这一步，保留学习计划 / 当前页 / wiki 概念 / 学习者档案；`ContextOptions` 注释写明材料命中不再来自这里 | `crates/agent/src/chat.rs:219`（删）、`:101`（注释）；测试 `:1286`、`:1309` 改写 |
| S2 | `CHAT_SYSTEM` 第 1、2 条改写：候选材料为空或不足以回答时**先用 `SearchMaterial` 搜**（用材料原文语言、必要时英文术语），再回答；三态诚实措辞 | `crates/agent/src/chat.rs:333-348` |
| S3 | `SearchMaterial` 描述补一句：查询词应与材料原文语言一致，中文问英文书时用英文术语；「没有匹配内容」时应换词重试而不是断言材料没有 | `crates/agent/src/tools/material.rs:316-332` |
| S4 | `【来源】` → `【候选材料】`：请求文本、落库判定、视图 label、所有断言 | `chat.rs:402`、`agent_loop.rs:225`、`mod.rs:8341-8342`、测试 `chat.rs:1055`、`agent_loop.rs:509`、`mod.rs:10135/10161/10193`、`store.rs:1377/1386` |
| S5 | 测试：候选材料不含按原话检索的材料命中；提示词禁止「未检索就说材料没有」；改名后的文本与 label | `crates/agent/src/chat.rs`、`apps/desktop/src/app/mod.rs` |
| S6 | `docs/capabilities.md:113` 更新证据与未做项（状态保持 `半通`，`可用` 只能用户填） | `docs/capabilities.md` |

本次 docs 提交已包含：本文件、`GLOSSARY.md`（候选材料词条 + 依据行）、`docs/decisions/0005-chat-candidates-by-model-query.md`。

## 涉及的文件 / crate / 数据

- crate：`ueberneon-agent`（`chat.rs`、`tools/material.rs`）、`ueberneon-desktop`（`agent_loop.rs`、`app/mod.rs`）。
- 存储：**无 schema 变更、无迁移**。已有库里 `role="context"` 的历史行文本仍是 `【来源】…`——
  它们是历史记录，不迁移、不改写；视图按 role 显示，不解析文本（见 S4 把判定从「前缀」改成「role」）。
- 文档：`GLOSSARY.md`、`docs/decisions/0005-…`、`docs/capabilities.md`。

## 风险 / 回滚

| 风险 | 处理 |
|---|---|
| 首轮答案质量下降：候选材料少了机械命中的那几条，全押模型主动搜 | S2/S3 把「先搜再答」写成明确规则并把工具描述写清楚；实机问答验证 |
| 模型仍不搜，却照样说「材料里没有」 | S2 的三态规则 + S5 的提示词断言；实机验证时专门试一次「不搜会怎么说」 |
| 改名漏掉一处断言，测试仍绿 | S4 用 `rg '【来源】'` 全量对齐，改完再跑一遍；`docs/` 里的历史 changes 文件**不改**（它们是当时的记录） |
| 回滚 | 每条分支独立、按步提交；`git revert` 对应 commit 即可，无数据迁移需要回滚 |

## 验证命令与测试

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-retrieval-crosslingual
cargo fmt -p ueberneon-agent -p ueberneon-desktop
cargo check -p ueberneon-agent -p ueberneon-desktop
cargo test  -p ueberneon-agent
cargo test  -p ueberneon-storage
cargo test  -p ueberneon-desktop      # 含 docs_hygiene / capabilities_evidence
cargo check -p ueberneon              # 旧代码回归（不期望有改动）
```

新增/改写的测试名：

- `the_first_round_carries_no_material_hits`：`build_context` 不再按原话命中材料块。
- `prompt_requires_searching_before_saying_the_material_lacks_it`：提示词里有三态与「先搜」。
- `the_context_row_is_named_candidates`：请求文本与落库都以 `【候选材料】` 开头，视图 label 一致。
- 改写：`prompt_states_when_nothing_was_retrieved`（`chat.rs:1052`）、`context_is_empty_for_an_unrelated_question`（`:1309`）、`context_respects_the_source_budget`（`:1286`）、`context_entries_show_the_retrieval_as_its_own_row`（`mod.rs`）。

**人工验证（只能由用户做）**：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-retrieval-crosslingual
scripts/dev-desktop.sh
```

中文问 Lehninger 的内容（例：「中心法则讲的是什么，书里怎么说的」），看：①上下文里「候选材料」
一行是否出现；②模型是否调 `SearchMaterial`（英文词）；③回答是否引用英文原文。

## 需要用户拍板的决策点

设计层面已全部拍板（D1–D4）。剩下的是实现细节，按推荐执行，不同意请在确认时指出：

1. **视图 label 与文本统一叫「候选材料」**（现在是「检索结果」，`mod.rs:8342`）。
2. **落库判定从「文本前缀」改成「role」**（`agent_loop.rs:225`）——改名后前缀判断很脆。
3. **历史 `role="context"` 行不迁移**，旧文本 `【来源】…` 原样留在库里。
4. `ContextOptions.max_sources` 保留（wiki 概念 + 学习者档案仍受它约束）。

## 进度与偏差（实现后回填）

| 步 | 状态 | 提交 / 说明 |
|---|---|---|
| docs | 已落地 | `d7a04f3`：本文件 + `docs/decisions/0005` + `GLOSSARY.md` 的「候选材料」词条 |
| S1 | 已落地 | `270db7c`：`build_context` 删掉按原话的材料检索；`material_of_block` 随之删除（唯一调用点就在那段里）。测试 `the_first_round_carries_no_material_hits` 在改动前是红的 |
| S4→S3（顺序调整） | 已落地 | `6405f3b`：先把 `【来源】` 改成 `【候选材料】`，再改提示词——否则中间那个 commit 里提示词和 message 文本对不上。落库判定从「文本前缀」改成「请求第二条」，另加 `debug_assert` 兜形状漂移 |
| S2 | 已落地 | `c9d8926`：三态诚实规则 + 跨语言检索规则；无工具路径补「查不了所以不许断言」；空候选材料的占位符改为「本次没有自动带入材料候选」 |
| S3 | 已落地 | `8b83984`：`SearchMaterial` 的 schema 描述与工具描述写明「用材料原文语言」；空结果的返回文本补「一次没命中不等于材料里没有」 |
| S6 | 已落地 | 本提交：`docs/capabilities.md` 两行（改名后的候选材料行 + 新增的跨语言检索行），状态都留 `半通` |

### 偏差

- **占位符文案**：计划里没写，实现时改了。原文「（没有检索到相关来源）」暗示「搜过且没结果」，
  而这一轮根本没跑材料检索，与 D2 的诚实要求冲突。
- **`NO_TOOLS_CITATION_RULE` 也扩了**：无工具路径（`chat::ask`）没有 `SearchMaterial`，
  不补一句「无法检索，因此不许断言材料没有」，那条路上三态规则落不了地。
- **视图 label 从「检索结果」改成「候选材料」**（计划第 1 条确认项）。

### 未做 / 已知限制

- 多词仍是「精确短语」：`SearchMaterial` 传 `citric cycle`（词序或邻接变了）不命中。
  这是 D4 明确保留的，要动得重新拍板。
- 模型不主动搜时，首轮答案会退化成「候选材料为空 + 通用知识」。这只能在实机里看，
  提示词不是保证。
- 材料命中不再出现在首轮上下文里——这是有意的行为变化，不是回归。

### 验证结果（本地实跑）

| 命令 | 结果 |
|---|---|
| `cargo test -p ueberneon-agent` | 97 passed |
| `cargo test -p ueberneon-storage` | 91 passed |
| `cargo test -p ueberneon-desktop` | 185 + 18 各测试二进制全绿（含 `docs_hygiene`、`capabilities_evidence`） |
| `cargo check -p ueberneon` | 通过（遗留代码未动，仅剩 future-incompat 警告） |

**未验证**：模型在实机上是否真的先搜再答。这只能在应用里问答才能看，
必须由用户做——命令见「验证命令与测试」一节。
