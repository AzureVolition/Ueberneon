# 阅读器文字层：正文 / 小字 / 页眉页脚，双击与三击跨页

- 分支：`agent/reader-text-layers`
- 日期：2026-12-03
- 状态：**已实现，待用户亲手验收**（评审见 `docs/reviews/2026-12-03-reader-text-layers.md`）

## 0. 一句话

一页文本在**开页时**分成三层（正文 / 小字 / 页眉页脚），选区永远只在一层里成立；
拖动事件从「每页各自接收」挪到**每一项的页槽**，于是拖选能穿过页间空隙；
双击选句、三击选段在**同一层内**跨栏、跨页续接。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 拖选跨页（≤1 页） | 从第 1 页正文底部拖到第 2 页正文顶部，选中连续文本（含第 2 页首行），两页都出高亮；再往下拖不越过第 2 页 | 两页样张的视图测试 + 手工在散文书上拖 |
| 拖选穿过页间空隙 | 指针落在 16px 页间空隙里，选区不中断、不重置 | `page_at` 单测 + 手工 |
| 脚注/图注不被吞 | 从正文拖到脚注：选区停在正文层最后一个可选项，脚注文本不进 `selection_text` | 分层测试 + 跨页测试 |
| 页眉页脚不被吞 | 跨页拖选时上下页的书眉/页码不进选区 | 分层测试 + 两页样张三击 |
| 双击跨页 | 页底半句双击 → 选到下一页接上的部分 | `sentence_span` 跨页测试 |
| 三击跨页（后 + 前，各 ≤1 页） | 段尾在下一页时三击段首 → 整段跨页；段首在上一页时三击段尾 → 补齐前半 | `paragraph_span` 两条测试 |
| 续页没有段距也不弃权 | 一页只装着上一段后半截（行距处处相同）时，在这一页三击仍给整段，且上一页那段能接进来 | D9 的三条测试 |
| 层不串 | 高亮与复制文本都只含本层文字 | `selection_rects` / `selected_text` 断言 |
| 不改既有粒度 | 单击 = 最小单位、双击 = 句、三击 = 段、Shift 扩展、点空白清选区，仍与 2026-12-03 定稿一致 | 既有 `click_count_and_shift_choose_the_selection_grain` 断言不改 |

## 2. 范围 / 非目标

**范围内**：`crates/pdf/src/layout.rs` 的分层；`apps/desktop/src/reader.rs` 的选区函数；
`apps/desktop/src/app/reading/{view,selection,geometry}.rs` 的事件路由与坐标映射。

**非目标**（明确不做）：

- **不做跨页重复证据**（“书眉与前一页同一 y 是不是同一行”）。它会让一页的层依赖邻居，
  破坏“开页即定”的纯函数性与随页缓存。要做另开票，先有语料证据。
- **不做自动滚动**（拖到视口边缘自动翻页）。
- 不改 OCR 模型；不把 `Layout` 序列化到磁盘（磁盘缓存仍只存字符盒）。
- 不改手势映射。旧版的 2 击词 / 3 击句 / Cmd+2 击段**不搬**：新版 2026-12-03 已定稿
  `1 击词 / 2 击句 / 3 击段`（`docs/changes/2026-12-03-pdf-selection-gestures.md` §9 第 2 条）。
- 不改数据库，无 migration。

## 3. 现状（每条都用 rg 核过，行号为改动前 `4f40931`）

### 3.1 新世界：几何、选区、手势、加载

1. `Layout` 只有行、栏、行→栏归属：`crates/pdf/src/layout.rs:261-268`；唯一入口
   `page_layout`：`:278`。
2. **“小字”判据已经算过了，只是结论被丢掉**：`layout.rs:346-357`，其中 `:352`
   `font_size < body_font * 0.9`。它现在只用来把「小字层」排除在栏缝投票之外。
   → 分层是**把已经算过的东西留下来**，不是新造一套判据。
3. 正文几何只有两个入口：`apps/desktop/src/reader.rs:436`（`build_page`）、
   `:2900`（`ocr_page_layout`）。→ 分层放进 `page_layout`，文本层与 OCR 页一起覆盖。
4. 页构建在后台线程：`apps/desktop/src/app/reading/load.rs:181`、`:391`、`:472`、
   `:500`、`:591` 的 `background_spawn`。
5. 选区端点 `Pos` 是 `(page, col, row, word, ch)`：`reader.rs:27`；`Selection` 只有两个
   端点：`:42`。
6. `hit_test` 三级收缩、无层过滤：`reader.rs:462`。
7. `sentence_span` 只在本页内走：`reader.rs:1029`，注释 `:1028` 自承「跨页的句子留给 P3」。
8. `paragraph_span` 只向后续接一栏/一页，**没有向前**：`reader.rs:938`，续接段 `:974-1001`；
   `next_column` 有「必须相邻页」守卫：`:1019-1021`。
9. 复制/高亮遍历所有行、不分层：`selected_text:1075`、`selection_bounds:1185`、
   `crop_selection_png:1276`、`selection_rects:1311`。
10. 手势入口：`apps/desktop/src/app/reading/selection.rs:26`（`begin_selection`）、
    `:82`（`extend_selection`）、`:108`（`finish_selection`）、`:454`（`select_line_at`）。
11. 鼠标事件挂在**每页自己的覆盖层**上：`apps/desktop/src/app/reading/view.rs:565`（down）、
    `:582`（move）、`:595`（up）、`:603`（right down）。页与页之间有 16px 空隙
    （`geometry.rs:7` `READER_PAGE_GAP = 16.0`）没有处理器——拖动在那里断。
12. 内存里只有可视 ±1 页：`load.rs:678-679`（`lo` / `hi`）。
13. 页的窗口坐标由 prepaint 记进 `page_bounds`：`apps/desktop/src/app/mod.rs:1038`、
    `view.rs:511-516`；换算入口 `geometry.rs:120`（`page_origin`）、`:133`（`page_local`）。

### 3.2 旧世界的“层”（要搬的形状）

