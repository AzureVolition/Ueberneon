# 阅读器页签/材料库卡片的标题省略，阅读窗口去掉导入

- 分支：`agent/reader-tabs-and-import`
- 日期：2026-12-03
- 状态：**待用户确认后开始实现**

## 0. 一句话

三件小事：阅读窗口的页签标题**接回主窗口那套限宽+省略号**（它是另一份实现，漏了那次修复）；
材料库卡片的标题单行省略；阅读窗口里那个**导入按钮删掉**（导入是材料库的动作，不是阅读的动作）。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 阅读窗口页签标题限宽 | 长书名的页签宽度停在与主窗口同一个上限，标题以 `…` 收尾，`×` 仍可见可点 | UI 测试：在阅读窗口里量 `reader-tab-label-*` 的宽 |
| 阅读窗口页签悬停看全名 | 悬停浮出完整标题 | 手工（`Tooltip` 与主窗口同一处实现） |
| 材料库卡片标题单行 | 卡片里长书名不换行、不撑破 104px 卡片，以 `…` 收尾 | UI 测试：卡片标题元素的宽度 ≤ 卡片宽 |
| 材料库卡片悬停看全名 | 悬停浮出完整标题 | 手工 |
| 阅读窗口没有导入 | 阅读窗口的工具栏里不再有「导入」；主窗口材料页的「导入…」与材料库的「选择文件…／导入」**都还在** | UI 测试：阅读窗口里找不到该按钮，主窗口里能找到 |
| 其余不变 | 大纲/详情/重新解析、页签关闭与切换、材料库网格布局都不动 | 既有测试不改断言 |

## 2. 范围 / 非目标

**范围内**：`shell/reader.rs`（页签条）、`shell/tabs.rs`（把标题盒抽成共用件）、
`library.rs`（卡片标题）、`pages/materials.rs`（阅读工具栏去掉导入）。

**非目标**：

- 不改阅读窗口的页签交互（不加拖拽换位、不加 `⋯` 菜单、不加滚动条）。页签多了怎么办
  是另一个问题：这个窗口只开材料，通常两三张；真要溢出，先按第 4 步把标题限住。
- 不动主窗口的标签栏（`shell/tabs.rs` 的拖拽/菜单/溢出逻辑一个字不改，只把 `tab_title`
  的可见性从私有放宽到 `pub(super)`）。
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

### D1 共用一份「标题盒」，不再各写一遍

把 `shell/tabs.rs:154` 的 `tab_title` 放宽到 `pub(super)`，阅读窗口直接调它；
`debug_selector` 的 id 前缀做成参数（`tab_title(id: String, title: String)`）——
主窗口传 `workspace-tab-label-{ix}`，阅读窗口传 `reader-tab-label-{ix}`。

理由：这两个标题盒的规则必须永远一致（同一个上限、同一个省略号、同一种 tooltip）。
各写一份就是这次这个 bug 的来源；再写一份，下次改上限又要漏一处。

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
| 1 | `refactor(desktop): 页签标题盒抽成共用件` | `tab_title` 带 id 参数、放宽到 `pub(super)`；主窗口调用点跟着改（行为不变） | 既有 `long_tab_titles_stop_at_the_width_cap` / `short_tab_titles_keep_their_own_width` 断言不动且全绿 |
| 2 | `fix(desktop): 阅读窗口页签标题限宽 + 悬停看全名` | `reader.rs` 用共用标题盒 + `Tooltip` | 新测试：阅读窗口里量 `reader-tab-label-*` |
| 3 | `fix(desktop): 材料库卡片标题单行省略 + 悬停看全名` | `library.rs` 卡片标题 | 新测试：卡片标题宽 ≤ 卡片宽 |
| 4 | `fix(desktop): 阅读窗口去掉导入按钮` | `pages/materials.rs` 删那一个按钮 | 新测试：阅读窗口里没有 `material-import`，主窗口材料页仍有 `library-open-import` |
| 5 | `docs(desktop): capabilities / 变更文档回填` | 见 §6 | `--test docs_hygiene --test capabilities_evidence` |

## 6. 涉及的文件 / crate / 数据 / 文档

- `apps/desktop/src/app/shell/tabs.rs`：`tab_title` 签名 + 可见性。
- `apps/desktop/src/app/shell/reader.rs`：页签条用共用标题盒 + tooltip。
- `apps/desktop/src/app/library.rs`：卡片标题。
- `apps/desktop/src/app/pages/materials.rs`：删阅读工具栏的导入按钮。
- `apps/desktop/src/app/ui_tests.rs`：三条新测试。
- 文档：本文件的进度与收尾；`docs/capabilities.md` 的「标签栏」行（`:130`，现在 `可用`）
  **先不动**。理由：那一行的 `可用` 是 2026-11-25 用户在主窗口上点出来的留痕；本次给阅读窗口
  补的是同一能力的另一半，证据与留痕要一起加。等你验完之后，我在同一个 docs commit 里
  补证据（`the_reader_tab_title_stops_at_the_width_cap`）＋你的留痕。

**数据/迁移**：无。

## 7. 测试

| 测试 | 断言 |
|---|---|
| `long_tab_titles_stop_at_the_width_cap`（既有） | 主窗口长标题停在 `TAB_TITLE_MAX_W`（改成共用件后仍成立） |
| `short_tab_titles_keep_their_own_width`（既有） | 短标题不被撑满 |
| `the_reader_tab_title_stops_at_the_width_cap`（新） | 阅读窗口里长书名的 `reader-tab-label-*` 宽 ≤ 上限；去掉限宽必红 |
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
| `tab_title` 改签名波及主窗口（拖拽浮标 `TabDragPreview` 也用 `tab_drag_preview`） | 第一步只改签名、行为不变；既有两条测试断言不动，红了就说明行为变了 |
| 阅读窗口的页签条在窄窗口里溢出（限宽之后更明显） | 本次非目标：只限宽不滚动；溢出时页签被裁掉。若实测不可用，另开一票做滚动/菜单 |
| 卡片标题加 `nowrap` 后长词（无空格中文）仍撑破 | `text_ellipsis` + `overflow_hidden` 已在同一级；测试直接量宽度 |
| 删导入按钮连带删了主窗口入口 | 新测试同时断言主窗口的 `library-open-import` 仍在 |
| 回滚 | 四步各自独立 commit；第 1 步是纯重构可单独回退 |

## 9. 需要用户拍板的决策点

1. **阅读窗口页签溢出怎么办**：本次只限宽（页签多了会被裁掉），还是顺手做成可横向滚动？
   （主窗口那套有滚动 + `⋯` 菜单，阅读窗口没有。）
2. **材料库卡片标题**：单行省略（推荐，网格高度不变）还是两行截断（信息多一点，网格会变高）？

## 10. 进度

- [x] worktree `.worktrees/reader-tabs-and-import` + 变更文档
- [ ] 等用户确认后开始第 1 步
