# 计划评审：reader-jump

- 计划：`docs/changes/2026-11-13-reader-jump.md`
- 结论：**需修改**（blocker 5 / concern 6 / suggestion 3）

## 发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| 1 | blocker | §1 目标第二条 vs §3 Step 2/Step 4 | 计划没有决定 `page_index` 到底是**命令**还是**衍生值**，而两种读法各有一个致命后果。若按 §1「`page_index` 只由当前实际看到的页决定」——即 `jump_to_page` 不写它——那么跳转期间所有**相对操作**都读到旧页：`turn_page` 用 `self.page_index + delta` 算下一页，跳转后立刻按 ▶ 会从旧页前进而不是从目标页；`load_page_range` 的 `focus_page` 决定哪一页跑扫描 OCR，会跑旧页；`apply_tab`/`persist_ui` 会把旧页写回标签与 `reading_positions`。若反过来让 `jump_to_page` 立刻写 `page_index`，§1「虚拟列表回调是 `page_index` 的唯一常规写者」当场不成立，而 Step 3 的跳过条件才是唯一防线。计划两处都没写，实现时必须临时选一个。 | §1 目标；§3 Step 2「置 `pending_jump` → `load_page_range(...)`」（没有 `self.page_index =`）；`apps/desktop/src/app/mod.rs:3773-3774`（`turn_page` 读 `self.page_index`）；`mod.rs:3240`（`let focus_page = self.page_index;`）；`apps/desktop/src/app/shell/mod.rs:664,691`（`sync_active_tab` 把 `self.page_index` 写回标签）；`shell/mod.rs:246,256,269`（`open_material_at` 先写 `tabs[pos].page_index = target`，随后 `persist_ui → sync_active_tab` 又用 `self.page_index` 覆盖回来） | §1 与 Step 2 二选一写死：①**衍生式**：`jump_to_page` 不写 `page_index`，必须同时给出 `turn_page`/`focus_page`/`apply_tab`/`persist_ui` 的替代取值（例如都改用 `pending_jump.unwrap_or(page_index)`），代价写明；②**命令式**：`jump_to_page` 立刻写 `page_index`，把 §1 第二条改成「除 `jump_to_page` 外的唯一写者是虚拟列表回调」——这是本仓库能接受的最小语义。选 ② 时 Step 3 必须按 #2 补全。 |
| 2 | blocker | §3 Step 3 | 「`pending_jump.is_none()` 时才写 `page_index`」只挡住了赋值，挡不住同一段里的 `changed` 与 `defer_in(notify)`。跳转在飞行中时 `page_index`（旧值或已写入的目标值）与可见范围中点必然不等 → `changed = true` → 每帧 `defer_in` 里 `persist_ui + cx.notify()` → 再渲染 → 再 `changed = true`。结果是一个**直到跳转完成才停的满速重绘循环**，并且每帧把旧页写进 `reading_positions`/标签页；若 `pending_jump` 因 #3 泄漏，这个循环就变成永久的。 | `apps/desktop/src/app/mod.rs:5787-5788`（`changed` 在赋值前算）、`5801-5806`（`if changed { cx.defer_in(... persist_ui; cx.notify()) }`） | Step 3 改成「`pending_jump.is_some()` 时整段跳过：不写 `page_index`、`changed` 视为 `false`、也不因为本帧提交 `load_page_range`」；把守卫放在 `let center = ...` 之后、`changed` 之前，而不是只包住赋值。 |
| 3 | blocker | §3 Step 4、§5 风险表第一行 | `pending_jump` 是一个新的可变字段，但计划只定了「谁能置位」，**没有定谁负责清空**，而它有三条会泄漏（或被错误消费）的路径：①**切材料**：跳转 A 书后立刻切标签到 B 书，`apply_tab → load_current_page` 把 `page_load_gen` 加一，A 的完成分支被 `3388` 早退丢弃（`pending_jump` 不动），B 的完成分支拿着 A 的目标页去 `scroll_to_item` → 把 B 书滚到别的页；②**缩放**：Step 4「缩放锚点分支不变」没写 `take()` 放在 `match anchor` 之前还是之后——放在 `None` 分支里，缩放那一次完成不消费 `pending_jump`，之后的写回全被抑制（叠上 #2 就是永久重绘）；放在 `match` 之前，缩放会**静默吞掉**用户的跳转（点了目录页不跳，也没有提示）；③**根本没有完成分支**：`load_page_range` 在 `current_material == None` 或 `pages_total == 0` 时直接 `return`，不发任务也永不清 `pending_jump`。③ 有现成的触发路径：材料标签没选中材料时工具栏照样渲染，页码范围输入框可用，回车后 `load_current_page` 早退、`pending_jump` 永久挂着。 | `shell/mod.rs:747-749`（`apply_tab` 切材料 → `load_current_page`）；`mod.rs:3388-3390`（早退不消费）、`3408-3423`（anchor 分支与 `scroll_to_item` 的关系未定）；`mod.rs:3199-3207`（`current_material`/`pages_total==0` 早退）；`mod.rs:3169-3172`（`load_current_page` 同样早退）；`mod.rs:1226-1236`（页码输入框无 material 也写 `page_index`）；`apps/desktop/src/app/pages/materials.rs:42-53`（工具栏无条件渲染，标题「未选择材料」） | 在 §3 写 4 条不变式：`pending_jump` 只由 `jump_to_page` 置位；**`current_material` 改变时清空**（`open_material_at`/`apply_tab` 入口）；**`load_page_range` 任一早退分支清空**；**每次完成分支无条件先 `take()`**，并写明缩放与跳转同时发生时谁赢（推荐：跳转赢，缩放锚点丢弃，或反之但要在状态栏说明）。再补一条测试：跳转飞行中切到另一份材料，另一份材料落在自己的页而不是目标页。 |
| 4 | blocker | §1 验收第三条 vs §3 Step 4 | 验收标准写的是「异步渲染完成用**捕获的 target** 滚动，不读 `self.page_index`」，Step 4 实现的却是 `pending_jump.take().unwrap_or(this.page_index)`——在**完成时刻读字段**，不是捕获。这正是本 bug 的形状（异步回调读自身状态），计划只是把被读的字段从 `page_index` 换成了 `pending_jump`，并把「读什么」交给一个生命周期未定义（#3）、守卫不完整（#2）的字段。计划没有论证为什么不用更小的做法：在 `load_page_range` 里把目标页当场求出来、作为局部量捕获进 `cx.spawn` 的闭包，目标随任务一起死，跨材料泄漏与泄漏不消费这两个问题结构性消失，也不需要新字段。 | §1 第三条；§3 Step 4 原文；`mod.rs:3226-3245`（`cx.spawn` 前已在捕获 `pages_total`/`focus_page` 等局部量，加一个 `jump_target` 是同一形状）；`mod.rs:3385-3423`（完成分支） | 若坚持 `pending_jump`：§1 第三条改成「完成分支用 `pending_jump` 里记录的目标滚动」，并补齐 #3 的清理不变式。若采纳更小做法：`load_page_range(lo, hi, notify, jump_target: Option<u32>, cx)`，完成分支 `let target = jump_target.unwrap_or(this.page_index)`，删除 `pending_jump` 字段；此时 §1 第三条字面成立。二选一，不能两个都写。 |
| 5 | blocker | §1 第二条、§3 Step 5 | 「单入口」的覆盖面没有核对完整，而且验收条件不可证伪。全仓 `page_index` 的赋值点共 **9 处生产代码**（下面「核实过的现状」列全），Step 5 只点名了 6 处，漏了导入完成时 `this.page_index = 0` 与 `load_current_page` 里越界夹取 `self.page_index = pages_total - 1`。前者在「上一本书还有 `pending_jump`」时会喂给新书（#3 ①的同一条路），后者是 `load_current_page` 被缩放/切标签调用时的真实写入。「唯一常规写者」里的「常规」无法判定——`grep 'self.page_index ='` 要么只剩一处、要么不是。 | `mod.rs:1588`（导入完成 `this.page_index = 0;`）；`mod.rs:3186-3188`（`if self.page_index >= pages_total { self.page_index = pages_total - 1 }`）；漏点之外 Step 5 已覆盖的：`mod.rs:1230`、`mod.rs:3774`、`mod.rs:5788`、`materials.rs:295`、`materials.rs:431`、`shell/mod.rs:263`、`shell/mod.rs:747` | §1 第二条改写成可 grep 的断言：「`rg 'self\.page_index =|this\.page_index =' apps/desktop/src` 只命中 `jump_to_page`、虚拟列表回调、`load_current_page` 的夹取三处，且前两处有注释说明各自的角色」；Step 5 补上 `mod.rs:1588`（导入 → 走 `jump_to_page(0)`）与 `mod.rs:3187`（决定保留在 `load_current_page` 还是挪进 `jump_to_page`）。测试里直接写 `view.page_index = target` 的两处（`mod.rs:7589`、`mod.rs:7842`）也要列出改法，否则测试在验证一个设计禁止的状态。 |
| 6 | concern | §0 时序第三句 | 「下一帧列表仍按旧滚动位置算出 0 并覆盖」的**机制**属实，但 `0` 只在视口里恰好一页时成立：回调算的是可见范围中点 `(first+last)/2`，视口两页时是 1、三页时是 2。这不影响修法，但影响「回到原页」的可复现描述与回归测试的期望值。 | `mod.rs:5786-5788`；§0 表格里引的代码与 `5786-5788` 逐字一致 | 把这句改成「按旧滚动位置算出的可见范围中点（单页视口时即第 0 页）覆盖」，回归测试按中点算期望值，不要写死 0。 |
| 7 | concern | §1 目标第一句、§2「`page_index` 只由当前实际看到的页决定」 | 「当前实际看到的页」在本仓库有两个互相差 ±1 的定义：`reader_top_anchor` 用**视口顶部页**（缩放恢复用它），虚拟列表回调用**可见范围中点**（`page_index` 用它），而页码框/大纲高亮按 `page_index` 显示。跳转后用 `ScrollStrategy::Top` 对齐页顶，视口里出现 ≥3 页时，`page_index` 会稳定在 `目标+1`，页码框显示「目标+2 / N」。计划把两种语义都收进「唯一写者」，但没说哪一种赢。 | `mod.rs:3439-3452`（顶部页 + 页内比例）；`mod.rs:5786`（中点）；`materials.rs:104`（`view.page_index + 1` 显示）；`materials.rs:204`（大纲高亮用 `page_index + 1`）；`mod.rs:3423`（`ScrollStrategy::Top`） | 在 §1 写明 `page_index` 的定义就是「可见范围中点的页」，并把它和 `reader_top_anchor`（视口顶部）的区别写一行；若希望页码框显示**页顶页**，那是另一个改动，进 §2 非目标。 |
| 8 | concern | §3 Step 1、§5 风险表第三行 | Step 1（抽 `page_for_offset` + 改写 `reader_top_anchor`）**不是修这个 bug 所必需**：跳转路径不经过 `reader_top_anchor`，它只在缩放时被调用。而 §5 的应对写的是「缩放分支原样保留」——Step 1 恰恰改的是缩放锚点的**生产者**，两者矛盾；「测试覆盖 `reader_offset_for` 的 roundtrip」证明的是这两个函数互为逆，证明不了缩放后视口回到原处（`set_offset` 那一段）。 | `mod.rs:3751-3762`（`set_reader_zoom` 是 `reader_top_anchor` 的唯一调用方，锚点在 `3757-3759`）；`mod.rs:3439-3452`；`mod.rs:6327-6338`（`READER_PAGE_PAD = 0.0`，所以逆函数确实成立，roundtrip 不是空测）；`mod.rs:3408-3420`（缩放恢复走 `set_offset`，不经 roundtrip） | 要么把 Step 1 单独成一个 commit（可独立回滚），要么承认它是本轮的纯重构并给出理由；§5 的应对改成「缩放链路：`reader_top_anchor → reader_offset_for` 逐页 roundtrip + 一次滚轮缩放后 `reader_scroll.offset()` 断言」，别只写「分支原样保留」。 |
| 9 | concern | §3 Step 5 | `jump_to_page` 的**副作用集合**没定义（`cx.notify()`？`persist_ui`？`status`？`hits.clear()`？），而现有 6 个入口的副作用本来就不一样，只统一「写 `page_index` + 加载」等于把差异留给每个调用点，单入口是名义上的。 | `mod.rs:1230-1236`（页码框：不 `persist_ui`、清空输入框）；`mod.rs:3773-3776`（`turn_page` 调 `persist_ui`）；`shell/mod.rs:748-749,269`（`apply_tab` 清 `hits`/`active_hit`；`open_material_at` 调 `persist_ui`）；`mod.rs:3035-3040`（`open_evidence` 另写 `status`） | Step 5 写明 `jump_to_page` 做哪几件事（建议：夹取 → 置目标 → 发起加载 → `cx.notify()`），并注明哪些副作用留在调用方（`status`、`hits.clear`、输入框清空），避免 6 个调用点各写一份。 |
| 10 | concern | §1 验收最后一条、§6 验证命令 | 「`cargo test -p ueberneon-desktop` 全绿」与一条既有断言冲突却没写：`jumping_to_a_hit_switches_to_the_materials_book` 在 `jump_to_hit` 之后**同步**断言 `page_index == 6`。按 Step 4 的异步语义（目标在完成分支才生效），这条断言要么必须改成「先 `paint`/`run_until_parked` 再断言」，要么说明 `jump_to_page` 仍然同步写 `page_index`（回到 #1 ②）。AGENTS §6 要求改行为时同步改测试并列出，计划里没有这一项。 | `mod.rs:7856`（`assert_eq!(view.page_index, 6, "1-based page 7 is index 6");`）；`shell/mod.rs:263`（`open_material_at` 现在同步写 `self.page_index`） | 在 Step 5/Step 6 明确列出「改 `jumping_to_a_hit_switches_to_the_materials_book` 的断言时机」；若选了 #1 的 ②，写清该断言不变。 |
| 11 | concern | §3 Step 6、§1 验收 | Step 6 的两条测试都没有证明**回归被修**：roundtrip 是纯函数数学，`jump_to_page` 那条只测 `pending_jump` 的记账。真正要断言的「跳转后页面/页码停在目标而不是可见范围中点」没有任何一条测试。仓库现有 PDF fixture 最大 4 页（`sample-outline.pdf`），但这个回归**不需要长书**：4 页书跳到第 4 页，首帧可见范围 0..1 的中点就是 0，旧代码必然覆盖，够用。 | `tests/fixtures/`：`sample-cjk.pdf` 1 页、`sample-outline.pdf` 4 页、`sample-searchable.pdf` 2 页；`mod.rs:6609-6612`（`paint()` 辅助函数可驱动一帧）；`mod.rs:5786-5788`（覆盖行为） | Step 6 加一条：`import_file(sample-outline.pdf)` → `jump_to_page(3)` → `run_until_parked` + `paint` → 断言 `page_index == 3` 且再 `paint` 一次后仍为 3（中点覆盖不回来）。这条同时能证伪 #2 的重绘循环（`paint` 两帧后状态不抖）。 |
| 12 | suggestion | §3 Step 2 | `jump_to_page` 里重算 `页-1..页+1` 等于把 `load_current_page` 的窗口计算抄了第二份，同时绕开了 `load_current_page` 现有的 `pages_total == 0` / `pdf_error` 处理（这才是 #3 ③ 的成因）。 | `mod.rs:3169-3192`（`load_current_page` 已算 `lo/hi` 并处理空材料）；Step 2 原文「`load_page_range(页-1, 页+1, true, cx)`」 | Step 2 改成「置目标 → `load_current_page(cx)`」（它本来就从 `page_index` 取窗口）；若选 #1 的衍生式，则给它一个显式页码参数，仍保持单一窗口计算。 |
| 13 | suggestion | §5 回滚 | 「单 commit，`git revert` 即可」与 Step 1-6 的内容不匹配：里面有纯重构（Step 1）、状态语义变更（Step 2-4）、调用点替换（Step 5）、测试（Step 6）。合成一个 commit 后没法只回滚重跑 Step 1。 | §5 回滚行；AGENTS §0「一个 commit 只做一件事」 | 拆 3 个 commit：①纯函数 + 缩放链路测试（纯重构）；②`jump_to_page` + 单入口替换（行为修复）；③补/改测试（既有断言 + 新回归）。回滚口径按 ②单独说明。 |
| 14 | suggestion | §2 非目标 | 非目标里写「不改 `DocTab.page_index` / `reading_positions` 的持久化语义」。若最终选 #1 的**衍生式**，这条不成立：`sync_active_tab` 会在跳转飞行中把旧页写进标签与 `reading_positions`（再由 `persist_ui` 落盘），「上次看到第几页」实际记错。这不是改格式，但确实改了**记录什么值**。 | `shell/mod.rs:664-691`；`mod.rs:4705-4738`（`persist_ui` 落盘 `positions`）；`mod.rs:171`（`DocTab::pref` 写 `page`） | 选了衍生式就把这句改成「持久化格式不变；`reading_positions` 记录的是 `pending_jump.unwrap_or(page_index)`」；选了命令式（#1 ②）则原文保留。 |

