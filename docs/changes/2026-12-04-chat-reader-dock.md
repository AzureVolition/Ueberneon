# 对话内阅读器（chat reader dock）

日期：2026-12-04（v2，已并入 2026-12-04 的六条答复与"能力不对等"的架构）
分支：`agent/chat-reader-dock`（worktree：`.worktrees/chat-reader-dock`）
状态：**待用户确认（含底色三选一），未开始实现**

---

## 1. 目标与验收标准

用户原话（2026-12-04）：

> 我希望在对话中可以打开阅读器，可以引用阅读器中的内容，pdf 的话可以选中右键。
> 然后这里的阅读器不是新窗口，可以最小化。在对话的输入上方，显示现在本对话中打开的阅读器的页签。

> 目前我想的阅读器就是单纯阅读使用，现在假的这个相当于使用它的功能的基础上加上 ai 能力。
> 详情是不要的，但是搜索、大纲需要。以后可能给 pdf 加一些标注功能，很明显对话的是不需要
> 这个功能的，所以这两处能力确实不对等。

| 编号 | 验收标准 |
|---|---|
| A1 | 对话页签里能打开材料。阅读时**盖住整个对话区**——连标题行（`对话 · 标题` 与 `对话｜上下文`）一起让位，不只是替换消息列表；正文吃满整块高度。页签条与输入框留在下方。|
| A2 | 发送消息时阅读区**自动收起**：大纲 + 检索条 + 正文一起走，消息列表回满高（不许留 150px 的侧栏残骸）。**收起只留下一条页签条**——那个框就是对话阅读器最小化之后的样子（2026-12-04 用户定稿）；一本材料都没开、或关掉最后一本时，页签条也一起消失。收起后用户可点页签展开 / 再按 `▾` 收起。**自动收起只发生两个时刻**：发送、以及「引用到对话」完成（后者是 S6 的设计：引用完就要在输入框里接着问；流式期间不再自动收起）。|
| A3 | 页签是**会话级**：切到另一个对话，看到的是那个对话自己开着的书。~~重启后每个对话的页签、激活项、收起态各自恢复~~——2026-12-05 用户决定**不做持久化**（S9 撤销）：对话内阅读器是"边问边看"的临时阅读区，重开就该是干净的。 |
| A4 | 选中文字右键 → 「引用到对话」→ 输入框上方出现引用卡片 → 发送时引用作为**一条独立的上下文条目**随请求送出，携带材料、页、**块 id 与字符区间**。回答里的 citation chip 点回来落在原页并高亮。 |
| A5 | 独立阅读窗口**保留**，与对话内阅读器共用同一份阅读渲染代码、同一条页签栏、同一份选区与右键菜单实现。 |
| A6 | 既有右键四项（复制 / 识别公式 / 翻译 / 按选区搜概念）在对话内阅读器里同样可用。 |
| A7 | 对话内阅读器**有**大纲与页级检索，**没有**材料详情侧栏。 |
| A8 | 两处能力差异由**一张能力表**声明（§9.1），不是散落的 `if chrome == Reader`；将来加 PDF 标注只改那张表。 |

A5–A8 是"架构"的验收，不是"没做坏"的验收。

## 2. 范围 / 非目标

做：

- 把阅读状态从 `WorkspaceView` 抽成 `ReaderState`，阅读窗口与对话内阅读器共用
- 能力表 `ReaderCapabilities`（宿主声明要哪几项）
- `ChatState` 增加 `reader`、`quotes`、`reader_collapsed`
- 右键菜单与选区条跟着阅读面板走，补一项「引用到对话」
- 引用 → `ContextSource`（带 `MaterialSpan`）→ 请求里的【材料片段】独立 message
- 页签栏改成"收一份页签列表"，两边共用同一条
- 页签 / 激活项 / 收起态持久化到 `ui.json`，按会话分键
- citation chip 在对话内**就地**打开，不再弹窗
- 调色板换成"夜空"底（三选一，见 §9 D7）

非目标（明确不做）：

| 不做 | 原因 |
|---|---|
| 左右分栏、可拖拽分隔条 | 用户 2026-12-04 定的是"占据消息列表"，不是分栏 |
| 「引用并提问」按钮 | 用户明确"只要引用到对话" |
| 对话内的材料详情侧栏 | 用户 2026-12-04：详情不要 |
| PDF 标注（现在就做） | 只把能力表留出 `annotate` 一格，这次不实现；且只有独立窗口会开它 |
| 跨窗口事件广播 | 沿用 `docs/decisions/0007-reading-window.md` 的代价条：两窗口各持状态，靠重读库一致 |
| 页签存 SQLite | 页签是界面状态，不是领域状态（0007） |
| 改材料领域结构 / 加 migration | 本任务不碰 schema |

## 3. 现状核对（每句都核过 `rg`，带 `path:line`）

1. 阅读在独立单例窗口：句柄 `reader_window`（`apps/desktop/src/app/mod.rs:1173`），打开入口
   `open_in_reader_window`（`apps/desktop/src/app/shell/mod.rs:565`），已开着就 `handle.update`
   往里加页签（`apps/desktop/src/app/shell/mod.rs:590`）。
2. 阅读渲染直接读窗口字段：`render_reader(view, cx)` 第一句就是
   `view.current_material`（`apps/desktop/src/app/pages/materials.rs:119-120`）。
3. 阅读状态二十余字段挂在 `WorkspaceView`：`apps/desktop/src/app/mod.rs:843-947`。
   这是"每个对话一套阅读器"必须先搬家的原因——不是可见性问题，是归属问题。
4. 材料页签借的是窗口文档页签：`reader_tab_ids` 从 `self.tabs` 里 `filter` 出
   `TabKind::Material`（`apps/desktop/src/app/reading/tabs.rs:41-50`）。
