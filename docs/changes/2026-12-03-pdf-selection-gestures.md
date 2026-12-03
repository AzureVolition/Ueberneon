# PDF 选区：字符区间 → 词/行/栏模型，并接回词/句/段手势

- 分支：`agent/pdf-selection-gestures`
- 日期：2026-12-03
- 状态：**待用户确认后开始实现**

## 0. 一句话

现在新 UI 的选区是"字符下标区间 + 空白符断词"，在中文、多栏、OCR 页上会一次选中整页；改成旧世界的"词 + 行 + 栏"模型后，把双击选词 / 三击选句 / Cmd+双击选段 / Shift 扩展四种手势接回来，并且不让它退化成"一次吞五段"。

## 1. 目标与验收标准

分四段交付，每段都能单独合、单独验。

### P0 挡字与小修（与选中模型无关，先做）

| 验收项 | 判定 |
|---|---|
| 选区高亮不再盖住字 | 深色/浅色下都能看清被选中的文字 |
| 右键操作栏不压住指针所在的字 | 指针右下 12px 起，靠近窗口边缘时向内夹取 |
| 滚动时右键栏收起 | 滚动一次即消失 |
| 选区条与译文不再把正文顶下去 | 正文滚动偏移在出译文前后不变 |

### P1 页内几何：词 / 行 / 栏

| 验收项 | 判定 |
|---|---|
| 中文页点一下只选中一个词 | `sample-cjk.pdf` 与新基准集 01/05 页，点击任一字 → 选中 ≤ 一个词 |
| 双栏页拖选不串栏 | 基准集 `07-sheying-two-col` 左栏内拖选，右栏不出现高亮 |
| 混排版式按栏顺序读 | 基准集 `03-stewart-mixed-columns`（同页上半双栏、下半单栏）拖选不跳行 |
| 点空白不再乱选 | 点在页边/图内空白 → 清空选区（旧行为），不命中远处字形 |
| 复制文本行间正确 | 中文行间不加空格、英文词间保留空格（沿用 `line_join_text` 的规则） |

### P2 词 / 句手势

| 验收项 | 判定 |
|---|---|
| 双击选词 | 与"手动拖到同一个词"结果一致 |
| 三击选句 | 句子不跨栏、不吞下一句；跨栏句能接续 |
| Shift 点按扩展 | 锚点 → 点击处，跨页支持前后各 1 页 |
| 手势后仍可微调 | 选句/选段结果可以用 Shift 或拖边界修改（旧世界这里会退化成单步，见 D5） |

### P3 选段

| 验收项 | 判定 |
|---|---|
| 单页单栏选段 | 基准集 01/04/05/09 正确率达标（见 §7） |
| 跨栏续段 | 基准集 07 左栏末段 → 右栏首行接续为一段 |
| 跨页续段（±1 页） | 下一页同列首行未缩进 → 接续；缩进 → 断开 |
| 不在代码块/列表上吞段 | 基准集 08（代码块）不出现"把代码并入正文段" |
| 选多了看得见 | 选区条显示"已选 N 段" |
| 选段不因段落参数偏移而崩 | 参数扰动 ±30% 时 precision 下降 ≤ 2pp（见 §7） |

## 2. 范围 / 非目标

**范围内**：`apps/desktop` 的 PDF 阅读器选区与手势；`crates/pdf` 新增排版几何模块；基准集与测试。

**非目标**（明确不做）：

- 不改 `src/`（遗留世界）：只**搬逻辑**到 crate，旧实现原样保留。
- 不引入 AI/LLM 段落切分；不做语义分段。
- 不改 OCR 模型与 OCR 缓存格式；OCR 通路只在 P4 之后单独评估。
- 不做超过 1 页的跨页选段（沿用旧世界的自我限制）。
- 不改数据库 schema，无 migration。
- 不做移动端/触屏手势（`TouchClickEvent.tap_count` 留口子，不在本期实现）。

## 3. 现状（每条都用 rg 核过，行号为改动前）

### 3.1 新世界的选区