1. 枚举两值：`src/ui/components/reader_panel.rs:96-101` `Layer { Body, Small }`。
2. 每页两份词表：`:208-213` `RenderedPage { body, small }`；分类入口 `:496` `classify_words`，小字判定 `:811-839` `is_small_line`。
3. 每层自己一套列：`:921-922` `PageLayout::new_with(layer_flat(...))`。
4. 选区带层、选区不跨层：`Selection { layer, .. }` `:142-152`；
   `shift_extend_selection` `:2700`；`extend_drag` `:2867`。
5. 两块透明词覆盖只是**渲染手段**：`:6073-6074`。

### 3.3 旧世界的四处 bug 形状（明确不搬）

1. **普通拖动根本不跨页**：`extend_drag` 要求 `apage == page`（`:2867`）。
   “旧版能跨页拖选”只存在于 Shift（±1 页）与多击路径。
2. **跨层是冻结不是钳位**：`:2867` 的 `alayer == layer` 不满足时直接不更新，手感像卡死。
3. **分层是每页统计 + 全书标定**：小字判据用本页列中位字号（`:825`），段落/文档阈值来自
   只采样 5 页的 `DocCalibration`（`src/pdf/calibration.rs:16`、`:35-38`）。
4. **窄行 < 2% 页宽判小字**（`:838`）：段末短行会被踢出正文层。

## 4. 设计决策

### D1 层是加载期产物，不是选区期计算

`Layout.layers: Vec<Layer>`，与 `lines` 一一对齐，在 `page_layout`（`layout.rs:278`）里算一次：

- 文本层走 `build_page`（`reader.rs:436`）、OCR 页走 `ocr_page_layout`（`reader.rs:2900`），
  两条路径自动一致；
- 跑在 `background_spawn` 里（`load.rs:181` 等），不在 UI 线程、不在 `hit_test`
  或 `selection_rects` 的每帧路径上；
- 是 `(这一页的行几何) -> 层` 的**纯函数**，可被 `crates/pdf/tests/layout_invariants.rs`
  那种逐页不变量测试锁住；
- 磁盘缓存不受影响：`page_cache` 存的是字符盒（`reader.rs:2178-2190` `CachedChar`），
  命中缓存时同样重新跑 `page_layout`，所以**改判据不需要给缓存加版本号**。

### D2 三层，判据全部在页内

按顺序判：

1. 只对**有内容**的行（`word_count() > 0`）判层；纯空格行归 Body（它们没有可选词）。
2. **正文代表字号 `body_font`**：只看 `font_size > 4.0` 的行，按**非空格字符数加权取众数档**
   （0.5pt 分箱）。不用中位数：整页图注、整页脚注会把中位拉走，层会整个翻过来
   （旧世界 `is_small_line` 就是这个毛病）。
3. **Small**：`font_size > 4.0 && font_size < body_font × 0.9`（行字号本身也要可信，见
   §11「评审后修正」）；
   字号全体不可信（`≤ 4.0`，Hatcher 这类报 1.0）时退回
   `line.height() < 本栏有内容行高 × 0.9`。`0.9` 沿用 `layout.rs:352` 的既有下界，
   不新造数字（同一页只有一条小字判据）。
4. **Furniture**：栏内**最上/最下**那一行，且与邻行的间距 > `paragraph_gap_cut(本栏行距中位)`
   （D3）、且 `size ≤ body_size × 1.05`（大字号那是章标题）→ Furniture。
   栏内层内行数 < 4 时不判（两端 + 邻行，证据不足）。
   - 为什么不用“主正文块之外只有一行”：正文块会被插图、标题、代码块切碎，块一碎这条
     就永远不成立，整页页码都认不出来（实测中文技术书 p1 的页脚 `32` 就是这么漏的，见 §11）。
   - 失败方向：页顶恰好是孤立单行段落（或缩进列表续行）时会被当成页眉——是“少选”方向，
     那一行仍可双击选中。
   - 已知缺口：与正文行距相连的书眉抓不到，会并进正文层（两处缺口记在
     `docs/product/capabilities-spec.md` §2.7；`capabilities.md` 这一行状态是 `半通`，
     按表契约 `偏移` 必须为空，等用户验收后转 `可用(偏移)` 时再把它们挪进去）。
5. 其余归 Body。**每一行恰好一层**（不变式，进 `layout_invariants.rs`）。

### D3 段距下界只留一份实现

`paragraph_gap_cut(median_pitch) = median_pitch × 1.6` 放进 `crates/pdf/src/layout.rs`；
`ColumnStats::of`（`reader.rs:680-681`）与分层都调它。行为不变，`1.6` 只出现一次。
理由见 `ea88b2f`（“段界判据抽成唯一实现”）：同一判据写两份，基准迟早走散。

### D4 正文代表字号只算一次，栏检测与分层共用

`cluster_columns` 现在自己算中位数（`layout.rs:335-343`）。改成由 `page_layout` 算一次
「正文代表字号」，传给它和 `classify_layers`。

**风险**：栏划分可能与现在不同（中位数 → 字符量加权众数）。验法：`cargo test -p ueberneon-pdf`，
再跑 `PKOS_LAYOUT_CORPUS=~/.ueberneon/test-corpus/text` 的 `layout_invariants`；若栏数变了，
回退成「栏检测保留中位数、分层用众数」，理由回写本文档 §8。这条单独一个 commit，可独立回滚。

### D5 选区带层，读取按层过滤

`Selection { start, end, layer }`（沿用旧世界的 `Selection.layer`，`reader_panel.rs:142-152`）。
`Pos` 不变（`row` 仍是 `column.lines` 下标）；`layer_of(page, pos)` 从 `(col,row)` 取
`Line.layer`。`selected_text` / `selection_rects` / `selection_bounds` / `crop_selection_png`
跳过非本层行；句子/段落的走位改成“本层的行序列”（`layer_rows(layout, column, layer)`）；
`select_line_at`、右键“选这一行”也要带层。

### D6 跨层：冻结（**已定**，用户 2026-12-03）

判据：一次移动的**目标行**必须与锚点同层，否则**丢弃这次移动**（选区保持原值，不清空）。

