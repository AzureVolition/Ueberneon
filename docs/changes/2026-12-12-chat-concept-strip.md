# 对话里编辑过的概念：从「＋」清单里拆成独立一条

日期：2026-12-12
分支：`agent/chat-concept-strip`
原型：同目录 `2026-12-12-chat-concept-strip-prototype.html`（方案 C，已经用户选定）

## 1. 目标与验收标准

**问题（用户 2026-12-12 原话）**：「对话里的引入文档是当前编辑过的概念和材料混在一起，
我想把他俩分开」。grill 之后落在三件事上：界面里两者分开、清单里的概念只列"编辑过的"、
发送给模型的上下文不再把不同种类的东西塞进同一条 message。

验收标准（逐条可断言）：

1. 对话页里，**编辑过的概念**占自己的一条页签行（行首标「概念」），贴在材料页签条**上方**；
   材料仍在原来的页签条里。两条行互不共享滚动、互不共享点击语义。
2. 这条行只在**这段对话真的写过正文**时出现；没写过就整行不存在（不占像素、不留空位、无引导语）。
3. 行内按**最近一次正文写入时间**倒序（`session_concepts.updated_at DESC`），
   只点开看过不算 —— 打开不再写表。
4. 每行带「改过但没保存」的小圆点；圆点只在当前激活页签是该概念且 `concept_dirty` 为真时出现。
   （原计划的 `+N −M 行` **做不到**：diff 行数只在取走即删的一次性事件里现算，见 §11。）
5. 「＋」打开的清单里**只有材料**，概念那一段整块消失；清单标题写「打开材料」。
6. 模型收到的上下文是三条独立 system message：`【本轮改动】`、`【你引用的原文】`、`【材料片段】`；
   规则 1（「【材料片段】里**只有**这几样…材料正文一律不在里面」）因此重新成为真话。

## 2. 范围 / 非目标

**范围内**：`apps/desktop/src/app/chat.rs`、`reader_pane.rs` 的界面与写入点；
`crates/agent/src/chat.rs` 的 `build_chat_request` 形状；`GLOSSARY.md` 一条词、
`docs/product/capabilities-spec.md` §2.8 一条、`docs/capabilities.md` 一行证据。

**非目标**（明确不做，别顺手）：

- **Agent 引入概念**（把一条已有概念带进对话而不改正文）。今天连工具都没有，只在词条里占一句"将来"。
- **「打开材料」的行为**：点「＋」打开一本**仍然只是打开**，不进上下文。要改成"打开就带进上下文"
  是 `chat_focus` 的行为变更（`apps/desktop/src/app/chat_tabs.rs:32-43` 明确把对话内面板排除在焦点外），
  另开一轮。
- **不新增 migration**。见 §3 第 3 条：去掉"打开写入"之后 `updated_at` 本身就是编辑时间，
  原计划的 `0026 edited_at` 取消。
- 概念页签的其它交互（关闭、拖排、右键菜单）不动。

## 3. 现状核对（写入前逐条 `rg` 核过）

1. **页签条与清单是两个东西，但概念只住在清单里。**
   `chat_dock_tabs` 是材料页签条（`apps/desktop/src/app/shell/tabs.rs:396`），
   它渲染的 `TabView` 只有 `title` / `pinned`（`shell/tabs.rs:72`），
   概念页签与材料页签在它里面**长得完全一样**。
   概念目前只在「＋」的下拉里出现（`apps/desktop/src/app/chat.rs:1150` `dock_material_picker`，
   概念段在 `chat.rs:1180-1242`，材料在 `chat.rs:1253-1305`）——一个下拉装两种东西，
   正是用户说的"混"。

2. **合成链有三层，两处需要插行。**
   对话视图：页签条 `chat.rs:1110`、输入区 `chat.rs:1112`；
   阅读器视图：`chat.rs:1140-1142`（`.child(pane).child(strip).child(composer)`）。
   概念行要插在这两处**页签条之前**。

