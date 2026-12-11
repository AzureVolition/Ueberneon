# 2026-12-10 · 左栏分组树：分组可选、在选中的分组下新建

- 分支：`agent/knowledge-group-tree`
- 状态：**待确认**（用户 2026-12-10 手动试用后提的三点）
- 建议合并在 `agent/editor-swp-draft` 之后（两票都碰 `apps/desktop/src/app/knowledge.rs`）

## 0. 一句话

左栏现在是**一张平铺的表**：分组只是几行灰色标题（点不动），「＋ 新建分组」吊在
整个列表最底下，新建概念靠对话框里手填路径。用户要的是**一棵树**：分组能被选中，
选中之后「＋」就在这个分组下面建概念或子分组；分组本身不进正文区。

## 1. 用户报的现象与目标

| # | 现象（用户原话） | 目标 |
|---|---|---|
| 1 | 新建分组在概念文档下面 | 「新建分组」不再是列表尾部的入口，而是挂在**当前选中的分组**下面 |
| 2 | 希望选择分组可以创建概念和分组 | 分组行可点选（高亮），当前分组成为新建的落点 |
| 3 | 分组不能选中 | 分组可以选中；但它**不是**概念——不打开正文、不参与概念菜单、不占「已打开的概念页签」 |

## 2. 设计

**状态**：新增 `current_group: Option<String>`（项目内的相对目录；`None` = 项目根）。
它进 `ui.json`（`knowledge_group`），重开应用还记得上次停在哪个分组。
它与 `selected`（第几行概念）、`knowledge_active`（打开的概念 id）是三个独立的东西：

| 状态 | 谁写它 | 作用 |
|---|---|---|
| `current_group` | 点分组行；打开概念时同步成该概念所在分组 | 新建的落点、左栏高亮 |
| `selected` | 点概念行 / 打开概念 | 正文区显示哪一条 |
| `knowledge_active` | 打开的概念页签 | 页签激活 |

**树**：根节 = 项目（`未分类` 可视为根的名字），下面是分组节点与概念节点。
分组集合来自两处取并集：磁盘目录（`groups_in_project`，空目录也算，
`crates/storage/src/store.rs:1295`）与概念的 `page.path` 父目录（`group_of`，
`apps/desktop/src/app/knowledge.rs:620-628`）。节点顺序：分组在前（字典序），
概念在后（现有顺序）。

**交互**：

- 点分组行 → `current_group = 该分组`，高亮；**正文区不动**（不打开、不清空、不关页签）。
- 点概念行 → 打开概念（现有行为），同时 `current_group = 该概念所在分组`。
- 左栏顶部 `＋` → 就地弹出两项：**新建概念** / **新建分组**，两者都落在 `current_group` 下。
- 新建概念对话框的「位置」预填 `current_group`，仍可改（想放到别处不必先切分组）。
- 新建分组对话框的「分组路径」预填 `current_group/`，建完把 `current_group` 设成新分组。
- 分组行右侧 `⋯`：本票只放「在此新建概念 / 新建分组」两项（概念行的菜单不动）。
- 折叠：分组可折叠，状态进 `ui.json`（`collapsed_groups`），默认展开。
- **删除**列表尾部那个「＋ 新建分组」入口。

**不做状态切换**：分组不是概念，没有「修改中 / 已保存」，也不显示依据。

## 3. 范围 / 非目标

**范围内**：`apps/desktop/src/app/knowledge.rs`（左栏渲染、`current_group`、树构建）、
`apps/desktop/src/app/knowledge_actions.rs`（新建概念/分组的落点）、
`apps/desktop/src/app/pages/knowledge.rs`（`＋` 的菜单、「新建分组」入口移除）、
`apps/desktop/src/app/prefs.rs`（`knowledge_group` + `collapsed_groups`）、
`apps/desktop/src/app/mod.rs`（字段与初始化）、`docs/capabilities.md` 一行。

**非目标**：

