# 2026-12-10 · 编辑草稿：vim 式 `.swp` 交换文件

- 分支：`agent/editor-swp-draft`
- 状态：**待确认**（用户：我记得有个 .swp 编辑的计划）
- 上游：`docs/changes/2026-12-09-knowledge-path-tabs.md` §决定 D10（`:32`）、§编辑草稿（`:57-65`）；
  `docs/decisions/0012-project-as-directory.md:25-26`

## 0. 一句话

D10 当时只落了「忽略 `.swp`」这半边，**写的半边从来没实现**：界面上的「未保存」只在内存里，
崩一次就没了。这一票把 D10 补完：改动即写同目录 `<文件名>.md.swp`，保存 = 写 `.md` + 删 swp，
打开时发现 swp 就问「恢复 / 丢弃」。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 改动即落草稿 | 编辑正文后同目录出现 `X.md.swp`，内容是当前正文 + 基准 mtime | `editing_writes_a_swap_file_next_to_the_md` |
| 保存即清草稿 | 点「保存」后 `.md` 更新、`.swp` 消失 | `saving_removes_the_swap_file` |
| 崩溃可恢复 | 种一个 `.swp` → 打开该概念 → 出现「恢复 / 丢弃」→ 点恢复，编辑器里是 swp 的正文 | `opening_with_a_swap_offers_restore_or_discard` |
| 丢弃不静默覆盖 | 点「丢弃」→ 删 swp，编辑器显示磁盘上的 `.md` | `discarding_the_swap_keeps_the_file_on_disk` |
| 磁盘上也被改过时提示 | swp 的 base mtime ≠ 文件 mtime → 恢复确认里多一句「磁盘上的文件在外部被改过」 | `a_stale_swap_warns_that_the_file_changed_too` |
| 自己写 swp 不触发回环 | 往项目里写 `.md.swp` 不产生一次对账 | `writing_a_swap_file_does_not_trigger_reconcile` |

## 2. 设计（照 D10 落地）

- **位置**：与 `.md` 同目录，文件名 `<原文件名>.swp`（例：`伽罗瓦群.md.swp`）。
  与 vim 的 `.<原文件名>.swp`（前置点）不撞名，互不接管。
- **内容**：`SwapDraft { base_mtime_ms, body }`，序列化成一小段 front-matter + 正文：
  ```
  ---
  base-mtime: 1733814000123
  ---
  <正文>
  ```
  `base_mtime` 用来判定「打开期间磁盘上的文件也被改过」——这是不覆盖人工作的唯一凭据。
- **写**：编辑器的 `InputEvent::Change` 已经在监听（`apps/desktop/src/app/mod.rs:1474-1487`，`dirty = true` 在 `:1479`），
  在那里去抖写 swp。不是"点保存才写"——那样崩溃照样丢。
- **删**：`save_page` 成功（`apps/desktop/src/app/knowledge.rs:278-299`）→ `remove_swap`。
  写 `.md` 已经是原子替换（`crates/storage/src/markdown.rs:33` `write_page_atomic`），
  所以顺序是：先写 `.md` 成功，再删 swp；写失败就保留 swp。
- **读**：`load_into_editor`（`knowledge.rs:223-244`）在读完 `.md` 后查一次 swp：
  有 → 弹覆盖层，默认**保持磁盘内容**，两个按钮「恢复（用交换文件）」「丢弃（删掉它）」。
- **SQLite 不参与**：草稿不进库（D10 明确）。恢复后照常走 `save_page_content`，版本 +1。
- **两处编辑共用同一套**：知识页编辑器与阅读窗口里的概念编辑器都走本票这组 API
  （阅读窗口开概念 = `agent/reader-concept-pages`）。所以本票必须在它之前落地，
  否则阅读窗口的编辑会绕过草稿，崩溃即丢。
- **watcher / 扫描**已经跳过 `.swp`，见 §3，不需要改，只需要补测试证明。

## 3. 现状核对（`path:line`，全部 `rg` 过）

