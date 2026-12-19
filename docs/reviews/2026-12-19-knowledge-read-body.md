# 知识页阅读空白修复审查

两轴独立审查范围为 `git diff e114b62...9565e5d`。审查后将测试原样移至知识页阅读测试旁，避免与 wiki-inline 分支的文件末尾新增测试冲突。文档依据为 docs/changes/2026-12-19-knowledge-read-body.md。

## Standards

0 blocker，1 concern，通过。原 apps/desktop/src/app/ui_tests.rs:11437–11439 的 debug_bounds 只测父容器，无法证明长文可滚动或正文可见。符合 AGENTS.md:110–117，能力标为半通。已将实际显示和滚动至末尾列为手验项。

## Spec

0 blocker，1 concern，通过。已核实变更文档第 9 行全部基线引用。第 15 行要求「测量正文容器和滚动视口」，测试只量了父容器，无法证明第 5 行「长页能滚动」。未发现越界改动。测试移位后测量见 apps/desktop/src/app/ui_tests.rs:5502。保留手验项。

## 验证边界

原布局长页正文列为 680 × 0 px，变更后为 680 × 802 px。未截图。crapper、dryer、mutator 未安装，三项未验证。

结论为 Standards 1 项，最高 concern，通过。Spec 1 项，最高 concern，通过。两轴均保留滚动和视觉手验。