## 核实过的现状

- §0 的机制成立：`v_virtual_list` 的 item 闭包在每次 prepaint 里无条件写 `this.page_index = center`（`mod.rs:5786-5788`），而 `load_page_range` 的完成分支在**完成时刻**读 `this.page_index` 再 `scroll_to_item`（`mod.rs:3421-3423`）——跳转 → 下一帧回调覆盖 → 完成分支读到被覆盖的值，链条与计划一致。回调只在重渲染的帧里跑（`gpui-base-0.9.1/src/virtual_list.rs:600-712`：`prepaint` 里先消费 `deferred_scroll_to_item` 再算 `visible_range` 并调 `render_items`），因此 `scroll_to_item` 之后的下一帧回调拿到的正是目标范围——`pending_jump` 只需活到那一帧，不需要更长。
- `scroll_to_item(&self, ix: usize, strategy: ScrollStrategy)` 存在且语义是**非严格**（`virtual_list.rs:100-107`，`scroll_strict: false`）：目标项已完全可见时**不滚动**。§2 非目标「不改虚拟列表库」属实，但这个非严格语义意味着「跳到当前视口内的页」不会移动视口，验收「页面到位」在相邻页跳转上不成立——这一点计划未提，也不影响主 bug。
- `page_index` 的生产写入点共 9 处：`mod.rs:1230`（页码框）、`mod.rs:1588`（导入完成 =0）、`mod.rs:3187`（`load_current_page` 越界夹取）、`mod.rs:3774`（`turn_page`）、`mod.rs:5788`（虚拟列表回调）、`pages/materials.rs:295`、`pages/materials.rs:431`（两处目录点击）、`shell/mod.rs:263`（`open_material_at`）、`shell/mod.rs:747`（`apply_tab` 切材料）。另有 `shell/mod.rs:172,180,246,256,312,578,591,691` 写的是 `DocTab.page_index`（读 `self.page_index` 或 `reading_positions`），不是本字段。Step 5 覆盖 7 处，漏 `1588` 与 `3187`（见 #5）。
- 计划引用的既有 API 全部存在，签名一致：`reader_offset_for(metrics: &[(f32,f32)], page: u32, fraction: f32, zoom: f32) -> gpui::Pixels`（`mod.rs:6327`）；`reader_top_anchor(&self) -> (u32, f32)`（`mod.rs:3439`，唯一调用方是 `set_reader_zoom`，`mod.rs:3758`）；`load_page_range(&mut self, lo, hi, notify, cx)`（`mod.rs:3198`）；`open_material_at(&mut self, material_id: &str, page: u32, cx)`（`shell/mod.rs:226`，`page` 是 1-based，内部 `saturating_sub(1)`）；`v_virtual_list(view, id, item_sizes: Rc<Vec<Size<Pixels>>>, f)`（`gpui-base/virtual_list.rs:139`）。
- 「四个入口都经 `open_material_at`」这条基本成立但少一处：命中列表 `jump_to_hit → open_evidence → open_material_at`（`mod.rs:3087-3142`）、提案页 `open_evidence`（`mod.rs:5270,5444,6272`、`pages/proposals.rs:1104`）都走它；目录两条与页码框、`turn_page` 是各自直写（`materials.rs:295,431`、`mod.rs:1230`、`mod.rs:3774`）。
- 失败语义现状：`load_page_range` 对 `current_material == None` / `pages_total == 0` 静默 `return`（`mod.rs:3199-3207`），`load_current_page` 对空材料会写 `pdf_error`（`mod.rs:3173-3183`）。Step 2 绕开 `load_current_page` 后，空材料跳转会变成「什么都不发生」——这一条计划未写，与 #3 ③ 同源。
- 依赖方向无变化：改动全在 `apps/desktop`（`apps/desktop/Cargo.toml` 无新增依赖；`page_for_offset` 与 `reader_offset_for` 同在 `app/mod.rs`，不下沉到 crate），§4「无依赖变更」属实。没有跨层数据格式、没有 migration、没有持久化字段变更——§2 非目标与 §5 回滚「无数据影响」在**格式**层面成立。
- 来源可追溯：`agent/retro-capabilities` 分支的 `docs/capabilities.md` 确有这一行（偏移列「点了跳不过去：页码瞬跳又回到原页」），与 §0 描述一致。
- 既有测试会被影响的两处已核实：`mod.rs:7856` 同步断言 `page_index == 6`；`mod.rs:7589`、`mod.rs:7842` 直接写 `view.page_index`（见 #5/#10）。

