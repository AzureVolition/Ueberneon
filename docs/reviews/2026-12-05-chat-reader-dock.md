# Review · chat-reader-dock（ReaderPane 重构 + 夜蓝底 + S11 文档）

范围：`20d7c9c..940b81a`（18 个 commit，本任务的起点是 §11 那个交接 commit）
日期：2026-12-05
方式：`/skill:code-review` 双轴并行（Standards / Spec），各自独立上下文。

> **两个子代理都没拿到 shell**（只有文件读取权限），所以它们**没有逐 commit 看 diff**，
> 结论全部来自 HEAD 的文件内容。下面对每一条都做了代码核实（父会话有 shell）：
> 属实的按严重度处理，不属实的写明理由。

---

## Standards

### 硬违规

| # | 发现 | 核实 | 处理 |
|---|---|---|---|
| S1 | `docs/decisions/0010` 决定 2 把宿主差异写成了封闭清单，漏了 `quote`（`WINDOW.quote=false` / `DOCK.quote=true`），违反 AGENTS.md「文档里描述的范围必须与实际实现逐字对得上」 | ✅ 属实 | 已修（`fe7fa35`）：决定 2 补上"只有对话内才有「引用到对话」"，并点明材料详情两边都没有 |

### 判断题（基线坏味道）

| # | 发现 | 核实 | 处理 |
|---|---|---|---|
| S2 | **Duplicated Code / Data Clumps**：`ReaderTab` 的六字段字面量在四处各抄一遍（`reader_state.rs:497`、`chat.rs:1385`、`reading/tabs.rs:47`、`shell/mod.rs:474`），加一个字段要改四处 | ✅ 属实（`open_reader_tab` 还 find 了三次） | 已修（`83098b4`）：`ReaderTab::from_row(&MaterialRow)` 成为唯一构造点 |
| S3 | **Middle Man** 风险：`WorkspaceView::reader_pane()` 与 `reader_pane` 字段同名，只是转发 | 判断保留：同名方法与字段并存容易误读，但调用方只有两处、语义清楚（"取窗口宿主的面板"）；删掉会让 `view.reader_pane.read(cx)` 到处都是 | 不改，记在这里 |

### 复核通过的部分

- §11「不许破」五条在 HEAD 成立：页签栏只有 `tab_strip` 一份（`shell/tabs.rs:132`）、
  右键菜单只有 `selection_menu` 一份（`reading/view.rs:690`）、能力表是唯一声明处
  （`reader_state.rs::for_host`）、`Excerpt` 是阅读核唯一出口、两个宿主嵌同一个
  `ReaderPane`（`shell/reader.rs:30`、`chat.rs:1036`）。
- `with_reader` / `reader_installed` / `reader_listener` 在源码里 0 命中。

---

## Spec

### 缺失 / 只做了一半

| # | 发现 | 核实 | 处理 |
|---|---|---|---|
| P1 | §9.1 声明能力表有 `detail: bool`，并说"测试守 DOCK 的 detail 必为 false"；实际 `ReaderCapabilities` 只有 5 项，没有 `detail` | ✅ 属实 | 已修（`fe7fa35`）：文档改成 5 项，并写清"材料详情两边都没有"（`only_the_library_keeps_the_detail_panel` 早就钉住了这个事实） |
| P1 | §4 S4 许诺把 `knowledge_actions.rs:17` 的宿主判断"换成查表"，实际仍是 `reader_window.is_some() \|\| in_reader_window()` | ✅ 属实，但**不该换**：那句问的是"我在哪种壳里"（要不要写状态栏），不是"要哪几项能力" | 改文档（`fe7fa35`）：S4 行写清实际做法与不换的理由 |
| P2 | §5 文件表要求"`preset` 删掉"，实际字段还在，且被 `chat_focus` 读成 `Focus.selection` | ✅ 属实（它确实是死字段：无赋值点，`Focus.selection` 恒为 `None`） | 已修（`83098b4`）：删字段 + 两处写 + 那句读；行为不变 |
| P2 | §4 S6 说"`chat_focus` 改读 `chat.reader`"，实现读的是**窗口那侧**的面板 | ✅ 属实 | 改文档（`fe7fa35`）：写明理由（对话面板是"边问边看"的临时阅读区，不是提问焦点） |
| P2 | §8 列的 12 个测试名，实际只有 1 个真存在 | ✅ 属实 | 已修（`fe7fa35`）：§8 按实际名字重写，缺的逐条标"未落地 + 原因" |
| P2 | D4 说小列表"其余按最近阅读"，实现按标题 | ✅ 属实（`reading_positions` 只有页码，没有时间戳） | 改文档（`fe7fa35`）：D4 按事实写，并注明"按最近需要时间戳，没做" |

### 越界（做了但规格没要求）

未发现。`e4a6fdd`（侧栏改夜空）与 `940b81a`（纸抬一档）都超出了 §9.2 的原值表，
但**是用户当轮明确要求的**，并已写进 §9.2 与 §11.2，不算越界。

### 存疑

| # | 发现 | 核实 | 处理 |
|---|---|---|---|
| Q1 | 引用块定位取"同页子串首个命中"，页面有重复文本时会挂错 `block_id`；§4.1 的 `Excerpt` 本应自带块区间 | ✅ 属实 | 记进 ADR 0010「未决」（`fe7fa35`）：要根治得让 `Excerpt` 自带块 id，属下一步 |
| Q2 | 引用完自动收起（`chat.rs:1360`）与 A2"自动收起只发生在发送这一个时刻"冲突 | ✅ 字面冲突，代码是 S6 的设计（引用完接着在输入框里问） | 改文档（`fe7fa35`）：A2 写明两个时刻（发送 / 引用完成） |

### 未验证项（没有自动化测试，只有实机）

| 项 | 为什么没测 |
|---|---|
| A1「盖住含标题行」 | 只测了"真的画出来 + 有高度"（`the_docked_reader_actually_renders` / `the_docked_reader_pane_gets_its_height`）；"标题行一起让位"没有单独断言 |
| A2「发送时自动收起」 | `ask()` 在模型配置缺失时提前返回（`chat.rs:392-395`），离线跑不到"发送成功"那一支；要么假 provider 发真请求（网络），要么把 `begin_send` 抽出来单测（测实现） |
| A2「流式期间可展开」 | 同上，要真跑一轮流式 |
| A2「大纲随收起一起消失」 | 收起时整块不画，结构上成立；没有断言 |
| A5「页签栏同一组件」 | 结构上只有 `tab_strip` 一份，没有测试钉住 |

这五条都进了 `docs/changes/2026-12-04-chat-reader-dock.md` §8 的"未落地"行。

---

**结论**：Standards 1 处硬违规（已修）+ 2 处判断题（修 1 留 1）；Spec 2 处 P1（1 处改文档、
1 处改代码）、4 处 P2 全部处理、2 处存疑已落文档、5 项未验证已逐条登记。**无阻塞项。**
