# 修回归：扫描页回填后丢失字符框（+ 给 OCR 文本打来源标记）

- 任务 slug：`page-chars-cache`
- 分支：`agent/page-chars-cache`
- worktree：`.worktrees/page-chars-cache`
- 日期：2026-11-11
- 状态：**计划阶段，待 plan-review**

---

## 1. 问题（来自上一轮的自动评审）

`docs/reviews` 之前没有记录，这里是评审原文的转述：

> 计划把 OCR 文本写进 `document_blocks.content`，**没有来源标记**；
> 而且字符几何被建模成「OCR 这种来源的属性」，不是「页面的属性」。

我核对代码，确认是**main 上现存的回归**（不是理论风险）：

| 步骤 | 位置 | 行为 |
|---|---|---|
| 1 | `apps/desktop/src/app/mod.rs:3237` | 只有 `!text.chars.is_empty()` 时才设字符盒 |
| 2 | `crates/material/src/lib.rs:595` | 文字层分支返回 `chars: Vec::new()` |
| 3 | `crates/material/src/lib.rs`（`page_text_with_doc` 第 1 步） | 页块有内容就直接返回，**不再问 provider** |

序列：

- **第一次打开扫描页**：`page.chars` 为空 → `page_text` → 页块为空 → provider 跑 OCR
  → 返回字符盒 → 写入页块 + 字符缓存 `pNNNN.ocr.json`。此时可选中。
- **第二次打开同一页**：`page.chars` 仍为空（没有文字层）→ `page_text` → 页块**已有内容**
  → 走文字层分支 → `chars` 为空 → 字符盒一个也没有；OCR 字符缓存因为页块短路，
  根本不会被读到。

**结论：一页被 OCR 过一次之后，再打开就不可选中、不可引用了。**

## 2. 根因（设计层，不是笔误）

1. `PageText.chars` 只在 OCR 分支有值 → 字符几何被当成了「来源的属性」。
   实际上字符几何是**页面的派生数据**，来源换不换都该在。
2. `document_blocks.content` 无法区分「文字层」和「OCR 补的文本」。
   `page_text` 因此会把 OCR 页报成 `PageTextSource::TextLayer`（撒谎），
   而且「content 非空」同时扮演了「不要再 OCR」和「不回填」两个判据，
   以后想重跑 OCR 就没有把手。

## 3. 目标与验收标准

### 目标 A：字符几何与文本来源解耦

- `OcrPageProvider` 增加 `fn page_chars(&self, req) -> Option<Vec<PageChar>>`（默认 `None`），
  语义是「**只读缓存的字符几何，不跑推理**」。
- `MaterialService::page_text_with_doc` 在选定文本后，若 `chars` 为空则补问
  `page_chars`。文本来源与字符几何各归各。
- desktop provider 实现为读 `page_cache::load_ocr_page`（命中即返回，不渲染、不推理）。

**验收**：同一页连续调两次 `page_text`，第二次仍拿到非空 `chars`（回归测试）。

### 目标 B：给块打来源标记

- `SourceLocator::Pdf` 增加 `#[serde(default)] text_source: TextSource`，
  `TextSource { TextLayer, Ocr }`，默认 `TextLayer`（老数据兼容）。
- 回填时写 `Ocr`；`page_text` 据此如实返回 `PageTextSource`。
- 不改数据库 schema：标记活在 `locator_json` 里，旧 JSON 因为 `serde(default)` 照常可读。

**验收**：老 locator JSON（没有该字段）仍能反序列化；回填后 `page_text.source == Ocr`。

### 非目标（明确不做）

- **不做「按来源重跑 OCR」的策略**（例如 source==ocr 时允许覆盖）。理由：先有标记，
  再谈策略；这一轮不引入新的覆盖规则，避免又长出一条没人用的分支。
- 不动 `document_blocks` schema、不加 migration。
- 不改 OCR 模型、不改字符框算法、不改缓存版本（缓存内容没变）。
- 不改阅读器渲染/选区逻辑（`hit_test` 等）：它已经按 `page.chars` 工作，问题在上游没给。

## 4. 计划步骤（每步一个 commit）

### Step 1 `feat(material)`: 字符几何与文本来源解耦 + 来源标记

- `page_text.rs`：新增 `TextSource`、`OcrPageProvider::page_chars`（带默认实现）。
- `lib.rs`：`SourceLocator::Pdf` 加 `text_source` 字段 + `pdf_page_with_lines` 保持默认值，
  新增 `with_text_source(..)` 构造；`page_text_with_doc` 合并 chars + 如实返回 source。
- 测试（`crates/material/src/tests.rs`）：
  - `page_text_keeps_char_geometry_after_backfill`：假 provider，第一次由 `ocr_page` 给
    chars，第二次只能靠 `page_chars` —— 两次都必须非空。**这就是回归测试。**
  - `page_text_reports_ocr_source_for_backfilled_blocks`
  - `old_locator_without_text_source_still_deserializes`

### Step 2 `feat(desktop)`: provider 提供缓存字符几何

- `reader::ReaderOcrProvider` 实现 `page_chars`：`page_cache::load_ocr_page` → `PageChar`。
- 测试：对已缓存的扫描页调 `page_chars` 拿到非空且**不触发** `ocr_page`（模型未装时
  也能构造：先跑一次 OCR 落缓存，再删掉 provider 的推理路径？不可行——改为断言
  `page_chars` 在无缓存时返回 `None`、有缓存时返回与缓存一致的字符）。

### Step 3 `docs`: 同步

- `docs/refactor-plan.md` §18.2/18.3 记录，`docs/prd-v1-alignment.md` §六 补证据。
- 本文件 §执行记录。

## 5. 涉及文件

| 文件 | 改动 |
|---|---|
| `crates/material/src/page_text.rs` | `TextSource`、`page_chars` 默认方法 |
| `crates/material/src/lib.rs` | `SourceLocator::Pdf.text_source`、`page_text_with_doc` 合并逻辑 |
| `crates/material/src/tests.rs` | 3 条测试（含回归测试） |
| `apps/desktop/src/reader.rs` | provider 的 `page_chars` 实现 + 1 条测试 |
| `docs/refactor-plan.md`、`docs/prd-v1-alignment.md` | 状态与证据 |

无 migration，无新依赖。

## 6. 风险与回滚

| # | 风险 | 对策 |
|---|---|---|
| R1 | `SourceLocator` 加字段破坏既有 locator JSON | `#[serde(default)]` + 显式老数据测试；`Pdf { .. }` 的 match 已全部用 `..`（已核对 4 处） |
| R2 | `page_chars` 被误用成「跑一次 OCR」 | 默认实现返回 `None`，prompt/注释写死「只读缓存」；desktop 实现只读 JSON |
| R3 | 第二次打开仍丢字符（回归没修好） | 回归测试直接断言「两次调用 chars 都非空」 |
| R4 | 页块被删/缓存被清时不一致 | `page_chars` 返回 `None` 时保持今天的行为（无字符），不引入新的静默失败路径 |

回滚：`git revert` 两个 commit。`text_source` 字段是 additve，回滚后旧代码读新 JSON
会忽略该字段（serde 默认忽略未知字段）。

## 7. 验证

```bash
cargo fmt  -p ueberneon-material -p ueberneon-desktop
cargo test -p ueberneon-material
cargo test -p ueberneon-desktop --bin ueberneon-desktop
cargo test -p ueberneon-desktop --test page_ocr_smoke --test page_ocr_citation
cargo check -p ueberneon
```

## 8. 执行记录

（实现后填写）
