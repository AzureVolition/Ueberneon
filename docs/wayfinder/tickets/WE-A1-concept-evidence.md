---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: []
---

# A1 概念的依据与状态闸门

## Question

一个概念"凭什么"是正式的？

要回答：依据存在哪（`concept_evidence`）；新建概念为什么默认是暂定；转正式要满足什么、
谁来做；状态在界面哪里看得见；晋升候选时依据怎么跟着过来。

## 交付物

- 迁移 `0011_concept_evidence.sql`：`concept_evidence(concept_id, block_id, created_at)`
  + 指向 `concepts` / `document_blocks` 的外键 + `block_id` 索引
- 新建概念默认 `provisional`（今天写死 `Active`）
- 转正式：`promote_concept(concept_id)`，要求 ≥1 条依据且只能人工触发
- 晋升候选时把 `candidate_evidence` 复制成 `concept_evidence`
- 知识空间与概念详情显示状态徽标与依据条数；转正式按钮在 0 依据时不可点并说明原因

## 验收

建概念 → 状态是「暂定 · 0 条依据」→ 转正式按钮点不动且说明原因 →
（晋升一个带证据的候选后）依据变成 1 → 可以转正式 → 变成「正式」。