## 无法判断

- **切换标签时 `pending_jump` 该不该跨材料存活**取决于产品意图（「点了目录又立刻切走，回来应该在哪一页」）。计划没写，我也无法从代码推断，但无论选哪个都必须写进 §3，否则就是 #3 的泄漏。
- **`sample-outline.pdf` 的 4 页在测试窗口高度下可见范围是 1 页还是 2 页**（决定首帧 `center` 是 0 还是 1），需要跑一次 `paint` 才知道；#11 的断言建议按「跳转目标 ≠ 首帧中点」写，不要写死具体中点值。
- **UI 手动验证能否执行**：§6 的手动项需要 GPUI 窗口 + 一份多页 PDF；按 AGENTS §0，给用户的验证命令应带 worktree 前缀（`cd .worktrees/reader-jump && scripts/dev-desktop.sh`），计划里只写了 `scripts/dev-desktop.sh`。

不通过

---

## 偏差复审（reader-jump）

- 计划：`docs/changes/2026-11-13-reader-jump.md`（§7 偏差表 E1–E5）
- 实现：`f522609`（`apps/desktop/src/app/mod.rs`、`apps/desktop/src/app/pages/materials.rs`、`apps/desktop/src/app/shell/mod.rs`）
- 本轮范围：只审「实现偏离计划的部分」及其连带后果，不重扫上一轮已 closed 的项
- 结论：**需修改**（blocker 4 / concern 5 / suggestion 2）

### 一、上一轮 5 条 blocker 的关闭情况

| # | 上轮 blocker | 结论 | 证据 |
|---|---|---|---|
| 1 | `page_index` 是命令还是衍生值没定 | **部分 closed** | 身份已定死为衍生值：字段注释 `mod.rs:669-672`、`jump_to_page` 文档 `mod.rs:3169-3173`，`jump_to_page` 不写字段（`mod.rs:3183-3186`）。`turn_page` 改为按可见页相对移动（`mod.rs:3792`，语义正确）。但上轮要求的「`focus_page` 的替代取值」没做：`mod.rs:3268` 仍是 `let focus_page = self.page_index;` → 见 B3；`mod.rs:3427` 仍读 `this.page_index` → 见 C2 |
| 2 | `pending_jump.is_none()` 只挡赋值、挡不住 `changed`/`defer_in` 满速重绘 | **closed（结构性消失）** | `changed = this.page_index != center` 后立刻赋值（`mod.rs:5805-5806`），`defer_in` 只在 `changed` 时提交（`mod.rs:5819-5825`）。稳态下 `page_index == center`，`changed` 恒 `false`。`grep -rn pending_jump apps/` 无命中（只剩计划文档里的提法） |
| 3 | 谁负责清空跳转意图（三条泄漏路径） | **closed（字段不存在）** | `pending_jump` 已按 E1 取消：`grep -rn "pending_jump" apps/` 0 命中。①跨材料：目标随闭包死，A 的完成分支被 gen 早退丢弃（`mod.rs:3402-3404`），不会再喂给 B；②缩放：`scroll_to` 只作用于 `None` 分支（`mod.rs:3447-3454`），缩放分支走 `pending_zoom_anchor.take()`（`mod.rs:3436-3446`），互不消费；③无完成分支：`jump_to_page` 自己先挡掉 `current_material == None` / `pages_total == 0`（`mod.rs:3176-3182`），不再有挂起状态 |
| 4 | 完成分支在完成时刻读自身状态 | **closed（滚动）/ 残留（大纲）** | 滚动只用捕获的 `scroll_to`（`mod.rs:3450-3453`），完成分支不再出现 `scroll_to_item(this.page_index…)`。但同一段里 `default_collapsed(&this.outline, Some(this.page_index.saturating_add(1)))`（`mod.rs:3427`）仍在完成时刻读衍生字段 → C2 |
| 5 | 遗漏的写入点 `1588`（导入 =0）与 `3187`（越界夹取） | **`3187` closed，`1588` 只删未替换 → 见 B2** | `3187` 的夹取改成局部量 `let page = self.page_index.min(...)`（`mod.rs:3206`），不再写字段。`1588` 直接删除（`git show f522609 -- apps/desktop/src/app/mod.rs`，`- this.page_index = 0;`），没有换成上轮建议的 `jump_to_page(0)`；导入完成只剩 `attach_material_tab` + `load_current_page`（`mod.rs:1586-1593`） |

### 二、`grep -n "page_index = " apps/desktop/src` 现在有几个生产写入点

| 命中 | 类型 | 为什么安全 |
|---|---|---|
| `mod.rs:5806` `this.page_index = center;` | **唯一**生产写入点 | 虚拟列表回调，写的是「本帧可见范围中点」，与字段语义一致；紧邻 `changed` 判定（`5805`） |
| `shell/mod.rs:172,180,246,256,312,578,591,691` | `DocTab.page_index` | 另一个类型（`mod.rs:138` 的 `pub page_index`），是「切回来还在」的标签持久值，不是实时页字段 |
| `mod.rs:7663` | 测试代码 | `view.tabs[mat_tab].page_index = target;`，同上，且是唯一能设定「上次看到第几页」的入口 |
| `mod.rs:1020` `page_index: 0` | 初始化 | 构造时默认值 |
| `crates/pdf/src/lib.rs:383`、`crates/material/src/lib.rs:582`、`src/pdf/pdfium.rs:378` | 同名局部变量 | 与 `WorkspaceView` 无关 |

结论：**生产写入点确实只剩虚拟列表回调一处**，E2 的声明属实。但这只证明「没有第二个写者」，不证明「读这个字段的地方都还成立」——读点共 6 处（`materials.rs:104,204`、`mod.rs:3268,3427,3792`、`shell/mod.rs:664`），其中 2 处在跳转语义下读到的是旧页（B3 / C2）。

