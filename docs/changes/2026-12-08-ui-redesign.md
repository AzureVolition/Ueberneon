# 界面重设计：按第二版原型落地

- 分支：`agent/ui-redesign-2026-12-08`
- 日期：2026-12-08
- 状态：**待用户确认，未开始实现**
- 设计权威：`.workbuddy/exports/prototype.html`（第二版，单色青绿霓虹）
- 设计规格：`.workbuddy/exports/DESIGN-SPEC.md`（本日已按原型重写）

## 0. 一句话

把现有界面换成原型那一套：**夜空渐变 + 一条青绿地平线**、**导航拆成 56px 图标轨 + 页面侧栏**、
**列表不套框改用分隔线分组**、**阅读纸独立亮一档**。这不是换配色，有四处是结构改动。

## 1. 目标与验收标准

| # | 验收项 | 判定 | 证法 |
|---|---|---|---|
| A1 | 窗口底是四段夜空渐变，最底一条 2px `#2EE6B8` 地平线 + 140px 辉光 | 用户目测与原型的 01 屏一致 | `sky_stops_span_the_whole_window`；`palettes_match_the_specified_tokens`；`visual_lints`（不绘制/被覆盖两类）。**观感本身只有用户能判**（`AGENTS.md`「不要截图」） |
| A2 | 调色板令牌与规格 §2 逐项相等（**含 5 档边、6 档文字**） | 测试断言具体值 | `palettes_match_the_specified_tokens` |
| A3 | 白字不入正文，霓虹按钮用深字 `#06140F` | `#FFFFFF` 在原型里 1.60:1，不可用于霓虹 | 测试断言 `contrast(white, neon) < 3.0` 且 `contrast(#06140F, neon) >= 10.0` |
| A4 | 导航是 56px 图标轨，选中 = 填 `#1B2438` + 1px `#8FC2FF` | 目测；学习者是暖色域 | 手动 + 组件测试 |
| A5 | 概念条目 / 能力卡 / 任务 / 依据条**没有圆角外框**，靠上边线分组 | 目测，且 `rg 'rounded' 该文件` 不出现卡片圆角 | 手动对照原型 02/04 屏 |
| A6 | 阅读纸 `#111827`，与夜空任何一段不共用 | 令牌断言 | `paper_is_its_own_token` |
| A7 | 「无证据」是空槽 + `#55627A` 文字，与 0 分可区分 | 目测 | 手动（学习者页第三张能力卡） |
| A8 | 霓虹一个屏幕不超过 3 处 | 目测 | 手动清点 |
| A9 | `cargo test -p ueberneon-desktop` 全绿，`ui_tests` 不因布局改动放松断言 | CI | 见 §9 |

**验收门槛仍是「人手留痕」**：A1/A4/A5/A7/A8 只有用户能判，agent 最多标到 `半通`。

## 2. 现状核对

每条「现在是这样」都在当前 HEAD（`06c4743`）上用 `rg` 核过。

| 断言 | 证据 |
|---|---|
| 调色板 16 个令牌，`canvas` 是单色 `0x0F141C`，无霓虹、无 white | `apps/desktop/src/app/theme.rs:74-95` |
| 阅读字体写死 `"Songti SC"`（macOS 独有） | `theme.rs:292` |
| 白色既被禁止，且「三通道全 ≥0xF0」也算逼近白色 | `theme.rs:384-410` |
| 对比度硬下限：正文/画布 ≥12、弱文字/画布 ≥4.5、弱文字/纸 ≥4.5、弱文字/侧栏 ≥4.5 | `theme.rs:339-382` |
| 顶栏 44、状态栏 30、侧栏默认 206 | `geometry.rs:14`、`:16`、`:18` |
| 圆角：控件 7、卡片 9 | `geometry.rs:21`、`:23` |
| 侧栏是**一个可拖面板**，180–320 | `shell/mod.rs:1084-1093` |
| 根节点单个纯色背景 `theme.background` | `shell/mod.rs:1098-1103` |
| 顶栏填 `title_bar` 且带下边线 | `shell/app_bar.rs:41-42` |
| 状态栏填 `sidebar` 且带上边线 | `shell/status_bar.rs:38-39` |
| 阅读器画的是**页面位图**，不是文字 | `reading/view.rs:610`（`img(image)`） |
| 阅读区底色已经是 `theme.paper()` | `reader_pane.rs:293` |
| 选区菜单 4 项：复制 / 识别公式 / 翻译 / 按选区搜概念 | `reading/view.rs:726-730` |
| `document_blocks` 有 `content` + `locator_json`，可按页取文本 | `migrations/0001_init.sql:132-141` |

## 3. 范围 / 非目标