5. 页签栏渲染的是 `view.tabs`（`apps/desktop/src/app/shell/tabs.rs:93`），主窗口与阅读窗口共用
   一条（`:65`）。对话内页签条若自己画一条，就是第三份实现，直接违反
   `docs/product/capabilities-spec.md:198-199`（"页签栏只有一条实现"）。
6. 右键菜单挂在**窗口壳**上，不在阅读面板里：`selection_menu` 在
   `apps/desktop/src/app/shell/reader.rs:222`，由窗口壳 render 调用（同文件 `:91`）。
   所以它今天只可能出现在独立窗口里。
7. 菜单四项：复制 / 识别公式 / 翻译 / 按选区搜概念（`apps/desktop/src/app/shell/reader.rs:258-261`）。
8. 对话输入区是一行（`apps/desktop/src/app/chat.rs:951`），页签条就插在它上面。
9. ~~`ChatState.preset` 是死字段~~（2026-12-05 **已删除**：字段、两处写、`chat_focus` 里那句读它
   全删；`Focus.selection` 因此恒为 `None`，与删之前一致）。原文：定义 `apps/desktop/src/app/mod.rs:590`，全仓库只有一处**清空**
   （`apps/desktop/src/app/chat.rs:379`），没有一处赋值。
10. 提问焦点现在取 `current_material`：`chat_focus`（`apps/desktop/src/app/chat_tabs.rs:31-56`）。
11. 引用送到模型的形状已经存在：`ContextSource`（`crates/agent/src/chat.rs:52-66`）、
    `MaterialSpan`（`crates/agent/src/chat.rs:75-80`）、请求里的独立一条【材料片段】
    （`crates/agent/src/chat.rs:353-370`，`build_chat_request` 在 `:338`）。
12. citation chip 点击走 `open_evidence`（`apps/desktop/src/app/chat.rs:899` →
    `apps/desktop/src/app/knowledge_actions.rs:9-17`），那里直接开阅读窗口。
13. 页签偏好全局一份：`reader_tabs` / `reader_active`（`apps/desktop/src/app/prefs.rs:59-60`）。
14. 0007 的「未决」第一条正是本任务：选区 → 对话的投递没接
    （`docs/decisions/0007-reading-window.md:36`）。
15. 调色板是单一 `PALETTE` 常量且被测试逐字钉住：
    `palettes_match_the_specified_tokens`（`apps/desktop/src/app/theme.rs:306-320`）、
    `no_white_in_the_palette`（`apps/desktop/src/app/theme.rs:323`）。
16. 另有一处散落的宿主判断：`knowledge_actions.rs:17` 的
    `if self.reader_window.is_some() || self.chrome == ViewChrome::Reader`。这是能力表要取代的那种写法。
17. 现有底色值记录在 `docs/changes/2026-12-04-ui-design-system.md:112-131`（当时的一次改动记录，
    不是现行依据；口径以 `theme.rs` 为准）。

## 4. 计划步骤（每步一个 commit，S1–S3 是纯搬家）

| 步 | commit | 内容 | 行为变化 |
|---|---|---|---|
| S1 | `refactor(desktop): 抽出 ReaderState` | 新建 `apps/desktop/src/app/reader_state.rs`：`ReaderState { tabs: Vec<ReaderTab>, active, page_index, zoom, outline, selection, selection_menu, page_bounds, 页缓存, scroll }`；`render_reader` 收 `&mut ReaderState`；`reading/*` 六个模块接线换成 `state` | 无 |
| S2 | `refactor(desktop): 页签栏收一份列表` | `workspace_tabs` 不再读 `view.tabs`，改收 `TabSource`（窗口页签 / 阅读页签） | 无 |
| S3 | `refactor(desktop): 右键菜单与选区条跟着阅读面板` | `selection_menu` 从 `shell/reader.rs` 搬进阅读面板渲染 | 无 |
| S4 | `refactor(desktop): 能力表` | `ReaderCapabilities` + 两个常量 `WINDOW` / `DOCK`（`for_host` 是唯一映射）；渲染里按表裁剪。两处 `chrome == Reader` 收成一个 `in_reader_window()`。**`knowledge_actions.rs:17` 那条不换**：它问的是"我在哪种壳里"（要不要写状态栏），不是"要哪几项能力"——把壳的问题塞进能力表反而混淆两件事 | 无 |
| S5 | `feat(desktop): 对话内阅读器盖住对话区` | `ChatState.reader` / `reader_collapsed`；阅读时整块盖住对话区（含标题行），收起时整块移除（含大纲）；页签条常驻输入框上方；`ask()` 里置收起 | 新界面 |
| S6 | `feat(desktop): 引用到对话` | `Quote` + 引用卡片 + 菜单项。`chat_focus` **读窗口那侧的面板**（"我在材料页正看的那本"），不读对话面板：对话内那块是边问边看的临时阅读区，不是这一轮提问的焦点 | 新动作 |
| S7 | `feat(agent): 引用作为一条独立上下文` | 引用 → `ContextSource`（`block_id` + 字符区间）；`rects` 只进库不进请求；超 6000 字截断并标注 | 请求形状 +1 条 |
| S8 | `feat(desktop): 三处入口` | citation chip 就地打开；**输入区的 `+`** 打开材料小列表（原写"页签条 `⊕`"，2026-12-04 用户改口：与发送放一起，见 §11.2）；材料库双击保持开独立窗口 | 跳转不再跨窗口 |
| ~~S9~~ | ~~`feat(desktop): 会话级持久化`~~ | **撤销**（2026-12-05 用户：S9 不需要持久化）。`ui.json` 不加 `chat_readers` / `chat_reader_active` / `chat_reader_collapsed` | 无 |
| S10 | `refactor(desktop): 夜空底` | `PALETTE` 换值 + 钉值测试同步 + 对比度重算 | 纯视觉 |
| S11 | `docs: 0010 与能力表` | ADR 0010；`capabilities.md` 两行；`capabilities-spec.md` §2 一条；`GLOSSARY.md` 三个词 | 无 |

## 4.1 阅读核的架构（三个类型 + 两个接口）

