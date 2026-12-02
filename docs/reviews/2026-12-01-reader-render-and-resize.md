# 双轴审查：阅读器变灰与卡顿（85a778b..d804f08）

日期：2026-12-02　范围：`git diff 85a778b...HEAD`（13 文件，+2174/−266，25 commits）
方式：`/skill:code-review` 双轴并行子 agent，固定点 `85a778b`（本票起点）。

## Standards

（子 agent 原文，节选；`watchdog_diff` 无 hunk 可读，改为按接缝 + 文档核对）

**正确（有证据）**
- 文档同步表满足：`docs/capabilities.md:88` 新增 10 个证据符号全部可解析；状态保持 `半通`，
  没有伪造 `可用` 或留痕（§0 状态词表）。
- §6 测试存在且**按 bug 形状**写：`layout_pass_must_not_touch_reader_state` 取真实闭包文本
  （`ui_tests.rs:126-155`），另有 3 条反向验证过的行为测试记在变更文档。
- 未做项（PNG 成本、缩放档位、印刷页码）留在原地，没删（§0）。
- 一步一个 commit（收尾表列 9 条）。

**硬违规**
| 级别 | 问题 | 处置 |
|---|---|---|
| P2 | 偏差未回写：S8 计划写「`ImageCache` 16 → 8」，代码仍是 16，结果段也没记偏差（AGENTS「偏差回写」/「逐字对得上」） | ✅ 已改常量为 8（`reader.rs`）。 |
| P2 | 悬空引用：文档指向 `docs/reviews/2026-12-01-reader-render-and-resize.md（交付时补）`，文件不存在 | ✅ 本文件即该报告。 |
| P2 | `2026-12-02-reader-render-throughput.md` 已随分支提交但无代码 | 属**已批准的下一票 S0**（用户 2026-12-02 明确要开工），非漏做；该文件开头已写「承接上一票未做两项」。 |

**判断项（基线 smell）**
- Duplicated Code：`reader.rs:117-146` 与 `:149-219` 重复 `page_size→render_scale→page_no→load→load_chars→scale_key→build_page`。
- Divergent Change：`load.rs` 同时承担目录、尺寸缓存、分段交付、跳转/缩放锚点、逐页渲染、OCR、预热。
- Data Clumps / Primitive Obsession：`(workspace_root, material_id, source)` 三件套穿透所有 `page_cache::*`；`(u32, f32)` 页/页内比例；尺寸缓存键 `(usize, u32, u32)`。
- Dead parameter：`record_progress_at` 末尾 `let _ = cx;`。

**结论：可合并，带备注。**

## Spec

（子 agent 原文，节选）

**现状断言抽查（d）** — 大部分可定位：V1/V2 ✓ `gpui-base virtual_list.rs:459`/`:324`；
V6 ✓ `view.rs:213-221`；V17 ✓ `reader_panel.rs:3979-3986`（行号偏 2 行，实质正确）；
V4 机制 ✓（渲染回调已纯化，守卫测试 `ui_tests.rs:126`）。
**V15 引用有误**：「`asset_cache.rs:20-66`」是 `CachedLoad` 的未来缓存，不是解码后的页图缓存；
后者是 `App::loading_assets`（`gpui-pre/src/app.rs:949`）、`remove_asset` 在 `:3124`。
「没有淘汰」的结论正确，引用错。→ ✅ 本文更正，变更文档同步改。

**发现**
| 级别 | 问题 | 处置 |
|---|---|---|
| **P1** | S6 的 OCR 只覆盖「本批渲染出来的页」：磁盘缓存命中或预热过的扫描页永远不跑 `ocr_focus_page`，滚过去时 `covered` 成立 → 不加载 → 选区永不到来（与 spec 写的「选区晚点能拖」不符） | ✅ 已修：OCR 块前补一段——焦点页若已在 `reader_pages` 且 `chars` 为空，也跑一次。 |
| P1 | S8「`ImageCache` 16 → 8」未做，且未列入未验证/未做 | ✅ 已改常量。 |
| P2 | 计划里承诺的测试有 4 条没落地或改名（`superseded_load_stops_at_the_next_page`、`metrics_are_parsed_once_per_material`、`pages_arrive_one_by_one`、`leaving_the_window_releases_decoded_pages`） | ✅ 变更文档的测试表按**实际落地**重写，未做的写进「未验证」。 |
| P2 | 阶段顺序与注释不符：预热循环在 OCR 块之前，文档写的是「阶段三 OCR、阶段四 预热」 | ✅ 代码注释改为「阶段三 预热、阶段四 OCR」，与执行顺序一致。 |
| P2 | 自引用过期：`sync_visible_pages` 说调用点在 `view.rs:105` 附近，实际 `:134` | ✅ 已改。 |
| — | 「涉及的文件」表漏了 `pages/materials.rs`（第三/四轮改的大纲虚拟化与树层级） | ✅ 已补。 |

**结论：可合并，带备注**（先补 OCR 覆盖面、并做或记录 ImageCache 那一项——两项都已处理）。

## 合并前必须跑的

```bash
cargo test -p ueberneon-desktop
cargo test -p ueberneon-desktop --test capabilities_evidence
```

## 结论

Standards：0 blocker / 3 P2（全部已在本次修复）／4 判断项（记为技术债，不阻断）。
Spec：2 P1（已修）+ 4 P2（已在文档更正）；0 blocker。
