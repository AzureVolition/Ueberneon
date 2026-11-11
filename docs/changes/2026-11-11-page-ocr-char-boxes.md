# 页面 OCR：字符框精度 + 引用兼容（性能不退化）

- 任务 slug：`page-ocr-char-boxes`
- 分支：`agent/page-ocr-char-boxes`
- worktree：`.worktrees/page-ocr-char-boxes`
- 日期：2026-11-11
- 状态：已实现（7 commit，测试全绿）

---

## 0. 用大白话说明这次要干什么

扫描版 PDF 没有文字层，所以现在有三个毛病：

1. **选中位置歪**：OCR 只知道自己认出了「一行字」和这一行在页面上的大框，不知道每个字在哪。
   现在的做法是把行宽除以字数平均分——点「m」高亮在「i」上。
2. **认出来的字用不上**：阅读器为了「能选中」把识别结果写进了一个旁路缓存
   （`pNNNN.ocr.json`），**数据库里那一页仍然是空的**。于是全文检索搜不到扫描页、
   命中无法高亮、Agent 也读不到、无法引用。
3. **没法判断准不准**：没有行级文本 + 行级几何（`SourceLocator::Pdf.lines`）就进不了
   引用管线，只能靠眼睛看。

这次改动就是：**让 OCR 的结果和 PDF 自带文字层产出「一模一样结构」的数据**
（行文本 + 行矩形 + 每个字的矩形），然后走同一条管线。既修选中精度，也让扫描页变成
「可检索、可引用、Agent 可读」的一等公民。

性能上的三条硬约束（见 §3）：

- **不增加推理次数**：仍是 det→cls→rec 各跑一次，字符位置是从 rec 已有的输出里算出来的。
- **不改成导入时 OCR**：一本 300 页扫描件导入时全量 OCR 要十分钟以上，用户会以为卡死。
  只在「读这一页」时 OCR，结果落盘复用。
- **不重复 OCR**：缓存命中零推理；缓存带版本号，算法升级后自动重跑一次。

---

## 1. 目标与验收标准

### 目标 A：字符框精度（CTC 时序 → 横向区间）

rec 输出是 `T × C` logits，第 `t` 个 timestep 线性对应 rec 输入宽度的第 `t/T` 段。
于是每个字符（CTC 去 blank、合并重复后）天然带一个 `[t_start, t_end)`：

```
x_in_input = t * batch_w / T                      // timestep → rec 输入像素
x_frac     = x_in_input / resized_w               //            → 行裁剪图归一化横坐标
x_frac     = 1 - x_frac                           // 仅当 cls 判定要 rotate180
页面点      = DetBox::crop_point_to_page(u, v)     // 行裁剪图 → 页面坐标
```

**验收**：单元测试（合成 logits，不需要模型）+ 实测（有模型才跑，无模型 skip）证明
同一行内字符宽度不再全等（`max(w)/min(w) > 1.5`），行内 `x0` 单调不减，字符框含于行框。

### 目标 B：Agent 侧可引用（与文字层同构）

新增「OCR 行 → 页面 pt 坐标行框」输出，与 `ueberneon_material::LineBox` 同构。
在阅读器完成某页 OCR 后，把「该页文本 + 行几何」回填到该页的 `document_blocks`：

- `content` 为空/null 的页块 → 写入 OCR 文本（**绝不覆盖已有文字层**）；
- `locator_json` 的 `lines` 从空数组变成 OCR 行几何。

`document_blocks_fts_au` 触发器会自动重建 FTS，所以检索立刻能命中。

**验收**：
- 单元/集成测试：回填后 `Store::search_blocks("Hello")` 能命中扫描页块；
  已有文字的块不被覆盖；`SourceLocator::lines()` 非空且 `matching_lines` 能定位。
- 不改变 locator 的 JSON 结构（`type: "pdf"` / `page` / `rect` / `lines`），
  Agent 侧 `page_of()`、`blocks_in_page()`、`search_block_hits_in()` 全部零改动。

### 目标 C：兼容与性能