### 铁律

**阅读核心里不允许出现任何知道对话的代码。** AI 能力全挂在宿主侧，只通过 `Excerpt`
一个出口拿东西。

### `ReaderState` —— 一份正在读的书

谁拥有它，谁就有一套独立的阅读。字段分六组：身份、页签、位置、派生几何、选区、
侧栏与检索。**不持有 `Vec<MaterialRow>`**——页签自带 `title` + `pages`，于是阅读核心
doesn't 依赖材料库。

```rust
pub(crate) struct ReaderState {
    svc: MaterialService,          // Clone：内部 Arc<Store> + 解析器
    cache: PdfCache,               // Clone：内部 Arc<Mutex<..>>
    tabs: Vec<ReaderTab>,          // { material_id, title, pages }
    active: usize,
    page_index: u32, zoom: f32, pending_zoom_anchor: Option<(u32, f32)>,
    pages: Vec<RenderedPage>, metrics: Vec<(f32, f32)>,
    page_images: HashMap<u32, Arc<RenderImage>>,
    page_bounds: Rc<RefCell<HashMap<u32, Bounds<Px>>>>,
    scroll: VirtualListScrollHandle,
    selection: Option<Selection>, selection_menu: Option<Point<Px>>,
    hit_highlight: Option<HitHighlight>,   // 从 WorkspaceView 搬过来
    outline: bool, panel: MaterialPanel, search: SearchState,
    attention: Attention,                   // 状态行 / 失败原因
}
```

### `ReaderEffect` —— 核心不 spawn、不写库、不发通知

```rust
pub(crate) enum ReaderEffect {
    LoadPages { material: String, range: (u32, u32) },
    PersistProgress { material: String, page: u32 },
    Status(String),
}
```

`ReaderState` 的方法全部是**纯状态变迁**（不要 `Window`、不要 `cx`），
返回 `Vec<ReaderEffect>`。好处：步页、选区、几何这些现在只能开窗口跑的逻辑，
可以写成普通单测（`ui_tests.rs` 现在 5917 行、大半在开窗口）。

### 两个接口

```rust
impl ReaderState {
    // 进
    fn open(&mut self, tab: ReaderTab, page: Option<u32>) -> Vec<ReaderEffect>;
    fn close(&mut self, ix: usize) -> Vec<ReaderEffect>;      // 关掉最后一个 = 宿主收起
    fn activate(&mut self, ix: usize) -> Vec<ReaderEffect>;
    fn jump_to_page(&mut self, page: u32) -> Vec<ReaderEffect>;
    fn turn_page(&mut self, delta: i64) -> Vec<ReaderEffect>;
    fn set_zoom(&mut self, z: f32) -> Vec<ReaderEffect>;
    fn begin_selection(&mut self, page: u32, x: f32, y: f32, shift: bool, clicks: usize);
    fn search(&mut self, query: &str) -> Vec<ReaderEffect>;
    // 出（唯一一条）
    fn excerpt(&self) -> Option<Excerpt>;
}
```

`Excerpt { material_id, page, block_id, start, end, rects, text }` 是**纯事实，不是引用**：
不知道对话、不知道消息。谁把它变成引用是宿主的事：

```
Excerpt --(chat)--> ChatState.quotes --(ask)--> ContextSource --> 【材料片段】
```

### 宿主怎么共用同一份渲染

```rust
impl WorkspaceView {
    fn reader(&self) -> Option<&ReaderState>;      // chrome==Reader → self.reader；否则当前对话的
    fn reader_mut(&mut self) -> Option<&mut ReaderState>;
}
```

两个宿主调同一个 `render_reader(state, caps, cx)`，区别只有 `caps`。
**没有第二份阅读界面**，也没有散在渲染里的 `if chrome == Reader`。

页签栏同理：`strip(&[TabMeta], active, mode, sink)` 是唯一实现，
`sink` 是 `{ Window, ReaderWindow, ChatDock }` 三个分支的派发入口（
`docs/product/capabilities-spec.md:198` 的"页签栏只有一条实现"）。

### S1 的迁移配方

`reading/*.rs` 里 20 个挂在 `WorkspaceView` 上的方法全按同一形状改：

```rust
// 改前
self.page_index = page; self.load_current_page(cx); self.persist_progress(cx);
self.status = format!("跳转到第 {page} 页"); cx.notify();

// 改后
let effects = self.reader_mut().map(|s| s.jump_to_page(page));
self.apply(effects, cx);        // 副作用只有这一个落点
```

方法归属：

| 现状方法（`reading/*.rs`） | 改后 |
|---|---|
| `jump_to_page` `turn_page` `set_zoom` `defer_page_load` | `ReaderState` 纯状态 + `LoadPages` |
| `begin_selection` `update_selection_text` `finish_selection` `clear_selection` | `ReaderState` 纯状态 |
| `copy_selection` `recognize_formula` `translate_selection` | 副作用层 |
| `run_material_search` `jump_to_hit` | `ReaderState` + `LoadPages` |
| `open_selection_menu` `close_selection_menu*` | `ReaderState`（菜单是状态） |
| `record_progress` `schedule_progress_write` | 副作用层（`PersistProgress`） |
| `load_current_page` `touch_page_images` `reader_top_anchor` | 副作用层 |
| `reader_tab_ids` `selection_bar` `material_view` `material_search_bar` | 删掉 / 换成 `state.tab_ids()` + `render_reader` |

### S5b 为什么不做"改签名"那条路

`render_reader` 及其 20 多个方法都是 `impl WorkspaceView`，直接读 `self.reader.*`
（约 200 处）。逐个改成 `render_reader(&mut ReaderState, &env, cx)` 是理想形态，
但那是一次跨 5 个文件、200 多处字段访问的重构，风险远大于收益。

现在改成**一个入口**：

```rust
view.with_reader(ReaderHost::Chat(session), |view| render_reader(view, cx))
```

