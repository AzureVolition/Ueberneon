---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: []
status: closed   # 见文末「结论」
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

## 结论（2026-11-13 关闭）

**「正式概念必须有依据」从一句话变成了一条能点的路径。**

- 新概念默认暂定，依据表 `concept_evidence` 落地（外键 + 级联 + 索引）
- 转正式只有一个窗口：`promote_concept`，先数依据再改状态、同一事务；0 依据拒绝
- 晋升只复制候选依据，**不替人转正式**（两条晋升路径都改了）
- 界面：行内状态徽标 + 「依据 N」、行级菜单在**顶层浮层**（点外面关闭、靠边翻转）、
  详情依据列表（点一条跳材料；无页码时只打开材料，不假装第 1 页）
- `capabilities.md`：状态可见与行级菜单两行转 `可用`（用户亲手验），依据与闸门仍 `半通`
  （正向路径还没有 UI 入口：手动挂依据在 A2）

审查抓到两条 P0：菜单「转正式」打的是"当前选中"而不是被点那一行；右键不重载编辑器
会把 A 的正文写进 B。都已修并各自带一条在 bug 形状下会红的回归测试。

**遗留**：Esc 关闭菜单未做；手动挂依据的界面在 A2；新建弹窗与文件夹见 A6。
