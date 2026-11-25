# 标签栏：标题限宽 + 悬停看全名 + 溢出可用性 + 删掉能力文案

日期：2026-11-26
分支：`agent/tab-title-width`
worktree：`.worktrees/tab-title-width`
来源：用户「页签弄一个宽度上限，不然书名过长会导致页签过长，同时加上鼠标悬停能看完成书名的功能」
经过：四轮 grill（限宽 → 悬停 → 溢出 → 术语/文案），本文件是澄清后的定稿

## 0. 一句话

标题按**宽度**限到 180px、超了出省略号、悬停看全名；顺手把标签栏的**溢出可用性**一起治（右侧簇不滚、菜单成浮层、新标签自动滚进可视区）；右端那四句**能力文案整块删掉**。

## 1. 目标与验收

**验收标准**：

1. 打开标题很长的材料：标签总宽不超过上限，标题以 `…` 收尾，`×` 仍可见可点。
2. 悬停标签标题：浮出完整标题。
3. 短标题的标签宽度与今天一致（不被撑满到上限）。
4. 开多个标签溢出时：`⋯` 菜单按钮**始终在可视区内**（不随标签一起被推到屏幕外），点开是贴着按钮的浮层。
5. 新开 / 切到的标签若在可视区外，自动滚进来。
6. 右端不再显示那四句能力文案（知识 / 学习者 / 提案 / 材料 四个页面上都没有）。
7. 拖拽重排仍可用，拖动浮标同样不会无限长。
8. `cargo test -p ueberneon-desktop` 全绿；`cargo check -p ueberneon` 不回归。

## 2. 现状（`rg` 核过）

> 本节行号是**动手前** `main`（`d53acc3`）上的快照。改动落地后这些行号会漂移——
> 要核对「现在是这样」，请以代码为准、按符号名 `rg`，不要按行号。

| # | 事实 | 位置 |
|---|---|---|
| S1 | 标签标题是裸 `div().child(title)`：无宽度上限、无省略号、无 tooltip | `apps/desktop/src/app/shell/tabs.rs:142`–`:154` |
| S2 | 标签容器只有 `flex_none()` + `h(px(28.))` + `px_2()`，宽度完全由标题文字决定 | `apps/desktop/src/app/shell/tabs.rs:125`–`:131` |
| S3 | 标签、`⋯` 菜单按钮、右侧能力文案、展开后的菜单**全在同一个** `overflow_x_scroll()` 容器里，即三者会一起被滚出屏幕 | `apps/desktop/src/app/shell/tabs.rs:36`–`:112` |
| S4 | 菜单展开是**流内插入**（`when(view.tab_menu_open, …)` 追加一个 `h_flex`），不叠浮层 | `apps/desktop/src/app/shell/tabs.rs:69`–`:96` |
| S5 | 右端四句能力文案按 `view.page` 切换，`flex_none()` 永久占宽约 24 个汉字；概览/对话/设置三页是空串 | `apps/desktop/src/app/shell/tabs.rs:97`–`:112` |
| S6 | 全仓库**没有任何地方** `ScrollHandle` / `track_scroll` / `scroll_to_item` 用在标签栏（只有读者页的 `VirtualListScrollHandle`，`mod.rs:876`） | `apps/desktop/src/app/mod.rs:876`；`rg` 查询见 §9 |
| S7 | 拖拽浮标 `TabDragPreview` 渲染完整标题，没有上限 | `apps/desktop/src/app/shell/tabs.rs:13`–`:28` |
| S8 | 仓库已有浮层菜单写法：绝对定位捕获层（点外面关）+ 按点击点定位并靠边翻转 | `apps/desktop/src/app/shell/navigation.rs:201`–`:261`，捕获层 `:240`–`:252`，靠边翻转 `:230`–`:233`；由 `apps/desktop/src/app/shell/mod.rs:1053` 叠在最上层 |
| S9 | 全仓库**没有** `Escape` 处理（`rg` 零命中）：现有菜单只能靠点外面关 | 见 §9 |
| S10 | 悬停提示现成的路线：`Button::tooltip` 背后是 `gpui-component` 的 `Tooltip` | `apps/desktop/src/app/shell/app_bar.rs:82`；`gpui-component-0.9.1/src/tooltip.rs:46`、`:88` |
| S11 | **垂直滚轮已经能横向滚**：x 可滚且未 `restrict_scroll_to_axis` 时，`delta.y` 被当成横向位移 | `gpui-pre-0.3.12/src/elements/div.rs:3414`–`:3422` |
| S12 | 省略号写法可照抄 `gpui-component` 自己的 tab：`min_w_0().whitespace_nowrap().text_ellipsis()` | `gpui-component-0.9.1/src/tab/tab.rs:891`–`:898` |
| S13 | `theme.rs` 没有任何尺寸 token（只有 `radius` / `radius_lg`）；`tokens.css` 只有 `--sidebar-width` 且那是 HTML 原型的 | `apps/desktop/src/app/theme.rs:247`–`:248`；`tokens.css:102` |
| S14 | `capabilities.md` 没有标签栏这一行（只有 `:118` 的多对话页签） | `docs/capabilities.md:118` |
| S15 | 「能力文案不指向任何操作，那是文档的活」——同一判断已经拍过板，当时删的是 Agent 左栏那份 | `docs/decisions/0004-chat-as-tabs.md:21` |
| S16 | 四句文案没有被任何测试或文档引用 | 见 §9 |

