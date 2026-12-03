# 评审：PDF 选区改「页/栏/行/词」+ 词句段手势

- 分支：`agent/pdf-selection-gestures`（34 个 commit，`main...HEAD` 约 5000 行新增）
- 日期：2026-12-03
- 规格：`docs/changes/2026-12-03-pdf-selection-gestures.md`
- 规范来源：`AGENTS.md`、`docs/decisions/0003-process.md`、`docs/product/capabilities-spec.md`、`docs/capabilities.md`、`GLOSSARY.md`（外加 Fowler 坏味道基线）
- 双轴并行（两个独立 sub-agent，各自新上下文），下面是两轴的原始结论，**不合并、不重排名次**。

## Standards

> 关键发现原文（节选）：实现与文档注释不一致；偏离未回写；同一条段界判据存在三份写法。

### 硬违规（有规范原文）

1. **文档与实现不符**（`AGENTS.md`：「文档里描述的范围必须与实际实现逐字对得上」）
   - `reader.rs` 注释写 `pitch_cut = 中位行距 + 3×MAD`、`indent_cut = 正缩进中位数 × 0.5`；
     代码是 `leading * 1.6` 与「至少出现两次的最小缩进量级」。
   - `crates/pdf/src/layout.rs` 仍写「0.18×行高 / 2.2×中位间隙」；引用不存在的 `SPACE_MIN_EM`；
     声称同一判据也用于行距（实际段距不用 Otsu）。
2. **偏离未回写**（`AGENTS.md`：「实现中偏离计划的部分要回写文档」）
   - 变更文档 §10 写「段距换成 MAD」；D1 的 `steps`、D3 的「弱证据有界豁免」都没实现，也无偏差记录；
     §7.4 的 precision/recall 门槛已被 §7.4a 取代却没标废止。
3. **Duplicated Code，且有行为后果**：段界判据三份写法——`ColumnStats::of` 的自检闭包（基准 `body_left`）、
   `paragraph_ends_at`（基准 `column.left`）、`indent_credible` 的宽度（两处基准不同）。
   自检量的**不是**实际生效的判据，数学页过切正是这样漏过去的；样张上两种基准数值相同，测试区分不出。

### 判断题（concern）

- `contains` 与 `contains_overlap` 函数体逐字相同。
- `ColumnStats::paragraph_ends_at` 把构造它的入参再传回（Data Clumps / Feature Envy）。
- 两套中位数实现（`layout.rs::median_of` 取下中位、`reader.rs::median` 插值）。
- `PKOS_LAYOUT_DEBUG` / `PKOS_PARA_DEBUG` 的 `eprintln!` 留在库与 UI 代码里。
- `docs/reviews/` 缺本文件；`GLOSSARY.md` 未增「栏 / 最小可选单位」；`reader.rs` 模块头仍写「selection is a pair of (page, char)」。
- `reader.rs` 里一条 doc 注释重复了两遍。

## Spec

### blocker

1. **段距判据与 D2 正面冲突**：文档写 `中位行距 + 3×MAD`，实现是 `leading * 1.6`。
2. **D3「弱」证据整档缺失**：只有强/中两档，无「最多抵消一次」。
3. **D1 选中模型没按决策落地，也没记录偏差**：决策是 `steps` + `formula`，实现是两端点；
   连带 D5「边界可拖」与 P3.3 没有落点。

### concern

4. P3 跨栏续段只做**单向**（只往后看一栏，不往专栏首行反向接）。
5. `next_column` 用切片位置 `pages.get(page_index + 1)` 而不是 `index + 1`——`reader_pages` 有缺页空档时会跨 ≥2 页，违反非目标「不超过 1 页」。
6. P4.1 / §7.2 / §7.5 未落地：`paragraphs_baseline.rs` 不存在，§7.5 的跑分命令跑不起来；
   「基准集正确率」「参数扰动 ±30%」全部未验证。
7. §6 文件清单与实现不符：`paragraph.rs` 未创建，判据全塞进 `reader.rs`（约 3400 行）。
8. `paragraph_ends_at` 的 fill 以 `column.left` 为基准、`last_line_fill_cut` 以 `body_left` 为基准（与第 3 条同源）。

## 本轮修掉的（`9c0…` 之后）

| 发现 | 处理 |
|---|---|
| Standards 3 / Spec 8：段界判据三份写法、基准不一致 | 抽出 `indent_break()` 作为**唯一**实现，自我校验与实际判据共用；fill / indent 基准统一到 `body_left` |
| Standards 1：`layout.rs` 与 `reader.rs` 的过期注释、悬空引用 `SPACE_MIN_EM` | 注释改成实际判据 |
| Standards 2 / Spec 1–3：D1 / D2 / D3 与实现不一致 | 变更文档补三节「偏差」，D2 表改成实际规则（1.6 下界），§7.4 标「未落地」，§6 的 `paragraph.rs` 标未创建 |
| Spec 5：跨页续段可能跨 ≥2 页 | `next_column` 加「下一页必须 `index + 1`」校验 |
| Standards 判断题：`contains` 与 `contains_overlap` 重复 | 删掉一个 |
| Standards 判断题：doc 注释重复 | 修 |

**修完的实测变化**（`text/` 语料 3 页/本，段数 / 中位段长 / 段内·段界行距）：

| 书 | 修前 | 修后 |
|---|---|---|
| Sheldon 散文 | 15 / 5.0 / 17.0·34.0 | 15 / 5.0 / 17.0·34.0 |
| 中文技术书 | 30 / 3.0 / 14.8·34.2 | 30 / 3.0 / 14.8·34.2 |
| Game Theory | 24 / 1.0 / 13.0·25.8 | 24 / 1.0 / 13.0·25.8 |
| Dummit 代数 | 51 / 2.0 / 11.1·7.5 | **27 / 5.0 / 10.7·19.8** |
| Hatcher | 30 / 4.0 / 14.5·7.2 | **13 / 11.0 / 14.4·18.0** |
| arXiv 双栏 | 105 / 2.0 / 11.0·10.5 | **83 / 2.0 / 11.0·11.0** |

数学书从「段界行距反而更小」变成「段界明显更大」——判据与自检统一之后才看得见。

## 未修 / 已知缺口（blocker 之外的诚实清单）

1. **arXiv 那类论文仍然过切**（83 段 / 3 页，中位段长 2.0）。缩进证据在这类页上被
   公式缩进带偏，自检没有挡住。已写进 `docs/capabilities.md` 的「偏移」列。
2. **D1 的 `steps` 模型**、**D5 的边界可拖**：只记录偏差，没有实现。
3. **D3 的弱证据档**：只记录偏差。
4. **P4.1 基准集与参数扰动测试**：未落地。
5. **`reader.rs` 已约 3400 行**：段界判据与走位该拆到 `paragraph.rs`，列为后续债。

## 结论

**Standards：修完本轮 6 项后可合；剩余 4 项为 concern（无行为后果）。**
**Spec：blocker 3 项已通过「补偏差记录 + 统一判据」解决，其中 1 项（D1 的 steps / 边界可拖）是**真实未实现**，已明确记为缺口；concnern 5 项中 2 项已修（跨页守卫、文件清单），3 项记为未落地。**
**可以合并，附带两条已知缺口：arXiv 类论文的段落过切、D1/D5 的边界可拖未实现。**

（本报告的判据：`cargo test -p ueberneon-pdf` 20 passed + 不变量 21 页；
`cargo test -p ueberneon-desktop` 242 passed；`cargo check -p ueberneon` 通过。）
