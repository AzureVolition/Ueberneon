# 2026-12-10 · 目录选择器（通用组件）+ 新建项目不再手填路径

## 目标与验收

1. 「新建项目」的「真实目录」从手填绝对路径 → **选择文件夹**（自绘，不用系统面板）。
2. 选择器是**通用组件**（`apps/desktop/src/app/folder_picker.rs`），以后导入材料、
   换材料目录都能用：调用方只指定 `PickerTarget`，确认后路径交回那一处。
3. 选不了的目录**提前标出来**，理由与创建时的强制校验同源（`Store::project_root_problem`）。

**验收**：点「选择文件夹…」→ 打开选择器 → 挑一个空目录 → 回填到目录栏 → 创建成功。

## 决定（2026-12-10 原型定稿，用户「行，可以，就这样吧」）

| # | 决定 |
|---|---|
| D1 | 自绘选择器，不用 `NSOpenPanel`：系统面板带不了"哪些目录不能选"这套规则 |
| D2 | **只列文件夹**；隐藏目录（`.git` / `.obsidian` / `.app`）不列也不让选 |
| D3 | 三种不可选状态提前标注：`已登记` / `在项目里` / `含项目`（点它就说明原因） |
| D4 | 面包屑逐级可点；双击进目录；单键选中（Finder 习惯） |
| D5 | 「新建文件夹」在底栏左端，输入名字后创建并选中（重名自动加序号） |
| D6 | 视觉：纯色背景（`sky` 页面 / `canvas` 面板），霓虹只给主按钮与选中标记，焦点星光蓝，冲突暖橙 |
| D7 | 组件保留、可复用：`PickerTarget` 是唯一的"用途"开关 |

## 现状核对（`path:line`，`rg` 过）

- 新建项目对话框的目录栏是手填输入框：`apps/desktop/src/app/pages/knowledge.rs:855-860`。
- 创建时的强制校验：`crates/storage/src/store.rs::create_project`（`ensure_project_root_is_free`
  → 新增公共 `project_root_problem`）。
- 现有浮层写法（两层 `.occlude()`）：`apps/desktop/src/app/shell/import_dialog.rs:147-168`。
- 主题 token：`apps/desktop/src/app/theme.rs:126-129`（sky/canvas）、`:216-226`（neon/learner/danger/scrim）。

## 计划步骤

1. **`storage`**：把"为什么不能当项目"抽成 `project_root_problem(&Path) -> Option<String>`，
   `create_project` 与选择器共用。测试 `projects_cannot_nest_inside_each_other` 已经覆盖规则。
2. **`desktop(folder_picker)`**：`FolderPicker` 状态 + `read_dirs` / `new_folder` / `shorten`；
   `PickerTarget::{ProjectRoot, ImportPath}`；`blocked()` 把 store 的判断翻成三态；
   `render()` 用 `import_dialog` 同款外壳；`WorkspaceView` 上的 `open_picker` / `picker_enter` /
   `picker_up` / `picker_select` / `picker_choose` / `picker_close` / `picker_new_folder`。
3. **接合**：新建项目对话框的目录栏改成 `输入框 + 选择文件夹…`；确认后回填输入框。
4. **测试**：组件单测（只列文件夹、隐藏不列、新建文件夹重名、`~` 缩写）+
   界面测试（选完回填、项目里/项目自己/包着项目的目录被挡）。

## 风险与回滚

- **读盘**：选择器直接 `std::fs::read_dir`，权限不足时列空（不 panic）。回滚 = 删组件与调用点。
- **`blocked()` 与创建校验是两份实现**：组件那份只翻译 store 的判断，规则不重复写；
  如果两处不一致，`the_picker_refuses_folders_that_cannot_be_projects` 会红。
- **不新增调色板值**：全部落在 `sky` / `canvas` / `neon` / `starlight`(muted) / `learner` / `danger`。

## 验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/knowledge-path-tabs
cargo test -p ueberneon-storage            # project_root_problem
cargo test -p ueberneon-desktop --bin ueberneon-desktop folder_picker
cargo test -p ueberneon-desktop --bin ueberneon-desktop
cargo fmt --all --check && cargo check --workspace
```

## 未做

- 内联改名（原型里有，实现先用「新建文件夹」输入框，改名放到以后）。
- 键盘导航（上下键 + 回车确认）还没接；现在只有鼠标。
- `ImportPath` 这条用途只有类型定义，导入对话框还没接。
