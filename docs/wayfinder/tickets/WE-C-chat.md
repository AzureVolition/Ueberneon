---
ticket: WE
map: wiki-evidence
labels: wayfinder:task
blocked_by: ['WE-B-proposal.md']
---

# C 对话层：ReAct 与可操作产物

## Question

agent 怎么在对话里和你一起改 wiki？

要回答：ReAct 工具循环怎么跑（工具集合有穷，写工具只写草稿）；产物卡片长什么样；
"上次对话结束至今的 diff"怎么随消息送出；在对话里怎么批准。

## 交付物

- 对话搬到 Agent 工作区页（全宽，左侧会话列表），侧栏保留精简对话
- 工具循环：读（概念/页面/材料/学习者状态）+ 写草稿；每步产出可审的产物
  （2026-11-13 现状：循环**用老的**，已抽成 `crates/agent-loop` —— 桌面端由
  `apps/desktop/src/app/agent_loop.rs` 驱动，注册 `WebSearch` + `WebFetch` 两个只读工具；
  审批、事件、取消、工具结果回灌都在老 `running.rs` 里。C 票剩下的是
  **读知识 / 写草稿**的工具集、产物卡片、对话内撤销这三件）
- 产物卡片：diff / 概念草案 / 计划骨架，可批注、可批准
- 用户发消息时附带"上次对话结束至今的 diff"

## 验收

一个 step 里让 agent 改两处 wiki，你中途改一处它能看见，你否决一步它继续。
