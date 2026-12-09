# 阅读纸：给 PDF 页面加上"纸"的形状

- 分支：`agent/ui-reader-paper`
- 日期：2026-12-08
- 状态：**待用户确认**
- 上一轮：`docs/changes/2026-12-08-ui-redesign.md`（界面重设计，已合并）

## 0. 一句话

阅读器里每一页现在是一张**没有边的位图**，看着像贴在深色墙上的扫描件；
给页槽加上圆角、1px 描边和投影，让它读成"被照亮的一张纸"。

## 1. 目标与验收标准

| # | 验收项 | 判定 | 证法 |
|---|---|---|---|
| B1 | 每一页有 3px 圆角、1px `b2` 描边、一层软投影 | 目测像一张纸，而不是一块平铺的图 | 截图（本轮改的就是观感） |
| B2 | 圆角不切掉页面内容：`overflow_hidden` 只作用在页槽，位图尺寸不变 | 页边文字不被裁 | 目测 + 现有 `reader-page-N` 尺寸断言不变 |
| B3 | 选区高亮、右键、命中高亮**坐标不变** | 拖动/双击/右键仍落在同一个字上 | `cargo test -p ueberneon-desktop`（跨页选区那批） |

## 2. 现状

- 页槽是 `div().relative().w(px(width)).h(px(height))`，里面是 `img(image)` 绝对铺满
  （`apps/desktop/src/app/reading/view.rs:586-600`）。
- 页槽没有背景、没有边、没有圆角；页与页之间只有 16px 间距（`READER_PAGE_GAP`）。
- 阅读区背景是 `theme.paper()`（`apps/desktop/src/app/reader_pane.rs:293`）——**底色已经是纸色**，
  缺的是"那张纸的边缘"。

## 3. 范围 / 非目标

**范围内**：`reading/view.rs` 里页槽的三行样式（圆角、描边、投影）。

**非目标**：

- 不做文本重排（`docs/capabilities.md` 已记「不存在」）。
- 不限制页面最大宽度（会和缩放功能打架）。
- 不改页间距、不改纸色、不改缩放。
- 不动选区/命中/坐标计算。

## 4. 计划

| 步 | 内容 |
|---|---|
| P1 | 页槽加 `rounded(3) + border_1(border_subtle) + shadow_lg + overflow_hidden` |
| P2 | 截图对比；确认不切内容、坐标不变 |
| P3 | 变更文档记结果 |

## 5. 风险

| 风险 | 处理 |
|---|---|
| `overflow_hidden` 把贴着页边的选区高亮裁掉 1–2px | 圆角只有 3px、边 1px，裁切范围极小；目测确认 |
| 投影在密集滚动时掉帧 | 投影是静态属性，GPUI 不重绘；对比滚动帧时间 |
| `shadow_lg` 比原型（`0 18px 40px -12px rgba(0,0,0,.45)`）重 | 若过重，改用 `shadow_md` 或自定义 `BoxShadow` |

## 6. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-reader-paper
cargo test -p ueberneon-desktop
```

手动：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-reader-paper
scripts/dev-desktop.sh
```

## 7. 结果（2026-12-08）

改完了：页槽加了 `rounded(6)` + 1px `b2` 描边 + 原型那条投影
（`0 18px 40px -12px rgba(0,0,0,.45)`，用 `gpui::BoxShadow` 写死，不用组件库的
`shadow_lg`——那一档偏重）。

**一个必须说清楚的事实**：形状加上了，但**在 150% 缩放下几乎看不出来**。

（这一轮用过一次截图；`AGENTS.md`「不要截图」之后，这类判断归用户目测。）

- 150%：页面比视口宽，左右没有留白，"纸"的边缘在视口外 → 只能看到圆角的一点点。
- 只有在**页面比视口窄**（缩放小到能看见左右留白）时，"一张纸浮在夜空上"才成立。

缩放是用户偏好（`reader_zoom` 1.0–2.5，恢复自上次），所以这不是样式没做，
而是**样式在那种缩放下没有可表现的余地**。

要不要把默认缩放改成「适配宽度」，是另一个决定（会影响所有人第一眼看到的密度），
不在这轮里擅自改。

**另一个题外发现**（未处理）：阅读窗口的系统标题栏还是浅色的——主窗口设了
`appears_transparent`，阅读窗口 / 拆出来的标签窗口没有。它需要给红绿灯让位
（主窗口让了 72px），不是一行能改完的。