## 3. 拍板（四轮 grill 的答复）

| # | 问题 | 决定 |
|---|---|---|
| D1 | 术语 | **就叫「标签」**（用户：不动）。代码既有注释与 `GLOSSARY.md:48` 里的「页签」字样不改，本次新增文字统一写「标签」；「书名」这个说法不进文档，只说「标签标题」 |
| D2 | 上限手段 | **宽度上限 + 省略号**，不按字符数截断（中英混排按字数截会一个撑爆一个太短） |
| D3 | 上限值 | **标题 180px**（`text_sm` 下约 12 个汉字，标签总宽约 215px） |
| D4 | 常量位置 | **`tabs.rs` 本地 `const`**，不进 `theme.rs`（那里没有尺寸 token，见 S13） |
| D5 | 悬停提示 | **永远显示**完整标题（不判断是否被截断）；用 `Tooltip`；**不显式设显示延迟** |
| D6 | 改动范围 | **顶部标签 + 拖拽浮标**；导航会话标题、Agent 侧栏页签、窗口标题都不动 |
| D7 | 溢出可用性 | **一起治**（用户）：外层不滚 / 内层标签区滚 / 右侧固定簇；菜单改浮层 |
| D8 | 滚轮横滚 | **撤销**：gpui 已内置垂直轮→横向的兜底（S11），不需要写字 |
| D9 | 新标签看不见 | 用 `ScrollHandle` + `scroll_to_item(ix)` 自动滚进可视区 |
| D10 | 不做的溢出手段 | 不做常显横向滚动条、不做右边缘渐隐、不做「溢出时先压缩标签」 |
| D11 | 能力文案 | **整块删除**（用户：「不要考虑能力文案，直接去掉」）。与 S15 已有判断一致；删除后右侧簇只剩 `⋯` |
| D12 | 菜单浮层 | 抄 `navigation.rs` 那套：捕获层点外面关 + 按点击点定位靠边翻转 + 动作后关闭；**不加 `Escape`**（与现有两个菜单一致，缺口记进 `capabilities.md`） |
| D13 | 能力表 | `capabilities.md` **新增一行**「标签栏」，状态 `半通`，证据填函数名与测试名 |
| D14 | 测试 | ①②③ 自动化（见 §7）；④「新标签滚进可视区」人工验证 + 文档记「未验证」 |

## 4. 范围

**做**：

1. `tabs.rs`：`const TAB_TITLE_MAX_W`；标签标题限宽 + 省略号 + `debug_selector`；悬停 `Tooltip`；`TabDragPreview` 同常量限宽。
2. `tabs.rs`：删掉能力文案块（S5）。
3. `tabs.rs`：结构拆成「外层 `h_flex` 不滚 / 内层 `flex_1 + overflow_x_scroll + track_scroll` / 右侧 `⋯` 固定簇」；菜单改成贴按钮的浮层；切/开标签后 `scroll_to_item`。
4. `mod.rs` 的 UI 测试：三条（见 §7）。
5. `docs/capabilities.md`：新增「标签栏」行（`半通`）+ 「菜单都没有 `Escape`」记进缺口。

**不做**：

- 不改 `DocTab.title` 的存储（库里与内存里仍是完整标题），不动 `mod.rs:3748` 那处 14 字截断。
- 不动导航侧栏的 `truncate_label`（那里的列表宽度不固定，按字符截是既有约定）。
- 不给标签加多行标题，不加 tooltip 里的页数/路径等额外信息。
- 不给任何菜单加 `Escape`（统一治的时候一起做）。
- 不把能力文案搬去状态栏（用户：直接去掉）。

## 5. 计划步骤

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件（重写 grill 后的定稿） | — |
| 2 | `feat(desktop): 标签标题限宽加省略号，悬停看完整标题` | 常量 + 标题 div + tooltip + 浮标限宽；测试 ①②（先红后绿） | `cargo test -p ueberneon-desktop` |
| 3 | `refactor(desktop): 标签栏删掉能力文案，右侧只留菜单按钮` | 删 S5 那一块 | 同上 |
| 4 | `feat(desktop): 标签栏拆出不滚的右侧簇，菜单改浮层，新标签滚进可视区` | 结构拆分 + 浮层 + `ScrollHandle`；测试 ③ | 同上 |
| 5 | `docs: 标签栏能力行与变更文档收尾` | `capabilities.md` + 本文件 §9 | `capabilities_evidence` / `docs_hygiene` |

