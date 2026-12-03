# 收工：老代码归档到分支，`src/` 整棵删除，仓库只留一个项目

- 分支：`agent/drop-legacy-src`
- 日期：2026-12-03
- 状态：**计划，等用户确认**（确认前不动代码）

## 0. 一句话

把当前 `main` 封存成一个归档分支 + tag，然后在 `main` 上 **删掉遗留的 `ueberneon` 根包**
（`src/` 45,941 行 Rust、根 `build.rs`、`tests/approval_wait.rs`），把新世界仍然要用的两个
子 crate（`llm`、`ueberneon-macros`）搬进 `crates/`，根 `Cargo.toml` 从「包 + workspace」
改成**纯虚拟 workspace**。结果：一个 workspace、一个 app（`apps/desktop`）、13 个 crate，
没有第二个项目。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 老代码没丢 | 归档分支 + tag 指向删除前的提交，`git show <tag>:src/lib.rs` 能取到内容 | `git cat-file -e <tag>:src/lib.rs` |
| 新世界能编 | 删除后全 workspace 编译通过 | `cargo check --workspace` |
| 新世界能测 | 既有测试全绿（与删除前同一组） | 见 §6 |
| 只剩一个项目 | 根目录没有 legacy 包：`cargo metadata` 里没有 `name = "ueberneon"` | `cargo metadata --no-deps | rg '"name":"ueberneon"'` 无输出 |
| 没有断掉的依赖 | 没有 `path = "../../src/..."` 之类的残留 | `rg -n '"\.\./\.\./src|path = "src' --glob '*.toml'` 无输出 |
| 文档与结构对得上 | `AGENTS.md` §3/§5、`README.md` 结构树、`rust-toolchain.toml` 注释不再提 `src/` | 人工核对 + `docs_hygiene` |

## 2. 范围 / 非目标

**范围内**

1. 归档：`git branch archive/legacy-agent <当前 main>` + 附注 tag `legacy-final-2026-12-03`。
2. `git mv src/llm crates/llm`、`git mv src/ueberneon-macros crates/macros`（包名不变）。
3. `git rm -r` 掉 `src/` 剩下的全部内容（根包本体）、根 `build.rs`、`tests/approval_wait.rs`、
   `src/llm/Cargo.lock`。
4. 根 `Cargo.toml` 变虚拟 manifest：只留 `[workspace]` + `[workspace.dependencies]`。
5. 改所有引用旧路径的 `Cargo.toml`（3 处 `llm` path、1 处 `ueberneon-macros` path）。
6. 断掉 `src/ueberneon-macros` 对遗留根包的 dev-dependency。
7. 代码注释里指向 `src/...` 的 `path:line`：能翻译到新路径的翻译，属于历史溯源的去掉行号。
8. 文档同步：`AGENTS.md`（§0 提交检查里的 `cargo check -p ueberneon`、§3 结构树、§5 命令、
   rustfmt 警告）、`README.md`（结构树、`cargo run`）、`rust-toolchain.toml` 注释、
   `.gitignore`（`src/llm/target/`）。

**非目标（明确不做）**

- **不改任何行为**：不动 `crates/*` / `apps/*` 的逻辑，只搬路径。
- **不重命名 `llm` 包**（见决策点 D1）。
- **不删** `tokens.css` / `design/` / `knowledgegraph.html` / `docs/personal-knowledge-os-ui-prototype.html`
  ——D3 已拍：这几个**要删**（老设计产物，新系统不读）。
- **不动** `~/.ueberneon/data.db` / `books/`（遗留运行期数据，不在仓库里），也不写迁移。
- **不删** `tests/fixtures/`：新世界的 `crates/pdf`、`crates/material`、`apps/desktop` 都在用它
  （`crates/pdf/src/lib.rs:789`、`crates/material/src/tests.rs:6`、`apps/desktop/tests/phase3_import.rs:14`）。
- 不清理 `target/`、`src/llm/target/`（11G + 517M，见 §7 收尾建议）。

## 3. 现状（每条都用 rg 核过，行号基于 `88996d0`）

### 3.1 现在是「两个项目」

1. 根 `Cargo.toml` 同时是包和 workspace：`Cargo.toml:1-4`（`name = "ueberneon"`）、
   `Cargo.toml:6-25`（`[workspace] members`，其中 `:8` 是 `""` 自己）。
