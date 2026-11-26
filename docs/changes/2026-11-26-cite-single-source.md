# 引用治本：一页只留一份派生顺序，旧材料全部重解析

worktree：`.worktrees/cite-single-source`　分支：`agent/cite-single-source`

日期：2026-11-26

## 目标与验收标准

**目标**：`CiteMaterial` 在任何有文字层的 PDF 上都成功；重建后整个库的块 100% 对得上行几何。

**问题**：同一页有两份派生文本，顺序不同（正文＝pdfium 取文流，行几何＝按坐标重排），
引用映射要在两者间校对，真实 PDF 里 96% 对不上，于是引用整条被拒。

**验收标准**：

1. 每一页：块正文与「行几何拼串」（去空白后）逐字相同——由构造保证，不是抽样。
2. `tests/fixtures/sample-searchable.pdf`（今天正文与几何顺序相反）引用成功、`rects` 非空。
3. Lehninger 重解析后 5064 块全对齐（实测数字写回本文档）。
4. 没有行几何的材料（网页快照）也能产生引用，只是不高亮。
5. `cargo test -p ueberneon-material -p ueberneon-agent -p ueberneon-desktop` 全绿。

## 旧世界是怎么做的（用户问，先答）

旧世界的链路（`src/pdf/mod.rs`、`src/tools/internal/read_book.rs`、`src/quote_locator.rs`）：

| 步 | 做什么 |
|---|---|
| 1 | `pages/NNNN.md` ＝ `doc.page_text()`（**取文流顺序**，`src/pdf/mod.rs:452`） |
| 2 | 叠加层 `OverlayLine{words}` ＝ 按坐标重排（`src/pdf/mod.rs:200-265`，word 按 left 排序） |
| 3 | 搜索在 md 上打分，命中带**行号**（`read_book.rs:210-217`） |
| 4 | `line_word_ids()` 用**同一个行号**去叠加层取词 id 区间（`read_book.rs:357-378`）——不比文本、不校验 |
| 5 | `CiteBook(page,start_id,end_id)` → 重新打开 PDF、重建叠加层、`words[start..=end]` 取并集出 rects（`quote_locator.rs:80-110`） |

所以旧世界确实也有两份不同顺序的派生文本（1 与 2）。它「完成度很高」的原因不是做对了，而是
**它从不会失败**：

- 第 4 步把 md 行号当叠加层行号用；
- `locate_ids_in_overlay` 越界用 `min(len-1)` 截断（`quote_locator.rs:52-56`）；
- 结果：页码/页眉在取文流里靠前的页面（Lehninger 4322 个块），md 行号整体错一行 →
  **高亮到相邻的那一行**。差一行，肉眼几乎看不出，于是体感是「引用都能点、都能跳、都有高亮」。

结论：旧世界不是可以回退的答案——它是把「错」换成了「不报错」。我们这次要做的是让顺序**真的同一份**。

## 范围 / 非目标

**范围内**：PDF 页的派生层（正文与行几何同源）、`parser_version` 落地、重建入口、无几何时的降级引用、
测试与文档。

**非目标**：

- 不做列检测、不重排正文（正文保持 pdfium 取文顺序：多栏页面靠它才读得通）。
- 不引入 `ranges` 之类的跨坐标系映射（顺序统一后不再需要）。
- 不动阅读器渲染、搜索命中列表排序、Materials 之外的派生层（HTML 快照维持无行几何）。

## 现状核对（都核过）

| # | 现状 | 证据 |
|---|---|---|
| V1 | 正文＝`doc.page_text()`（取文流） | `crates/material/src/lib.rs:679`、`crates/pdf/src/lib.rs:565` |
| V2 | 行几何＝`page_lines()`，内部把字形**按坐标重排**再分组 | `crates/material/src/lib.rs:168`、`:183-192` |
| V3 | 引用映射靠两份文本比对，不一致就整条拒绝 | `crates/material/src/lib.rs:333-382`（`OutsideLines` `:379`） |
| V4 | 拒绝后无降级：`rects` 本来可选 | `crates/agent/src/tools/material.rs:184-186`；`chat.rs:512-515`、`app/mod.rs:6796-6812` 在 rects 空时只跳页 |
| V5 | 网页快照没有行几何（locator=`Html`） | `crates/material/src/lib.rs:118-121`；库里「园林设计」884 块全是 html |
| V6 | `parser_version` 从来是 NULL（违反 AGENTS 2.2 的「必须非空」） | `crates/material/src/lib.rs:1225-1227` 传 `None`；库里 `processing_runs` 全空 |
| V7 | 测试 fixture 的正文是用行几何拼的，永远对齐 | `crates/agent/src/tools/material.rs`（`lines.join("\n")` 同时造两者） |
| V8 | 仓库自带的真实 fixture 已经复现 | `tests/fixtures/sample-searchable.pdf`：正文 `Hello OCR 你好 123\r\nscanned fixture`，几何顺序相反 |

实跑证据（`~/.ueberneon/knowledge-os/.app/database.sqlite`）：一次问答里 `CiteMaterial` 6 次**全失败**，
`citations_json` 全库 0 条非空；Lehninger 对齐率 188/5064（3.7%），4857 个不对齐块里
2592 只是页码挪位、1998 小错位、267 多栏重排。

## 决策