- 决定写在两处：`docs/changes/2026-12-09-knowledge-path-tabs.md:32`（D10）、
  `docs/decisions/0012-project-as-directory.md:25-26`（ADR 0012 §8）。
- **只有「忽略」实现了**：watcher 忽略 `.swp` / `.swo`（`crates/storage/src/watch.rs:225`）；
  目录扫描跳过（`crates/storage/src/store.rs:1338`、`store.rs:1853-1854`）；
  测试拿一个 `.swp` 证明它不被登记（`store.rs:2854`、`:2883`）。
- **写端与读端完全不存在**：`rg -n -i "swp" crates apps` 的全部命中就是上面四处代码 + 两处测试，
  没有 `write_swap` / `read_swap` / `remove_swap`，也没有任何「恢复 / 丢弃」的界面。
- 「未保存」只活在内存：`dirty = true` 在 `apps/desktop/src/app/mod.rs:1479`，
  徽标在 `apps/desktop/src/app/pages/knowledge.rs:78-81`，保存时清掉
  （`knowledge.rs:209`、`:239`、`:288`）。**进程一死就没了。**
- 保存链路：`knowledge.rs:278` `save_page` → `save_page_content`
  （`crates/knowledge/src/lib.rs:449`）→ `store.save_page_body` → `write_page_atomic`
  （`crates/storage/src/markdown.rs:33`）。
- **旧变更文档把 D10 记成已落地**：`docs/changes/2026-12-09-knowledge-path-tabs.md:230`
  的偏差表写「`.swp` 交换文件（D10）｜用户追加的要求，中途加进计划」，紧跟在
  「七个步骤全部落地」下面，读起来像完成品。按 `AGENTS.md` 的规矩，这里要回写一句
  「当时未实现，2026-12-10 补齐」。

## 4. 范围 / 非目标

**范围内**：`crates/storage/src/markdown.rs`（swap 读写）、
`crates/storage/src/watch.rs` 测试、`apps/desktop/src/app/knowledge.rs`（写/删/恢复交互）、
`apps/desktop/src/app/mod.rs`（Change 去抖）、`docs/capabilities.md` 一行、
旧变更文档 §偏差表补一句。

**非目标**：

- 不做多窗口/多机器冲突合并（ADR 0012 已列"未做"）。
- 不接管 vim 真的在用的 `.file.swp`，也不读它。
- 不做自动保存（保存仍是人的动作）。
- 不在 SQLite 记草稿，不加迁移。
- 不动 Agent 侧的写工具（那是 `agent/agent-read-concept`）。

## 5. 计划步骤

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): 编辑草稿 .swp` |
| 2 | `SwapDraft` + `swap_path_for` / `write_swap` / `read_swap` / `remove_swap` + 测试 | `feat(storage): .swp 交换文件读写` |
| 3 | 编辑器 Change 去抖写 swp；`save_page` 成功后删 | `feat(desktop): 改动即写 .swp 草稿` |
| 4 | 打开时的「恢复 / 丢弃」覆盖层 + 磁盘被改过的提示 | `feat(desktop): 发现 .swp 时问恢复还是丢弃` |
| 5 | watcher 忽略 `.swp` 的回归测试 | `test(storage): 写 swp 不触发对账` |
| 6 | 文档：capabilities 一行 + 旧文档偏差回写 | `docs: 编辑草稿的现状` |

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 写 swp 本身把磁盘写坏 | swp 是独立文件，永不动 `.md`；`.md` 只在人点保存时原子替换 |
| 频繁写盘（每次按键） | 去抖 400ms，且只在内容真的变了之后写 |
| 用户用 vim 打开同一个 `.md` | 命名不撞（我们 `X.md.swp`，vim `.X.md.swp`）；两者同时存在时我们只认自己的 |
| 恢复时覆盖了别人/别的窗口的新内容 | `base_mtime` 对不上就多一句警告；默认仍是"不静默覆盖" |
| 磁盘目录只读 | 写 swp 失败只更新状态栏提示「草稿没能落盘」，不阻塞编辑 |

回滚：删 swp 相关的三个 commit，磁盘上残留的 `.swp` 会被 watcher/扫描继续忽略，无迁移、无数据变更。

## 7. 已定（用户「按推荐」）

1. 去抖 400ms 写 swp。
2. 「丢弃」= 删掉 swp，不留着下次再问。
3. 「恢复」只把正文放进编辑器，**仍要点保存**；不静默改文件。
4. swp 格式照原计划：front-matter + `base-mtime` + 正文。
5. `.swp` 进 `capabilities.md` 新增一行「编辑草稿与崩溃恢复｜半通」，`可用` 等你亲手验。
6. 阅读窗口的编辑共用这套 API（见 §2 最后一条）。

## 8. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/editor-swp-draft
cargo fmt -p ueberneon-storage -p ueberneon-desktop
cargo check -p ueberneon-storage -p ueberneon-desktop
cargo test  -p ueberneon-storage -p ueberneon-desktop
```

