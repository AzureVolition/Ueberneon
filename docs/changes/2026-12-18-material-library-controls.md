# 材料库目录、分组与文件选择

## 目标与验收

- 顶栏保留空间导航。封面区工具栏左端放「目录」，接当前分组和数量，右端放唯一的「选择文件…」。收起左栏后仍能一键展开，保留上次选择。
- 左栏直接展示分组标题、新建按钮和树。去掉重复计数、输入框和内部分隔线，栏间只留一道可拖动边界。分组多时用满可用高度并滚动。
- 点击「选择文件…」直接打开知识页同款自研选择器。文件夹用于进入下一级，单选支持的材料文件后点「导入」一次生效，取消不导入。项目模式仍只选文件夹。

## 现状核对（基线 c8f05aa，路径相对 apps/desktop/src/app）

- 顶栏目录切换导航可见性（shell/app_bar.rs:123–128）。左栏外框和固定高度在 shell/navigation.rs:21、47，树底线在 library.rs:472，侧栏重复边线、选择文件和路径导入在 library.rs:680–713。
- 封面区和命令面板都能打开导入弹窗（pages/materials.rs:85–86、shell/command_palette.rs:282），其中还有网页入口（shell/import_dialog.rs:91–103）。
- 知识页调用 ProjectRoot（pages/knowledge.rs:824–827）。自研选择器只列文件夹，ImportPath 只回填路径（folder_picker.rs:156、313–317）。系统选取路径后调用 import_file（mod.rs:1806、1855）。相关测试在 ui_tests.rs:5070、5104、9266。

## 范围与决策（已确认）

只改 ueberneon-desktop。复用自研选择器，移除材料库手填路径和中转弹窗。命令面板「导入材料」作为键盘通道调用同一选择器，网页快照单独保留为命令面板「导入网页」。不改解析、存储、命令行导入、阅读器章节目录或项目根目录校验，无数据迁移。

## 步骤与进度

1. [x] 在 shell/app_bar.rs、pages/materials.rs 移动目录开关，测试收放、重启恢复和窄窗可达性。
2. [x] 在 folder_picker.rs、mod.rs 和 ui_tests.rs 为 ImportPath 增加文件模式，复用导航、列表和底栏。隔离项目路径限制，测试目录不可提交、切目录清空选择、取消、失效路径、确认只导入一次及项目模式回归。
3. [x] 在 library.rs、shell/navigation.rs、pages/materials.rs、shell/command_palette.rs、shell/import_dialog.rs 和 mod.rs 收拢入口、简化分组、清理旧状态和提示。同步 ui_tests.rs、visual_lints.rs、docs/capabilities.md 和相关使用说明。测试单一入口、网页命令、长树滚动和分组操作。
4. [x] 双轴代码审查，记录结果、偏差及未验证项。

## 风险、回滚与验证

文件与目录混选可能误提交路径，确认时按模式复核。自研选择器访问受限时显示错误，避免静默失败。按提交逆序 revert 可回滚界面，无需改动材料数据。

每步运行 cargo fmt -p ueberneon-desktop、cargo check -p ueberneon-desktop、cargo test -p ueberneon-desktop 及 git diff --check。用结构断言和 debug_bounds 检查入口和布局。分隔线观感、控件位置是否直觉由用户手动判断，不截图。

第 1 步完成。桌面包 fmt、check、test 和 git diff --check 通过。

第 2 步完成。桌面包 fmt、check、test 和 git diff --check 通过。

第 3 步完成。桌面包 fmt、check、test 和 git diff --check 通过。

审查补充：专注模式优先隐藏分组（apps/desktop/src/app/shell/mod.rs:1242–1245）。为保证一次点击可展开，在专注时提示并执行退出专注、展开目录（apps/desktop/src/app/pages/materials.rs:74–87），覆盖原先两种导航偏好（apps/desktop/src/app/ui_tests.rs:11095）。桌面包复测通过。

## 交付

目录与选择文件收进封面区，左栏使用可滚动分组树，项目与材料共用自研选择器，网页快照留在命令面板。旧系统选择器的通道测试随入口移除，改测实际点击、取消和失效文件。无存储改动。仅支持单份 PDF，未扩展文件格式。

桌面包 fmt、check、test 与 diff 检查通过，405 项通过，4 项忽略。三项 ub-mode 工具未验证。后续请手验分隔线、选择器观感及窄窗口，暂不标可用。审查记录见 docs/reviews/2026-12-18-material-library-controls.md。
