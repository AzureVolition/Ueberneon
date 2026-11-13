---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: ['WE-A1-concept-evidence.md']
---

# A3 正文里的 [n] 引用

## Question

依据怎么写进正文、怎么点开？

要回答：正文里 `[n]` 的编号规则；渲染成 chip 之后点击跳到材料的哪一页/哪一段；
页面侧栏怎么列依据；Markdown 不自包含这件事怎么在界面上说清。

## 交付物

- 正文 `[n]` 渲染成 chip（与 Agent 回复的引用同一套交互）
- 点击 chip → 打开材料并跳到对应位置（复用 `jump_to_page`）
- 页面侧栏列出该页所有依据（材料标题 + 页码 + 原文片段）
- 解析器选择收口点（`Box<dyn DocumentParser>` + `supports`）与材料逃生口一并收在这里

## 验收

打开一个带依据的 wiki 页 → 正文出现可点的 `[1]` → 点它跳到材料第 42 页 → 侧栏能看到这条依据。
