---
ticket: T1
map: retro-capabilities
labels: wayfinder:task
blocked_by: []
---

# T1 概念尺度：规格节 + 现状对账

## Question

「我只想搞懂一个概念」这条路径，端到端能走到哪一步？

具体要回答：没有材料、没有计划时，能否建概念、能否取到依据、能否问、能否自评、
能否转正式。沿途每一步的状态必须落进 `docs/capabilities.md` 的概念分组。

## 交付物

- `docs/product/capabilities-spec.md` §1（概念尺度）定稿，三问齐全
- `docs/capabilities.md` 概念分组的每一行都有真实证据；「不存在」的行写明缺口
- 记录最容易漏的那一格：「概念优先级 + 按需取依据」是否成立

> 本次复盘已部分满足本 ticket 的交付物：`docs/capabilities.md` 的对应分组已有首批行。
> ticket 剩下的工作是**逐条复核并补齐空白**，不是从零开写。

## 验收

- 规格 §1 每条都能被一句话证伪（「做不到时用户会看到什么」）
- 抽查任意一行证据，`cargo test --test capabilities_evidence` 仍绿
- 若发现规格与实现对不上，写进 `偏移` 列，不改代码
