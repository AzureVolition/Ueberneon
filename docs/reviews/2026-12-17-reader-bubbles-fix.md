# 阅读气泡底色与会话页签审查

范围 ecf2df5...3775066，包括 eec8b8f、098191c、3775066。依据为 docs/changes/2026-12-17-reader-bubbles.md:35–43。

## Standards

Blocker 0，concern 1。符合 docs/design/ui-design-spec.md:13,24、docs/product/capabilities-spec.md:137–138 及 docs/decisions/0010-reader-in-conversation.md:24。按 AGENTS.md 保留半通。ui_tests.rs 中新测试重复两帧绘制，可选提取辅助函数。本次沿用相邻测试写法。

## Spec

Blocker 0，concern 0。核实 ecf2df5 的 chat.rs:812–833、1055、1260–1270、1922，reading/view.rs:695–706、872–890 和 directory.rs:338–398，与方案基线一致。保留会话概念范围及阅读器文件切换。选区条阻止点击穿透，保证查知识可用。

原底色测试测得 0.13，原页签起点偏移 75 px。修正后深浅主题底色、点击用户气泡、选文查找和宽窄窗口位置测试通过。未进行截图或视觉验收。crapper、dryer、mutator 未安装，未验证。

结论：Standards 1 项可选建议，Spec 0 项发现，无阻断项，双轴通过。
