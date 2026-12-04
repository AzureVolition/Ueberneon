# 界面设计系统:星光蓝、深色单主题、几何契约

- 分支:`agent/ui-design-system`
- 日期:2026-12-04
- 状态:**计划,待用户确认**(确认后才改代码)

## 0. 一句话

把整套界面收成一套可验收的规则:**一个蓝定数据、尺寸定多少、填充和环定选中**;
亮度不再表示"我选了谁",白色从调色板里彻底消失,**浅色主题删掉**。

## 1. 目标与验收标准

| 验收项 | 判定 | 证法 |
|---|---|---|
| 单主题 | `theme.rs` 里只有一份 `PALETTE`;`apply(cx)` 不再接受深浅参数;设置页没有主题开关 | `rg "LIGHT\|is_dark\|theme-light" apps/desktop` 无输出 |
| 调色板只有一个"星光蓝" | 不存在既当选中又当品牌的 `accent` 字段 | `palettes_match_the_specified_tokens` 断言值同步改 |
| 选中不靠亮度 | 选中项的视觉差是"整块被填住"+「2px 环」 | 走查 + 无 `selected_color` 之类新字段 |
| 依据多少靠尺寸 | 星图节点半径 3 / 4.5 / 6px;≥4 处用 `starlight_strong` | `star_radius(n)` 单测 |
| 白色不入调色板 | 不存在 `0xFFFFFF` 的量值 | `palettes_match_the_specified_tokens` 加断言 |
| 几何契约固定 | 顶栏 44 / 侧栏 206 / 状态栏 30;圆角 14 / 9 / 7 | 常量集中一处 + 常量测试 |
| 阅读纸独立 | 阅读窗口底色有自己的令牌 `paper`,不借用画布色 | 令牌存在 + 走查 |
| 星层边界 | 阅读纸内 0 颗星;星层只存在于深色画布 | `star_opacity()` 单测 |
| 无裸色 | `apps/desktop` 内除 `theme.rs` 外无 `rgb(` / `rgba(` 字面色 | `rg` 无输出(现有 5 处清零) |

## 2. 范围 / 非目标

**范围内**:

- `apps/desktop/src/app/theme.rs` —— 调色板、投影、圆角、星层令牌、删浅色。
- `apps/desktop/src/app/prefs.rs` —— 删 `dark` 字段(`:42`)。
- `apps/desktop/src/app/pages/settings.rs` —— 删主题开关(`:22-52`)。
- `apps/desktop/src/main.rs` —— `apply(cx, prefs.dark)`(`:66`)改成 `apply(cx)`。
- `apps/desktop/src/app/mod.rs` —— 两处 `p.dark = is_dark()`(`:2117`、`:2135`)删掉。
- 五处裸色:`pages/overview.rs:383`、`pages/settings.rs:993`、`:1129`、
  `shell/command_palette.rs:229`、`shell/import_dialog.rs:161`。
- 新增 `apps/desktop/src/app/geometry.rs` —— 几何常量。
- `docs/capabilities.md` —— 新增一行(见 §5.5)。

**非目标**(明确不做):

- 不改任何页面布局结构、不改导航分组、不改交互流程。只动"颜色与尺寸从哪来"。
- 不画星图、不画星点。§5.4 只把令牌与判定函数定下来,绘制是后续独立的票。
- 不改阅读窗口的手势、选区、渲染链路(`docs/changes/2026-12-03-reader-text-layers.md` 不动)。
- 不做 `DESIGN.md` 之类的文档树,规格就在本文件与 `theme.rs` 注释里。
- 不动数据库,无 migration。

## 3. 现状(每条都用 `rg` 核过,行号为 `fc981e2`)

### 3.1 一个字段什么都要干

1. 调色板是 15 字段扁平结构:`theme.rs:20`(`struct Palette`),浅色 `:38`、深色 `:56`。
   `accent` 同时当品牌、选中、主按钮、进度条、开关、链接。
