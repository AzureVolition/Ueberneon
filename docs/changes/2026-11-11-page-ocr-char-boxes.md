# 页面 OCR 字符框精度：CTC 时序 → 横向区间

- 任务 slug：`page-ocr-char-boxes`
- 分支：`agent/page-ocr-char-boxes`
- worktree：`.worktrees/page-ocr-char-boxes`
- 日期：2026-11-11
- 状态：**待用户确认，尚未实现**

---

## 1. 目标与验收标准

### 现状

`crates/page_ocr` 的 PaddleOCR 后端只有 **det 的行级框**；`normalized_chars()`
把一行文字**按字符数平均切分行宽**（`x = line.x0 + (line.x1 - line.x0) * i / n`）。

后果（真实可感知的缺陷）：

- 窄字（`i`、`l`、`1`、`,`）拿到和宽字（`m`、`W`、`你`）一样宽的框 → 鼠标点
  「m」的高亮落在「i」上，选中/复制/引用公式位置偏移。
- 一行里中英混排时偏移累积到行尾可达半个字宽以上。
- 每页缓存里的 `pNNNN.ocr.json` 把这种粗框**永久固化**，重开也不会变准。

### 目标（本任务唯一目标）

用 rec 的 **CTC 输出时序**反推每个字符在行内的真实横向区间，替换「按字数均分」。

CTC 输出的 `T × C` logits 里，第 `t` 个 timestep 对应 rec 输入宽度的第
`t/T` 段；rec 输入又是行裁剪图等比缩放后的结果，于是：

```
x_in_input  = t * batch_w / T                 // timestep → rec 输入像素
x_in_crop   = x_in_input * crop_w / resized_w // rec 输入像素 → 行裁剪图像素
x_in_crop   = crop_w - x_in_crop              // 仅当 cls 判定需要 rotate180
page_point  = DetBox::crop_point_to_page(x_in_crop, v) // 行裁剪图 → 页面坐标
```

一行里第 `k` 个字符得到的 `[t_start, t_end)` 就给出 `[x0, x1]`，再映射成行裁剪图
坐标系里的矩形，最后经 `DetBox` 的姿态（center / w / h / angle）映射回页面归一化坐标。

### 验收标准

1. **单元可证**：`ctc_decode` 的字符与 timestep 区间一一对应（合成 logits 测试，
   不需要模型）。
2. **单元可证**：`timestep → 行裁剪图 x` 与 `行裁剪图 → 页面` 两段映射各自对齐
   `crop_rotated()` 的采样公式；rotate180 分支把 x 镜像回来。
3. **实测可证**（有模型才跑）：`tests/fixtures/sample-scanned.pdf` 第 1 页，
   同一行内**字符宽度不再全等**：`max(w)/min(w) > 1.5`（标题 `scanned fixture`
   里 `i` vs `m`），且行内字符 `x0` **单调不减**，且每个字符框**落在其行框内**
   （容差 ≤ 0.5%）。
4. **缓存可证**：`pNNNN.ocr.json` 带版本号；读到旧版（无版本号的裸数组）视为
   未命中，下次打开该页重新 OCR —— 有测试。
5. **不回归**：`cargo test -p ueberneon-page-ocr`、
   `cargo test -p ueberneon-desktop` 全绿；`NormalizedChar` 对外的
   `ch/x/y/w/h` 语义不变，阅读器与 UI 无需改动。

### 非目标（本任务明确不做）

- **识别文字本身的准确率**（置信度、去垃圾行、全角/空白归一化、换更强模型）——
  用户已确认分步进行，本任务不碰。
- 设置页的「选择页面 OCR 模型」入口（§18.4 第 2 条）。
- 词级框 / 竖排 / 多栏重排算法改动（`sort_lines` 保持不变）。
- `src/page_ocr.rs`（遗留编程 Agent 的独立副本）：不跟随修改，行为分歧记录在
  文档里，见 §6 R5。

---

## 2. 计划步骤（每步一个 commit）

### Step 1 `feat(page_ocr): CTC 字符区间与行裁剪图坐标映射`

`crates/page_ocr/src/lib.rs`：

1. 新增数据结构：

   ```rust
   /// rec 输出里一个字符对应的 timestep 区间（半开）。
   struct CtcSpan { ch: char, t_start: usize, t_end: usize }

   /// 解码结果：拼接文本 + 逐字符时序。
   struct CtcOutput { text: String, spans: Vec<CtcSpan>, t_len: usize }
   ```