- 分组改名 / 删除 / 拖拽移动（磁盘目录的事，另开一票）。
- 概念拖进分组（现在靠 `⋯ → 改地址`，已经能用）。
- 分组级排序、封面、颜色。
- 正文区在选中分组时显示「分组概览」（见 §6 决策点 1）。

## 4. 现状核对（`path:line`，全部 `rg` 过）

- 左栏是平铺的：`groups.iter()` → 每个分组一段标题 + 该组概念行
  （`apps/desktop/src/app/knowledge.rs:56-160`）；分组标题没有 `id`、没有点击处理。
- 「＋ 新建分组」固定吊在列表尾部：`apps/desktop/src/app/knowledge.rs:161-180`。
- 顶部 `＋` 打开的是**新建概念**对话框：`knowledge.rs:36-44` → `open_new_concept_dialog`
  （`knowledge_actions.rs`）。
- 分组集合来自磁盘目录：`groups_in_project` → `store.groups_for_project`
  （`crates/storage/src/store.rs:1295`）。
- 概念的分组从页面路径推出来：`group_of`（`knowledge.rs:620-628`），`未分类` = 根。
- 新建概念落点用对话框里的「位置」输入（`create_concept_in_project`），
  与左栏选中的分组**没有任何关系**（`knowledge_actions.rs` 里读的是输入框）。
- 左栏没有折叠状态，也没有「当前分组」这个概念（`rg current_group` 只命中
  `chat-project-scope` 文档里那个**项目**字段，与分组不是一回事）。

## 5. 计划步骤

| # | 步骤 | 提交信息 |
|---|---|---|
| 1 | 本文件 | `docs(scope): 左栏分组树` |
| 2 | `current_group` 字段 + 偏好持久化（含测试） | `feat(desktop): 记住当前分组` |
| 3 | 树构建（分组/概念节点、折叠）+ 渲染 | `feat(desktop): 左栏分组树` |
| 4 | 点分组行选中、点概念行打开；概念打开时同步分组 | `feat(desktop): 分组可选、概念可开` |
| 5 | `＋` 菜单两项 + 落点跟随 `current_group`；删掉尾部「新建分组」 | `feat(desktop): 在选中的分组下新建` |
| 6 | 文档：capabilities 一行 | `docs: 分组树` |

## 6. 已拍板（用户 2026-12-10）

| # | 问题 | 结论 |
|---|---|---|
| 1 | 选中分组时右侧显示什么 | **什么也不变**：正文区保持当前打开的概念，不打开、不清空、不关页签 |
| 2 | 分组层级 | **上限 4 层**；更深的目录不丢，概念并到第 4 层那个节点下面，新建仍用真实路径 |
| 3 | `＋` 的形状 | **一个按钮带菜单**（新建概念 / 新建分组），删掉列表尾部的「＋ 新建分组」 |
| 4 | 「未分类」 | **作为根节点**（`ROOT_GROUP_LABEL`），选中它 = 落在项目根 |

## 7. 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/knowledge-group-tree
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-desktop
cargo test  -p ueberneon-desktop
```

只能人眼看的：

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/knowledge-group-tree
scripts/dev-desktop.sh
```

1. 点一个分组 → 左栏高亮，右边正文不动；
2. 点 `＋` → 两项菜单 → 新建概念 → 概念落在刚选的分组里（左栏树里立刻可见）；
3. 新建分组 → 出现在**选中分组下面**，不是列表最底下；建完它自动被选中；
4. 折叠一个分组 → 关掉应用重开，还是折着。

## 8. 实际结果（实施后回写）

**一个 feat commit 落完这六步**：分组选中与「＋」菜单是同一个交互的两面——只做前者，
用户能选中一个分组却没有任何入口往它里面放东西，那个状态交付出去没有意义。

