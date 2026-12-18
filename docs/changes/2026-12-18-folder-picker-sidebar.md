# FolderPicker · A 侧栏列表

## 目标与验收

按用户选定的 A 版优化共用选择器。原型参考为本机 /Users/linjiageng/.codex/visualizations/2026/12/18/01a287d1-77a0-7c13-995e-7920d516c63d/FolderPicker-prototype.html?variant=A。以下约定可独立用于实现和验收。

- 桌面弹窗居中，宽度上限约 846px，高度约窗口的 68%（通常 445–570px），小窗口优先保证操作可达。标题说明用途，右上角可关闭。
- 顶部后退、前进、上一级、可点击路径、当前文件夹搜索。历史仅本次弹窗有效。进入新目录清空搜索与旧选择，后退后改走别处清空前进记录。
- 左侧约 177px「常用位置」显示存在的主目录、桌面、文稿、下载。右侧单列表约 39px 行高，文件名优先，文件夹显示进入箭头，PDF 显示大小。去掉名称和内容表头，用图标、悬停、整行选中和选中标记区分状态。适配深浅主题，长名称截断可查看全名。
- 底栏常态一行，显示选择或错误，右侧取消和确认。导入模式单击文件夹进入，选择一份 PDF 后确认导入。项目模式单击选中、双击进入，支持新建文件夹和选择当前目录，冲突提示保留。打开时不自动选中真实文件。
- 上下键移动，Enter 按模式进入或确认，Esc 逐层取消新建、清空搜索、关闭，⌘/Ctrl+F 聚焦搜索。输入法组词和编辑时避免误提交，关闭后恢复焦点。验证空目录、无结果、文件失效、权限错误和取消。

## 现状核对

基线 83044c0，以下相对 apps/desktop/src/app。
- 项目入口 pages/knowledge.rs:827，材料入口 mod.rs:1777–1778，共用浮层 shell/mod.rs:1365。状态、扫描和校验见 folder_picker.rs:70、141–174、279–317。
- 弹窗宽 672、列表区高 272、侧栏宽 132、普通行高 30，见 folder_picker.rs:619、713、718、398。表头在 folder_picker.rs:741–749，常用目录在 folder_picker.rs:877–890。
- 目录点击分流见 folder_picker.rs:409，项目回填及导入见 folder_picker.rs:314–317。回归基线见 ui_tests.rs:5064、5113、9292、9325、9384、9418、11042。

## 范围与非目标

仅 ueberneon-desktop。涉及 apps/desktop/src/app 下 folder_picker.rs、mod.rs、ui_tests.rs、visual_lints.rs，按需调整 assets.rs、theme.rs 和 shell/mod.rs。同步 README.md、docs/capabilities.md、变更和审查记录。无数据库迁移、无历史持久化。不引入网页或新依赖，不做 B/C、预览、全盘检索、多选、格式扩展或原型切换条。不改变项目校验规则、导入流程和材料库外层布局。

## 计划及进度

1. [x] 增加会话内导航历史、名称过滤、大小信息和选择校验测试。避免渲染时重复读文件大小。
2. [x] 实现 A 的标题与工具栏、常用位置、列表、单行底栏和自适应布局，覆盖两种模式及当前目录选择。
3. [x] 补键盘、输入焦点和错误反馈，验证实际点击、窄窗、长路径、长列表滚动和底栏可达。同步使用说明与能力证据。
4. [x] 每步单独提交并记录结果，交付前按 83044c0 做 Standards 与 Spec 双轴代码审查，记录未做项与人工验收项。

## 风险、回滚与验证

历史路径可能失效，过滤后旧选项可能被误提交。导航失败保留可用位置并提示，确认前复核选中路径。窄窗可收起常用位置，保留上一级与路径入口。按提交逆序 revert，用户文件不受布局回滚影响。

每步运行 cargo fmt -p ueberneon-desktop、cargo check -p ueberneon-desktop、cargo test -p ueberneon-desktop、git diff --check。用临时目录、GPUI 事件、debug_bounds 和结构 lint 验证行为与布局，不截图。深浅主题、选中对比度和排版观感交用户亲验。

## 已确认

将 A 的布局、搜索、历史、键盘和两种用途一并落地。沿用应用主题，窄窗优先保留列表和确认操作。仅确认实现范围，合并另行确认。