3. **排序今天是"最近被碰过"，不是"最近编辑过"。**
   `session_concepts` 的写入点只有三处：Agent 建（`crates/agent/src/tools/concept.rs:281`）、
   Agent 改（`concept.rs:443`）、**人在对话里打开**（`chat.rs:1547`）。
   保存正文**不写**这张表（`apps/desktop/src/app/reader_pane.rs:344-371` 只写
   `add_session_concept_edit`，那是取走即删的一次性事件，`crates/storage/src/store.rs:5781`
   `take_session_concept_edits`，发一条消息就空了，**不能当列表数据源**）。
   查询已经是 `ORDER BY updated_at DESC`（`store.rs:5703`，SQL 在 `:5707`）。

4. **提示词在跟模型说假话。**
   `crates/agent/src/chat.rs:354-358` 的规则 1 写「【材料片段】里**只有**这几样：学习计划、
   wiki 概念、学习者档案。**材料正文一律不在里面**」。但同一段上下文里：
   引用走 `SourceKind::MaterialPage`、`snippet` 是原文（`apps/desktop/src/app/chat_quotes.rs:55-81`，
   kind 在 `:71`），改动的清单+diff 也被 `insert(0)` 塞进同一个数组（`apps/desktop/src/app/agent_loop.rs:172-180`），
   最后统一由 `render_sources` 拼成一条 `【材料片段】`（`crates/agent/src/chat.rs:379-397`、`:432-439`）。

5. **未保存状态已经有了，但只画在概念面板自己头上。**
   `concept_dirty`（`reader_pane.rs:335`）→ 面板里那句「未保存」（`reader_pane.rs:434`），
   页签条/清单行拿不到。

## 4. 术语（写进 `GLOSSARY.md`）

> **引入 (Intake)**:
> 把一份材料或一个概念放进**某个对话的阅读面板**——此后它在这个对话里有一个页签。
> 引入是动作，页签是它的结果。对话之间互不相通：在 A 对话引入的书，B 对话看不见。
>
> **引入不等于进上下文**：材料引入后只是能读，要进请求得选中原文「引用」；概念引入后
> 改了正文，下一轮才带上。谁都不因为"开着"而自动送给模型（焦点只跟着主窗口那侧的材料页，
> `apps/desktop/src/app/chat_tabs.rs:32-43`）。
>
> **将来**：Agent 也能引入概念（把一条已有概念带进对话而不改正文）。那与「对话里编辑的
> 概念」是两件事，别混成一条。
>
> _Avoid_: 打开文档, 附件, 上下文条目, 挂载

界面上：材料那侧的入口叫「**打开材料**」（清单标题同此）；概念那条的行首标签叫
「**概念**」，它的全称是「对话里编辑的概念」。

## 5. 计划步骤（每步一个 commit）

### S1 `feat(desktop): 对话里编辑过的概念常驻一条页签行`

- `chat.rs` 新增 `chat_concept_strip(&self, session, theme, cx) -> Option<AnyElement>`：
  读 `store.session_concepts(session)`（`store.rs:5703`），空 → `None`（整行不画）；
  否则一行：行首「概念」+ 每个概念一枚页签形状（标题 + `+N −M 行` + 可选圆点）。
- 插入两处：`chat.rs:1110-1112`、`chat.rs:1140-1142`，都在**页签条之前**。
- 圆点：仅当该概念是当前激活概念页签、且 `pane.read(cx).concept_dirty(cx)` 为真。
  `concept_dirty` 已经是 `pub(in crate::app)`，不需要动可见性。
- debug selector：`chat-concept-strip`、`chat-concept-tab:{concept_id}`（替掉
  `chat.rs:1203`/`:1208` 的 `dock-pick-concept:*`）。
- 点击：等价于今天的 `open_concept_in_chat_reader`（`chat.rs:1529`）——在对话自己的阅读面板打开；
  已开着就激活该页签。

### S2 `feat(storage): 打开不再记账，保存才记`

- 删 `chat.rs:1547` 的 `touch_session_concept`（打开不写）。
- `reader_pane.rs:363-366` 那个 `if let ReaderHost::Chat(session) … before != after` 分支里
  补一行 `touch_session_concept(session, &page_id, None, &title)`（保存记一次编辑时间）。