2. 同一个 `accent` 投影到十几处:`theme.rs:174`(`list_active`)、`:175`(`list_active_border`)、
   `:188`(`progress_bar`)、`:189`(`switch`)、`:207`(`button_primary`)。
   **"选中"没有独立通道。**
3. 选区是 `accent` 的 28% 透明:`theme.rs:132`。
4. 浅色深色是一等公民:`palette(dark)` `:74`、`color_theme(dark, base)` `:110`、
   `apply(cx, dark)` `:236`、`is_dark` `:257`、`toggle` `:262`。
5. 偏好里存着 `dark: bool`(默认 `false`):`prefs.rs:42`、`:74`。
6. 设置页有一对主题按钮:`settings.rs:22`(`is_dark`)、`:26-52`(两个 `Button`);
   启动时应用:`main.rs:66`;保存时写回:`mod.rs:2117`、`:2135`。
7. 组件主题只有两档圆角:`gpui-component-0.9.1/src/theme/mod.rs:189`(`radius`)、
   `:191`(`radius_lg`),当前 `px(6.)` / `px(8.)`(`theme.rs:250-251`),`shadow` 关掉(`:252`)。
8. 两条契约测试:`theme.rs:276`(`palettes_match_the_specified_tokens`)、
   `:287`(`every_token_is_projected_onto_the_component_theme`);
   另有第三条 `selection_highlight_stays_translucent`（`:308`），对深浅各跑一次（`:309-318`）。
9. 额外语义令牌通过 trait 暴露:`theme.rs:80`(`DesignTokens`)、`:91`(实现)。

### 3.2 五处裸色

- `pages/overview.rs:383`:`text_color(gpui::rgb(0x74766F))` —— 旧世界的次要文字色。
- `pages/settings.rs:993`、`:1129`:`rgba(0x00000066)` / `(0x00000055)` —— 遮罩。
- `shell/command_palette.rs:229`、`shell/import_dialog.rs:161`:`rgba(0x00000066)` —— 遮罩。

### 3.3 阅读窗口与主窗口共用同一套令牌

`theme.rs` 是全局唯一来源(`theme.rs:1`)。现状**没有**"阅读纸"这个令牌;
ADR `docs/decisions/0007-reading-window.md` 把两个窗口在结构上分开了,颜色上还没分。

## 4. 计划步骤(每步一个 commit)

| # | 步骤 | 文件 | 提交信息 |
|---|---|---|---|
| 1 | 写本文件 | 本文 | `docs(desktop): 界面设计系统规格` |
| 2 | 删浅色:去 `LIGHT`、去 `palette(dark)`、`apply(cx)` 单参数、去 `is_dark` / `toggle` | `theme.rs` | `refactor(desktop): 删掉浅色主题` |
| 3 | 连带删:设置页开关、顶栏按钮、命令面板 `ToggleTheme`、偏好字段、启动与保存两处 | `settings.rs` `app_bar.rs` `command_palette.rs` `prefs.rs` `main.rs` `mod.rs` | **与步骤 2 合并**：`theme::toggle` 一删就同时打断设置页、顶栏、命令面板三处，分两步必有一歩编译不过 |
| 4 | 调色板换血:`accent` 拆成 `starlight` / `selection_fill` / `learner` | `theme.rs` | `refactor(desktop): 调色板按语义拆分` |
| 5 | 投影跟着改:`list_active` 用 `selection_fill`,`progress_bar` / `switch` / `button_primary` 用 `starlight` | `theme.rs` | `refactor(desktop): 选中与数据分通道` |
| 6 | 几何:新 `geometry.rs` + 三档圆角(`radius` 7 / `radius_lg` 9 / `radius_window` 14) | `theme.rs` `geometry.rs` | `feat(desktop): 几何契约` |
| 7 | 五处裸色改令牌 | 上述 4 个文件 | `fix(desktop): 五处裸色改回令牌` |
| 8 | 测试:两条契约断言同步、`star_radius` / `star_opacity`、圆角常量 | `theme.rs` | `test(desktop): 设计系统契约测试` |
| 9 | 文档:`docs/capabilities.md` 新增一行 | 文档 | `docs: 设计系统落地` |