2. 根包的源码就是 `src/`：`src/lib.rs:1-30`（`state_agent` / `book_chat` / `books` / `db` /
   `explain` / `formula_ocr` / `layout` / `math` / `model` / `onnx_runtime` / `page_ocr` / `pdf` /
   `permission` / `quote_locator` / `reading_position` / `settings` / `skills` / `store` / `tools` /
   `translate` / `ui`），入口 `src/main.rs:1-2` 用 Dioxus 桌面壳。
3. 遗留 Rust 规模：`git ls-files 'src/**/*.rs'`（去掉两个子 crate）共 **45,941 行 / 114 个文件**。
4. 根 `build.rs:1-8` 是遗留包内嵌 PDFium 的构建脚本，与 `crates/pdf/build.rs:1-8` 逐字同源——
   新世界只走后者（`crates/pdf/Cargo.toml` 的 `[build-dependencies] sha2`）。
5. 根 `tests/approval_wait.rs:18-25` 是遗留包的集成测试，`use ueberneon::...`。
6. `.gitignore:2` 还专为老 crate 留了 `src/llm/target/`。

### 3.2 新世界仍然依赖 `src/` 的只有两处

1. `src/llm`（包名 `llm`）：`apps/desktop/Cargo.toml:18`、`crates/agent/Cargo.toml:16`、
   `crates/agent-loop/Cargo.toml:8`、`Cargo.toml:70`（根包自己）。
2. `src/ueberneon-macros`（包名 `ueberneon-macros`，`#[derive(ToolMetaImpl)]`）：
   `Cargo.toml:40`（workspace dep）、`crates/agent-loop/Cargo.toml:9`、
   以及 `src/ueberneon-macros/Cargo.toml:21` 自己 dev-depend 到遗留根包
   `ueberneon = { path = "../.." }`（全仓库**唯一**一条指向根包的依赖边）。
3. 除此之外，`crates/*` 与 `apps/*` 没有任何一行 `use ueberneon::` 是活代码：
   只有 `apps/desktop/src/app/agent_loop.rs:1`、`crates/agent/src/chat.rs:577` 两句注释在描述历史。

### 3.3 老代码里有哪些新世界没有的东西（删了就只剩归档分支）

不是验收依据，是风险清单。逐条对过新世界：`translate`（选区翻译）新世界有
（`apps/desktop/src/app/reading/view.rs:468` `translate_selection`）；以下**没有对应实现**：

| 遗留模块 | 内容 | 新世界现状 |
|---|---|---|
| `src/explain.rs` | 选区「解释」子 Agent | 无 |
| `src/books.rs` | 全局书库（磁盘为权威 + `books` 表 + `project_books`） | 材料库换了模型（`crates/material`），不兼容 |
| `src/skills/` | 编程 Agent 的技能面板 | 无 |
| `src/tools/jobs/`、`src/tools/sandbox/` | 后台作业、沙箱规范 | 无 |
| `src/permission/` | 权限层 | 新世界是 `crates/agent-loop` 的审批链，形状不同 |
| `src/ui/` | Dioxus 老界面 | `apps/desktop` 是 GPUI 重写 |

用户判断是「老系统功能新系统全都有了」，本计划按此执行；以上清单只是提醒：
**删掉之后要找回这些，只能从 `archive/legacy-agent` 分支拿。**

## 4. 计划步骤（每步一个 commit，每步结束都要 `cargo check`）

### 步骤 0 — 归档（不产生 commit）

```bash
git branch archive/legacy-agent 88996d0
git tag -a legacy-final-2026-12-03 88996d0 -m "遗留 dioxus 版 ueberneon（删除 src/ 前的最后状态）"
```

（是否 `git push` 见决策点 D2。）

### 步骤 1 — `docs(scope)`：本文件

### 步骤 2 — `chore(workspace)`：把 `llm` 与 `ueberneon-macros` 搬进 `crates/`

```bash
git mv src/llm crates/llm
git mv src/ueberneon-macros crates/macros
```

- `Cargo.toml:9-10` 成员改成 `crates/llm` / `crates/macros`；`Cargo.toml:40`
  `ueberneon-macros = { path = "crates/macros" }`；`Cargo.toml:70` `llm = { path = "crates/llm" }`
  随根包一起消失（见步骤 3）。
- `apps/desktop/Cargo.toml:18`、`crates/agent/Cargo.toml:16`、`crates/agent-loop/Cargo.toml:8`
  的 `llm` path 改 `crates/llm`。