理由（用户原话）：正文与小字/页眉页脚本来是两类内容，本来就不该混在同一次选区里。

落法：

- 锚点层 = 第一次按下那一行所属的层。
- 拖动、Shift+拖动、Shift+点、双击、三击全部只在本层内走；层不匹配 = 不更新。
- 不需要带层参数的 `hit_test`：先正常命中，再比 `layer_of(hit)` 与锚点层，不等就丢。
  命中不到（`None`）本来就不更新（`selection.rs:82`）。
- 页间空隙同一道判据：`page_at` 把空隙映射到最近的页（y 夹取），命中的行若在别的层
  （页脚 / 页眉）就丢。所以“穿过页脚 / 页眉继续拖到下一页正文”仍然接得上——进入下一页
  正文那一行时层又匹配了。

已知代价（写进 `capabilities.md` 偏移列）：指针落在小字/页眉上继续移动时，高亮不动且没有
任何提示，可能被读成“卡住了”。需不需要额外提示（比如拖动期光标变 `not_allowed`）不在本期。

### D7 跨页上限：沿用 ±1 页（**已定**，用户 2026-12-03）

句子、段落走位与拖选一律最多跨 1 页：

- 拖选：端点页与锚点页相差超过 1 页时，端点夹到相邻页的对应端——**向下拖取 +1 页该层的
  最后一行，向上拖取 −1 页该层的第一行**（阅读顺序的方向，不是页面的上下）。
  只在屏幕小到一屏能看见 3 页时才可能触发。
- 句子：向前、向后各最多续 1 页；段落：向后、向前各最多续 1 页（与旧世界口径一致，
  `sentence_backward_with` `reader_panel.rs:1996`、`paragraph_backward_with:2560`）。
- `next_column` 的“必须相邻页”守卫（`:1019-1021`）保留：`reader_pages` 是切片，按位置取
  会跨过空档。

### D8 拖动事件挪到页槽

`on_mouse_move` / `on_mouse_up` 从每页覆盖层挪到**每一项的页槽**（`reader_page_slot` 的
外层 div，槽高 = 页高 + 页间距）——于是页与页之间那 16px 空隙也有事件。

**不能挂在更外层的阅读区容器上**：虚拟列表的滚动块是一个挡点，`gpui-pre` 的
`hit_test` 从后往前扫、遇到挡点就停，容器在指针位于列表内部时不算 hovered（实测一行
都收不到）。见 §11。

新增 `geometry::page_at(page_bounds, metrics, zoom, position) -> Option<(u32, f32, f32)>`：
落在某页内就用那页；落在页间空隙就用**最近的页**并把 y 夹到 `[0, page_h]`；**x 不夹**
（点在页面左右留白之外仍然让 `hit_test` 返回 `None`，与今天一致）。
页框的宽高按 `metrics × zoom` 算，不取 prepaint bounds（canvas 高度实测是 0）。
`on_mouse_down` 留在页上（要 `click_count` 与页内坐标）。
代价：点在页间空隙仍然不清选区（与今天一致，不在本期改）。

## 5. 计划步骤（每步一个 commit）

| # | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `refactor(pdf): 段距下界抽成一份实现` | D3 | `cargo test -p ueberneon-desktop`：既有段落/三击测试断言**不动** |
| 2 | `feat(pdf): 行分层——正文/小字/页眉页脚，开页时算一次` | D2 + D4 | `cargo test -p ueberneon-pdf`：分层 6 条 + 「每行恰一层」不变式 |
| 3 | `feat(desktop): 选区带层，跨层冻结` | D5 + D6 | 跨层不串、冻结 2 条 |
| 4 | `feat(desktop): 拖选跨页——拖动事件挂到页槽上` | D8 + `page_at` + ±1 页夹取（D7） | `page_at` 单测 + 两页视图测试 |
| 5 | `feat(desktop): 双击选句、三击选段跨页（各 ≤1 页）` | 句子跨栏/跨页；段落向前续接（D7 上限） | 3 条跨页测试 |
| 6 | `docs(desktop): capabilities / spec / GLOSSARY 同步` | 见 §6 | `--test docs_hygiene --test capabilities_evidence` |

## 6. 涉及的文件 / crate / 数据 / 文档

**新增**：无新 crate、无新模块文件（分层落在 `crates/pdf/src/layout.rs`；
`reader.rs` 已 3400 行，拆分仍记为后续债，本期不拆）。

**改动**：

- `crates/pdf/src/layout.rs`：`Layer`、`Layout.layers`、`classify_layers`、`line_size`、
  `paragraph_gap_cut`、`page_layout`、`Layout::line_at` / `layer_at` / `rows_in_layer`。
- `crates/pdf/tests/layout_invariants.rs`：加「每行恰一层」。
- `apps/desktop/src/reader.rs`：`Selection.layer`、`layer_of`、`layer_edge` / `LayerEdge`、
  `layer_units`、`Layer`、
  `sentence_span`、`paragraph_span`、`next_column`（带层）、`selected_text`、
  `selection_rects`、`selection_bounds`、`crop_selection_png`、`ColumnStats`
  （改用共用段距下界 + 只统计本层行）。
- `apps/desktop/src/app/reading/selection.rs`：`begin_selection` 记层、
  `extend_selection` 传层、`select_line_at` 带层。
- `apps/desktop/src/app/reading/view.rs`：move / up 挂到**页槽**（不是页覆盖层、也不是阅读区容器）。
- `apps/desktop/src/app/reading/geometry.rs`：`page_at`（窗口坐标 → 页 + 页内坐标）。
- `apps/desktop/src/app/ui_tests.rs`：两页样张的分层与跨页断言。

**文档**（同一次改动的最后一个 commit）：

- `docs/capabilities.md:89`（「跨页选区与复制」那一行）：证据列补新测试名；
  偏移列补「同字号且贴近正文的书眉仍会并进正文层」。**状态不自行升格**——`可用`
  只能由用户亲手验过填。
- `docs/product/capabilities-spec.md`：`§2` 下新增 `### 2.7 阅读与选区`
  （层是什么、选区只在层内、双击/三击可跨页、不改原件与派生层）。
