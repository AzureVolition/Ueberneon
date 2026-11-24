---
map: retro-capabilities
labels: wayfinder:map
created: 2026-11-13
---

# 复盘：拿回对项目的判断力

> 本地 markdown tracker（见 `docs/adr/0001-progress-truth-lives-in-the-repo.md`）。
> 每张 ticket 的 `blocked_by` 写在文件头；无依赖的 ticket 可以并行。

> **状态：已完成（2026-11-13）。** T1–T7 全部关闭，三项判断落在
> `docs/decisions/0001-need-review.md`、`0002-refactor.md`、`0003-process.md`。
> 后续工作见 `docs/wayfinder/wiki-evidence.md`。

## Destination

一份能支撑三项判断的证据集：① 仓库内的目标能力规格（`docs/product/capabilities-spec.md`）
② 现状对账（`docs/capabilities.md`，5 个状态字面值 + 偏移列）③ 每项判断的结论与代价，
含流程本身是否要改（`docs/decisions/`）。

三项判断：**是否要重构 / 需求是否合理 / 流程要不要变**。

## Notes

- 词义以 `GLOSSARY.md` 为准；「提案」只指文本变更提交，不指状态变更
- 状态词由两个二值问推导，见 `docs/capabilities.md` 的推导表，不得自选
- 取证类 ticket 只写文档，不写代码；任何代码动作都归 T6 判决之后再开新 map
- 一个 ticket 一个 worktree、一个分支；合并必须等用户明确说「合并」
- 亲手验证只有用户能做；agent 写完最多把状态标到 `半通`

## Decisions so far

- [T7 流程要不要改](../decisions/0003-process.md)：砍掉 `plan-review`（计划即代码的预言），
  保留 `code-review` 并让它核对文档里的现状断言；`ub-mode` 三闸门未装；分支串行
- [T6 是否重构](../decisions/0002-refactor.md)：要重构，四块 A 依据链 → B 提案模型 →
  C 对话层 → D 布局与权限；不重写 `app/mod.rs`；阻断项是存量概念的回填策略
- [T5 需求是否合理](../decisions/0001-need-review.md)：需求基本合理，但漏了「对话即工作面」；
  欠账 7 项全做、形状改 3 处、降级 5 项；权限切分为 对话 / 编辑窗口 / 状态工作区 三层
- [T1 概念尺度](tickets/T1-concept.md)：断在依据——建概念零依据直给 `active`，
  取依据无路径，转正式既无表也无入口；「概念优先」实际是「先去材料尺度取依据」
- [T2 材料尺度](tickets/T2-material.md)：只有 PDF 走得通；三类缺口要分开——
  类型（6 种全无解析）、机制（解析器选择没有收口点）、逃生口（打不开原件）
- [T3 计划尺度](tickets/T3-plan.md)：骨架扎实（依赖成环拒绝、进度不存储），缺的是
  计划 ↔ 知识状态、任务完成 ↔ 学习证据两条横线
- [T4 横切不变量](tickets/T4-invariants.md)：10 条里 4 条不成立，其中依据规则 / 状态闸门 /
  提案边界三条同源——都指向「正式知识凭什么成立」

- [状态词的判定契约](../../docs/capabilities.md)：5 个字面值由「跑通了吗 / 有偏移吗」推导，
  留痕写了没跑通就必须降级；证据只认四种形态，测试只扫 `capabilities.md`
  （计划：`docs/changes/2026-11-13-retro-capabilities.md` §3.5）
- [进度真相进仓库](../../docs/adr/0001-progress-truth-lives-in-the-repo.md)：放弃 GitHub Issues，
  换 frontier 不可视化（ADR-0001）
- [提案的边界](../../docs/changes/2026-11-13-retro-capabilities.md) §3.6：提案只改文本、
  不改状态；三份东西（Agent 建议 / 你的草稿 / 批注）分开存
- [概念的状态闸门](../../docs/changes/2026-11-13-retro-capabilities.md) §3.6：正式概念必须有依据，
  只能人手动转；提案创建的概念只能是暂定

## Not yet specified

- **`app/mod.rs` 8930 行的拆分**：值不值得拆、按什么切，取决于 T6 的判决
- **`#[capability("id")]` 反向标注**：如果 `capabilities.md` 开始腐烂（证据与代码频繁不同步），
  就改成代码侧标注、文档只引用 id；那要动 27 行表格 + 全仓库加标注
- **提案的批注数据结构**：批注挂在哪一行、行号怎么随正文变化重定位
- ~~**`待你拍板` 视图的具体形状**~~ 已舍弃（2026-11-24）：三样东西各有入口，不做聚合
- **「当前页」到底归谁**：是 `WorkspaceView` 上的一个字段（跳转命令 + 衍生值两种身份，
  已经因此产生「页码瞬跳又回退」的 bug），还是纯滚动位置的衍生值、跳转直接改滚动位置？
  两种修法代价不同，取决于要不要保留「无滚动条也能跳页」这条路径
- **模型配置的真实连通性**：只能人点，属于 T4 的尾巴

## Out of scope

- 多人协作与权限：产品定位是单人本地优先
- 云端同步：本地优先是红线
- 全自动建库：导入不等于建成 Wiki