窗口宿主不搬家（就是它自己），对话宿主调用期间把那份状态换进 `self.reader`，
返回前换回。约束写进代码：不许嵌套（`debug_assert`）。

代价：这条缝叫"换进来"。好处：600 行渲染与事件处理器一行没动，
两个宿主从第一天起就是同一份实现。要改成真正的 `&mut ReaderState` 签名，
那是独立的一刀，不影响行为。

### S1 不做什么

- **不造 `ReaderPane` Entity**：状态跟 `ChatState` 同生共死，独立 Entity 只多一层句柄。
- **不做跨窗口共享**：两个宿主两份 `ReaderState`，进度都写 `material_progress`，最后写者胜。
- **不把能力表配置化**：`WINDOW` / `DOCK` 是常量，不是设置项。
- **不动材料层**：`Excerpt` 用现有的 `unit_span` / `map_span_to_lines` 拼，`crates/material` 一行不改。

## 5. 涉及文件

| 文件 | 改什么 | 风险 |
|---|---|---|
| `apps/desktop/src/app/reader_state.rs`（新） | `ReaderState` / `ReaderTab` / `ReaderCapabilities` / `quote_selection` | 新文件，风险在调用方 |
| `apps/desktop/src/app/mod.rs` | `WorkspaceView` 瘦身；`ChatState` 加 `reader`/`quotes`/`reader_collapsed`；`preset` 删掉 | 高：字段被 6 个模块读 |
| `apps/desktop/src/app/reading/{view,geometry,load,selection,search,tabs}.rs` | 接线 `view.*` → `state.*` | 中：机械 |
| `apps/desktop/src/app/pages/materials.rs` | `render_reader(state, caps, library, cx)` | 中 |
| `apps/desktop/src/app/shell/tabs.rs` | `TabSource` 参数化 | 中：两窗口共用 |
| `apps/desktop/src/app/shell/reader.rs` | 去掉菜单渲染，只留窗口外壳 | 低 |
| `apps/desktop/src/app/shell/mod.rs` | 阅读窗口造一份 `ReaderState` | 中 |
| `apps/desktop/src/app/chat.rs` | 布局、发送收起、引用条、chip 就地打开 | 高：1312 行核心视图 |
| `apps/desktop/src/app/chat_tabs.rs` | `chat_focus` 读 `chat.reader` | 低 |
| `apps/desktop/src/app/knowledge_actions.rs` | `:17` 的宿主判断换成能力表 | 低 |
| `apps/desktop/src/app/prefs.rs` | 三个可选字段（`#[serde(default)]`） | 低：旧文件照读 |
| `apps/desktop/src/app/theme.rs` | `PALETTE` 新值 + 钉值测试 | 中：测试逐字断言 |
| `crates/agent/src/chat.rs` | 引用拼进【材料片段】 | 中：动请求形状 |
| `apps/desktop/src/app/ui_tests.rs` | 新契约断言 | 高：5917 行，别放宽断言 |

## 6. 数据与迁移

无 migration，`ui.json` **不新增**对话内阅读器的字段：S9 撤销后，每个对话的阅读区
是内存态，重开就干净（2026-12-05 用户定）。页码权威仍在 `material_progress`——
那一份是**库**里的，跟界面偏好无关，所以"读到哪里"照样跨重启。不新增位置表。

引用的两份数据分开走：

- 进请求：`material_id` + `page` + `block_id` + `start..end` + 原文（限 6000 字）
- 只进库（`citations_json` 的 `span`）：`rects`（页面 pt 行框）——渲染期直接画，不进 token

## 7. 风险与回滚

| 风险 | 说明 | 处理 |
|---|---|---|
| R1 搬家面积大 | `mod.rs:843-947` 二十余字段被 `reading/*` 六个模块读 | S1 单独成 commit 且行为不变；出问题只 revert S1 |
| R2 测试改断言 | `ui_tests.rs` 阅读相关断言很多 | S1 只改接线；真要改断言的，commit message 写明"契约改动，不是放宽" |
| R3 页码双写 | 对话内阅读器与独立窗口都写 `material_progress` | 最后写者胜；同一本书两处看，以最近一次为准；不建第二张表 |
| R4 引用体积 | 三击整栏选一大段 | 6000 字截断并在请求里标「已截断」；块 id 与区间永远保留 |
| R5 第三份页签栏 | 对话内页签条最容易顺手自己画 | S2 先参数化，S5 才允许用；测试守"两边同一组件" |
| R6 底色改动的连带 | `PALETTE` 被两处测试逐字钉住；对比度有实算记录 | S10 一次改完：值 + 断言 + 对比度重算（目标：`text/canvas` ≥ 12，`text_muted/canvas` ≥ 4.5） |

回滚：每步独立 commit，`git revert <step>`；S5 之后整体回退按 S9→S5 逆序。

## 8. 验证命令与测试

**先是计划名，后来落地的名字不一样——这张表按实际名字重写**（2026-12-05 核对，
`code-review` 指出原清单里 12 个名字只有 1 个真的存在）：

