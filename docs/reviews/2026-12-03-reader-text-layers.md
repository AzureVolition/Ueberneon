# 评审：阅读器文字层（正文/小字/页眉页脚）+ 跨页选区

- 分支：`agent/reader-text-layers`
- 评审范围：`git diff main...HEAD`（`f8c2324`…`7781904`，6 个实现/文档 commit）
- 规格：`docs/changes/2026-12-03-reader-text-layers.md`
- 方式：双轴并行子评审（Standards / Spec），只读；主会话按报告修正后复跑全量测试
- 日期：2026-12-03

## Standards（是否符合仓库文档化的规范）

**结论：无硬违规阻断，OK with notes。**

| # | 级别 | 发现 | 处理 |
|---|---|---|---|
| S1 | blocker | 变更文档与实现相反：§4 D7 写的夹取方向反了（“向下拖 = +1 页第一行”），§4 D8 / §6 仍写“move/up 挪到阅读区容器”而实际挂页槽。违反 AGENTS.md「文档里描述的范围必须与实际实现逐字对得上」 | **已修**：D2/D7/D8、§6 文件清单、§12 表格回写成实现的样子 |
| S2 | concern | 文档里的测试名 `page_at_maps_the_page_gap_to_the_nearest_page` 不存在（真名 `a_point_in_the_gap_maps_to_the_nearest_page`）；同文件头部状态还写“待用户确认后开始实现” | **已修**：§7.2、§10、§11 换成真名；头部状态改“已实现，待用户亲手验收” |
| S3 | concern | `page_at` 的文档注释仍说“挂在阅读区容器上”，与实现相反（注释即契约） | **已修** |
| S4 | concern（smell） | Duplicated code：「字号可信→用字号，否则退行高」在 `classify_layers` 出现两次；「必须相邻页」的守卫写三份（`previous_column` / `next_column` / `adjacent_page`）；`layer_of` 与 `line_word_count` 重复同一条 `columns→lines` 导航链 | **已修**：`line_size()`、`adjacent_index()`、`Layout::line_at` / `layer_at` |
| S5 | concern（smell） | Data clump / primitive obsession：`(page, x, y)` 三元组贯穿 `page_at` → `begin/extend_selection`；`layer_edge(..., at_end: bool)` 是双义 flag | `layer_edge` **已改成** `LayerEdge::{First, Last}`；`(page,x,y)` 收敛成 `PagePoint` **未做**，记进变更文档 §12 未做项 |

## Spec（是否忠实实现变更文档）

**结论：无阻断，OK with notes；两项 P1 已在本轮补上。**

| # | 级别 | 发现 | 处理 |
|---|---|---|---|
| P1 | blocker | 三击“向后”跨页没有测试：§1 要“后 + 前，各 ≤1 页”，实际只有“向前”那条；`paragraph_end_extended` 的跨页分支无断言 | **已补** `a_triple_click_at_the_page_bottom_reaches_the_next_page` |
| P2 | blocker | §1“页眉页脚不被吞”半做：跨页用例只放页脚，书眉（Furniture）没有“不进 `selection_text`”的断言 | **已补**：跨页拖动用例的第 2 页加一行 `running head`（Furniture），断言不进文本 |
| P3 | concern | §4 D2 第 3 条写 `font_size > 4.0`，实现是 `> 0.0` —— 不可信字号的垃圾行会被塞进小字层 | **已修**：行字号本身也要 `> 4.0`；与 `line_size()` 合并 |
| P4 | concern | §4 与实现互相矛盾（D2 第 4 条“主正文块”规则、D7 方向、D8 挂点），§11 记了偏差但 §4/§6 没回写 | **已修**（同 S1） |
| P5 | concern | §6/§11 要求把已知缺口写进 `capabilities.md` 的偏移列，但该行状态是 `半通`，按表契约偏移必须为空 | **已定**：缺口写在 `capabilities-spec.md` §2.7；等用户验收、状态转 `可用(偏移)` 时再挪进偏移列（理由已写进变更文档 §11） |
| P6 | concern | `page_at` 夹了 x 的右缘，违反 D8“x 不夹”，与左缘不对称 | **已修**：两侧都不夹；补 `a_point_beside_a_page_keeps_x_outside` |
| P7 | concern | 现状断言行号对不上：§3.2.3 `PageLayout::new_with` 实际在 `:922`，§3.2.2 `classify_words` 实际在 `:496` | **已修**（逐条 `rg` 核过） |
| P8 | concern | `view.rs` 注释仍写“三击留给 P3 的整段”，已过期 | **已修** |

