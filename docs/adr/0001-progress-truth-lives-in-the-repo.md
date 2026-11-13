# ADR-0001：进度与决策的真相放在仓库内的 markdown 里

- 状态：接受
- 日期：2026-11-13

## 背景

本仓库此前把进度记在两处：`docs/archive/prd-v1-alignment.md` §六（109 行 ✅）与
`docs/archive/refactor-plan.md`（18 个 ✅，含 §13 那份「当前下一步」表）。而 §六 的对照对象
`产品与技术总体设计文档 V1.0` **不在仓库里**，所以那份进度表本质是对一个仓库外文档的 diff。

结果是：用户无法回答「AI 设置能不能用」，直到亲手点了一次才发现整条链路不通。

## 决定

1. 进度的唯一权威是 `docs/capabilities.md`（状态词由两个二值问推导，见该文件）；
2. 未决事项的路线图是 `docs/wayfinder/` 下的本地 markdown map 与 tickets；
3. 判决结论落 `docs/decisions/`；
4. 三者都进 git，与代码一起被 review、被提交、被追溯。

## 为什么不选 GitHub Issues

仓库有可用的 `gh`（`AzureVolition/ueberneon`），Issues 还能原生表达 blocking 关系、
visualize frontier。放弃它是有代价的：frontier 不再有可视化 UI。

放弃的理由是 `AGENTS.md` 的那条规矩——改动必须有 commit、文档必须和代码一起可追溯。
把进度真相搬到仓库外，就等于再造一处双真相：issue 一关，`git log` 里什么都没有，
半年后没人能把「当时为什么这么判」对回来。这是这次复盘要消灭的病本身。

## 代价与边界

- frontier 靠文件头的 `blocked-by` 表达，需要一条命令列出来；
- 单人 + 中文 + 本地优先的使用方式下，这个代价可接受。

## 什么情况下该推翻它

- 出现第二个协作者，且他需要实时看到 frontier；
- 或者 ticket 数量超过一次人工浏览能处理的范围（当前是 7 个）。

推翻时不是「把旧的搬过去」，而是重画：新 tracker 成为唯一权威，`docs/wayfinder/` 归档。
