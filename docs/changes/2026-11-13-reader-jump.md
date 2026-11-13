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
- [ ] 虚拟列表回调是 `page_index` 的**唯一**常规写者：`pending_jump` 未清空时跳过回写
- [ ] 异步渲染完成用**捕获的 target** 滚动，不读 `self.page_index`
- [ ] 纯函数 `page_for_offset` 与 `reader_offset_for` 互为逆：178 页 × 3 个缩放比逐页断言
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
4. 异步完成分支用**闭包捕获的 `scroll_to`** 做 `scroll_to_item`，不再读 `this.page_index`
   （缩放锚点分支不变）
5. 四个入口改用 `jump_to_page`：`app/pages/materials.rs`（目录 ×2）、`jump_to_hit` 经
   `open_material_at`、页码输入框、`turn_page`；`open_material_at` 与 `restore_tabs`/切标签
   同样经它
6. 测试：逆函数 roundtrip；`jump_to_page` 后 `pending_jump` 被清空且 `page_index` 落到目标

## 4. 涉及文件

- `apps/desktop/src/app/mod.rs`（主改）
- `apps/desktop/src/app/pages/materials.rs`（两个目录点击）
- `apps/desktop/src/app/shell/mod.rs`（`open_material_at`、恢复路径）

无 migration、无依赖变更。

## 5. 风险 / 回滚

| 风险 | 应对 |
|---|---|
| `pending_jump` 已是"半个第二写者"，有人误解为可以随便写 | 它只允许由 `jump_to_page` 置位；注释写明"只表达意图，不表示当前页" |
| 跳转后用户立刻手动滚动 | `pending_jump` 在异步完成时清空，之后列表接管，符合预期 |
| 缩放时视口锚点的既有行为被改坏 | 缩放分支原样保留；测试覆盖 `reader_offset_for` 的 roundtrip |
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