2. `ctc_decode()` → `ctc_decode_with_spans()`：保留「跳 blank、合并连续重复」
   规则，只额外记录每个字符 `t_start..t_end`。`ctc_decode()` 保留为薄封装
   （拼 `spans` 的文本），已有测试不动。
3. `recognize_crop()` 返回值从 `String` 改为 `(String, Vec<CharSpanInCrop>)`，
   其中 `CharSpanInCrop { ch, x0, x1 }` 已是 **行裁剪图归一化横坐标 0..1**
   （`batch_w` / `resized_w` / `T` / `rotate180` 都在这个函数内部，正好就地换算）。
4. `DetBox::crop_point_to_page(u, v)`：`crop_rotated()` 的逆变换（同一套
   `angle` 约定），并把矩形四角映射后取 AABB。
5. `OcrLine` 增加字段 `chars: Vec<OcrChar>`（页面归一化坐标的精确字符框）：

   ```rust
   #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
   pub struct OcrChar { pub ch: char, pub x0: f64, pub y0: f64, pub x1: f64, pub y1: f64 }
   ```

   `recognize_page_rgba()` 填充它；`OcrLine` 的 `text` / `x0..y1` 语义不变。
6. `normalized_chars()`：**有 `line.chars` 就用精确框**，没有就退化成当前的
   均分逻辑（给未来的非 CTC 后端留后路）。

测试（`crates/page_ocr` 内联 `#[cfg(test)]`）：

- `ctc_spans_record_timestep_ranges`：合成 `T=10, C=4` logits，
  `chars = ["", "a", "b", "c"]`，断言各 span 的 `t_start/t_end` 与文本。
- `crop_fraction_follows_timestep`：给定 `T=25, batch_w=320, resized_w=200,
  crop_w=80`，断言 `t=0 → x≈0`、`t=T → x≈80`（右端 clamp 到 1.0）、
  以及 rotate180 时 `x → 1-x`。
- `crop_point_to_page_inverts_crop_rotated`：给一个 `angle = 0.3` 的 `DetBox`，
  裁剪图四点映射回页面后与 `crop_rotated()` 采样点的偏差 < 1e-9。
- 保留并跑通现有 `line_chars_are_distributed_across_the_box`（走 fallback 分支）。

### Step 2 `feat(desktop): OCR 字符缓存带版本号，旧文件自动失效`

`crates/page_ocr/src/lib.rs`：

```rust
/// 字符框布局版本：算法变化时 +1，磁盘缓存随之失效重跑。
pub const CHAR_LAYOUT_VERSION: u32 = 2;
```

`apps/desktop/src/reader.rs`：

- `load_ocr_chars` / `save_ocr_chars` 的落盘格式从裸数组改为
  `{ "version": 2, "chars": [...] }`；`version != CHAR_LAYOUT_VERSION` 或解析
  失败（旧裸数组）→ 返回 `None`（当未命中，不删旧文件）。
- 文件名 `pNNNN.ocr.json` 不变，避免磁盘上出现两份数据。

测试（`apps/desktop/src/reader.rs` 内联）：

- `ocr_cache_with_old_layout_is_ignored`：手写裸数组文件 → `load_ocr_chars`
  返回 `None`；写新格式 → 读到同样的字符。
- `ocr_cache_version_mismatch_is_ignored`：`version: 1` → `None`。

### Step 3 `test(desktop): 扫描页字符框精度实测`

`apps/desktop/tests/page_ocr_smoke.rs` 增加一条（模型缺失就 skip，沿用现有写法）：

- 识别 `tests/fixtures/sample-scanned.pdf` 第 1 页；
- 对含 `i` 与 `m` 的行断言 `max(w)/min(w) > 1.5`（均分算法下恒等于 1.0，
  这条断言就是「精度提高」的判据）；
- 断言行内 `x0` 单调不减、字符框含于行框（容差 0.5%）；
- `eprintln!` 打印每行文本与逐字符 `ch@x0..x1`，便于人工核对。

### Step 4 `docs: 记录字符框精度落地与剩余项`