## 评审之外，主会话自查发现的一处假绿

`a_triple_click_on_a_continued_paragraph_starts_on_the_previous_page` 原来的样张**没有段落证据**
（一页只一段、行距处处相同、只有一行缩进 → `indent_unit` 学不出来），`paragraph_span` 返回
`None`，三击悄悄退化成“选句”，而断言恰好也满足。补“向后跨页”那条测试时撞出来的。

已改：两条段落跨页测试都用“两段 + 段距 24”的样张，并额外断言整段才有的第一句
（`carried one.`）——退化成选句时这条会红。

## 复验

```
cargo fmt -p ueberneon-pdf -p ueberneon-desktop --check   # 干净
cargo test -p ueberneon-pdf                              # 26 passed
cargo test -p ueberneon-desktop                          # 254 passed, 1 ignored
cargo check -p ueberneon                                 # 通过（旧代码不回归）
PKOS_LAYOUT_CORPUS=~/.ueberneon/test-corpus/text \\
  cargo test -p ueberneon-pdf --test layout_invariants    # 21 页 / 9 份文件全部成立
cargo test -p ueberneon-desktop --test docs_hygiene --test capabilities_evidence
```

## 结论

Standards：5 项（1 blocker 已修、4 concern，其中 4 项已修、1 项记为债）。最严重项是
**文档与实现相反**（S1），已修。
Spec：8 项（2 blocker 已补测试、6 concern，其中 5 项已修、1 项已定口径）。最严重项是
**三击“向后”跨页没有测试**（P1），已补。

两轴合并后的唯一待办不在代码里：`capabilities.md` 那一行的 `可用` 只能由用户亲手验过再填。

## 第二轮（D9：三击在续页上不弃权）

范围：`git diff 3a8fcee...HEAD`（`fe1a414` 探针、`0891917` D9）。规格 = 变更文档 §13。
Spec 轴结论 **BLOCK**（两个 P1），Standards 轴 **OK with notes**（两个 P1）。

| # | 轴 | 级别 | 发现 | 处理 |
|---|---|---|---|---|
| D9-1 | 两轴 | blocker | `continues_paragraph` 拿 `first.font_size` 比 `Layout.body_size`；后者在字号不可信时是行高中位 → 字号护栏在 Hatcher 类书上恒不触发 | **已修**：改用 `Layout::line_size(first)` |
| D9-2 | Spec | blocker | 句读护栏没有会红的测试：三条新测试只验“接”，删掉 `ends_at_paragraph_end` 仍全绿 | **已补** `a_paragraph_that_ends_at_the_page_bottom_does_not_leak`；两次变异实测（删护栏 / 换宽句末集）都会红 |
| D9-3 | Spec | concern | `ends_with_sentence_punct` 把 `; ：` 也算说完，段末以冒号断行会少接一页，代价表只写了“句点” | **已收窄**：跨页用新谓词 `ends_with_terminal_stop`；补 `a_colon_at_the_page_bottom_still_continues` |
| D9-4 | 两轴 | concern | `capabilities.md` 证据列漏了 D9 的测试名 | **已补**（含两条新测试，`capabilities_evidence` 校验通过） |
| D9-5 | Standards | concern | `paragraph_span` 文档仍写“没有段落证据时返回 None”（D9 已删）；`ends_at_paragraph_end` 挂在 `&self` 上却不读它、向前那一支还白算一遍统计量；`classify_layers` 与 `body_size` 各重算一遍“字号/行高”；`has_paragraph_evidence` 的说明黏到了 `ends_between` 的文档上 | **已修**：文档重写；`ends_at_paragraph_end` 变自由函数；`classify_layers` 收 `body_size`、行尺寸统一走 `line_size`；注释归位 |
| D9-6 | Spec | concern | 变更文档 §13 的代价写“数学排版页会变成整栏 + 续接”——用探针扫语料 18 页，Body 行**没有一处**“证据无”，D9 对 arXiv/Dummit 行为无变化 | **已改**：§13 代价段按实测重写，并写明只影响原本没证据的页 |

复验（第二轮）：

```
cargo fmt -p ueberneon-pdf -p ueberneon-desktop --check   # 干净
cargo test -p ueberneon-pdf                              # 26 passed
cargo test -p ueberneon-desktop                          # 259 passed, 2 ignored
cargo test -p ueberneon-desktop --test docs_hygiene --test capabilities_evidence
```