1. 选区单位是字符下标：`apps/desktop/src/reader.rs:33` `pub struct Pos`、`:44` `pub struct Selection { start, end }`。
2. 词吸附按空白符：`apps/desktop/src/reader.rs:596` `snap_to_word` / `:613` `snap_to_word_end`，实现是
   `while lo > 0 && !chars[lo - 1].ch.is_whitespace() { lo -= 1 }`。中文页没有空格字符 → 一次走到页首/页尾。
3. 字符盒全部来自 PDFium 文本层：`apps/desktop/src/reader.rs:424` `build_page`。
4. 阅读顺序靠 x 投影猜栏缝：`apps/desktop/src/reader.rs:466` `detect_gutters` → `:520` `in_reading_order`
   （该函数注释自承 "a full-width heading is filed under column 0"）。
5. 命中测试三级退化，最后一级是**全页最近字形**：`apps/desktop/src/reader.rs:544` `hit_test`，其中 `:578` 注释 `// Nearest glyph overall.`
6. 高亮按行合并矩形：`:810` `selection_rects`，绘制在 `apps/desktop/src/app/reading/view.rs:450` `for (x, y, w, h) in &rects`；颜色 `apps/desktop/src/app/theme.rs:129` `c.selection = hex(p.accent_soft);` —— 无 alpha。
7. 手势只有拖动一种：`apps/desktop/src/app/reading/selection.rs:18` `begin_selection`、`:44` `extend_selection`；无选区右键时选整行 `:327` `select_line_at`。
8. 右键栏贴在指针、无偏移无夹取：`apps/desktop/src/app/shell/reader.rs:131` `.left(at.x)`。
9. OCR 只在"该页字符为空"时补、且只补焦点页：`apps/desktop/src/app/reading/load.rs:396` `staged.page.chars.is_empty()`；写回 `:514` `page.chars = Arc::new(boxes);`。
10. 选区条与正文并列占高度：`apps/desktop/src/app/reading/view.rs:233` `selection_bar`（在 `material_view` 里作为 `v_flex` 的第一个子元素）。

### 3.2 旧世界可搬的东西

| 能力 | 位置 |
|---|---|
| 字符 → 行 → 词（垂直带分行 + 视觉间隙断词 + 空格词） | `src/pdf/mod.rs:79` `build_text_overlay`、`:266` `group_words` |
| 正文/小字分层、公式行判定 | `src/ui/components/reader_panel.rs:496` `classify_words` |
| 列模型（列代表左缘、列内行序、列内容顺序） | `:871` `line_columns`、`:910` `PageLayout` |
| 按列过滤的高亮与复制 | `:1121` `selection_rects_filtered`、`:1171` `copy_text_filtered` |
| 词吸附（只在空格词之间走，不跨词合并） | `:1475` `snap_to_word` |
| 选句 / 选段走位 | `:1907` `sentence_walk_with`、`:2462` `paragraph_walk_with` |
| 段界判据 | `:2214` `paragraph_range_with`、`:2268` `gap_ok`、`:2276` `indent <= cal.paragraph_indent_cqw \|\| !line_ends_sentence(flat, a)`、`:2303` `line_ends_sentence`、`:1232` `is_paragraph_break` |
| 手势入口 | `:3543` `select_word`、`:3589` `select_sentence`、`:3629` `select_paragraph`、`:2692` `shift_extend_selection` |
| 全书一组标定常数（问题所在） | `src/pdf/calibration.rs:24` `SAMPLE_PAGES = 5`、`:141` `ensure_for_book`、默认值 `:33-37` |
| "文本层不可用"判据 | `src/page_ocr.rs:1254` `needs_ocr`（= `!page_has_meaningful_text`，`src/pdf/mod.rs:64`） |

### 3.3 旧世界为什么会"连续选多段"（本次要修的三条）

1. **参数是全书一份、只采样前 5 页**（`calibration.rs:24`、`:141`）→ 版式切换后阈值失效。
2. **标点是永久硬豁免**（`reader_panel.rs:2276`）：上一行末没有句读 → 缩进证据作废 → 与下一段合并，且 backward 循环（`:2281`）与 forward 循环（`:2287`）会一路并下去。数学/列表/代码段末常无标点，于是链条化。
3. **阈值单位是相对页宽（cqw）**，不是相对列宽：`paragraph_indent_cqw` 默认 1.0 = 页宽 1%，双栏页栏宽只有一半 → 同一常数在单栏页过并、双栏页过切。