| 位置 | 改动 |
|---|---|
| `apps/desktop/src/app/prefs.rs` | `knowledge_group`（当前分组）+ `collapsed_groups`（折叠），进 `ui.json`，`#[serde(default)]` 兼容旧文件 |
| `apps/desktop/src/app/mod.rs` | `current_group` / `collapsed_groups` / `new_menu_at` 三个字段 + 初始化 + 持久化 |
| `apps/desktop/src/app/knowledge.rs` | `group_paths()`（磁盘目录 + 概念目录，补祖先、截 4 层、排序）、`rendered_group()`、`group_row()`、`concept_row()`、`select_group()`、`toggle_group_collapsed()` |
| `apps/desktop/src/app/shell/mod.rs` | 打开概念时把 `current_group` 同步成它所在分组 |
| `apps/desktop/src/app/knowledge_actions.rs` | 两个对话框的默认落点改成 `current_group`；建完分组自动选中它 |
| `apps/desktop/src/app/pages/knowledge.rs` | `new_menu_overlay()`（＋ 菜单两项）、给分组行与菜单项挂 `debug_selector` |

### 与计划的偏差

1. **`group_of` 保留**：面包屑与两个对话框仍在用它（根显示成「未分类」）。
   它现在只是 `group_path_of(row).unwrap_or("未分类")`，不再自己解析路径。
2. **折叠状态按节点路径存**（`""` = 根），不按行号：行号会随搜索变化漂。
3. **删掉了尾部「＋ 新建分组」入口**，旧测试 `creating_a_group_lists_it_even_when_empty`
   改成断言分组画在树上、并新增一条断言它不该再出现。

### 验证

```
cargo test -p ueberneon-desktop     327 passed / 2 ignored / 0 failed
```

新增四条测试：`creating_a_group_lists_it_even_when_empty`（改写）、
`the_plus_opens_a_menu_with_concept_and_group`、`selecting_a_group_does_not_open_a_concept`、
`a_collapsed_group_hides_its_children`。

**只能人眼看的部分**（见 §7）：树的缩进、高亮、折叠箭头的观感；`可用` 由你亲手点过再填。

## 9. 试用后修的一个真 bug：同层第二个分组点不动

用户 2026-12-10 报「无法点击分组」。原因是我给分组行取 id 时用了**深度**：

```rust
.id(("group", depth))            // 错：同层两个分组撞 id
```

GPUI 的命中测试按 id 记账，撞了之后第二个同层分组收不到点击。改成按路径取 id
（`.id("group:<相对路径>")`，折叠箭头同理）。

回归测试：`sibling_groups_at_the_same_depth_are_both_clickable`——建
`math/algebra` 与 `physics/optics` 两组同层节点，真去点第二个。把 id 改回按深度，
这条测试**必红**（已实测：FAILED）。

顺带：

- 左栏顶部加了一行「新建落点：xxx」，点分组行它跟着变——反馈不再只靠底色深浅。
- `＋` 再点一次收起菜单（原来只能点外面关）。
- 删掉两处死代码（`pages/knowledge.rs::breadcrumb`、`knowledge.rs::group_of`），
  它们是树之前的「面包屑」，现在没有调用点。

## 10. 同名分组：拒绝，不再静默成功

用户 2026-12-10 追加：建同名分组要拒绝。

原来 `Store::create_group` 直接 `create_dir_all`——目录已存在时它是**静默成功**，
界面于是第二次、第三次说「已建分组「math/algebra」」，用户却什么也没新建出来。

现在目录已存在就 `Err("分组「x」已经存在")`；界面把错误显示在弹框里并**留着弹框**
（关掉会让人以为成了）。同名**概念**不受影响：分组是目录，概念是文件。

测试：

- `crates/storage/src/store.rs::creating_a_group_twice_is_refused`（含「同名概念照建」）
- `an_empty_group_exists_as_a_directory_and_is_listed` 里那条「再建一次不算错」改成断言被拒
- `apps/desktop/src/app/ui_tests.rs::creating_a_group_twice_reports_it_exists`
  （弹框留着 + 错误里带「已经存在」）
