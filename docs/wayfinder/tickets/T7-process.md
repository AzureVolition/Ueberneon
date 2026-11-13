---
ticket: T7
map: retro-capabilities
labels: wayfinder:grilling
blocked_by: ['T6-refactor.md']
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