**范围内**：`theme.rs` 令牌与契约测试、`geometry.rs` 常量、`shell/{app_bar,status_bar,navigation,tabs,mod}.rs`
的布局、`pages/*.rs` 与 `knowledge.rs` / `learning.rs` / `library.rs` / `chat.rs` 的列表与卡片样式、
`reading/view.rs` 的选区操作栏与纸面。

**非目标（本次明确不做）**：

- **不改 PDF 渲染管线**（`crates/pdf`、字符盒、分层、手势）。除非 D1 拍板要做文本重排。
- 不改数据库，无 migration。
- 不做原型 01 屏那个「纸 / 星」分段切换里的**星模式**（原型自身标注「待实现」）。
- 不改 Agent / 知识 / 学习者三层的服务接口。
- 不做浅色主题（2026-12-04 已删，本次不回来）。
- 不改语料、不改 OCR。

## 4. 差距：四处不是「换颜色」

| # | 现状 | 原型 | 性质 |
|---|---|---|---|
| G1 | 根节点一个纯色底 | 四段竖直渐变 + 地平线 + 辉光 | **需要新的绘制能力**：GPUI 里渐变要自己做（`quad` 叠层 / 自定义 `Element`），组件库的 `bg()` 只吃纯色 |
| G2 | 一个可拖侧栏（180–320）装着全部导航 | 固定 56px 图标轨 + 每页自己的 248/300 副面板 | **信息架构改动**，不是宽度调整 |
| G3 | 概念行 / 能力卡 / 任务是圆角卡片 | 上边线分组，无框 | 反过来做，**删掉**大量 `rounded` + `bg` + `border` |
| G4 | 阅读纸里是页面位图 | 阅读纸里是排版过的衬线正文 | **要么新增文本重排阅读模式，要么改原型**（见 D1） |
| G5 | 选区菜单 4 项（复制/识别公式/翻译/搜概念） | 5 项（翻译/问 Agent/引用/存为概念 + 分隔） | 行为改动：`问 Agent`、`引用`、`存为概念` 需要接现有通道 |

## 5. 计划步骤

每一步一个 commit，可单独回滚。S1 之前不动任何页面。

| 步 | 内容 | 提交 |
|---|---|---|
| S0 | 把 `prototype.html` 与 `DESIGN-SPEC.md` 复制进仓库（见 D0），让分支自解释 | `docs(design): 界面原型与设计规格入库` |
| S1 | `theme.rs` 换令牌：新增 `sky_*` 四档 / `neon` / `white`，`paper` / `sel` / `star` / `learner` 改值；`border` 拆 5 档、`text` 拆 6 档；改写四条契约测试 | `feat(desktop): 主题令牌换成夜空与单色霓虹` |
| S2 | `geometry.rs` 常量对齐（状态栏 32、圆角 14/12/10/8、轨道 56）；`prefs` 默认宽度跟着改 | `refactor(desktop): 几何常量对齐原型` |
| S3 | 窗口底换成夜空渐变 + 地平线 + 辉光（G1） | `feat(desktop): 窗口底换成夜空与地平线` |
| S4 | 导航拆成 56px 图标轨 + 页面副面板（G2） | `feat(desktop): 导航拆成图标轨与页面侧栏` |
| S5 | 顶栏 / 状态栏按原型重排（透明顶栏、无下边线；状态栏 mono 数字 + Agent 活动点） | `feat(desktop): 顶栏与状态栏按原型重排` |
| S6 | 列表去框改分隔线分组（G3）：概念条目、能力卡、任务、依据条 | `refactor(desktop): 列表改用分隔线分组` |
| S7 | 选区操作栏换成原型五项（G5） | `feat(desktop): 选区操作栏接问 Agent / 引用 / 存为概念` |
| S8 | 阅读纸（G4）——**取决于 D1** | — |
| S9 | 收尾：`docs/capabilities.md` 对应行 + 本文件补实际结果 | `docs(scope): 界面重设计 S1–S7 收尾` |

## 6. 已实算的数据（不是估计）

新调色板 vs 现有对比度门槛（`theme.rs:339`）。计算公式与测试里那份一致。

| 组合 | 实测 | 门槛 | 判定 |
|---|---|---|---|
| `#F2F5FB` / 渐变最暗 `#05070D` | 18.44 | ≥12 | 通过 |
| `#F2F5FB` / 纸 `#111827` | 16.24 | ≥12 | 通过 |
| `#6F7C92` / 纸 `#111827` | **4.20** | ≥4.5 | **不通过** |
| `#6F7C92` / 渐变最亮 `#1A122B` | **4.27** | ≥4.5 | **不通过** |
| `#6F7C92` / 侧栏 `#05070D` | 4.77 | ≥4.5 | 通过 |
| `#FFFFFF` / 霓虹 `#2EE6B8` | **1.60** | — | 不可用（原型的结论） |
| `#06140F` / 霓虹 `#2EE6B8` | 11.78 | — | 通过 |
| 纸 `#111827` L\* | 8.30 | 纸要亮于画布 | 比最亮 stop `#1A122B`(7.47) 只高 **0.83** |