### 三、本轮新发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| B1 | blocker | `mod.rs:1329-1334` + `shell/mod.rs:750` + `mod.rs:3203-3210` | **「重启后回到上次页」被静默取消。** `restore_tabs → apply_tab → jump_to_page(saved)` 发起的加载带着 `Some(target)`；紧接着 `defer_page_load` 无条件再发一次 `load_current_page`，读的是还没被列表写过的 `page_index`（=0），`scroll_to: None`。第二次加载把 `page_load_gen` 顶掉，第一次的完成分支早退 → **再没有任何一次加载会滚动**。改前这里靠「完成分支读 `self.page_index`（=恢复页）」偶然成立，改后这个兜底被 E1 拿掉了。 | `mod.rs:1329`（restore_tabs）、`1333-1334`（defer_page_load）、`3160-3166`（defer 体）、`3253`（gen+1）、`3402-3404`（gen 早退，`scroll_to` 一起丢）、`3210`（第二次加载 `None`）；`shell/mod.rs:750`（恢复走 jump） | `defer_page_load` 里加一行：`if this.page_loading { return; }`（已有字段 `mod.rs:675`），或在 `load_page_range` 里「有在飞的跳转加载时不接受 `None` 请求」。并补测试：`restore_tabs` 到第 N 页 → `run_until_parked` + `paint` → 断言 `reader_top_anchor().0 == N`（顶部页，`ScrollStrategy::Top` 下确定；不要断言 `page_index`，那是可见范围中点，窗高不同会差 ±1） |
| B2 | blocker | `mod.rs:1586-1593`（导入完成）+ `shell/mod.rs:172,180` | **导入后不再回到第 1 页，而且把上一本书的页码写进了新标签。** 删掉 `page_index = 0` 后：`attach_material_tab` 把当时的 `page_index`（上一本书的页）写进新标签与 `pos`（`shell/mod.rs:172,180`），`load_current_page` 按这个页号取窗口且**不滚动**；`reader_scroll` 的偏移跨材料从不重置（全仓只有 `3445/3451/3471/5832` 四处用到它），列表在 prepaint 里把越界偏移钳到内容底部（`gpui-base-0.9.1/src/virtual_list.rs:647-656`）→ 换到更短的新书就停在**末页**，更长的书停在同像素位置。无报错、无提示。这正是上轮 blocker 5 建议的 `jump_to_page(0)` 没落地的后果。 | `git show f522609 -- apps/desktop/src/app/mod.rs`（`- this.page_index = 0;`）、`mod.rs:1588-1593`、`shell/mod.rs:163-186`、`mod.rs:3206-3210`、`virtual_list.rs:647-656` | 导入完成分支改成 `this.jump_to_page(0, cx);`（保留 `load_current_page` 也可以，但必须在 `current_material` 换人之后**先**把目标显式给出来）；或给材料切换加一条「滚到第 1 页」的显式路径，并补测试：读着 A 的第 N 页导入 B（页数 < N）→ 断言请求范围是 `(0,1)` |
| B3 | blocker | `mod.rs:3268` | **扫描页跳转后拿不到文字层，静默。** `focus_page` 仍是 `self.page_index`，跳转飞行期它是**旧页**；于是 `index == focus_page` 只对旧页成立（`mod.rs:3373`），目标窗口里没有一页会跑 `ocr_page_chars`/`page_text_with_doc`。而目标页随后被 `reader_pages` 覆盖（`mod.rs:5816` 的 `!covered` 不成立），不会再触发一次带新 `focus_page` 的加载 → 跳进扫描页就是永久无字符盒、无文本。改前 `page_index` 在跳转时被写成目标页，这条路径成立；这是 E1 的直接后果，也是上轮 blocker 1「必须给出 `focus_page` 的替代取值」的欠账。 | `mod.rs:3268`、`3373-3395`、`5816`、`3447-3454`（相邻页 OCR 明确留给「成为当前页」时） | `load_page_range` 里改成 `let focus_page = scroll_to.unwrap_or(self.page_index);`——目标页本来就是这次请求的入参，不需要新字段。补测试：两页扫描 fixture 上 `jump_to_page(1)` 后 `reader_pages` 里第 1 页 `chars` 非空 |
| B4 | blocker | `mod.rs:7674-7678`、`7934-7938`、`3256`、`3420` | **新断言与被修的行为无关，放宽后仍绿。** `reader_loading_range` 在**请求时刻**被同步写入（`3256`，早于任何 `await`），完成时清空（`3420`）；两条断言都在同一个 `handle.update` 闭包里、`run_until_parked` 之前执行，所以只证明「发起了加载」，不证明「跳转落地」。把完成分支改回 `scroll_to_item(this.page_index as usize, …)`（原 bug）或把 `scroll_to` 整个丢掉，这两条测试依然全绿。AGENTS §6 明写「不要为了通过而放宽断言」，而 E4 正是把 `assert_eq!(page_index, target)` 换成了请求侧断言。顺带：`mod.rs:8539` 的 `assert_eq!(view.page_index, 0)` 已成同义反复（跳转不再写该字段），其上注释「越界页码会被夹回 0」不再被任何机械检查覆盖。 | `mod.rs:3256`、`3420`、`3402-3404`、`7674-7678`、`7934-7938`、`8535-8543`；`git show f522609` 里被删掉的 `assert_eq!(view.page_index, 6, …)` | 留一条请求侧断言可以，但必须补一条落地断言：`import_file(sample-outline.pdf)` → `jump_to_page(3)` → `run_until_parked()` → `paint(handle, &mut cx)` ×2 → 断言 `view.page_index == 3`（第二帧后仍是 3，同时能证伪「中点覆盖」）。`paint` 辅助函数现成（`mod.rs:6647`）。`8539` 改成断言被请求的范围 `== (0,1)` |
| C1 | concern | `mod.rs:5816-5818` + `3402-3404` | **衍生加载会把跳转命令顶掉。** 可见范围补齐走的也是 `load_page_range(..., None)`，它 `page_load_gen += 1` 后，跳转那次加载的完成分支早退 → `scroll_to` 永不执行、也没有任何提示（用户点了目录，页面不动）。触发条件：跳转请求之后的一帧里可见范围未被 `reader_pages` 覆盖（刚滚过一页后的那一两帧就是这样），100ms 内完成。跳转与补齐共用一个「最新者赢」的 gen，命令被衍生值抢占，方向反了。 | `mod.rs:5810-5818`、`3253`、`3402-3404`、`675`（`page_loading`）、`5754`（已在用的同一字段） | 补齐分支加一个条件：`if !covered && !this.page_loading && this.reader_loading_range != Some((lo, hi))`——在飞的加载优先，等它完成后再按新的可见范围判定。 |
| C2 | concern | `mod.rs:3427` | 完成分支仍读 `this.page_index` 决定大纲默认展开。跳进一份尚未展开过的材料时，展开的是**上一本书的页**附近的分支（改前是目标页）。影响仅限首次打开，但它是「完成分支读自身状态」的同类残留，正好落在 §1 第三条要守的那句话上。 | `mod.rs:3425-3429` | 用 `scroll_to.unwrap_or(this.page_index)`（与 B3 同一处取值），或把这段挪到完成分支之外 |
| C3 | concern | `mod.rs:1229-1236` + `3176-3182` | 页码输入框在「没有选中材料 / 材料还没解析出页」时静默无事发生：输入框照样被清空（`1232-1235`），`jump_to_page` 静默 `return`（`3178-3181`）。改前至少会经 `load_current_page` 写入 `pdf_error`（`mod.rs:3197-3204`）。上轮 blocker 3③ 指的就是这个入口。 | `mod.rs:1229-1236`、`3176-3182`、`3197-3204` | 在 `jump_to_page` 的两个早退分支写 `self.status`（例如「先选中一份材料」），并 `cx.notify()`；成本一次字符串赋值 |
| C4 | concern | 计划 §1 第 2 条、§3 Step 6、§5 风险表前两行 | 偏差已写进 §7，但 §1/§3/§5 仍以 `pending_jump` 为验收与风险描述（「`pending_jump` 未清空时跳过回写」「`jump_to_page` 后 `pending_jump` 被清空」）。按这批验收项去核对实现会得出「未完成」，而字段根本不存在——验收清单变成不可核对。AGENTS §0 要求实现偏离时回写文档。 | 计划 `:27`、`:56`、`:70-71`；`grep -rn pending_jump apps/` 0 命中 | 把 §1 第 2 条改成「`rg 'self\.page_index =|this\.page_index =' apps/desktop/src` 只命中虚拟列表回调一处」；§3 Step 6 改成「跳转后完成分支用捕获的 `scroll_to` 滚动」；§5 前两行随 `pending_jump` 一起删掉 |
| C5 | concern | 提交粒度 | 一个 commit 同时做了：纯重构（`page_for_offset` 抽取 + roundtrip 测试）、行为修复（`jump_to_page` + 6 个入口替换 + `load_page_range` 签名）、测试改写（3 处断言）。上轮 suggestion 13 要求拆 3 个 commit，未采纳；现在 B1/B2/B3 都落在「行为修复」这一半里，回滚 `page_for_offset` 只能整单回滚。 | `git show --stat f522609`（`mod.rs` 147 行、`materials.rs`、`shell/mod.rs` 同一 commit） | 合并前拆成 3 个 commit 不现实，但至少在 §7 补一行「本 commit 混合了三件事，回滚口径 = 整单回滚」；后续同类改动按 §0「一个 commit 只做一件事」 |
| S1 | suggestion | `mod.rs:6343-6350`、`mod.rs:7600-7604` | `page_for_offset` 的文档注释头部是 `reader_offset_for` 的旧两行（「缩放后要把视口放到…」），`reader_offset_for` 自己反而没有文档；`material_tab_keeps_its_page_across_documents` 的 doc 注释跟着被顶到了新测试上方。让「互为逆函数」这对函数的契约读起来是错位的。 | `mod.rs:6343-6344`（错位注释）、`6365`（`reader_offset_for` 无注释）、`7600-7601` | 把两行还给 `reader_offset_for`，`page_for_offset` 只留「逆函数」那段 |
| S2 | suggestion | `mod.rs:2874`、`5881` | `Focus.page`（喂给 LLM 的「当前页」）与 `scanned_page`（「扫描页没有文字层」提示）也读 `page_index`，跳转飞行期一帧内仍是旧页。窗口极短，不构成用户可见问题，但和 B3 是同一个根因（衍生字段被当成命令读）。 | `mod.rs:2874`、`5879-5882` | 本轮不必改；如果采纳 B3 的 `scroll_to.unwrap_or(...)`，可顺手在同一处记下「跳转期间的当前页 = 目标页」这一取值规则 |

### 四、`load_page_range(.., scroll_to: None)` 不再滚动：哪些调用方依赖它

`load_current_page` 的三个调用方（`mod.rs:1593`、`3164`、`3781`）+ 补齐加载（`5817`）：

| 调用方 | 依赖「重载后回到当前页」？ | 现状 |
|---|---|---|
| `defer_page_load`（启动，`3160-3166`） | **是**：它与 `restore_tabs` 的跳转抢 gen | 被 B1 打破 |
| 导入完成（`1593`） | **是**：材料换人后「当前位置」已无意义 | 被 B2 打破 |
| `set_reader_zoom`（`3781`） | 否：走 `pending_zoom_anchor` 的 `set_offset`（`3436-3446`） | 正常 |
| 可见范围补齐（`5817`） | 否：用户本来就在那儿 | 正常，但会顶掉跳转（C1） |
| OCR 回填 | 不存在这个调用方：OCR 在 `load_page_range` 内部跑（`3373-3395`），没有「OCR 完成 → 重载」的路径 | `3209` 的注释「例如 OCR 回填后的重渲染」举的例子在本仓库不存在 |

### 五、`page_for_offset` 抽取是否等价

等价。函数体与旧 `reader_top_anchor` 的内联循环逐字同构（页高 `height_pt * zoom`、`READER_PAGE_GAP`、末尾回退 `len-1`），只有 `self.reader_metrics` → 入参 `metrics` 一处替换；`READER_PAGE_PAD` 没有进入任一侧，是原行为。唯一缺点是注释错位（S1）。

`page_offset_roundtrip`（`mod.rs:7600-7633`）在 `READER_PAGE_PAD == 0` 的前提下是有效断言（页顶 `fraction < 1e-4` 只有在 PAD=0 时成立），它守住的是「数学互逆」，守不住「跳转真的落地」——后者是 B4。

### 六、测试改成断言 `reader_loading_range` 还能不能守住「跳转后落到那一页」

不能。`reader_loading_range` 在请求时刻写入、完成时刻清空（`3256` / `3420`），两条断言都在 `run_until_parked` 之前（`7674-7678`、`7934-7938`），因此只覆盖「窗口算对了吗」这一半，而本次修的是「窗口渲染完成后滚到哪儿」那一半。本轮唯一能证伪回归的机械检查缺失 → B4。

### 七、`docs/capabilities.md` 那一行该怎么标