| 兼容对象 | 处理 |
|---|---|
| `NormalizedChar { ch, x, y, w, h }` | **结构不变**，只改「值更准」。阅读器/UI 零改动 |
| `OcrLine { text, x0..y1 }` | 字段语义不变，**新增** `chars: Vec<OcrChar>` |
| `pNNNN.ocr.json` | 由裸数组改为 `{version, chars, lines}`；旧文件视为未命中并重跑（旧文件不删） |
| `SourceLocator` / `LineBox` / `Rect` | 结构不变，OCR 只是**填充**原来为空的部分 |
| 没有安装模型 / 模型报错 | 行为与现在完全一致（返回 `None`，纯扫描页） |

**性能验收**：`page_ocr_smoke` 的单页耗时相对当前基线不上升超过 10%（只多了
O(T·C) 的 argmax（本来就有）与 O(字符数) 的映射）；缓存命中路径不加载模型。

### 非目标

- 识别文字本身的准确率（置信度、去垃圾行、全角归一化、换更强模型）——下一任务。
- 导入时批量 OCR / 后台全量 OCR 队列——**明确不做**，理由见 §0。
- 设置页的 OCR 模型选择入口（`refactor-plan.md` §18.4 第 2 条）。
- 词级框、竖排、多栏重排（`sort_lines` 不动）。
- `src/page_ocr.rs`（遗留 Agent 的独立副本）不跟随修改。

---

## 2. 计划步骤（每步一个 commit）

### Step 1 `feat(page_ocr)`: CTC 字符区间 → 精确字符框

- `CtcSpan { text, t_start, t_end }`、`ctc_decode_spans()`；`ctc_decode()` 保留为薄封装。
- `recognize_crop()` 返回 `(String, Vec<CropCharSpan>)`，其中横坐标**已归一化到行裁剪图**。
- `DetBox::crop_point_to_page()` / `crop_span_to_page()`：`crop_rotated()` 的逆映射。
- `OcrChar { ch, x0, y0, x1, y1 }`（页面归一化），`OcrLine.chars` 填充。
- `normalized_chars()`：有精确框用精确框，否则退化成现在的均分。
- 单元测试：`ctc_spans_record_timestep_ranges`、`crop_fraction_follows_timestep`、
  `crop_span_to_page_inverts_crop_rotated`。

### Step 2 `feat(page_ocr)`: OCR 行 → 页面 pt 行框（引用管线同构）

- `OcrLineBox { text, x0, y0, x1, y1 }`（pt）+ `page_line_boxes(&[OcrLine], w_pt, h_pt)`。
- 不引入 `ueberneon-material` 依赖，保持 `page_ocr` 自洽；desktop 层做一次转换。
- 单元测试：归一化 → pt 换算、空行跳过、顺序保持。

### Step 3 `feat(desktop)`: 缓存带版本 + 同时产出字符与行几何

- `page_ocr::CHAR_LAYOUT_VERSION = 2`。
- `page_cache`：`pNNNN.ocr.json` = `{version, chars, lines}`；
  `load_ocr_page()` 版本不符/旧裸数组 → `None`；`reader::ocr_page()` 统一入口，
  `reader::ocr_chars()` 保留原签名（UI 零改动）。
- 测试：`ocr_cache_with_old_layout_is_ignored`、`ocr_cache_roundtrips_chars_and_lines`。

### Step 4 `feat(storage)` + `feat(material)`: OCR 文本回填到页块（Agent 可引用）

- `Store::fill_block_from_ocr(block_id, content, locator_json) -> Result<bool>`：
  只在该块 `content` 为空时更新（`WHERE content IS NULL OR trim(content) = ''`）。
- `MaterialService::fill_page_text_from_ocr(material_id, page, text, lines)`：
  找到该页块 → 构造 `SourceLocator::pdf_page_with_lines` → 调上面。
- 测试：扫描页块回填后 `search_blocks` 命中、`blocks_in_page` 的 locator 带 lines、
  已有文字层不被覆盖、重复回填幂等。

### Step 5 `feat(desktop)`: 阅读器 OCR 后回填（一次，不阻塞）

- 阅读器后台线程 OCR 完成后调用 `fill_page_text_from_ocr`；失败只记日志。
- **只在首次 OCR（缓存未命中）时回填**，命中缓存不写库。