- 不动 schema、不新增 migration。
- 测试：`editing_a_concept_in_the_chat_bumps_its_edit_time`（保存后 `session_concepts()` 第一条是它）、
  `opening_a_concept_does_not_touch_session_concepts`（打开不新增行、不改时间）。

### S3 `refactor(desktop): 「＋」清单只留材料`

- 删 `chat.rs:1180-1242` 的概念段（含 `concepts_block` 与那句「这段对话里的概念」）。
- `dock_material_picker` → `material_picker`（`chat.rs:1150`；调用点 `chat.rs:1328`）；
  清单标题加「打开材料」（今天没有标题，只有一句空态文案 `chat.rs:1295-1300` 一带）。
- 改测试 `the_dock_lists_the_concepts_this_conversation_touched`（`apps/desktop/src/app/ui_tests.rs:7748`）
  → 拆成两条：清单里**不再有**概念、概念出现在新的条上。

### S4 `refactor(agent): 上下文拆成三条 message`

- `build_chat_request`（`crates/agent/src/chat.rs:407`）的入参从 `sources: &[ContextSource]`
  改成三组（建议一个 `ChatContext { edits: Option<ContextSource>, quotes: Vec<ContextSource>, context: Vec<ContextSource> }`），
  分别渲染成三条 system message，各自 `prompt::untrusted()` 围栏：
  `【本轮改动】` / `【你引用的原文】` / `【材料片段】`。
- 规则 1（`chat.rs:354-358`）**一个字不改**：拆完之后它描述的就是事实。
- 测试：新增 `each_context_kind_gets_its_own_message`、`quotes_no_longer_ride_in_the_material_message`；
  改 `concept_edits_become_one_source_with_a_diff`（`chat.rs:1240` 用「第二条就是材料片段」定位，
  拆完就不成立）。

### S5 `docs(scope): 术语与能力证据同步`

- `GLOSSARY.md` 加 §4 的词条。
- `docs/product/capabilities-spec.md` §2.8 补一条：概念也是一类能打开的东西；对话里编辑过的概念常驻一条。
- `docs/capabilities.md`：行「对话内的阅读器打开并编辑概念」（`docs/capabilities.md:146`）
  的入口变了（从「＋」清单变成常驻条）→ **状态退回 `半通`**，证据列加新测试名；
  等用户在新入口上亲手开一条再回 `可用`。

### S6 `chore: fmt / check / test`

- `cargo fmt -p ueberneon-desktop -p ueberneon-agent -p ueberneon-storage`
- 全量按 §8 跑完。

## 6. 涉及文件

| 文件 | 改什么 |
|---|---|
| `apps/desktop/src/app/chat.rs` | 概念行渲染与插入、清单去掉概念段、改名、删除打开时的 `touch` |
| `apps/desktop/src/app/reader_pane.rs` | 保存时补 `touch_session_concept` |
| `apps/desktop/src/app/ui_tests.rs` | 概念条三条新测试；清单那条改写 |
| `crates/agent/src/chat.rs` | `build_chat_request` 三组来源 + 三条 message + 断言改写 |
| `apps/desktop/src/app/agent_loop.rs` | 组来源的地方不再 `insert(0)` 到同一数组，改成三组传入 |
| `GLOSSARY.md` / `docs/product/capabilities-spec.md` / `docs/capabilities.md` | 见 S5 |

**数据**：无 schema 变化，无迁移文件。
**crate**：`ueberneon-desktop`、`ueberneon-agent`；`ueberneon-storage` 只读既有 API，不改。

## 7. 风险与回滚

| 风险 | 方向 | 回滚 |
|---|---|---|
| 概念行插进两条合成链 → 对话区被压 24-26px | 先按原型 C 的 26px 做；`visual_lints` 里补一条"概念行存在时期望高度"，避免以后被写成 `absolute` 而"量得到尺寸但画不出来"（`AGENTS.md` 记的那次事故） | 单 commit 回退 S1 |
| 「打开不记账」→ 你只读不写时概念行一直不出现 | 这正是本次要的语义；但若你觉得"点开过也该留痕"，回退 S2 的一行即可 | 回退 S2 |
| `build_chat_request` 改签名会碰一批断言 | 预期红；逐个改成按三条 message 定位 | 回退 S4（独立于 S1-S3） |
| 清单去掉概念段后，已经有习惯的人找不到入口 | 概念行常驻可见，比下拉更容易发现 | 回退 S3 |