> `AGENTS.md` 里“让用户读文档时：直接给路径”那条已经单独提交（`docs(process)`），
> 它是流程规则,不属于本次设计系统。

## 5. 设计规格(用户已逐条确认)

### 5.0 什么是"令牌"

一个**语义名字**指向一个具体数值。界面代码只说 `theme.selection_fill`,不写 `#3C4654`。
好处是三件:换色只改一处;审查时问的是"这个颜色担任什么职务"而不是"这个十六进制好不好看";
同一个名字在两个地方必然同值,不会一个偏一点一个偏两点。

本次的令牌集合 = `theme.rs` 里 `PALETTE` 的字段 + `DesignTokens` 额外暴露的三个 + `geometry.rs` 里的尺寸常量。

### 5.1 调色板(只有一份,深色)

| 令牌 | 值 | 干什么 |
|---|---|---|
| `canvas` | `#0A0E12` | 窗口底 |
| `surface` | `#111822` | 侧栏、状态栏 |
| `raised` | `#19212C` | 卡片、浮层 |
| `sky` | `#070A11` | 顶栏(比画布更暗:上方是夜空) |
| `paper` | `#15181D` | **阅读纸**,独立令牌 |
| `border` | `#232C38` | 分割线 |
| `border_strong` | `#33404E` | 需要勾轮廓时的边 |
| `text_primary` | `#E7EBF0` | 正文 |
| `text_secondary` | `#A1AAB8` | 次要 |
| `text_muted` | `#7E8897` | 最弱一级 |
| `reading_text` | `#D8DCE2` | 阅读纸上的字 |
| `starlight` | `#7FB0E8` | **数据**:概念、关系线、进度 |
| `starlight_strong` | `#5C9CFF` | 依据 ≥4 时的浓度(只给 6px 那一档) |
| `selection_fill` | `#3C4654`(霁蓝) | 选中项的底 |
| `learner` | `#E9B268` | 学习者侧:标记、分数、证据 |
| `success` | `#57B98A` | 状态 |
| `warning` | `#D9A441` | 状态 |
| `danger` | `#E8615F` | 状态 |

对比度(脚本实算):`text/canvas` 16.17、`starlight/canvas` 8.56、`starlight_strong/canvas` 7.06、
`text on selection_fill` 7.99、`reading_text/paper` 12.93、`text_secondary/surface` 7.61。
**没有 `#FFFFFF`。**

**三条硬规则**:

1. **亮度不表示选择。** 选中 = `selection_fill` 铺满 + 2px 环;焦点环 2px + 2px offset。
2. **白色不做点。** 调色板里不存在白色量值。
3. **链接不用蓝。** 蓝被 `starlight` 占了,正文链接一律下划线 + `text_primary`。

### 5.2 几何

| 区域 | 值 | 落地方式 |
|---|---|---|
| 顶栏 | 44 | `geometry.rs` 常量 |
| 侧栏 | 206 | `geometry.rs` 常量 |
| 状态栏 | 30 | `geometry.rs` 常量 |
| 圆角 窗口 | 14 | `DesignTokens::radius_window`(组件主题没有位置) |
| 圆角 卡片/行 | 9 | 投到 `theme.radius_lg` |
| 圆角 控件 | 7 | 投到 `theme.radius` |

间距仍用 GPUI 的 2/4/8/12/16/24/32,不新增刻度。

### 5.3 星层

| 位置 | 星 | 判定 |
|---|---|---|
| 阅读纸 | 0 | 永远 0 |
| 外壳空白 | 极稀,1px,约每 1 万 px² 一颗 | `star_opacity()` |
| 章节进度 | 读过的实心、未读空心 | 形状,不是亮度 |
| 星图节点 | 半径按依据数:3 / 4.5 / 6px;≥4 用 `starlight_strong` | `star_radius(n)` |

