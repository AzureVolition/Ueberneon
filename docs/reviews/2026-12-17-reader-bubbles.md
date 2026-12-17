# 阅读器悬浮气泡审查

审查 c30c293...a8cecc2，包含 0358081、a91e25a、a8cecc2。审查后仅补强测试并同步记录。

## Standards

Blocker 0，concern 2。符合 docs/design/ui-design-spec.md:13 与 docs/product/capabilities-spec.md:138，每会话持有状态，符合 docs/decisions/0010-reader-in-conversation.md:21。能力表按 AGENTS.md 标为半通并保留测试证据。

- 初版仅验证滚动后的气泡状态。已补 PDF 第二页位置对照。
- chat.rs:1063 读取当前交互状态的调用较长。悬停事件在 UI 层区分是否正在讨论，过渡由 BubbleFade 负责。本次保留，后续若增加交互来源可集中处理。

## Spec

Blocker 0，concern 1，与 Standards 第一项重合。用 git show 和 rg 核对基线 c30c293 下 chat.rs:544、915–950、1046–1059，dialogue.rs:18 和 docs/design/ui-design-spec.md:13，原留边、定位和透明度描述与代码相符。未发现超范围改动。

补测 reading_bubbles_follow_reader_and_discussion_events，以四页样本的第二页验证气泡操作前后的页码、缩放和滚动偏移，确认同一滚轮事件在正文上能改变偏移。未截图，实际可读性、遮挡及动效待用户确认。crapper、dryer、mutator 不可用，未验证。

结论：Standards 2 项建议，Spec 1 项建议，无阻断项，双轴通过。