## 8. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-concept-strip

cargo fmt -p ueberneon-desktop -p ueberneon-agent -p ueberneon-storage
cargo check --workspace
cargo test -p ueberneon-storage
cargo test -p ueberneon-agent
cargo test -p ueberneon-desktop
cargo test -p ueberneon-desktop --test capabilities_evidence
cargo test -p ueberneon-desktop --test docs_hygiene
```

新增测试（名字先定死，实现时对得上）：

- `the_concept_strip_lists_only_concepts_edited_here`
- `no_edits_means_no_concept_strip`
- `a_dirty_concept_tab_shows_the_dot`
- `opening_a_concept_does_not_touch_session_concepts`
- `editing_a_concept_in_the_chat_bumps_its_edit_time`
- `each_context_kind_gets_its_own_message`
- `quotes_no_longer_ride_in_the_material_message`

## 9. 只能人眼看

- 概念行的 26px 在真实字号下够不够高、圆点（5px、`theme.warning`）看不看得见；
- 材料页签条被推高一行之后，输入区是否挤、消息区是否还有足够高度；
- 概念行与材料页签条并排时，两者"是一类还是一类"的观感是否真的一眼分清。

`debug_bounds` 只能证明它在树里、有尺寸，**不代表屏幕上有像素**；这三条交付时由用户跑：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-concept-strip
scripts/dev-desktop.sh
```

## 10. 需要你拍板的决策点

| # | 问题 | 我的建议 |
|---|---|---|
| D1 | 要不要为"上下文拆三条 message"写 `docs/decisions/0013-chat-context-messages.md` | **写**。它难逆（签名变了、断言跟着变）、且后人一定会问"为什么不是一条"，属于 AGENTS.md 里 ADR 三条件全中的情况 |
| D2 | `docs/capabilities.md:146` 是否退回 `半通` | **退**。入口从下拉换成了常驻行，用户 2026-12-12 的留痕覆盖的是旧入口 |
| D3 | 概念行的点击是否就等同 `open_concept_in_chat_reader`（已开着则激活） | **是**，不新增第二种打开方式 |

D1-D3 你没意见的话，我就按"建议"列执行；有意见直接说哪条。

## 11. 进度与偏差

| 步 | 状态 | 偏差 |
|---|---|---|
| S2（先做） | 已提交 | **顺序调换**：数据先行。S1 的验收是"只列编辑过的"，那条断言在今天的数据上不可能成立（打开还在写表），所以 S2 提到 S1 之前 |
| S1 | 已提交 | 原型里的 `+N −M 行` 实现不了：diff 行数只在 `concept_edits_as_source` 里现算，而那是**取走即删**的一次性事件（`crates/storage/src/store.rs:5781`），已发送的编辑算不出行数。行上只留标题 + 未保存圆点 |
| S3 | 已提交 | 测试 `the_dock_lists_the_concepts_this_conversation_touched` 改名为 `the_concept_lane_opens_the_chat_hosted_reader`：它现在同时守「清单里没有概念行」和「概念条能点进对话面板」 |
| S4 | 已提交 | 三处偏差：① 空的组**不画 message**（旧行为是写一句「本次没有自动带入材料候选」，和「没有检索到」是同一个毛病：暗示这一轮跑过检索）；② 宿主按 `ChatContext::message_count()` 落几行 `context`——三组各落一行，否则「(改动) 1 条概念」那行会在视图里消失（`docs/capabilities.md:147` 是用户验过的）；③ 测试 `a_run_keeps_what_was_sent_and_what_came_back` 改成先写一条 concept edit，让它真的测到"context 行落库"这条 |
| S5 | 已提交 | D1 采纳（新增 `docs/decisions/0013-chat-context-messages.md`）、D2 采纳（`docs/capabilities.md` 那行退回 `半通`，留痕里注明它对应旧入口）、D3 采纳（概念行点击 = `open_concept_in_chat_reader`）。另加一行能力：「对话里编辑过的概念常驻一条」= `半通` |
| S6 | 已提交 | — |