### 5.4 这一轮被推翻的做法(记下来,避免回头再走一遍)

- 材料库浅色、阅读深色 → 一个应用两种深浅,不一致。
- 浅色主题整体 → 用户不要(2026-12-04 定)。
- 青 `#4FE3D3` 当选中 → 和青当知识色冲突,被判"不好"。
- 靛蓝 `#8FA8FF` → "霓虹的蓝",不是星星的蓝。
- 星光 `#C8D6F2` 四级亮度 → "这个是白"。
- 白 / 最亮当选中 → 不成立,选中改用填充与环。
- 霁蓝当最亮一级 → 亮度尺度倒过来(夜里 2.0:1,比暗星还暗);霁蓝改做"面"。
- "待审批"当界面状态 → 界面不出现待审;星图只画已接受关系(`AGENTS.md` §2.6)。
  **审批机制不动**(§2.1 红线)。

### 5.5 capabilities.md 新增行

按"某项能力落地"记一行,证据列写反引号符号(由 `capabilities_evidence` 机械校验):

| 列 | 内容 |
|---|---|
| 工程条目 | 界面颜色与几何只有一个来源(令牌层) |
| 状态 | `半通`(agent 只能标到这;`可用` 要用户亲手看过) |
| 偏移 | 空 |
| 证据 | `apps/desktop/src/app/theme.rs::DesignTokens`、`apps/desktop/src/app/geometry.rs`、`palettes_match_the_specified_tokens`、`every_token_is_projected_onto_the_component_theme` |
| 亲手验证 | 留空,等用户跑一次填 |

## 6. 风险与回滚

| 风险 | 处理 |
|---|---|
| 删浅色后旧 `ui.json` 里还有 `"dark": true/false` | `UiPrefs` 的 `#[serde(default)]` 在 `prefs.rs:39`，未开 `deny_unknown_fields`（`struct` 在 `:40`），未知字段自动忽略；下次保存即消失。,未知字段自动忽略;下次保存即消失。**不写迁移。** |
| 有人习惯浅色 | 这是明确的产品决定,写进 §5.4;要回来得重新开票 |
| 换整张调色板牵动所有页面观感 | 只换值不换结构,页面代码不动;单 commit `revert` 即回旧观感 |
| `radius_lg` 8 → 9 改变所有卡片 | 1px 级变化;回退只 revert 步骤 6 |
| `selection_fill` 实色块偏重 | 若过重,降到 `#3C4654` 的 60% 或改 1px 边,不动结构 |
| 遮罩五处改令牌可能改到透明度 | 用 `theme.overlay` 的 alpha 版,保持 0x66 / 0x55 |
| 星层没人用 | 只落令牌与判定函数,不画;要删零成本 |

## 7. 验证命令

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-design-system

cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
cargo test  -p ueberneon-desktop --test docs_hygiene
cargo test  -p ueberneon-desktop --test capabilities_evidence
cargo check --workspace

# 浅色彻底消失(期望:无输出)
rg -n "LIGHT|is_dark\(|theme-light|apply\(cx, " apps/desktop/src

# 裸色清零(期望:无输出)
rg -n "gpui::rgb\(|gpui::rgba\(" apps/desktop/src --type rust -g '!theme.rs'
```

人工验收(只有用户能做,填进 `docs/capabilities.md` 的"亲手验证"):

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/ui-design-system && scripts/dev-desktop.sh
```

看三处:①材料库选中一块是"被填住"而不是"更亮";②顶栏比面板暗;③设置页没有主题开关。

## 8. 已拍板 / 仍待确认

已拍板(2026-12-04):

1. 不要浅色,只留深色。
2. `starlight_strong`(`#5C9CFF`)要。
3. `docs/capabilities.md` 新增一行。

仍待确认:

- 无。§6 里两条"若过重/若不够"是落地时的调整余地,不需要事先拍板。

## 9. 进度与偏差(实现后回写)

