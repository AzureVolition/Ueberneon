---
ticket: T5
map: retro-capabilities
labels: wayfinder:grilling
blocked_by: ['T1-concept.md', 'T2-material.md', 'T3-plan.md', 'T4-invariants.md']
status: closed   # 见文末「结论」
---

# T5 判决：需求是否合理

## Question

拿 T1–T4 的对账结果，逐条判断规格里的需求本身是否合理。

三种结论都要允许：该有但没有（欠账）、有了但没人要（多余）、要法不对（该换个形状）。

## 交付物

`docs/decisions/0001-need-review.md`：每条判定的结论 + 依据 + 代价

## 验收

没有一条判定是「因为已经实现了所以保留」；多余的能力要敢删

## 结论（2026-11-13 关闭）

**需求基本合理，但漏了一条会改写交互形状的需求：对话即工作面。**

判定写入 `docs/decisions/0001-need-review.md`：

- **欠账全做（7 项）**：依据链 / 状态闸门 / 网页获取（DuckDuckGo、Brave Search，配 token）/
  逃生口 / 解析器收口点 / 计划↔证据 / 计划认概念状态
- **形状改三处**：提案从"开关"改成"文本变更提交"（建议/草稿/批注三分）；
  审批在对话内完成，提案页退为审计历史；Agent 从"只能产出提案"升级为 ReAct 工具循环，
  但**写工具只能写草稿**
- **降级五项**：docx / epub / plain_text / 公式识别 / 来源下载；`web_snapshot` 不降级
- **权限切分**：对话（批准但不改状态）｜独立编辑窗口（改字，无状态权）｜右侧工作区（改状态与结构）
- **并发**：乐观并发 + `base_version`；用户编辑永不被覆盖；diff 按"上次对话结束"为基线随消息送出

未解决（留给 T6）：这三块的重构顺序、是否新开 map、以及对话层是改造还是新建。
