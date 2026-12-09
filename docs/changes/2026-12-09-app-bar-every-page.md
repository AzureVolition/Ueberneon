# 2026-12-09 · 知识 / 学习 / 设置页把整个外壳连同顶栏一起返回掉了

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