**两条推论**：

1. `text_muted` 必须提亮。`#758298` 实测：纸 4.56 / 渐变亮端 4.64 / 暗端 5.18，全过（D2）。
2. 「纸比画布亮一档」在新方案里只靠 0.83 L\* 支撑，很薄。原型的观感来自「纸是实心面 + 画布被地平线打光」，
   不是数值差。落地后必须实测，不要再写一条 `paper > canvas` 的数值断言（D2 附带项）。

## 7. 决策（2026-12-08 用户已拍板）

> 用户原话：「旧门槛不要，用新的规格。其他按推荐。」下表是六个决策点的结论。

### D0 · 原型与规格入库 —— 采纳
已落：`docs/archive/2026-12-15-ui/prototype.html`、`docs/archive/2026-12-15-ui/ui-design-spec.md`（S0）。
`.workbuddy/exports/` 保留为工作副本，仓库内那份是权威。

### D1 · 阅读纸里放什么（最关键）
原型 01 屏的纸上是**排版过的衬线正文**（Noto Serif SC 17/34、公式块、`3.2 谱定理` 小节标题）。
现在阅读器画的是页面位图（`reading/view.rs:610`）。三条路：

| 方案 | 代价 | 后果 |
|---|---|---|
| (a) 新增「阅读纸」模式：按页取 `document_blocks.content` 重排 | 大。要处理公式（有没有 LaTeX？）、图、表格、分栏、跨页段落；选区与页码映射要重做 | 和产品定位最贴：正文可调字号、可重排 |
| (b) 保留位图，只把纸面/边框/阴影做成原型那样 | 小 | 01 屏只能做到「位图贴在纸上」，字仍是原书排版 |
| (c) 先 (b)，把 (a) 单开一个能力项 | 中 | 界面先统一，阅读重排另议 |

**结论：(c)**。原型 01 屏的正文排版不本次实现——先只把纸面、边框、阴影、选区操作栏做成原型，
文本重排单开一个能力项（`docs/capabilities.md` 记「不存在 + 偏移说明」）。
理由是 (a) 会连带改掉选区、证据定位、页码三套已验收的东西，绑在一个 commit 里分不清是谁弄坏的。

### D2 · 对比度门槛 —— **推翻旧门槛，按新规格**
```
text_muted 保持规格值 #6F7C92（不改 #758298）
旧阈值 12 / 4.5 全部作废
```
新测试 `palette_keeps_readable_contrast` 按新结构重写，阈值取自新规格实测值，
并把「弱文字/纸」这一档的下限从 4.5 下调到 **4.0**（实测 4.20）。
这是**已知的、用户批准的降级**：写进测试注释，不要当 bug 修。
`paper` 不再断言「亮于 canvas」——画布是渐变，纸的观感来自「实心面 vs 被打光的夜空」。

### D3 · 白色令牌 —— 采纳
`no_white_in_the_palette` 改名为 `white_is_in_the_palette_but_unusable_on_neon`：
断言 `PALETTE.white == 0xFFFFFF`、`contrast(white, neon) < 3.0`、`contrast(0x06140F, neon) >= 10.0`。

### D4 · 导航轨 —— ② 图标轨固定，副面板仍可拖
删拖动会连带删 `prefs.nav_width` 与 `geometry.rs:44` 那条「两处相等」的测试，
而拖动本身是已验收的能力。改为：56px 图标轨固定不可拖，页面副面板（248/300）用现有 `nav_width` 拖。
`NAV_WIDTH` 默认值从 206 改成 248。

### D5 · 分批 —— 两批
**第一批 S1–S6**（令牌 / 几何 / 夜空 / 导航 / 顶栏状态栏 / 列表），**第二批 S7–S9**（选区操作栏 / 收尾）。
第一批交付后先看「像不像」，再决定是否投入第二批。

## 8. 风险与回滚

| 风险 | 影响 | 处理 |
|---|---|---|
| `ui_tests.rs` 6773 行里有大量布局断言，改外壳会一片红 | 分不清真回归与断言过期 | 每个 commit 只改一处，红了先看断言是不是在描述旧形状；是就改断言并在 commit message 写明 |
| 渐变背景在 GPUI 里要自绘，性能可能掉 | 阅读滚动掉帧 | S3 单独一步，用现有 `frame_trace` 对比前后帧时间 |
| 阅读器手势（分层选区、跨页拖选）被外壳改动连带弄坏 | 已验收 A 级能力回退 | S4/S5 不碰 `reading/` 下的坐标计算；S8 前跑全量手势测试 |
| `#2EE6B8` 在低亮屏上发灰 | 地平线看不出 | 手动看；必要时提饱和到 `#3DF0C2`（需再确认） |

