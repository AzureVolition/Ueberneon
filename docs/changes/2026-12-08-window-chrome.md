# 窗口外壳统一：透明标题栏 + 地平线

- 分支：`agent/ui-window-chrome`
- 日期：2026-12-08
- 状态：**待用户确认**

## 0. 一句话

主窗口是无标题栏的夜空，阅读窗口和拆出来的标签窗口还挂着一条**浅色系统标题栏**；
三个窗口统一成同一套外壳，阅读窗口也铺上夜空与地平线。

## 1. 目标与验收标准

| # | 验收项 | 判定 | 证法 |
|---|---|---|---|
| C1 | 三个窗口都没有浅色标题栏 | 窗口顶部是夜空，不是一条白条 | **用户目测**（agent 不截图，见 `AGENTS.md`「不要截图」） |
| C2 | 红绿灯不被内容压住 | 三个红绿灯完整可见，左边没有控件叠上去 | 用户目测；`TRAFFIC_LIGHTS_W` 是唯一来源 |
| C3 | 阅读窗口的页签不被红绿灯遮住 | 第一个页签在红绿灯右侧 | `the_tab_menu_button_stays_inside_the_window` 仍绿；位置由 `TRAFFIC_LIGHTS_W` 的 `pl` 保证 |
| C4 | 阅读窗口底部有地平线 | 目测 | 用户目测；结构由 `the_shell_actually_mounts_the_background_layers` 一类的挂载断言保证 |

## 2. 现状

- 主窗口：`appears_transparent: true` + 红绿灯 `(16,18)` + 顶栏让出 72px
  （`apps/desktop/src/main.rs:66-78`、`shell/app_bar.rs:44`）。
- 阅读窗口：`WindowOptions { titlebar: Some(title), ..default }`，**没有** `appears_transparent`
  （`shell/mod.rs:637-642`）。
- 拆标签窗口：同样没有（`shell/mod.rs:415-421`）。
- 阅读窗口外壳是 `v_flex().bg(theme.background)` + 页签栏 + 阅读面板（`shell/reader.rs:57-79`），
  没有夜空与地平线。

## 3. 范围 / 非目标

**范围内**：三个窗口的 `WindowOptions`；阅读窗口外壳的背景层与页签栏左内边距。

**非目标**：

- 不改主窗口的顶栏布局（已经让过位了）。
- 不动 `base::Root` 的圆角/边框。
- 不改阅读面板内部（正文、选区、底栏）。
- 不改窗口尺寸策略（除主窗口外，其余窗口沿用系统给的位置）。

## 4. 计划

| 步 | 内容 |
|---|---|
| W1 | 抽一个 `frameless_window_options(title)`：透明标题栏 + 红绿灯位置，三个窗口共用 |
| W2 | 阅读窗口页签栏左内边距 72px（红绿灯让位） |
| W3 | 阅读窗口挂 `backdrop::night_sky()` 与 `horizon_line()` |
| W4 | 截图对三个窗口；全量测试 |

## 5. 风险

| 风险 | 处理 |
|---|---|
| 透明标题栏后窗口不可拖动（没有可拖区域） | 主窗口已经这样跑了一轮，`app_owns_titlebar_drag` 保持默认；若拖不动，改为在顶栏加拖动区 |
| 页签栏让位 72px 后页签变窄 | 页签本来就有溢出横滚 + `⋯`，测试会守住 `⋯` 不出窗口 |
| 阅读窗口加夜空后与主窗口"两张不同的纸" | 两个窗口用同一套 `backdrop`，不各写一份 |

## 6. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-window-chrome
cargo test -p ueberneon-desktop
```

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-window-chrome
scripts/dev-desktop.sh
```

## 7. 结果（2026-12-08）

本轮**曾经**用截图确认过一次（`screencapture -l`）；做完就立了 `AGENTS.md`「不要截图」
这条规矩，之后不再用。下面这几条现在归**用户目测**：

- 主窗口与阅读窗口**都没有浅色标题栏**，红绿灯浮在夜空上（C1/C2）。
- 阅读窗口的页签从 72px 之后开始，没有被红绿灯压住（C3）。
- 阅读窗口底部有地平线与辉光，与主窗口同一份 `backdrop`（C4）。

改动落点：

- `app::frameless_window_options(title)` + `app::TRAFFIC_LIGHTS_W`：三个窗口共用一处，
  主窗口的 `window_bounds` 仍在自己那里给。
- `shell/reader.rs`：页签栏左内边距 72px，外壳挂 `night_sky()` / `horizon_glow()` / `horizon_line()`。
- `shell/app_bar.rs`：72 改成引用常量，不再手写。

`cargo test -p ueberneon-desktop` 293 项通过。

**未做**：拆标签窗口也用上了同一处选项，但没有单独截图验证——它复用主窗口的整壳，
顶栏的让位在 `app_bar` 里已经生效。
