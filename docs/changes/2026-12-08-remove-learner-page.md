# 删除学习者空间页

- 分支：`agent/remove-learner-page`
- 日期：2026-12-08
- 状态：**待用户确认**
- 原话：「把学习者页删除」

## 0. 一句话

整页删掉：导航轨的「学习者」、它的页签类型、命令面板入口、以及只有它用的
那套「五项自评 + 录证据」UI。**数据不动**——`learner_*` 表、学习证据、
概念上的掌握状态都还在库里，也还在知识页的徽标上用着。

## 1. 目标与验收标准

| # | 验收项 | 判定 | 证法 |
|---|---|---|---|
| G1 | 导航轨没有「学习者」 | 轨上只剩 材料库 / 知识 / 对话 / 设置 | `RAIL_ENTRIES` 长度断言 + 用户目测 |
| G2 | 命令面板里搜不到学习者页 | 搜「学习者」不出页面项 | `ui_tests` 里那条 palette 用例改成"不存在" |
| G3 | 学习者的数据还在 | 知识页概念行上的掌握徽标照旧 | `cargo test -p ueberneon-desktop`（存储层测试不动） |
| G4 | 没有死代码 | 编译零警告 | `cargo check -p ueberneon-desktop` |

## 2. 删除清单（`rg` 核过）

| 位置 | 内容 |
|---|---|
| `apps/desktop/src/app/pages/learner.rs` | 整文件（151 行） |
| `apps/desktop/src/app/pages/mod.rs` | `pub mod learner;` |
| `apps/desktop/src/app/shell/mod.rs:123` | `WorkspacePage::Learner => open_kind(TabKind::Learner, …)` |
| `apps/desktop/src/app/shell/mod.rs:287` | 恢复页签时 `"learner"` 分支 |
| `apps/desktop/src/app/shell/mod.rs:942` | `apply_tab` 的 `TabKind::Learner` 分支（含 `reload_learner`） |
| `apps/desktop/src/app/shell/mod.rs:989` | `CenterPane::Learner => go_to(Learner)` |
| `apps/desktop/src/app/shell/mod.rs:1228` | `page_content` 的 Learner 分支 |
| `apps/desktop/src/app/shell/navigation.rs:203` | `RAIL_ENTRIES` 的「学习者」一条 |
| `apps/desktop/src/app/shell/command_palette.rs:41,56,71` | 面板里的学习页条目与关键词 |
| `apps/desktop/src/app/mod.rs:123` | `TabKind::page()` 的 Learner → WorkspacePage::Learner |
| `apps/desktop/src/app/mod.rs:174` | `TabKind` 的 `("learner", None)` 映射 |
| `apps/desktop/src/app/mod.rs:971,974,1112` | `learner_overview` / `evidence_input` 字段与初始化 |
| `apps/desktop/src/app/mod.rs:1834` | `learner_status_label`（只有那一页用） |
| `apps/desktop/src/app/learning.rs:9-16,18-50,52-…,638-…` | `reload_learner` / `set_ability` / `record_evidence` / `learner_view` |
| `apps/desktop/src/app/ui_tests.rs:1981` | palette 用例里点学习者页那一段 |

另外 `WorkspacePage::Learner`、`TabKind::Learner`、`CenterPane::Learner` 三个枚举成员本身。

## 3. 保留（**不要顺手删**）

- `LearnerService` / `learner` 字段 / `learner_*` 表 / 证据表：知识页的概念行徽标、
  Agent 的上下文都还在读它们。
- `stat_chip` / `status_badge` / `ability_label`：学习计划页也在用。
- `self.selected` / `reload()`：知识页的主选择与刷新，与这一页无关。

## 4. 影响（要用户知道）

- **「五项自评 + 录证据」没有界面入口了**。数据还在库里，但没有页面能录入新证据。
  如果之后要保留这条能力，得把它挂到概念页（那是另一个任务）。
- `docs/capabilities.md` 里没有以「学习者空间」为名的行，所以不用改状态词；
  但「能力/证据」相关行若引用 `pages/learner.rs` 需要改证据列——本轮用
  `capabilities_evidence` 测试兜底（它会在证据名失效时红）。

## 5. 风险

| 风险 | 处理 |
|---|---|
| 删枚举成员时漏掉某个 `match` 分支 | 编译器会逐个报缺失分支；按提示删 |
| 误删仍被引用的 helper | 保留清单写在 §3；删完 `cargo check` 零警告 |
| 旧偏好里存着 `learner` 页签 | `restore_tabs` 里那条分支删掉后，未知 kind 直接丢弃（已有行为） |

## 6. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/remove-learner-page
cargo test -p ueberneon-desktop
rg -n "pages::learner|TabKind::Learner|WorkspacePage::Learner|CenterPane::Learner" apps/desktop/src
```

## 7. 结果（2026-12-08）

删完，`cargo check` **零警告**，`cargo test -p ueberneon-desktop` 300 项通过。

`rg "pages::learner|TabKind::Learner|WorkspacePage::Learner|CenterPane::Learner|learner_view|reload_learner" apps/desktop/src` **零命中**。

两处测试跟着改：

- `rail_lists_each_space_once`：轨道条目数 4 → 3。
- `learner_is_the_only_warm_space` → `no_space_is_warm_right_now`：现在没有暖色域空间；
  留着是为了将来加回时两边一起改。

`visual_lints` 里 `include_str!("pages/learner.rs")` 一并删掉——不然文件没了会编译失败。

**注意（过程中踩到的）**：worktree 各自有 `target/`，两个 worktree 的构建产物把磁盘吃满了
（`No space left on device`，`df` 只剩 123Mi）。清掉 `/tmp/*.app` 与一个 worktree 的
`target/`（8.1G）之后才继续。以后并行 worktree 建议共用 `CARGO_TARGET_DIR`。
