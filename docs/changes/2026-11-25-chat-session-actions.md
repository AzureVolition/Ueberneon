# 会话右键菜单：删除对话 / 从某一轮分叉

日期：2026-11-25
分支：`agent/ui-chat-tabs`（叠在未合并的上一支上，见 D8）
worktree：`.worktrees/ui-chat-tabs`
来源：用户「增加删除对话功能；去掉对话删除某一轮功能；加一个对话 fork；对话列表右键唤出操作栏，里面有删除和 fork」

## 0. 一句话

**删的粒度从「一轮」抬到「整个对话」，分叉代替了原来"毁掉历史"的冲动：右键会话 → 删除或 fork，fork 锚在某一轮，被分叉的那段原样留在原对话里。**

## 1. 现状（逐条 `rg` 核过）

| # | 事实 | 位置 |
|---|---|---|
| S1 | 会话列表在左侧导航渲染，每行只有 `on_click`，无任何操作入口 | `apps/desktop/src/app/shell/navigation.rs:105`、`:149` |
| S2 | 「删除这一轮」链路完整存在：挂件 → 上膛字段 → `delete_chat_round` → `Store::delete_round` | `apps/desktop/src/app/mod.rs:6150`、`:884`、`:3206`、`crates/storage/src/store.rs:3963` |
| S3 | 存储层没有「删整个会话」的方法；只有清空消息的 `clear_session` | `crates/storage/src/store.rs:4066` |
| S4 | `agent_messages.session_id` 是 `ON DELETE CASCADE`，连接开了 `PRAGMA foreign_keys=ON` → 删会话行自动带走消息 | `migrations/0004_agent_workspace.sql:23`、`crates/storage/src/sqlite.rs:12` |
| S5 | `agent_sessions(material_id)` 有唯一索引（非空时）；`new_chat_tab` 建会话本来就传 `None` | `migrations/0004_agent_workspace.sql:18`、`apps/desktop/src/app/mod.rs:3239` |
| S6 | 右键菜单已有现成做法：行级 `on_mouse_down(Right)` + 顶层浮层（概念行） | `apps/desktop/src/app/mod.rs:4384`、`apps/desktop/src/app/pages/knowledge.rs:317`、`apps/desktop/src/app/shell/mod.rs:1053` |
| S7 | 关页签会重算激活页签并落偏好，删会话可复用它 | `apps/desktop/src/app/shell/mod.rs:882`、`:911` |
| S8 | 「一轮」的边界判定只在一处：回退到该轮 `user`，往前带上 `request`，到下一个 `request`/`user` 之前 | `crates/storage/src/store.rs:3963` |
| S9 | 轨迹分组函数 `chat_rounds` 只产展示用的 `TraceRound`，不带消息 id，**不能**直接当分叉锚点用 | `apps/desktop/src/app/mod.rs:7682` |
| S10 | 会话正在生成时有 `chat_busy()` | `apps/desktop/src/app/mod.rs:3037` |

## 2. 拍板

| # | 问题 | 决定 | 理由 |
|---|---|---|---|
| D1 | fork 粒度 | **从某一轮分叉**：复制会话开头到该轮结束，之后的轮次不进新会话 | 用户明确要"从某一轮分叉"；分叉是删一轮的替代品，必须能指到"从哪儿开始不同" |
| D2 | 血缘 | **纯复制**，不加 `forked_from` 列、不加 migration | 用户选"纯复制"；不猜以后要不要做分支对比 |
| D3 | fork 标题 | `原标题 · 分支`（可再叠加） | 列表靠名字就能看出这是分支 |
| D4 | 删除确认 | 菜单里点「删除对话」→ 原地变成「再点一次确认删除（N 条消息）」→ 再点真删 | 与概念行菜单、原「删除这一轮」同一套上膛手势，不引入 modal |
| D5 | 删完页签 | 关掉指向它的所有页签；删的若是当前对话，切到剩下还在的对话页签，一个都没有就显示「还没有对话」空态（不自动新建） | 自动新建会留下空会话，正是列表里「空」标记想避免的噪音 |
| D6 | 「删除这一轮」删到哪层 | UI + 上膛字段 + `delete_chat_round` + `Store::delete_round` + 两条测试一起删 | `rg` 确认无其它调用方；留着没人调的写接口是陷阱，测试还会继续把"按轮删"当契约 |
| D7 | 入口 | 会话行：右键 + 悬停可见的「⋯」；对话内每轮提问行：原来的「删除这一轮」位置换成「从这里分叉」 | 右键在触控板上不显眼；删一轮的位置正好是"从这里分叉"的语义位置 |
| D8 | 在哪开工 | 继续在 `.worktrees/ui-chat-tabs` 同一分支叠 | 会话列表本身还没合进 `main`，拆树只会多出"先合哪支"的问题 |
| D9 | 复制的时间戳 | 保留原 `created_at`，只把新会话的 `updated_at` 打成 now | 消息顺序靠 `ORDER BY created_at, rowid`（`crates/storage/src/store.rs:4045`），重打时间戳等于把顺序正确性押在插入循环上 |
| D10 | 列表菜单的 fork 锚点 | **最后一轮**（等价于整段复制） | 列表只能表达"对这个会话做什么"，说不出第几轮；两个入口于是是同一次操作的粗/细粒度 |
| D11 | 分叉点落在哪 | 锚点是该轮的 `user` 消息 id；切点 = 该轮结束（下一个 `request`/`user` 之前） | 沿用 S8 的边界判定，从"删"改成"截"；保证 tool 调用与结果永远成对进新会话 |
| D12 | 正在生成时 | 该会话的 fork 置灰（`chat_busy()`，S10）；空会话（无轮次）fork 只给状态栏提示，不建新会话 | 没落库的轮次分出去是半截对话；空对话复制出空对话只添噪音 |

