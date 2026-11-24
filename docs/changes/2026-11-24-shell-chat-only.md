# 去掉「Agent 工作区」页面，候选知识 / 关系审核进导航

日期：2026-11-24
分支：`agent/ui-chat-tabs`（叠在同一分支上：两批都改外壳，分开会互相冲突）
worktree：`.worktrees/ui-chat-tabs`
来源：用户口述「agent 工作区的内容不要，候选知识一类的移动到别的地方」+ 两轮追问（Q1–Q10）

## 0. 一句话

**对话只是页签，不再是一个叫「Agent 工作区」的页面；候选知识与关系审核从页面的二级页签升成导航条目。**

## 1. 拍板记录（Q1–Q10）

| # | 问题 | 拍板 |
|---|---|---|
| Q1 | 「智能体 / Agent 工作区」页面还留不留 | **删页面 + 删导航组** |
| Q2 | 左栏三块内容（当前任务 / 能力文案 / 三个按钮） | **全删**，不搬 |
| Q3 | 候选知识 / 关系审核搬去哪 | 左侧「知识」组下加**导航条目**，落点仍是知识页的子页签 |
| Q4 | `WorkspacePage::Agent` 枚举 | 改名 `Chat`，label「对话」，id `"chat"` |
| Q5 | 点导航条目的落点与高亮 | 复用当前知识页签（无则开一个）；**高亮被点的条目** |
| Q6 | 命令面板 | 删「智能体」，加「新建对话」「候选知识」「关系审核」 |
| Q7+Q9 | 「待你拍板 (Inbox)」 | **舍弃**：词条、capabilities 行、WE-D 的计划、retro 的未决项一起撤，ADR 里记「不要再建」 |
| Q8 | 文档痕迹 | 写 ADR `docs/decisions/0004-chat-as-tabs.md` + `GLOSSARY.md` 加「对话 (Chat)」 |
| Q10 | 知识组导航顺序 | `概念 / 候选知识 / 关系审核 / 学习者`，带徽标（候选 N / 关系 N） |

## 2. 现状（每句 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 「Agent 工作区」页面 = 左栏 320px（任务 + 能力 + 三按钮）+ 右栏对话 | `apps/desktop/src/app/pages/agent.rs:17` |
| S2 | 页面在 shell 里分派、并有一层 `agent_workspace` 包装 | `apps/desktop/src/app/shell/mod.rs:1083`、`:1113` |
| S3 | 导航有「智能体」组，只有 Agent 一项 | `apps/desktop/src/app/shell/navigation.rs:110` |
| S4 | 导航选中态只看 `view.page == page` | `apps/desktop/src/app/shell/navigation.rs:166` |
| S5 | 候选知识 / 关系审核已经是知识页的子页签 | `apps/desktop/src/app/pages/knowledge.rs:153`、`:162` |
| S6 | `show_center` 已能「复用知识页签 / 否则开一个」 | `apps/desktop/src/app/shell/mod.rs:823` |
| S7 | 命令面板 13 条，其中一条是 `Page(Agent)` | `apps/desktop/src/app/shell/command_palette.rs:74` |
| S8 | 候选列表是**按当前材料**读的，不是全局计数 | `apps/desktop/src/app/mod.rs:1881`、`crates/storage/src/store.rs:3211` |
| S9 | 关系待审列表启动时就读（政策徽标靠它） | `apps/desktop/src/app/mod.rs:1395` |
| S10 | `待你拍板 (Inbox)` 词条 | `GLOSSARY.md:47`；capabilities `docs/capabilities.md:110`；WE-D 计划 `tickets/WE-D-layout.md:22`；未决项 `wayfinder/retro-capabilities.md:65`；T4 提及 `tickets/T4-invariants.md:16` |

## 3. 范围

**做**：

1. `WorkspacePage::Agent` → `Chat`（label 对话 / id chat / `TabKind::Chat::page()` 跟着改）
2. 删 `pages/agent.rs` 的左栏；对话页只渲染 `chat_view`
3. 导航：删「智能体」组；「知识」组变成四项，选中态改成"页面 + 子页"谓词
4. 候选知识徽标需要全局计数：`Store::candidate_count()`（`status='extracted'`）+ 启动时读一次
5. 命令面板：删「智能体」，加三条
6. 舍弃「待你拍板」：词条 / capabilities 行 / WE-D 计划 / retro 未决项
7. ADR 0004 + GLOSSARY「对话 (Chat)」

**不做**：

- 「待你拍板」聚合视图（已舍弃，见 Q9）
- 把候选/关系做成独立页面或独立页签（仍是知识页的子页签）
- 概览页、材料页里已有的「关系审核」入口（它们走 `show_center`，行为不变）

## 4. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope)` | 本文件 | — |
| 2 | `refactor(desktop): 对话只是页签` | 枚举改名、删页面左栏、shell 分派 | `cargo test -p ueberneon-desktop` |
| 3 | `feat(desktop): 候选知识与关系审核进导航` | 导航重排 + 选中谓词 + 徽标（含 `candidate_count`） | 同上 |
| 4 | `feat(desktop): 命令面板去掉智能体，加三条` | PaletteCmd + 测试 | 同上 |
| 5 | `docs: 舍弃待你拍板 + ADR + 词条` | GLOSSARY / capabilities / WE-D / retro / ADR | `capabilities_evidence` + `docs_hygiene` |

## 5. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| 导航选中态从"页面"变成"页面+子页"，容易让概念页签也高亮成"候选知识" | 谓词按 `(page, center)` 精确匹配；加测试：在 Wiki 子页时高亮「概念」 |
| 删掉 `WorkspacePage::Agent` 会碰 prefs / 命令面板 / 状态栏三处 | `id()` 从 `"agent"` 变 `"chat"`；旧偏好里的 `"agent"` **页签**已经在上批映射成 chat，这里只剩页级别的 id，没有持久化 |
| 徽标 0 被误读成"没有待办" | 候选计数走真实查询；查不到就显示 0 并保持与列表一致（列表也是空的） |

回滚：`git revert` 这一串；无迁移、无数据变更。

## 6. 验证命令

```bash
cargo test -p ueberneon-desktop
cargo test -p ueberneon-desktop --test capabilities_evidence --test docs_hygiene
cargo test -p ueberneon-storage          # candidate_count 的测试在这里
```

手动（两行）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
scripts/dev-desktop.sh
```