- `GLOSSARY.md`：新增术语「文字层（Text layer）」。

**数据 / 迁移**：无。不改 SQLite、不改 OCR 缓存格式、不改 `page_cache` 的磁盘格式。

## 7. 测试与验证

### 7.1 分层（`crates/pdf`）

| 测试 | 断言 |
|---|---|
| `a_smaller_line_goes_to_the_small_layer` | 脚注行（字号明显小）→ Small |
| `a_page_of_captions_keeps_its_body_layer` | 整页图注：代表字号跟着走，不把图注判成正文、正文判成小字 |
| `font_size_reported_as_one_still_finds_the_small_layer` | 全页字号 1.0 时靠行高兜底 |
| `an_isolated_margin_line_is_furniture` | 页顶孤立单行（页码/书眉）→ Furniture |
| `a_chapter_title_above_the_body_stays_body` | 大字号页边行不被当成页眉 |
| `every_line_gets_exactly_one_layer` | 进 `layout_invariants.rs`，随语料一起跑 |

### 7.2 选区与手势（`apps/desktop`）

| 测试 | 断言 |
|---|---|
| `a_drag_across_pages_selects_one_continuous_range` | 两页样张：页 1 底 → 页 2 顶，文本连续、两页都有矩形 |
| `a_drag_into_the_footer_keeps_the_selection_where_it_was` | 拖进脚注：选区不变（冻结，D6），脚注不进文本 |
| `a_shift_click_in_another_layer_keeps_the_selection` | Shift 路径同一道判据 |
| `dragging_from_one_page_into_the_next_selects_across_pages` | 跨页拖选时上一页脚注、下一页**书眉**都不进 `selection_text` |
| `a_double_click_at_the_page_bottom_reaches_the_next_page` | 页底半句 → 选到下一页接上的部分 |
| `a_triple_click_on_a_continued_paragraph_starts_on_the_previous_page` | 段首在上一页时补齐前半 |
| `a_point_in_the_gap_maps_to_the_nearest_page` | 空隙上/下两个方向各一条：最近的页 + y 夹取 |
| `a_point_beside_a_page_keeps_x_outside` | 页面左右留白：x 不被夹进页面 |
| `a_triple_click_at_the_page_bottom_reaches_the_next_page` | 段尾落在本页最后一行 → 三击接到下一页 |
| 既有测试不改断言 | `click_count_and_shift_choose_the_selection_grain`、`a_triple_click_selects_the_whole_paragraph`、`hit_test_*` |

### 7.3 命令

```bash
cargo fmt -p ueberneon-pdf -p ueberneon-desktop
cargo test -p ueberneon-pdf
cargo test -p ueberneon-desktop
cargo check -p ueberneon            # 旧代码不回归
PKOS_LAYOUT_CORPUS=~/.ueberneon/test-corpus/text \
  cargo test -p ueberneon-pdf --test layout_invariants -- --nocapture
cargo test -p ueberneon-desktop --test docs_hygiene
cargo test -p ueberneon-desktop --test capabilities_evidence
```

### 7.4 人工验证（交付时给用户的命令）

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/reader-text-layers
scripts/dev-desktop.sh
```

看四件事：① 散文书从页底拖到下一页，选区连续、两页都亮；② 拖到脚注/页码不再被吞；
③ 页底双击，句子接上下一页；④ 跨页段落三击，两端都补齐。

## 8. 风险与回滚

| 风险 | 应对 |
|---|---|
| D4 把栏检测的基准从「中位数」换成「加权众数」，双栏样张或中文书的栏划分变化 | 单独 commit；用既有 pdf 测试 + 语料不变式验；变了就回退成「栏检测保留中位数、分层用众数」，并把理由回写本文档 |
| 分层误判把正文行踢进 Small → 拖选跳过一行 | 失败方向是少选，且高亮看得见；`0.9` 沿用既有下界；用 `examples/layout_dump` 在 4 本书上目视 |
| 事件从页挪到容器后，其它依赖页级 `on_mouse_move` 的逻辑受影响 | `rg 'on_mouse_move' apps/desktop/src` 核一遍：目前只有页覆盖层这一处（`view.rs:582`） |
| 页间空隙的 `page_at` 夹取方向错（向上拖 vs 向下拖） | 纯函数 + 单测，两个方向各一条 |
| ±1 页上限下，用户想拖过 2 页以上时选区会“停在页边” | 已定取舍（D7）；停在相邻页边界，不是静默跳页；选区条的长度变化看得见 |
| 段落向前续接引入“把上一段吞进来”的回归 | 失败方向：只在「本栏首行没有段落断」时才向前接；`a_triple_click_on_a_continued_paragraph_starts_on_the_previous_page` 与既有段落测试共同守 |
| 回滚 | 每步独立 commit：1 是纯重构；2 只加字段（不读也编得过）；3–5 可单独回退；`Selection.layer` 留着无害 |

## 9. 需要用户拍板的决策点

1. **D6 跨层**：**已定 · 冻结**（用户 2026-12-03）：层不匹配的移动直接丢弃，选区保持原值。
2. **D7 跨页上限**：**已定 · 沿用 ±1 页**（用户 2026-12-03）。
3. （已定）页眉页脚单独一层、共三层、判据全在页内；双击/三击必须能跨页。

无待拍板项。

## 10. 进度

- [x] worktree `.worktrees/reader-text-layers` + 变更文档
- [x] §9 两条已定：跳层冻结、跨页 ±1 页
- [x] 第 1 步：`refactor(pdf): 段距下界抽成一份实现`
- [x] 第 2 步：`feat(pdf): 行分层——正文/小字/页眉页脚，开页时算一次`
- [x] 第 3 步：`feat(desktop): 选区带层，跨层冻结`
- [x] 第 4 步：`feat(desktop): 拖选跨页——拖动事件挂到页槽上`
- [x] 第 5 步：`feat(desktop): 双击选句、三击选段跨页`
- [x] 第 6 步：`docs(desktop): capabilities / spec / GLOSSARY 同步`

## 11. 实现记录（实测与偏差，逐次回填）

### 第 1 步

无偏差。`paragraph_gap_cut` 放进 `crates/pdf`，`ColumnStats::of` 改调它；`1.6` 现在只出现
一次（`crates/pdf/src/layout.rs::PARAGRAPH_GAP_RATIO`），并由
`the_paragraph_gap_ratio_is_a_pinned_judgement` 钉住。

### 第 2 步

**判据改动（与计划不同）**：计划 D2 写的是“主正文块 + 块外恰好一行”，实现改成
**“栏内最上/最下那一行，且与邻行的间距 > 段距下界”**。

原因：正文块会被插图、小节标题、代码块切碎；块一碎，“块外恰好一行”就永远不成立。
实测中文技术书 `t01` p1 的页脚页码 `32` 就是这么漏掉的（该页正文块被插图断成四段）。
改成两端判据后它被正确归入 Furniture，而书眉/页码同时都能抓到。

**代价（已写进 capabilities 的偏移列）：页顶恰好是一个孤立单行段落（或列表续行）时，
它会被当成页眉。** 实测 6 份 18 页里有 1 处确定误判：`t03-dummit-math` p3 页顶的
`(4) Let c = (a*b)^-1 ...`（缩进 2em、下方跟 display 公式，于是被“孤立”判据命中）。
它是“少选”方向的错，且那一行自成一层，双击/三击仍能选中。

**D4 实测（栏检测基准从“中位数”换成“字符量加权众数”）**：

```bash
PKOS_LAYOUT_CORPUS=~/.ueberneon/test-corpus/text \
  cargo test -p ueberneon-pdf --test layout_invariants -- --nocapture
