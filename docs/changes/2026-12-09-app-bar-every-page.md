# 2026-12-09 · 知识 / 学习 / 设置页把整个外壳连同顶栏一起返回掉了（顺手把搜索框挪开红绿灯）

## 症状（用户原话）

「材料和对话界面在标头能看到搜索，但知识里看不到是啥情况」。

不是「搜索框被挤掉」，是**整个顶栏不存在**：全局搜索、面包屑、导入、新建对话、
后台任务提示全都没了，连状态栏、夜空背景、各种浮层菜单也一起没了。

## 根因（`path:line` 全部 `rg` 过）

`apps/desktop/src/app/shell/mod.rs:1062-1084` 的 `render_shell`：

```rust
let body = if self.focus_mode {
    self.main_workspace(window, cx)
} else if self.nav_visible {
    let wants_panel = matches!(self.page, WorkspacePage::Materials | WorkspacePage::Chat);
    if !wants_panel {
        return h_flex()                     // ← 从这里返回，不是给 body 赋值
            .size_full()
            .child(navigation::rail(self, cx))
            .child(div().child(self.main_workspace(window, cx)))
            .into_any_element();
    }
    ...
}
// 下面才拼 root：night_sky + app_bar + body + status_bar + 各种 overlay
```

`return` 是跳过 `app_bar`（`shell/app_bar.rs:93` 的 `debug_selector("app-bar")`）、
`status_bar`、`backdrop`、`command_palette`、`import_dialog`、`tab_menu_overlay` 等
**整段外壳**，而不是只跳过副面板那一列。

引入它的是 `7f3a172 fix(desktop): 会话列表只在对话页…`（2026-12-08）。那次的意图只有
一条：知识/学习/设置没有副面板内容，不要白留一列。`return` 把「不要这一列」写成了
「不要这个壳」——所以材料库/对话（走带面板那条分支）有顶栏，知识没有。

**为什么没人发现**：没有一条测试问过「每个页面都还有顶栏吗」。

## 反馈回路（已跑，红）

```
cargo test -p ueberneon-desktop --bin ueberneon-desktop every_page_keeps
```

```
panicked at apps/desktop/src/app/ui_tests.rs:6983:
Knowledge 页没有顶栏——全局搜索、面包屑与导入按钮跟着一起没了
```

`every_page_keeps_the_top_bar_with_the_global_search` 依次切五个页面，量
`debug_bounds("app-bar")` 与 `debug_bounds("status-bar")` 是否 `Some`。
量的是「元素在不在树里」——`None` 就是没挂，不是「尺寸为零」（这类错误 `debug_bounds`
是能证明的，与「布局对但没像素」的夜空层不同）。0.36 秒，确定性。

## 顺带：全局搜索压在红绿灯上

同一轮用户报：「顺便把搜索框往右点，和关闭最小化那三个按钮有点重叠」。

- 红绿灯位置是 `traffic_light_position = (16, 18)`（`apps/desktop/src/app/mod.rs:822`），
  三个 12px 圆、间距 20 → 右边缘 `16 + 20*2 + 12 = 68`。
- 顶栏让出来的是 `TRAFFIC_LIGHTS_W`（`apps/desktop/src/app/mod.rs:836`），原值 **72**，
  只剩 4px 空隙，输入框的圆角底色看起来就贴着那个绿色按钮。
- 现在改成 **88**（68 + 20），`apps/desktop/src/app/shell/app_bar.rs:100` 与
  `apps/desktop/src/app/shell/reader.rs:26`（阅读窗口的页签条也用同一个数）一起右移。
- 新增 `the_global_search_clears_the_traffic_lights`：量 `debug_selector("global-search")`
  的 `origin.x`，要求 ≥ 84。它钉的是「留出了空隙」这个不变式，不是 88 这个数——
  数值可以在 84–92 之间调，调回 72 会红（实测过）。

## 修复方案

把那个 `return` 变成 `else` 分支，让 `body` 正常回到 `root` 的拼装里：

```rust
} else if self.nav_visible {
    let wants_panel = matches!(self.page, WorkspacePage::Materials | WorkspacePage::Chat);
    if wants_panel {
        h_flex()…rail + 可拖副面板 + 主工作区…into_any_element()
    } else {
        h_flex().size_full()
            .child(navigation::rail(self, cx))
            .child(div().flex_1().min_w(px(0.)).h_full().child(self.main_workspace(window, cx)))
            .into_any_element()
    }
}
```

`focus_mode` 那条分支（只留主工作区、不要顶栏）**保持不变**：专注模式是显式选择，
与「漏挂」是两件事。

## 范围 / 非目标

- 只改 `apps/desktop/src/app/shell/mod.rs` 的一处控制流 + 一条测试。
- 不改 `wants_panel` 的判定：知识/学习/设置仍然没有副面板那一列。
- 不改顶栏内容（搜索、面包屑、按钮）。
- 不动专注模式。

## 风险与回滚

- 风险：知识/学习/设置页重新有了 `tab_menu_overlay`、`import_dialog` 等浮层——
  它们本来就该全局存在，之前在这些页面**点不出来**才是错的。
- 风险：这些页面顶部多出 34px（顶栏高度），页面内部布局若假定了「从 y=0 开始」会被压。
  已有页面都是从父容器 flex 里排下来的，不会绝对定位，所以只需跑一遍页面测试确认。
- 回滚：单文件，`git revert` 即可。

## 实际改动与结果

| commit | 内容 |
|---|---|
| `5e77f37` | `test(desktop)`：`every_page_keeps_the_top_bar_with_the_global_search`（红） |
| `c70c096` | `docs(scope)`：本文件 |
| 紧随的 `fix(desktop)` | `shell/mod.rs`：`return` → `else` 分支 |
| 紧随的 `fix(desktop)` | `mod.rs:836` 88 + `app_bar.rs:108` 选择器 + `the_global_search_clears_the_traffic_lights` |

**红/绿验证**

- 修之前：`every_page_keeps…` 红，报 `Knowledge 页没有顶栏`。
- `TRAFFIC_LIGHTS_W` 调回 72：`the_global_search_clears…` 红，报 `搜索框起点 x=72px`。
- 修之后：307 passed（2 ignored，需网络），`cargo check --workspace` 干净。

**偏差**：无。专注模式仍然不要顶栏（那条分支没动）。

**只能人眼看**：搜索框与红绿灯之间的空隙、知识页顶部多出 44px 之后各页面的观感。

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/app-bar-every-page
scripts/dev-desktop.sh
```

## 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/app-bar-every-page
cargo test -p ueberneon-desktop --bin ueberneon-desktop every_page_keeps
cargo test -p ueberneon-desktop --bin ueberneon-desktop
cargo fmt -p ueberneon-desktop && cargo check --workspace
```

新增测试：`every_page_keeps_the_top_bar_with_the_global_search`。
既有相关测试：`the_session_list_only_shows_on_the_chat_page`（副面板仍然只在材料库/对话）、
`the_last_closed_tab_falls_back_to_the_knowledge_page`（页签全关的默认页）。

## 需要拍板

无结构决策：这是把 `7f3a172` 顺手多返回的外壳拿回来。唯一需要你确认的是
**知识页顶部要不要这条顶栏**（我按「要」理解：你就是在找那个搜索框）。