## 11.5 用户跑完之后的修正（S7）

用户 2026-12-12 跑完第一版后：「编辑概念的页签进入了材料里头，它不是我主动打开的，
因为现在＋还打不开概念，是打开概念那一栏后，放到了打开材料栏里了」。

判明：概念页签一直住在 `ReaderState.tabs` 里（阅读面板要靠它渲染），而材料页签条
`chat_dock_tabs` 渲染的是**整个** `tabs` 列表——所以从概念条点开一条概念，材料条上就
凭空多出一条概念页签。第一版只做了入口分离，没做**列表分离**。

S7 `fix(desktop): 概念页签不再混进材料页签条`：

- `TabStripMode` 加 `concepts: bool`（`DOCK = false`，两个窗口仍是 true）；
  `tab_strip` 渲染时跳过，**但保留 enumerate 出来的真实下标**——点击/关闭仍按
  `pane.state.tabs` 的真下标回落，不会错位。
- `dock_tab_count` 只数材料：概念开着不该把材料条顶出来。
- 材料条不在时，那句「收起」（▾）改由概念条右端出，否则概念一打开就收不回对话。
- `close_other / close_all_chat_reader_tabs` 只关材料（新增
  `ReaderState::close_material_tabs`）：材料条上的「关闭全部」不该删掉一条它
  看不见的概念页签。
- `TabSink::key()` + 页签元素加 `{main,reader,chat}-tab-{ix}` 选择器：三条页签条
  同时活在树里，共用 `workspace-tab-label-{ix}` 时分不清量到的是哪一条（这条是
  写测试时才发现的）。

测试：`a_concept_never_shows_up_in_the_material_strip`、
`closing_all_materials_keeps_open_concepts`。

## 11.6 第二处修正（S8）

用户 2026-12-12：「在对话内阅读栏关闭全部会切换到新对话」。

资料条上的「关闭其他 / 关闭全部」走的是 `close_other / close_all_chat_reader_tabs`，
它们只该动**阅读面板**的页签。但收尾的 `persist_ui` 里第一句就是 `sync_active_tab`，
而它按主窗口的 `active_tab` 去回写；对话内页签条与主窗口页签条共用 `tab_menu_open`，
于是这条浮层状态把两层搅在一起——关掉阅读栏里的东西，窗口页签跟着动了。

S8 `fix(desktop): 关闭对话阅读栏的页签不再挪动窗口页签`：

- 两个函数在动手前记下 `active_tab`，收尾时钉回去（并关掉 `tab_menu_open`）。
- 测试 `closing_reader_tabs_keeps_the_window_tab`。

## 11.7 第三处修正（S9，根因）

用户 2026-12-12：「还是去了新对话，或者是把当前对话给关了」。S8 那版只在
`close_chat_reader_tabs` 里把 `active_tab` 钉回去，方向错了——**它压根没被调用**。

根因：标签菜单是挂在窗口根上的一层浮层，`tab_menu_overlay` 在
`apps/desktop/src/app/shell/mod.rs:1236` 被调用时 **sink 写死成 `TabSink::Main`**。
三条页签条（主窗口 / 阅读窗口 / 对话内）共用 `tab_menu_open` 与 `tab_menu_at`，
所以在对话内那条上点「关闭全部」，跑的是主窗口的 `close_all_tabs`：它 retain 掉
所有非固定页签（对话页签也在里面），然后 `ensure_chat_tab` 把你送到「新对话」。
`close_all_chat_reader_tabs` 从头到尾没被叫到。

S9 `fix(desktop): 标签菜单按弹出它的那条页签条分派`：

- `tab_menu_overlay` 不再接 sink 参数，改为 `view.tab_menu_sink()`
- 新增 `WorkspaceView::tab_menu_sink`（字段 `tab_menu_sink: Option<TabSink>`）：
  点 `⋯` 那一刻记下是谁弹出的；记不下来按**位置**兜底（对话页 → 对话那条），
  绝不兜底成 `Main`
- 菜单的 `active` 也按 sink 取（主窗口 `active_tab` / 阅读窗口与对话各自
  `ReaderState.active`）——用错就是「在 A 上点关闭其他，关掉的是 B 里的一本」