步 2 的「先红后绿」：先加测试并跑一次，确认在无上限时**失败**，把失败输出贴进 §9。

## 6. 涉及文件

- `apps/desktop/src/app/shell/tabs.rs`（主体）
- `apps/desktop/src/app/mod.rs`（`mod tests` 三条 UI 测试）
- `docs/capabilities.md`（新增一行 + 缺口）
- 本文件

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/tab-title-width
cargo fmt -p ueberneon-desktop
cargo test -p ueberneon-desktop
cargo check -p ueberneon
```

| # | 测试 | 断言 |
|---|---|---|
| ① | `long_tab_titles_stop_at_the_width_cap` | 长标题那张标签的 `debug_bounds` 宽度**停在上限上**（`(width - TAB_TITLE_MAX_W).abs() <= 1px`）。比原计划（只断言「不超过」）更严：既证明没越界，也证明上限真的咬住了；无上限时实测 311px → 必红 |
| ② | `short_tab_titles_keep_their_own_width` | 「概览」这类短标题宽度明显小于上限（不被撑满） |
| ③ | `the_tab_menu_button_stays_inside_the_window` | 开 12 个长标题标签导致溢出后，`debug_bounds("workspace-tabs-menu")` 仍在窗口可视区内 |
| ④ | `the_tab_menu_opens_at_the_click_point` | 菜单盒 `debug_bounds("tab-menu")` 的 y 跟着点击点走（D12 的「按点击点定位」）；固定 `top` 时必红 |
| ④ | 人工 | 开 9 个以上标签 → 新开的那个自己滚进可视区 |

手动验证（用户）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/tab-title-width
scripts/dev-desktop.sh
```

打开一本标题很长的材料 → 标签不超上限、以 `…` 收尾、`×` 能点；悬停看全名；开十几个文档 → `⋯` 一直在右上、点开是浮层、点外面关；右端不再有四句文案；拖标签换位置浮标也不长。

## 8. 风险与回滚

| 风险 | 处理 |
|---|---|
| 悬停 tooltip 与 `.on_drag` 争鼠标事件，拖不动 | 步 2 先手动验证拖拽；真冲突就把 tooltip 挂到外层容器（也是 `Stateful`），标题 div 保持干净 |
| `text_ellipsis` 在 flex 子项里不生效 | 必须有 `min_w_0()`（S12 的写法就是这么来的） |
| `scroll_to_item` 依赖 `child_bounds` 正确登记，可能根本不生效 | 步 4 先验证；不成就退回「滚到最右/最左」，并在 §9 记偏差 |
| 拆结构后菜单浮层的定位/遮挡出问题 | 抄 S8 现成写法（靠边翻转 + 捕获层），不自己算 |
| 三条 UI 测试写成恒真断言（仓库出过这种事故） | 每条测试都先确认「实现改回去会红」；红的证据贴进 §9 |
| 回滚 | 一个文件的主体改动，按步 revert 对应 commit 即可；`capabilities.md` 那行同步删 |

## 9. 收尾

**commit 清单**（六个，按落地顺序）：

| commit | 内容 |
|---|---|
| `62c3261` | `docs(scope)`：本文件（重写 grill 后的定稿） |
| `23d6a63` | `feat(desktop)`：标签标题限宽加省略号，悬停看完整标题（`TAB_TITLE_MAX_W` + `tab_title()` + `Tooltip`）；测试 ①② |
| `937f6e0` | `refactor(desktop)`：标签栏删掉右端四句能力文案（删 S5 那一块） |
| `0db301c` | `feat(desktop)`：标签栏拆出不滚的右侧簇，菜单改浮层，新标签滚进可视区；测试 ③ |
| `9a66e53` | `docs`：`capabilities.md` 两行 + 本节 |
| `6c06723` | `docs`：能力升 `可用` + 人工留痕 |
| `777c470` | `chore`：把误提交的 `knowledgegraph.html` 从索引撤出 |

> 上表七行含一个 `chore`（撤出误提交文件）。合并到 `main` 之后的双轴审查又修了
> 四处（菜单定位、hover 令牌、三处浮层抽公共件、点 ⋯ 没记鼠标位置），
> 明细与反向验证见 `docs/reviews/2026-11-26-tab-title-width.md`。

**实现摘要**：

