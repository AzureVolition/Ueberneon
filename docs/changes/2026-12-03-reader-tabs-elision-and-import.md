# 阅读器页签/材料库卡片的标题省略，阅读窗口去掉导入

- 分支：`agent/reader-tabs-and-import`
- 日期：2026-12-03
- 状态：**待用户确认后开始实现**

## 0. 一句话

三件小事：阅读窗口的页签**整条换成主窗口那一条**（它是另一份实现，连"限宽+省略号"和
溢出策略都漏了）；材料库卡片的标题单行省略；阅读窗口里那个**导入按钮删掉**
（导入是材料库的动作，不是阅读的动作）。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 阅读窗口页签标题限宽 | 长书名的页签宽度停在与主窗口同一个上限，标题以 `…` 收尾，`×` 仍可见可点 | UI 测试：在阅读窗口里量标题元素的宽 |
| 悬停提示的框不拉长 | 长书名的提示框按 360px 上限**换行**，不横跨屏幕 | 手工（弹层不易自动量）；实现见 `theme::title_tooltip` |
| 关掉最后一个页签 / 关闭全部 = 关掉阅读窗口 | 阅读窗口里关掉最后一本书之后窗口消失；主窗口的「关闭全部」仍只留「概览」 | UI 测试：量 `cx.windows()` 的个数 |
| 阅读窗口页签溢出与主窗口一致 | 页签多了：内层横滚、`⋯` 按钮**始终留在右边缘**、新开/切到的页签自动滚进可视区、菜单是贴按钮的浮层 | 与主窗口同一套组件（`workspace_tabs`），既有三条标签栏测试覆盖 |
| 阅读窗口页签悬停看全名 | 悬停浮出完整标题 | 手工（`Tooltip` 与主窗口同一处实现） |
| 材料库卡片标题单行 | 卡片里长书名不换行、不撑破 104px 卡片，以 `…` 收尾 | UI 测试：卡片标题元素的宽度 ≤ 卡片宽 |
| 材料库卡片悬停看全名 | 悬停浮出完整标题 | 手工 |
| 阅读窗口没有导入 | 阅读窗口的工具栏里不再有「导入」；主窗口材料页的「导入…」与材料库的「选择文件…／导入」**都还在** | UI 测试：阅读窗口里找不到该按钮，主窗口里能找到 |
| 其余不变 | 大纲/详情/重新解析、页签关闭与切换、材料库网格布局都不动 | 既有测试不改断言 |

## 2. 范围 / 非目标

**范围内**：`shell/reader.rs`（页签条）、`shell/tabs.rs`（把标题盒抽成共用件）、
`library.rs`（卡片标题）、`pages/materials.rs`（阅读工具栏去掉导入）。

**非目标**：

- 不改主窗口标签栏的行为（拖拽/菜单/溢出逻辑一个字不改；只加一个"要不要显示拆分提示"
  的参数、以及与阅读窗口共用的入口）。
- 不给阅读窗口加**新的**页签能力（比如"新建材料页签"按钮）。这次只是让它用主窗口那条。
- 不改 `×` 关闭行为、不改页签的持久化（`reading/tabs.rs`）。
- 不加「导入」的新入口，也不改导入流程本身。
- 不改 `×` 关闭行为、不改页签的持久化（`reading/tabs.rs`）。

## 3. 现状（每条都用 `rg` 核过，行号为改动前 `15b4167`）

### 3.1 阅读窗口的页签是**另一份实现**

1. `shell/reader.rs:17` `fn material_tabs(...)` 自己画一条页签条；标题是裸的
   `div().child(title)`（`:61`）——没有宽度上限、没有 `text_ellipsis`、没有 tooltip。
2. 主窗口那条是 `shell/tabs.rs:154` `fn tab_title(...)`：`max_w(px(TAB_TITLE_MAX_W))`
   （`:157`，`TAB_TITLE_MAX_W = 180.`，`:16`）+ `min_w_0` + `overflow_hidden` +
   `whitespace_nowrap` + `text_ellipsis`，并带 `debug_selector("workspace-tab-label-{ix}")`
   （`:198`）。
3. 也就是说：**2026-11-25 那次「标签标题限宽」只修了主窗口这一份**
   （`docs/changes/2026-11-25-tab-title-width.md`），阅读窗口这一份漏了。
   两份形状一样、行为不同，是典型的重复实现。