| 计划里的名字 | 实际落地的测试 | 说明 |
|---|---|---|
| `each_conversation_keeps_its_own_reader_tabs` | 同名 ✅ | 两个对话各持一份面板 |
| `collapsing_the_docked_reader_takes_the_outline_with_it` | `collapsing_the_dock_keeps_its_tabs` | 只断言了"页签还在、页面没了"；**大纲是否一起消失没有断言**（收起时整块不画，结构上成立） |
| `quoting_a_selection_puts_a_chip_above_the_input` | `a_quote_chip_shows_while_the_reader_is_collapsed` | 更强：断言卡片矩形落在输入框矩形内 |
| `a_quote_travels_as_its_own_context_message_with_its_block_range` | `a_quote_carries_its_block_range`（`chat_quotes.rs`） | 只测了转换，没测它并进请求 |
| `a_citation_chip_opens_in_the_conversation` | `a_citation_opens_in_the_conversation` | |
| `the_reader_window_and_the_dock_render_the_same_panel` | `both_hosts_render_the_same_panel` | 两边布局里都能找到 `reader-toolbar-outline` / `reader-page-0` |
| `the_dock_has_an_outline_and_a_search_bar_but_no_detail_panel` | — | **未落地** |
| `the_tab_strip_is_one_component_for_both_hosts` | — | **未落地**（结构上只有 `tab_strip` 一份，没有测试钉住） |
| `a_docked_reader_covers_the_conversation_area` | `the_docked_reader_actually_renders` / `the_docked_reader_pane_gets_its_height` | 覆盖了"真的画出来 + 有高度"；"连标题行一起让位"没有单独断言 |
| `sending_a_message_collapses_the_docked_reader` | — | **未落地**：`ask()` 在模型配置缺失时提前返回（`chat.rs:392-395`），离线跑不到"发送成功"那一支 |
| `a_collapsed_reader_can_be_reopened_while_the_answer_streams` | — | **未落地**（同上，要真跑一轮流式） |
| `reopening_the_app_restores_each_conversations_tabs` | — | **撤掉**：S9 决定不持久化（§11.2） |

另外两条这次补的守卫（原清单里没有）：

- `the_pane_talks_to_its_host_through_events_only`：面板回调宿主只留状态栏与失败记录；
- `the_reader_state_is_owned_by_the_pane`：换状态的三件套不许回来。

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/chat-reader-dock
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
cargo test  -p ueberneon-agent
cargo check --workspace
scripts/dev-desktop.sh
```

## 9. 已定与待定

已定（用户 2026-12-04）：

| # | 决定 |
|---|---|
| D1 | 引用字数上限**放宽到 6000**；请求里带块 id + 字符区间让 Agent 直接定位；行框坐标只给界面高亮用 |
| D2 | 发送时收起；流式期间用户可自由展开 / 收起，不再自动收起（下一次发送才收） |
| D3 | 一个对话能开几本不设上限，页签条横向滚动 + 溢出 `⋯` |
| D4 | `+` 后的选择器 = 小列表（本对话已开的在上，其余**按标题**——"按最近阅读"要时间戳，`reading_positions` 只有页码，没做），不做整页选择器。**`+` 在输入区**，不在页签条上（2026-12-04 用户改口，见 §11.2） |
| D5 | 新写 ADR `0010-reader-in-conversation.md`；0007 加一行"第 2 条已由 0010 部分修正"；不 `git mv` |
| D6 | 对话内：大纲**要**、搜索**要**、详情**不要**；标注将来只给独立窗口 |
| D7 | 底色换成夜空：**夜蓝**（`canvas #0F141C`，全值见 §9.2） |

### 9.1 能力表（取代散落的宿主判断）

```rust
pub struct ReaderCapabilities {
    pub outline: bool,    // 大纲侧栏
    pub search: bool,     // 页级检索
    pub annotate: bool,   // PDF 标注（本次不实现，只留格子）
    pub quote: bool,      // 「引用到对话」菜单项
    pub page_bar: bool,   // 页码 / 进度 / 缩放
}

impl ReaderCapabilities {
    /// 独立窗口：读长书，能对着书做标注，但不跟模型说话。
    pub const WINDOW: Self = Self { outline: true, search: true, annotate: true,  quote: false, page_bar: true };
    /// 对话内：边读边问，宽度让给对话，所以没有标注，也从来不给页码条。
    pub const DOCK:   Self = Self { outline: true, search: true, annotate: false, quote: true,  page_bar: false };
}
```

> **`detail` 这一格没有了**（2026-12-05 核对）：材料详情是**库页**的动作，两个阅读宿主
> 都不给——不是"对话内没有、独立窗口有"。能力表因此是 5 项，`page_bar` 的
> `DOCK = false` 也是按事实写的（对话内从来没画过那条底栏）。

- 能力表只决定**入口可见性**；标注的领域层（表、工具、权限）与它无关，谁都不许把两者混在一起。
- `annotate: true` 这次不实现任何东西——留格子是为了让"将来只在独立窗口"这句话在代码里有落点。
- 测试守两件事：DOCK 的 `annotate` 必为 `false`（`the_dock_has_no_annotation`）；`quote`
  只在 DOCK 上为 `true`（`only_the_dock_quotes_into_a_conversation`）。

### 9.2 夜蓝底色的全值（S10 落地用）

只改底色与灰阶，语义色（`starlight` / `learner` / `success` / `warning` / `danger`）不动：

| 令牌 | 旧值 | 新值 |
|---|---|---|
| `canvas` | `#0A0E12` | `#0F141C` |
| `sky` | `#070A11` | `#090C12` |
| `surface` | `#111822` | `#151B25` |
| `surface_secondary` | `#0E141C` | `#11161E` |
| `surface_hover` | `#1A2230` | `#1F2734` |
| `raised` | `#19212C` | `#1D2531` |
| `paper` | `#15181D` | `#171E28`（2026-12-05 再抬一档，见下） |
| `border` | `#232C38` | `#2A3543` |
| `border_strong` | `#33404E` | `#3A4757` |
| `text_primary` | `#E7EBF0` | `#E9EDF4` |
| `text_secondary` | `#A1AAB8` | `#A6B1C0` |
| `text_muted` | `#7E8897` | `#7F8B9B` |
| `selection_fill` | `#3C4654` | `#3C4654`（不变） |

实算对比度（`b537f48` 换值时重算过一次，与下表一致）：

| 配对 | 旧 | 新 |
|---|---|---|
| `text_primary / canvas` | 16.2 | **15.7** |
| `text_secondary / canvas` | 8.3 | **8.5** |
| `text_muted / canvas` | 5.4 | **5.3** |
| `starlight / canvas` | 8.6 | **8.2** |
| `text_primary / paper` | 14.9 | **14.3** |

