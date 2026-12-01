# 过程块：看得见的滚动条 + 到顶继续滚外层

worktree：`.worktrees/process-scrollbar-merge`　分支：`agent/process-scrollbar-merge`
（原分叉在 `.worktrees/process-scrollbar`／`agent/process-scrollbar`，2026-12-01 挪到 main 之上重新落地）

日期：2026-11-26

## 目标与验收标准

上一轮把「滚轮同时滚过程块和外层」修好了（`on_scroll` + `stop_propagation`），但代价是**滚不动了
也永远不交给外层**：过程块滚到顶/到底，外层完全不动。另外过程块内部滚了多少，屏幕上没有任何提示。

**验收标准**：

1. 过程块右侧有一条滚动条，滑块位置与长度跟着内容与偏移走；内容不溢出时不出现。
2. 滚到底后继续往下滚 → **外层**开始滚；往回滚到顶后继续往上滚 → 外层也动。
3. 中间状态（还能滚）滚轮只动过程块。

## 现状核对

| # | 现状 | 证据 |
|---|---|---|
| V1 | 过程块 `max_h(320)` + `overflow_y_scroll()`，已有内部滚动 | `apps/desktop/src/app/mod.rs:6727-6728` |
| V2 | 上一轮加的 `on_scroll(stop_propagation)` **无条件**截断，外层永不接手 | 同处（`2026-11-26-chat-answer-budget.md` 的 S3） |
| V3 | gpui-pre 只为滚动条**预留**宽度，不画条：`scrollbar_width` 只进 taffy 布局 | `gpui-pre style.rs:1200-1220`、`taffy.rs:497`；`div.rs` 里没有 scrollbar 的绘制代码 |
| V4 | 项目已有滚动条配色 | `apps/desktop/src/app/theme.rs:182-184`（`scrollbar` / `scrollbar_thumb` / `scrollbar_thumb_hover`） |

所以滚动条得自己画，接手外层的条件得自己算。

## 决策

| # | 决策 |
|---|---|
| D1 | 用 `track_scroll(&handle)` 持有过程块的滚动句柄，滚轮处理时读 `offset()` / `max_offset()` 判断「还能不能滚」 |
| D2 | 滚动条自己画：绝对定位在右侧的 4px 圆角条，高 = 视口²/内容，位置 = 进度 × 可走距离；`max_offset == 0` 时不画 |
| D3 | 把「要不要截断」「滑块在哪」写成两个**纯函数**并加测试——gpui-pre 没有滚轮注入，几何算错只能靠人眼，这两个函数是唯一能守的地方 |
| D4 | 不引入第三方滚动条组件；不动其他滚动容器 |

## 计划步骤

| 步 | 做什么 |
|---|---|
| S1 | 两个纯函数 + 测试：`keep_wheel_inside(delta, offset, max)`、`scrollbar_thumb(view_h, offset, max)` |
| S2 | `WorkspaceView` 加 `process_scroll: RefCell<HashMap<String, ScrollHandle>>`（`chat_view(&self)` 不可变，只能内 Mutex） |
| S3 | 过程块：`track_scroll` + 条件截断的 `on_scroll` + 绝对定位的滑块 |
| S4 | 变更文档回填 |

## 测试

| 测试 | 断言 |
|---|---|
| `wheel_stays_inside_until_the_block_hits_its_end` | 中间状态（上下都还能滚）→ 截断；到底还往下 → 交给外层；到顶还往上 → 交给外层；`max == 0` → 永远交给外层 |
| `scrollbar_thumb_tracks_offset_and_content` | 内容不溢出 → None；刚好一半 → 高度一半、位于顶部；到底 → 滑块贴底；滑块高度不小于 24px |

第一条在改之前必红（旧行为是无条件截断，等价于「永远留在里面」）。