附带一条**不可修正性**：旧世界选完段后用 Shift 微调，`shift_extend_selection:2699-2745` 会把多步选区退化成单步区间，等于"选多了只能从头再选"。

## 4. 设计决策

### D1 选中模型换成"步骤列表"（沿用旧世界的形状）

```rust
struct WordId { page: u32, index: usize }            // 指向该页词表
struct Step   { page: u32, lo: usize, hi: usize, column_left: Option<f32> }
struct Selection { steps: Vec<Step>, anchor: WordId, formula: bool }
```

理由：选句/选段要表达"同一页里跨栏的两段区间"，`(page, ch)` 的字符区间表达不了。`Pos` 保留，只用于"词 → 字符下标"的渲染换算。

### D2 判据的参数作用域下沉到"本行 / 本栏"，且**不写死比例**（2026-12-03 收紧）

原来这一条只要求"用本列的分布量"，实现里还留着几个写死的比例（0.22×行高 断词、
0.18×行高 补空格、1.35 段距倍数、0.85 段末行填充率、0.6em 缩进）。实测证明它们
在真实书上互相打架：同一个 0.22×行高 在 Sheldon 散文上切得动，在 Lehninger
（行高被上下标抬到 15.1）上切不动。

现在全部改成**从数据里定位、常数只做判据**：

| 判据 | 位置怎么定 | 常数只负责什么 |
|---|---|---|
| 词边界 | 行内间隙的一维二分类（Otsu：两类均值差最大处） | 两类均值至少差 1.5 倍；上类下界 ≥ 0.15 em（薄空格量级），em 取**字号**而不是字形盒高 |
| 复制补空格 | 同上，作用在词内间隙上 | 同上 |
| 段距 | 本栏**行距中位数的 1.6 倍**（不是 Otsu） | 1.6 是下界：小于它读者看不出来 |
| 段末行 | 填充率 < 本栏第 25 百分位 | 分位数是分布定义 |
| 段首缩进 | 本栏"正缩进"的中位数当缩进单位 | 超过单位的一半算缩进 |

不搬 `DocCalibration`（全书常数）。

### D3 证据分级 + 有界豁免（替换"标点硬豁免"）

| 级别 | 判据（全部相对本列） | 效力 |
|---|---|---|
| 强 | 行距 > pitch_med + 3×MAD，或本列最后一行 | 单独成立即断段 |
| 中 | 下一行左缘进入新缩进档（单位：行高 em）**且** 上一行 `fill < 本列 fill 的 25 分位` | 两条同时成立才断 |
| 弱 | 上一行末无句读 | 只允许抵消"中"里的缩进一条，**且全段行走过程中最多抵消一次** |

新增 `fill(line) = (line_right - line_left) / (col_right - col_left)`：段末行的几何特征是"没填满"，比"以句号结尾"稳定，且不依赖标点存在。

### D4 列模型按页算，列内走完再按列序续接

保留 `detect_gutters` 的思路，但输出改成"列区间"，并让行**归属于一个列**（而不是把字符重排成一个扁平数组）。跨栏续段 = 列内走到列底 → 按列序接下一列首行。

### D1 的偏差（实现后用两端点，不用 `steps`）

决策写的是 `Selection { steps: Vec<Step>, anchor, formula }`。实现采用了
`Selection { start: Pos, end: Pos }`，`Pos { page, col, row, word, ch }`。

原因：`Pos` 已经带上了"栏"这一维，派生出的 `Ord` 就是完整的阅读顺序，
跨栏/跨页都是同一维度的比较；`steps` 那套（每步带 `column_left` 过滤）是为
"一维字符下标表达不了跨栏"准备的，换成四元组之后就成了多余的一层。

**代价（必须记下来）**：D5 的"选区边界可拖"没有落点——两个端点无法表达
"同一栏里两段不连续区间"。目前只能整体重选或撤销。P3 的段落选区也只有一个
区间，够用；等真的需要多区间时再加 `steps`。

### D3 的偏差（"弱"证据那一档没做）