下限：`text_muted / canvas` ≥ 4.5，`text_primary / canvas` ≥ 12。新值两项都过，而且
**这几条下限现在是测试**（`palette_keeps_readable_contrast`）：以后换底色"好看但读不清"
会直接红。

**平面归属（2026-12-05 用户定，`e4a6fdd`）**：侧栏与状态栏从 `surface` 改到 `sky` ——
和顶栏同一圈夜空，内容（画布 + 阅读纸）在前景，分界靠 1px `border`。原来侧栏比内容
**亮**一档，相邻两块读成两种材料（用户："侧边栏和对话背景不一样"）。

| 平面 | 令牌 | 值 | L* |
|---|---|---|---|
| 顶栏 / 侧栏 / 状态栏 | `sky` | `#090C12` | 3.3 |
| 对话列（窗口底） | `canvas` | `#0F141C` | 6.2 |
| 阅读纸 | `paper` | `#171E28` | 11.0 |

**纸再抬一档（2026-12-05，同一轮补）**：`paper` 从 `#12171E` 抬到 `#171E28`
（L* 7.5 → 11.0）。原来纸与画布只差 1.3 L*，阅读区不像"一张纸"而像一块空白。
抬完之后四个平面的次序是：夜空 3.3（顶栏/侧栏/状态栏）< 画布 6.2（对话列）<
**纸 11.0** < 卡片 14.4 —— 纸是"被照亮的那张面"。

代价与核过的数：`text_primary / paper` 15.3 → **14.3**（下限 12），
`text_muted / paper` 5.2 → **4.8**（下限 4.5）。两条都进了
`palette_keeps_readable_contrast`——纸上的页码与提示也是直接印在纸上的弱文字。

## 10. 进度

- [x] 需求澄清（Q1–Q6 + 二轮 6 条全部答复）
- [x] 原型 v1（占消息区 / 发送收起 / 引用 / 页签条）
- [x] 原型 v2（宿主切换 + 四套底色对照 + 大纲 / 搜索 / 无详情）
- [x] 原型 v3（阅读盖住整个对话区；收起时大纲一起消失）
- [x] 现状核对（§3，17 条全部 `rg` 核过）
- [x] 底色定为**夜蓝**（`#0F141C`，全值见 §9.2）
- [x] **用户确认本文档 + 选定底色（夜蓝）**
- [x] **S1** 抽出 `ReaderState`（`apps/desktop/src/app/reader_state.rs`，49 个字段搬出 `WorkspaceView`；行为不变，253 个测试全绿，断言文字一字未改）
- [x] **S2 + S3**（合成一个 commit：互相依赖，拆开编译不过）页签栏收一份列表 `tab_strip(Vec<TabView>, active, mode, sink, scroll)`；右键菜单搬进 `reading/view.rs`，宿主报 `selection_menu_overlay`
- [x] **S4** `ReaderCapabilities::WINDOW` / `::DOCK`；`render_reader` 按表裁剪；两处 `chrome == Reader` 收成 `in_reader_window()`
- [x] **S5a** 页签进 `ReaderState`，`ChatState.reader` / `reader_collapsed`；`current_material`（库）与 `reader.tabs`（阅读）分家
- [x] **S5b** `with_reader(host, f)` 唯一状态入口（宿主那份在调用期间装进 `self.reader`，返回前换回，禁止嵌套）；`chat_reader_view` 阅读时盖住整个对话区；页签条 `TabSink::Chat` 走同一条实现；`ask()` 置收起
- [x] **S6** 引用到对话（右键菜单 + 引用条 + 随请求送出块区间）
- [x] S7 第一项：回答里的 citation chip 就地落在对话阅读器
- [x] **B：ReaderPane 实体**（见 §11 / §11.1）——`5e32b66` + `01dade9`，270 个测试全绿
- [x] S8 第一条入口：「+」在输入区、收起态也在（见 §11.2）——`3920af4`，272 个测试全绿
- [x] 收起 = 阅读器最小化成一条页签条；没有材料就连框一起消失（见 §11.2）——`a9de924`，273 个测试全绿
- [x] 引用卡片装进输入框（见 §11.2）——`fc8de46`，273 个测试全绿
- [x] **S10** 夜蓝底：`PALETTE` 12 个令牌 + 钉值测试 + 对比度重算，下限补成测试——`b537f48`，274 个测试全绿
- [x] 平面归属：侧栏/状态栏改夜空一档（内容在前景）——`e4a6fdd`，274 个测试全绿
- [x] 阅读纸抬一档（`#12171E` → `#171E28`，L* 7.5 → 11.0）：让阅读区重新像一张纸
- [x] **S9 撤销**（2026-12-05 用户：不需要持久化）；A3 只保留"会话级"那一半
- [x] **S11 文档**：`docs/decisions/0010-reader-in-conversation.md`（决定 6 条 / 为什么 /
      代价 5 条 / 未决 3 条，并在 0007 加一行"第 2 条已由 0010 部分修正"）；
      `GLOSSARY.md` 三个词（阅读面板 / 收起 / 引用到对话，各带 `_Avoid_`）；
      `capabilities-spec.md` 新增 `2.8 对话内的阅读`。纯文档，`docs_hygiene` 与
      `capabilities_evidence` 都过。

## 11. 交接：为什么先做 B（ReaderPane 实体）

### 现在的事实

`with_reader(host, …)` 把宿主的阅读状态**临时换进** `self.reader`。这个机制漏了四次，
每次都是同一个形状——**逃出同步窗口的代码会静默拿到错的那份状态**：

| 漏点 | 症状 | 修法 |
|---|---|---|
| 虚拟列表的项（prepaint 阶段生成） | 黑屏、无字、连调试边框都没有 | 项闭包里再进一次宿主 |
| 事件回调（渲染之后才跑） | 按钮点了没反应 | `reader_listener` 包一层 |
| 异步完成（渲染页 / OCR / 进度 / 翻译） | 永远"正在读取页面尺寸" | spawn 时捕获 host，回调里再进一次 |
| 右键浮层 | 右键无菜单 | 宿主在窗口根上画 `selection_menu_overlay` |

