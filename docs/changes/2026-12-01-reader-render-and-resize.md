# 阅读器：打开目录页面变灰 + 滚动卡顿

worktree：`.worktrees/reader-render-and-resize`　分支：`agent/reader-render-and-resize`
日期：2026-12-01

## 目标与验收标准

两件事，一个根因带出来的：

1. **打开/关闭大纲（任何 relayout）会让正在看的页面变成灰块。** 灰块就是「这一页不在
   `reader_pages` 里」的占位（`view.rs:211-220`）。
2. **滚动卡顿。** 冷页 20–145 ms、热页 8–19 ms，而加载是「3–5 页串行、全做完才一次性
   返回」（`load.rs:221-283`）；此外每一帧布局都在额外请求第 1–2 页。

**验收标准**：

1. 打开/关闭大纲、改窗口大小之后，当前页与上下页仍然在位，页码不跳。
2. 滚动时页面逐页出现（不是等最慢那页），已命中磁盘缓存的页立刻出现。
3. 滚动/翻页的形状下，`reader_pages` 里不再出现「只剩第 1、2 页」的中间态。
4. 解压后的位图内存有上界（离开窗口 ±24 页即释放），不再随阅读页数无界增长。
5. 现有全部测试保持通过，不放宽任何断言。

## 现状核对

每一条都用 `rg` 核过。

| # | 现状 | 证据 |
|---|---|---|
| V1 | `VirtualList::request_layout` **无条件**先调 `measure_item`（为量内容宽度） | `~/.cargo/registry/src/*/gpui-base-0.9.1/src/virtual_list.rs:459` |
| V2 | `measure_item` 用**单元素区间 `0..1`** 回调 `render_items` | 同上 `:325` |
| V3 | `render_items` 就是我们传进去的闭包 | 同上 `:187-194` |
| V4 | 我们的闭包把**每次调用**都当可视范围：写 `page_index`、算加载范围、发加载 | `apps/desktop/src/app/reading/view.rs:139-176`（`page_index` 在 `:145`，加载在 `:158`） |
| V5 | 加载完成时**整批替换** `reader_pages`，只留 `[lo, hi]` | `apps/desktop/src/app/reading/load.rs:304` |
| V6 | 页槽找不到对应页就画灰块 | `apps/desktop/src/app/reading/view.rs:211-220` |
| V7 | 加载把 3–5 页打进一个元组，全部完成才返回 | `apps/desktop/src/app/reading/load.rs:221-283` |
| V8 | 扫描页 OCR（渲染 + ONNX）挡在同一段路径上，影响整批返回 | `apps/desktop/src/app/reading/load.rs:236-266` |
| V9 | 被顶掉的加载只在**回传时**丢弃结果，后台的活照做 | `load.rs:121-123`、`:285-287` |
| V10 | 完成分支早退时不清 `page_loading` | `load.rs:285-287` |
| V11 | 每次范围加载都重读并解析 `pages.json`（5064 页 = 77KB，实测 1.1 ms） | `load.rs:199-213` |
| V12 | `page_cache::prepare()` 每次取全局 `CACHE_LOCK` + stat + 读 `source.json` | `apps/desktop/src/reader.rs:1116`、`:1193-1210` |
| V13 | 每存一页就 `prune()` 扫一遍目录 | `reader.rs:1413-1440` |
| V14 | 阅读区宽度**直接**进列表项尺寸，没有任何护栏；`reader_width_pending` 置真后永不重置 | `view.rs:105-134`、`apps/desktop/src/app/mod.rs:938-939` |
| V15 | 解码后的位图进 GPUI 资产缓存，而该缓存**没有淘汰**，全仓库从没调过 `remove_asset` | `gpui-pre/src/app.rs:949`（`loading_assets`）、`:3124`（`remove_asset`）、`elements/img.rs:548`、`platform.rs:3448`（id = 字节哈希） |
| V16 | `ImageCache` 只缓存 16 份**压缩字节**（省的是 0.3–0.7 ms 哈希），不是内存 | `reader.rs:1801-1845`、`:1811` |
| V17 | 老项目（Dioxus 版）对同一类问题加过护栏：宽度一变就跳过重算 + 跳转后 800–1200 ms 内不重算当前页 | `src/ui/components/reader_panel.rs:3981-3993`、`:4110`、`:4169`；来自提交 `ab8165e`（2026-09-10「解决打开/关闭目录导致跳页的bug」） |
| V18 | 新版没有 V17 那两条护栏 | `rg -n "last_width\|jump_lock" apps/desktop/src` 无结果 |