### 3.2 材料库卡片的标题

4. `library.rs:283` 卡片宽固定 `card_w = 104.0`；标题是 `library.rs:328`
   `.child(div().text_xs().child(title))`——没有 `w_full` / `min_w_0` / `nowrap` /
   `ellipsis`，也没有 tooltip。书名一长就换行，把卡片撑成两三行。

### 3.3 阅读窗口里的导入按钮

5. `pages/materials.rs:194` `fn toolbar(...)`（**只被阅读窗口用**：唯一调用点
   `pages/materials.rs:167`，在 `render_reader` 里）在 `:306` 放了
   `Button::new("material-import").label("导入")`。
6. 主窗口的导入入口是另外两处，都在材料库这一侧：`library.rs:601` `pick-pdf`
   （「选择文件…」）、`library.rs:611` `import-pdf`（「导入」）；材料页头部还有
   `pages/materials.rs:104` `library-open-import`（「导入…」）。**这三处都保留**。

## 4. 设计决策

### D1 阅读窗口**整条**页签栏换成主窗口那一条（用户：按主窗口的策略来）

`shell/reader.rs::material_tabs` 整块删掉，`reader.rs::render` 直接用
`tabs::workspace_tabs(view, cx)`。于是"限宽 + 省略号 + 悬停看全名"**和**溢出策略一起接回来：

- 内层 `overflow_x_scroll` + `track_scroll`，新开/切到的页签 `reveal_tab` 自动滚进来；
- 外层不滚，`⋯` 按钮固定在右边缘（`the_tab_menu_button_stays_inside_the_window` 守的就是这条）；
- `⋯` 菜单是贴按钮的浮层，动作是「关闭其他 / 关闭全部」。

理由：这次 bug 的根因就是"同一条页签栏写了两份，修一份漏一份"。溢出策略也是同一件事——
只共用标题盒，下次改溢出又要写两遍。

**唯一的差异**：阅读窗口里没有"拖到正文区域拆分为新窗口"的落点（拆窗的 drop target 在
主窗口中栏，`shell/mod.rs` 的 `tear_off_tab`），所以 `⋯` 菜单里那句提示按参数隐去：
`tab_menu_overlay(view, tear_off: bool, window, cx)`，主窗口 `true`、阅读窗口 `false`。
（`workspace_tabs` 本身不需要这个参数——提示长在菜单里。）

空状态：页签全关时主窗口那条只剩 `⋯`，阅读窗口则要保留今天那句
"没有打开的材料。在主窗口材料库里双击一份材料。"——由 `reader.rs` 在页签为空时补一行。

### D1b 阅读窗口也要画 `⋯` 的浮层

`tabs::tab_menu_overlay` 现在只在主窗口外壳里画（`shell/mod.rs:1225`）。阅读窗口用了同一条
页签栏，就必须在同一层也画它，否则点 `⋯` 什么都不出现。两个窗口各是各的 `WorkspaceView`，
`tab_menu_open` / `tab_menu_at` 是各自的状态，不会互串。

### D2 材料库卡片：标题单行 + 悬停看全名

卡片宽固定，标题加 `.w_full().min_w(0.).overflow_hidden().whitespace_nowrap().text_ellipsis()`
并与卡片同一行高；完整标题挂 `Tooltip`（与 D1 同一个用法）。
不做的：不把卡片改成可变宽、不做两行截断（两行仍然会撑高网格）。

### D3 阅读窗口删掉导入按钮，别处不动

删 `pages/materials.rs:305-311` 那一个按钮。`toolbar()` 只服务阅读窗口，所以不需要新增
「按窗口分支」的参数——少一个开关就少一条以后会写错的路径。

## 5. 计划步骤（每步一个 commit）

| # | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `refactor(desktop): 页签栏收一个 `TabStripMode`（两个窗口的唯一差异）` | `tabs.rs`：`TabStripMode { tear_off, drag }`，`workspace_tabs` / `tab_menu_overlay` 都收它；主窗口 `MAIN`，行为不变 | 既有标签栏 4 条测试断言不动且全绿 |
| 2 | `fix(desktop): 阅读窗口改用主窗口那条页签栏` | `reader.rs` 删 `material_tabs`、用共用条 + 补 `⋯` 浮层 + 空状态提示 | 新测试：阅读窗口里长书名的标题宽停在上限 |
| 3 | `fix(desktop): 材料库卡片标题单行省略 + 悬停看全名` | `library.rs` 卡片标题 | 新测试：卡片标题宽 ≤ 卡片宽 |
| 4 | `fix(desktop): 阅读窗口去掉导入按钮` | `pages/materials.rs` 删那一个按钮 | 新测试：阅读窗口工具栏里没有导入；主窗口材料页仍有 `library-open-import` |
| 5 | `docs(desktop): capabilities / 变更文档回填` | 见 §6 | `--test docs_hygiene --test capabilities_evidence` |

## 6. 涉及的文件 / crate / 数据 / 文档

- `apps/desktop/src/app/shell/tabs.rs`：`tab_title` 签名 + 可见性。
- `apps/desktop/src/app/shell/reader.rs`：页签条用共用标题盒 + tooltip。
- `apps/desktop/src/app/library.rs`：卡片标题。
- `apps/desktop/src/app/pages/materials.rs`：删阅读工具栏的导入按钮。
- `apps/desktop/src/app/ui_tests.rs`：三条新测试。
- 文档：本文件的进度与收尾；`docs/capabilities.md` 的「标签栏」行（`:130`）——范围现在覆盖
  阅读窗口了，所以**状态退回 `半通`**（旧的 2026-11-25 留痕只验过主窗口），证据补上
  `the_reader_tab_title_stops_at_the_width_cap` 与 `shell/reader.rs::material_tabs`；
  `capabilities-spec.md` §5 加一条「页签栏只有一条实现」；材料库卡片标题的证据登记在
  同一行的 `a_library_card_title_stays_inside_the_card`。

**数据/迁移**：无。

## 7. 测试

| 测试 | 断言 |
|---|---|
| `long_tab_titles_stop_at_the_width_cap`（既有） | 主窗口长标题停在 `TAB_TITLE_MAX_W`（共用之后仍成立） |
| `short_tab_titles_keep_their_own_width`（既有） | 短标题不被撑满 |
| `the_tab_menu_button_stays_inside_the_window`（既有） | `⋯` 不被标签推出窗口 |
| `the_reader_tab_title_stops_at_the_width_cap`（新） | 阅读窗口里长书名的标题宽 ≤ 上限；把阅读窗口改回裸 `div` 必红 |
| `a_library_card_title_stays_inside_the_card`（新） | 卡片标题宽 ≤ 卡片宽（104px）；去掉省略必红 |
| `the_reader_window_has_no_import_button`（新） | 阅读窗口里找不到 `material-import`；同时断言主窗口的 `library-open-import` 还在（防止"顺手把别处的导入也删了"） |

命令：

```bash
cargo fmt -p ueberneon-desktop
cargo test -p ueberneon-desktop
cargo check -p ueberneon
cargo test -p ueberneon-desktop --test docs_hygiene --test capabilities_evidence
```