每一处都是**靠用户实机撞出来的**。判据很清楚：*"忘了调用"不会报错，只会让功能悄悄失效*。
2026-12-04 用户在最后一轮实机后仍报"还是不行"，具体卡在哪一步未定位——
这本身就是这条缝不可用的证据：连"哪一步坏了"都要靠猜。

### B 的目标形状

`ReaderPane` 是一个 GPUI 实体，**持有 `ReaderState`**，两个宿主都嵌入它：

```rust
pub(crate) struct ReaderPane {
    pub(crate) state: ReaderState,
    shell: WeakEntity<WorkspaceView>,   // 反向通道：状态栏、存偏好、开材料
}
impl Render for ReaderPane { … }        // 现有的 render_reader 链
```

于是：
- 异步任务挂在 pane 上（`cx.spawn(async move |pane, cx| …)`），完成时回到同一个 pane，
  **没有"查找宿主"这一步**；
- 元素 id / 滚动句柄天然唯一，prepaint 阶段的项闭包天然持有 pane；
- 事件回调用 pane 的方法，不存在改错状态；
- `with_reader` / `reader_installed` / `reader_listener` / `ReaderHost` 的换入语义
  全部删除。

### 三步（每步单独绿、可单独回滚）

1. **B1**：新建 `apps/desktop/src/app/reader_pane.rs`，`ReaderPane` 持 `ReaderState` +
   `impl Render`；`render_reader` / `toolbar` / `outline_panel` / `material_view` /
   `page_element` / `reader_page_slot` / `selection_{overlay,bar,card}` /
   `material_search_bar` / `snapshot_view` 搬成 pane 的方法（`self.reader.` → `self.state.`）。
   反向通道先只做两条：状态栏文字、存 `ui.json`。
2. **B2**：`reading/{load,search,selection,tabs}.rs` 的处理器搬成 pane 方法；
   需要回父层的事（开另一份材料、查知识、引用到对话）走 `ReaderEvent` + 父层 `match`。
3. **B3**：删 `with_reader` / `reader_installed` / `reader_listener` / `ReaderHost` 的换入语义；
   两个宿主改成 `.child(pane.clone())`；`reader_listener` 那条源级测试一并删掉。

### 不许破的东西

- 能力表 `ReaderCapabilities`（WINDOW / DOCK）仍是"两处差异"的唯一声明处；
- 页签栏仍然只有一份实现（`TabSink`）；右键菜单仍然只有一份实现；
- 对话页签里**盖住整个对话区**、发送时自动收起、收起到只剩页签条；
- 阅读核心不认识对话：`Excerpt` 仍是唯一出口，`Quote` 仍在 AI 层；
- 268 个测试全绿，且**不许放宽断言**。

## 11.2 「+」的位置（2026-12-04 用户改口）

> 加号不应该和页签放在一起，应该和发送消息的块里面。

改之前的两个症状，是同一处设计漏出来的：

| 症状 | 原因 |
|---|---|
| 新对话里根本没有 `+` | `+` 挂在对话内页签条右端，而页签条只在**阅读区展开**时才画；新对话默认收起 → 第一本书开不进对话（鸡生蛋） |
| 引用完看不见引用卡片 | 输入区有**两份实现**：折叠态（`chat_view`）自己写了一条裸输入行，展开态（`chat_reader_view`）用 `chat_composer`；引用卡片与 `+` 只长在后者，而引用完又会自动收起 |

改法（`3920af4`）：

- 输入区收成**一份** `chat_composer`：引用卡片 + 材料小列表 + 输入行（输入框 / `+` / 发送），
  两个状态共用；
- `+` 在输入行里、紧挨发送，点它展开那个**早就写好却打不开**的小列表（`dock_picker`
  以前从没被置 true）；
- 页签条只剩页签与「▾」收起。

同一天接着定稿（`a9de924`）：**收起态留一条页签条**——"这个框本身就是一个对话
阅读器最小化的地方"。于是三个状态：

| 状态 | 屏幕上 |
|---|---|
| 展开 | 阅读区（工具栏 / 检索 / 大纲 / 正文）+ 页签条（带 `▾`）+ 输入区 |
| 收起 | **只剩页签条**（没有 `▾`）+ 输入区；点页签就展开回那本书 |
| 一本都没开 / 关掉最后一本 | 页签条也不画——没有材料就没有阅读器 |

再一条同日的定稿（`fc8de46`）：**引用卡片装在输入框里**。原来是"卡片一行 + 输入框
一行"、两行各带边框，看着像框外的一条提示；现在一个框——卡片在框内顶部（`chat-composer-box`）、
输入行在框内底部，输入控件本身去掉边框与底色（`.appearance(false).bordered(false)`，
否则框里套框）。材料小列表仍在框外：它是下拉层。

两个连带修的东西：右键浮层的夹取从"窗口视口"改成"**面板自己的矩形**"（浮层画在
面板里，而页签条与输入区排在面板之后、画得更晚，靠窗口底边唤出的菜单会被它们盖住
——用户报的"操作栏可能被挡住"）；引用卡片底色从 `theme.background` 提到
`theme.muted`（与输入区同色时只剩 1px 边框，用户会以为"引用没显示"）。

守卫：`the_plus_lives_in_the_composer_and_shows_before_any_book_is_open`（新对话一帧之后
`+` 必须在、页签条必须不在；点开列表 → 挑一本 → 页签条与页面一起出现）、
`a_quote_chip_shows_while_the_reader_is_collapsed`（引用完已收起，卡片仍要画得出，
且它的矩形落在输入框 `chat-composer-box` 的矩形里）。

## 11.1 B 的落地记录（`5e32b66` + `01dade9`）

### 三步合成两个 commit，原因写在这里