决策里的三档证据只实现了两档：强（段距）、中（缩进 + 段末行短）。
**"弱（上一行末无句读）最多抵消一次"没做**：实现里标点完全不参与段界判定。

原因：加了"缩进 + 段末行短"之后，实测的四种语料都不再需要标点兜底；
而标点参与判定正是旧世界"跨段"的病根（`reader_panel.rs:2276`）。真要加，
应该做成"标点只用来否决一次缩进"，不是硬豁免——留给需要它的语料再上。

### D5 失败方向：偏少选 + 一眼可见 + 一拖就改

- 段落行走遇到"既无强证据也无中证据"立刻停（旧世界是继续）。
- 选区条显示"已选 N 段"。
- `steps` 可编辑：拖边界 / Shift 微调不会退化成单步。

段落边界在 PDF 里没有唯一真值，目标不是"总对"，而是"错得少、看得见、改得回"。

### D6 坐标统一为页内 pt

`crates/pdf` 的几何输出用 PDF 用户空间（pt，原点左上、已翻转）；渲染层只乘一次 `display_scale`。现在是"字符盒按 display_scale 缩放、行几何按 pt、cqw 各一套"（`reader.rs:424` 注释与 `RenderedPage.scale`），必须收敛成一套。

### D7 旧逻辑搬进 `crates/pdf`，不动 `src/`

`crates/pdf` 已拥有 `TextChar` 且不依赖 storage；新增 `layout` 模块比塞进 `crates/material`（解析层）职责更清楚。遗留 `src/` 的旧实现不删。

## 5. 计划步骤（每步一个小 commit）

| # | commit | 内容 | 验证 |
|---|---|---|---|
| P0.1 | `fix(desktop): 选区高亮改半透明，不再盖住正文` | `theme.rs` 的 `selection` 换成带 alpha 的颜色 | 深/浅色目视 + `ui_tests` |
| P0.2 | `fix(desktop): 右键栏偏移 + 视口夹取 + 滚动收起` | `shell/reader.rs` `selection_menu` | `ui_tests`：靠近右下角时不出窗口 |
| P0.3 | `fix(desktop): 选区条改浮层，出译文不再顶正文` | `reading/view.rs` `selection_bar` 改 absolute | 滚动偏移断言 |
| P1.1 | `feat(pdf): 字符 → 行 → 词的排版几何` | 搬 `build_text_overlay` + `group_words`，坐标改 pt | `cargo test -p ueberneon-pdf`：行/词断言（含 CJK 与空格词） |
| P1.2 | `feat(pdf): 页内列模型` | 列区间 + 行归属 + 列内行序 | 双栏页断言（`tests/fixtures` 里的双栏 fixture） |
| P1.3 | `feat(desktop): 命中改成 行 → 词 两级，删掉全页最近字形退化` | `reader.rs::hit_test` 重写 | 点空白返回 `None` 的测试 |
| P1.4 | `refactor(desktop): Selection 换成 steps` | `selection_rects` / `selected_text` / `crop_selection_png` 适配 | 现有 `ui_tests` 全绿 + 复制文本断言 |
| P2.1 | `feat(desktop): 双击选词` | `MouseDownEvent.click_count == 2`（gpui-pre `interactive.rs:159`） | 与手拖同范围一致 |
| P2.2 | `feat(desktop): 三击选句` | 搬 `sentence_walk_with` | 旧测试形状：句子不跨栏 |
| P2.3 | `feat(desktop): Shift 扩展选区` | 搬 `shift_extend_selection`，并让 steps 不被压平 | 跨页 ±1 页断言 |
| P3.1 | `feat(desktop): 段界判据（分布量 + 填充率 + 有界豁免）` | 新增 `paragraph` 模块（纯函数） | 单页 fixture 的段界断言 |
| P3.2 | `feat(desktop): 选段手势` | Cmd+双击（沿用旧映射） | 跨段/跨栏/跨页 |
| P3.3 | `feat(desktop): 段数显示 + 边界可拖` | 选区条 + steps 编辑 | 选多了能一拖改回 |
| P4.1 | `test(desktop): 段落基准集跑分 + 参数扰动` | `tests/paragraphs_baseline.rs` | 见 §7 |