- `crates/macros/Cargo.toml:17` `llm = { path = "../llm" }` 保持相对关系（`crates/llm` 正好相邻）。
- **删掉** `crates/macros/Cargo.toml:19-24` 的 `[dev-dependencies]`（`ueberneon` 根包 + 只有
  老测试用的 `async-trait` / `serde_json` / `tokio`；该 crate 里没有任何 `#[cfg(test)]`）。
- 删 `src/llm/Cargo.lock`（它是独立 crate 时的锁文件，进来后归 workspace 管）。
- `.gitignore:2` 的 `src/llm/target/` 删掉。

### 步骤 3 — `chore(workspace)`：删掉遗留包，根 manifest 变虚拟

```bash
git rm -r src build.rs tests/approval_wait.rs
```

- 根 `Cargo.toml` 删 `[package]`（1-4 行）、`[dependencies]`（42-83 行）、
  `[build-dependencies]`（85-86 行），`members` 去掉 `""`（`:8`）。
- 结果根 `Cargo.toml` 只剩 `[workspace]`（13 个成员）+ `[workspace.dependencies]`。
- `Cargo.lock` 由 `cargo check` 重写（会掉 `dioxus` / `rfd` / `pulldown-cmark` / `tracing-subscriber`
  等只有老界面用的依赖）。

### 步骤 4 — `docs(code)`：注释里的 `src/...` 引用

- 能平移到新路径的：`apps/desktop/src/app/model.rs:441`、`:505` 的 `src/llm/...` → `crates/llm/...`。
- 纯历史溯源、路径已不存在的（`src/ui/components/reader_panel.rs:*`、`src/pdf/mod.rs:79`、
  `src/pdf/calibration.rs:24`、`src/ui/components/style.css:2005`、`src/ui/state.rs`、
  `src/state_agent/`）→ 去掉行号，改成「旧世界（`archive/legacy-agent`）」这样的指向。
  共 10 处：`apps/desktop/src/reader.rs:480,1034,1296`、`apps/desktop/src/app/shell/reader.rs:107`、
  `apps/desktop/src/app/theme.rs:130`、`crates/pdf/src/layout.rs:7,386,647`、
  `crates/agent-loop/src/lib.rs:3`、`crates/agent-loop/src/model.rs:4`。
- 理由：`AGENTS.md` 要求「每句『现在是这样』都有 `path:line`」——留着指向不存在文件的行号，
  下一个会话核对时必然对不上。

### 步骤 5 — `docs`：AGENTS / README / toolchain / capabilities

- `AGENTS.md:127`、`:356`：删 `cargo check -p ueberneon`（旧代码回归这条检查随包消失）。
- `AGENTS.md:130`：那条「遗留的 `src/` 不是 rustfmt-clean，不要跑 `cargo fmt --all`」**是错的**——
  实测 `cargo fmt --all --check` 在 `88996d0` 上 **exit 0，零 diff**（含 `src/`）。改成
  「workspace 已 rustfmt-clean，`cargo fmt --all` 可以跑；改动局限时可只 `cargo fmt -p <包>`」。
- `AGENTS.md:314-329`：结构树删掉 `src/` 一行和「`src/` 是遗留的编程 Agent，保留可用…」那段，
  换成「归档在 `archive/legacy-agent` 分支」。
- `AGENTS.md:359`：`~/.ueberneon/data.db`、`books/` 那句保留，但要说明那是**遗留版本的运行期数据**。
- `README.md:157-176` 结构树整块重写（现在写的 `src/agent/`、`src/db/`、`src/ui/` 与新世界无关，
  且 `src/agent/` 早已改名 `src/state_agent`）；`README.md:97` 的 `cargo run` 改成
  `scripts/dev-desktop.sh`。
- 两个 crate 的 description 里还在说「和遗留版共用」，随包消失而失真：
  `crates/pdf/Cargo.toml:5`（"shared by the app and the legacy crate"）、
  `crates/agent-loop/Cargo.toml:5`（"shared by the legacy app and the desktop"）→ 去掉这半句。
  （`crates/material/src/lib.rs:1610` 的 `adopt_legacy_positions` 之类是**遗留数据格式**的兼容，不是遗留代码，不动。）
- `rust-toolchain.toml:3`：删「Legacy ueberneon code also builds on this toolchain」。
- `docs/capabilities.md`：**不需要改**——它全表 0 处引用 `src/`，证据全在 `crates/` / `apps/`。
- 新写 `docs/decisions/0008-drop-legacy-src.md`：为什么归档而不留，代价是什么（老功能只能从分支取）。

