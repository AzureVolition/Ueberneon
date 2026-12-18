# FolderPicker A 侧栏列表交付审查

独立双轴审查 `git diff 83044c0...8a6e2b8`，随后复核输入处理修订。下文应用路径相对 apps/desktop/src/app。

## Standards

依据 AGENTS.md、docs/product/capabilities-spec.md、docs/adr/0001-progress-truth-lives-in-the-repo.md。无 blocker。能力记录 docs/capabilities.md:87 保留「半通」及测试证据。项目和材料的提交分流见 folder_picker.rs:389–412。

Concern 一项，已处理。视图同时计算相邻行并管理焦点和滚动，现由 folder_picker.rs:115 的 adjacent_row 确定下一项，视图在 folder_picker.rs:424 执行选择及滚动。

## Spec

对照 docs/changes/2026-12-18-folder-picker-sidebar.md。逐条通过 git show 83044c0 与 rg 核对基线。

- 入口与浮层位于 pages/knowledge.rs:827、mod.rs:1777–1778、shell/mod.rs:1365。状态与选择校验位于 folder_picker.rs:70、141–174、279–317。
- 原尺寸、表头、常用目录见 folder_picker.rs:398、619、713、718、741–749、877–890。
- 原点击和回填见 folder_picker.rs:409、314–317，七项既有回归测试在 ui_tests.rs:5064、5113、9292、9325、9384、9418、11042，均吻合。

无 blocker。两项 concern 已处理。

1. 编辑搜索词时不得提交旧选择。ui_tests.rs:11360 在修订前真实触发了旧 PDF 导入，修订后通过。mod.rs:1540 监听搜索焦点变化，folder_picker.rs:451 处理搜索快捷键与回车。
2. 新建目录沿用原命名行为。移除额外的空名与点开头限制，folder_picker.rs:521 交回 new_folder 处理。

## 验证

ui_tests.rs:11139、11200、11252、11303 覆盖尺寸、点击历史、滚动、焦点、分层退出和输入法组词。visual_lints.rs:350 约束列表与底栏结构。权限测试注入 PermissionDenied，未操作系统权限。深浅主题和实际观感留待手验。crapper、dryer、mutator 未安装，三项未验证。

结论：Standards 通过（1 项已处理），Spec 通过（2 项已处理），无未解决 blocker。

## 确认按钮悬停色补审

基线 b614dac，审查至 6942b03，另复核测试补强。以下路径相对 apps/desktop/src/app。

### Standards

无 blocker。一项建议已采纳。visual_lints.rs:379–394 检查局部样式和背景都位于启用条件内，防止无条件覆盖禁用态。

### Spec

无 blocker 或 concern。基线共用按钮 folder_picker.rs:991–995、深浅主题 theme.rs:120–121、391–394、453–454 均与变更文档相符。修订只覆盖已选中时的确认按钮，folder_picker.rs:991–1027、1161 核对两种主题的亮暗变化。保留原前景色，计算所得三态最低对比度深色 6.99、浅色 5.41。实际观感待手验。

结论：Standards 通过（1 项建议已采纳），Spec 通过（0 项），无阻断项。
