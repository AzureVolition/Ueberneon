# 引用治本：行几何带字符区间，两种顺序并存

worktree：`.worktrees/cite-single-source`　分支：`agent/cite-single-source`

日期：2026-11-26

## 目标与验收标准

**目标**：`CiteMaterial` 在任何有文字层的 PDF 上都成功；行几何对不上不再是否掉引用的理由。

**问题**：同一页有两份派生文本，顺序不同（正文＝PDFium 取文流，行几何＝按坐标重排），
引用映射要在两者之间换算字符下标，真实 PDF 里 96% 对不上，于是引用整条被拒。

**验收标准**：

1. 正文与行几何仍是两种顺序，引用按「每行自带的字符区间」求交即可落位。
2. `tests/fixtures/sample-searchable.pdf`（正文与几何顺序相反）引用成功、`rects` 非空。
3. 真实库 Lehninger 重解析后：每页中段抽样映射 **5305/5305 成功**（实测见下）。
4. 没有行几何的材料（网页快照）与老派生层都能产生引用，只是不高亮。
5. 三个 crate 的测试全绿。

## 旧世界是怎么做的（用户问，先答）

旧世界的链路（`src/pdf/mod.rs`、`src/tools/internal/read_book.rs`、`src/quote_locator.rs`）：
`pages/NNNN.md` 是取文流顺序（`src/pdf/mod.rs:452`），叠加层按坐标重排（`src/pdf/mod.rs:200-265`），
搜索只返回**行号**（`read_book.rs:210-217`），`line_word_ids()` 拿这个行号直接去叠加层取词 id
（`read_book.rs:357-378`，**不比文本、不校验**），`CiteBook` 再重建叠加层、按 id 切片、
越界用 `min(len-1)` 截断（`quote_locator.rs:52-56`）。

所以旧世界同样有两份不同顺序的文本，它「完成度很高」的实质是**从不失败**：页码在取文流里靠前的
页面（Lehninger 4322 个块）md 行号整体错一行 → 高亮落在相邻那行。差一行肉眼几乎看不出。
**不是可以回退的答案。**

## 范围 / 非目标

**范围内**：行几何与正文的对应关系、引用映射、无几何时的降级、重新解析入口、测试与文档。

**非目标**：改正文顺序（多栏靠取文流才读得通）、列检测、批量自动重建（走材料页显式按钮）、
阅读器渲染与命中列表排序。

## 现状核对（都核过）

| # | 现状 | 证据 |
|---|---|---|
| V1 | 正文＝`doc.page_text()`（取文流） | `crates/material/src/lib.rs`（旧 `:679`）、`crates/pdf/src/lib.rs:585` |
| V2 | 行几何＝按坐标重排再分组 | 旧 `page_lines`（`crates/material/src/lib.rs:183-192`） |
| V3 | 引用映射靠两份文本逐字比对；对不上整条拒绝 | 旧 `map_span_to_lines` `:379`（`OutsideLines`） |
| V4 | 拒绝后没有降级：`rects` 本来可选 | `chat.rs:512-515`、`app/mod.rs:6796-6812` 在 rects 空时跳页 |
| V5 | 网页快照没有行几何 | 库里「园林设计」884 块全是 `html` 定位 |
| V6 | `parser_version` 从来是 NULL | 旧 `:1225-1227` 传 `None`；库里 `processing_runs` 全空 |
| V7 | agent 侧 fixture 用 `lines.join()` 同时造正文与几何，永远对齐 | 旧 `crates/agent/src/tools/material.rs` 的 `material()` |
| V8 | 仓库自带 fixture 已复现 | `sample-searchable.pdf`：正文 `Hello OCR 你好 123`，几何第一行却是 `scanned fixture` |

实跑证据：2026-11-26 那次问答里 `CiteMaterial` **6 次全失败**（`区间与行几何对不上`），
`agent_messages.citations_json` 全库 0 条非空；Lehninger 对齐率 188/5064（3.7%）。

## 决策（用户选定：方案 B「行带索引」）

| # | 决策 | 为什么 |
|---|---|---|
| D1 | **两种顺序都保留**：正文＝取文流（检索/下标/模型输入），行几何＝坐标（高亮）；每行带 `ranges` 记它在正文里的字符区间 | 两种顺序各自都对。逼成一种就会牺牲多栏可读性或「行列表＝视觉顺序」。区间是那张翻译表 |
| D2 | 引用映射按 `ranges` 求交；区间缺失报 `StaleLines` | 不再比对字符串，也就不再「碰巧才对」 |
| D3 | 几何**可选**：`NoLines` / `StaleLines` 时照常记录引用，`rects` 为空，返回里带 `note` 说明为什么不高亮 | 网页快照、未 OCR 页、老派生层没有几何；拿不到几何不该否掉引用这个事实 |
| D4 | `parser_version` 落真值 `pdfium-stream-ranges-1` | 之前是 NULL，连「派生层过期」都判断不了 |
| D5 | 老派生层走**重新解析**（材料页「重新解析」按钮），不自动重建 | 重解析成本用户已确认不用考虑，但几十秒的 CPU 不该在启动时悄悄跑 |
| D6 | 重解析保留 **OCR 补写的页**（AGENTS 2.2 例外） | 那是花钱买来的结果，重解析不会再产出来 |

