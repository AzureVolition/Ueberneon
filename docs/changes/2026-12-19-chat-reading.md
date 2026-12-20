# 对话分节、点击反馈与材料引用

## 目标与验收

- 在讨论和阅读气泡里，分节标题比各自正文大一档、加粗，留出段前间距。长标题可读，保留折叠箭头和各视图独立的展开状态。
- 用户反馈点击后约一秒，子标题本身短暂变黑再恢复。验收时单击分节标题应立即切换一次，分别让指针停留和移开，观察至少两秒，标题始终清晰，不短暂变黑。未复现则明确标记未验证。
- 新回答引用材料时，在相应句末显示可点击的 [1]、[2]。例如「甲来自第一段[1]，乙来自另一页[2]。」正文与下方同号来源打开同一材料、同一位置。重复引用复用编号，多来源可并列。切换对话、重启后仍对应。

## 现状核对（基线 e114b62，以下行号均指基线）

- 分节用 disclosure 并附标题提示，按钮使用 xsmall 和 ghost，正文分两档字号（apps/desktop/src/app/dialogue.rs:258-265、294、333-344）。尚未定位黑闪。
- 系统提示禁止正文编号，工具描述也说不必编号（crates/agent/src/chat.rs:308-310、crates/agent/src/tools/material.rs:978-980）。桌面从工具消息提取来源，回答下方按来源索引显示编号（apps/desktop/src/app/agent_loop.rs:323-324、apps/desktop/src/app/chat.rs:1482-1502）。请求上下文另有连续编号（crates/agent/src/chat.rs:363-364）。

## 范围与步骤

1. [x] 在 ueberneon-desktop 的 apps/desktop/src/app/dialogue.rs、ui_tests.rs 建立长短标题、两种视图的回归用例，单独调整分节样式，保持整条回答的折叠控件。
2. [x] 用 GPUI 事件测试覆盖点击、停留、移开和连续折叠，记录事件、重绘耗时和样式变化。先复现再修触发点，在 visual_lints.rs 或交互测试保留能捕捉原问题的断言。只凭布局不判定黑闪消失。
3. [x] 在 ueberneon-agent 的 crates/agent/src/chat.rs、tools/material.rs 和桌面 agent_loop.rs 统一系统提示、工具说明和成功结果。按本轮成功引用分配稳定编号，同材料同块同区间复用，失败不占号。确保模型可见编号与最终列表一致，覆盖并行调用、重试和跨轮隔离。用户选文实际被引用时也需核实位置。
4. [x] 在 chat.rs、dialogue.rs 和相应 Markdown 渲染处让有效标记复用来源跳转。测试流式分片、落库重载、多页、重复编号和无效编号。代码、公式、普通链接和无对应来源的数字不触发跳转。模型漏标时保留来源并提示未标位置，不猜句子。
5. [x] 同步 docs/product/capabilities-spec.md、docs/capabilities.md 和测试证据，按步骤提交并更新本文，交付前做 Standards 和 Spec 审查，记录验证结果。

## 非目标、风险与回滚

不改历史回答、不迁移数据库、不重做检索或阅读器。防止混用请求编号和材料编号、重复渲染造成闪动、标题挤压气泡。按逆序 revert 对应提交，保留用户数据和原来源入口。

## 验证

- 对 ueberneon-agent 和 ueberneon-desktop 分别执行 cargo fmt -p、cargo check -p、cargo test -p，另跑 cargo check --workspace。
- cargo test -p ueberneon-desktop --test capabilities_evidence
- cargo test -p ueberneon-desktop --test docs_hygiene
- 人眼确认标题层次与黑闪，试点两页不同来源并重启复查。不截图。

## 实施进度（代码行号对应 4f1dfe4）

建议正文编号可直接跳转，仅对新回答建立句级对应。已确认变黑范围为子标题本身，用户已确认实施。

