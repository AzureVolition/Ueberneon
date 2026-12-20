# 对话标题与引用审查

变基后范围为 4d36f82 到 4f1dfe4，原始需求基线为 e114b62。变更文档为 docs/changes/2026-12-19-chat-reading.md。

## Standards

- Blocker 已关闭。初版按消息绑定，跨工具调用的前一段回答找不到末条消息上的材料。按产品规格第 139 行和决策 0011，改为本轮共享来源并汇总漏标（apps/desktop/src/app/chat.rs:190-247、apps/desktop/src/app/citation_links.rs:37-72）。
- Concern 已关闭。旧记录没有编号协议标志时保留展示，点击与渲染使用同一批合法来源。重载测试覆盖跨消息引用、漏标和历史隔离。静态复审通过。

## Spec

- Blocker 已关闭。旧回答中的同号普通文本曾被转成链接。新记录带 inline_numbered，旧记录不补号（apps/desktop/src/app/citation_links.rs:7-26）。旧数组回归断言先失败后通过。
- Concern 已关闭。讨论视图补测点击后停留、移开和重绘耗时，增加标题样式检查。黑闪视觉验收仍待用户确认。复审通过。
- 基线逐句核对通过。分节控件及字号见 e114b62 的 apps/desktop/src/app/dialogue.rs:258-265、294、333-344。提示词和工具说明见 crates/agent/src/chat.rs:308-310、crates/agent/src/tools/material.rs:978-980。来源提取、展示与上下文编号见 apps/desktop/src/app/agent_loop.rs:323-324、apps/desktop/src/app/chat.rs:1482-1502、crates/agent/src/chat.rs:363-364。

## 验证

504 项通过，4 项忽略。工作区检查通过。crapper、dryer、mutator 未安装，三项未验证。

结论为 Standards 和 Spec 均通过，两轴各剩 0 个 blocker、0 个 concern。标题黑闪待人工验证。

## 追加需求审查：回答引用列表折叠

范围为 91ec409 到 8a3bcd3，变更文档第 53 行起。

### Standards

复用会话内折叠状态，保留用户选文，符合 GLOSSARY.md:82-83 和决策 0010。能力按半通登记（docs/capabilities.md:134）。未发现 blocker 或 concern。

### Spec

逐项核对 91ec409 的 apps/desktop/src/app/chat.rs:1161、1211、1492-1500 和 apps/desktop/src/app/dialogue.rs:85、252-265、283、358-360。补齐分节键证据。交互覆盖默认折叠、状态隔离、开合和跳转，未发现漏项或范围扩张。

桌面端 409 项单元测试、12 项集成测试通过，4 项忽略。窄气泡排版待人眼确认。crapper、dryer、mutator 未安装，未验证。

结论为 Standards 和 Spec 均通过，各剩 0 个 blocker、0 个 concern。

## 追加需求审查：删除回答概念快捷按钮

范围为 6649011 到 e5a2aa9。

### Standards

符合产品规格第 139 行，正文后直接处理引用，保留其他目录调用（apps/desktop/src/app/chat.rs:1462-1477、1852）。源码检查覆盖两种文案与标识（apps/desktop/src/app/visual_lints.rs:419-433）。能力证据已同步，维持半通。

### Spec

变更文档第 87 行的三处断言与 6649011 的 apps/desktop/src/app/chat.rs:1465-1491、1492-1504、1879 一致。删除按钮及专用逻辑，保留来源开合与定位。新增检查在原实现失败，改后通过。

桌面端 422 项通过，4 项忽略。视觉间距待人眼确认。crapper、dryer、mutator 未安装，未验证。

结论为 Standards 和 Spec 均通过，各剩 0 个 blocker、0 个 concern。

## 变基后复核（4d36f82 至 682d318）

原三轮并行双轴审查通过。额外并行复审因用量限制未完成，由主审直接复核。

### Standards

冲突处理保留两组能力记录、产品规范和独立测试。工作区检查、格式检查、文档契约和两个改动包测试通过。无新增迁移，未改动 Wiki 读写边界。

### Spec

逐行比较变基前后补丁的增删内容，一致。Wiki 对照阅读、分节交互、正文引用跨消息定位、默认折叠、概念按钮移除回归测试均通过。人工视觉验收仍待确认。

结论为 Standards 和 Spec 均通过，无新增 blocker 或 concern。