# 21 页、9 份文件：全部不变量成立
```

与旧版（`4f40931`）逐页对比栏划分：18 页里 17 页相同，**1 页变好**：
`t06-arxiv-twocol` p2 旧版 `cols=1 [139]` → 新版 `cols=2 [72, 67]`。
（旧版被小字号行拉低了中位字号，小字层没被排除，于是它们跨过栏缝把两栏粘成一栏。）

**分层实测**（`cargo run -p ueberneon-pdf --example layout_dump -- <语料>`）：

| 文件 | 层数（正文/小字/页眉页脚） | 抓到的页眉页脚 |
|---|---|---|
| t01 中文技术书 | p1 22/20/2、p2 39/0/0、p3 37/21/0 | p1 书眉 + 页码 `32` |
| t02 博弈论 | p1 37/1/0、p2 35/3/0、p3 27/3/1 | p3 `Bach Stravinsky`（待人工确认是书眉还是小节标题） |
| t03 Dummit | p1 64/0/1、p2 62/0/1、p3 50/1/2 | 三页书眉全部抓到；p3 另有 1 处误判（见上） |
| t04 Sheldon 散文 | 40/0/0 ×3 | 无（该版本无书眉，页码贴着正文） |
| t05 Hatcher（字号恒 1.0） | p1 48/15/1、p2 43/16/0、p3 39/4/1 | p1/p3 书眉；小字层靠**行高**兜底（旧版在该书上小字层恒空） |
| t06 arXiv 双栏 | p1 91/32/0、p2 82/57/0、p3 109/1/0 | 无（该刊无书眉） |

已知缺口（写进 `capabilities.md`）：

1. 与正文行距相连的书眉抓不到（`t01` p2/p3 的 y=49 那行是 Body）。
2. 页边孤立单行段落 / 缩进列表续行会被当成页眉（上面 t03 p3）。

**偏差（文件归属）**：`layer_of_line` / `rows_in_layer` 落在 `crates/pdf` 的 `Layout` 上，
而不是计划里写的 `apps/desktop/src/reader.rs`——它们是纯几何查询，跟 `lines`/`columns`
放一起才不会两边各写一份。

**工具**：`examples/layout_dump` 增加 `layers=b/s/f` 与 `PKOS_LAYOUT_LINES=1`（逐行打层、
字号、行高、左右缘、文本前缀）。版面判错时只有看到行本身才能判断是判据错、还是那一页
真的长那样。

### 第 3 步

**结构上的三处收敛（实现时的必然，不是喜好）**：

1. `ColumnStats::of()` 删掉了，只剩 `ColumnStats::over(layout, column, &rows)`。
   理由：层与段落必须用**同一串行**算统计量，否则“层的边界”与“段落边界”各用一套基准，
   跨层那一行两边都不认。`of()` 等于“所有行”，留着它就等于留一条会走散的旁路。
   段落自洽指标（`paragraph_metrics`，只跑测试）改成同一入口。
2. `page_units(page)` → `layer_units(page, layer)`：句子只在**本层的行序列**里走。
3. `next_column` 返回“本层在该栏的行序列”，统计量由 `column_stats_of_layer` 出。

**新增视图状态 `sel_layer`**：锚点层必须存下来，不能从锚点 `Pos` 反推——滚远了之后
锚点所在页可能已不在 `reader_pages` 里，反推会拿到默认值（正文）而把冻结变成静默放行。

**Shift+点的语义补全（测试抓到的）**：只写“层不同就不扩展”是不够的——`begin_selection`
会继续走下面的普通按下分支，把选区换成点击处那个词（实测：Shift+点页脚得到 `"page"`）。
现在 Shift 分支显式分三种：同层→扩展；异层→**直接返回**（保持原选区）；
没有锚点→按普通按下处理。

**测试**（3 条，都先立“前提”再断言）：

- `a_selection_skips_rows_of_other_layers`（`reader.rs`）：跨页选区两端点之间夹着页脚，
  文本与高亮都不含它；反过来，选区属于小字层时页脚本身能选中（不是一个选不中的洞）。
- `a_drag_into_the_footer_keeps_the_selection_where_it_was`（`ui_tests.rs`）：
  拖进页脚时选区不动；回到正文层能接着扩展；页脚始终不进文本。
- `a_shift_click_in_another_layer_keeps_the_selection`：Shift 同一道判据；
  点页脚本身则锚点换到小字层（单击一个词、双击整句）。

### 第 4 步

**事件挂点改了两次，第一次是错的（记录在这里，省得下次再试）**：

- 先挂在**阅读区容器**（`material_view` 里那层 `div().flex_1().relative()`）上——实测一行都
  收不到。原因：虚拟列表的滚动块是一个**挡点**，`gpui-pre` `window.rs:1169` `hit_test` 是从
  后往前扫 hitbox、遇到挡点就停，容器在列表内部被挡在后面，`is_hovered` 恒为假。
  祖先并不天然可 hover。
- 改成挂在**每一项的槽**（`reader_page_slot` 的外层 div）上：槽高 = 页高 + 页间距，
  所以页与页之间那 16px 空隙也有事件。这是本次跨页拖选能成立的唯一改动点。

**`page_at` 的页框尺寸不能取 prepaint bounds**：canvas 元素在流式布局里高度是 0，
实测记下来的是 `200×0`，于是任何点都判成“在空隙里”。现在宽度/高度一律按
`reader_metrics × zoom` 算（与 `reader_page_slot` 给 item 定的尺寸同源），
prepaint 只提供原点。

**±1 页夹取**：`extend_selection` 里判 `|candidate.page - anchor.page| > 1`，
向下拖夹到下一页该层的**末尾**、向上拖夹到上一页该层的**开头**（`reader::layer_edge`）。
方向一开始写反了（两个分支的 `at_end` 对调），`a_drag_beyond_one_page_stops_at_the_neighbour`
当场抓住。

**测试**：

- `a_point_in_the_gap_maps_to_the_nearest_page` 等 4 条（`geometry::page_at_tests`）：
  页内、空隙上下两个方向、左右留白不夹 x、一页未画时返回 `None`。
- `dragging_from_one_page_into_the_next_selects_across_pages`（`ui_tests`）：
  **真的模拟鼠标**（down → move → up，`VisualTestContext::simulate_mouse_*`），
  断言第 1 页最后一行与第 2 页第一行都在文本里、页脚不在、抬手后 `sel_dragging` 归假。
  这条锁的是**事件路由**——只测 `page_at` 或只测 `extend_selection` 都证明不了它。
- `a_drag_beyond_one_page_stops_at_the_neighbour`：三页样张，向下/向上各拖过两页，
  端点分别停在中间那页的末行/首行。

### 第 5 步

**句子用“跨页窗口”走位**：把锚点页 ±1 的相邻页（必须真的相邻，缺页不接）按阅读顺序
拼成一串本层的 unit，再在整串上向前/向后扩到句界。比“先本页、再单独处理上一页尾巴”少
两套边界逻辑，也不需要递归。

**段落用“向上一栏 / 向下一栏”两个循环**（`paragraph_start_extended` /
`paragraph_end_extended`），照搬旧世界的两条口径：

- 向前：本栏第一行是段首（`lo == 0`）且**没有缩进**才往前接；上一栏的最后一段如果自己也
  从栏首开始，继续往前（最多 8 步、且不越过锚点页 ±1）。
- 向后：段尾落在本栏最后一行、且下一栏首行**没有缩进**才往后接。

原来只有“向后接一栏”，而且不看上限；现在是两侧都能接、都受 ±1 页约束。

**两个测试**（都造了带段距证据的 `prose_page`：段内行距 12、段间 24、首行缩进 1em）：

- `a_double_click_at_the_page_bottom_reaches_the_next_page`：页底那句没说完，双击后
  文本接上下一页的 `off here.`，且不吞下一句。
- `a_triple_click_on_a_continued_paragraph_starts_on_the_previous_page`：第 2 页首行不缩进
  → 三击补齐第 1 页的前半段，`selection.start.page == 0`。

### 第 6 步

- `docs/capabilities.md` 的「跨页选区与复制」：证据列补齐（分层 5 条 + 选区 7 条），
  **状态从 `可用(偏移)` 退回 `半通`**——行为变了（分层 + 跨页拖动 + 跨页手势），
  而 `可用` 的门槛是人手留痕，上一轮的留痕验的是旧行为。`可用` 只能由用户验过再填。
- `docs/product/capabilities-spec.md` 新增 `§2.7 阅读与选区`：三层、选区只在一层、
  手势在层内跨页（≤1 页）、高亮与复制同源、失败方向偏少选（含两条已知代价）。
- `GLOSSARY.md` 新增「文字层（Text layer）」，并写明它不是图层、不是 z 序。

## 12. 收尾

### 实际改动

| 位置 | 改了什么 |
|---|---|
| `crates/pdf/src/layout.rs` | `Layer`（正文/小字/页眉页脚）、`Layout.layers`、`classify_layers`、`representative_body_font`、`paragraph_gap_cut`、`Layout::layer_of_line` / `rows_in_layer`；`cluster_columns` 改用共用的正文代表字号 |
| `crates/pdf/tests/layout_invariants.rs` | 新增不变量：`layers` 与 `lines` 对齐、每栏三层行数之和等于栏内行数 |
| `crates/pdf/examples/layout_dump.rs` | 每页打印 `layers=b/s/f`；`PKOS_LAYOUT_LINES=1` 逐行打印层/字号/行高/左右缘/文本 |
| `apps/desktop/src/reader.rs` | `Selection.layer`、`layer_of`、`layer_units`、`layer_edge`、`ColumnStats::over`、`breaks_after`、`ends_between`、`sentence_span`（跨页窗口）、`paragraph_span` + 向前/向后续接、`selected_text`/`selection_rects` 按层过滤 |
| `apps/desktop/src/app/reading/selection.rs` | 锚点记层（`sel_layer`）、拖动与 Shift 跨层冻结、±1 页夹取 |
| `apps/desktop/src/app/reading/view.rs` | 拖动/抬手挂到页槽（不是页覆盖层、也不是阅读区容器） |
| `apps/desktop/src/app/reading/geometry.rs` | `page_at`（窗口坐标 → 页 + 页内坐标，空隙取最近页） |

### 测试结果

```
cargo test -p ueberneon-pdf         # 26 passed
cargo test -p ueberneon-desktop     # 257 passed, 2 ignored
cargo check -p ueberneon            # 通过（旧代码不回归）
PKOS_LAYOUT_CORPUS=~/.ueberneon/test-corpus/text \
  cargo test -p ueberneon-pdf --test layout_invariants   # 21 页 / 9 份文件全部成立