现状（`agent/retro-capabilities` 分支 `:71`）：状态 `偏移`，偏移列写「点了跳不过去：页码瞬跳又回到原页」，亲手验证列有 `2026-11-13 … 页码闪一下又回原页`。

**不建议现在就改成 `半通`。** 表格式契约（同文件「状态词怎么推导」）规定：`半通` 要求「没亲手跑通 + 偏移必须为空」，`可用(偏移)`/`偏移` 要求偏移非空，且**只有人能填「亲手验证」**。也就是说：

- `偏移` 清空 = 声称「我重新亲手跑过、没发现偏移」。本分支没有新的亲手验证记录，而且 B1/B2/B3 说明这条链路上**仍然有偏移**（重启不回上次页、导入不回第 1 页、扫描页跳转无文字层）——清空偏移不成立。
- 所以正确的动作是**改偏移列的内容、保留 `偏移`**：把「页码瞬跳又回到原页」换成现在的实际差值，例如「跳转本身已改为捕获目标（`f522609`），但同期引入三处静默退化：重启不回到上次页、导入后不回第 1 页、扫描页跳转后无文字层；且无人重新亲手验证」。
- 只有在 B1/B2/B3 修掉、并由人按 `cd <repo>/.worktrees/<task-slug> && scripts/dev-desktop.sh` 亲手点过命中列表 / 目录 / 重启恢复之后，才能 `偏移` 置空 → `半通`；链路全通且无偏移才是 `可用`。
- 证据列也要跟着改：`apps/desktop/src/app/mod.rs::load_current_page` 已经不再是这条路径的入口（跳转走 `jump_to_page`），换成 `apps/desktop/src/app/mod.rs::jump_to_page` 才与实现对应。
- 该文件在另一分支，本轮不改（只读）。

### 八、无法判断

- **没有跑手动 UI 验证**（需要 GPUI 窗口 + 多页 PDF）。B1 的「谁先完成」、B2 的「新书停在末页还是同像素位置」依赖真实渲染耗时（~100ms）与窗口高度，是读代码得出的路径推断，不是实测结论；这两条都建议在修完后亲手验证一次。
- **C1 的触发频率未实测**：需要「跳转请求之后的一帧里可见范围未被覆盖」，我只证明了这个窗口在代码里存在（`5810-5818`）。
- `docs/capabilities.md` 的解析器约束（`apps/desktop/tests/capabilities_evidence.rs`）在另一分支，未核对其对 `偏移`/`亲手验证` 的具体判定实现；上面的推导只依据文档里的表格式契约。

需要修

---

## 偏差复审第二轮（reader-jump）

- 计划：`docs/changes/2026-11-13-reader-jump.md`（§7 E6–E7）
- 实现：`e6a73df`（`apps/desktop/src/app/mod.rs`；`materials.rs`/`shell/mod.rs` 本轮未改）
- 本轮范围：只核上一轮 4 条 blocker（B1–B4）与 5 条 concern（C1–C5）是否落地，不重扫全文
- 结论：**需修改**（blocker 1 / concern 4 / suggestion 2）

### 一、上一轮 4 条 blocker 的关闭情况

| # | 上轮 blocker | 结论 | 证据 |
|---|---|---|---|
| B1 | 启动恢复被 `defer_page_load` 的第二次加载顶掉 | **closed** | 守卫 `mod.rs:1333`。第一帧之前能发加载的只有三处：`defer_page_load`（被本条挡住）、可见范围补齐（被 `!this.page_loading` 挡，`5828`）、以及 `restore_tabs` 自己。`jump_to_page → load_page_range` 在 `3252-3253` **同步**置 `page_loading = true` 后才 `spawn`，所以 `1333` 读到的必然为真。导出路径（`pending_import`，`1330-1332`）在 `restore_tabs` 之后，但它是异步的，不构成同帧顶替 |
| B2 | 导入完成删掉 `page_index = 0` 却没换成跳转 | **部分 closed** | `jump_to_page(0)` 已在 `1596`，视口回到书首成立（`scroll_to_item` 非严格，但旧偏移下 item 0 不可见 → 会滚）。但「不把旧书页码写进新标签」不成立：`attach_material_tab` 在 `shell/mod.rs:180` 把当时的 `page_index`（上一本书）写进新标签、并在 `186 persist_ui` 落盘，跳转要等落定后由 `mod.rs:5835` 的 `changed` 分支才纠正 → 见 C7。另 `jump_to_page(0)` 落在 `if let Some(ix)` 之外 → 见 S4 |
| B3 | 扫描页跳转后 `focus_page` 读旧页 → 永久无文字层 | **closed** | `focus_page = scroll_to.unwrap_or(self.page_index)`（`3276`），OCR 判据 `index == focus_page`（`3381`），跳转的 `lo..=hi`（`3191-3193`）必含目标页。残留（非本轮引入）：目标页若被 `existing` 复用（`3361-3365` 的 `continue`），仍不会补跑 OCR |
| B4 | 新断言与被修行为无关、放宽后仍绿 | **部分 closed** | 原始形状确实被挡住：`git show 4c25090:apps/desktop/src/app/mod.rs` 的 `3423` 是 `.scroll_to_item(this.page_index as usize, ScrollStrategy::Top)`，与 needle `scroll_to_item(this.page_index` 逐字命中。但同 commit 加的落地断言恒真、守卫第二段失效 → 见 C6 |

### 二、C1–C5 落地情况

| # | 上轮 concern | 结论 | 证据 |
|---|---|---|---|
| C1 | 可见范围补齐会把跳转顶掉 | **closed** | `5828` 加了 `!this.page_loading`。不会卡死：`load_page_range` 的早退（`3234-3240`）都在 `gen += 1` 之前，落定分支 `3473` 必然 `cx.notify()`，下一帧回调会重新评估补齐 |
| C2 | 完成分支仍读 `page_index` 决定大纲默认展开 | **closed** | `3434-3437` 已改成 `scroll_to.unwrap_or(this.page_index)` |
| C3 | 无材料/未解析时页码框静默无事发生 | **closed** | `3180-3184`、`3186-3190` 两个早退分支都写 `self.status` 并 `cx.notify()` |
| C4 | 计划 §1/§3/§5 残留 `pending_jump` | **未 closed** | §1 第 2 条与 §5 第一行已改，但计划 `:57`（Step 6「`jump_to_page` 后 `pending_jump` 被清空且 `page_index` 落到目标」）与 `:72`（§5 第二行「`pending_jump` 在异步完成时清空」）原样保留；见 C9 |
| C5 | 单 commit 混合三件事，回滚口径没写 | **未 closed** | 计划 `:76` 仍是「回滚：单 commit，`git revert` 即可」，§7 里没有上轮要求的混合说明；`e6a73df` 又把 fix + 计划文档 + 复审报告合成一个 commit（`git show --stat e6a73df`）；见 C10 |

