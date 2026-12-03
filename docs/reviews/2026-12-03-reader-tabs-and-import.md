# 评审：阅读器页签/材料库卡片标题省略、阅读窗口去掉导入

- 分支：`agent/reader-tabs-and-import`
- 范围：`git diff main...HEAD`（`e13177b`…`1978161`，4 个代码 commit + 2 个文档 commit）
- 规格：`docs/changes/2026-12-03-reader-tabs-elision-and-import.md`
- 方式：双轴并行子评审（Standards / Spec），只读；主会话按报告修正后复跑全量测试
- 日期：2026-12-03

## Standards（是否符合仓库文档化的规范）

**结论：OK with notes（1 个 P1 已修）。**

| # | 级别 | 发现 | 处理 |
|---|---|---|---|
| S1 | blocker | 「阅读窗口没有导入」的断言是**空转**：`debug_bounds("reader-toolbar-import").is_none()`——被删按钮的 id 是 `material-import`、从来没有 `debug_selector`，而 `debug_bounds` 只查 debug selector。按**原形状**把按钮加回去依然绿（我上一次变异时顺手加了 selector，那不是 bug 形状）。违反 AGENTS「修好了必须附一条在 bug 形状下会红的测试」 | **已修**：新增源码级断言 `the_reader_toolbar_source_has_no_import_button`（读 `pages/materials.rs`，断言 `material-import` 不再出现）。变异实测：原样加回去 → 红 |
| S2 | concern | 文档未逐字对上：§5 写 `workspace_tabs` 也收 `tear_off`（实际只在 `tab_menu_overlay`）；§6 说 capabilities 那行"先不动"（实际已退 `半通`）；§8 把拖拽浮标写成 `tab_drag_preview`（实际 `TabDragPreview`） | **已修**（§5/§6/§8 逐条改；§13 记了修正） |
| S3 | concern | `capabilities.md:130` 的旧留痕没标"仅主窗口"，容易被读成整行已验 | **未改那一格**：那是用户的留痕，agent 不往里写自己的话。改在文档侧：§6 与新 §13 都写明"旧留痕只验主窗口"，行内证据已补阅读窗口那条测试 |
| S4 | concern（smell） | Duplicated Code：`library.rs` 卡片标题把 `tabs.rs::tab_title` 的省略配方又抄了一遍——而这次改动的主题正是"别抄两份"；`ui_tests.rs` 手抄 `card_w = 104.0`；`mod.rs` 裸 `true` | **已修**：抽 `theme::ellipsis_line()`（tabs / 卡片 / 大纲三处共用）、导出 `library::LIBRARY_CARD_W`、`TabStripMode::{MAIN, READER}` 取代裸 bool |

## Spec（是否忠实实现变更文档）

**结论：BLOCK 过一个真 bug，已修并补测试。**

| # | 级别 | 发现 | 处理 |
|---|---|---|---|
| P1 | blocker | **阅读窗口点「关闭全部」冒出一个关不掉的「概览」页签**：`close_all_tabs` / `close_tab_at` 在页签清空时无条件补固定的「概览」；共享页签栏之后阅读窗口也能点「关闭全部」→ 页签条写「概览」（`pinned`，无 ×），`apply_tab(Overview)` 不动 `current_material`，正文仍是原书。与 §4 D1「页签全关时阅读窗口只留那句提示」矛盾，且无测试 | **已修**：副窗口（`is_secondary_window`）不补概览；新增 `closing_every_reader_tab_leaves_no_overview_tab`（变异验过：去掉守卫 → 红，实得 `["概览"]`） |
| P2 | concern | 阅读窗口白拿到拖拽（`on_drag/on_drop` 随共用件一起生效），而 §2 说"不给阅读窗口加新的页签能力"；`TabDrag` 只带索引、不带来源 | **已修**：`TabStripMode { tear_off, drag }`，阅读窗口 `READER { false, false }` |
| P2 | concern | 防导入回来的断言空转（同 S1） | **已修**（同 S1） |
| P2 | concern | 文档：卡片标题测试未登记进 `capabilities.md`；§6 与 §12 矛盾；§8 的 `tab_drag_preview` 不存在 | **已修**：证据补 `a_library_card_title_stays_inside_the_card`；§6 重写；§8 更正 |

## 复验

```
cargo fmt -p ueberneon-desktop --check    # 干净
cargo test -p ueberneon-desktop          # 264 passed, 2 ignored
cargo test -p ueberneon-desktop --test docs_hygiene --test capabilities_evidence
cargo check -p ueberneon                 # 旧代码不回归
```

三次变异实际跑过（不是"应该会红"）：

1. 把导入按钮**按原形状**加回去 → `the_reader_toolbar_source_has_no_import_button` 红；
2. 去掉 `is_secondary_window` 守卫 → `closing_every_reader_tab_leaves_no_overview_tab` 红；
3. 去掉卡片标题的 `nowrap/ellipsis` → 标题高 58.5px（三行）→ `a_library_card_title_stays_inside_the_card` 红。

## 结论

Standards：4 项（1 blocker 已修、3 concern，其中 2 已修、1 改在文档侧并说明理由）。最严重项是
**"没有导入"的断言空转**（S1），已用源码级断言补上并验过红。Spec：4 项（1 blocker 已修、3 concern 全修）。
最严重项是 **阅读窗口「关闭全部」后冒出关不掉的「概览」页签**（P1），已修并补测试。

两轴合并后剩下的待办只有一件：`capabilities.md`「标签栏」的 `可用` 要等用户在**两个窗口**上
都验过一次再填。

## 追加：用户手工验后报的两条（同一天）

| # | 轴 | 级别 | 发现 | 处理 |
|---|---|---|---|---|
| U1 | 用户 | blocker | 悬停提示的框太长（材料库与阅读器）：`Tooltip::new(text)` 按整行排，长书名拉出横跨屏幕的框 | **已修**：`theme::title_tooltip` 用自定义内容 `max_w(360px)` + 换行；两处共用 |
| U2 | 用户 | blocker | 「关闭全部」与"关掉最后一个页签"应当**彻底关掉阅读窗口**，不是留一个空窗口 | **已修**：副窗口清空页签后 `persist_ui` + `window.remove_window()`；补 `closing_the_last_reader_tab_closes_the_reader_window`（量 `cx.windows()`），主窗口的「关闭全部」行为不变 |

这两条是"做得不对"而不是"没做"——都不在变更文档的验收表里，是手工验才看得出来的形状。
复验：`cargo test -p ueberneon-desktop` → 264 passed / 2 ignored。