§11 的 B1/B2 **没法各自编译**：状态一旦归面板，宿主上那 20 多个处理器就没有
`self.reader` 可读了——B1 若把处理器留在宿主，只能给它们再加一层"临时借用"
（`GpuiBorrow`），正是这次要拆掉的东西。所以实际切法按"通道"而不是按"渲染/处理器"：

| 实际步骤 | 内容 |
|---|---|
| `reader_pane.rs` | `ReaderPane { state, shell, material_search/hits/active_hit, library, pane_origin, workspace_root }` + `impl Render`；`render_reader` 变成一个方法 `reader_view`，正文/大纲/检索/选区/浮层/底栏全在它下面 |
| `reading/{view,load,search,selection}.rs` | `impl WorkspaceView` → `impl ReaderPane`，`self.reader.` → `self.state.`，`reader_listener(host, cx, f)` → `cx.listener(f)`（`this` 就是面板） |
| `reading/tabs.rs` | 页面状态操作归面板；"关掉最后一本该收起还是关窗"留在宿主 |
| 宿主 | `chat.rs::chat_reader_view` 与 `shell/reader.rs` 都 `.child(pane)`；窗口底栏搬进面板（`caps.page_bar` 管它） |

### 面板 → 宿主的通道：三条，各有各的边界

一开始把"设置状态栏"也做成同步回调，`progress_falls_back_to_the_visible_page…`
立刻用 `cannot update WorkspaceView while it is already being updated` 证明了
这条路不通：面板的监听器里回调宿主，宿主再回头碰面板就是重入同一个借用。
所以分成：

| 形态 | 用在 | 为什么 |
|---|---|---|
| 返回一句话 | `jump_to_page` → `Option<&'static str>`；`run_material_search` / `jump_to_hit` → 状态文本 / `HitJump` | 面板不写状态栏；谁调（面板监听器 / 宿主 / 测试）谁放到界面上。**宿主方法调面板也安全** |
| `ReaderEvent`（`cx.emit`，延迟到帧末） | `PersistPrefs`、`ReadingPosition`、`Quote`、`Translate`、`Lookup`、`OpenMaterial` | 要让宿主回头碰面板或写偏好的事。帧末时面板的借用已放开 |
| `WeakEntity<WorkspaceView>` | **只有**状态栏文字与 `record_failure` | 这两件只改宿主的标量/列表，不碰面板 |

`Translate` / `Lookup` 是补上的第一版遗漏：它们最初被写成同步 `self.shell(...)`，
而宿主落地时既要写面板的 `translating` / `translation`——从面板监听器进来就是重入。
边界现在一句话说得清，且有守卫 `the_pane_talks_to_its_host_through_events_only`
（`reading/*.rs` 里不许出现 `self.shell(`；`reader_pane.rs` 里只允许两处）。

### 偏离 §11 的地方（都是收口，不是放宽）

1. **`DOCK.page_bar`：`true` → `false`。** 对话内从来没画过那条底栏；这一格现在
   真的管渲染，表按事实写。`Outline` / `search` 两边仍为 `true`。
2. **`ReaderCapabilities::for_host(&ReaderHost)` 是"宿主 → 表"的唯一映射。**
   两个常量仍是声明的唯一处；加这一层是让"哪一处忘声明"写不出来。
3. **材料库快照进面板**：`library: id → 页数`，在 `reload_materials` 里
   `sync_reader_library` 推给所有面板。旧判据（`active_row(&materials)` 是否命中、
   翻页用哪份页数、空态提示）逐条等价，而阅读核心仍不持有 `Vec<MaterialRow>`。
4. **大纲折叠覆盖按"正在读的这本"记**（`state.active_material_id()`），原来按
   `current_material`——独立窗口里那个字段通常是空的，覆盖其实从来没存下来。
5. **面板发起的落盘写窗口那份页签**：原来在换状态期间调 `persist_ui`，会把对话的
   页签写进 `ui.json` 的 `reader_tabs`（阅读窗口的偏好被对话串味）。
6. **右键浮层改由面板自己画**（面板内坐标 = 窗口坐标 − prepaint 记下的面板原点）。
   两个可见差异：对话内不再被父容器原点整体偏移（以前会偏下偏右）；挡板只覆盖
   面板而不是整个窗口（点页签条不再顺带关菜单）。
7. **`page_render` 从 `ReaderState` 搬回 `WorkspaceView`**：它是概念页的渲染预览，
   借住在阅读状态里；写而不读的 `sections` 删掉。

### 测试的契约改动（不是放宽）

| 测试 | 处理 |
|---|---|
| `reader_ui_listeners_go_through_the_host_state` | **删除**。它守的机制（`reader_listener`）已经不存在 |
| `the_reader_state_is_owned_by_the_pane` | 新增：三件套的名字在九个源文件里都不许出现 |
| `the_pane_talks_to_its_host_through_events_only` | 新增：`self.shell(` 只许出现在状态栏与失败记录里 |
| `both_hosts_render_the_same_panel` | 新增：阅读窗口与对话内布局里都能找到面板自己的 `reader-toolbar-outline` / `reader-page-0` |

其余只改取数据路径：`view.reader.x` → `view.reader_state(cx).x` /
`view.reader_state_mut(cx).state.x`，`chat.reader.x` → `chat.reader_pane.read(cx).state.x`；
测试驱动面板动作用 `#[cfg(test)]` 的一行转发（`begin_selection` / `jump_to_page` /
`run_material_search` / …），实现仍只有面板上那一份。

### 验证

```
cargo fmt   -p ueberneon-desktop                      # 无 diff
cargo check -p ueberneon-desktop                      # 0 warning
cargo test  -p ueberneon-desktop                      # 270 passed / 2 ignored
cargo check --workspace                               # 干净
rg 'with_reader|reader_installed|reader_listener' apps/desktop/src   # 0 命中
```

`capabilities.md` 的证据符号跟着重命名（`quote_excerpt_into_chat`，原
`quote_selection_into_chat`），对话内那一行补上 `reader_pane.rs::ReaderPane`——
`capabilities_evidence` 机械校验通过。
