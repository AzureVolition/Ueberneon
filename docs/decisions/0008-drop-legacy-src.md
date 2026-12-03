# 0008 · 老代码归档到分支，仓库只留一个项目

日期：2026-12-03
状态：**已拍板**（用户：老系统的功能新系统全都有了；留一个分支保存老代码，其余全删，不再存两个项目）

## 决定

1. **归档**：删除前的最后状态留在 `archive/legacy-agent` 分支与附注 tag
   `legacy-final-2026-12-03`（两者都已 push 到 origin）。
2. **删除**：`src/` 整棵（遗留 Dioxus 版 App，114 个 `.rs`、45,941 行）、根 `build.rs`
   （`crates/pdf/build.rs` 的重复品）、`tests/approval_wait.rs`（那 5 条集成测试随包一起走）。
3. **搬家**：新世界仍要用的两个子 crate 从 `src/` 挪进 `crates/`——`llm`（包名不变）与
   `ueberneon-macros`（目录 `crates/macros`，包名不变）。
4. **根 manifest 变虚拟**：`Cargo.toml` 只剩 `[workspace]` + `[workspace.dependencies]`，
   没有根包。仓库 = 1 个 app + 15 个 crate。
5. **老设计产物一并删**：`tokens.css`、`design/`、`knowledgegraph.html`、
   `docs/personal-knowledge-os-ui-prototype.html`。调色盘的唯一来源是
   `apps/desktop/src/app/theme.rs`。

计划与逐条现状核对见 `docs/changes/2026-12-03-drop-legacy-src.md`。

## 为什么

- **同一件事两套实现，读代码的人每次都要判断"哪套是真的"**。两套 agent 循环
  （`src/state_agent/` 与 `crates/agent-loop`）、两套 PDF 字符盒、两套渲染、两套设置页。
  保留旧的那套唯一的用处是"参考"，而参考可以查分支。
- 新世界的能力有 `docs/capabilities.md` 逐行取证，**全表 0 处引用 `src/`**——
  也就是说旧代码没有任何一行是当前能力的证据。
- 旧包拖着一堆只有它用的依赖（Dioxus、rfd、pulldown-cmark…），`cargo test --workspace`
  的时间与 `Cargo.lock` 的噪音都算在维护成本里。

## 代价

- **遗留版独有的几样东西没有对应实现**：选区「解释」子 Agent（`src/explain.rs`）、
  全局书库模型（`src/books.rs`）、编程 Agent 的技能面板（`src/skills/`）、
  后台作业与沙箱（`src/tools/jobs/`、`src/tools/sandbox/`）。要找回只能从归档分支拿。
- 代码注释与 `docs/changes/`、`docs/reviews/`、`docs/wayfinder/tickets/` 里出现的
  `src/...` 路径是**当时的记录**：其中的文件名能在 `archive/legacy-agent` 里找到，
  行号不再对应。新增文档不要再写 `src/` 路径。
- 归档分支不跟着 `main` 走：它不会收到任何后续修复。要动旧实现＝开一个基于归档分支的
  临时 worktree，别把它合回 `main`。

## 未做

- 不重命名 `llm` 包为 `ueberneon-llm`（175 处引用的噪音会盖掉结构性 diff，要改另开票）。
- 不删 `~/.ueberneon/data.db` 与 `~/.ueberneon/books/`（旧版运行期数据，不在仓库里）。
- 不做遗留数据的迁移或清理。