| # | 决策 | 为什么 |
|---|---|---|
| D1 | **唯一顺序 = pdfium 取文顺序**：行按取文顺序分组（不重排），正文就是这些行按序拼起来 | 正文保持今天的字符串（检索行为零变化）；多栏页面的正文顺序仍然正确；行几何不再需要与正文「校对」，因为它们是同一串字形切出来的 |
| D2 | **一次抽取产出 `(text, lines)`**，`map_span_to_lines` 的比对保留为守卫（此时恒成立，坏了立刻响） | 让「两份文本」这种结构不可能再出现 |
| D3 | `parser_version` 落真值（`pdfium-stream-lines-1`），并按版本重建 | 现在全是 NULL，连「派生层过期」都判断不了（V6） |
| D4 | 重建走**材料页的显式按钮**，不在启动时自动跑 | 5000 页的书重解析要几十秒；自动重建会在用户不知情时改库、占 CPU。用户已知「重解析成本不用考虑」，但**知情**仍然要给 |
| D5 | 重建**不覆盖 OCR 补写的块**（AGENTS 2.2 例外） | OCR 结果是花钱买来的；页块 content 非空且无文字层 → 跳过 |
| D6 | 无行几何的材料**降级引用**：仍记 `block+span`，rects 空，只跳页，并在工具返回里说清 | 网页快照（884 块）、未 OCR 页永远没有行几何；不做这条它们永远引不了 |

## 计划步骤

| 步 | 做什么 | 落点 |
|---|---|---|
| S1 | 新增 `page_text_and_lines(doc, page)`：一次取字形，按取文顺序切行（行内按出现顺序，不排序），返回 `(text, lines)`；`page_lines` 退化成它的包装或删除 | `crates/material/src/lib.rs:168`、`:679` |
| S2 | `PdfParser` 用它同时产出块正文与 locator；`parser_version` 写 `pdfium-stream-lines-1` | `crates/material/src/lib.rs:662-702`、`:1225` |
| S3 | `MaterialService::reparse(material_id)`：删掉该材料旧 run 的块、重解析文字层、跳过 OCR 块、重建 FTS | `crates/material/src/lib.rs`、`crates/storage/src/store.rs` |
| S4 | 材料页加「重新解析」按钮（显示当前 parser_version 是否过期） | `apps/desktop/src/app/mod.rs`、`pages/materials.rs` |
| S5 | `CiteMaterial` 降级分支：`NoLines` / `OutsideLines` → 记引用但 rects 空，返回「引用已记录，此处无法高亮」 | `crates/agent/src/tools/material.rs:184`、`:355` |
| S6 | 测试与文档（见下） | 三 crate + `docs/` |

## 测试（都要在 bug 形状下会红）

| 测试 | 断言 | 今天为什么红 |
|---|---|---|
| `a_page_keeps_one_order_for_text_and_lines` | 五个 PDF fixture 的每一页：`text` 去空白 == 行几何拼串去空白 | 今天两者顺序不同（V8） |
| `a_stream_order_page_is_still_citable` | 导入 `sample-searchable.pdf` → `SearchMaterial` → `CiteMaterial` 成功、rects 非空 | 今天 `OutsideLines` |
| `reparse_brings_an_old_block_back_in_line` | 造一个「旧 parser 版本」的块 → `reparse` → 正文与行几何一致、parser_version 变了 | 今天没有 reparse |
| `reparse_keeps_ocr_text` | OCR 补写的页块在 reparse 后正文不变 | 今天没有 reparse |
| `a_citation_without_lines_still_lands` | 网页快照块（无 lines）→ 引用成功、rects 空、chip 跳页 | 今天 `NoLines` 报错 |

## 风险 / 回滚

| 风险 | 处理 |
|---|---|
| 取文顺序切行在个别 PDF 上把两栏拼成一行（rect 变宽、正文两侧交错） | 只影响高亮框与那一行的文本；正文顺序不变。真实库抽样里统计这种页的占比，超阈值就停下讨论列检测 |
| 重建覆盖 OCR 文本 | S3 的跳过规则 + `reparse_keeps_ocr_text` 守着 |
| 重建中途失败留下半套块 | 先删后写放在同一个 run 里；失败时该材料标 `failed`（`processing_runs.status`），不静默 |
| 回滚 | 每次重建都新建 run，旧 run 的 `parser_version` 留在库里；revert 代码后重新解析即可回到旧行为（旧块被新块替换） |

## 验证命令与测试

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/cite-single-source
cargo fmt -p ueberneon-material -p ueberneon-agent -p ueberneon-desktop
cargo test  -p ueberneon-material
cargo test  -p ueberneon-agent
cargo test  -p ueberneon-desktop
```

**真实库验证（实现后必做，只读 + 临时库）**：用新解析器把 Lehninger 导入临时工作区，
统计对齐率并抽样 20 个 `SearchMaterial` 区间跑 `map_span_to_lines`，把数字写进本文档。

**人工验证（只能由用户做）**：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/cite-single-source
scripts/dev-desktop.sh
```

① 库里点「重新解析」Lehninger（等它跑完）；② 中文问中心法则；③ 确认 chip 出现、点开跳到正确页、
那几个字被高亮。

## 待你拍板的决策点

1. **D1 唯一顺序 = 取文顺序**（正文不变、多栏可读）——确认？
2. **D3/D4 `parser_version` 落地 + 材料页显式「重新解析」按钮**（不自动重建）——确认？
3. **D6 无几何降级一起做**——确认？