### Step 6 `test(desktop)`: 精度实测 + 引用链路实测

- `page_ocr_smoke`：字符宽度比 > 1.5、行内单调、字符框含于行框；打印 `ch@x0..x1`。
- 新增 `page_ocr_citation`：OCR → 回填 → `search_blocks` 命中 → `matching_lines` 定位。

### Step 7 `docs`: 同步记录

- `docs/refactor-plan.md` §18.2 / §18.3 / §18.4；`docs/prd-v1-alignment.md` §六。

---

## 3. 性能账（逐项）

| 环节 | 现状 | 改动后 |
|---|---|---|
| det / cls / rec 推理次数 | 1+1+N | **不变** |
| rec 后处理 | O(T·C) argmax | 同一趟 argmax，额外记录 span（O(T)） |
| 字符框生成 | O(字数) 均分 | O(字数) 映射（无模型调用） |
| 磁盘缓存 | 每页 1 个 JSON | 同一文件多两个字段（行数 × ~60B） |
| 缓存命中 | 只读 JSON | 只读 JSON（不清算、不加载模型） |
| 数据库 | 导入时写块 | OCR 首次完成时 **1 行 UPDATE**（FTS 由触发器重建） |
| 导入耗时 | 不变 | **不变**（导入不 OCR） |

---

## 4. 涉及的文件

| 文件 | 改动 |
|---|---|
| `crates/page_ocr/src/lib.rs` | CTC span、`OcrChar`、`OcrLine.chars`、`DetBox` 逆映射、`page_line_boxes`、`CHAR_LAYOUT_VERSION`、单元测试 |
| `crates/storage/src/store.rs` | `fill_block_from_ocr` + 测试 |
| `crates/material/src/lib.rs` | `fill_page_text_from_ocr` + 测试 |
| `apps/desktop/src/reader.rs` | 缓存格式 + 版本校验 + `ocr_page()` |
| `apps/desktop/src/app/mod.rs` | OCR 完成后回填（后台线程，失败不阻塞） |
| `apps/desktop/tests/page_ocr_smoke.rs` | 精度断言 |
| `apps/desktop/tests/page_ocr_citation.rs` | 引用链路实测（无模型 skip） |
| `docs/refactor-plan.md`、`docs/prd-v1-alignment.md` | 状态与证据 |

**数据库 / migration**：无新 migration（只更新已有行）。

---

## 5. 验证命令

```bash
cargo fmt  -p ueberneon-page-ocr -p ueberneon-storage -p ueberneon-material -p ueberneon-desktop
cargo test -p ueberneon-page-ocr
cargo test -p ueberneon-storage
cargo test -p ueberneon-material
cargo test -p ueberneon-desktop
cargo test -p ueberneon-desktop --test page_ocr_smoke -- --nocapture
cargo test -p ueberneon-desktop --test page_ocr_citation -- --nocapture
cargo check -p ueberneon-desktop
```

---

## 6. 风险与回滚

| # | 风险 | 对策 |
|---|---|---|
| R1 | `batch_w/T` 线性映射依赖「stride 卷积 + T 覆盖整个 padded 宽度」；若模型不是，字符整体偏左 | 实测断言 + 打印逐字符 `ch@x0..x1` 人工核对；两条断言任一挂了先查这里 |
| R2 | 斜置扫描页（`angle≠0`）字符框取 AABB 略大 | 与 det 行框同口径，可接受；记录在文档 |
| R3 | 回填块文本可能与后续「重新导入」冲突 | 只填 `content` 为空的块；重新导入会新起 run，不会读到旧块 |
| R4 | 缓存版本升级 → 已 OCR 页重跑 | 只为当前页且无文字层跑；旧文件保留可回退 |
| R5 | 回填增加一次写库 | 每页 1 行 UPDATE，触发器重建 1 个 FTS 行；在后台线程执行 |
| R6 | 遗留 `src/page_ocr.rs` 行为分歧扩大 | 记录在 `refactor-plan.md` §18.4；`src/` 不在新 UI 暴露 |

回滚：`git revert` 本分支 commit。旧格式缓存在回滚后按裸数组解析失败 →
退化成本任务之前的行为（重新 OCR），不会崩。

---