## 5. 涉及的文件 / crate / 数据

| 类别 | 内容 |
|---|---|
| 删除 | `src/`（114 个 `.rs`，45,941 行）、根 `build.rs`、`tests/approval_wait.rs`、`src/llm/Cargo.lock`、`tokens.css`、`design/`（4 个文件）、`knowledgegraph.html`、`docs/personal-knowledge-os-ui-prototype.html` |
| 移动 | `src/llm` → `crates/llm`；`src/ueberneon-macros` → `crates/macros` |
| 改 manifest | 根 `Cargo.toml`（变虚拟）、`apps/desktop`、`crates/agent`、`crates/agent-loop`、`crates/macros`、`crates/pdf`（只改 description） |
| 改注释 | 10 处 `src/...` 引用（见步骤 4） |
| 改文档 | `AGENTS.md`、`README.md`、`rust-toolchain.toml`、新增 `docs/decisions/0008-*.md`、本文件 |
| 数据库 | **无 migration**，不动 `~/.ueberneon/knowledge-os/` |
| 保留不动 | `tests/fixtures/`、`migrations/`、`scripts/` |

## 6. 验证命令与测试

删除前先跑一遍留基线（在 worktree 里）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/drop-legacy-src
cargo check --workspace
cargo test -p ueberneon-desktop
cargo test -p ueberneon-pdf
cargo test -p ueberneon-storage
cargo test -p ueberneon-material
cargo test -p ueberneon-agent
cargo test -p ueberneon-agent-loop
cargo fmt --all --check
```

删除后同一组命令必须同样通过；另外加三条「结构对得上」的机械检查：

```bash
cargo metadata --no-deps --format-version 1 | rg -c '"name":"ueberneon"'   # 期望 0（只有 ueberneon-*）
rg -n 'src/llm|src/ueberneon-macros|path = "src' --glob '*.toml'          # 期望无输出
rg -n 'cargo check -p ueberneon\b|cargo run\b' AGENTS.md README.md        # 期望只剩 ueberneon-desktop / -storage 之类
```

外加既有文档闸门（它们会跟着跑）：
`cargo test -p ueberneon-desktop --test docs_hygiene`、
`cargo test -p ueberneon-desktop --test capabilities_evidence`。

**已知会掉的一条测试**：`tests/approval_wait.rs`（6 条，遗留包的集成测试）。这不是「放宽断言」，
是删掉所属包——它的等价物在新世界是 `crates/agent-loop` 的单测。测试数量会在 commit message
里写清「删除前 X passed，删除后同组 Y passed，差值是 `approval_wait` 的 6 条」。

## 7. 风险与回滚

| 风险 | 缓解 |
|---|---|
| 老功能其实还有人在用 | 归档分支 + tag 永久保留；需要时 `git worktree add ../old archive/legacy-agent` 就能跑旧版 |
| 归档只在本机，机器坏了就没了 | 决策点 D2：建议 `git push origin archive/legacy-agent legacy-final-2026-12-03` |
| 移动 crate 导致 path 依赖错 | 步骤 2 单独一个 commit，`cargo check --workspace` 必须绿才进步骤 3 |
| `Cargo.lock` 大改掩盖真实问题 | 步骤 3 单独提交 lock 变化，diff 只应**减少**条目 |
| 注释里删行号被当成「改行为」 | 步骤 4 只动 `//` / `//!` 文本，`cargo check` 前后零警告差异 |

**回滚**：整条链是线性的、每步一个 commit；`git revert` 步骤 3/2 即可恢复，
`src/` 内容也永远在 `archive/legacy-agent`。合并前 `main` 若不快进，停下来问，不用 `-X ours`。

**收尾建议（不在本计划内）**：`target/` 11G + `src/llm/target/` 517M 可以在合并后
`rm -rf src/llm/target target`，重建一次；git 里这些都被 ignore，不影响仓库体积。

## 8. 决策点（已拍板，2026-12-03）

