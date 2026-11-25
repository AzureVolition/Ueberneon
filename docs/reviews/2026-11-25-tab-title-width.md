# 审查：标签栏限宽与溢出可用性

日期：2026-11-25
范围：`git diff 62c3261...HEAD`（`23d6a63`、`937f6e0`、`0db301c`、`9a66e53`、`6c06723`、`777c470`）
方式：双轴（Standards / Spec）各起一个 `reviewer` 子 agent，并行、独立上下文；
两份报告在本文件里**分开列**，不做合并或重排。下面每条再由主会话逐条复核（子 agent 无
git 权限，其中 2 条经验证不成立，已标注）。

## Standards

**子 agent 原报告要点**（已复核）：

| 编号 | 子 agent 结论 | 复核 |
|---|---|---|
| S-1 | P1：两个 docs commit 早于三个代码 commit，`capabilities_evidence` 当时应为红 | **不成立**。`git log 62c3261..HEAD --oneline` 是倒序，`9a66e53` / `6c06723` 在代码 commit **之后**；且当时 `capabilities_evidence` 实跑通过 |
| S-2 | P2：`tabs.rs` 的 `.top(px(34.))` 按窗口坐标定位，没算 46px 顶栏，浮层压在顶栏底部与整条标签栏上；34 被硬编码两处 | **成立，已修**（见下「审查后修正」）。顶栏 46（`app_bar.rs:45`）、标签栏占 46–80，而浮层挂在窗口根，`top(34)` 确实盖住标签栏 |
| S-3 | P2：`menu_action` 的 hover 用 `rgba(0x00000011)`，绕过 `theme.surface_hover()` 令牌，深色下几乎不可见 | **成立，已修** |
| S-4 | P2（判断题）：捕获层 + 菜单盒这套形状现在是第三份（`navigation.rs`、`knowledge.rs`、`tabs.rs`），没抽共用 | **成立，用户选择当场抽**（见下「审查后修正」）。公共件 `shell/overlay.rs::AnchoredMenu` 只收外壳，内容与各自的「上膛」状态留在调用点 |
| S-5 | P2：术语未同步——`capabilities.md:120` 写「标签栏」，同表仍「多对话页签」，`GLOSSARY.md:48` 用「页签」 | **按 D1 有意为之**。用户拍板「就叫标签、既有字样不动」；新写文字一律「标签」，旧文不追改 |
| S-6 | P2：`knowledgegraph.html` 只在索引里撤出，`.gitignore` 没有它，`git status` 永远脏 | **部分成立**。文件是用户自己的工作文件，加不加 `.gitignore` 由用户定，我没有替它做主 |
| S-7 | P2：`6c06723` / `9a66e53` / `777c470` 缺 `<scope>` | **判为可接受**。仓库既有历史（如 `d53acc3 docs: …`）就是裸 `docs:`，不新开一套 |

## Spec

**子 agent 原报告要点**（已复核）：D3/D4/D5/D9/D10/D11/D12(不加 Esc)/D13/D14 与 §2 的
S8/S10/S11/S12/S13 逐条核对成立；以下是不成立或需处理的部分。

| 编号 | 子 agent 结论 | 复核 |
|---|---|---|
| P-1 | D12 半做：文档要求「按点击点定位 + 靠边翻转」，实现是固定 `.top(px(34.)).right(px(8.))` | **成立，已修**。这也是 S-2 那个可见 bug 的根因 |
| P-2 | D1 被违反：新增文字里出现「书名」（`tabs.rs` 注释、测试注释、`capabilities.md` 留痕、§9 表） | **成立，已修**。用户原话那一行与 D1 规则本身保留「书名」字样 |
| P-3 | 测试 ① 断言形状与 §7 不符（实现是「必须撑满到上限」） | **成立，改文档不降断言**。更严的断言是有意的：只断言「不超过」的话，字体变窄时仍会绿（正是仓库里出过的恒真形状）；§7 已按实际写法更新 |
| P-4 | §2 现状断言的行号漂移，且没标「改动前」 | **成立，已修**。§2 加了「行号是 `d53acc3` 上的快照，核对请按符号名 `rg`」 |
| P-5 | §9 第三条 `rg` 证据自污染（重跑会命中本节自己） | **成立，已修**。命令收窄到 `apps/desktop/src apps/desktop/tests` 并加了说明 |
| P-6 | §9 标题写「四个 commit」，表里 5 行，实际 6 个 | **成立，已修**。改成带哈希的清单（7 行，含撤出误提交那条 `chore`） |
| P-7 | `docs/reviews/…` 不存在（交付门要求） | **成立**。本文件即补上 |

## 审查后修正（`agent/tab-menu-anchor`）

| 项 | 改动 | 验证 |
|---|---|---|
| 菜单浮层定位（S-2 / P-1） | 新增 `tab_menu_at: Point<Pixels>`，点 `⋯` 时记 `window.mouse_position()`；浮层照 `session_menu_overlay` 用点击点定位 + 靠边向内翻（菜单 232×~96） | 新测试 `the_tab_menu_opens_at_the_click_point`（固定 `top` 时红：y 不跟点击点） |
| 菜单项 hover 色（S-3） | `menu_action` 收一个 `hover_bg: Hsla`，两处传 `theme.surface_hover()` | 深色主题下 hover 可辨（需人眼看） |
| 术语（P-2） | 注释与留痕里的「书名」→「标题」 | `rg 书名` 只剩用户原话、D1 规则句、测试夹具字符串三处 |
| 菜单出在左上角（人工复验抓到） | 点击 handler 里**没记** `tab_menu_at`（一次 `str.replace` 静默没匹配上，也没断言），于是浮层拿到默认 `(0,0)`，被 `max(EDGE)` 夹到左上角。补上 `window.mouse_position()`；测试从「手工塞 `tab_menu_at`」改成**真的去点 `⋯`** | 反向验证：删掉那行 → `菜单该浮在点击处 y=62.2，实际 y=4.0`，与用户看到的现象一致 |
| 三处浮层抽公共件（S-4） | 新增 `apps/desktop/src/app/shell/overlay.rs::AnchoredMenu`（满屏捕获层 + 菜单盒样式 + 靠边翻转的夹取）；三处调用点只留锚点、尺寸、关闭动作、内容。原先每份手算的 `宽+8 / 高+12` 收成 `FLIP_PAD_X` / `FLIP_PAD_Y`；行/会话/标签三处净减 53 行 | `cargo test -p ueberneon-desktop` → 180 passed（行菜单、会话菜单、标签菜单三条既有测试全绿） |
| 文档（P-3 … P-7） | §2 快照说明、§7 测试表、§9 commit 清单与 `rg` 命令、本文件 | `docs_hygiene` / `capabilities_evidence` 通过 |

**教训**：`the_tab_menu_opens_at_the_click_point` 最初手工注入 `tab_menu_at` 再断言——
它测的是「定位逻辑」而不是「点击是否记下位置」，于是实现漏了半截照样绿。凡是「A 之后 B 应该发生」
的断言，要真的触发 A（`simulate_click`），不要直接把 A 的结果塞进去。

**仍未做**：`knowledgegraph.html` 是否进 `.gitignore`（S-6，等用户定）。

## 结论

- Standards：7 条里 3 条成立并已修（菜单定位、hover 令牌、浮层公共件），3 条判为可接受，1 条不成立。
- Spec：7 条里 6 条成立并已修，0 条不成立（P-7 由本文件补齐）。
- 两轴的最坏项都已修掉；**本文件提交后**可视为交付门通过。
