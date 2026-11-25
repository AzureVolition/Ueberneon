# 页签宽度上限 + 悬停看完整书名

日期：2026-11-26
分支：`agent/tab-title-width`
worktree：`.worktrees/tab-title-width`
来源：用户「页签弄一个宽度上限，不然书名过长会导致页签过长，同时加上鼠标悬停能看完成书名的功能」

## 1. 目标与验收

**目标**：顶部文档页签的标题宽度有上限，超长书名不再把页签撑到别人看不见；鼠标悬停时能看到完整标题。

**验收标准**：

1. 打开一本书名很长的材料，页签总宽不超过上限（常量见 D1），标题以 `…` 收尾，`×` 仍然可见可点。
2. 鼠标悬停在页签标题上，浮出完整标题（不截断）。
3. 短标题的页签宽度与今天一致（不被撑满到上限）。
4. 拖拽重排仍可用，拖动时的预览浮标同样不会无限长。
5. 现有测试全绿：`cargo test -p ueberneon-desktop`。

## 2. 现状（`rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 页签标题是裸 `div().child(title)`，没有宽度上限、没有省略号、没有 tooltip | `apps/desktop/src/app/shell/tabs.rs:143`–`:154` |
| S2 | 页签容器只有 `flex_none()` + `h(px(28.))` + `px_2()`，宽度完全由标题文字决定 | `apps/desktop/src/app/shell/tabs.rs:125`–`:131` |
| S3 | 页签栏本身横向滚动，子项按内在宽度排布，所以长标题会把整条栏撑满、后面的页签被推出去 | `apps/desktop/src/app/shell/tabs.rs:37`–`:46` |
| S4 | 标题就是材料的完整 `title`（不加截断），从库里原样搬过来 | `apps/desktop/src/app/mod.rs:143`、`:579`–`:604` |
| S5 | 拖拽预览 `TabDragPreview` 也是渲染完整标题，没有上限 | `apps/desktop/src/app/shell/tabs.rs:13`–`:28` |
| S6 | 全仓库的 `.tooltip(` 目前只出现在 `Button` 上（`Button::tooltip`），页签这种裸 `div` 没有现成的悬停提示 | `apps/desktop/src/app/shell/app_bar.rs:82`、`:114`；`gpui-component-0.9.1/src/tooltip.rs:46` |
| S7 | 导航侧栏的标题是**按字符数**截断的（`truncate_label`，汉字算 1 个），与页签现状不同 | `apps/desktop/src/app/shell/navigation.rs:561` |
| S8 | 对话页签的标题在落库那一步就被截到 14 个字符（特殊情况，先于渲染） | `apps/desktop/src/app/mod.rs:3743`–`:3748` |
| S9 | `capabilities.md` 里没有「顶部文档页签」这一行（只有 `:118` 的多对话页签），本轮不涉及能力表状态 | `docs/capabilities.md:118` |

## 3. 拍板（**待用户确认**）

| # | 问题 | 建议 | 理由 |
|---|---|---|---|
| D1 | 上限多少 | **标题 180px**（`text_sm` 下约 12 个汉字），页签总宽约 215px | 容纳「《线性代数》第 3 章」这类常见标题；要更宽就改这一个常量 |
| D2 | 按宽度限还是按字数截 | **按宽度**：`max_w` + `min_w_0` + `whitespace_nowrap` + `text_ellipsis` | 中英混排（`Calculus: Early Transcendentals` vs `线性代数`）按字数截会一个撑爆一个太短；宽度由 CSS 语义保证 |
| D3 | 悬停提示什么时候出现 | **永远出现**（不只在被截断时） | 只在截断时出现要量文字实际宽度、判断是否溢出，逻辑比收益贵；完整标题与页签显示一致时也不误导 |
| D4 | 悬停提示走哪套 | `InteractiveElement::tooltip` + `gpui_kit::component::tooltip::Tooltip::new(完整标题)` | 与 `Button::tooltip` 同一套浮层（`gpui-component` 的 `Tooltip`），不自造浮层 |
| D5 | 拖拽预览要不要一起限 | **一起限**（同一个常量） | 否则按着长书名拖动时，浮标还是横穿屏幕 |

**需要用户拍板**：D1 的具体数值（或「就用 180」）、D3 是否接受「永远出现」。

## 4. 范围

**做**：

1. `tabs.rs`：新增 `TAB_TITLE_MAX_W` 常量；页签标题 div 加宽度上限 + 省略号 + `debug_selector`；加悬停 tooltip。
2. `tabs.rs`：`TabDragPreview` 用同一常量限宽。
3. `mod.rs` 的 UI 测试：长标题页签的宽度不超过上限、短标题页签不被撑满。

**不做**：

- 不改 `DocTab.title` 的存储（库里/内存里仍是完整标题），不动 `mod.rs:3748` 那处 14 字截断。
- 不动导航侧栏的 `truncate_label`（那是另一块 UI，按字符截断是它的既有约定）。
- 不给页签加多行标题、不加 tooltip 里的「打开位置/页数」等额外信息。
- 不涉及 `capabilities.md`（无对应行，见 S9）。

## 5. 计划步骤

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope): 页签宽度上限与悬停提示的变更文档` | 本文件 | — |
| 2 | `feat(desktop): 页签标题限宽加省略号，悬停看完整书名` | `tabs.rs` + 测试 | 先让新测试在**无上限**时红（断言宽度 ≤ 上限会失败），再改实现使其绿 |
| 3 | `docs: 变更文档收尾（实际改动/验证结果）` | 本文件 §7 | — |

## 6. 涉及文件

- `apps/desktop/src/app/shell/tabs.rs`（唯一实现改动）
- `apps/desktop/src/app/mod.rs`（`mod tests` 里加一条 UI 测试）
- 本文件

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/tab-title-width
cargo fmt -p ueberneon-desktop
cargo test -p ueberneon-desktop
cargo check -p ueberneon
```

| 测试 | 断言 |
|---|---|
| `long_tab_titles_stop_at_the_width_cap` | 一个 ~40 字标题的页签，`debug_bounds("workspace-tab-label-1")` 的宽度 ≤ `TAB_TITLE_MAX_W + 1px`；改回无限宽时该测试变红 |
| `short_tab_titles_keep_their_own_width` | 「概览」这类短标题的页签宽度明显小于上限（不被撑满） |

手动验证（用户）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/tab-title-width
scripts/dev-desktop.sh
```

导入/打开一本书名很长的材料 → 页签不超过上限、以 `…` 收尾、`×` 能点；悬停能看全名；拖着这个页签换位置，浮标也不长。

## 8. 风险与回滚

| 风险 | 处理 |
|---|---|
| 悬停 tooltip 与 `.on_drag` 争抢鼠标事件，导致拖不动 | 步 2 手动验证拖拽；真冲突就把 tooltip 挂到外层页签容器上（容器也是 `Stateful`），标题 div 保持干净 |
| `text_ellipsis` 在 flex 子项里不生效（需要 `min_w_0`） | 跟着 `gpui-component` 自己的 tab 实现照抄（`gpui-component-0.9.1/src/tab/tab.rs:891`–`:898`：`min_w_0().whitespace_nowrap().text_ellipsis()`） |
| 常量取太小，中文标题经常只剩 6~7 个字 | 只是一个常量，D1 数值定了就改这一处 |
| 回滚 | 单文件改动，`git revert` 步 2 即可 |

## 9. 收尾（实现后补）

（待实现）
