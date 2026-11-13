---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: ['WE-A1-concept-evidence.md']
---

# A2 网页获取：按需取一份材料

## Question

概念没有现成材料时，依据从哪来？

要回答：搜索 provider 怎么选、token 怎么存；抓回来的网页怎么变成可引用的材料；
它和模型 provider 为什么不共用任务路由。

## 交付物

- 设置页新增「网页获取」分区：provider 列表（DuckDuckGo / Brave Search）+ token
  （0600、Debug 打码、不落 SQLite）
- 抓取结果落成 `web_snapshot` 材料（快照原件文件 + URL + 抓取时间）
- 从概念页发起「找依据」→ 选结果 → 存成材料 → 落成依据

## 验收

从概念页发起一次网页搜索，选中一条结果，它成为该概念的一条依据，点开能跳到快照原文。