回滚：每个步骤独立 commit，`git revert` 单步即可。S1 的令牌改名会影响所有页面，
所以 S1 里保留旧字段名、只换值；拆档（border 5 档 / text 6 档）放到 S1 之后单独一步。

## 9. 验证命令

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-redesign-2026-12-08
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test -p ueberneon-desktop
cargo test -p ueberneon-desktop --test docs_hygiene
cargo test -p ueberneon-desktop --test capabilities_evidence
```

手动验证（第一批完成后）：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-redesign-2026-12-08
scripts/dev-desktop.sh
```

对照 `.workbuddy/exports/prototype.html`（浏览器直接打开，点导航轨切六屏）。

## 10. 落码时要留意的三件事

1. **`#EAEFF8`、`#222C40`、`#232E42`、`#5C8FD6`、`#1C2538`、`#0E1420` 这些一次性色必须先收成令牌。**
   原型里有 16 个行内色值，直接抄进 Rust 就是魔法数回归。
2. **列表去框是「删」，不是「改」。** 概念行、能力卡、任务现在都有 `rounded` + `bg` + `border`，
   要整组删掉，退出原型的样子会立刻回来。
3. **霓虹不是装饰。** 一个屏幕上超过 3 处就该怀疑自己抄多了。

## 12. 进度

| 步 | 状态 | commit | 备注 |
|---|---|---|---|
| S0 规格入库 | 完成 | `de39977` | `docs/archive/2026-12-15-ui/{prototype.html,ui-design-spec.md}` |
| S1 令牌换天空与霓虹 | 完成 | `43c176c` | 见下 |
| S2 几何常量 | 完成 | `8dbbf8b` | 状态栏 30→32、侧栏 206→248、新增 RAIL_WIDTH 56、圆角 7/9→8/14 |
| S3 夜空渐变 + 地平线 | 完成（**2026-12-08 晚才真正画出来**） | `b35ac81` + `e0440f4` + `7926f98` | 纯色 div 分支；辉光与两端淡出后补 |
| S4 导航拆图标轨 | 完成 | `cc20dea` | 56px 图标轨 + 可拖副面板；新增「对话」轨入口 |
| S5 顶栏 / 状态栏重排 | 完成 | `0204acc` | 霓虹活动点、等宽数字、顶栏主动作 |
| S6 列表去框 / 星点 | 完成 | `beed23b` | 侧栏底色去掉、概念行星点接上 |
| S6b 列表与依据条 | 完成 | `976c55a` | `list_block` 去框、来源列表改成依据条；能力卡与封面墙未做 |
| S7 选区操作栏 | 完成 | `4739e42`+`21d9ab4`+本次 | 横排胶囊；「问 Agent」试用后撤掉；「存为概念」未做 |
| S9 收尾 | 完成 | 见下 | `docs/capabilities.md` 证据列同步 |
| R1 评审整改 | 完成 | 见下 | 5 条 P1 全部处理 |

### S1 记录

- `PALETTE` 新增 `sky_low` / `sky_horizon` / `neon` / `white`，`sky` 改 `#05070D`、`canvas` 改 `#0A0E17`，
  其余按规格 §2 逐项换值；新增 `ON_NEON = 0x06140F`（压霓虹的深字）。
- `DesignTokens` 新增 `neon()` / `on_neon()` / `sky_horizon()`。
- 四条契约测试：`palettes_match_the_specified_tokens` 换值；
  `palette_keeps_readable_contrast` 按新结构重写（弱文字/纸下限 4.0）；
  `no_white_in_the_palette` → `white_is_in_the_palette_but_unusable_on_neon`。
- **偏差**：`docs/capabilities.md:138` 的证据列写着旧测试名，同一 commit 内改成新名
  （`capabilities_evidence` 会红）。
- **已知警告**：`ON_NEON`、`neon()`、`on_neon()`、`sky_horizon()` 暂未使用（S3/S5 消费），
  编译有 3 条 `dead_code` 警告，不是失败。

### S2 记录

- `STATUS_BAR` 30 → 32、`NAV_WIDTH` 206 → 248、`RADIUS_CONTROL` 7 → 8、`RADIUS_CARD` 9 → 14。
- 新增 `RAIL_WIDTH = 56`（S4 才接上，先带 `#[allow(dead_code)]`）。
- 新增 `geometry_matches_the_design_spec`：把六个数对着规格 §5 钉住。

### S3 记录

- 新增 `apps/desktop/src/app/shell/backdrop.rs`：夜空三段拼四段 + 140px 辉光 + 2px 地平线（两端 28% 淡出）。
  用 `canvas` + `window.paint_quad` 自绘——GPUI 的 `Background` 只有两个色标，四段必须拆。
