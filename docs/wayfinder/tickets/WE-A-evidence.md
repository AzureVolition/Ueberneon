---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: []
---

# A 依据链与材料入口

## Question

概念的"依据"从哪来、怎么被看见？

要回答：`concept_evidence` 怎么建；正文里 `[n]` 怎么呈现与跳转；网页获取（DuckDuckGo /
Brave Search，多 provider、设置里配 token）怎么把结果变成可引用的材料；状态闸门怎么卡住
"没有依据却想变正式"；材料逃生口与解析器收口点怎么补。

## 交付物

- 迁移：`concept_evidence(concept_id, block_id, created_at)`
- 正文 `[n]` 渲染成 chip，点击跳材料对应位置（复用已修好的 `jump_to_page`）
- 设置页新增「网页获取」分区：provider 列表 + token（0600 存、Debug 打码）
- 抓取结果落成 `web_snapshot` 材料（原件文件 + URL + 抓取时间）
- 新建概念默认 `provisional`；转正式需要 ≥1 依据且只能人工
- 材料能"用外部程序打开原件"；解析器选择收敛到一处（`Box<dyn DocumentParser>` + `supports`）

## 验收

建概念 → 网页取依据 → 正文出现 `[1]` → 点开跳材料 → 才能转正式。
另：解析全挂的材料仍能打开原件。