## 3. 范围

**做**：

1. `Store::delete_session(id)`：删会话行，返回连带删掉的消息数（CASCADE）
2. `Store::fork_session_at(id, anchor)`：截取到该轮结束、复制进新会话（标题 `原标题 · 分支`），返回新会话 id；锚点不存在或没有轮次返回 `None`
3. 删掉 `Store::delete_round` 及其测试
4. 会话行右键 + 「⋯」→ 顶层菜单浮层：删除对话（二次点击）/ 从这里分叉（列表入口 = 最后一轮）
5. 对话内每轮提问行：「从这里分叉」（替换「删除这一轮」，去掉上膛）
6. 删除时关页签、清 `chat_tabs`、回退激活对话、重读会话列表、落偏好
7. `docs/capabilities.md` 新增一行「会话操作（删除 / 分叉）」，并更新「多对话页签」行的证据

**不做**：

- `forked_from` 血缘、分支对比 / 合并 / 重命名分支
- 撤销删除（仍是硬删）
- 分叉时复制 `citations_json` 以外的派生状态（没有这种东西）
- 会话置顶 / 搜索 / 分页

## 4. 计划步骤（一步一个 commit）

| 步 | commit | 内容 | 验证 |
|---|---|---|---|
| 1 | `docs(scope): 会话删除与分叉的变更计划` | 本文件 | — |
| 2 | `feat(storage): 删整个会话、从某一轮分叉` | `delete_session`、`fork_session_at`，删 `delete_round` 与其测试 | `cargo test -p ueberneon-storage` |
| 3 | `refactor(desktop): 去掉对话里「删除这一轮」` | 摘挂件 / 上膛字段 / `delete_chat_round` / 桌面测试 | `cargo test -p ueberneon-desktop` |
| 4 | `feat(desktop): 会话右键菜单（删除 / 分叉）` | `open_chat_menu` + `session_menu_overlay` + 删除流程 + 列表 fork | 桌面测试 |
| 5 | `feat(desktop): 对话里「从这里分叉」` | 每轮提问行的分叉入口，锚点是该轮 | 桌面测试 |
| 6 | `docs: 能力表补会话操作` | `capabilities.md` | `cargo test -p ueberneon-desktop --test capabilities_evidence` |

## 5. 涉及的文件 / crate

| 文件 | 改动 |
|---|---|
| `crates/storage/src/store.rs` | +`delete_session` +`fork_session_at`；−`delete_round`；测试 −1 +3 |
| `apps/desktop/src/app/mod.rs` | −`chat_delete_armed` / `delete_chat_round` / 「删除这一轮」挂件；+ `chat_menu` / `chat_menu_at` / `chat_delete_armed_session`、`open_chat_menu`、`delete_chat_session`、`fork_chat_at`、「从这里分叉」挂件、两层桌面测试 |
| `apps/desktop/src/app/shell/navigation.rs` | 会话行加 `on_mouse_down(Right)` 与 `⋯`；+ `session_menu_overlay` |
| `apps/desktop/src/app/shell/mod.rs` | 顶层挂 `session_menu_overlay`（与 `row_menu_overlay` 并列） |
| `docs/capabilities.md` | 新增一行 + 更新一行证据 |