## 7. 已定决策（原「需要拍板」的点）

1. **纵向范围**：字符框高度沿用 det 行框。CTC 只提供横向对齐，纵向需额外二值化投影，
   不在本次范围。
2. **旧缓存**：加 JSON 内 `version` 字段，文件名不变，旧文件自动失效重跑、不删除。
3. **det 参数暴露成设置项**：不属于本次范围。

---

## 8. 执行记录

### 实际改动（7 个 commit）

| commit | 内容 |
|---|---|
| `3e563aa` | `feat(page_ocr)` CTC 时序 → 精确字符框（`ctc_decode_spans` / `DetBox::crop_span_to_page` / `OcrChar`），`normalized_chars` 优先用精确框 |
| `6052bb0` | `feat(page_ocr)` `OcrLineBox` + `page_line_boxes()`（页面 pt 坐标，与 `material::LineBox` 同构） |
| `47afa13` | `feat(desktop)` `pNNNN.ocr.json` 改为 `{version,chars,lines}` + 版本校验；`reader::ocr_chars` → `reader::ocr_page` |
| `6a5f6f5` | `feat(storage)` `Store::fill_block_from_ocr` + `MaterialService::fill_page_text_from_ocr`（只补空页块） |
| `608b072` | `feat(desktop)` 阅读器首次 OCR 后回填页块（`fresh` 才写，失败只打日志） |
| `3ead43c` | `test(desktop)` 字符框精度实测 + 引用链路实测 |
| `docs` | 本节 + `refactor-plan.md` §18.2/18.3/18.4 + `prd-v1-alignment.md` §六 |

### 实现中的偏差（与计划的差异）

1. **空隙中点补齐必须在页面坐标里做**。计划里以为在行裁剪图坐标补即可；实测标题
   行在 cls 判 180° 后，行裁剪图坐标与阅读方向相反（降序），在那里补会把所有框
   压成零宽。已改为「先映射到页面坐标、再补、再做单调性保护」。
2. **单个 timestep 只有约 14px**，比字形窄一半：不补空隙会得到「位置对但只有半宽」
   的框。中点补齐后宽度 ≈ 实际字距，这也是 `max/min > 1.5` 这条实测断言成立的前提。
3. 计划里的 `ctc_decode()` 薄封装最后删掉了——它在新实现里没有调用方，留着只是
   dead code；测试改为断言「文本 == spans 文本拼接」。

### 测试结果

```
cargo test -p ueberneon-page-ocr                         6 passed
cargo test -p ueberneon-storage                         72 passed
cargo test -p ueberneon-material                        18 passed
cargo test -p ueberneon-desktop --bin ueberneon-desktop 61 passed
cargo test -p ueberneon-desktop --test page_ocr_smoke        3 passed（有模型）
cargo test -p ueberneon-desktop --test page_ocr_citation     1 passed（有模型）
cargo check -p ueberneon（遗留代码回归）                       通过
```

实测数据（`sample-scanned.pdf` 第 1 页，模型 `pp-ocr-v6-ch`）：

| 行 | 字符框宽度范围 | 均分算法 |
|---|---|---|
| `scanned fixture` | 0.0167 – 0.0333（`i` 0.0166 vs `n` 0.0333） | 恒 0.0287 |
| `Hello OCR 你好 123` | 0.0197 – 0.0460 | 恒 0.0345 |

单页耗时：有模型时整条 smoke 测试 3.4 s（含模型加载），citation 测试 3.9 s；
推理次数与改动前一致（det/cls/rec 各一次），新增的只有 argmax 那一趟里记录区间。

### 未做项（留给下一任务）

- **识别文字准确率**：CTC 每步的最大概率没有保留，低置信度垃圾行仍会写进页块。
  下一步：逐字符/整行置信度 + 阈值丢弃 + 全角半角与空白归一化。
- 设置页的「选择页面 OCR 模型」入口（§18.4 第 2 条）。
- 词级框、竖排、多栏重排。
- 导入时批量 OCR / 后台全量 OCR 队列（本任务明确不做的性能选择）。
- `src/page_ocr.rs`（遗留 Agent 的独立副本）未跟随修改，行为分歧扩大一格。
