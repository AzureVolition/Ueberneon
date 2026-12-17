# 阅读器书单与学习者状态审查

基线 159357f，代码终点 fdd26e2。按 git diff 159357f...HEAD 审查，另复核文档与测试补丁。

## Standards

按 AGENTS.md、产品规格、ADR 0001 及决策 0013 核对。初审 blocker 1 项，能力表和决策缺少行号，7b183c1 已补齐并通过复核。阅读器状态访问链较短，材料筛选归阅读核心，无需再加转发方法。剩余 blocker 0，concern 0。

## Spec

基线核对通过。159357f 的 crates/agent/src/chat.rs:298-320、356、505-511、526、1596-1626 分别对应档案查询、提示、分组及历史、用户原话和旧测试。apps/desktop/src/app/chat.rs:548、1478-1479，chat_tabs.rs:31-38，reader_state.rs:74、84 和 agent_loop.rs:204、285 对应焦点、旧引用、页签、历史筛选与落库。

初审 concern 1 项，原隔离测试先清空书单，不能检出共用发送记录。fdd26e2 补充同书跨会话测试，复核通过。剩余 blocker 0，concern 0。

## 验证

格式、两包检查、工作区检查通过。两包 479 项通过，4 项忽略。文档契约测试通过。未安装 crapper、dryer、mutator，三项未验证。视觉效果未验证。

结论：Standards 通过，Spec 通过，无未解决问题。