第 1 步完成。fmt、check、test 和 diff 检查通过（407 项通过、4 项忽略）。权限失败通过相同的读取错误分支处理，尚未实测系统权限弹窗。

第 2 步完成。采用 A 的按钮、尺寸和主题，宽度不足 650px 隐藏常用位置，低于 640px 将状态放到按钮上方。空目录与非空目录共用底栏选当前目录。移除旧内容列及其子目录扫描。fmt、check、test、diff 检查与能力证据复测通过（408 项通过、4 项忽略）。

第 3 步完成。键盘、长列表、窄窗、输入法组词、当前目录与取消行为测试通过。权限拒绝使用注入的 I/O 错误覆盖。fmt、check、test、diff 检查通过（414 项通过、4 项忽略）。

审查修订：恢复新建文件夹的原有命名规则（apps/desktop/src/app/folder_picker.rs:521）。将相邻行计算放入选择器（apps/desktop/src/app/folder_picker.rs:115），搜索框内回车不确认旧文件（apps/desktop/src/app/folder_picker.rs:451）。apps/desktop/src/app/ui_tests.rs:11360 修订前失败、修订后通过。复跑 fmt、check、test 和 diff 检查通过。

## 交付

完成 A 版共用侧栏、目录历史、过滤、大小展示、键盘与焦点恢复。窄窗折叠规则见 apps/desktop/src/app/folder_picker.rs:850–1066。当前目录搜索不递归，历史关闭即清空。未改解析、存储或材料库外层布局。

桌面包 415 项通过、4 项忽略。15 项选择器专项测试通过。审查见 docs/reviews/2026-12-18-folder-picker-sidebar.md。三项 ub-mode 工具未验证。待手验深浅主题、长文件名悬停及两种入口的视觉效果。建议在实际常用目录中试选一份 PDF 和一个项目文件夹。

## 验收反馈：确认按钮悬停色（已确认）

目标：按 A 版的轻微提亮效果，避免「导入」「选择文件夹」悬停或按下时变成近白色。以当前主题的默认蓝色为基准，悬停时 RGB 各通道约乘 1.09 并封顶，按下时略微压暗。深色主题示例为 #88ADFF → #94BDFF。文字保持原有对比度，禁用时不响应悬停。

基线 b614dac。两种用途共用 picker-choose（apps/desktop/src/app/folder_picker.rs:991–995）。深色主题的普通色和强调色分别为 #88ADFF 与 #EDF6FF（apps/desktop/src/app/theme.rs:120–121），主按钮悬停和按下都使用后者（apps/desktop/src/app/theme.rs:391–394）。浅色主题的两个色值见 apps/desktop/src/app/theme.rs:453–454。

范围：只处理 ueberneon-desktop 的 picker-choose，不改变全局主按钮、创建、取消、列表或导入逻辑，不涉及数据与迁移。

1. [x] 在 apps/desktop/src/app/folder_picker.rs 使用 GPUI Kit 按钮局部样式，保留默认色、焦点、禁用和点击行为。
2. [x] 在选择器测试与 apps/desktop/src/app/visual_lints.rs 验证深浅色、悬停和按下色，以及确认按钮确实使用局部样式。更新能力证据并补双轴审查。

风险：自定义样式可能改变禁用态或文字对比度，需覆盖并手验。回滚只需 revert 本次修订。验证运行 cargo fmt -p ueberneon-desktop、cargo check -p ueberneon-desktop、cargo test -p ueberneon-desktop 和 git diff --check。实际悬停观感由用户判断，不截图。

确认范围为两种用途共用的确认按钮。

修订实现与测试一并提交。仅已选中时接入自定义色（apps/desktop/src/app/folder_picker.rs:991–1001），普通态保留主题实色，悬停提亮 9%，按下调暗 7%（apps/desktop/src/app/folder_picker.rs:1009–1027）。结构检查在旧实现上失败，修改后与双主题色值测试均通过（apps/desktop/src/app/visual_lints.rs:369、apps/desktop/src/app/folder_picker.rs:1161）。桌面包 fmt、check、test 和 diff 检查通过。

审查后补强条件范围断言（apps/desktop/src/app/visual_lints.rs:379–394）。最终桌面包测试 417 项通过，4 项忽略。未验证三项 ub-mode 工具和实际悬停观感，待手验后再更新能力状态。