```

### 未做 / 后续建议

1. **同字号、贴着正文的书眉抓不到**（实测 `t01` p2/p3）。要抓得靠“相邻页同一垂直位置
   重复出现”这条证据；那会让一页的层依赖邻居，破坏“开页即定”与随页缓存，本期不做。
   将来做的话建议：只在**重建某页**时用一次“事后校准”，不改当次点选的依据。
2. **页顶孤立的单行段落可能被当成页眉**（实测 `t03` p3 的 `(4) Let ...`）。是“少选”方向，
   且那一行自成一层、双击可选中。要压掉它需要“缩进 + 是否段首”的组合证据，风险是又把
   同字号书眉放回来。
3. **拖到视口边缘不自动滚动**（非目标）。跨页上限 1 页，一屏能看见 3 页时才有夹取。
4. **`(page, x, y)` 三元组还没收敛成 `PagePoint`**（评审给的 smell，判断题）：`page_at`
   返回三元组、`begin/extend_selection` 也收三个参数。改动面在 4 处调用 + 若干测试，
   本期没做，留着。
5. **`reader.rs` 仍约 3500 行**：选区/分层/段落全在里面。按层拆分（`selection/`、`paragraph/`）
   是下一笔技术债，本期不动。
6. **数学排版页仍过切**（arXiv / Dummit，上一轮就记着的缺口）：分层不改善段落判据本身；
   那两条要另开票（行末标点 + 下一行首字符类别）。

### 评审后修正（2026-12-03，双轴评审）

评审报告：`docs/reviews/2026-12-03-reader-text-layers.md`。按报告改的四处：

1. **小字判据的字号门槛对不上**（Spec P2-3）：文档写 `font_size > 4.0`，实现是 `> 0.0`
   ——于是“字号报 1.0 的垃圾行”在可信页上会被塞进小字层。现在行字号本身也要 `> 4.0`
   才算小字（`is_small_by_font`），判据与文档一致。同一处把“字号可信就用字号、否则用行高”
   收成 `line_size(line, body_font)`，`classify_layers` 里不再写两遍。
2. **`page_at` 夹了 x 的右缘**（Spec P2-6）：文档承诺“x 不夹”，实现却有 `x.min(w)`。
   现在两侧都不夹，补一条 `a_point_beside_a_page_keeps_x_outside`。
3. **重复的“导航链”与“相邻页守卫”**（Standards P2-smell）：
   `layer_of` / `line_word_count` 改走 `Layout::line_at` / `layer_at`；
   句子窗口、段落续接、跨页夹取三处的“必须相邻页”收成 `adjacent_index`。
   `layer_edge(..., at_end: bool)` 换成 `LayerEdge::{First, Last}`——bool 参数看不出方向。
4. **注释与现状不符**（Standards P2、Spec P2-8）：`page_at` 的文档注释、页覆盖层上那句
   “三击留给 P3”都改掉了；§4 的 D2/D7/D8 与 §6 的文件清单回写成实现的样子。

**一处假绿（评审双方都没抓到，补测试时自己撞出来的）**：`a_triple_click_on_a_continued_paragraph_starts_on_the_previous_page`
原来的样张**没有段落证据**（一页只一段、行距处处相同、只有一行缩进 → `indent_unit` 学不出来），
于是 `paragraph_span` 返回 `None`，三击悄悄退化成“选句”，而断言恰好也满足。
现在两条段落跨页测试都用“两段 + 段距 24”的样张，并额外断言 `carried one.`
（整段才有的第一句）——退化成选句时这条会红。

**补的两条测试**（Spec P1-1、P1-2）：

- `a_triple_click_at_the_page_bottom_reaches_the_next_page`：段尾落在本页最后一行 →
  三击接到下一页，且不吞下一页另起的那一段。`paragraph_end_extended` 的跨页分支之前没有断言。
- `dragging_from_one_page_into_the_next_selects_across_pages` 追加**书眉**：第 2 页带一行
  `running head`（Furniture），它在阅读顺序上正好夹在两端点之间 → 断言不进 `selection_text`。

**`capabilities.md` 的偏移列**（Spec P2-5）：已知缺口**不**写进那一列。表契约规定
`半通` 时 `偏移` 必须为空；现在状态是 `半通`（行为变了、等用户亲手验收）。缺口先写在
`docs/product/capabilities-spec.md` §2.7，等验收通过、状态转 `可用(偏移)` 时再挪进偏移列。

## 13. D9：段落证据只决定“断开点”，不决定“能不能选段”（用户报的缺陷）

### 现象

用户读的 Lehninger（5405 页）**书上第 268 页**：页底那一段双击能跨页、三击不跨页；
**下一页（269）三击只能选句子**。

### 诊断（`probe_paragraph_evidence` 逐行打出来的，不是猜的）

| 书上页码 | 本页正文 | 行距 | 页内段距 | 三击（修前） |
|---|---|---|---|---|
| 267 | 17 行 | 24pt | 有（47pt） | 正常 |
| **268** | 27 行 | 24pt | 有（47pt） | 本页段正常，**段尾接不进下一页** |
| **269** | **7 行** | 24pt | **没有** | **`None` → 退化成选句** |

根因一句话：**“没有段落证据”这页的真实含义不是“没有段落”，而是“页内一个断点都没有”**
（它只装着上一段的后半截）。旧实现把它读成“不可判断”，于是：

- `paragraph_span` 开头 `if !stats.has_paragraph_evidence() { return None }` → 锚点页弃权
  → `begin_selection` 掉回 `sentence_span`（这就是“三击只能选句子”）；
- `paragraph_end_extended` 里 `if !next_stats.has_paragraph_evidence() { return end }`
  → 上一页那段到页边界就停（这就是“三击不跨页”）。

顺带抓到一个更早就存在的 bug：这本书 268 页的**节标题**（36.7pt）三击会往前跳到**两页之前**
（`(266, row 11) → (267, row 11)`），因为这本书学不出缩进单位（`indent_cut = inf`），
“首行没缩进 → 接着上面”在旧实现里恒真。

### 决定

**D9**：段落证据（段距 / 可信缩进）只决定“本栏内要不要断开”；**不**决定“能不能选段”。

1. 没有证据 = 本栏不断开 = 整栏就是一段，再按 ±1 页向两端接；
2. 跨页/跨栏续接不再要求邻居有证据，改看两条**已有**的页内证据：
   - 首行**尺寸比本正文大 5%** 以上 → 章标题，不接（与页眉页脚共用 `BODY_SIZE_CEILING`）；
   - 首行**有缩进** → 新段，不接（本栏学得出缩进单位时才判）；
   - 上一栏最后一行**行末有句读** → 上一段在那儿就结束了，不接。
3. 被替换掉的是“填充率”这条：在右对齐参差的书里它分不出段末行——实测 Lehninger
   p268 的末行填 0.859，比本栏 25 分位（0.866）还低一点，于是把一段断在句子中间的
   正文行误判成段末行，跨页续接当场失效。填充率在**页内**仍然参与段界判定。
4. `has_paragraph_evidence()` 从判定路径退休，只留给诊断探针。

### 代价（写清楚，**这一节改过一次**）

初稿写的是“数学排版页会从一句变成整栏 + 续接”。**实测不成立**：用探针扫语料
（6 份书 × 3 页 = 18 页），Body 行里**没有一处**“证据无”——arXiv、Dummit 这些页都有段距，
D9 对它们的行为**一点没变**（它们照旧过度切分，那是另一条已知缺口）。真正受影响的只有
原本就没证据的页：Lehninger 那种“只装着上一段后半截的续页”、插图页。

现在的代价是：

- 无证据的页三击会给**整栏（再向两端接 ≤1 页）**，而不是一句。这是想要的形状，但如果
  整页是一大块没有断点的公式，就会一次选一页——双击仍是句子，Shift+点能拉回来。
- 段末行恰好**没有句末标点**（公式、列表、`et al.` 断行）时会被当成“没说完”→ 多接一页。
- 段中行恰好**以句点结尾**时会被当成“说完了”→ 少接一页（少选方向）。
- 句末集合用的是**窄集**（`. 。 ! ！ ? ？`），不含 `; ； : ：`——列表、“如：”结尾的段落
  在页底断行很常见，把它们当段末会少接一整页（`ends_with_terminal_stop`）。

### 工具

`probe_paragraph_evidence`（`apps/desktop/src/reader.rs` 末尾，`#[ignore]`）：
`PKOS_PROBE_PDF=<pdf> PKOS_PROBE_PAGE=<1-based> cargo test -p ueberneon-desktop --bins \
probe_paragraph_evidence -- --ignored --nocapture` 逐行打印所属层、本层行数、有没有段落证据、
三击结果。D9 之后它的“`None`（退化选句）”只在“锚点行不在本层行序列里”时才出现，
正常阅读不会再看到。