## 6. 涉及的文件 / crate / 数据

**新增**：`crates/pdf/src/layout.rs`（行/词/列几何）、~~`apps/desktop/src/app/reading/paragraph.rs`~~（**未创建**：段界判据与走位落在 `apps/desktop/src/reader.rs`，该文件已约 3400 行，拆分列为后续债）、`apps/desktop/tests/paragraphs_baseline.rs`、`tests/fixtures/make_two_column_pdf.py` + `sample-two-column.pdf`。

**改动**：`apps/desktop/src/reader.rs`（`Selection`/`Pos`/`hit_test`/`selection_rects`/`selected_text`）、`reading/selection.rs`（手势入口）、`reading/view.rs`（高亮与选区条）、`reading/load.rs`（OCR 判据，P4 之后另议）、`app/shell/reader.rs`（右键栏）、`app/theme.rs`。

**数据/迁移**：无。不改 SQLite，不改 `document_blocks` 与 OCR 缓存格式。

**依赖**：`gpui-pre` 已提供 `MouseDownEvent.click_count`（`~/.cargo/registry/.../gpui-pre-0.3.12/src/interactive.rs:159`），无需新增依赖。

## 7. 基准集与测试

### 7.1 本地 corpus（不进 git）

`~/.ueberneon/test-corpus/paragraphs/`，11 份 × 2 页，3.1 MB，带 `manifest.json`（来源书、页码、sha256、版式特征）。抽取方式为 `pypdf` 的 `PdfWriter.add_page`（无损页拷贝）。

**踩到的坑（必须记住）**：用 `ghostscript -sDEVICE=pdfwrite -dFirstPage…` 抽页会**静默毁掉文本层**（11 份里 8 份抽完读不出字）；抽出来的页能渲染、能看，但选不中字。基准集只能走无损页拷贝。

**已验（2026-12-03，P1.1 的 `examples/layout_dump` 跑过）**：这一批基本不能用作段落基准——11 份里 **7 份 chars=0**（PDFium 根本读不到文本层，是纯图像扫描页），另 3 份的文本层是垃圾：

| 样本 | p1 读数 | 判定 |
|---|---|---|
| 01/02/03/04/05/07/08/10 | chars=0 lines=0 | 无文本层（只能走 OCR） |
| 06-csapp-scan | chars=733 lines=65 font=6.5 width=23 | 文本层是 OCR 垃圾串 |
| 09-network-table | chars=1096 font=1.0 width=960 | 有字但字号/行宽是废数 |
| 11-feller-table | chars=528 font=1.0 width=9 | 同上（整页旋转表格） |

结论：这批适合做 **OCR 与"文本层是垃圾"** 的样本，不适合做段落基准。

### 7.1b 文本层基准（`~/.ueberneon/test-corpus/text/`，同样不进 git）

另建一批，**逐份用 dump 验过文本层可用**（2–3 页/份，共 8 MB）：

| 文件 | 出处 | p1 读数（chars/lines/words·per·line/font/width） | 覆盖什么 |
|---|---|---|---|
| `t01-ai-agents-zh` | AI-Agents-in-Depth（中文） | 1078 / 44 / 3 / 9.6 / 111 | 中文：一行一个词、段首缩进 |
| `t02-game-theory-en` | Osborne & Rubinstein | 1957 / 38 / 11 / 10.0 / 310 | 英文选词 + 段末常是公式 |
| `t03-dummit-math` | Dummit & Foote | 2425 / 65 / 11 / 8.6 / 284 | 密集数学、定理-证明结构 |
| `t04-sheldon-prose` | Nothing Lasts Forever | 1470 / 40 / 9 / 13.0 / 419 | 纯散文 + 对话（recall 基准） |
| `t05-hatcher-fontless` | Hatcher, Algebraic Topology | 1875 / 64 / 6 / **1.0** / 98 | 字号报成 1.0：小字层判定不能靠字号 |
| `t06-arxiv-twocol` | arXiv 2402.02716 | 4288 / 123 / 7 / 10.0 / 233 | 双栏正文 + 跨栏段落 + 图注 |

**两条由数据得出的结论**（直接影响判据设计）：

