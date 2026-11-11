# 软件工程评审子智能体：`software-review`

- 任务 slug：`review-agent`
- 分支：`agent/review-agent`
- worktree：`.worktrees/review-agent`
- 日期：2026-11-11
- 状态：已实现（待合并）

---

## 1. 目标

给流水线加一道**实现之后、合并之前**的软件工程评审门禁，专门防上一轮暴露出的
那类问题：为了功能写依赖性强、泛化能力弱的代码。

不是风格检查（rustfmt 已经管了），不是安全审计，也不是再跑一遍测试。评审要回答的是：

- 依赖方向有没有反（下层是否认识上层概念）
- 实现的假设有没有被硬编码进代码，失效时是报错还是**静默出错**
- 新增行为有没有可证伪的测试（行为契约，而不是快照/数字）
- 有没有违反 AGENTS.md 的红线与文档同步约定
- 数据/缓存/序列化格式变化有没有兼容处理
- 有没有在 UI 线程干重活、新增推理或 IO 次数

## 2. 范围 / 非目标

**做**：

- `AGENTS.md` §0 新增 `### 实现完成后的评审（子智能体）` 契约小节（约 12 行）
- 新增 `.pi/agents/software-review.md`（子智能体定义：frontmatter + prompt）

**不做**：

- 不写自动化脚本去「保证」评审一定被调用（没有可靠的钩子，写明约定即可）
- 不新增 CI、不改 `scripts/`
- 不复刻 rpiv 的 `/skill:code-review`：那套是并行专家 + 仲裁，重；本仓库要的是
  能写进本地红线的轻量单 agent。**两套并存会让人不知道用哪个**，所以 AGENTS.md
  里明确只指向 `software-review`，`/skill:code-review` 留给大型重构时手动选。
- 不动任何 crate 代码。

## 3. 计划步骤

### Step 1 `docs(scope)` 本文档

### Step 2 `docs(workspace)` AGENTS.md 增补

位置：**§0 内，「提交前必须过的检查」之后、「Commit message 格式」之前**。

理由：它和 `fmt / check / test` 是同一条门禁轴（那一段讲「什么改动允许提交」，
第 4 步讲「什么改动允许合并」）；放到 §1–§6 或文件末尾会与流程断开，读的人会跳过。

内容（契约，不含 prompt）：

- 触发时机：实现 + 自检通过之后、请求合并之前
- 输入：`git diff main...HEAD`、变更文档、worktree 路径
- 只读约束 + 单一写者（评审不 commit，报告由实现方提交）
- 输出路径与严重级
- 通过条件与复核循环
- 一份报告对应一个 `<slug>`；并行任务各自 worktree、互不串味

### Step 3 `docs(workspace)` 新增 `.pi/agents/software-review.md`

frontmatter（与仓库现有 agent 文件同格式）：

```yaml
name: software-review
description: "<一句话，含「何时用」>"
tools: read, grep, find, ls, bash, write
isolated: true
```

prompt 覆盖：职责边界、七个审查维度、严重级定义、输出格式（一行一条 +
`文件:行` + 原文引用）、**禁止顺便修代码**、禁止把「没有测试」降级为建议。

`write` 只允许写 `docs/reviews/<date>-<slug>.md`。

## 4. 涉及文件

| 文件 | 改动 |
|---|---|
| `AGENTS.md` | §0 新增评审契约小节 |
| `.pi/agents/software-review.md` | 新增（约 80 行 prompt） |
| `docs/changes/2026-11-11-review-agent.md` | 本文件 |

无数据库/迁移改动，无 crate 代码改动。

## 5. 验证

```bash
# 结构验证：小节存在且位置正确
grep -n "实现完成后的评审" AGENTS.md
sed -n '/提交前必须过的检查/,/Commit message 格式/p' AGENTS.md | tail -20

# 子智能体文件可被解析（frontmatter 三个必填键 + body 非空）
head -6 .pi/agents/software-review.md

# 仓库仍然干净可编译（本次不动代码，跑一个即可）
cargo check -p ueberneon-material
```

无法用命令验证「agent 被 pi 正确加载」——这依赖运行期的 agent 注册表。
落地后在 pi 里用一次真实评审（下一任务的实现）作为验收。

## 6. 风险与回滚

| # | 风险 | 对策 |
|---|---|---|
| R1 | 评审沦为「风格体味」输出一堆噪音 | prompt 里写死禁止项（格式/命名/纯风格），并要求每条发现带 `文件:行` + 原文引用，无引用即删 |
| R2 | 与 rpiv `/skill:code-review` 并存造成选择困难 | AGENTS.md 里只指向 `software-review`，并写明何时才用那个 skill |
| R3 | 评审变成第二个写者，改乱 worktree | tools 含 `write` 但只允许写报告文件；prompt 与 AGENTS.md 双处写死「不 commit、不改源码」 |
| R4 | 报告落盘后没人看 | 合并条件里包含「0 blocker」；报告随分支提交，合并后仍可追溯 |
| R5 | 契约写在 §0 但没人执行 | 合并前置条件（第 4 步）里加一句「已附评审报告」 |

回滚：删掉小节与 agent 文件即可，无运行时影响。

## 7. 需要用户拍板（已确认）

1. 报告落盘 → **落盘**，由实现方提交。
2. 自维护 prompt 还是复用 rpiv skill → **自维护轻量 agent**，两套不并存。

## 8. 执行记录

### 实际改动

| commit | 内容 |
|---|---|
| 本文档 | `docs(scope)` |
| AGENTS.md | §0 新增「实现完成后的评审（子智能体）」小节；第 4 步合并前置条件补一条「评审报告已提交、0 blocker」 |
| `.pi/agents/software-review.md` | 新增：frontmatter（`name` / `description` / `tools` / `isolated`）+ 131 行 prompt |

### 偏差

- prompt 里把「缺测试」的定级直接绑到 `AGENTS.md` §6 的清单（SQL/迁移/图谱/`NULL`/
  持久化/格式兼容 → `blocker`），不留给评审自由裁量。理由是这条仓库已经写成硬要求，
  再让它成为「建议」等于自相矛盾。
- 增加了一节「不要报的」（格式、命名、纯偏好、文档里明确写为非目标的东西），
  否则这类 agent 最常见的失败就是输出 30 条体味把真问题稀释掉。

### 验证

```
grep -n "实现完成后的评审" AGENTS.md          # 87 行，位置在「提交前检查」与 Commit 格式之间
frontmatter 解析：name/description/tools 齐备，body 131 行
cargo check -p ueberneon-material            通过（本次不动代码）
```

「agent 是否被 pi 正确加载」无法用命令验证，依赖运行期注册表；验收方式是下一次
真实任务里跑一轮评审。

### 未做

- 没有加自动钩子强制调用评审（没有可靠的挂点）；目前靠 §0 契约 + 合并前置条件。
- `docs/reviews/` 目录尚未建立，第一份报告落盘时创建。