## 计划步骤与落点

| 步 | 做什么 | 提交 |
|---|---|---|
| S1 | `crates/pdf`：`page_chars()` 一次遍历返回「字符 + 正文下标 + 字符盒」；`page_text` / `page_text_chars` 退化成它的视图 | `2e72d29` |
| S2 | `crates/material`：`page_text_and_lines()` 一次产出正文与行几何，每行附 `ranges`；`trim_page_text` 同步挪区间；`map_span_to_lines` 按区间求交；`PARSER_VERSION` 落地 | `2e72d29` |
| S3 | `crates/agent`：`CiteMaterial` 在 `NoLines` / `StaleLines` 时降级但不失败；fixture 改成真实形状（正文以页码开头） | `5ebd47c` |
| S4 | `crates/material` + `crates/storage`：`MaterialService::reparse`（收下旧正文 → 丢弃旧 run → 重解析 → 补回 OCR 页）；`store.material(id)` | `d4a31c7` |
| S5 | `apps/desktop`：材料页「重新解析」按钮（后台线程 + 进度），OCR 行几何补空 `ranges` | `563852b` |
| S6 | 文档：本文件、`docs/decisions/0006-line-ranges.md`、`docs/capabilities.md` | 本提交 |

## 测试

| 测试 | 断言 | 改之前 |
|---|---|---|
| `every_non_blank_char_in_the_text_belongs_to_a_line` | 四个 PDF fixture 每一页：正文里每个非空白字符都在某行区间内 | 没有区间，必红 |
| `a_page_whose_stream_order_differs_from_its_visual_order_still_maps` | `sample-searchable.pdf`：正文以 `Hello OCR` 开头、几何第一行是 `scanned fixture`，引 `scanned` 落到第 0 行 | 报 `OutsideLines` |
| `a_footer_drawn_first_is_still_mapped_to_its_own_line` | 页码在取文流最前的页：引页码落最后一行、引正文落第一行 | 必红 |
| `trim_keeps_line_ranges_aligned` | 页首空白被 trim 时区间跟着挪 | 无此能力 |
| `a_page_whose_footer_comes_first_is_still_citable` | agent fixture（正文以页码开头）引用拿到 rects | 报 `OutsideLines` |
| `a_citation_without_lines_still_lands` | 网页快照块引用成功、rects 空、note 说明 | 报 `NoLines` |
| `a_citation_on_stale_lines_keeps_the_reference` | 老 locator 引用成功、note 提示重新解析 | 报 `OutsideLines` |
| `reparse_fills_the_line_ranges_back_in` | 老 locator 重解析后区间补回且能映射 | 无 reparse |
| `reparse_keeps_ocr_text` | OCR 补写的页重解析后正文不变 | 无 reparse |
| `reparse_refuses_a_web_snapshot` | 网页快照拒绝重解析并说清原因 | 无 reparse |
| `reparse_needs_an_open_material_and_refuses_a_running_parse` | 没选材料 / 正在解析时的两条前置条件都说话 | 无按钮 |

## 验证结果（本地实跑）

| 命令 / 检查 | 结果 |
|---|---|
| `cargo test -p ueberneon-pdf` | 通过 |
| `cargo test -p ueberneon-material` | 40 passed |
| `cargo test -p ueberneon-agent` | 100 passed |
| `cargo test -p ueberneon-desktop` | 187 passed（含 docs_hygiene / capabilities_evidence） |
| `cargo check -p ueberneon` | 通过 |
| 真实库 Lehninger 重解析（`PROBE_PDF=… cargo test -p ueberneon-material --test real_library_probe -- --ignored`） | 5405 页 / 5405 块 / 29.0s；有正文 5378 页；**每页中段抽样映射 5305 成功 / 0 失败**；未覆盖字符 4493 / 5717796（0.08%，都是没有字符盒的字形）；整页全覆盖 3018 页 |

**未验证**：实机上「点重新解析 → 再问一次 → chip 能点开并高亮」这条人眼链路，只能由用户做。

## 已知限制 / 未做

- 没有字符盒的字符（旋转文字、被裁掉的字形）不落在任何行里；引用正好落在这些字符上时降级成不高亮。
  真实库里占 0.08%。
- OCR 补写的页没有字形下标 → 区间为空，引用只跳页。要给它们高亮得让 OCR 后端同时吐字形序号。
- 网页快照（`Html` locator）永远没有行几何，走降级路径。
- 老派生层在你点「重新解析」之前一直是降级状态；没有自动重建。
