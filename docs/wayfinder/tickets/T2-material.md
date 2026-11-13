---
ticket: T2
map: retro-capabilities
labels: wayfinder:task
blocked_by: []
---

# T2 材料尺度：规格节 + 现状对账

## Question

材料尺度里，7 种材料类型各自能走到哪一步？

要逐类型回答：原件怎么保留、解析产出什么、定位方式、阅读路径。今天的实现只有 PDF，
且非 PDF 在导入处直接拒绝——这算「不存在」还是「部分」要写清楚。

## 交付物

- `docs/product/capabilities-spec.md` §2（材料尺度）定稿
- `docs/capabilities.md` 材料分组逐类型一行，含扫描件与网页快照
- 写明解析器收口点的缺口：今天材料服务直接持有 PDF 解析器

> 本次复盘已部分满足本 ticket 的交付物：`docs/capabilities.md` 的对应分组已有首批行。
> ticket 剩下的工作是**逐条复核并补齐空白**，不是从零开写。

## 验收

- 7 种类型在规格里有四格，没有一格是空的
- 「解析不完整必须标记」这条在现状里能验证（部分解析 + 警告）
- 不把定位方式（5 个变体）当成材料类型（7 种）