1. **`TextChar.font_size` 不可靠**：Hatcher / Amann / Axler 这几本的 `font_size` 一律报 1.0。所以"小字层（脚注）"判定**不能只看字号**，要用"行高相对本列中位数"，`font_size` 只在 > 4pt 时采信。
2. **中文电子书大多没有文本层**：Downloads 里抽样的中文书 7/10 是纯图像。凡是"OCR 页也要给选段"的口径（§9 第 4 条），都是用在这批书上。

### 7.2 标注（进 git）

格式：`{ file_sha256, page, line_index, line_prefix_first8, is_paragraph_start }`。只含坐标与少量字，不含原文。标注在 P1.1 的 dump 工具能稳定产出行号之后写。

### 7.3 合成 fixture（进 git）

沿用 `tests/fixtures/make_*.py` 的手写 PDF 字节风格（无第三方依赖）：

- `sample-two-column.pdf`（**已落地**，`tests/fixtures/make_two_column_pdf.py` 生成，5.1 KB）：
  满宽标题 + 左栏三段（缩进 + 24pt 段距）+ 左栏末段**跨栏续到右栏首行（不缩进）** +
  右栏一段"上一行以冒号结尾且是短发行、行距正常"（旧世界会并、新规则应断）+ 底部 7pt 脚注。
- 端到端覆盖：列检测、列内行走、跨栏续段、标点弱证据的有界性、正文/小字分离。
- 样张本身由 `crates/pdf/src/lib.rs` 的 `two_column_fixture_keeps_its_whole_text_layer`
  钉住（关键文本在、整页字符数在 2280..=2340），改样张必须同步改这条。

### 7.4a 段落自洽指标（已落地，`--bins paragraph_metrics`）

用户明确**不要人工标注、不要 UI 上的"已选 N 段"**。替代方案：让算法暴露自己的可信度。
每本书输出 段数 / 中位段长 / 单行段占比 / 句末标点占比 / 首行缩进 vs 其余行 /
段内行距 vs 段界行距。判据是"段界处本栏统计量有没有真的跳变"——没有跳变就是没有证据。

实测（每本 3 页）：

| 书 | 段数 | 中位段长 | 段内/段界行距 | 判断 |
|---|---|---|---|---|
| Sheldon 散文 | 15 | 5.0 | 17.0 / **34.0** | 证据干净 |
| Game Theory | 29 | 1.0 | 13.0 / 23.5 | 段距清楚，单行段偏多 |
| 中文技术书 | 26 | 2.0 | 15.2 / 30.1 | 段距清楚 |
| arXiv 双栏 | 100 | 2.0 | 11.0 / 11.0 | **过切**（数学页多峰） |
| Dummit 代数 | 51 | 2.0 | 11.1 / 7.5 | **过切** |
| Hatcher（字号坏） | 27 | 5.0 | 14.5 / 6.6 | 无意义的切分 |

**结论：散文/教材的段距证据可信，数学排版的书目前不可信。** 三处根因已修
（缩进单位被字形抖动带偏、正文左缘取最小值、段距阈值 `median+3MAD` 过紧）。

### 7.4b 不变量（已落地，`crates/pdf/tests/layout_invariants.rs`）

段落边界没有唯一真值，但有一批性质无论版式如何都必须成立。逐页检查：
字符守恒（每个非空格字形恰好落在一个词里）、同一基线上的词按 x 有序、
词不越行框、每个有词的行恰好属于一个栏且栏内按从上到下排序、同页两次计算结果一致。

跑法：`PKOS_LAYOUT_CORPUS=<目录>` 加本地语料（默认每份前 40 页）。**第一次跑就抓到一个
真 bug**（零宽字形被追加到行尾，行内 x 序被打乱），已修。当前 9 份文件 / 21 页全通过。

### 7.4 跑分指标（**未落地**；下表已被 §7.4a 的自洽指标取代，保留作为将来有标注时的方案）

- `precision` / `recall` of 段落起点（以人工标注为准）。
- 门槛：`precision ≥ 0.90`、`recall ≥ 0.80`。
- **参数扰动**：把 pitch 阈值与缩进档整体偏移 ±30% 再跑一遍，`precision` 下降不得超过 2pp。这一条专门防"参数是算出来的、换个版式就崩"。