### 变灰的机制（V1→V2→V3→V4→V5→V6）

```
布局 pass → measure_item 用 0..1 调我们的回调
        → page_index = 0，请求 load_page_range(0, 1)
        → 完成：reader_pages = [第 1、2 页]
        → 正在看的 3 页全成灰块，直到 prepaint 补一次正确范围（30–100 ms）
```

空闲时没有帧，循环停住；**任何 relayout 都会把它点着**——打开大纲、改窗口大小、切页签。

还有更重的一层：布局 pass 写 `page_index = 0`、同帧 prepaint 写回真实页，两者不等就
`cx.defer_in(… notify())`（`view.rs:166-172`）→ **下一帧重复，永不收敛**。S1 实测见下节。
诊断见 `docs/reviews/2026-12-01-reader-render-and-resize.md`（交付时补）。

## 决策（已拍板）

| # | 决策 | 说明 |
|---|---|---|
| D1 | **不做**缩放档位（原 Phase 5） | 用户 2026-12-01 明确不做：牺牲清晰度换像素不划算，先把卡顿与变灰修掉 |
| D2 | 其余五项一次做完 | 顺序：复现 → 回调纯化 → 宽度护栏 → 逐页交付 → latest-wins → OCR 分线 → 固定开销 → 资产 LRU |
| D3 | 资产缓存保留窗口 ±24 页 | 约 110 MB 上界（1.13 M px × 4 B ≈ 4.5 MB/页） |
| D4 | 不照搬老项目这三条 | 固定 3.0 px/pt（4 倍光栅化/编码/解码）、`PAGE_WINDOW=15`（15×1263 px ≈ 19000 px 预渲染带）、前缀和定位（5042 页线性扫 5 µs） |
| D5 | 可视范围改由 `reader_scroll.offset()` + 上一帧 bounds 算 | 渲染回调变纯函数；`geometry.rs` 已有 `page_for_offset`（`geometry.rs:26`）可复用 |

## 计划步骤（一步一个 commit）

| 步 | 做什么 | 提交类型 |
|---|---|---|
| S0 | 本文件 | `docs(scope)` |
| S1 | 两条红测试：布局 pass 不得改写 `page_index` / `reader_pages` / 不得请求 `(0,1)` | `test(desktop)` |
| S2 | `geometry.rs::visible_pages(metrics, offset, viewport_h, zoom) -> (first, last)` + 单测；`material_view` 里先算范围再做决策；列表回调只渲染 | `fix(desktop)` |
| S3 | 宽度护栏（宽度变化当帧不重算，稳定后落一次正确页）、`reader_width_pending` 可重置、进度写入加窗口锁 | `fix(desktop)` |
| S4 | 加载分批交付：先返回命中页，缺页逐页渲染、逐页 `notify` | `feat(desktop)` |
| S5 | latest-wins：每页渲染前查代号早退；完成分支早退也清 `page_loading` | `perf(desktop)` |
| S6 | OCR 移出可见页路径（独立任务，字符盒到了再 merge） | `perf(desktop)` |
| S7 | `pages.json` 按材料缓存、`prepare` 校验内存化、`prune` 降频（每 N 次或换页时） | `perf(desktop)` |
| S8 | 资产缓存 LRU：离开 ±24 页即 `Image::remove_asset`；`ImageCache` 16 → 8 | `perf(desktop)` |
| S9 | `docs/capabilities.md`「PDF 页面位图渲染与缩放」行补证据 + 本文件回填实际改动与测试结果 | `docs` |

**S5 的约束**：`ui_tests.rs:3070` 的源码级守卫 `jump_scroll_never_rereads_the_visible_page`
会扫 `reading/load.rs` 里有没有 `scroll_to_item(this.page_index`。改这个文件时不许引入该写法，
也不许把 `fn jump_to_page(&mut self` 的签名改掉（守卫靠它切函数体）。

## 涉及的文件