- 步骤 1–2 同一控件完成。分节改用可换行的加粗标题，去掉原按钮样式与延迟提示（apps/desktop/src/app/dialogue.rs:358-379）。section_titles_show_full_text_without_delayed_overlays 在旧版提示处失败。事件测试检查两个视图和两秒内的折叠状态。没有像素证据，黑闪原因与消失情况未验证。

- 步骤 3 完成。成功工具结果分配编号，按编号恢复顺序（crates/agent/src/chat.rs:633-658）。两条编号测试在旧实现分别因缺号和乱序失败，改后 agent 包检查与测试通过。

- 步骤 4 完成。用与渲染器相同的 markdown 库识别正文位置（apps/desktop/src/app/citation_links.rs:74-145）。保留原始分节偏移和模型原文，流式期间编号为普通文字，回答落库后才绑定来源（apps/desktop/src/app/dialogue.rs:287-313、apps/desktop/src/app/chat.rs:230-247）。正文与卡片共用跳转，缺号卡片显示“正文未标位置”（apps/desktop/src/app/chat.rs:1510-1516、1558-1587）。用户选文的定位行附材料 ID，避免重名歧义（apps/desktop/src/app/chat_quotes.rs:32）。多页持久化测试重开服务后模拟点击分节内 [2]，通过。未对历史消息补写编号。

- 审查修正：只为新回答的来源序列化 inline_numbered 标记，同一用户问题下的多段回答共用编号表，末段卡片汇总漏标（apps/desktop/src/app/citation_links.rs:7-72、apps/desktop/src/app/chat.rs:190-247、663-665）。旧版本在“旧数组[1]”断言失败，修正后重开及点击测试通过。没有修改数据库结构。

- 交互补测：讨论视图收起后停留、展开后移开，分别在 0、500、1000、2000 毫秒检查。8 次测试窗口重绘为 5.67–35.42 毫秒。源码检查标题字色固定、无交互背景和延迟提示（apps/desktop/src/app/ui_tests.rs:9558-9595、apps/desktop/src/app/visual_lints.rs:398-416）。耗时仅代表该次测试，黑闪视觉验收待用户确认。

## 收尾

- Standards 和 Spec 初审问题均已修正，复审通过。报告见 docs/reviews/2026-12-19-chat-reading.md。
- 两个包的 fmt、check、test 和 cargo check --workspace 通过。Agent 84 项通过，桌面 408 项单元测试及 12 项集成测试通过，4 项忽略。包括 capabilities_evidence 和 docs_hygiene。
- 未做人工视觉验收及线上模型试答。模型漏标会明确提示，未自动推断句子。建议试读一条带长标题和两页引用的新回答，检查标题点击后一秒的颜色、引用页码和高亮。历史记录不回填。

## 追加需求：回答引用列表默认折叠（已确认）

### 目标与验收

- 讨论和阅读气泡中，每条有来源的 Agent 回答默认只显示「▸ 引用（3）」一行，数字取该回答的实际来源数。点击展开为「▾ 引用（3）」并显示原列表，再点收起。无来源不显示入口。
- 每条回答、每种视图独立切换。折叠列表不改变回答和分节状态，不影响正文 [1] 的跳转。展开后点来源仍打开同一处。旧回答也支持折叠。
- 用户提问所附的选文和输入框中的待发送引用保持原样。不改模型提示、编号、历史数据或数据库，不跨重启保存展开状态。

### 核对与实现步骤

以 91ec409 为追加需求基线。两条渲染路径都调用 message_row（apps/desktop/src/app/chat.rs:1161、1211），非空来源直接列出，用户选文与回答共享入口（apps/desktop/src/app/chat.rs:1492-1500）。回答与分节的状态按视图和消息区分（apps/desktop/src/app/dialogue.rs:85、252-265、283、358-360）。

