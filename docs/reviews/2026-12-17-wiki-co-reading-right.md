# 对话历史右侧布局审查

范围为 155243a...dd9d724，含 c75533b 和 dd9d724。依据为 docs/changes/2026-12-15-wiki-co-reading.md:275–283。

## Standards

独立审查重试后完成。Blocker 0，concern 1。AGENTS.md:94 要求现状带源码位置。docs/capabilities.md:144 仅列测试名，已补 apps/desktop/src/app/history.rs:377–412 并保留测试证据。未发现其他规范或可维护性问题。

## Spec

Blocker 0，concern 0。在 155243a 核对 history.rs:342、385–410 和 chat.rs:841–843，方案中关于原布局和按钮的描述与代码一致。宽窗并排、窄窗靠右覆盖，按钮位置不变。测试覆盖右侧位置、遮罩与 Esc 关闭、搜索和切换。额外修改仅同步注释和文档。

桌面包 383 项通过，4 项忽略。视觉未人工验收，crapper、dryer、mutator 未安装，未验证。

结论：Standards 1 项 concern 已解决，Spec 0 项发现，双轴通过。