- `docs/refactor-plan.md`：§18.2 追加实现说明；§18.3 补证据（测试名）；
  §18.4 把第 1 条从「下一步」移到「已落地（字符级宽度；词级/竖排未做）」。
- `docs/prd-v1-alignment.md`：§六 UI-5-A 表格「扫描页 OCR」行补证据；
  「未做」那句从「OCR 字符级精度」改为「OCR 识别准确率（置信度/去噪）」。
- 本文档 §7 补实际改动、测试结果、未做项。

---

## 3. 涉及的文件

| 文件 | 改动 |
|---|---|
| `crates/page_ocr/src/lib.rs` | CTC 区间、`OcrChar`、`DetBox::crop_point_to_page`、`normalized_chars` 优先用精确框、`CHAR_LAYOUT_VERSION`、4 条单元测试 |
| `apps/desktop/src/reader.rs` | OCR 缓存文件加版本包装 + 版本校验 + 2 条测试 |
| `apps/desktop/tests/page_ocr_smoke.rs` | 字符框精度实测（无模型跳过） |
| `docs/refactor-plan.md`、`docs/prd-v1-alignment.md` | 状态与证据 |

**数据库 / migration**：无。
**磁盘格式**：`<workspace>/.app/page-cache/<material>/pNNNN.ocr.json` 由裸数组
改为带 `version` 的对象；旧文件不删除、不再读取。

---

## 4. 验证命令

```bash
cargo fmt   -p ueberneon-page-ocr -p ueberneon-desktop
cargo test  -p ueberneon-page-ocr
cargo test  -p ueberneon-desktop                                  # 含 reader::page_cache 测试
cargo test  -p ueberneon-desktop --test page_ocr_smoke -- --nocapture
cargo check -p ueberneon-desktop
```

期望：`page_ocr_smoke` 打印出每行逐字符的 `ch@x0..x1`，且宽度比断言通过；
`page_ocr_smoke` 首次跑约 10–20 秒（模型加载 + 推理），与现状相同（本任务不加
推理次数）。

---

## 5. 风险与回滚

| # | 风险 | 对策 |
|---|---|---|
| R1 | `batch_w / T` 线性映射只在「stride 卷积 + T 覆盖整个 padded 宽度」时成立；若模型 T 对应 un-padded 宽度，字符会整体偏左 | 实测断言首尾字符框贴合字形；row 内 x0 单调 + 宽度比 1.5 两条断言任一条挂了就先查这里 |
| R2 | 旋转行（`angle ≠ 0`）的 AABB 比真实字形略大 | 只影响斜置扫描页；AABB 与现状 det 框的 AABB 口径一致，可接受 |
| R3 | 空格字符（dict 含空格 index）会得到一个区间 | 与现状一致（均分时也分配），不引入新问题 |
| R4 | 缓存版本升级 → 所有已 OCR 页面重跑一次 | 只为「当前页且无文字层」跑，重跑成本 = 现状首次识别成本；旧文件保留可回退 |
| R5 | 遗留 `src/page_ocr.rs` 是同一算法的旧副本，本次不跟随 → 新旧两处行为分歧 | 在 §18.4 记录；`src/` 按 AGENTS §3 不在新 UI 暴露，暂不合并 |

回滚：`git revert` 本分支的 4 个 commit 即可。磁盘上的旧 `pNNNN.ocr.json`
因为文件名未变，回滚后会重新被读取（新版写过的会被旧代码按裸数组解析失败 →
退化为重新 OCR，不会崩）。

---

## 6. 需要用户拍板的决策点

1. **字符框的纵向范围**：本方案沿用行框的高度（`y0..y1` 来自 det 行框），只精确
   横坐标。CTC 只提供横向对齐信息，纵向本来就无法从 rec 得到。
   → 默认按此实现；若要纵向也收紧需要额外做行内二值化投影（更大改动）。
2. **旧缓存处理**：已确认「加版本号，旧文件自动失效重跑」，方案为**保持文件名**
   + JSON 内带 `version` 字段（磁盘不会出现两份）。若希望改成新文件名
   `pNNNN.ocr2.json`（旧文件完整保留、可对比），请说明。
3. **是否顺便把 `det_limit_side_len` 这类 manifest 参数暴露成设置项**：不属于本任务
   范围（§18.4 第 2 条），默认不动。

---

## 7. 执行记录（实现后填写）

（待实现）