| 文件 | 改什么 |
|---|---|
| `apps/desktop/src/app/reading/geometry.rs` | +`visible_pages` 与单测 |
| `apps/desktop/src/app/reading/view.rs` | 回调纯化（`:139-176`）、宽度护栏与 `sizes`（`:105-134`） |
| `apps/desktop/src/app/reading/load.rs` | 分批交付（`:221-283`）、latest-wins（`:121`、`:285`）、OCR 分线（`:236-266`）、`pages.json` 内存化（`:199-213`）、进度窗口锁（`:394-424`） |
| `apps/desktop/src/reader.rs` | `prepare` 内存化（`:1193`）、`prune` 降频（`:1413`）、`ImageCache` 缩容（`:1811`）、新增释放入口 |
| `apps/desktop/src/app/mod.rs` | `reader_width_pending` 语义（`:938`）、页缓存保留窗口常量 |
| `apps/desktop/src/app/pages/materials.rs` | 第三/四轮：大纲虚拟化（`v_virtual_list`）、章节树层级（`section_levels`）、折叠默认与选中标识 |
| `apps/desktop/src/app/ui_tests.rs` | 新增 10 条测试 |
| `docs/capabilities.md` | 一行状态与证据 |

**crate**：只动 `ueberneon-desktop`。`ueberneon-pdf`、`ueberneon-material`、`ueberneon-storage` 一行不改。
**数据/迁移**：无。不改 schema，不改磁盘缓存格式（`pages.json` / `chars.json` / `png` 布局不变）。

## 风险与回滚

| 风险 | 处置 |
|---|---|
| 可视范围改用「上一帧 bounds」，首帧可能为 0 | 回退到 `reader_top_anchor()` 的现成路径（`load.rs:355`）；S1 的测试覆盖无头环境 |
| 逐页交付后页面出现顺序变化，可能闪动 | 已加载的页不撤下；S4 只做「追加」，不重排 |
| `remove_asset` 释放了还在可视区的图 | 保留窗口按页号算（±24），可视区最多 2–3 页；S8 测试断言可视页不被释放 |
| 分批交付改动大，可能碰坏跳页 | `jump_scroll_never_rereads_the_visible_page`（源码守卫）+ `a_jump_in_flight_does_not_persist_the_old_page` 守着 |
| 回滚 | 每步一个 commit，`git revert <sha>` 单步可退；无 schema 变更，无需数据回滚 |