### 测试

- `a_triple_click_on_a_page_without_paragraph_gaps_reaches_the_previous_page`（新）
- `a_triple_click_at_the_page_bottom_reaches_a_page_without_paragraph_gaps`（新）
- `a_section_heading_is_not_glued_to_the_previous_page`（新）
- `a_column_without_paragraph_evidence_yields_the_whole_column`（**改**：原断言是
  “没有证据就不给整段”，与 D9 相反）
- `a_paragraph_that_ends_at_the_page_bottom_does_not_leak`（护栏要能**拦住**：段末有句末标点
  就不接下一页。删掉护栏的调用它必须红——验过：`if false &&` 掉那行，这条立刻红）
- `a_colon_at_the_page_bottom_still_continues`（窄句末集合：冒号断行仍要接。把判据换回宽集
  `ends_with_sentence_punct` 它必须红——验过）

两条旧的段落跨页测试的样张也跟着改：跨页那一段的**末行不再带句读**（真实的跨页段就是
断在句子中间），否则会被新的“行末有句读 = 说完了”护栏正确地挡住——样张先得长成真实的形状。

### 评审后修正（第二轮，D9 的两个 commit）

Standards + Spec 双轴评审了 `fe1a414`（探针）与 `0891917`（D9），Spec 轴给的是 **BLOCK**，
两个 P1：