### 7.5 命令

```bash
cargo test -p ueberneon-pdf
cargo test -p ueberneon-desktop
PKOS_PARAGRAPH_CORPUS=~/.ueberneon/test-corpus/paragraphs \
  cargo test -p ueberneon-desktop --test paragraphs_baseline -- --nocapture
cargo check -p ueberneon            # 旧代码不回归
```

corpus 不存在时该测试 skip（沿用 `apps/desktop/src/reader.rs:871` 的"模型未安装就跳过"先例），并在输出里打印"未验证"，不得视为通过。

## 8. 风险与回滚

| 风险 | 应对 |
|---|---|
| 坐标单位错（pt / 像素 / cqw）→ 高亮整体偏移，最容易被误判成算法错 | D6 收敛成一套；P1.1 加几何测试：给定 `TextChar` 断言矩形 |
| 段落判据在代码块、列表、诗歌上误判 | 失败方向偏少选（D5）+ 基准集 08 专项 |
| 词表比字符数组占内存 | 词表在 `RenderedPage` 里随页缓存，随页淘汰；`hit_test` 改两级二分，比现在 O(n) 全扫更快 |
| `Selection` 形状变化波及面 | 全部经过 `reader.rs` 的 4 个函数（`hit_test`/`selection_rects`/`selected_text`/`bounds`），P1.4 独立 commit |
| gpui 鼠标事件在拖动时只发给 hovered hitbox（gpui-pre `elements/div.rs:135` `hitbox.is_hovered(window)`） | 跨页拖动在页间空隙会中断——与旧世界一致，不视为回归；如果需要，另开票 |
| 回滚 | 每个 Phase 独立 commit；P0 与选中模型无关，可单独回滚；P1–P3 回滚到 P1.4 之前的 commit 即恢复现行为 |

## 9. 需要用户拍板的决策点

1. **已确认**：corpus 放 `~/.ueberneon/test-corpus/paragraphs/`（本地，不进 git）；标注格式为"页内行号 + 段首前 8 字 + sha256"；补一份合成双栏英文页 fixture。
2. **已确认（用户，2026-12-03 修订，取代旧世界的映射）**：

   | 手势 | 拉丁文 | 中文 |
   |---|---|---|
   | 单击 | 一个词 | **一个字** |
   | 拖动 | 按词扩展 | 按字扩展 |
   | 双击 | 一句 | 一句 |
   | 三击 | **整段**（没有段落证据的栏退回"句"） | 同左 |
   | Shift+点/拖 | 从锚点扩展（粒度仍是最小单位） | 同左 |
   | Cmd | 不占用 | 不占用 |

   理由：单击已经给了"词"，双击再给"词"是重复；句是翻译/引用/问 Agent 的核心单位，
   该占最省事的第二下；Cmd 修饰不可发现且与 macOS 语义打架。
   代价：中文"一个字"要求 `layout::Word` 保留字符级几何（`Word.chars`），`Pos` 多一维 `ch`。
3. **已确认（用户）**：选区条改浮层之后，"已选 N 段"与动作按钮都放进浮层，正文上方不再常驻一行。
4. **已确认（用户，选 (a)）**：段落判定在扫描页（OCR 行几何）上**同样给选段**，与文本层页行为一致，接受误判。
   代价要写明：
   - OCR 的行框左缘与行距来自识别结果，噪声比文本层大一个档，OCR 页的段落边界**不承诺精度**，
     不计入 §7.4 的门槛（门槛只按文本层样本算）。
   - 兜底靠 D5 的两条：选区条显示"已选 N 段"（吞多了看得见）+ 边界可拖（一拖就改回）。
   - 若实测 OCR 页误判率高于文本层样本的 2 倍，再回来把口径改成"只给选词/选行"，不另行开票。

## 10. 进度（实现时回填）

