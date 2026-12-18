# 对话页签标题代码审查

基线 8de2566，审查实现至 86910e4，另复核测试补强。需求依据 docs/changes/2026-12-18-chat-tab-title.md。

## Standards

0 blocker，1 concern 已解决。首次发送后手动刷新可能掩盖即时同步回归。按 AGENTS.md 第 6 节保留原行为契约，在 apps/desktop/src/app/ui_tests.rs:3683 先断言即时更新，再于 3684–3686 注入过期标题验证刷新。

## Spec

0 blocker，0 concern。基线 apps/desktop/src/app/ 下 mod.rs:1644、1650，shell/mod.rs:291、296，history.rs:155、218，chat_tabs.rs:234、403，chat.rs:601 均核实。恢复和切回按 ID 匹配，草稿与空白标题统一，首问不再额外截短。外观待人工确认。

## 验证

格式和编译检查通过，桌面端测试 401 通过、4 忽略、0 失败。crapper、dryer、mutator 未安装，三项未验证。

结论：Standards 通过，1 项已解决。Spec 通过，0 项。