### 9.1 commit 列表

| commit | 内容 |
|---|---|
| `bfb247d` | 本文件(计划) |
| `d214816` | `AGENTS.md`:让用户读文档时直接给路径 |
| `94524dc` | `refactor(desktop): 删掉浅色主题` —— 计划步骤 2+3 合并 |
| `0dd852c` | `refactor(desktop): 调色板按语义拆开` —— 步骤 4+5 |
| `3aeaf00` | `feat(desktop): 几何契约收进一处` —— 步骤 6 |
| `898e96a` | `fix(desktop): 五处裸色改回令牌` —— 步骤 7 |

### 9.2 偏离计划的九处

1. **步骤 2 与 3 合成一个 commit。** `theme::toggle` 一删，设置页、顶栏、命令面板三处同时编译不过。
   分开必有一歩 HEAD 不可编译；「HEAD 必须可编译」优先于「一步一个 commit」。
2. **计划漏了两个主题入口。** 除设置页外，顶栏还有一个切换按钮（`shell/app_bar.rs:112-125`）、
   命令面板还有 `PaletteCmd::ToggleTheme`（四处引用）。已一并删除 —— 计划里只写了"设置页"。
3. **`reading_text` 令牌没落地。** PDF 正文是位图，字不在控件里，这个令牌零消费者；
   先有消费者再有令牌，不留死代码。
4. **第三档圆角（窗口 14）没落地。** GPUI 的窗口边框由系统绘制，组件主题也只有
   `radius` / `radius_lg` 两个字段。落地的是 7 / 9 两档。
5. **`star_radius` / `star_opacity` 没落地。** 星图与星层还没开始画，判定函数零消费者。
   留给星图那张票一起做。
6. **新增 `scrim(opacity)` 令牌**（计划外）。三处遮罩要"同一个黑、不同的不透明度"，
   颜色归令牌、不透明度留在调用处。
7. **侧栏宽度 232 → 206 只改默认值。** 老用户 `ui.json` 里存着 232，仍按 232 走 ——
   宽度是用户拖出来的偏好，不替他改。
8. **顶栏 46 → 44、状态栏 28 → 30** —— 计划里写了契约值，落地时才动到这两个数。
9. **琥珀（`learner`）只落地两处**：能力分数按钮、学习证据类型按钮。
   其余学习者相关位置仍是中性色，见 9.3。

### 9.3 已知缺口（写在这里，不写进 `AGENTS.md`）

用户 2026-12-04 明确：**知识侧还没实现，相关的以后再说。** 下面三格全部挂起，
不排进本票，也不开新票，等知识侧开工时一起做：

- **星图、星层、章节星点**：`starlight` 现在只用在主按钮、进度条、开关、焦点环上；
  概念星与关系线没有承载物。`starlight_strong`（依据 >= 4 的更浓一档）同理。
- **「待审」状态从界面移除**：星图不存在，无从移除；现行「关系审核」页与审批流程
  原样保留（`AGENTS.md` §2.1 / §2.6 未动）。
- **知识侧的环形选中**：令牌已就位，但知识页还用不到 2px 环。

本票内仍算缺口的一条：

- 学习者侧的颜色只覆盖两个按钮；五项能力的展示、学习证据列表仍是中性色。

### 9.4 验证结果

- `cargo check -p ueberneon-desktop`：通过，零 warning。
- `cargo test -p ueberneon-desktop`：266 passed / 0 failed / 2 ignored（单测），
  集成测试 16 passed（`capabilities_evidence`、`docs_hygiene`、`phase1_acceptance`、
  `phase3_import`、`verify_flow` 等）。
- `rg 'gpui::rgb\(|gpui::rgba\(' apps/desktop/src -g '!theme.rs'`：零命中。
- `rg 'LIGHT|is_dark\(|theme-light' apps/desktop/src`：零命中。
- **视觉验收未做**：那只能由用户跑一次并写进 `docs/capabilities.md` 的「亲手验证」。