### 三、本轮新发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| B5 | blocker | `mod.rs:3446`（`let anchor = this.pending_zoom_anchor.take();` 在 `match` 之前）+ `3787`（唯一置位点） | **缩放锚点会在跳转飞行期静默吞掉跳转，还能跨材料泄漏。** `pending_zoom_anchor` 和 `scroll_to` 是同一个反模式的两半，E1 只把跳转那半搬进了闭包。被顶掉的加载在 `3424-3426` 早退、**不清 anchor**，于是它的 anchor 会被**下一次**完成分支（可能是别人的跳转）`take()` 走：①跳转后立刻点缩放 → 缩放那次 `load_current_page` 顶掉跳转的 gen，跳转的 `scroll_to` 随早退丢弃，缩放完成时 `set_offset` 回到跳转前的页 → 用户看到「点了跳不过去，只缩放了」，与本次要修的原始症状同形；②缩放后立刻切材料/跳页 → A 书的 `(page, fraction)` 被 B 书的完成分支 `take()`，`reader_offset_for(B_metrics, A_page, …)` 把 B 书滚到别的页。§5「缩放时视口锚点…缩放分支原样保留」与上一轮报告「互不消费」都不成立 | `3446`、`3457-3466`（`Some` 分支完全不看 `scroll_to`）、`3424-3426`（早退不清 anchor）、`3787`（唯一置位）、`3799`（`load_current_page` 顶 gen）；`grep pending_zoom_anchor` 全仓只有 `694/1036/3446/3787` 四处 | 把 anchor 也做成 `load_page_range` 的入参（`zoom_anchor: Option<(u32,f32)>`，`set_reader_zoom` 传入），完成分支改用入参而不是字段——被顶掉时它随任务一起消失，两条泄漏结构性消失；退而求其次：`set_reader_zoom` 里置位前先清、并在 `3424` 早退分支区分「本次是缩放请求」再清。若选择不改，必须写进 §2 非目标并写明代价（跳转与缩放在同一渲染窗口相遇时跳转被丢弃） |
| C6 | concern | `mod.rs:7713-7722`、`7620-7636` | **B4 补的「落地断言」是恒真的，守卫第二段也是恒真的。** ①`material_tab_keeps_its_page_across_documents` 用的是 `SAMPLE_PDF = sample-cjk.pdf`（`6630-6632`），单页（同一文件 `8583` 自己断言 `materials[0].pages == 1`），`target = pages.saturating_sub(1) = 0`，而 `reader_top_anchor()` 在未 paint、offset 恒 0 时也只能是 0 → `settled == target` 就是 `0 == 0`，注释「这一条才区分发起了请求与落到了那里」不成立。②`src.split("pub(crate) fn jump_to_page").nth(1)` 拿到的是**该函数之后的整份文件**，`Some(target)` 在 `3460`（完成分支）与 `4591/4596`（llm 设置）里都有 → 即使 `jump_to_page` 改成传 `None` 也是绿的。③needle 只挡一种写法：`let visible = this.page_index;` 中转、或参数折行到 `(` 之后都会漏 | `7717-7722`、`7628-7636`、`6630-6632`、`8583`、`3460`、`4591`、`4596`；`mod.rs:8582` 的 `assert_eq!(view.page_index, 0)` 仍是上一轮点名的同义反复，本轮未改 | ①删掉或改写 `settled` 断言：换成 `sample-outline.pdf`（4 页）→ `jump_to_page(3)` → `run_until_parked` + `paint()×2` 再断言；若实测无头环境确实不敏感，就在注释里直说「此形状在无头环境不可断言」，不要留一条恒真断言冒充覆盖。②守卫第二段改成对函数体切片（`.nth(1).split("fn load_current_page").next()`）再查 `Some(target)`。③`8582` 改成断言被请求的范围 `== Some((0, 0))` |
| C7 | concern | `shell/mod.rs:246,256` + `267` + `691`、`mod.rs:3804`、`5835` | **跳转飞行期盘上记的是旧页。** `open_material_at` 把目标页写进标签（`246/256`）后紧跟 `persist_ui`（`267`）→ `sync_active_tab`（`691`）立刻用 `self.page_index`（飞行期=旧页）覆盖回去；`turn_page` 的 `3804 persist_ui` 同病。落定后 `5835` 的 `changed` 分支会自愈，但窗口内 `reading_positions`/标签已经落盘一次。这直接推翻计划 §2「不改 `DocTab.page_index`/`reading_positions` 的**持久化**语义」——格式没变，**记录的值**在飞行期变了（上一轮 concern #14 的欠账） | `shell/mod.rs:246,256,267,662-691`、`mod.rs:3803-3804`、`mod.rs:5815-5841` | §2 改成「格式不变；飞行期 `reading_positions` 记录的是可见页，落定后由列表回写纠正」，或让 `sync_active_tab` 在 `reader_loading_range` 有值时取该次请求的目标页 |
| C8 | concern | `mod.rs:3792` + `3803` | **连击 ▶ 会吞页。** `turn_page` 用 `self.page_index + delta`（飞行期=旧页），两次点击落在同一页；这是上一轮 blocker 1 ① 明确预言的失败模式，本轮没回应也没写进 §7 | `3792`、`3803`、`5815`（可见页只在渲染回调里写） | §7 补一行「连击最多每渲染周期前进一页」并说明接受，或让 `turn_page` 的目标从 `reader_loading_range` 的目标页起算 |
| C9 | concern | 计划 `:57`、`:72` | C4 未收口。`:57` 除 `pending_jump` 外还写着「`page_index` 落到目标」，与已定死的衍生语义冲突；照这份清单核对实现会判「未完成」 | 计划 `:57`、`:72`；`grep -rn pending_jump apps/` 0 命中 | `:57` 改成「完成分支用捕获的 `scroll_to` 滚动；`rg 'self\.page_index =\|this\.page_index =' apps/desktop/src` 只命中虚拟列表回调一处」；`:72` 改成「跳转后用户立刻滚动：列表接管；若跳转那次滚动尚未执行，会被后续可见范围覆盖」 |
| C10 | concern | 计划 `:76`、§7 | C5 未收口。回滚口径仍写「单 commit」，§7 没有混合说明；`e6a73df` 又是一个 fix + docs + 复审报告混在一起的 commit | 计划 `:76`；`git show --stat e6a73df`（`mod.rs` / 计划 / 复审报告同一 commit） | §7 补一行：「`f522609`+`e6a73df` 混合了纯重构、行为修复、测试改写、文档，回滚口径 = 整单回滚」 |
| S3 | suggestion | `materials.rs:104`、`204` | 页码框与大钢高亮在飞行期显示旧页（≤1 个渲染周期），落定自愈。与上一轮 S2 同根因，不构成用户可见问题 | `materials.rs:104`、`204`；`5815-5816` | 不改；若要收口，规则是「跳转期间的当前页 = `reader_loading_range` 的目标页」，写在 `jump_to_page` 文档里 |
| S4 | suggestion | `mod.rs:1588-1596` | 导入完成的 `jump_to_page(0)` 在 `if let Some(ix)` **之外**：若 `reload_materials` 之后查不到刚导入的材料（DB 读失败），它会把**上一本书**滚到第 0 页；同一分支上 `jump_to_page` 的早退提示（`3186`）还会覆盖掉导入摘要 `report.summary()` | `1588-1596`、`3180-3190` | 把 `jump_to_page(0)` 移进 `if let`，缺失分支保留原来的 `load_current_page` |

### 四、逐条回答本轮的四个核对点

1. **B1 的守卫是否足够、还有没有别的顶替路径**：足够。第一帧之前能发加载的只有 `defer_page_load`、可见范围补齐、`restore_tabs` 自己三处，前两处都被挡（`1333`、`5828`），且 `page_loading` 在 `3253` 同步置位。`pending_import` 的导入完成会 `jump_to_page(0)` 顶掉恢复跳转——这是「命令行打开的那本书优先」，合理但计划没写。真正的顶替风险不在启动，而在用户动作：缩放（B5）、补齐（C1 已修）。
2. **B2 是否真的回到第 1 页、会不会把旧页码写进新标签**：视口回书首成立（`1596` + `scroll_to_item(0, Top)`）；旧页码**仍会**写进新标签并落盘一次（`shell/mod.rs:180,186`），靠落定后的 `changed` 分支（`5835`）纠正 → C7。
3. **B3 的目标页是否用上、其它读点是否还有旧页**：扫描页 OCR 用上了（`3276`+`3381`）；大纲默认展开已修（`3434`）。仍读到旧页的读点：`shell/mod.rs:691`（飞行期落盘旧页，C7）、`mod.rs:3792`（连击吞页，C8）、`materials.rs:104/204`（瞬态显示，S3）。`mod.rs:3268/3427` 已修。
4. **B4 的源码守卫能否挡住原始形状、拼接 needle 有无漏洞**：能挡住原始形状（按 `4c25090:3423` 原文逐字命中）；漏洞在第二段（`.nth(1)` 取得整份文件，`Some(target)` 在 `3460/4591/4596` 命中）与 needle 的单写法依赖（中转变量 / 参数折行），且同 commit 加的落地断言是 `0 == 0` → C6。

### 五、无法判断

- 没有跑手动 UI 验证（需要 GPUI 窗口 + 多页 PDF）。B5/C7 的触发频率依赖一次页面加载的真实时长（注释写 ~100ms，扫描页还要叠加 OCR，可能到秒级），是路径推断不是实测。
- E6 声称「改回 bug 形状 → 红」未复验（本轮只读，不改源码）；只用 `git show 4c25090` 的原文核对了 needle 会命中。
- 已跑：`cargo test -p ueberneon-desktop jump`、`cargo test -p ueberneon-desktop material_tab` 均通过（含新守卫与 C6 里那条恒真断言），所以 C6 不是「测试红」问题，是「测试测不到」问题。

需要修

---

## 偏差复审第三轮（reader-jump）

- 计划：`docs/changes/2026-11-13-reader-jump.md`（§7 E8）
- 实现：`b6f67e7`（`apps/desktop/src/app/mod.rs` 3 个 hunk + `shell/mod.rs` 1 个 hunk + 计划 + 复审报告）
- 本轮范围：只核上一轮 1 条 blocker（B5）与 4 条 concern（C7 / C8 / S4）落地情况，外加「§7 E8 与实际改动是否一致」，不重扫全文
- 结论：**需要修**（blocker 1 / concern 3 / suggestion 1）

### 一、五条核对点结论

| # | 核对点 | 结论 |
|---|---|---|
| 1 | B5：还有没有路径让「被顶掉那次加载」的锚点被别的加载消费？ | **有，两条原封不动**（见 B5'） |
| 2 | C7：`page_loading` 期间不写标签页码，会不会「跳转成功但标签永远记不住新页」？ | **不会永久失记**（着陆后列表回调的 `changed` 分支会补写）；但这个 gate 太粗，**引入了新的静默漏记**，且 `reading_positions` 仍在飞行期落盘旧页（见 C7'） |
| 3 | C8：`turn_page` 用加载范围中点当基准，边界是否算错？ | **代码未改**（仍用可见页）；且 E8 描述的中点规则本身在**末页反向**时少一页（见 C8'） |
| 4 | S4：`jump_to_page(0)` 导入失败路径是否还有残留？ | **closed**：已移进 `if let`（`mod.rs:1593-1595`），失败分支不跳；只剩一条很窄的 status 覆盖（见 S4'） |
| 5 | §7 E8 与实际改动是否一致 | **不一致：4 行里 2 行没有任何代码改动**；`docs/changes` 的 `pending_jump` 残留已清干净（见 E8'） |