只能人眼看的（交付时请你跑）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/editor-swp-draft
scripts/dev-desktop.sh
```

1. 打开一个概念 → 切「编辑」→ 敲几个字 → `ls` 项目目录，看到 `X.md.swp`；
2. 点「保存」→ `.swp` 消失、`.md` 里是新内容；
3. 不保存直接 `kill` 应用 → 重开 → 打开那个概念 → 出现「恢复 / 丢弃」→ 点恢复，字还在。

## 9. 实际结果（实施后回写）

| commit | 内容 |
|---|---|
| `a97afcd` | **计划外的阻塞修复**：项目页面的正文读写落在项目根（见下） |
| `a83244b` | `.swp` 的读写（markdown + store） |
| `97cdcb5` | 知识服务的草稿接口（`page_swap` / `page_mtime_ms` / `write_page_swap` / `discard_page_swap`） |
| `2d8cf32` | 桌面端：去抖写、保存后删、发现草稿时问「恢复 / 丢弃」 |
| `1edd531` | watcher 不把草稿当页面的行为测试 |
| `5eebca3` | capabilities 一行 + 旧文档偏差表回写 |

### 计划外发现：项目页面的正文读写一直落在库目录

`page_body` / `save_page_body` 不看 `project_id`，一律拼
`<workspace>/knowledge/<path>`（修复前 `crates/storage/src/store.rs:1509-1518`）。
项目页面的 `path` 是相对**项目根**的，于是：

- 「保存」写的是库里一个影子文件，项目目录里那份原件永远不变；
- 编辑器读回来的也是影子。

这条是 `.swp` 的前置：草稿必须躺在**真正的** `.md` 旁边，否则恢复的是一份
没人看的文件。已单独一个 `fix(storage)` commit 修掉，并带
`a_project_page_reads_and_writes_inside_the_project_root`。

### 与计划的偏差

1. **步骤 3 与 4 合成一个 commit**：写草稿与「恢复 / 丢弃」是同一个行为的两个面，
   拆开会让中间那个 commit 的一半功能没法用（写了草稿却没人问）。
2. **多了一个 `feat(knowledge)` commit**：知识页只持有 `dyn KnowledgeService`，
   草稿要经它转发，不能直接摸 `Store`。
3. **`PendingSwap` 不带 `disk_changed`**：那份信息只在弹框里用，重复一份会腐烂。
4. **`stash_knowledge_draft` 里先 flush**：知识页的页签切换本来靠内存草稿
   （`knowledge_drafts`），不 flush 的话切换前最后 400ms 的字只在内存里。

### 验证

```
cargo test -p ueberneon-storage     110 passed / 0 failed
cargo test -p ueberneon-desktop     327 passed / 2 ignored / 0 failed
cargo test -p ueberneon-desktop --test capabilities_evidence   1 passed
```

**只能人眼看的部分（尚未验证）**：见 §8 的三步手动清单。`可用` 的门槛是用户亲手留痕，
`capabilities.md` 现在标的是 `半通`。
