---
ticket: T7
map: retro-capabilities
labels: wayfinder:grilling
blocked_by: ['T6-refactor.md']
status: closed   # 见文末「结论」
---

# T7 判决：流程要不要改

## Question

这套流程（一任务一 worktree、变更文档、plan-review 门禁、状态词对账、证据测试）
在跑完 T1–T6 之后，哪里重了、哪里不够重？

已知的摩擦点：7 个 worktree 各自冷编译；`plan-review` 五轮才到 0 blocker；
证据测试只能在文档层防腐，验不了「能用」。

## 交付物

`docs/decisions/0003-process.md`：保留什么、砍什么、加什么

## 验收

改动必须能指出它挡住了哪个具体故障（例：五轮评审挡住的是四个错的事实引用）

## 结论（2026-11-13 关闭）

**砍计划审查、留代码审查、加质量闸门、分支串行**（详见 `docs/decisions/0003-process.md`）。

- `plan-review` **取消**：实施计划是代码的预言，写作与实现由同一个 agent，审两遍是重复
- `code-review` 保留，Spec 轴**扩一条**：显式核对变更文档里的现状断言，逐句要 `path:line`
- `ub-mode` 三闸门（CRAP / 重复度 / 变异测试）作为第三档；**尚未安装**
- 两条硬规矩：改完必须 `rg` 复核落盘；"修好了"必须附一条在 bug 形状下会红的测试
- 分支串行：一次一条 agent 分支，一个 ticket 一 commit