## 验证命令

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/process-scrollbar
cargo fmt -p ueberneon-desktop
cargo test  -p ueberneon-desktop
cargo check -p ueberneon
```

**人工验证（只能由用户做）**：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/process-scrollbar
scripts/dev-desktop.sh
```

展开过程：① 右边有滑块，滚的时候它跟着走；② 滚到底继续滚 → 外面的对话开始滚；③ 回来滚到顶继续滚 → 外面往上滚。

## 风险 / 回滚

| 风险 | 处理 |
|---|---|
| 滑块位置与真实内容高度有偏差 | 用 `max_offset`（gpui 自己按内容尺寸算出来的）+ 视口高，不自己估内容高度 |
| 触控板惯性滚动在边界反复横跳 | 判定用「是否还有余量」，余量为 0 才交给外层；惯性到边界自然交给外层，观感与系统滚动一致 |
| 回滚 | 单 commit，`git revert` 即回到「无条件截断」 |

## 进度与验证（实现后回填）

S1–S3 一次落地，提交 `38e3542`。

| 检查 | 结果 |
|---|---|
| `cargo test -p ueberneon-desktop` | 190 passed（含两个新测试与 `capabilities_evidence`） |
| `cargo check -p ueberneon` | 通过 |

**bug 形状验证**：把 `keep_wheel_inside` 改成无条件 `true`（等价于上一轮的
「永远截断」），`wheel_stays_inside_until_the_block_hits_its_end` 立即红：

```
panicked at apps/desktop/src/app/mod.rs:10400: 滚到底之后外层要接手
```

还原后绿。

**未验证**：滚动条的外观、以及「到顶/到底交给外层」在真机上的手感（触控板惯性）。
gpui-pre 没有滚轮注入接口，仓库也没有 UI 事件模拟设施，只能人工验。

## 实机迭代记录（三次才成）

| 轮次 | 现象 | 原因 | 修法 |
|---|---|---|---|
| 1 | 一滚滑块就消失 | 滑块画成了**滚动容器的子节点**，绝对定位坐标是内容坐标，跟着内容平移 | 挪成兄弟节点：外层 relative 包住「滚动容器 + 滑块」 |
| 2 | 滑块正常，但 ②③ 从不发生 | `delta.y` 的符号凭直觉写反了：gpui 里**负＝往下滚** | 把判断的符号翻过来（`delta < 0` 才是往下） |
| 3 | — | 同一份日志还显示 `offset` 会越界（`-4684` 而 `max=4403`）：滚动监听先累加、绘制阶段才夹取 | 判定前把 `offset` 夹回 `[-max, 0]` |

第二轮靠 `<workspace>/.app/logs/scroll-debug.log` 里的原始读数定位（`PKOS_SCROLL_DEBUG=1` 才写），
第三轮确认后把这套日志删掉，只把「符号约定」与「越界读数」写进 `keep_wheel_inside` 的注释。

**结论（用户实机）**：① 滑块出现且滚动时跟随；② 滚到底继续滚，外层接手；③ 回到顶继续滚，外层往上。

## 合并（2026-12-01）

原分支基于 `2026-11-26` 的 main；期间 `app/mod.rs` 已被拆过（14227 → 2612 行），
那 183 行改动所在的对话渲染已经搬进 `app/chat.rs`，原来的提交没法直接 rebase。所以：

- 渲染改动原样落到 `apps/desktop/src/app/chat.rs`（过程块的滚动容器与滚动条兄弟节点）；
- 字段 `process_scroll`、常量 `PROCESS_MAX_H` / `PROCESS_BAR_W`、
  两个纯函数 `keep_wheel_inside` / `scrollbar_thumb` 落在 `apps/desktop/src/app/mod.rs`；
- 两条测试搬进 `apps/desktop/src/app/ui_tests.rs`；
- 行为一字未改，用户 2026-11-26 的实机结论（①滑块跟随 ②到底接手 ③到顶往上）仍成立。

合并后 `cargo test -p ueberneon-desktop` 205 条全绿（原 203 + 这两条）。
