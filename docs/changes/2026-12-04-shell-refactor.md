# 外壳重构：4 项导航、去掉右栏、材料库三栏

- 分支：`agent/ui-refactor`（与知识拆除同一分支，承接其后）
- 日期：2026-12-04
- 状态：**计划，待用户确认**
- 依赖：`docs/decisions/0009-knowledge-grows-in-conversation.md`（已合入本分支）

## 0. 一句话

把外壳从"8 页平铺 + 三栏可折叠"改成**一条左栏、一片内容、一格详情**：
导航 4 项、设置沉底、右栏 Agent 面板取消（对话仍是页签）、概览页删除。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 导航只有 4 项 + 设置 | 左栏从上到下：材料库 / 知识 / 学习者 / 学习计划；设置在最底部 | 走查 + `rg WorkspacePage::Overview` 零命中 |
| 没有右栏 Agent 面板 | 右上角不再有面板；`⌘⇧A` 不再存在 | `rg agent_panel` 零命中 + 走查 |
| 材料库是主屏 | 启动落材料库；左栏 = 导航 + 分组树，中间 = 封面墙，右侧 = 常驻详情 252px | 走查 |
| 概览页消失 | 没有"概览"入口、没有 `TabKind::Overview` | `rg Overview` 零命中（除历史文档） |
| 对话只从页签开 | 顶栏一个「新对话」按钮 + ⌘T + 命令面板；没有侧栏入口 | 走查 |

## 2. 范围 / 非目标

**范围内**：`apps/desktop/src/app/shell/{mod,navigation,app_bar,status_bar,agent_panel}.rs`、
`apps/desktop/src/app/pages/overview.rs`（删除）、`library.rs` 的库页三栏、`prefs.rs`
（删 `agent_visible` / `agent_width`）、`command_palette.rs`、`tabs.rs`。

**非目标**：

- 不改知识页内部（概念列表 / 正文编辑器）。
- 不改材料库的功能：分组、导入、封面、双击进阅读窗口，全部保留，只换位置。
- 不改阅读窗口。
- 不做星层与星图（那是知识侧的票）。

## 3. 现状（`rg` 核过，行号为 `dbecf63`）

1. 导航是 5 组 8 项：工作区（概览）/ 知识（概念、关系审核、学习者）/ 资源（材料）/
   学习（计划）/ 系统（提案、设置）——`shell/navigation.rs:320-380`。
2. 外壳是三栏：`nav_visible && agent_visible` 时渲染三段——`shell/mod.rs:1140-1180`；
   Agent 面板 472 行（`shell/agent_panel.rs`），宽度 340（`prefs.rs` 默认）。
3. 页面是 `WorkspacePage` 8 个值（`shell/mod.rs:26-37`），页签是 `TabKind` 8 个值
   （`app/mod.rs:103-121`），其中 `Overview` 是 pinned 的常驻页签（`:123-125`）。
4. 概览页 465 行（`pages/overview.rs`），内容分四块：最近活动、需要你处理、最近打开、
   新工作区提示。
5. 材料库页已经有三块料，但装法不同：分组树和封面墙都在同一个 `materials_pane` 里
   （`library.rs:367` / `:238`），详情是右侧可开关的 `MaterialPanel::Detail`
   （`pages/materials.rs:160`）。
6. 启动落在对话页签：`the_app_lands_on_a_chat_tab`（`ui_tests.rs:2206`）。
7. `⌘⇧A` 绑的是 `ToggleAgentPanelAction`（`main.rs:60-61`、`shell/mod.rs:1176`）。