- `render_shell` 根节点第一个孩子改成 `backdrop::night_sky()`（`absolute` 铺满、不参与布局）；
  `.bg(theme.background)` 保留作兜底。
- 顶栏、状态栏、导航的**不透明底去掉**，否则渐变被它们盖住看不见。页面主体仍保留自己的底色，S6 再处理。
- **偏差**：状态栏原本用 `rgba(5,8,15,.85)` 的近黑覆盖，现在先不给色，等 S5 定。
- **已知警告**：`white` / `ON_NEON` / `on_neon()` 仍未被生产代码读取（S5/S7 接「交给 Agent」按钮），
  带 `#[allow(dead_code)]` + 注释。

### S4 记录

- 新增 `navigation::rail()`：56px、`RAIL_WIDTH` 宽、不可拖，四个空间图标 + 底部设置。
  选中 = 填 `selection_fill` + 1px `accent` 描边；学习者页用暖光（`learner` 12% 面 + `learner` 边）。
  图标用字符（▤ ◇ ◎ ◐）不用图标字体，理由同 `app_bar::shell_icon_button`；条目标签挂在悬停提示上。
- `navigation()` 变回**副面板**：只剩工作区名、新建对话、会话列表、材料分组树；
  原来那列文字导航（`nav_tree` / `NavItem`）删掉，元素 id 前缀从 `nav-*` 变成 `rail-*`。
- `render_shell`：`h_flex { rail, v_flex(flex_1, min_w 0) { h_resizable { panel, main } } }`。
  中间那层能收窄的容器是必须的——不加，可拖面板按内容撑，会被 56px 轨道顶出窗口
  （实测 `⋯` 菜单按钮跑到 x=1948，窗口宽 1920，`the_tab_menu_button_stays_inside_the_window` 抓到）。
- **偏差（要记住）**：
  1. **会话列表仍常驻副面板**。原型把它放在「对话」页自己的 248 列里；`chat.rs::chat_view`
     目前没有会话列，搬过去要动 1797 行的对话页，单独一步。
  2. **材料分组树仍在副面板**，跟原型 03 屏（材料库无左栏、树在书架区）不同，S6 再议。
  3. 新增「对话」轨入口：原来对话只能从会话列表点进去，拆轨后不给图标就够不着。
- 删除 `NavItem` 的旧测试，新增 `rail_lists_each_space_once`、`learner_is_the_only_warm_space`。

### S5 记录

- 状态栏的 `●` 从**常亮绿点**改成**霓虹活动点**：6px，有后台任务时 `neon`，空闲时 `text_muted`。
  旧那个点不表示任何事，正好违反「霓虹只出现在正在发生的动作上」。
- 状态栏数字改等宽（`MONO_FONT`），位数变化不再让整行左右跳。
- 顶栏「导入材料」升成主操作（`primary`）。
- 新增 `theme::MONO_FONT = "Menlo"`。
- **偏差（要记住）**：
  1. 规格写 JetBrains Mono / Noto Serif SC，**仓库没有打包字体**。等宽先回落 `Menlo`，
     阅读仍用 `Songti SC`（`theme.rs:292`）。字体资源落地后一处改回，别在页面里硬写字体名。
  2. 原型顶栏中部是面包屑（书名 / 章节）。当前是页签条承担这件事，顶栏不加第二份——加了会重复。
  3. 原型的状态栏是 `rgba(5,8,15,.85)` 近黑覆盖，现在是全透明。等整窗配色稳定后再定。

### S6 记录（部分完成）

**做了**：
- 页面侧栏的**不透明底去掉**（`knowledge.rs` ×3、`pages/materials.rs` ×2、`pages/learning.rs` ×2）：
  夜间渐变现在能整窗透上来，不再是"几块深灰板拼起来"。
- 新增 `theme::star_dot(evidence)` / `star_size(evidence)`：三档 4 / 7 / 10px，
  0 依据画**空心**（空槽，不是没画）。概念列表每行前面接上了星点。
  测试 `star_dots_have_three_sizes_and_an_empty_slot`。

**后续补做（S8 那一步做完的）**：
- **列表去框**：`list_block`（前置知识 / 前置链 / 衍生概念 / 学习证据共用）原来每条是
  填色圆角行，改成上边线分组。几条并排时才读成「同一个列表里的几条」，不是一排按钮。
- **依据条**：右栏「来源（已接受的前置关系）」改成依据条形状——上边线分组、
  左 150px 放书名 + `p.N`（等宽）、右 28×28 跳转按钮。不再是填色圆角行。
- **任务行本来就没有卡片框**（`pages/learning.rs::task_row` 只有 `py_1 gap_2`），不用改。