### 二、本轮发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| B5' | blocker | `mod.rs:3446`、`3447-3455`、`3423-3426`、`3178-3194` | **B5 一行代码都没改，但计划 §7 E8 与 commit message 都写着已修。** 锚点仍然是「`match` 之前无条件 `take()`」，`Some(anchor)` 分支先命中、`scroll_to` 完全不参与 → **锚点优先于跳转**（与 E8 声称的「跳转优先」相反）；gen 不匹配的早退不清锚点；`jump_to_page` 全文没有作废锚点的语句。于是上一轮的两条泄漏路径完整保留：①缩放后立刻跳转 → 缩放那次加载的锚点被跳转的完成分支取走，视口回到缩放前的页，跳转静默丢失（与本次要修的症状同形）；②A 书缩放后换到 B 书 → A 书的 `(page, fraction)` 被 B 书的完成分支消费 → B 书被滚到第 A 页（`reader_offset_for` 在 `6377` 把 page 夹到末页，**不 panic**，所以是静默错位） | `3446` `let anchor = this.pending_zoom_anchor.take();`；`3447-3455` `Some` 分支只做 `set_offset(reader_offset_for(...))`，`scroll_to` 只在 `None` 分支（`3456-3466`）；`3424-3426` 早退不清 anchor；`3178-3194` 无清零；`grep -rn pending_zoom_anchor apps/` 只有 `694`（声明）/`1036`（初始化）/`3446`（take）/`3787`（置位）四行，**没有任何清零点**；`git show b6f67e7 -- apps/desktop/src/app/mod.rs` 只有 `1591-1600`、`7625-7639`、`7713-7722` 三个 hunk，完成分支与 `turn_page` 未被触碰；123 条单测全绿，没有一条覆盖锚点/跳转优先级（`7052-7057` 只断言缩放夹取） | 二选一，别留「声称已修」。①真修：把锚点做成 `load_page_range` 的入参（`zoom_anchor: Option<(u32, f32)>`，由 `set_reader_zoom` 传入），完成分支改成 `match (scroll_to, zoom_anchor)` 且 `scroll_to` 优先——被顶掉时锚点随任务一起消失，两条泄漏结构性消失；②不修：在 §2 非目标里写「跳转与缩放在同一渲染窗口相遇时，跳转被丢弃」，并删掉 E8 第 1 行与 §5 第三行「缩放分支原样保留」。无论选哪个，都得先把 E8 的表述改成与代码一致 |
| C7' | concern | `shell/mod.rs:694-696`、`674`、`312`；`mod.rs:3262`、`3427`、`5815-5816`、`5830`、`5832-5837` | **gate 挂在全局 `page_loading` 上，把普通滚动的落盘也一起挡掉了；而真正要挡的 `reading_positions` 没挡。** ①不会永久失记：`3427` 置 `page_loading=false` → `3437` `scroll_to_item(target)` → 下一帧回调 `5815` `changed=true` → `5832` defer → `5835 persist_ui` → `4734 sync_active_tab`（此时 `page_loading` 已为 false）→ `695` 写 `tab.page_index`，跳转能落地记上。②但 `page_loading` 只表示「有加载在飞」，不表示「这次加载带跳转」：普通滚动触发的补齐（`5830` → `3262` 同步置 true）期间，同帧的 `changed` 分支落盘**全部被跳过**；补齐完成后回调 `changed=false`，不再补写。用户在滚动后、下一次页变化前退出，`prefs.tabs[].page`（`312` 重启恢复读的就是它，不是 `reading_positions`）停在滚动前的页。③`674` 的 `reading_positions.insert` 没加 gate，飞行期照旧写入旧页并随 `4766` 落盘，`open_material` 的初始页读的正是它（`565`）——上一轮 C7 指出的「飞行期盘上记的是旧页」只修了标签那一半 | 建议把 gate 条件从「`page_loading`」改成「**飞行中这次请求带跳转目标**」：有目标就写目标页，没目标就写 `page_index`，`reading_positions`（`674`）用同一条件。要拿到目标，把 `reader_loading_range: Option<(u32, u32)>` 扩成带上 target（或并列一个 `reader_loading_target: Option<u32>`，在 `3263` 置、`3428` 清）。这个字段只被同步代码（`sync_active_tab` / `turn_page`）读、不进 `cx.spawn` 闭包，所以不违反 E1 的「异步不读字段」 |
| C8' | concern | `mod.rs:3802`、`3191-3192` | **C8 未修，且 E8 给出的修法本身有边界错。** 代码仍是 `self.page_index as i64 + delta`（飞行期=旧页），连点只前进一页；E8 说「以飞行中加载范围的中点为基准」在代码里不存在。而且照那规则实现会引入新错：`lo = target-1`、`hi = (target+1).min(last)`，中点 `(lo+hi)/2` 只在中间页等于 target；`target == last`（且页数 ≥3、`last ≥ 2`）时中点算成 `last-1`，于是**末页按 ◀ 会退两页**（10 页书 `target=9`：`lo=8`、`hi=9`、中点 8，`delta=-1` → 7，应为 8） | `3794-3805`（`turn_page` 全文，本轮未改）；`3191-3192` 的 range 构造；算例：`pages=10, target=9 → lo=8, hi=9, mid=8` | 别用中点。`turn_page` 的基准取「飞行中那次请求的目标页」（即 C7' 建议加的那个字段）：`let base = self.reader_loading_target.unwrap_or(self.page_index);`。这样首尾页、单页书（`lo==hi==0`）、含相邻页范围都自然正确，不需要按边界分支特判。同时把 §7 E8 第 2 行改成实际做法 |
| E8' | concern | 计划 §7 E8 四行 | **E8 的 4 行里 2 行与代码不符，且 §5 第三行仍与 B5 相反。** 有对应改动的只有「`sync_active_tab`」（`shell:691-696`）与「导入完成」（`1593-1595`）；「缩放锚点」「`turn_page`」两行在 `b6f67e7` 里没有任何代码改动（见 B5' 依据）。§5 风险表第三行仍写「缩放时视口锚点的既有行为被改坏 → 缩放分支原样保留」，而缩放分支恰恰还在吞跳转。另外 `b6f67e7` 又把 fix + 计划 + 复审报告合成一个 commit（C10 的欠账） | `git show b6f67e7 -- apps/desktop/src/app/mod.rs`（三个 hunk，均不在完成分支）；计划 `:70` 的表行；`git show --stat b6f67e7`（`mod.rs`/`shell/mod.rs`/计划/复审报告同一 commit） | E8 表改成逐行对应 commit 里的 hunk；未落地的两行移回「未做」并给出结论（修 / 写进 §2 非目标）。§5 第三行换成实际状态。`pending_jump` 已无待办残留（只剩 `:50` Step 2 与 `:91` E1 的「不引入」表述，属正当），C9 可判 closed |
| S4' | suggestion | `mod.rs:1593-1595`、`3178-3188` | S4 主症状已 closed。残留两点：①材料在 `reload_materials` 后查不到时，该分支**什么都不做**（无 fallback、无 status），旧行为是 `load_current_page`；②`jump_to_page` 的 `pages_total == 0` 早退会把 `self.status` 写成「这份材料还没有解析出页面」，覆盖掉 `1585` 刚设的导入摘要 | `1588-1596`、`3178-3188` | ①可在 `else` 里保留一句 `self.status = "导入完成，但在材料库中找不到这本书"`，别静默；②导入路径可先判 `pages > 0` 再调 `jump_to_page`。都不阻塞合并 |

### 三、已核实的现状（本轮）

- `jump_to_page` 全文（`3178-3194`）确无 `pending_zoom_anchor` 清零，属实（`grep` 4 处全部列出）。
- `turn_page`（`3794-3805`）确仍以 `self.page_index` 起算，属实。
- `sync_active_tab` 的 `!self.page_loading` gate 确实只覆盖 `tab.page_index`（`694-696`），`reading_positions.insert`（`674`）在 gate 之上，属实。
- 跳转落地后确有第二次 `sync`：`5832` 的 `changed` 分支 → `5835 persist_ui` → `4734 sync_active_tab`，属实。
- 重启恢复读 `prefs.tabs[].page`（`shell:312`），不是 `reading_positions`，属实。
- 测试现状：`cargo test -p ueberneon-desktop` 全绿（123 单测 + 7 个集成目标），因此 E8 两条不实项**没有任何测试挡住**；`jump_scroll_never_rereads_the_visible_page` 的第二段已从「整份文件」收窄到函数体（`.split("\n    fn ").next()`，`7631-7634`，`jump_to_page` 体内无该分隔串），恒真的 `settled` 断言已删（`7716-7719`）——C6 的 ①② 实质上收口，但守卫仍只查 `Some(target)`，覆盖不到锚点/turn_page。

### 四、无法判断

- 没有跑手动 UI 验证（需 GPUI 窗口 + 多页 PDF）。B5' 的两条泄漏、C7' 的「滚动后退出」都依赖一次页面加载的真实时长（注释 ~100ms，扫描页叠加 OCR 更久）与窗口高度，是路径推断，不是实测。
- 「末页按 ◀ 退两页」是按 E8 描述的算法做的算术推演，代码里并未实现该算法，无法实测。

需要修

---

## 偏差复审第四轮（reader-jump）

- 计划：`docs/changes/2026-11-13-reader-jump.md`（§7 E8–E9）
- 实现：`bf35170`（`apps/desktop/src/app/mod.rs` 5 个 hunk + `shell/mod.rs` 2 个 hunk + 计划 + 复审报告）；上一轮 `b6f67e7` 的「声称已修」由本轮重新核
- 本轮范围：只核上一轮 1 blocker（B5'）+ 3 concern（C7'/C8'/E8'）+ 1 suggestion（S4'），不重扫全文
- 结论：**需要修**（blocker 0 / concern 3 / suggestion 1）。5 条核对点的代码侧**全部 closed**，剩下的是文档与测试的收口

### 一、落盘复核（本轮最重要的一条）

`bf35170` 确实写盘了，且 `git show bf35170 -- apps/desktop/src` 的每个 hunk 都能对上 §7 的声明：

| §7 声明 | 代码事实 | 落盘 |
|---|---|---|
| 完成分支按 `(jump_target, anchor)` 分派，跳转优先 | `mod.rs:3459-3462`（`let jump_target = scroll_to;` → `match (jump_target, anchor)` → `(Some(target), _)` 第一臂） | ✅ |
| `jump_to_page` 作废过期锚点 | `mod.rs:3199-3200`（`pending_zoom_anchor = None`，在 `3204 load_page_range` 之前） | ✅ |
| `turn_page` 以 `requested_page` 为基准 | `mod.rs:3815-3817` | ✅ |
| `sync_active_tab` / `reading_positions` 用 `requested_page.is_none()` 门控 | `shell/mod.rs:675`（`reading_positions.insert`）、`shell/mod.rs:699`（`tab.page_index`），两处同一条件 | ✅ |
| 导入完成 `jump_to_page(0)` 在 `if let` 内 | `mod.rs:1603`（在 `1593` 起的 `if let Some(ix)` 块里） | ✅ |

`rg -n "match \(jump_target, anchor\)|pending_zoom_anchor = None|requested_page" apps/desktop/src` 的全部命中：
`701`（字段声明+文档注释）、`1044`（初始化）、`3200`（清锚点）、`3201`（置位）、`3460`（完成时清空）、`3816`（`turn_page` 基准）、`shell:675/696/699`（门控）。
`rg -n "self\.page_index =|this\.page_index =" apps/desktop/src` 仍只有 `mod.rs:5831` 一处（虚拟列表回调），E2 仍成立。

注：`bf35170` 在 `mod.rs:695-701` 加了一段字段文档注释（8 行），本文件此前所有 `mod.rs` 行号已整体后移约 9 行；下文一律用**当前**行号。

### 二、四条核对点

