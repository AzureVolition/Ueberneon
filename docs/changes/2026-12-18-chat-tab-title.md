# 对话页签与历史标题一致

## 目标与验收

同一会话在重启恢复、从历史打开或切回、发送首问并刷新历史后，页签与历史使用同一标题。长标题允许视觉省略，悬停可读全文。未发送草稿显示「新对话」。多个会话按 ID 独立匹配。

## 现状（路径相对 apps/desktop/src/app/）

- 启动先加载会话再恢复页签（mod.rs:1644、mod.rs:1650），恢复 chat 和旧 agent 页签时写死「对话」（shell/mod.rs:291、shell/mod.rs:296）。
- 历史读取会话标题，空白显示「新对话」（history.rs:155、history.rs:218）。切回已开会话只激活页签（chat_tabs.rs:234）。
- 草稿初始为「新对话」（chat_tabs.rs:403），首问在页签单独截取 14 字符（chat.rs:601）。

## 范围与步骤

仅改 ueberneon-desktop 和相关文档。不改会话命名、历史排序、页签宽度、数据库或迁移。

1. 在 apps/desktop/src/app/ui_tests.rs 添加回归测试，先验证旧实现失败。覆盖两条不同标题的会话恢复、旧 agent、历史切回已有页签、草稿和长首问刷新。
2. 在 apps/desktop/src/app/ 下的 chat_tabs.rs、shell/mod.rs、chat.rs 和必要时 history.rs 统一标题取值。恢复和打开时按 ID 取标题，刷新会话列表时同步已开页签。首问落库前允许临时显示摘要。
3. 更新 docs/capabilities.md 的多对话页签证据和本文进度，完成规范与需求双轴代码审查，记录到 docs/reviews/2026-12-18-chat-tab-title.md。

## 风险与回滚

读取列表失败时保留已有有效标题，避免批量覆盖。用匹配 ID 的断言防止串标题。回滚按逆序撤销本任务实现提交，无数据回滚。

## 验证

运行 cargo fmt -p ueberneon-desktop、cargo check -p ueberneon-desktop、cargo test -p ueberneon-desktop。核对回归测试修复前失败、修复后通过。长标题省略和悬停外观留给用户目测，不截图。

## 待确认与进度

建议空白标题沿用历史的「新对话」，已保存会话保留完整标题。用户已确认。步骤 1 已完成，格式与编译检查通过，旧实现两条回归测试失败，分别复现恢复时标题全为「对话」和长首问被二次截断。

步骤 2 已完成。恢复、打开和历史刷新统一使用会话标题，移除首问单独截短逻辑。列表查询失败保留原列表和标题。同步能力证据，未改数据库。cargo fmt、cargo check 和 cargo test -p ueberneon-desktop --no-fail-fast 通过（401 通过，4 忽略）。现状行号对应基线 8de2566。

步骤 3 已完成。按审查意见分别验证发送后即时更新和刷新纠正过期标题，重跑桌面端全量测试通过。忽略数按各测试目标汇总更正为 4。未做人工视觉验收，建议手动核对长标题省略和悬停全文。