**仍未做（留在原地，别以为已经做过）**：
1. **能力卡四列**（原型 04 屏）——当前产品里"能力"是**每个概念**的五项自评（`learner_view`），
   不是四个学科域。要画成四张卡是**新功能**，不是视觉重构，不在本次范围。
2. **材料库封面墙 5 列 / 继续阅读条**——`pages/materials.rs` 是列表不是封面墙，
   换成封面墙要动封面生成与卡片宽度（`LIBRARY_CARD_W`），另开一步。
3. 依据条里**没有引文**：现在的数据只到「哪本书、第几页」，没有摘出那一段原文。
   要填中间那列，得让知识层的证据带上原文片段。

### S7 记录（部分完成）

**做了**：
- 选区常驻条从"整条通栏"改成**一条横排胶囊**（`self_start` + padding 5 + 圆角 12 +
  `overlay_fill` 底 + 1px 描边 + 投影），不再压住正文、不再把版式往下顶。
- 新增令牌 `overlay_fill = #1C2538`（浮层容器的底），进 `palettes_match_the_specified_tokens`。
- 条目：复制 / 翻译 / 查知识 /（公式时）识别公式 — 分隔线 — **引用**（星光色文字）+ ×。
- **「问 Agent」做了又撤了**：它需要新增 `ReaderEvent::Ask` + 宿主填输入框，
  实现完用户试用后判定不需要（2026-12-08：「问agent 不需要，去了」），
  连同 `ReaderEvent::Ask`、`chat::question_from_selection` 与三条测试一起删掉。
  右键菜单里也没有留。

**未做**：
1. **「存为概念」**——从选区起草一条概念要接知识层的 `CreateConcept`（写到「修改中」），
   是行为不是样式，单独一步。
2. 原型里操作栏**浮在选区下方**；现在是停在正文上方的同一位置（`start` 对齐）。
   真正跟着选区走要拿选区矩形算位置，跟 `selection_menu` 那套夹取逻辑合并，另开一步。

### S9 记录（收尾）

- `docs/capabilities.md` 的「界面颜色与几何只有一个来源（令牌层）」证据列补上
  `docs/archive/2026-12-15-ui/ui-design-spec.md`、`shell/backdrop.rs` 与四条新测试；
  状态仍写 **半通**——A1/A4/A5/A7/A8 是肉眼判断，只有用户能签字。
- 全量验证：`cargo test -p ueberneon-desktop` 282 项通过（含 `capabilities_evidence`、
  `docs_hygiene`），`cargo check -p ueberneon-desktop` 零警告。

### 第二批之后仍旧没做的（需要你决定要不要开）

| 项 | 为什么没做 |
|---|---|
| 「存为概念」进选区操作栏 | 要接知识层 `CreateConcept`（落到「修改中」），是行为不是样式 |
| 操作栏浮到选区下方 | 要拿选区矩形算位置，跟 `selection_menu` 的夹取逻辑合并 |
| 能力卡四列（原型 04 屏） | 现有产品的"能力"是每个概念的五项自评，四学科域是新功能 |
| 材料库封面墙 + 继续阅读条 | 要动封面生成与卡片宽度 |
| 依据条中间的引文 | 证据数据只到「哪本书、第几页」，没有摘出原句 |
| 星点进阅读器右栏「这一页的星」 | 右栏还没有「这一页」的概念聚合 |
| 「纸 / 星」阅读模式切换 | 原型自己标注「待实现」 |

### S7b 修正（用户看到"一排方块"）

用户 2026-12-08 跑起来看到的是方块、没有胶囊。两个原因叠在一起：

1. **条目用了 `Button`**：组件库的按钮自带底色/描边，「引用」还用了 `.primary()` 填充，
   一排下来就是"一串按钮"。已改成纯文字 `div`（`bar_item`），只在悬停时浮一层底色；
   「引用」改成星光色文字 + 半粗，跟原型 §6.4 的强调项一致。
2. **容器被父级 `v_flex` 拉满**：`selection_bar` 的父容器是
   `v_flex().w_full().max_w(680.)`，默认 `align-items: stretch`，于是圆角看不出来。
   加 `.self_start()` 之后宽度从 680 收到 463。

测试 `the_selection_bar_is_a_pill_not_a_full_width_block` 钉住了第 2 条
（去掉 `self_start` → 680，立刻红）。**第 1 条它抓不到**——把条目换回 `Button::small()`
宽度只从 463 变 469，照样绿；按钮的底色是画出来的，`debug_bounds` 看不见。
那一半只有人眼能判，所以这一项目的状态保持「半通」。

### S7c 用户试用后的三处修正（2026-12-08）