| 位置 | 内容 |
|---|---|
| `tabs.rs::TAB_TITLE_MAX_W` | 180px，注释写明是「text_sm 下约 12 个汉字」 |
| `tabs.rs::tab_title()` | 标题显示盒：`flex_none + max_w + min_w_0 + overflow_hidden + whitespace_nowrap + text_ellipsis`。标签与拖拽浮标共用它，避免两份样式抄写 |
| `tabs.rs::tab_item()` | 标题外包一层 `tooltip(Tooltip::new(完整标题))`（默认显示延迟，D5） |
| `tabs.rs::workspace_tabs()` | 外层不滚 / 内层 `workspace-tabs-strip`（`flex_1 + min_w_0 + overflow_x_scroll + track_scroll`）/ 右侧固定簇只有 `⋯` |
| `tabs.rs::tab_menu_overlay()` | 浮层：`absolute` 铺满 + 捕获层点外面关 + 菜单盒贴右上（`top(34) right(8)`），动作后关闭 |
| `shell/mod.rs::reveal_tab()` | `tab_scroll.scroll_to_item(ix)`；`open_tab` 与 `activate_tab` 各调一次 |
| `mod.rs` | 新增 `tab_scroll: gpui::ScrollHandle` 字段 |

**偏差**（实现与文档不一致的地方）：

1. **测试索引打错过**：默认工作区不只「概览」一张，还有「新对话」，长标题那张排第 3。第一版断言打在 `-1`（「新对话」，3 个字 = 26px）上，于是「没上限也通过」——正是仓库里那条事故的形状。改对索引后才有下面那条红。失败证据：
   - ① 无上限：`标题宽 311.0px，超过上限 180px`
   - ③ 未拆结构：`菜单按钮在窗口外：Bounds { origin: Point { x: 2951px, y: 52.5px } }，窗口宽 1920px`
2. **抽出 `tab_title()`**（文档没写）：标签与拖拽浮标共用一份限宽样式。
3. **菜单浮层挂在 shell 根上**（`shell/mod.rs` 的 overlay 那一串），不是在标签行里——与 `session_menu_overlay` 同一层，才不会被任何容器裁掉。文档只写了「抄 navigation 那套」。
4. **新增 `reveal_tab()` 包一层**：`open_tab` 与 `activate_tab` 两处都要滚，写成一个方法而不是两处直接调。
5. **菜单按钮位置语义变了**：以前靠 `ml_auto()` 挂在标签行末尾（会被滚出去），现在固定在最右簇——位置不再随标签数量移动。

**验证结果**：

- `cargo test -p ueberneon-desktop` → 179 passed（含三条新测试）、1 ignored
- `cargo test -p ueberneon-desktop --test capabilities_evidence` / `--test docs_hygiene` → 通过
- `cargo check -p ueberneon-desktop` → 通过
- `cargo fmt -p ueberneon-desktop` → 无其它文件被动

**人工验证（2026-11-25，用户跑 `scripts/dev-desktop.sh` 后确认）**：

1. **省略号视觉**：长标题标签宽度停在上限、以 `…` 收尾、`×` 仍可点。
2. **悬停与拖拽互不干扰**：悬停浮出完整标题；拖拽换位仍然好使（§8 第一条风险解除）。
3. **`scroll_to_item` 确实生效**：连开十几个文档后，新开那张自己滚进可视区（不需要退回「滚到最右」）。
4. **菜单浮层**：`⋯` 一直在右上；点开是浮层；点外面关闭。

据此 `capabilities.md` 那行由 `半通` 升为 `可用`，留痕写进该行的 `亲手验证`。

手动验证：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/tab-title-width
scripts/dev-desktop.sh
```

打开一本标题很长的材料 → 标签不超上限、以 `…` 收尾、`×` 能点；悬停看全名；开十几个文档 → `⋯` 一直在右上、点开是浮层、点外面关；右端不再有四句文案；拖标签换位置浮标也不长。

**未做**：常显横向滚动条、右边缘渐隐、溢出时压缩标签（D10）；任何菜单的 `Escape`（已记进 `capabilities.md` 的 `不存在` 行）；能力文案搬去状态栏（用户直接删）。

**`rg` 证据**（对应 §2 的 S6 / S9 / S16）：

```
$ rg -n "track_scroll|scroll_to_item|ScrollHandle" apps/desktop/src   # 改动前
apps/desktop/src/app/mod.rs:876:    reader_scroll: gpui_kit::component::VirtualListScrollHandle,
apps/desktop/src/app/mod.rs:1265:            reader_scroll: gpui_kit::component::VirtualListScrollHandle::new(),

$ rg -n "Escape|\"escape\"" apps/desktop/src
（无输出）

$ rg -n "双 Wiki · 知识为世界建模|未评估 ≠ 0：没有证据|材料是原文，不是 Wiki|Agent 只会提案，正式知识必须由你批准" \
      apps/desktop/src apps/desktop/tests
（无输出。注意别把 `docs/changes` 扫进来——本节自己就写着这些字符串，会自污染）
```