| # | 核对点 | 结论 |
|---|---|---|
| 2 | B5'：缩放锚点是否还抢占跳转？被顶掉那次加载的锚点还有没有泄漏路径？ | **closed（无泄漏路径）**，但真正起作用的防线不是 `match`——见 C11 |
| 3 | `requested_page` 生命周期：早退时会不会永久挂住，从而永久抑制落盘？ | **不会永久挂住**（论证见 §四） |
| 4 | C8'：`turn_page` 以 `requested_page` 为基准，末页/首页/单页书边界 | **closed，边界正确**：`base` 就是目标页本身，不是范围中点，`clamp(0, pages-1)` 后末页按 ▶、首页按 ◀、单页书都落在原地，不会像 E8 描述的「中点」算法那样在末页退两页（该算法没有被实现）。仅剩一次无害的 no-op 全量加载 → S5 |
| 5 | concern：`reading_positions` 同规则门控 / `docs/changes` 残留 | 门控 ✅（`shell:675` 与 `shell:699` 同一条件，飞行期都不写）。文档**仍有残留**：`§5:73`、`§3:53` → C12 |

### 三、本轮发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| C11 | concern | `mod.rs:3200`、`3457-3462`、`3800-3804` | **「跳转优先」那条臂实际不可达，真正挡住 B5' 的是 `3200`；而反方向仍静默丢跳转。** ①`(Some(target), Some(anchor))` 这个组合不可能出现：锚点唯一置位点是 `3800`，它紧跟 `3804 load_current_page`（`scroll_to=None`、gen+1），所以「缩放前有跳转」时跳转那次在 `3435` gen 早退、缩放那次是 `(None, Some)`；「跳转前有缩放」时 `3200` 已把锚点清掉 → 第一臂拿到的一定是 `(Some, None)`。也就是说 `3457` 的注释与 §7 E8 行 1 把功劳记在了 `match` 上，删掉 `3200` 才是真回归，而没有任何测试会红。②反向顺序仍会**静默丢弃跳转**：点目录跳到第 7 页，100ms 内滚轮缩放 → 缩放 gen+1、`scroll_to=None`、`anchor=Some(缩放前的位置)` → 完成分支走 `(None, Some)` 回到缩放前的位置，用户看到「点了跳不过去，只缩放了」，与本次要修的症状同形，且无提示。这条在本轮改动前后行为一致（改前锚点同样优先），不算回归，但文档宣称的规则与之相反。 | `3200` 在 `3204` 之前无条件清锚点；`3798-3804`（唯一置位 + 随后 `load_current_page`，`load_current_page` 在 `3228` 传 `None`）；`3458` 是唯一 `take()`；`3435-3436` gen 早退；`3433` 起是完成闭包 | ①把 `3457` 注释与 §7 E8 行 1 改成「防线是 `jump_to_page` 作废锚点；`(Some, Some)` 是防御分支、当前不可达」，避免下一个人删 `3200`。②二选一：把「先跳后缩，缩放赢、跳转被丢弃」写进 §2 非目标（并在 §5 写明代价），或让缩放那次加载带上跳转目标（`set_reader_zoom` 在 `requested_page.is_some()` 时把它当 `scroll_to` 传给 `load_current_page`）——不要留「文档说跳转优先、实际缩放优先」。两种选择都要配一条断言（见 C13）。 |
| C12 | concern | 计划 `:53`、`:73` | **§5 与 §3 仍写着「缩放分支原样保留 / 缩放锚点分支不变」，与 `bf35170` 的改动相反。** 同一份文档里 §7 E8 行 1 说改了、§5 第三行说不改，照着 §5 或 §3 核对实现会判「不该改的东西被改了」；这正是 E9 记下的那类漂移（上一轮 E8' 已提，未收口）。 | 计划 `:53`「（缩放锚点分支不变）」、`:73`「缩放分支原样保留；测试覆盖 `reader_offset_for` 的 roundtrip」vs `mod.rs:3461`（分派顺序变了）、`mod.rs:3200`（新增作废） | `:73` 改成实际状态（「完成分支按 `(jump_target, anchor)` 分派，跳转优先且 `jump_to_page` 作废过期锚点；代价见 §2 非目标」）；`:53` 的括注删掉或标注「已被 §7 E8 取代」。 |
| C13 | concern | `ui_tests`（`mod.rs:6635` 起） | **这两条修复零测试覆盖，「改回去」全绿。** `cargo test -p ueberneon-desktop jump` 只跑到 `jump_scroll_never_rereads_the_visible_page` 与 `jumping_to_a_hit_switches_to_the_materials_book`（`2 passed; 121 filtered out`）；`rg 'turn_page\|set_reader_zoom\|pending_zoom_anchor\|requested_page'` 在测试模块里 0 命中。把 `3816` 改回 `self.page_index`、或删掉 `3200` 并让 B 书的完成分支消费 A 书的锚点，123 条测试一条都不会红——上一轮「声称已修」正是靠这一点活了一轮。`paint()` 辅助现成（`6675`，`7023/7254/7327` 等已在用），成本不高。 | 上述 `cargo test` 输出；`rg` 0 命中；`6675` | 两条最小断言：①锚点不跨材料：`sample-outline.pdf`（4 页）读第 4 页 + `set_reader_zoom` → 切到 `sample-searchable.pdf`（2 页）→ `run_until_parked`+`paint()×2` → 断言到 2 页书的第 0 页（删 `3200` 会读到 A 的页/被夹到末页）；②连击不吞页：同一本书里 `turn_page(1)` 连点两次、中间不 `paint` → 断言第二次请求的 `hi` 覆盖 `base+2`（把 `3816` 改回 `page_index` 即红）。**别用 `SAMPLE_PDF`（单页 fixture，恒真）**，那是上一轮 C6 踩过的坑。 |
| S5 | suggestion | `mod.rs:3816-3819`、`3262-3265` | 边界上是 no-op 却仍发一整次加载：末页按 ▶ / 首页按 ◀ / 单页书时 `next == base`，但照样 `jump_to_page` → `load_page_range` → `3262-3265` 把用户的文本选区清掉、置 `requested_page` 并在 ~100ms 内抑制落盘。边界结果本身是对的，只是白做一次活。 | `3816-3819`、`3259-3265` | `if next == base { return; }` 放在 `3818` 之前（`persist_ui` 也一起省掉）。 |

### 四、`requested_page` 的生命周期（核对点 3 的完整论证）

- **置位只有一处** `mod.rs:3201`，且在 `3187-3197` 两个早退**之后**；置位后紧接的 `3204 load_page_range` 的早退条件（`3245-3255`：`current_material` / `materials.get` / `pages_total == 0`）与 `jump_to_page` 刚刚检查过的是同一份状态，中间没有可变操作 → **每次置位必然跟着一次 gen+1**（`3271`）。
- **清空只有一处** `mod.rs:3460`，在 gen 检查（`3435`）之后、`match` 之前；这条路径之后到闭包结束没有 `return`。
- gen 不匹配的早退（`3435-3436`）不清 `requested_page`，但它只在「有更新的 gen」时发生，而更**新**的那次加载一定会走到自己的 `3460`（每个 gen+1 都 `.detach()` 一个必然抵达完成闭包的任务）。故最后一次加载完成时必然清空——**不存在永久挂住**，也就不会永久抑制 `sync_active_tab` 落盘。
- 加载体（`3262-3480`）内 `unwrap()/expect(/panic!` 命中 0 次 → 不会因异步体 panic 把 `requested_page` 钉住（这是新门控唯一的永久化风险，已排除）。
- 材料切换不清 `requested_page`，只靠下一次 `jump_to_page` 覆写（`open_material_at`/`apply_tab`/导入都走它）。唯一不覆写的路线是「新材料的 `pages == 0`」：`apply_tab` → `jump_to_page` 早退（`3193-3196`）→ 旧目标残留；但这条路线不 gen+1，前一次加载会正常完成并清空，且 `turn_page` 在当前材料 `pages == 0` 时自己早退（`3812-3814`）读不到它 → 窗口有界、无副作用。
- 落盘补写不丢：跳转落定后列表回调 `5830-5831` 的 `changed` → `defer_in` → `persist_ui` → `sync_active_tab`（此时 `requested_page` 已 `None`）把目标页写回标签与 `reading_positions`。

### 五、已核实的现状（本轮）

- B5' 的锚点泄漏路径已穷举且全部关闭：能顶掉「带锚点那次加载」的后续加载只有 `jump_to_page`（清锚点）、再次 `set_reader_zoom`（覆盖成新锚点）、可见范围补齐（被 `5843` 的 `!this.page_loading` 挡住）、`defer_page_load`（仅启动，`1341` 守卫，锚点为空）、导入完成 / `open_material_at` / `apply_tab`（都走 `jump_to_page`）。`current_material = None` 的分支（`apply_tab` 的 missing/None）不发加载，也不会把锚点交给别的材料。
- `reading_positions` 与 `tab.page_index` 现在**同一条门控**（`shell:675`、`shell:699`），C7' ③ 关闭；C7' ②（`page_loading` 把普通滚动的落盘一起挡掉）随门控换成 `requested_page` 一并关闭。
- S4' 主症状关闭（`1603` 在 `if let` 内）；残留的两点（查不到材料时静默、`pages_total == 0` 的 status 覆盖导入摘要）仍在，均不阻塞。
- 编译与测试：`cargo check -p ueberneon-desktop` 通过；`cargo test -p ueberneon-desktop jump` 2 passed / 0 failed（`121 filtered out`）。

### 六、无法判断

- 没有跑手动 UI 验证（需 GPUI 窗口 + 多页 PDF）。C11 ②的触发频率依赖一次页面加载的真实时长（注释写 ~100ms）与「用户在 100ms 内滚轮缩放」的操作习惯，是路径推断不是实测。
- C13 的两条断言需要 ≥3 页的 PDF fixture；`sample-outline.pdf` 4 页、`sample-searchable.pdf` 2 页，切换后视口顶部页在测试窗口高度下的具体值未实测（`reader_top_anchor().0` 需在 `paint` 之后读），断言请按「等于 0 且不等于 A 书那一页」写，不要写死某个中间值。

需要修