| # | 问题 | 结论 |
|---|---|---|
| D1 | `llm` 包要不要顺手改名 `ueberneon-llm`？ | **不改**。这次的目标是「删掉第二个项目」，175 处改名的噪音会把这 175 处混进同一个 PR，评审看不出结构性变化。要改另开一票 |
| D2 | 归档分支 + tag 要不要 push 到 origin？ | **已 push**：`archive/legacy-agent` 与 `legacy-final-2026-12-03` 都在 origin 上 |
| D3 | 老设计产物删不删？ | **删**：`tokens.css`、`design/`（4 个文件）、`knowledgegraph.html`、`docs/personal-knowledge-os-ui-prototype.html`。新系统不读它们（`apps/desktop` 的 Night Foundry 调色盘在 `apps/desktop/src/app/theme.rs`，不读 `tokens.css`）；`README.md:175,189` 的引用同步删 |
| D4 | 归档分支名 | `archive/legacy-agent` + tag `legacy-final-2026-12-03`（已建、已 push） |
| D5 | 合并方式 | 按 `AGENTS.md`：`--ff-only` 合回 `main`，然后删 worktree 和分支 |

## 9. 执行记录

**实际改动（6 个 commit，全按计划）**

| # | commit | 内容 |
|---|---|---|
| 0 | （无 commit） | 建 `archive/legacy-agent` + tag `legacy-final-2026-12-03`（指向 `88996d0`），两个都已 push 到 origin |
| 1 | `a5bc710` | 本文件 |
| 2 | `4e355c3` | 决策落定（D3 改成删除） |
| 3 | `81eb6c7` | `llm` / `ueberneon-macros` 搬进 `crates/`；断掉 macros 对根包的 dev-dep |
| 4 | `df4000d` | 删 `src/`、根 `build.rs`、`tests/approval_wait.rs`；根 manifest 变虚拟 |
| 5 | `86d4d11` | 删老设计产物 + README 改指 `theme.rs` |
| 6 | `deaf2e3` | 15 处注释里的 `src/...` 改掉 |
| 7 | `ca40881` | 虚拟 manifest 补 `resolver = "3"`（见偏差 4） |
| 8 | 文档同步 | `AGENTS.md` §0/§3/§4/§5、`README.md` 整体重写、`rust-toolchain.toml` 注释、两个 crate 的 description、`docs/decisions/0008` |

**测试结果（删除前后同一组命令，全部绿）**

| 包 | 删除前 | 删除后 |
|---|---|---|
| `ueberneon-desktop` | 282 passed / 3 ignored | 282 / 3 |
| `ueberneon-pdf` | 27 | 27 |
| `ueberneon-storage` | 105 | 105 |
| `ueberneon-material` | 42 / 1 ignored | 42 / 1 |
| `ueberneon-agent` | 100 | 100 |
| `ueberneon-agent-loop` | 45 / 1 ignored | 45 / 1 |
| `ueberneon-macros` | 9 | 9 |
| `ueberneon`（遗留包） | 575 + 5 = 580 | —（随包删除） |

另跑过：`cargo check --workspace`（绿）、`cargo fmt --all --check`（0 diff）、
`cargo test -p ueberneon-desktop --test docs_hygiene`、`--test capabilities_evidence`。

**偏差**

1. `tests/approval_wait.rs` 实际是 **5** 条测试（前面按 `#[test]` 标记数成 6，有一个标记是
   `#[async_trait]`）。结论不变。
2. 实际要改的注释是 **15 处**，不是 10 处：除带 `src/` 前缀的 10 处，还有 5 处只写了
   `reader_panel.rs:行号`（没有 `src/` 前缀），同样是断了的行号，一并改了。
3. `Cargo.lock` 净减 2838 行：**没有版本升级、没有新增包**，只是剪掉只被旧界面拖进来的
   重复版本（`dioxus` / `reqwest 0.13` / `syn 1` / `cocoa 0.26` / `syntect` 等）。
4. **虚拟 manifest 丢了一个隐性设定**：根包还在时 edition 2024 隐含 `resolver = "3"`，
   改成虚拟 manifest 后 cargo 退回 `"1"` 并警告——那会把 dev-dependency 的 feature 并进普通
   构建，跟拆包前不等价。补了 `workspace.resolver = "3"`（commit `ca40881`），警告消失、
   测试数字与删除前一致。
5. 建 worktree 时发现 `origin/main` 比本地 `main` 落后 520 个 commit（推送归档分支时一次性
   上传）；本次**没有** push `main`，合并后是否推另议。

**未做**

- 没清 `target/`（11G）与已删的 `src/llm/target/`（517M，已 `rm -rf`）；
  `target/` 留给用户或 CI 自己重建。
- D1（`llm` 改名）按拍板结论不做。