- [x] 变更文档（`docs(scope)`）
- [x] 合成双栏 fixture + 样张自锁测试（`test(pdf)`，`9bec88b`）
- [x] 本地 corpus 11 份×2 页 + manifest（不在仓库）
- [x] P0.1 选区高亮半透明（`d93d940`）
- [x] P0.2 右键栏偏移 + 视口夹取 + 滚动收起（`999cb2f`）
- [x] P0.3 选区条/译文改浮层（`c643574`）
- [x] P1.1 排版几何 `crates/pdf/src/layout.rs` + `examples/layout_dump`（`154ef1b`）
- [x] **判据去常数化**（`bc44e21` / `b6930bc`）：断词与补空格改 Otsu 分布切分；
      段界的段距/填充率/缩进全部换成 `ColumnStats`（MAD、25 分位、学的缩进单位）。
      实测 words/line：Sheldon 9→12、Dummit 11→14、arXiv 7→8、Lehninger 10→10，无爆量。
- [x] P1.2 列模型 `Layout { lines, columns, per_line }`：判据是"整栏高的空白带"，阈值取自本页分布；
      实测双栏论文 2 栏、单栏书 1 栏、5 列大表格页退化成 1 栏（表格空隙跨行太多，不构成栏缝）
- [x] corpus 分流：`paragraphs/`（OCR 与垃圾层样本）与 `text/`（6 份验过文本层的段落基准）
- [ ] **P0 的人工验证**（进行中）：① 高亮半透明 ✅ 用户 2026-12-03 目视正常；③ 出译文正文不动 ✅ 同上；
      ② 右键栏位置对但**瞬间消失** → 已修（150ms 宽限 + 滚动关闭看真动，见下一行）；④ 滚动收起待复验
- [x] P0.2 补丁：右键栏"刚出来就消失"（`7b1` 后一个 fix commit）
- [x] **P1.3 + P1.4 合并落地**（`067ffe9`）：`RenderedPage.chars` → `layout`；
      `Pos { page, ch }` → `Pos { page, col, row, word }`；`hit_test` 改成 行→词 两级并删掉
      "全页最近字形"；`selected_text`/`selection_rects` 按 页→栏→行→词 走；OCR 走同一条管线。
      正面回归：点双栏页左栏只拿左栏那一行、点页顶空白返回 `None`。
      **偏差**：P1.3 与 P1.4 拆不开（字符下标就是被删掉的那个数组的索引），合并成一个 commit。
- [x] **P2 手势阶梯**（`9e5e77e`）：单击 = 最小单位（拉丁词 / 中文字）、双击 = 句、
      Shift+点 = 扩展；三击按用户决定**不接**，等 P3。`layout::Word.chars` 保留字符级几何，
      `Pos` 多一维 `ch`；新增 `sel_dragging`（多击之后不被拖动改掉）。
      偏差：原计划 P2.1/P2.2/P2.3 分三个 commit，实际合成一个——三档粒度共用同一套端点逻辑，
      拆开会出现"双击能选句但 Pos 还落不到词中间"的编不过状态。
- [x] **列缝去写死比例**（`120e226`）：em 基准、小字层/跨栏元素不投票、两侧要有实打实文本、
      窄栏合并。实测 false split 从 3 处降到 1 处（中文书 p3 待人工确认）。
- [x] **不变量测试**（`1cb3e1a`）：字符守恒 / 行内有序 / 词不越行 / 栏划分完整 / 幂等，
      第一次跑就抓到零宽字形排序的真 bug。
- [x] 段落自洽指标（`cb62909`）：不用标注，用"边界处有没有跳变"判断可信度。抓到并修了三处根因。
- [x] **P3 选段**（`173a66b`）：三击 = 整段，跨栏/跨页续段；`has_paragraph_evidence()` 门前置，
      没证据退回"句"。
- [x] 样张段距 bug（`4f1dd98`）：`PARA_GAP - LEAD` 让段距等于行距，段落测试一直靠标题空档过关。
- [ ] **已知缺口**：数学排版页仍然过切（arXiv 105 段 / Dummit 51 段，3 页）。
      缩进证据的事后校验（句末 ≥60%、单行 ≤25%）没能把它们挡下来，说明还有别的通路
      在切；需要逐页追（`PKOS_PARA_DEBUG=1` 已留）或换更强的证据（行末标点 + 下一行首字符类别）。
- [ ] P1.1 起（待用户放行开始 P1）
- [ ] P1.1 …