## 4. 计划步骤（每步一个 commit）

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): 外壳重构` |
| 2 | 删概览页：`WorkspacePage::Overview`、`TabKind::Overview`、`pages/overview.rs`、命令面板条目 | `refactor(desktop): 删概览页` |
| 3 | 删 Agent 面板：`agent_panel.rs`、`agent_visible` / `agent_width` 偏好、⌘⇧A、命令面板条目 | `refactor(desktop): 删右栏 Agent 面板` |
| 4 | 删提案：页面、`TabKind::Proposals`、`ProposalSub`、store 的审批/撤销、Agent 的 `NewProposal` | `refactor: 删提案` |
| 4b | 导航收成 4 项 + 设置沉底 | `refactor(desktop): 导航四项` |
| 5 | 材料库三栏：分组树从 `materials_pane` 搬进左栏，详情栏常驻 252 | `refactor(desktop): 材料库三栏` |
| 6 | 启动保持落对话页签（契约不动） | —— |
| 7 | 顶栏：品牌 + 搜索 + 「新对话」+ 导入；状态栏去掉页面名（导航已经说了） | `refactor(desktop): 顶栏与状态栏` |

## 5. 已拍板（2026-12-04）

1. **提案整个不要了。** 不是"从导航里去掉"，是把 `change_proposals`、审批流、撤销、
   Agent 的 `NewProposal` 工具一起删掉。概念在对话里诞生，那一刻它就是「修改中」；
   人点保存才「已保存」。
2. **Agent 改已保存的知识要先退回「修改中」**（`AGENTS.md §2.1` 跟着改）。
3. **启动落在对话页签**，有上次会话就进去——和现在的 `the_app_lands_on_a_chat_tab`
   一致，不用改那条契约。
4. **概览页删掉**，它的三块内容（最近活动 / 需要你处理 / 最近打开）以后放进空对话，
   本次不做。
5. **提案页 1173 行 + store 135 处 + Agent 9 处**是这一条的实际代价；
   旧数据不需要保留（用户：现在只有两条测试数据）。
6. **对话入口**：顶栏「新对话」+ ⌘T + 命令面板，够了。

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 删提案后「Agent 不能写已保存知识」没有了承载物 | 承载物换成「已保存」这个状态本身：Agent 只能改「修改中」的，`AGENTS.md §2.1` 与 ADR 写清楚 |
| `change_proposals` 表删掉不可逆 | 迁移里留 `change_proposals_backup` 一代快照 |
| 删概览页丢掉"最近活动"这条线索 | 有意为之，记在 §5.4；空对话那张票接手 |
| 删 Agent 面板后划词提问没有落点 | ADR 0007 已记的"未做"，本次不动 |
| 材料库详情常驻挤压封面墙 | 详情固定 252，封面墙 flex，窄窗时详情可折叠（保留现有开关） |
| 偏好里的残留字段 | `#[serde(default)]` 未知字段自动忽略，不写迁移 |

## 7. 验证命令

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-refactor
cargo fmt -p ueberneon-desktop
cargo check --workspace
cargo test  --workspace
cargo test  -p ueberneon-desktop --test docs_hygiene
cargo test  -p ueberneon-desktop --test capabilities_evidence

rg -n "Overview|agent_panel|agent_visible|Proposal" apps/desktop/src crates --type rust
```

人工验收：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-refactor
scripts/dev-desktop.sh
```

## 8. 进度与偏差（实现后回写）

### 8.1 commit 列表

| commit | 内容 |
|---|---|
| `408515f` | 计划按拍板结果改 |
| `871d459` | 删提案、概览、右栏 Agent 面板（界面侧） |
| `b585c0a` | 提案体系从数据层删掉（迁移 0018） |
| `facab2a` | 材料库三栏 |
| `9bcc5bc` | 库页三栏的测试口径 |
| `92f5351` | 状态栏不重复页面名 |

### 8.2 偏离计划的五处

1. **删提案分两个 commit**：界面先删（`871d459`），数据层再删（`b585c0a`）。
   合成一个会是一次 3000 行的 commit，分开后每个 commit 都能单独编译与回滚。
2. **导航最终是 4 项，但知识页仍占两行**（知识空间 / 关系审核）。原计划想
   一个「知识」入口，但子页入口删掉之后关系审核就没有入口了——保留两行。
3. **对话入口没动**：顶栏「新对话」+ ⌘T + 命令面板 + 左栏的最近会话列表。
   计划里说要删掉左栏的会话列表，实际没删：页签只显示开着的，
   删掉它就没有「回到上个月那个对话」的路。
4. **库页的「知识上下文」侧栏删了**（`context_panel`）。它讲的是"你在学的概念"，
   属于知识页；材料库右栏常驻材料详情。
5. **概览页那三块内容没有去处**（按拍板：以后放进空对话），本次直接删掉。

### 8.3 验证结果

- `cargo test --workspace`：632 passed / 0 failed
- `cargo check --workspace`：零 warning
- `capabilities_evidence` / `docs_hygiene`：通过

### 8.4 仍未做

- 空对话里放「最近活动 / 需要你处理 / 最近打开」。
- 顶栏的按钮顺序与信息取舍（现在还是品牌 + 工作区 + 搜索 + 任务 + 若干开关）。
- 阅读窗口的外壳没有跟主窗口对齐。
