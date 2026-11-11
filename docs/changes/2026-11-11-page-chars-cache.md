# 修回归：扫描页回填后丢失字符框（+ 给 OCR 文本打来源标记）

- 任务 slug：`page-chars-cache`
- 分支：`agent/page-chars-cache`
- worktree：`.worktrees/page-chars-cache`
- 日期：2026-11-11
- 状态：已实现（4 commit，测试全绿）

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

## 3. 评审结论与方案修订（plan-review，2 blocker / 7 concern）

评审否掉了第一版的两个机制，理由成立，记录在此以免下次再犯：

| 评审意见 | 采纳后的动作 |
|---|---|
| `page_chars` + `text_source` 是两个机制解同一个问题；`text_source` 没有生产读者 | 两个都不加 |
| `page_chars` 走 `load_ocr_page` → 经 `prepare()`，会在源签名变化时 `remove_dir_all` 并抢全局锁，「只读缓存」是错的 | 不引入这个 trait 方法 |
| 文字层分支新增可失败步骤却未写失败语义 | 方案里不再改文字层分支 |
| 「字符几何是页面派生数据」与「由 OCR provider 提供」自相矛盾；文字层页面的字符几何其实已有 `pNNNN.chars.json` | **把 `PageText.chars` 删掉**：一个数据只有一个拥有者 |
| 回归测试用假 provider 证明不了真实链路（1-based/0-based、`source_path` 取错就永远未命中） | 真实链路的断言放到 `reader` 侧（读缓存→字符），不依赖模型 |

### 修订后的根因判断

字符几何和文本是**两种数据、两个使用方**：

- **文本 + 行几何** → 内容侧（检索、引用、Agent），由 `material::page_text` 负责，落在 `document_blocks`；
- **字符级几何** → 渲染侧（命中测试、选区），由阅读器的页面缓存 `pNNNN.ocr.json` 负责。

上一轮 B 把字符几何塞进 `PageText`，于是它只在「OCR 分支」有值；页块一回填，
`page_text` 就走文字层分支返回空 chars，字符盒永久丢失。**错误的抽象，不是漏写的分支。**

所以修法是**删**而不是加：`PageText` 不再承载字符几何，字符几何回到页面缓存这一侧。

## 4. 目标与验收标准

### 目标

- `PageText` 去掉 `chars` 字段；`OcrPageProvider` 只产出「文本 + 行几何」。
  断言：`crates/material` 内不再出现 `PageChar`。
- 阅读器取字符盒重新走 reader 自己的路径（`reader::ocr_page`，缓存优先），
  与 `page_text`（文本/回填）各管一件事。
- 回归验收：同一扫描页连续两次加载，第二次仍拿到非空字符盒（缓存命中，不跑推理）。

### 失败语义（写死，不许实现时临时发挥）

- **字符路径失败**（无模型、OCR 报错、缓存损坏）：只是这一页没有字符盒
  —— 页面照常显示、`page_text` 照常补文本。不允许因为它让页面加载返回错误。
- **文本路径失败**：`page_text` 返回 `Err`，由调用方记日志；不静默吞。
- 文字层分支不加任何新的可失败步骤（保持今天「纯 DB + JSON」的成功域）。

### 非目标

- 不做 `text_source` 来源标记、不做「按来源重跑 OCR」策略。
  理由：它没有生产读者（`PageText::source` 目前只有构造点写、测试读）；
  真需要时，正确做法是让构造器强制传来源，而不是加一个默认为 `TextLayer` 的字段。
- 不改 `document_blocks` schema、不加 migration、不改缓存版本。
- 不改字符框生成算法、不改阅读器命中测试与选区逻辑。

## 5. 计划步骤（每步一个 commit）

### Step 1 `refactor(material)`: PageText 只描述文本与行几何

- 删除 `PageChar`，`PageText` 去掉 `chars`。
- 模块注释写清边界：「字符级几何不在这里，由页面缓存/阅读器提供」。
- 调整既有测试（`page_text_*`）：去掉 `chars` 断言，保留文本/行几何/不重复 OCR 的断言。

### Step 2 `fix(desktop)`: 阅读器恢复字符盒路径

- `app` 的扫描页处理拆成两件：
  1. 字符盒：`reader::ocr_page(...)`（缓存优先）→ `scale_page_chars`；
  2. 文本：`service.page_text_with_doc(...)`（负责回填）。
- 失败语义按 §4 写死：字符路径 `ok()?` 式退化，文本路径记日志。
- 不给 reader 加新方法——`ocr_page` 已存在。

### Step 3 `test(desktop)`: 覆盖真实链路（不需要模型）

- `reader` 单测：`page_cache::save_ocr_page` 写入第 3 页的字符几何 →
  `reader::ocr_page(..., page_no=3)` 返回同样的字符且 `lines` 非空；
  换一页（无缓存）返回 `None`。这同时锁住 1-based/0-based 换算。
- material 侧保留「页块非空时不再问 OCR」的契约测试（已有）。

