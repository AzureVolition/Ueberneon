# 模型设置 v3.1：删能力、翻译独立成档、自动保存、下拉选择

- 分支：`agent/llm-settings`（未合并，继续在此分支）
- 日期：2026-11-12
- 状态：**已实现**（commit `1da2ac7`；121 单元测试全绿）
- 前情：`docs/changes/2026-11-12-llm-routing.md`（v3）

## 1. 用户指令 → 动作

| # | 指令 | 动作 |
|---|---|---|
| 1 | 解决 bug | 删掉 `draft_from_form` 里「合并隐藏输入框」这条路径：编辑器直接改草稿。它就是「取消编辑器后点保存，把值写到另一个 provider」的根因 |
| 2 | 保存按钮没必要，改动就保存 | 删掉底部「保存」。所有改动（编辑器确定 / 上下架 / 选模型 / 启停 / 删除）都立刻 `save_draft` 落盘 |
| 3 | 能力这个东西没必要，删掉 | 删 `Capability` 全部相关：字段、标签 UI、编辑器勾选框、按能力过滤、`CapabilityMismatch` |
| 4 | 新增 model 的 provider 应该可以更改 | 模型编辑器里加 Provider 选择（默认当前选中的那个） |
| 5 | 从服务拉取应该加上取消 | 拉取时显示「取消」，丢弃 `models_task` 即取消 |
| 6 | Task Routing 选模型用 option | 换成下拉（点开一张选项卡片），不再用按钮平铺 |
| 7 | 翻译是另一种 task，不是 task 内的属性 | `TaskLevel` 增加 `Translate`；`TaskRoute` 删掉 `translation` / `translation_enabled` |

## 2. 需要我自己定的语义（写死）

### 2.1 自动保存失败了怎么办

- 每次改动：先改内存草稿 → `validate` → 写盘。
- `Ok`：状态栏「已保存」，来源行刷新。
- `Rejected`（校验不过）：**不写盘**，草稿留在内存里继续编辑，状态栏 + 结果行说明原因；
  来源行显示的是**磁盘上的事实**（与草稿不一致时，结果行会写「尚未保存」）。
- `Write`（写盘失败）：同上，且原文件保持不变。
- 不提供「撤销」：文件是权威，下一次成功的改动会覆盖。

### 2.2 翻译成为第三档

- `TaskLevel::{Fast, Advanced, Translate}`，serde `fast` / `advanced` / `translate`；
  标签：对话 / 后台抽取 / 翻译。
- `TaskRoute { enabled, primary }`——一个档只指向一个模型，翻译不再挂在别的档上。
- `resolve_translation` 退化成 `resolve_task(read, TaskLevel::Translate, env)`。
- 迁移：
  - v3 旧形状（`tasks.fast.translation` 存在）：把该模型的 `primary` 迁到 `tasks.translate`，
    `enabled = translation_enabled`；`translation*` 两个字段读时就丢（新类型没有它们）。
  - v1 扁平：三档都指向同一个模型（`translate.enabled = true`）。
  - v2 routes：translate 不配（与上一版一致，不因为升级就开始烧 token）。

### 2.3 「source」行与徽标说实话

- 来源行三句：对话 / 后台抽取 / 翻译。
- 徽标改「有 Key / 无 Key / 已停用」——「Connected」这个词在我们没有真的连过时不成立。

## 3. 实现细节

- 下拉用**自绘弹层**（`llm_select: Option<SelectTarget>` + 绝对定位卡片），
  不引 `gpui_component::Select`：后者要 `SelectState` + `SearchableListDelegate` + 事件三件套，
  而这里候选集是个位数。视觉与 `<select>` 一致：点开列表、点一项即选中并保存。
- 编辑器按钮文案：`保存`（一步落盘）/ `取消`。
- 拉取取消：`models_task = None` 丢弃任务即取消，`llm_busy = false`，状态栏「已取消」。
- 删能力后，路由下拉列出**全部启用的模型**；翻译档也一样（不再校验它能不能翻译）。

## 4. 测试

1. `capabilities_are_gone_from_the_file`：旧 v3 文件里带 `capabilities` 仍能读，且不报错
2. `translation_is_its_own_task`：`tasks.translate.primary` 解析出配置
3. `legacy_translation_fields_migrate_to_the_translate_task`
4. `editing_one_provider_does_not_touch_another`（bug 回归：取消编辑器后保存不得改别人）
5. `every_change_is_saved_immediately`：切换一档模型 → 文件立刻变
6. `rejected_change_keeps_the_file_untouched`
7. `translation_without_its_own_task_reports_it`

## 5. 风险

| 风险 | 对策 |
|---|---|
| 自动保存让「点一下」变成一次写盘 | 文件只有几百字节，走原子写；写失败会明说，不会静默 |
| 删能力后误把 embedding 模型选去当主模型 | 接受：用户明确说能力没必要；选错了在对话时立即报错 |
| 下拉弹层的点击穿透 | 复用覆盖层的 `.occlude()` + 卡片吃点击 |

## 6. 实现记录

| 落地 | 说明 |
|---|---|
| bug | `draft_from_form` 不再读那三个「只在编辑器里出现」的输入框；编辑器直接改草稿并落盘 |
| 自动保存 | 新增 `WorkspaceView::persist`；**不受 `llm_busy` 影响**（拉取/测试连接期间也能改配置） |
| 失败语义 | 不写盘 + `llm_dirty` + 原因上屏；`refresh_model_form` 在 dirty 时不覆盖草稿 |
| 删能力 | `Capability` 枚举、字段、标签、勾选框、过滤、`CapabilityMismatch` 全删 |
| 翻译成档 | `TaskLevel::Translate`；`tasks` 用更宽的 `TaskDto` 读盘，旧 `translation*` 字段迁到独立档 |
| 下拉 | 自绘弹层（`SelectTarget`），与编辑器覆盖层互斥，打开一个就关掉另一个 |
| 取消拉取 | `cancel_fetch`：丢弃 `models_task` 即取消 |
| 额外修正 | `validate` 允许「已加 provider、未挑模型」的中间态——改动即保存下这是必经一步（先前会被拒，导致「加完 provider 却什么都没保存」） |
