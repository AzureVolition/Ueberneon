---
ticket: T6
map: retro-capabilities
labels: wayfinder:grilling
blocked_by: ['T5-need.md']
---

# T6 判决：是否要重构

## Question

拿 T5 的结论，判断要不要重构、重构哪里。

候选（都来自这次对账）：概念依据表、状态闸门、非 PDF 材料与解析器收口点、网页快照、
逃生口、提案三分、`app/mod.rs` 8930 行、提案六扇门。

## 交付物

- `docs/decisions/0002-refactor.md`：做什么、按什么顺序、每项的代价
- 若结论是「重构」，为新工作另开一张 wayfinder map（本 map 到 T7 结束）

## 验收

每项决定都写了「不做会怎样」；没有一项是「顺手一起做」