**无 migration**：D2 不加列，D4 的 CASCADE 已在 `0004`。

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 删会话是不可撤销的（硬删） | 菜单内二次确认；错误信息写进状态栏；回滚 = `git revert` 本组 commit（数据回不来，故确认必经） |
| fork 复制后两段对话看似重复 | 标题带 `· 分支`；列表按 `updated_at` 排序，新分支在最前 |
| 删掉 `Store::delete_round` 可能打断未合并分支上的调用方 | 已 `rg`：唯一调用方是 `apps/desktop/src/app/mod.rs:3206` 与被删的两条测试 |
| 分叉边界写错会切出半截 tool 配对 | 复用 S8 的边界判定；测试断言"tool 调用与结果成对、且第二条消息是下一轮的 `request`" |
| 删的会话正好在 `chat_tabs` 里正在生成 | 删除前 `chat_busy()` 拦下并提示"先停止生成" |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
cargo fmt -p ueberneon-storage -p ueberneon-desktop
cargo test -p ueberneon-storage
cargo test -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test -p ueberneon-desktop --test capabilities_evidence
```

要写的新测试（"修好了"必须有会在 bug 形状下变红的断言）：

| 测试 | 断言 |
|---|---|
| `forking_copies_rounds_up_to_the_anchor` | 两轮 + tool 配对；在第一轮锚点分叉 → 新会话 5 行、原会话 8 行不变、`created_at` 逐个相同 |
| `forking_at_an_unknown_anchor_returns_none` | 锚点不存在 / 空会话 → `None`，库里不多出会话 |
| `deleting_a_session_takes_its_messages_with_it` | 删后会话消失、消息 0 行；另一个会话完好 |
| `deleting_a_conversation_closes_its_tab_and_falls_back` | 页签消失、`chat_sessions` 里没有它、激活对话落到另一个对话页签 |
| `fork_menu_action_opens_a_tab_with_the_copy` | 新页签 + 新会话 id ≠ 原 id、消息数 = 轮次截断后条数、状态栏提到「分叉」 |
| `the_session_menu_arms_delete_before_deleting` | 开菜单 → 上膛只改状态 → 再点才真删 |

手动验证（用户）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-chat-tabs
scripts/dev-desktop.sh
```

## 8. 收尾（实际改动 / 偏差 / 未做）

**偏差 1（接口形状）**：`Store::delete_session` 返回 `Option<usize>` 而不是 `usize`。
原计划写的是"返回连带删掉的消息数"，第一版就用 `0` 同时表示"没找到"和"空会话"——
删一个空会话时状态栏报「没找到要删的对话」、页签也不关。桌面测试
`deleting_a_conversation_closes_its_tab_and_falls_back` 抓住，storage 测试补了
「空会话删掉是 `Some(0)`，不存在的会话是 `None`」这一条。

**偏差 2（分叉边界）**：`fork_session_at` 第一版复制 `rows[start..end]`——只复制
锚点所在那一轮。锚在第一轮时凑巧等于整段，锚在第二轮就丢一半。改为 `rows[..end]`
（起点永远是会话开头），并补了"锚第二轮 → 8 行"的 storage 断言与桌面
`forking_at_the_second_round_brings_both_rounds`。

**实现摘要**：

| 层 | 内容 |
|---|---|
| storage | `round_bounds`（轮次边界只此一处）、`delete_session`、`fork_session_at`；`delete_round` 已删 |
| desktop 状态 | `chat_menu` / `chat_menu_at` / `chat_delete_armed`（现在存会话 id） |
| desktop 动作 | `open_chat_menu`、`last_round_anchor`、`delete_chat_session`、`fork_chat_at` |
| desktop 界面 | 导航会话行的右键 + 「⋯」、顶层浮层 `session_menu_overlay`、对话每轮「从这里分叉」 |
| 文档 | `capabilities.md` 新增「会话操作」行，「多对话页签」行补证据 |

**验证结果**：

- `cargo test -p ueberneon-storage` → 85 passed
- `cargo test -p ueberneon-desktop` → 159 passed（含 4 条新测试）/ 各集成测试全绿
- `cargo test -p ueberneon-desktop --test capabilities_evidence` → 1 passed
- `cargo check -p ueberneon-desktop` → 无 warning

**未做 / 留待以后**：

- 手动验证（`scripts/dev-desktop.sh` 里点右键、删对话、分叉）：只能由用户做，
  所以 `capabilities.md` 那一行停在 `半通`，`可用` 等留痕后再填
- 分支血缘（`forked_from`）、分支对比/合并、撤销删除：本就不在范围内
- 删对话时若该会话正被另一个窗口打开（多窗口）：没做跨窗口通知，另一个窗口
  下次读库才会发现——当前应用只有单窗口，先记在这里

## 9. 需要用户拍板的点

无——D1..D12 已在 2026-11-25 的问答里定完。
