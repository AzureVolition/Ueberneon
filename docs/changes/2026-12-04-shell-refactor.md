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
| 4 | 导航收成 4 项 + 设置沉底；提案移进知识页子页 | `refactor(desktop): 导航四项` |
| 5 | 材料库三栏：分组树从 `materials_pane` 搬进左栏，详情栏常驻 252 | `refactor(desktop): 材料库三栏` |
| 6 | 启动落材料库；`the_app_lands_on_a_chat_tab` 改成 `_on_the_library` | `refactor(desktop): 启动落材料库` |
| 7 | 顶栏：品牌 + 搜索 + 「新对话」+ 导入；状态栏去掉页面名（导航已经说了） | `refactor(desktop): 顶栏与状态栏` |

## 5. 四个需要拍板的点

1. **提案放哪。** 现在它是独立页（导航「系统 → 提案」）。收成 4 项之后：
   **(a)** 进知识页子页（概念 / 关系审核 / 提案），**(b)** 留在顶栏一个按钮，
   **(c)** 并进关系审核变成"待处理"一页。
2. **概览页那四块内容的下场。** 删页之后：**(a)** 全丢（用户本地单机、材料库本身就是首页），
   **(b)** 「需要你处理」搬进状态栏红灯，**(c)** 「最近打开」变成材料库的排序选项。
3. **启动落点。** 改成材料库会改掉一条既有契约（`the_app_lands_on_a_chat_tab`）。
   要确认这是有意的。
4. **对话入口。** 取消侧栏后只剩：顶栏「新对话」按钮 + ⌘T + 命令面板。
   要不要再给一个"上次的对话"直入方式（顶栏按钮长按/右键）？

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 删概览页会丢掉"最近活动"这条线索 | §5.2 的 (b)/(c) 任选一条兜住；否则在文档里记成有意放弃 |
| 删 Agent 面板后，划词提问没有落点 | 这是 ADR 0007 已记的"未做"（跨窗口投递）；本次不新开，只在文档里写清 |
| 材料库详情栏常驻会挤压封面墙 | 详情固定 252，封面墙 flex；窄窗时详情可折叠（保留现有开关） |
| 偏好里的 `agent_visible` / `agent_width` 残留 | `#[serde(default)]` 未知字段自动忽略，不写迁移 |
| 26 处 `WorkspacePage::Overview` / `TabKind::Overview` 引用 | 编译期全暴露；ui_tests 里涉及概览的断言一并删 |

## 7. 验证命令

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-refactor
cargo fmt -p ueberneon-desktop
cargo check --workspace
cargo test  --workspace
cargo test  -p ueberneon-desktop --test docs_hygiene
cargo test  -p ueberneon-desktop --test capabilities_evidence

rg -n "Overview|agent_panel|agent_visible" apps/desktop/src --type rust
```

人工验收：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-refactor
scripts/dev-desktop.sh
```
