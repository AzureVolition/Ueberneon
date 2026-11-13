---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: []
---

# B 提案模型：从开关到提交

## Question

提案怎么从"payload + 批准/拒绝"变成"一次文本变更提交"？

要回答：Agent 建议、你的草稿、批注三份怎么存；乐观并发怎么用 `base_version`；审批应用的是
哪一版；冲突时 agent 怎么重读重改。

## 交付物

- `change_proposals` 扩出 `draft`（你的草稿）与 `comments`（带行号批注），保留 `payload`
- `apply_proposal` 语义改为"应用草稿"，`base_version` 冲突时拒绝并要求重读
- 界面能显示「Agent 建议 → 你改成」

## 验收

提案页能显示三份东西的差异；应用的是你改过的那一版；冲突时不覆盖你的编辑。