- 阅读窗口那边同样改成不传 sink；`TabSink` 升为 `pub(crate)`、补 `Debug` 便于断言
- 测试 `the_dock_tab_menu_acts_on_the_conversation_tabs`

S8 的代码与测试在 §11.8 **已删除**：对话内那条不再有菜单，钉回 `active_tab`
这件事没有入口了（结论仍成立，只是守卫的方式从"钉回去"变成"根本没有这个开关"）。

## 11.8 收敛：对话内那条不再有 `⋯`（S10）

用户 2026-12-12：「我怎么感觉这么设计不对」。grill 之后定性：不是"点错了菜单"，
是**两条不同层次的条被做成了同一个控件**——对话内的材料条和主窗口顶部那条共用
`tab_strip`、`⋯`、同一份「关闭其他 / 关闭全部」，还共用 `tab_menu_open` / `at`，
于是只能靠"记住是谁点的"去猜（S9 加的 `tab_menu_sink`）。加字段是症状。

三问三答后按推荐执行（Q1 ①减功能、Q2 保持区分、Q3 删死代码）：

- `TabStripMode` 加 `menu: bool`（`DOCK = false`，两个窗口仍 true）：对话内那条
  **不画 `⋯`**，材料只能靠页签上的 `×` 关。
- `tab_menu_overlay` 不再有对话分支；`tab_menu_sink()` 收窄成"主窗口 / 阅读窗口"
  两种可能（不再需要按位置兜底）。
- 删掉 `close_other_chat_reader_tabs` / `close_all_chat_reader_tabs` /
  `ReaderState::close_material_tabs`：没有入口的能力就是死代码。
- 测试：删 `closing_reader_tabs_keeps_the_window_tab`、
  `the_dock_tab_menu_acts_on_the_conversation_tabs`；新增
  `the_dock_strip_has_no_tab_menu`；`closing_all_materials_keeps_open_concepts`
  改成用 `×` 一本本关（顺带仍守着"概念页签不被材料操作删掉"）。

## 11.9 审查后的修正（S11）

交付门代码审查（Spec + Standards 双轴）结论：**需修改后合并**。逐条处理：

| 审查项 | 处理 |
|---|---|
| **B1** `the_dock_strip_has_no_tab_menu` 恒真（断言 `workspace-tabs-menu` 存在，主窗口那条恒满足） | 菜单按钮与页签条的 selector 改成按 sink 分前缀（`{main,reader,chat}-tabs-menu` / `{…}-tab-strip`）；测试改成断言 **`chat-tabs-menu` 不存在**、`main-tabs-menu` 存在。**已按审查要求反证**：把 `DOCK.menu` 改回 `true`，测试立刻红（`对话内的材料条不许再画 ⋯`），再改回来 |
| **C2** `TabSink::Chat` 残留死分支、注释与实现不符 | `TabSink` 收窄成 `Main \| Reader`；`workspace_tabs` / `tab_item` / 菜单里的 `Chat` 分支全删 |
| **C5**（后半）内层 `tab-strip` selector 三条共用 | 改成 `{sink}-tab-strip` |
| **C2'**（拆开写）对话内那条仍借 `tab_strip` | 新增 `chat_dock_strip` + `chat_tab_row`：只读那个对话的 `ReaderState`，只有点选与关闭，物理上碰不到 `tab_menu_open`。`chat_dock_tabs` 改名 |
| **新发现**（拆分时暴露） | 旧实现把整个 `tab_views()` 喂给材料条，概念页签也在里面——只是之前靠 `mode.concepts` 在**内层**过滤。拆开之后过滤改在取数处（`chat_dock_strip`），并换算 `active` 下标：当前打开的是概念时，材料条上没有选中项 |
| **C1** 未保存圆点可能不实时刷新（宿主无 notify 路径） | **未修，记为未验证**：`concept_body` 没被 `observe`，保存按钮也 `notify` 不了宿主。`paint()` 全量重渲染掩盖了它。行为与面板内那句「未保存」同源，属既存问题；本次不扩大到 `ReaderPane` 的通知机制 |
| **C3** `chat_concept_strip` 每帧查库 | **未修，记为后续**：`AGENTS.md §2.7` 说过跨线程争用会正常阻塞。条目多到需要缓存时再做 |
| **C4** 老数据里"只因打开过"的行 | **未清理，写进 §12**：表上没有来源列，清不掉也分不清 |
| **D-7/D-8** 文档口径 | `capabilities-spec.md` §2.8 明写"人写的或 Agent 在这段对话里写的都算" |