1. [x] 在 ueberneon-desktop 的 apps/desktop/src/app/ui_tests.rs 补交互测试，先验证旧版缺少折叠入口。覆盖空列表、默认隐藏、连续开合、跨回答与跨视图隔离、用户选文不隐藏、收起时正文跳转及展开后来源跳转。
2. [x] 在 apps/desktop/src/app/chat.rs 和 dialogue.rs 使用独立的列表状态键，只在展开时构建回答来源列表。同步 docs/product/capabilities-spec.md 和 docs/capabilities.md。
3. [x] 执行 cargo fmt -p ueberneon-desktop、cargo check -p ueberneon-desktop、cargo test -p ueberneon-desktop，双轴审查并记录结果。人工确认列表开合和窄气泡排版，不截图。

### 风险、回滚与决策

防止复用状态键导致开合联动、隐藏选文或阻断跳转。按逆序 revert 本次增量提交即可回滚。已确认仅折叠回答下方的来源列表。

### 追加需求实施记录（代码行号对应 8a3bcd3）

- 默认隐藏的断言在旧实现失败。新增引用开关使用独立的视图和消息键，收起时跳过来源列表构建（apps/desktop/src/app/dialogue.rs:270-286、apps/desktop/src/app/chat.rs:1492-1504）。
- 两项定向测试通过。先收起列表点击正文 [2] 定位第二页，再在阅读气泡展开点击首条定位第一页（apps/desktop/src/app/ui_tests.rs:11815-11873）。另测开合、跨视图与跨回答隔离、分节状态、空列表及用户选文（apps/desktop/src/app/ui_tests.rs:11887-11966）。
- 桌面端 fmt、check、test 通过，共 421 项通过，4 项忽略。双轴审查通过。未做窄气泡视觉验收，建议手动检查多来源换行和连续开合。

## 追加需求：删除回答下方的概念快捷按钮（已确认）

### 目标、范围与验收

删除回答正文与引用列表之间的整个概念快捷按钮，涵盖“打开概念目录”和“查看相关概念”两种文案。回答无引用时也不留按钮或占位。有引用时，正文下方直接显示默认收起的引用入口。保留其他概念目录入口、用户选文、来源卡片和正文编号跳转。仅涉及 ueberneon-desktop，无数据或迁移改动。

### 现状与计划

基线 6649011 的同一按钮按关联概念数量切换文案和操作（apps/desktop/src/app/chat.rs:1465-1491），随后单独渲染引用列表（apps/desktop/src/app/chat.rs:1492-1504）。另一处概念目录调用位于 apps/desktop/src/app/chat.rs:1879。

1. [x] 在 apps/desktop/src/app/visual_lints.rs 补回答区域源码检查，验证原按钮会触发失败。
2. [x] 从 apps/desktop/src/app/chat.rs 的 message_row 删除该按钮、专用关联概念收集和点击处理。同步 docs/product/capabilities-spec.md、docs/capabilities.md 及证据行号。
3. [x] 对 ueberneon-desktop 跑 cargo fmt -p、cargo check -p、cargo test -p，覆盖引用开合、跳转和概念目录其他入口，双轴审查。空白间距由用户目视确认。

### 风险、回滚与决策

避免误删其他入口或影响引用。可单独 revert 本次实现提交。已确认删除整个按钮，包括仅关联一个概念时的形态。

### 删除按钮实施记录

- 新增源码检查在原实现因“打开概念目录”失败（apps/desktop/src/app/visual_lints.rs:419-433）。
- 删除按钮的两种文案、关联概念收集与专用点击处理。正文后直接判断是否显示来源，其他目录调用保留（apps/desktop/src/app/chat.rs:1462-1477、1852）。
- 桌面端 fmt、check 和 test 通过。410 项单元测试和 12 项集成测试通过，4 项忽略。双轴审查通过，未做视觉间距验收。建议在讨论视图分别查看有来源和无来源的回答。

## 合并前验证

经用户确认，将 14 个提交变基到 4d36f82。保留主线 Wiki 对照阅读及本次回答、引用相关测试。变基后 cargo check --workspace、两个改动包的格式检查和测试通过，514 项通过，4 项忽略。未进行人工视觉验收。