| 用户说 | 原因 | 改法 |
|---|---|---|
| 「每个模块都能看到对话列表」 | 副面板把会话列表当全局收件箱，任何页面都画 | 会话列表与「新建对话」只在 `WorkspacePage::Chat`；副面板也只在有内容的空间（材料库 / 对话）出现，其余页面不占那一列 |
| 「所有页签都关闭的时候，应该有个默认页面」 | `close_tab_at` 关掉最后一个就不留东西，`page_content` 继续画上一个页签的 `self.page` | `page_content` 在没有页签时给**默认页 = 知识空间**；不自动补页签（否则"关掉最后一个"看起来关不掉） |
| 「｜是黑色看不到」 | 分隔线用 `border` `#1A2334`，压在 `overlay_fill` `#1C2538` 上几乎同色 | 新增 `DesignTokens::border_strong()`（`b5` `#33415F`），分隔线与胶囊外框都改用它 |

两条测试，都反验过会红：
- `closing_the_last_tab_leaves_a_default_page` —— 去掉 `tabs.is_empty()` 分支 → 红。
- `the_session_list_only_shows_on_the_chat_page` —— 把 `when(page == Chat)` 改成 `when(true)` → 红。

### 与原型逐项对照（2026-12-08，实测）

**截图对比这条路走不通**：沙箱里 `screencapture` 报 `could not create image from display`
（没有录屏权限），`osascript` 报 `不允许辅助访问`（没有辅助功能权限），
`VisualTestAppContext::capture_screenshot` 需要主线程上的 `MacPlatform`，而 `cargo test`
跑在工作线程。所以改用两条替代：**用无头 Chrome 渲染原型**（可行，`/tmp/proto.png`）
+ **在测试里量真实布局**（`debug_bounds`）。

实测（1920×1080 视口）：

| 元素 | 实测 | 规格 | 判定 |
|---|---|---|---|
| 顶栏 | 1920 × 44 | 44 | 对得上 |
| 导航轨 | 56 × 1004 | 56 | 对得上 |
| 状态栏 | 1920 × 32 | 32 | 对得上 |
| 侧栏副面板 | 247 | 248 | 对得上（差 1px 来自边框） |
| 页签条 | 1616 × 34 | **规格里没有页签条** | 我们的额外结构 |

已知差距（按视觉影响排序，都还没做）：

1. **阅读纸不是一张卡片**（最大的一条）。原型是 700 宽、圆角 16、1px 边框、带投影的面；
   我们是 PDF 位图平铺在纸色上。这是 D1 里明确延后的那条：位图没有"纸"的形状。
2. **导航图标是字符**（▤ ◇ ◎ ◐），原型是 1.5px 线宽的 SVG。仓库没有图标资源，
   要用真图标得先有 `AssetSource` + SVG 文件。
3. **顶栏没有面包屑**。原型中间是「书名 / 章节」，我们这里是空的（页签条代替了它）。
4. **阅读正文不是排版过的衬线字**，是位图 —— 同 1。

本轮顺手补的：页签条改成透明（不再是一块深色板）；状态栏在读材料时显示
`页码 / 总页数 + 霓虹进度条 + 百分比`（原型 §6.10 左边那一组）。

### 截图对比（2026-12-08 晚）

**能截图了。** 之前 `screencapture`/`osascript` 都被 TCC 挡住，现在权限已开：

- `screencapture -x -o -l<windowid>` 可以单独截某个窗口（比截全屏干净）。
- 窗口 id 用一小段 Swift 脚本取：`CGWindowListCopyWindowInfo`，不要依赖 `osascript`（辅助功能权限不一定有）。
- 从终端直接跑二进制时，窗口只有 **107×133**；所以 `main.rs` 现在显式给 `window_bounds` = 1440×900。

**对着截图看出来的真问题**（不是设计差距，是 bug）：

1. **夜空渐变与地平线一直没画出来。** 画面上是一块平底色。
   实测结论：**绝对定位的子元素不参与绘制**（同一个位置换成 in-flow 的 60px 纯色 div 立刻可见），
   而 `night_sky()` / `horizon()` 都是 `absolute` + `canvas`。这条没修完。
2. 系统标题栏原来是浅色的一条，压在夜空上。已改成 `appears_transparent: true`
   （截图里那条白横条没了，三个红绿灯浮在左上，顶栏左侧让出 72px）。
3. `horizon()` 原来贴死窗口最底 2px，而 `base::Root` 的圆角边框会盖住最底几像素 ——
   已把它抬高 4px（但受第 1 条影响，仍然看不到）。

### S3b 夜空的真正修法（2026-12-08 晚，靠截图定位）

**症状**：从 S3 起，夜空渐变与霓虹地平线一次都没出现在屏幕上，编译、测试全绿。

**四次探针实验**（同一个位置、同一份代码骨架，只换形状）：