## 验证命令与测试

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/reader-render-and-resize
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
```

新增测试（每条都要求「改回旧行为会红」）：

**实际落地的测试**（审查时发现原表里有 4 条没写或改了名，按实际重写）：

| 测试 | 断言 |
|---|---|
| `layout_pass_must_not_touch_reader_state`（源码守卫） | `reading/view.rs` 的渲染回调里不许出现 `this.page_index` / `load_page_range(` / `defer_in(` / `record_progress(` / `persist_ui(` | **红**（`this.page_index`） |
| `layout_pass_does_not_reset_the_reader`（行为断言） | 置 `page_index=2`、`reader_pages=[1,2,3]` 后画一帧：页仍覆盖 1..3、页码仍是 2、`reader_loading_range != Some((0,1))` | **S2 之后才写得出**，见下 |
| `visible_pages_matches_the_scroll_offset` | `visible_pages` 与 `page_for_offset` 互逆、两端夹住 | 新增 |
| `width_change_keeps_the_page_and_its_progress` | 宽度变化后页码不变、进度不被写成 1 | 新增 |
| `pages_arrive_one_by_one` | 慢页不阻塞快页上屏 | 新增 |
| `superseded_load_stops_at_the_next_page` | 代号变化后不再继续渲染后续页 | 新增 |
| `metrics_are_parsed_once_per_material` | 一次跳转只解析一次 `pages.json` | 新增 |
| `leaving_the_window_releases_decoded_pages` | 离开 ±24 页的图被 `remove_asset`，可视页不被释放 | 新增 |

手动验证（用户）：打开一本长书翻到中间 → 反复点「隐藏大纲/大纲」→ 页面不灰、页码不跳；
滚动时页面逐页出现；任务管理器里 RSS 在翻过几十页后不再单调上涨。

## S1 结果（2026-12-01）：行为断言写不出来，因为它会挂住

第一版 S1 写的是行为断言（造「稳定在第 3 页」的现场，画一帧，看状态有没有被动）。
结果是**测试不红，而是挂住**：`sample()` 采样落在
`App::finish_update → flush_effects → Window::draw → layout/prepaint`，永不出来。

机制是振荡，而不是单次改写：

1. 布局 pass 调 `measure_item` → 回调(`0..1`) → `page_index = 0`（与真实页不等 → `changed`）；
2. 同一帧 prepaint 用真实可视范围 → `page_index = 2`（又不等于 0 → `changed`）；
3. 两次都走 `cx.defer_in(… cx.notify())`（`view.rs:166-172`）→ 下一帧从 1 重来。

这是同一个 bug **更重的一副面孔**：阅读器任何一帧都不会收敛，等于持续重绘。它对「卡顿」的
解释力比「偶尔把页换掉」更强，也解释了为什么这一片从来没被无头测试覆盖——
唯一画阅读窗口的 `the_reader_window_is_a_singleton_with_material_tabs_only` 用的是**单页**样张，
`0..1` 与真实可视范围恰好重合，恰巧不振荡。

处置：

- S1 落**源码守卫** `layout_pass_must_not_touch_reader_state`（今天红：`this.page_index`）。
  与仓库已有的 `jump_scroll_never_rereads_the_visible_page` 同一手法——无头环境对 bug 形状不敏感时用源码守卫。
- **行为断言放到 S2**：回调纯化之后帧能收敛，那时才写得出来（测试表里那一行标成「S2 之后才写得出」）。
- 本文件「变灰的机制」一节补上振荡这一层。

## S2 结果（2026-12-01）：回调纯化，帧收敛了

改了三个文件的产品代码：

| 文件 | 改什么 |
|---|---|
| `reading/geometry.rs` | 新增 `visible_pages(metrics, offset, viewport_h, zoom) -> (first, last)` 与 `visible_pages_follows_offset_and_viewport` |
| `reading/view.rs` | `material_view` 先用「滚动偏移 + 上一帧视口高」算可视范围，再调 `sync_visible_pages`；渲染回调只剩 `range.map(reader_page_slot)` |
| `reading/load.rs` | 新增 `sync_visible_pages(first, last, cx)`：写 `page_index`、算 `[lo,hi]`、不够就 `load_page_range`；**不 notify** |

两个关键约束（写进代码注释了）：

- **视口高度为 0 时什么都不判**。没有布局就没有可视范围，不能拿回退值下结论。
- **这里不 notify**。写 `page_index` 不需要重绘（下一帧工具栏自己会读到），
  而在绘制路径上 notify 就是一帧排下一帧。进度落盘改由 `on_scroll` 的 700ms 防抖与翻页/跳转负责
  ——`record_progress` 本来就会同步页签页码，所以丢掉渲染里的 `persist_ui` 不损失语义。

**结果**：

- `layout_pass_must_not_touch_reader_state`：绿（源码守卫，回调里已无任何状态写入）。
- `layout_pass_does_not_reset_the_reader`：绿，**1.04 s 跑完**（旧代码下同一场景挂住）。
- `visible_pages_follows_offset_and_viewport`：绿。
- 全包：`cargo test -p ueberneon-desktop` → **208 passed / 0 failed**，`cargo check` 干净。

**反向验证**（把回调改回「按框架给的范围下判断」，即旧形状）：

```
一帧布局改写了读者状态（打开目录就会变灰）：["布局 pass 请求了第 1-2 页"]
test result: FAILED. 0 passed; 1 failed
```

## S3 结果（2026-12-01）：跳转落地才落进度

S2 之后 `S3` 的三项里有一项被结构性解决了，范围随之收缩（已回写）：

| 原计划 | 结果 |
|---|---|
| 宽度护栏（宽度变化当帧不重算，稳定后重跳原页） | **不需要了**：可视范围现在只由「滚动偏移 + 视口高」决定，宽度根本不进这个公式。改成一条行为测试 `toggling_the_outline_keeps_the_page`（反复开/关大纲三次，断言页与页码不变） |
| `reader_width_pending` 可重置 | 做了：量到真实宽度就清标志（`view.rs:107-109`）。否则窗口改小、面板折叠那一帧量到 0，标志位永久置真，再也不会补一次重绘 |
| 进度写入窗口锁 | 换成**更根本**的一条：跳转在飞时不写进度，落地时按**目标页**写（`jump_to_page` 去掉 `record_progress`；完成分支加 `record_progress_at(target, 0.0)`）。拆出 `record_progress_at(page, fraction)`：页码从哪来由调用点决定 |

为什么原计划那条「窗口锁」要被替换：实现时发现真问题不是「写得太早」，而是**写的是错的页**——
`jump_to_page` 末尾直接 `record_progress`，那时滚动偏移还是跳转前的位置，`reader_top_anchor()`
把旧页写进库，而落地后没有任何人再写目标页（`scroll_to_item` 不发滚动事件，700ms 防抖不触发）。
症状是「点目录跳过去，重启回到跳转前那页」。

**测试**：

| 测试 | 今天 |
|---|---|
| `jumping_persists_the_target_page` | 反向验证过：删掉落地写 → 红（库里仍是跳转前的页） |
| `toggling_the_outline_keeps_the_page` | 绿（S2 的行为回归，用户报的那一手动作） |
| 全包 | `cargo test -p ueberneon-desktop` → **210 passed / 0 failed / 1 ignored** |

诚实记一笔：`jumping_persists_the_target_page` 锁的是**落地写**；「跳转在飞时不要写旧页」
这一半由既有测试 `a_jump_in_flight_does_not_persist_the_old_page` 在标签层守着
（旧写法若加回去，落地写会把库里的值覆盖成目标页，净效果不可见——所以那条无法在库层断言）。

## S4 结果（2026-12-01）：逐页交付

加载拆成两段（`load.rs`）：

| 阶段 | 做什么 | 交出去的方式 |
|---|---|---|
| 一 | 目录、页面尺寸、**已经能看的页**（手里已有的 + 磁盘缓存命中的） | 一次 `update`：写元数据 + `reader_pages`，并立刻消费跳转/缩放锚点 |
| 二 | 缺的页一页一页渲染 | 每页一次 `update` + `notify`，只增删同一页，不重排整批 |

配套：`reader::load_cached_page`（`reader.rs`）——只读缓存、**不渲染**，没命中返回 `None`。
判定「这页能不能立刻上屏」靠它，不能靠 `load_page`（它命中与否都会渲染）。

顺带把扫描页 OCR 收窄到「只在这一页渲染时做」：以前它挡在整批返回之前，
现在它只拖慢它自己那一页（S6 再把它挪出可见页路径）。

**测试**：`a_cached_page_can_be_read_without_rendering`——冷缓存必须取不到（保证断言不是恒真）、
渲染一次后必须命中且字符盒一起命中。

**未验证的一处（诚实记）**：「谁先好谁先上屏」这个时序本身没有单独的断言——无头环境里
`run_until_parked` 一次就把任务跑完，采不到中间态。它靠的是代码结构（阶段二每页一次
`notify`）与全量测试不回退；等有真实窗口时用手动清单验（快速滚过图文页看是否逐页弹出）。

## S5 结果（2026-12-01）：latest-wins 与「收尾必须自己放闸」

S4 拆两段时留了一个坑，这一步抓出来并锁住：

> 阶段一没有缺页（全命中磁盘缓存）时直接 `return`，`page_loading` 永远停在 `true`。
> 而 `sync_visible_pages` 的闸门正是 `!page_loading`——于是**之后再也发不出任何加载**，
> 滚到没缓存的页就一直灰着，而且不报错。全量测试测不到（没有测试会滚过缓存边界）。

改法（`load.rs`）：

- 全命中 → 自己收尾：`page_loading = false`、`reader_loading_range = None`，用代号守着（被顶掉了就不动）。
- 被顶掉（代号不符）→ **一个标志也不许清**。清了会让 `sync_visible_pages` 再发第三个请求，
  那正是下一轮「废加载排队」的来源。计划里写的「早退也清 `page_loading`」是错的，已按实现结论回写。
- 阶段二逐页渲染前仍然逐页查代号，代号一变立刻停手（最多浪费一页，与老项目 `epoch` 同义）。

**测试**：`a_fully_cached_load_clears_the_loading_flag`——预热一次 → 再请求同一范围（此时全命中）
→ 断言 `page_loading` 与 `reader_loading_range` 都归零。
反向验证：把收尾清标志删掉 → 红。全包 **212 passed / 0 failed**。

## S6 结果（2026-12-01）：扫描页 OCR 离开渲染路径

`PageSource::render_one` 现在只做一件事：渲染一页。OCR 拆成独立阶段：

| 阶段 | 内容 |
|---|---|
| 二 | 逐页渲染，落地即上屏（`page.chars` 为空的扫描页同时记下位图） |
| 三 | 页都上屏之后，只为**焦点页**跑一次 `ocr_focus_page`：字符盒 + `page_text_with_doc` 回填页块 |

语义变化：扫描页「选区晚点能拖」而不是「页面晚点出现」。阶段三仍带代号守卫，被顶掉就丢弃。

**测试**：`scanned_page_ocr_is_not_in_the_render_path`（源码守卫，`render_one` 里不许出现
`ocr_page_chars(` / `page_text_with_doc(`）。
**未验证**：OCR 到底慢多少属于运行时行为，无头环境里 OCR 后端未配置、走的是空实现，
所以「不再阻塞上屏」只有结构保证 + 手动清单（打开扫描件滚一页，位图先出、选区后到）。

## S7 / S8 结果（2026-12-01）

### S7：不再重复读同一份东西

| 改动 | 位置 | 省什么 |
|---|---|---|
| 页面尺寸优先用手里那份 | `load.rs`（`known_metrics`） | 每次范围变化少读一次 `pages.json`（5064 页 = 77KB / 1.1ms） |
| `prepare` 的指模校验记在内存 | `reader.rs`（`PREPARED`） | 每页 3 次 `prepare` → 只剩 1 次 stat，不再读 `source.json` |
| `prune` 每 32 次存盘才扫一次目录 | `reader.rs`（`SAVES`） | 每存一页一次 `read_dir` → 1/32 |

现有测试 `source_change_invalidates_the_whole_cache` 正好守住第一条备忘的正确性（换源必须失效）。

### S8：解压后的页图自己释放

GPUI 的资产缓存**只进不出**：`Image::from_bytes` 以内容哈希为 key，`use_asset` 解压出的
`Arc<RenderImage>` 只在显式 `remove_asset` 时消失（全仓库此前一次都没调过）。1 页 A4 @1.5x
≈ 1.13M px ≈ **4.5MB**，读 100 页 ≈ 450MB 常驻——这是「越读越卡」最贵的一笔。

做法：

- `WorkspaceView::reader_page_images`（`mod.rs`）：`page → Arc<Image>`，只留最近一批。
- `touch_page_images`（`load.rs`）：每次可视范围更新时登记当前页的图，按
  `pages_to_release(pages, current)` 把离当前页 > `PAGE_IMAGE_KEEP`（24）的还回去。
- 换材料时清空句柄表——页号在不同材料之间会撞。

**测试**：`page_images_are_released_outside_the_window`（纯策略：±24 留、更远释放、不分方向）。
**未验证**：`remove_asset` 之后的缓存状态在无头环境里没有断言（`Image::is_asset_cached` 仅在
`test-support` 下可见，且要先经过一次真实绘制才会入缓存）。这一条列入手动清单：
打开一本长书从第 1 页滚到第 100 页左右，看进程 RSS 是否稳定而不是单调上涨。

## 收尾（2026-12-01）：实际改动、测试、未做项

### 实际改动（9 个 commit）

| 提交 | 内容 |
|---|---|
| `ec8be64` | 变更文档（本文件） |
| `18c7f45` | 源码守卫：布局 pass 不许改写读者状态（今天红） |
| `b49c90e` | 可视范围改从滚动偏移算，渲染回调只画不发状态 |
| `c49ba1d` | 跳转落地才落进度，宽度兜底可重置 |
| `258f4e5` | 加载拆两段：缓存页立刻上屏、缺页逐页补 |
| `b9a8a0a` | 全命中缓存的那批加载自己收尾放闸 |
| `c8ab632` | 扫描页 OCR 离开渲染路径 |
| `3e38808` | 少读重复数据 + 解压页图按窗口还给资产缓存 |
| 本条 | `docs/capabilities.md` 补证据 + 文档收尾 |

### 测试结果

`cargo test -p ueberneon-desktop` → **213 passed / 0 failed / 1 ignored**；
`cargo test -p ueberneon-desktop --test capabilities_evidence` 绿。
反向验证真做过的三条：

| 测试 | 反向补丁 | 结果 |
|---|---|---|
| `layout_pass_does_not_reset_the_reader` | 回调改回按框架给的范围判断 | 红 |
| `a_fully_cached_load_clears_the_loading_flag` | 删掉收尾清标志 | 红 |
| `jumping_persists_the_target_page` | 删掉落地写 | 红 |

### 未验证（需要人手）

1. 「谁先好谁先上屏」的时序——无头环境采不到中间态，只有结构保证。
   手动清单：翻一本图文多的书，快速滚过两页，页面应当逐页弹出而不是一起出现。
2. `remove_asset` 之后解压位图是否真的被释放。手动清单：长书从第 1 页滚到第 100 页上下，
   看进程 RSS 是否稳定（应当稳定在几百 MB 以内，而不是单调上涨）。
3. 扫描页 OCR 的「不挡上屏」。手动清单：打开扫描件滚一页，位图先出、选区后到。
4. 打开/关闭大纲不再变灰——`toggling_the_outline_keeps_the_page` 在无头环境绿，
   但真实窗口的宽度变化路径建议再手点一次。

### 未做（明确留下）

- **缩放档位**（用户 2026-12-01 决定不做）：缩放仍会重渲染 + 重编码 + 落新比例文件。
- **PNG 编码/解码开销**：`render_page_png` 里 BGRx→RGB（2.4ms）+ PNG 编码（5–11ms）、
  读回解码（6–16ms）还在。下一步最值钱的一条：改存 raw BGRA 并直接给
  `ImageSource::Render`，能省 11–27ms/页——但要改磁盘缓存格式与 `crates/pdf` 的签名，
  属单独一票。
- **`material_assets` / `materials/artifacts`** 仍是空实现（PDF 里的图与公式没有抽出来落盘）。
- **印刷页码映射**（用户 2026-12-02 决定不做）：大纲页码与工具栏页码都取 PDF **物理页**，
  与书上印的页码差几页（前言/版权页/罗马数字）。要显示「书上印的页码」得从每页文字层里
  识别页脚再建映射——明确不做。
- **缩放档位**（用户 2026-12-01 决定不做）：缩放仍是每次改倍率就重渲染 + 重编码 + 落新文件。

## 第二轮（2026-12-01）：预热

手动验证回报：RSS 回落后**阅读仍然很卡**。按原计划继续，第一条是预热——
它是「结构性缺口」而不是微优化：以前是「滚到哪才渲染到哪」，所以永远在等
（冷页文字页 4–10ms、图文页 20–130ms，再加 PNG 编码 5–11ms）。

做法（`load.rs` 阶段四）：可见范围渲染完之后，继续把后面 `PREFETCH_PAGES = 4` 页
渲进**磁盘缓存**。三条纪律：

1. 不碰 `reader_pages`（界面状态归阶段一/二），所以不增加内存；
2. 每页前查代号，被新加载顶掉立刻停（最多浪费一页）；
3. 只往前预热，回滚由可见范围自身的 ±1 兜。

**测试**：`pages_ahead_are_warmed_into_the_disk_cache`——加载 0 之后，第 3 页
必须已经能用 `load_cached_page` 命中（冷缓存下它返回 `None`，所以这条不是恒真）。
反向验证：删掉预热循环 → 红。

### 下一步（接第二轮）

| 项 | 收益 | 代价 |
|---|---|---|
| **raw BGRA + `ImageSource::Render`** | 省 PNG 编码 5–11ms + 读回解码 6–16ms（约占热页成本 60%） | 改 `crates/pdf` 签名 + 磁盘缓存格式 + 5 个调用点；旧 `pNNNN@s*.png` 靠换文件名前缀自然过期 |
| 两段式位图 | 滚动中先用 1.0x 占位（省一半光栅化），停滚后换 1.5x | 观感折衷，需要产品确认 |

## 第三轮（2026-12-01）：掉帧 + 机器特别热

手动回报两件事：**掉帧**、**电脑特别热**。后者说明不是偶发，而是有东西在持续满负荷跑。

先做两件事：

1. **删掉每帧白做的活**：列表项尺寸 `sizes`（5405 页 = 40KB 分配 + 虚拟列表里 40KB 深比较 × 60fps）
   改成按 `(页数, 阅读区宽度, 缩放)` 缓存，尺寸换了才重算（`mod.rs::reader_item_sizes`，
   在 `load.rs` 两处尺寸赋值/清空处失效）。
2. **埋点**：`PKOS_FRAME_TRACE=1` 时每 60 帧打一行
   `[frame] n=60 render avg=…ms max=…ms loads=…`。
   - `render` 只量「构建元素树」：它小、帧还掉 → 时间在布局/绘制/GPU，不在我们的 render。
   - `loads` 是同一批帧里 `load_page_range` 的次数：**一直涨就是反复重新加载**
     （读一个范围 → 一帧 → 又读），那会烧 CPU 却让用户什么都等不到。

### 怎么读这两行

| 现象 | 结论 |
|---|---|
| 空闲时 `[frame]` 还在刷 | 有重绘循环（谁在 notify），要先掐掉 |
| `loads` 稳定接近 60 | 每帧都在重新加载，`covered` 判据失效 |
| `render avg` 小、帧仍掉 | 瓶颈在 GPUI 布局/绘制/纹理上传，不在我们的构建 |
| `render avg` 大 | 我们的元素树太重，按页面组成砍 |

## 第四轮（2026-12-01）：大纲虚拟化

埋点回报 `[frame] render avg=3.68ms max=23.85ms loads=5`：

- `loads=5` 且只有一批 → **空闲不刷帧、没有加载循环**（S2/S5 掐掉了）。
- `render avg=3.68ms` → 光构建元素树就占 16.7ms 预算的 22%；`max=23.85ms` 就是掉帧那一帧。

嫌疑锁定在左侧大纲：`pages/materials.rs` 的 `outline_panel` 把 `outline_rows(view)` 的每一行
都用 `.children(...)` 塞进普通滚动容器，**没有虚拟化**。带章节树的书（`sections → outline`
全部 `level = 0`，一条都不折叠）动辄上千行，每帧全建一遍。

改法：`outline_rows` 一帧只算一次（`Rc`），行高固定 `OUTLINE_ROW_H = 22`，交给
`v_virtual_list`。1050 条和 10 条每帧都只建视口那几行。

**测试**：`the_outline_virtualizes_its_rows`（源码守卫：`outline_panel` 里必须有
`v_virtual_list(`、不许有 `.children(outline_rows(`）。全包 **215 passed / 0 failed**。

**复测标准**（同一本书同一台机器，`PKOS_FRAME_TRACE=1`）：`render avg` 应落到 1ms 以内，
`max` 不再出现 20ms+。若 avg 已达标而帧仍掉，才轮到 GPU/纹理层（那时 raw BGRA 与
两段式位图才有意义）。

## 未决 / 待用户确认

- 本文件（S0）提交后**停下等确认**，确认了才开始 S1。
- S4/S5 会改动 `reading/load.rs` 的加载骨架，若过程中发现与 V17 的老护栏（`last_width`/`jump_lock_until`）语义冲突，
  回写本文件的「决策」并重新确认。

## 审查结论（2026-12-02）

双轴审查（`/skill:code-review 85a778b`）报告见 `docs/reviews/2026-12-01-reader-render-and-resize.md`。
报告里 2 条 P1 + 5 条 P2 已在本票收尾时修掉：

- **P1 扫描页 OCR 覆盖面**：OCR 只覆盖「本批渲染出来的页」，磁盘缓存命中或预热过的扫描页
  永远不跑 `ocr_focus_page`——滚过去 `covered` 成立、不加载、选区永不到来。已补：焦点页若
  已在 `reader_pages` 且 `chars` 为空，也跑一次。
- **P1 `ImageCache` 缩容**：计划写 16 → 8，代码没改。已改。
- P2 阶段注释顺序、`sync_visible_pages` 自引用行号、V15 引用（资产缓存真正的落点是
  `gpui-pre/src/app.rs:949`/`:3124`，不是 `asset_cache.rs`）、测试表与「涉及的文件」表，均已更正。