1. **量纲不一致（两轴都报了）**：`continues_paragraph` 拿 `first.font_size` 去比
   `Layout.body_size`，而后者在字号不可信时是**行高中位**——Hatcher 那类书 `font_size` 恒报
   1.0，`1.0 > 10 × 1.05` 恒假，字号护栏在那类书上等于不存在，§13 要修的“节标题往前跳”
   照旧。改用 `Layout::line_size(first)`（顺带让这个“零调用者”的函数真正被用上）。
2. **句读护栏没有会红的测试**：三条 D9 测试只验“接”，把 `ends_at_paragraph_end` 的调用
   删掉仍然全绿。补了 `a_paragraph_that_ends_at_the_page_bottom_does_not_leak`，并把
   “删掉护栏 → 红”与“换成宽句末集 → 红”两次变异都实际跑过。
   同时把跨页用的句末集合从 `ends_with_sentence_punct`（含 `; ：`）收窄成
   `ends_with_terminal_stop`（`. 。 ! ！ ? ？`），配 `a_colon_at_the_page_bottom_still_continues`。

P2 一并处理：`paragraph_span` 的文档还在写“没有段落证据时返回 None”（D9 已删掉这个行为）；
`ends_at_paragraph_end` 不读 `self` 却挂在 `&self` 上、且向前那一支为调它白算一遍统计量；
`classify_layers` 里“字号可信就用字号否则用行高”的判据与 `body_size` 各重算一遍；
`has_paragraph_evidence` 的说明被黏到了 `ends_between` 的文档上；
`capabilities.md` 的证据列漏了 D9 的四条测试名。
