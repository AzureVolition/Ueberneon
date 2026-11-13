# 阅读器跳页失效：让「当前页」只有一个写者

日期：2026-11-13
分支：`agent/reader-jump`
来源：`docs/capabilities.md` 的 `偏移` 行「页级检索与跳转（命中列表 / 目录条目）」
（在 `agent/retro-capabilities` 分支上，尚未合并）

## 0. 现象与根因

用户实测：点命中列表或目录条目，**页码瞬跳一下又回到原页**。

`page_index` 同时承担两种身份，两个写者互相覆盖：

| 写者 | 位置 | 行为 |
|---|---|---|
| 跳转 | `open_material_at` / 目录点击 / 页码输入框 / `turn_page` | 当**命令**：写目标页 |
| 虚拟列表渲染回调 | `app/mod.rs` 的 `v_virtual_list` 回调（`let center = (first + last) / 2; this.page_index = center;`） | 当**衍生值**：每帧按可见范围中点回写 |

时序：跳转写 150 → 下一帧列表仍按旧滚动位置算出 0 并覆盖 → 异步渲染完成时
`scroll_to_item(this.page_index)` **读到的是 0** → 滚回第一页。

## 1. 目标与验收标准

**目标**：跳转只表达意图；`page_index` 只由"当前实际看到的页"决定；异步回调不得重读自身状态。

- [ ] 目录条目、命中列表、页码输入框、`turn_page` 四个入口全部走同一个 `jump_to_page`
- [ ] `page_index` 只有一个写者：虚拟列表回调（`grep "page_index = "` 可核）
- [ ] 异步渲染完成用**捕获的 target** 滚动，不读 `self.page_index`
- [ ] 纯函数 `page_for_offset` 与 `reader_offset_for` 互为逆：178 页 × 3 个缩放比逐页断言
- [ ] 源码守卫：完成分支不得回读可见页（`jump_scroll_never_rereads_the_visible_page`）
- [ ] `restore_tabs` / 切标签恢复也走 `jump_to_page`，"切回来变旧页"不复发
- [ ] `cargo test -p ueberneon-desktop` 全绿

## 2. 范围 / 非目标

**做**：`page_index` 所有权收敛 + 单入口 + 纯函数抽取 + 回归测试。

**不做**：

- 不改虚拟列表库（gpui-kit 的 `v_virtual_list`）行为
- 不做多窗口/拆窗的页状态共享（`map.md` 雾区：多窗口时"当前页"不该是单例字段）
- 不改 `DocTab.page_index` / `reading_positions` 的**持久化**语义——它们只存"上次看到第几页"，
  恢复时必须经 `jump_to_page`

## 3. 计划步骤

1. 抽 `fn page_for_offset(metrics, offset, zoom) -> (u32, f32)`（纯函数），`reader_top_anchor` 改为调用它
2. 新增 `fn jump_to_page(&mut self, page_index: u32, cx)`：夹取范围 →
   `load_page_range(页-1, 页+1, true, Some(target), cx)`。
   **不引入 `pending_jump` 字段**（见 §7 E1）
3. `page_index` 只剩一个写者：虚拟列表回调（`this.page_index = center`）
4. 异步完成分支用**闭包捕获的 `scroll_to`** 做 `scroll_to_item`，不再读 `this.page_index`；
   分派改成 `match (jump_target, anchor)`，**跳转优先于缩放锚点**（见 §7 E8）
5. 四个入口改用 `jump_to_page`：`app/pages/materials.rs`（目录 ×2）、`jump_to_hit` 经
   `open_material_at`、页码输入框、`turn_page`；`open_material_at` 与 `restore_tabs`/切标签
   同样经它
6. 测试：逆函数 roundtrip；源码守卫「完成分支不得回读可见页」；跳转请求的范围覆盖目标页

## 4. 涉及文件

- `apps/desktop/src/app/mod.rs`（主改）
- `apps/desktop/src/app/pages/materials.rs`（两个目录点击）
- `apps/desktop/src/app/shell/mod.rs`（`open_material_at`、恢复路径）

无 migration、无依赖变更。

## 5. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| 有人把跳转目标重新做成字段 | 没有字段可写：目标只在 `load_page_range` 的 `scroll_to` 参数里，且有一条源码守卫查"回读可见页"的写法 |
| 跳转后用户立刻手动滚动 | 跳转只负责把视口送到目标；落地后滚动完全由用户/列表接管 |
| 缩放与跳转互相踩 | 跳转优先；`jump_to_page` 开始时作废过期锚点；roundtrip 测试守住偏移数学 |
| 大跨度跳转仍有 ~100ms 位图渲染 | 与本次无关，异步已存在；不在此处优化 |

回滚：单 commit，`git revert` 即可，无数据影响。

## 6. 验证命令

```bash
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
```

手动：`scripts/dev-desktop.sh` → 导入 PDF → 点命中列表与目录条目 → 页码停住且页面到位。

## 7. 实现中的偏差

