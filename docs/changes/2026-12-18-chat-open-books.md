# 对话上下文移除学习者能力状态并加入阅读器书单

## 目标与验收

新请求不再查询或自动附带学习者能力状态，系统提示同步移除相关说明。保留历史消息和旧引用的读取兼容，不删除数据库数据，不改其他模块。

只在用户发送消息时检查本会话阅读器。首次有书、增删书、书名或顺序变化时，随下一条提问附上完整书单。关闭最后一本时明确告知已清空。初始为空、翻页、切换当前书、折叠面板、变化后又恢复原样均不触发。操作本身不发请求。

## 核对过的现状（159357f）

- 命中概念后会查询学习者状态，并可能拼入档案（crates/agent/src/chat.rs:298-320）。系统提示列出档案（crates/agent/src/chat.rs:356），桌面端有对应引用标签（apps/desktop/src/app/chat.rs:1478-1479）。
- 本轮输入去掉首尾空白后作为用户消息写入请求（crates/agent/src/chat.rs:526）。
- 发送时取焦点，材料焦点来自主阅读区（apps/desktop/src/app/chat.rs:548、apps/desktop/src/app/chat_tabs.rs:31-38）。阅读器有页签列表和概念判断（apps/desktop/src/app/reader_state.rs:84、74）。
- 请求按改动、引用、检索三组拼装（crates/agent/src/chat.rs:505-507）。上下文单独写库（apps/desktop/src/app/agent_loop.rs:285），历史只取用户和助手的最近六条消息（apps/desktop/src/app/agent_loop.rs:204、crates/agent/src/chat.rs:511），旧书单不能靠历史自动回放。

## 范围与决策

按用户确认的策略，变化后单次发送。只传材料 ID 和书名，按页签顺序排列。排除概念、其他会话、独立窗口、路径、页码与正文。书名按不可信数据处理。书单只在上下文视图显示，不改用户原话和引用编号。

已确认接受后续追问可能缺少书单的取舍。

## 步骤与文件

1. 单独提交 crates/agent/src/chat.rs 的查询和提示清理，更新 apps/desktop/src/app/agent_loop.rs 的说明。将原有正向测试（crates/agent/src/chat.rs:1596-1626）改为已有分数且命中概念时仍保留 Wiki、排除档案和分数的回归测试。同步能力文档。
2. 在 apps/desktop/src/app/reader_state.rs、chat.rs、mod.rs 提取发送时的有序快照。按会话在内存中保存上次成功值，重启或重建会话视图后首次非空重发。
3. 在 apps/desktop/src/app/agent_loop.rs 和 crates/agent/src/chat.rs 传递并组装独立上下文，复用消息记录，在上下文视图标明书单。成功回答后才确认发送时的快照，失败重试仍带，生成期间的新变化留给下轮。
4. 补充请求、会话隔离与视图测试，同步 docs/product/capabilities-spec.md、docs/capabilities.md，记录验证与审查结果。

## 数据、风险与回滚

不增加迁移。书名会进入模型请求和本地上下文记录。回滚时逆序撤销实现提交，保留已发送记录。单次发送可能使后续指代不清。

## 验证与进度

结合界面状态测试与假模型核对首发、无变化、增删、清空、连续操作、失败重试、发送中变化、重建和跨会话隔离。验证上下文可回看、用户原话不变、未夹带正文。视觉效果由用户判断。

对 ueberneon-agent 和 ueberneon-desktop 分别运行 cargo fmt -p、cargo check -p、cargo test -p，另跑 cargo check --workspace 和仓库交付审查。

用户已确认书单仅变化时发送。步骤 1 移除查询和提示，保留历史引用解码，加入带分数的回归测试。

步骤 2–4 一起交付书单功能。阅读核心只提供材料页签迭代器，由对话层提取快照。书单不参与来源编号，书名经 JSON 转义并加不可信数据围栏。用界面状态测试验证发送时机，用假模型验证真实请求和落库。

审查后补充同一本书在两个对话分别首次发送、切回原会话不重复发送的断言（apps/desktop/src/app/ui_tests.rs:6709）。

## 收尾

已完成全部步骤。实现将快照与请求组装放在同一个功能提交，以便整体回滚。未更改存储结构，未清理历史消息。能力表与决策 0013 已同步。

设置 CARGO_PROFILE_DEV_DEBUG=0 后，两个包的格式、编译、测试与 cargo check --workspace 通过。Agent 82 项、桌面端 397 项通过，4 项按原标记忽略。补充隔离断言后已重跑桌面包。双轴审查通过。crapper、dryer、mutator 未安装，未验证。未连接真实模型，视觉效果待用户确认。

建议在对话中打开一本书并提问，再翻页提问，最后关闭全部材料再提问。上下文应依次显示一条书单、不新增书单、一条清空通知。
