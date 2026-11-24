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

## 已定（原 WE-A 合并票的设计，2026-11-13 归档时并入）

- 快照元数据**不新增表**：URL 落 `SourceLocator::Html.url`（抓取、重定向之后的最终地址），
  抓取时间由 `materials.created_at` 表示。将来出现「同一材料多版快照」再开专属表
- 网页快照必须能读：材料页对 `web_snapshot` 列段落（点段落定位高亮），
  不做 HTML/CSS 排版还原——只要文字与段落顺序
- 挂依据的选段规则：抓完按查询词命中数**自动选一段**并允许改选；
  不许把「找依据」变成「读整页再挑」

## 验收

从概念页发起一次网页搜索，选中一条结果，它成为该概念的一条依据，点开能跳到快照原文。