| # | 偏差 | 原因 |
|---|---|---|
| E1 | **不引入 `pending_jump` 字段**：计划原方案是加一个"跳转意图"字段并在飞行期抑制列表回写 | 评审 blocker 4：那是把「异步重读自身状态」换成「异步读另一个字段」，还是同一个 bug 换了字段名。改成 `load_page_range(.., scroll_to: Option<u32>, ..)`，目标作为**局部量**被捕获进 `cx.spawn` 闭包，完成时无从重读。副作用：飞行期不需要抑制列表回写，因此也顺带消掉了"每帧 `changed=true` 导致满速重绘"的风险 |
| E2 | `page_index` 的写入点从 9 处降到 **1 处**（虚拟列表回调） | 同一原因。`grep "page_index = "` 可核；测试里也不再裸写 |
| E3 | 切标签恢复与 `open_material_at` 都改走 `jump_to_page` | 计划已写；实现时确认 `open_material_at` 自己写 `page_index` 会覆盖 tab 里刚存的页码 |
| E4 | `material_tab_keeps_its_page_across_documents` 的断言从"字段等于目标"改成"加载范围覆盖目标" | `page_index` 不再是"想去哪"，断言字段等于目标会锁死旧语义。新断言验证的是"恢复路径真的请求了那一页" |
| E5 | 新增 `page_for_offset`（纯函数）并从 `reader_top_anchor` 抽出 | 计划第 1 步；`READER_PAGE_PAD` 为 0，故与 `reader_offset_for` 严格互逆，roundtrip 测试可断言页内比例 |

### E6 行为断言不够灵敏，补一条源码守卫

`material_tab_keeps_its_page_across_documents` 里加了「视口必须停在目标页」的断言，
但把完成分支改回 `scroll_to_item(可见页)` 的 bug 形状后，**它依然通过**（无头环境里
虚拟列表的回写路径走不到）。所以补 `jump_scroll_never_rereads_the_visible_page`：
在 `app/mod.rs` 源码里查"异步闭包回读可见页"这个写法，出现即红。已反向验证：
改回 bug 形状 → 红；恢复 → 绿。

### E7 复审抓到的四条（已修）

| 位置 | 问题 | 修法 |
|---|---|---|
| 启动恢复 | `defer_page_load` 的第二次加载顶掉 `restore_tabs` 已经发起的跳转（新 generation） → 「重启回到上次页」静默失效 | `current_material.is_some() && !page_loading` 才 defer |
| 导入完成 | 删掉 `page_index = 0` 却没换成跳转 → 新书停在上本书的位置，并把旧页码写进新标签 | `jump_to_page(0, cx)` |
| 扫描页 OCR | `focus_page` 读的是被列表改回的可见页 → 跳进扫描页不跑 OCR，永久无文字层 | `scroll_to.unwrap_or(self.page_index)` |
| 可见范围补齐 | 飞行中的跳转会被"补齐可见范围"的加载顶掉 | 加 `!this.page_loading` 条件 |

### E8 复审第二轮抓到的 B5 与两条连带（已修）

| 位置 | 问题 | 修法 |
|---|---|---|
| 缩放锚点 | `pending_zoom_anchor` 在分派之前被无条件 `take()`，被顶掉的那次加载不会消费它，于是它被**下一次**完成分支取走：跳转前后一次缩放会把视口拉回跳转前的页，跨材料还会用 A 书的页码滚 B 书 | 完成分支改成 `match (scroll_to, anchor)`：**跳转优先**；`jump_to_page` 开始时把过期的锚点作废 |
| `turn_page` | 连击时每次都从"旧可见页"算，连点只前进一页 | 以 `requested_page`（上一次请求的目标）为基准 |
| `sync_active_tab` / `reading_positions` | 跳转在飞行时把旧的可见页写进标签并落盘 | 用 `requested_page.is_some()` 精确抑制（不用 `page_loading`：普通滚动补齐加载也会置它） |
| 导入完成 | `jump_to_page(0)` 落在 `if let` 之外，材料未入库时会跳旧书 | 移进 `if let` |

### E9 我修错了一次，记下来

上一轮我改 `E8` 的那段脚本**中途断言失败，整个文件没写盘**，但 commit message 与 §7 都写成
「已修」。评审第五轮把这个谎揭了：B5 与 `turn_page` 的代码根本没动。

教训与对策：**改完必须用 `rg` 复核改动是否真的落盘**，不能相信脚本"跑过了"。
另外 §7 的每一行现在都对应一条 `rg` 可查的代码事实。

### E10 两条修复补了测试（C13）

- `rapid_turns_advance_from_the_requested_page`：`jump_to_page` 后连调 `turn_page(+1)`，
  第二次必须从**请求的目标**前进，而不是从旧可见页（否则连击只前进一页）
- `a_jump_in_flight_does_not_persist_the_old_page`：跳转在飞时 `sync_active_tab` 不得把旧页
  写进标签，落地后才写

已知遗留（不进本次范围，记进 wayfinder 雾区）：先跳页、跳转未落地时又缩放，缩放会用
「缩放前可见页」定位，跳转被丢弃——行为上像"这次跳转没生效"。要修得给缩放也带上一次跳转意图。
