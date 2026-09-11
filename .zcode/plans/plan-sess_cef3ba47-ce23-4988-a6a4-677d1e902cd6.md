## 语义（按你的定义）
快照**只在发送那一刻生成**：滚动 1→5 页不产生任何记录，在第 5 页发送时才生成"当前第 5 页"。快照**落库**，作为 `system` 消息进入历史。书/计划不变，随同一条快照携带、只在变化时才重发。

## 复用现有机制
`ReadingEnvState::update()` 只换内存快照，`take_preamble()` 在发送时序列化并与"上次已发送文本"比较、不同才返回。二者形状已经正确，缺的是：喂 page/selection、在发送前调用 update、以及修两个旧缺陷。

## 改动

**1. 快照带上位置** — `src/book_chat.rs`
- `ReadingEnvSnapshot` 增加 `page: Option<u32>`、`selection: Option<String>`（`from_ids` 初始化 None）。
- `system_message()` 在有值时追加：
  - `当前页码：第 N 页`
  - `当前选中文本（用户说"这段/这里"即指此处）：\n<<<…>>>`（超长截断 ~2000 字符）
- 新增 `ReadingEnvState::update_position(&mut self, page, selection)`：只改易变字段，保留已加载的书/计划，不重新查库。
- 新增 `ReadingEnvState::prime_previous(&mut self, prev: Option<String>)`：从库里已有环境行回填去重基准。

**2. 环境行做成"每对话单例"** — `src/db/metadata/message.rs`
- 新增 `deactivate_env_messages(conn, conv_id, prefix)`：把该对话下**旧的** `【阅读环境】` system 行标为 `compressed`（只留最新一条）。
- 新增 `latest_env_message(conn, conv_id, prefix) -> Option<String>`：取最新一条内容，供去重回填。
- `src/ui/bridge.rs::run_agent_loop`：推送环境 preamble 前先调 `deactivate_env_messages`，保证库里始终只有一条 active 环境行。
- **`mark_compressed_before` 不动**：旧环境行已在写入时被置为 compressed，不再依赖压缩豁免，累积与"重建时整批回载"两个问题一并消失。

**3. 发送时生成快照** — `src/ui/components/reader_panel.rs::send_chat_message`（[:4754](/Users/linjiageng/code/rust/ueberneon/src/ui/components/reader_panel.rs#L4754)）
- 页码取 `current_page()`；若有选区则优先取选区首步所在页。
- 选区文本复用 `selection_translation_input`（[:1296](/Users/linjiageng/code/rust/ueberneon/src/ui/components/reader_panel.rs#L1296)，公式以占位符呈现），截断后放入快照。
- 首次为该对话发送时，用 `latest_env_message` 回填 `previous_message`，消除"重启后把同一环境再发一遍"。
- 之后 `update_position(...)` → `take_preamble()`，只有内容变化才写库。
- 解释/翻译触发的发送跳过位置填充（`send_chat_message` 增加一个开关参数，`on_explain_prompt` 传 false），避免与其用户消息里已有的页码/选区重复。

## 取舍
页码变化时会连书/计划一起重发一小段（同一快照复用的代价），但库里只保留最新一条、且只在变化时重发，冗余有限。书/计划的身份不依赖 `book_chats` 映射，因此无需改动会话创建逻辑。

## 测试
- `system_message`：含页码/选区；selection 为 None 时不含"选中"；超长截断。
- `update_position` + `take_preamble`：位置不变 → None；换页 → Some；同页换选区 → Some。
- `deactivate_env_messages`：插入 3 条环境行后仅最新一条 active，非环境 system 行不受影响。
- `latest_env_message`：返回最新一条内容。

## 验证
- `cargo test --lib` + `cargo check`；release 构建。
- 手动：滚几页后在某一页发送，确认 DB 只在该对话下保留 1 条 `【阅读环境】`、页码正确；问"这一页讲了什么""我选的这段什么意思"确认 agent 直接答得出；重启应用后再发一条，确认不重复注入。