### Step 4 `docs`: 同步

- `docs/refactor-plan.md` §18.2/18.3、`docs/prd-v1-alignment.md` §六 证据。
- 本文件 §执行记录：写入这次回归的因果、评审结论、以及「字符几何归渲染侧」这条边界。

## 6. 涉及文件

| 文件 | 改动 |
|---|---|
| `crates/material/src/page_text.rs` | 删 `PageChar`、`PageText.chars`；注释写明边界 |
| `crates/material/src/lib.rs` | `page_text`/provider 合并逻辑相应简化 |
| `crates/material/src/tests.rs` | 调整假 provider 与断言 |
| `apps/desktop/src/reader.rs` | provider 不再组装 chars；新增缓存→字符的测试 |
| `apps/desktop/src/app/mod.rs` | 恢复 `reader::ocr_page` 取字符盒 + `page_text` 取文本 |
| `docs/refactor-plan.md`、`docs/prd-v1-alignment.md` | 状态与证据 |

无 migration，无新依赖，无新增 trait 方法。

## 7. 风险与回滚

| # | 风险 | 对策 |
|---|---|---|
| R1 | 两次调用（字符 + 文本）多一次 DB/JSON 读 | 都在页加载的后台线程；字符路径缓存优先，不跑推理；文本路径本来就要查页块 |
| R2 | 删 `PageText.chars` 影响其他使用方 | 全仓只有 app、reader provider、material 测试三处读，一次性改完，编译期就会暴露遗漏 |
| R3 | 回归没修好 | Step 3 的单测直接断言「缓存命中仍拿到字符盒」 |
| R4 | 边界又被后来的改动破坏 | 在 `page_text.rs` 与 `reader.rs` 各写一句「字符几何归渲染侧」，docs 同步 |

回滚：`git revert` 三个 commit。

## 8. 验证

```bash
cargo fmt  -p ueberneon-material -p ueberneon-desktop
cargo test -p ueberneon-material
cargo test -p ueberneon-desktop --bin ueberneon-desktop
cargo test -p ueberneon-desktop --test page_ocr_smoke --test page_ocr_citation
cargo check -p ueberneon
```

## 9. 执行记录

### commit

| commit | 内容 |
|---|---|
| `b663fc5` | `docs(scope)` 第一版计划（两个机制，被评审否掉） |
| `be30da6` | `docs(scope)` 按评审结论修订（改为删抽象） |
| `68f18aa` | `refactor(material)` `PageText` 删 `chars` / `PageChar` |
| `a28de2f` | `fix(desktop)` 字符盒回到渲染侧 + `ocr_page_chars` 可测落点 + 回归测试 |
| 本提交 | docs：refactor-plan §18、prd §六、§执行记录 |

评审报告：`docs/reviews/2026-11-11-page-chars-cache-plan.md`（2 blocker / 7 concern / 2 suggestion）。

### 与计划的偏差

1. **评审前两个目标（`page_chars` + `text_source`）全部取消**，改为删 `PageText.chars`。
   评审给的两条 blocker 站得住：两个机制解同一个问题、`text_source` 没有生产读者。
2. 评审的 #10 让我发现另一件事：`page_chars` 走 `load_ocr_page` → 经 `prepare()`，
   会 `remove_dir_all` + 抢全局锁，「只读缓存」是错的说法。这也是我放弃它的原因之一。
3. **多加了一步计划里没有的**：`reader::ocr_page_chars`。理由是要修的行为
   （「回填后字符盒还在吗」）原先内联在 UI 加载闭包里，任何测试都够不着；
   评审 #7 说的正是这一点。把它抽成函数后，回归测试不依赖模型即可断言。
4. 失败语义按 §4 落地：字符路径拿不到 → 空（页面照常渲染）；文本路径 → `Err` 逐层上报，
   UI 记日志。没有新增静默吞错点。

### 测试

```
cargo test -p ueberneon-material                        20 passed
cargo test -p ueberneon-desktop --bin ueberneon-desktop 73 passed
cargo test -p ueberneon-desktop --test page_ocr_smoke        3 passed
cargo test -p ueberneon-desktop --test page_ocr_citation     1 passed
cargo check -p ueberneon-desktop / -p ueberneon               通过
```

回归测试 `cached_ocr_geometry_comes_back_without_a_model` 断言：缓存里有第 3 页的
字符几何（1-based 写入）时，`ocr_page` 与 `ocr_page_chars` 都能取到，且坐标按显示宽度
缩放；换成没有缓存的第 4 页返回空——同时锁住 1-based/0-based 换算。

### 未做

- **来源标记**（`text_source`）按评审意见删除，等有真实读者（例如回答里标注
  「本页文字来自 OCR」）再单独做，且届时让构造器强制传来源，而不是给默认值。
- 没有 UI 手动验证（需要 GPUI 窗口）。修复点已由上述单测覆盖；
  按 `AGENTS.md` 的口径，这条能力标 `✅` 的依据是单测而不是手工点一遍。