## 12. 收尾

**实际改动**

| 文件 | 改了什么 |
|---|---|
| `apps/desktop/src/app/chat.rs` | 新增 `chat_concept_strip`（概念页签行 + 未保存圆点）；两处合成链各插一层；`dock_material_picker` → `material_picker` 且只剩材料、加标题「打开材料」；`open_concept_in_chat_reader` 不再 `touch` |
| `apps/desktop/src/app/reader_pane.rs` | `save_concept` 的 `ReaderHost::Chat` 分支补 `touch_session_concept`；`concept_dirty` 收 `&App`（宿主也要问这一句） |
| `crates/agent/src/chat.rs` | `ChatContext { edits, quotes, context }` + `renumber` / `message_count` / `into_sources`；`push_context_message` 一组一条 message；`render_sources` 删除 |
| `apps/desktop/src/app/agent_loop.rs` | 三组来源分别装配；按 `message_count()` 落 `context` 行 |
| `GLOSSARY.md` / `docs/product/capabilities-spec.md` / `docs/capabilities.md` / `docs/decisions/0013-chat-context-messages.md` | 术语、规格、能力行（一行退 `半通`、一行新增）、ADR |

**测试**：`cargo test --workspace` 41 个 target 全绿（desktop 351 passed / agent 81 /
storage 120）。新增 7 条：`no_edits_means_no_concept_strip`、
`the_concept_strip_lists_only_concepts_edited_here`、`a_dirty_concept_tab_shows_the_dot`、
`the_concept_lane_opens_the_chat_hosted_reader`、
`opening_a_concept_does_not_touch_session_concepts`、
`editing_a_concept_in_the_chat_bumps_its_edit_time`、
`each_context_kind_gets_its_own_message`、`quotes_no_longer_ride_in_the_material_message`。
`capabilities_evidence` 与 `docs_hygiene` 都过。

**未做**（明确留着，别当成漏掉）

- 原型里的 `+N −M 行`：数据不存在（diff 只在取走即删的一次性事件里现算），行上只有标题 + 圆点。
- Agent 引入概念、`【你引用的原文】` 免掉 `CiteMaterial`：都在 `0013` 的「未决」里。
- 「打开材料」的行为没改：打开仍是打开，不进上下文。

**审查遗留（未做，别当已完成）**

- **C1 圆点可能不实时刷新**：`ReaderPane` 的 `concept_body` / `concept_description`
  没有 `observe` 到宿主，保存按钮也不通知宿主，所以"改完没保存"的黄点可能要到
  下一次重绘才变。测试里 `paint()` 是全量重渲染，掩盖了这一层。**只能人眼看**：
  在对话里打开一条概念，敲一个字不要保存，看黄点是否立刻出现；点保存，看它是否立刻消失。
- **C3 每帧查库**：`chat_concept_strip` 每次渲染都调 `store.session_concepts()`。
  概念条条目多到需要缓存时再处理。
- **C4 老数据**：`session_concepts` 里"只因打开过"留下的行无法与"写过正文"区分
  （表上没有来源列），升级后它们会出现在概念条上。

**后续建议**

1. 先人眼验 §9 三条（26px 高度、5px 黄点、页签条被推高后的拥挤度），验完把
   `docs/capabilities.md` 那两行从 `半通` 提到 `可用` 时**写明日期 + 点了什么 + 看到什么**。
2. 概念条现在最多列全部条目、没有滚动与上限；一条对话动过几十条概念时才需要处理。
3. `session_concepts.page_id` 现在只在 Agent 写入时才有值，人类在对话里保存走的是
   `Some(&page_id)`——字段语义没变，但两种来源填的列不完全一样，值得以后统一。
