# 材料库目录与导入审查

基线 c8f05aa，双轴审查至 947b378，复核后续证据和专注模式补丁。以下应用路径相对 apps/desktop/src/app。

## Standards

- Blocker 已处理。AGENTS.md 要求能力现状附行号，docs/capabilities.md:87–88 已补齐对应测试定位。
- Concern。folder_picker.rs:632–645、831 的标题、说明、确认文案分别判断模式。保留各控件附近的两种短文案，若增加第三种用途可统一映射。
- 产品分组规则及 ADR-0001 无冲突。crapper、dryer、mutator 未安装，未验证。

## Spec

- 基线逐项用 git show 与 rg 核对。顶栏与边线见 shell/app_bar.rs:123–128、shell/navigation.rs:21、47、library.rs:472、680–713。弹窗见 pages/materials.rs:85–86、shell/command_palette.rs:282、shell/import_dialog.rs:91–103。选择器见 pages/knowledge.rs:824–827、folder_picker.rs:156、313–317、mod.rs:1806、1855、ui_tests.rs:5070、5104、9266。均吻合。
- Concern 已处理。专注时左栏受 shell/mod.rs:1242–1245 控制。pages/materials.rs:74–87 的开关退出专注并展开，ui_tests.rs:11095 两种偏好均通过。
- ui_tests.rs:5064、5113、5206、11018、11042 及 visual_lints.rs:327 覆盖单入口、网页命令、滚动、偏好和文件校验。视觉观感待用户判断。

结论：Standards 通过（2 项，余 1 项非阻断建议），Spec 通过（1 项已处理），无未解决阻断项。