人工验证（交付时给用户的命令）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/reader-tabs-and-import
scripts/dev-desktop.sh
```

看三件事：① 阅读窗口里长书名的页签被截断、悬停能看全；② 材料库里卡片名不换行；
③ 阅读窗口里没有「导入」，主窗口材料页的「导入…」还在。

## 8. 风险与回滚

| 风险 | 应对 |
|---|---|
| `tab_title` 改签名波及主窗口（拖拽浮标 `TabDragPreview` 也调它） | 第一步只改签名、行为不变；既有两条测试断言不动，红了就说明行为变了 |
| 阅读窗口换成共用页签栏后外观变了（背景/间距/激活样式与主窗口一致） | 这是"按主窗口的策略来"的直接后果，记进文档；不满意就只共用标题盒、保留原样式（一步之差） |
| 阅读窗口的 `⋯` 菜单没画 | 第二/三步：`reader.rs::render` 必须同时加 `tab_menu_overlay`，否则点 `⋯` 无反应 |
| 卡片标题加 `nowrap` 后长词（无空格中文）仍撑破 | `text_ellipsis` + `overflow_hidden` 已在同一级；测试直接量宽度 |
| 删导入按钮连带删了主窗口入口 | 新测试同时断言主窗口的 `library-open-import` 仍在 |
| 回滚 | 四步各自独立 commit；第 1 步是纯重构可单独回退 |

## 9. 需要用户拍板的决策点

1. **阅读窗口页签溢出怎么办**：本次只限宽（页签多了会被裁掉），还是顺手做成可横向滚动？
   （主窗口那套有滚动 + `⋯` 菜单，阅读窗口没有。）
2. **材料库卡片标题**：单行省略（推荐，网格高度不变）还是两行截断（信息多一点，网格会变高）？

## 10. 进度

- [x] worktree `.worktrees/reader-tabs-and-import` + 变更文档
- [x] §9 两条已定：按主窗口策略（整条共用）、卡片标题单行省略
- [x] 第 1 步 `refactor(desktop): 页签栏菜单的"拆分窗口"提示改成调用方决定`
- [x] 第 2 步 `fix(desktop): 阅读窗口改用主窗口那条页签栏`
- [x] 第 3 步 `fix(desktop): 材料库卡片标题单行省略 + 悬停看全名`
- [x] 第 4 步 `fix(desktop): 阅读窗口去掉导入按钮`
- [x] 第 5 步 文档

## 11. 实现记录

1. **共用而不是再抄一份**：`shell/reader.rs::material_tabs` 里那 70 行自己画的页签条删掉，
   只剩「调 `tabs::workspace_tabs`」+ 空状态提示 + status 提示。阅读窗口因此白拿到
   横向滚动、右端固定的 `⋯`、`reveal_tab` 自动滚进可视区。
2. **菜单浮层要有人画**：`tab_menu_overlay` 原来只在主窗口外壳里画；阅读窗口用了同一条
   页签栏就也得画，否则点 `⋯` 什么都不出现。`render` 里补上（`tear_off = false`）。
3. **`Button` 不会从 id 生成 debug selector**（踩过）：`debug_bounds` 找的是
   `debug_selector`，不是 element id。所以工具栏三个动作、主窗口的「导入…」都显式挂了。
   没有这一步，测试里 `debug_bounds` 永远是 `None`——那条"主窗口导入还在"的断言当场假绿。
4. **两次变异都真跑过**：
   - 卡片标题去掉 `nowrap/ellipsis` → 标题高 58.5px（三行）→ `a_library_card_title_stays_inside_the_card` 红；
   - 把导入按钮加回去（带同一 selector）→ `the_reader_window_has_no_import_button` 红。

## 12. 收尾

### 实际改动

| 位置 | 改了什么 |
|---|---|
| `apps/desktop/src/app/shell/tabs.rs` | `tab_menu_overlay` 收 `tear_off: bool`（阅读窗口隐去"拖到正文区域拆分为新窗口"）；`workspace_tabs` 的文档说明两个窗口共用同一条 |
| `apps/desktop/src/app/shell/reader.rs` | `material_tabs` 改成调共用页签栏 + 空状态 + status；`render` 补 `tab_menu_overlay(view, false, ..)` |
| `apps/desktop/src/app/shell/mod.rs` | 主窗口调用点传 `tear_off = true`（行为不变） |
| `apps/desktop/src/app/library.rs` | 卡片标题单行省略 + 悬停看全名 + `debug_selector` |
| `apps/desktop/src/app/pages/materials.rs` | 删阅读工具栏的导入按钮；工具栏三个动作与主窗口「导入…」挂 `debug_selector` |

### 测试结果

```
cargo test -p ueberneon-desktop                          # 262 passed, 2 ignored
cargo test -p ueberneon-desktop --test docs_hygiene --test capabilities_evidence
cargo check -p ueberneon                                 # 旧代码不回归
```

### 未做 / 后续

1. **没做的**：阅读窗口的页签栏外观现在与主窗口完全一致（背景色、间距、激活样式）。
   如果不喜欢，回退方式是把 `material_tabs` 里那一行换回自己画的版本——但那就又回到
   "两份实现"，不建议。
2. **需要用户验**：长书名在阅读窗口里的截断与悬停；材料库卡片标题单行；阅读窗口没有导入。
   验完我才把 `capabilities.md` 的「标签栏」从 `半通` 转回 `可用`（那一行的范围现在覆盖了
   阅读窗口，按规矩要有新的亲手留痕）。

## 13. 评审后修正（双轴，2026-12-03）

报告：`docs/reviews/2026-12-03-reader-tabs-and-import.md`。两个轴都报了"防导入回来的断言
是空转"，Spec 轴还报了一个**真 bug**。

1. **P1 阅读窗口点「关闭全部」冒出关不掉的「概览」**（Spec）：`close_all_tabs` /
   `close_tab_at` 在页签清空时无条件补一个固定的「概览」；两个窗口共用页签栏之后，
   阅读窗口也能点「关闭全部」——于是页签条写着「概览」（`pinned`，没有 ×），
   `apply_tab(Overview)` 又不动 `current_material`，正文还是原书。
   修：副窗口（`is_secondary_window`）不补概览；补
   `closing_every_reader_tab_leaves_no_overview_tab`（变异验过：把守卫去掉 → 红，
   实得 `["概览"]`）。
2. **P1 "没有导入"的断言是空转**（两轴都报）：`debug_bounds` 只认 `debug_selector`，
   而被删按钮的 id 是 `material-import`、从来没挂过 selector → 断言恒 `None`，
   按**原形状**把按钮加回去照样绿（我上一次变异时顺手加了 selector，那不是 bug 形状）。
   修：改用源码级断言 `the_reader_toolbar_source_has_no_import_button`（读
   `pages/materials.rs`，断言 `material-import` 不再出现）。变异验过：原样加回去 → 红。
3. **P2 阅读窗口白拿到拖拽**（Spec）：共用件把 `on_drag/on_drop` 一起带过来了，而 §2 说
   不给阅读窗口加新能力。修：`TabStripMode { tear_off, drag }` 两个字段分别管
   "菜单里的拆窗提示"与"页签可拖动重排"，阅读窗口 `READER { false, false }`。
   （同时把 `mod.rs` 里那个裸 `true` 换成了具名模式。）
4. **P2 smell：省略配方又被抄了一份**（Standards）：`tabs.rs::tab_title`、`library.rs` 卡片标题、
   大纲条目三处各写一遍 `min_w_0 + overflow_hidden + nowrap + text_ellipsis`。
   修：抽 `theme::ellipsis_line()`，三处共用。卡片宽也导出成
   `library::LIBRARY_CARD_W`，测试不再手抄 104。
5. **P2 文档三处对不上**：§5 写 `workspace_tabs` 收 `tear_off`（实际在 `tab_menu_overlay`）、
   §6 说 capabilities 那行"先不动"（实际已退 `半通`）、§8 把拖拽浮标写成 `tab_drag_preview`
   （实际是 `TabDragPreview`）。已逐条改。

### 复验（评审后）

```
cargo fmt -p ueberneon-desktop --check    # 干净
cargo test -p ueberneon-desktop          # 264 passed, 2 ignored
cargo test -p ueberneon-desktop --test docs_hygiene --test capabilities_evidence
```

三次变异实际跑过：原样加回导入按钮 → 源码断言红；去掉 `is_secondary_window` 守卫 →
阅读窗口"关闭全部"红（实得 `["概览"]`）；去掉卡片标题的 `nowrap/ellipsis` → 标题高 58.5px 红。

## 14. 用户手工反馈后追加（2026-12-03）

用户验完前四步，报了两件事，都是"做得不对"而不是"没做"：

1. **悬停提示的框太长**（材料库与阅读器都有）。原因：`Tooltip::new(text)` 让弹层按**整行**排，
   一本长书名就拉出一条横跨屏幕的框。改：`theme::title_tooltip(text)` 用自定义内容，
   `max_w(360px)` + `whitespace_normal` 换行；页签与卡片标题共用它。
2. **「关闭全部」/ 关掉最后一个页签，应该彻底关掉阅读器**。改：`is_secondary_window` 时
   清空页签 → `persist_ui`（把"开过哪几本"写回空表，否则下次打开会恢复一堆刚被关掉的页签）
   → `window.remove_window()`。主窗口的「关闭全部」不变（仍补「概览」）。

测试：`closing_the_last_reader_tab_closes_the_reader_window` 量 `cx.windows()` 的个数——
页签 × 关最后一个、`⋯`→「关闭全部」各关一次，两次都要回到开窗前的窗口数；
再验一遍主窗口的「关闭全部」窗口还在、并且留着「概览」。
（关掉的窗口句柄已失效，不能再 `paint`——第一次写这条测试时踩了。）