| 形状 | 真窗口里画出来了吗 |
|---|---|
| `div().absolute().size_full().bg(纯色)` | ✅ 画 |
| `canvas(...).absolute().size(<固定像素>)` | ✅ 画（`linear_gradient` 也正常） |
| `canvas(...)` 套在 `.absolute().size_full()` 里 | ❌ 不画 |
| `canvas(...).absolute().size_full()` | ❌ 不画 |
| `.absolute()` + `top/left/right/bottom` 四边钉住 | ❌ 不画 |
| in-flow 的 `div().h(px(2.)).bg(...)` | ✅ 画 |

**结论**：`canvas` 只有在**绝对像素尺寸**下才画得出；相对尺寸（`size_full` / 四边钉住）
会让它的 paint 闭包里 `bounds` 算出 0 —— 元素有 bounds、布局正常、`debug_bounds`
也量得到，就是不出像素。

**改法**：
- 夜空：不再用 canvas，改成 `v_flex` 里 24 条 `flex_1` 的纯色 div，颜色按四段色标插值。
  深色渐变上看不出分层，而且完全不依赖任何尺寸数字。
- 地平线：改成 **in-flow** 的 2px 纯色条，插在状态栏上面。
- 辉光（140px 渐隐）暂时撤掉：它只能靠绝对定位叠在内容上，而绝对定位这条路现在不通。
  记在这里，等 `canvas` 在相对尺寸下的问题有解再补。

### 视觉 lint（不用截图也能挡住这两类）

截图成本高（起窗口 + 人看），所以把这次踩到的两个形状写成**源码 lint**，
放在 `apps/desktop/src/app/visual_lints.rs`，`cargo test` 就会跑：

| 规则 | 挡住的形状 | 事故 |
|---|---|---|
| `canvas` 不得与 `absolute` 同用 | 绝对定位下 `canvas` 的 bounds 算成 0，不报错、不出像素 | S3 起夜空与地平线一次都没画出来 |
| 页面根节点不得铺 `theme.background` | 先画的背景层被后面的不透明底盖住 | 夜空被页面整块盖住 |

实现要点（都是踩过的）：

- **先去掉行注释再扫**。模块文档里正在讲"这个形状是错的"，不去注释就自己把自己判红。
- 浮层卡片**必须**有不透明底（下拉框要挡住正文），所以给一个显式豁免：
  在那一行末尾写 `// visual-lint: allow` 并说明理由。现在有 1 处
  （`pages/settings.rs:1002` 的模型下拉卡片）。
- 每条规则都有**bug 形状的用例**（喂一段坏代码必须报），再对真实源码跑一遍——
  这样 lint 自己失效时也会红。反向验过：把
  `canvas(...).absolute().size_full()` 加回 `shell/backdrop.rs`，
  `no_canvas_is_absolutely_positioned` 立刻红并指出偏移。

**lint 挡不住的**：颜色太暗看不见、静默被某个不透明容器盖住、间距不对。
这三类只有出图能判断。所以规则是：**lint 做常规防线，截图留给"这次改的就是观感"的时候。**

### R1 评审整改（2026-12-08 晚，`/skill:code-review` 之后）

Standards 7 条、Spec 7 条（5 条 P1）。逐条处理：

| 评审意见 | 处理 |
|---|---|
| A1 只有实色线、没有辉光，S3 却标「完成」 | 补上 140px 辉光与两端淡出（`7926f98`），S3 记录改成「晚才真正画出来」 |
| A2 缺 5 档边 / 6 档文字 | 调色板补齐 `border_subtle` / `border_soft` / `border_hover`、`text_body` / `text_faint` / `text_disabled`，另加 `learner_soft` / `danger_soft`（`7926f98`） |
| A6 证法 `paper_is_its_own_token` 不存在 | 真的写了这条测试 |
| 弱文字对 `sky_horizon` 的下限被偷偷降到 4.0 | 删掉那条断言：地平线只有 4px、文字不落在上面，不该拿它当门槛；只保留「纸 4.0（已批准）」与「夜空 4.5」 |
| 页面根节点盖住背景层 | `visual_lints` 守住（`7147198`） |
| `canvas` + `absolute` 不绘制 | 同样由 `visual_lints` 守住 |
| D1 要求 `capabilities.md` 记「文本重排不存在」 | 已加行（材料尺度，`不存在` + 偏移说明） |
| 规格 §6.3「交给 Agent」按钮未实现 | 进未做清单；`ON_NEON` 改成只有测试可见的常量，不再假装有消费方 |
| 选区条与右键菜单重复实现 | 收成 `selection_actions()` 一份清单（`511f106`） |
| 尺寸散落 / 依据条 150 与 b1 | 收进 `geometry.rs`；依据条改 200 + `b5`（`e7c7088`） |
| 「霓虹五处」漏了标志 | `theme.rs` 头注与规格 §8 补上「标志本身」 |
| 轨序与规格 §6.2 不一致 | 规格里写明落码偏离（本产品没有独立「阅读」空间，多了「对话」入口） |
