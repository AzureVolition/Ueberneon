---
map: retro-capabilities
labels: wayfinder:map
created: 2026-11-13
---

# 复盘：拿回对项目的判断力

> 本地 markdown tracker（见 `docs/adr/0001-progress-truth-lives-in-the-repo.md`）。
> 每张 ticket 的 `blocked_by` 写在文件头；无依赖的 ticket 可以并行。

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
- **`待你拍板` 视图的具体形状**：它聚合三样东西，但要不要按时间排序、要不要分栏，还没想清
- **「当前页」到底归谁**：是 `WorkspaceView` 上的一个字段（跳转命令 + 衍生值两种身份，
  已经因此产生「页码瞬跳又回退」的 bug），还是纯滚动位置的衍生值、跳转直接改滚动位置？
  两种修法代价不同，取决于要不要保留「无滚动条也能跳页」这条路径
- **模型配置的真实连通性**：只能人点，属于 T4 的尾巴

## Out of scope

- 多人协作与权限：产品定位是单人本地优先
- 云端同步：本地优先是红线
- 全自动建库：导入不等于建成 Wiki
