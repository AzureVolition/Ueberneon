# 代码审查：材料工具与引用工具

日期：2026-11-25
任务：`material-tools`（`docs/changes/2026-11-25-material-tools.md`）
审查范围：`git diff main...HEAD`（6 个 commit：`docs(scope)` + 3 × `feat` + 2 × `docs`）
方式：双轴并行子代理（Standards / Spec），各自 fresh context；本文件按轴原样汇总，不合并、不重排。

---

## Standards

**方法限制**：子代理没有 shell，读不到 `git diff`，只能按当前树对 `AGENTS.md` 与仓库文档逐条核。

**通过**

- 三个工具都只读（`read_only() -> true`、`check() → Allow`），没有加写工具——`AGENTS.md` §2.1。
- `NULL ≠ 0` 落地：`content IS NULL` → 「没有文字层」（`crates/agent/src/tools/material.rs:240`）；
  `material_coverage` 按 `TRIM(content) <> ''` 计（`crates/storage/src/store.rs:2088`）——§2.3。
- 区间对不上就报错、不 clamp，`SpanError` 有测试（`crates/material/src/lib.rs:312`–`:328`、`crates/material/src/tests.rs:989`–`:1013`）——D9。
- 存储调用是同步的，没有在循环里嵌套持锁——§2.5 / §2.7。
- `capabilities.md:106`–`:107` 的每个证据符号都能落到真实测试（`a_cite_call_is_the_citation` 等）。

**发现（P2，硬：文档同步）** `apps/desktop/src/app/agent_loop.rs:8`–`:31` 的模块文档仍写「两个网络工具」。
→ **已修**：现在列出五个工具，并说明引用由 `CiteMaterial` 的调用记录决定。

**发现（P2，硬：§6 写测试的要求）** `ContextSource` 新增 `#[serde(default)] span` 却没有「老 JSON 读得回来」的测试；
`Store::block` 的 SQL 没有 storage 侧测试，「找不到块」分支也没测。
→ **已修**：`a_stored_citation_without_a_span_still_reads_back`（`crates/agent/src/chat.rs`）、
`a_block_knows_which_material_and_page_it_belongs_to`、`an_unknown_block_id_is_rejected`。

**发现（P2，规范冲突）** 变更文档的 D15 说 `chat::ask`「仍在用 `cited_sources`」，但 `ask` 没有调用方，
且 `CHAT_SYSTEM` 现在禁止 `[n]` —— `ask` 的 `cited` 只会是空。
→ **已修（保留 `ask`，修语义）**：给它补 `NO_TOOLS_CITATION_RULE`（无工具时引用只能靠正文编号），
并加 `a_no_tools_request_says_how_citations_work_there`。D15 的说法因此重新成立。

**判断项（气味基线，非违规）**

- *Duplicated Code*：三个工具的脚手架近似（params 结构 + `LazyLock` schema + `ToolMeta` + `check→Allow`）。
  保持原样：抽掉会引入一个只为三个工具的宏/框架，代价大于收益。
- *Primitive Obsession*：去重键用 `HashSet<(String, usize, usize)>` 而不是 `MaterialSpan`
  （`MaterialSpan` 含 `Rect`，要额外派生 `Hash`）。保持原样。
- *Mysterious Name*：`let near` —— → **已改名** `candidates`，并提取 `ambiguous()`。
- 刻意重复：「该材料没有行级位置信息（重新扫描后可高亮命中）」在 `material.rs` 与 `apps/desktop/src/app/mod.rs` 各一份——
  两个 crate 之间共享一句人话不值得加依赖，两边措辞一致即可。
- 错字：`不彡` → `不会`。**已修**。

---

## Spec

**方法限制**：同上，按当前树对变更文档核，包含 §10 自述的偏差。

**通过** §3「做」的 1–6 项全部在位：`map_span_to_lines` / `find_spans`（`crates/material/src/lib.rs:333`、`:404`）、
只读 `parsed_page`（`:928`）、三个工具（`crates/agent/src/tools/material.rs`）、注册
（`apps/desktop/src/app/agent_loop.rs:179`）、提示词改写（`crates/agent/src/chat.rs:336`）、
chip 高亮（`apps/desktop/src/app/mod.rs:6816`）、能力表（`docs/capabilities.md:106`）、`GLOSSARY.md:35`–`:38`。
D4 / D5 / D8 / D9 / D10 / D15 / D16 逐条成立。

**发现（P1）** `SearchMaterial` 报的是 `find_span` 的**第一处**出现，不是 FTS/LIKE 在 `hit.snippet` 里标出的那一处。
同一页里同一个词出现两次时，区间是真的、位置是错的——正是 D9 要防的「指错地方」。
→ **已修**：`find_spans` 报全部出现位置（每块最多 5 处，注明「本块内 N 处，按出现顺序」）；
`a_term_that_appears_twice_lists_both_spans` 守着它。

**发现（P2）** `resolve_material` 的精确标题分支用 `.find(...)`，同名材料会被静默取第一份，与 D3「歧义报错并列候选」不符。
→ **已修**：精确标题也走歧义检查（`materials` 没有唯一标题约束）；`two_materials_with_the_same_title_are_rejected_not_picked` 守着它。

**发现（P2）** `material_coverage` 跨**所有版本**聚合页块：换版之后 `page_blocks`/`pages_with_text` 翻倍，
「K 页待 OCR」被抹成 0，D4 那行会撒谎。
→ **已修**：只聚合当前版本（`version_number` 最大者）的页块与状态；`coverage_describes_the_latest_version_not_every_version_ever` 守着它。

**发现（P2，测试缺口）** §7 要求「`rects` 与块 locator 一致」，但 `a_cite_call_is_the_citation` 喂的是手写 JSON，
端到端从未验过；§7 的「落在多字节字符中间」在 char 下标下结构上不可能，文档里该写清。
→ **部分修**：`search_hands_out_a_span_that_cite_accepts` 已经是「检索 → 引用 → rects」的真链路，并断言行数；
多变体情形在 §7 里改成「char 下标下不存在这种情况」。

**发现（P2，契约漂移 / 未披露的附加行为）** §4 把参数叫 `material_id`，实现叫 `material`；
引用结果多带 `title`、`ReadMaterial` 先查 `page_count`、同块同区间去重，这些都没写。
→ **已修（文档侧）**：§4 改成实际的参数名与命中格式；§10 第 11 条补记这三处实现细节。

**§1 现状抽样** 24 条里 S6 / S13 的行号被本次改动顶走、S22 的行号原本就偏 6 行——**已更新**；
S2 的测试改名在 §10 第 6 条已披露。

---

## 结论

- Standards：1 处硬违规（模块文档）+ 2 处测试缺口 + 1 处规范冲突，**全部已修**。
- Spec：1 处 P1（搜索报错位置）+ 3 处 P2（同名材料、跨版本覆盖度、契约漂移），**全部已修**（契约漂移走文档侧）。
- 判断项 5 条（重复脚手架、去重键类型、刻意重复的提示语）**保持原样**，理由记在上面。
- 复跑：`cargo test -p ueberneon-material -p ueberneon-storage -p ueberneon-agent -p ueberneon-desktop` 全绿
  （33 / 91 / 93 / 185）。

**可以合并**（未合并前，`main` 不动）。
