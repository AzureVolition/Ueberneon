# 统一桌面端右键菜单

## 现状核对

按应用源码中显式注册的鼠标右键统计，三个入口、两种浮层、三种菜单项样式。下表源码路径相对 apps/desktop/src/app/。

| 入口 | 操作与样式 | 证据 |
| --- | --- | --- |
| 概念行 | 标题下是普通小号「保存」按钮，右键和 ⋯ 共用菜单 | knowledge.rs:275、279、281，pages/knowledge.rs:252、279–285 |
| 历史会话行 | 分叉、删除用透明按钮，二次确认用危险按钮，右键和 ⋯ 共用菜单 | history.rs:269、295、298，shell/navigation.rs:130、165–195 |
| 阅读正文 | 选区信息下是带描边的小按钮，含复制、翻译、查知识，按条件显示识别公式、引用到对话 | reading/view.rs:652、705–714、749–759、771–793 |

前两处用 AnchoredMenu 和窗口背景色（pages/knowledge.rs:252、shell/navigation.rs:130、shell/overlay.rs:91–94）。阅读器用侧栏底色和阴影（reading/view.rs:758–759），独立窗口与对话内阅读器共用面板（shell/reader.rs:4、73）。主题已定义浮层底色 overlay_fill（theme.rs:190–191）。

## 设计选择

2026-12-17 用户选定 B「图标列表」。原型保存在独立分支 agent/context-menus-prototype 的 docs/changes/2026-12-17-context-menus-prototype.html，以 ?variant=B 打开。仅采用 B 的菜单外观，演示切换器和模拟操作不进入应用。

## 目标与验收

- 三处共用一套竖排菜单。统一用 overlay_fill、1 px 边框、10 px 圆角、轻阴影、6 px 内边距。标题或选区信息用 12 px 弱化文字，下方加 1 px 分隔线，距操作区 4 px。
- 操作行最小高度 35 px，左右留白 8 px。左侧 16 px 线性图标，与右侧 13 px 文字相隔 10 px，各行图标和文字分别对齐。保存、分叉、删除、复制、翻译、查知识、识别公式、引用分别使用对应图标。
- 普通项无独立边框，悬停整行着色。禁用项弱化且不可触发。删除图标与文字均用危险色，二次确认保留消息数和明确提示。长标题截断，操作文字完整可读。
- 保留动作、顺序、触发方式、关闭行为与各自定位边界。浅色和深色下由用户目视确认。

## 范围与计划

仅涉及 ueberneon-desktop 和文档，无数据变更或迁移。不新增入口，不改常驻选区条、其他弹窗、键盘行为或组件库自带菜单。

1. 在 apps/desktop/src/app/shell/overlay.rs 提取可复用的菜单容器、带分隔线的说明行和带图标的操作行，给 AnchoredMenu 增加按需采用的样式，迁移 pages/knowledge.rs 和 shell/navigation.rs 的右键菜单。
2. 在 reading/view.rs 复用同一外观，保留面板内定位、选区逻辑和事件处理。按实际行数校准边界估算。
3. 每步同步 ui_tests.rs、visual_lints.rs 和本计划。将规范写入 docs/product/capabilities-spec.md 的行级菜单规则附近（第 178 行），在 docs/capabilities.md 单列样式证据，人工验证前标半通。交付前完成双轴代码审查并记录结果。

## 风险、验证与回滚

- 防止共享容器影响其他菜单、窄面板溢出、禁用项误触和删除确认失效。用源码 lint 检查三处共用图标行与分隔线，用 debug_bounds 核对行高和图标占位，用交互测试覆盖保存目标、删除二次确认、无文字禁用、条件项及边缘定位。
- 运行 cargo fmt -p ueberneon-desktop、cargo check -p ueberneon-desktop、cargo test -p ueberneon-desktop。质量闸门按安装情况记录。
- 用户目视核对两种主题、两个阅读宿主、长标题及靠边菜单。自动测试只证明结构、布局和行为。
- 回滚时按逆序 revert 本任务实现及配套文档提交。

## 已确认范围

按 B 版规格实施三个右键入口及其共用的 ⋯ 菜单，并同步产品规范。

## 实施记录

- 2026-12-17 用户确认 B 版并授权实施。上方现状核对以基线 ee38b0d 为准。
- 第一步完成。共用外观与按行数计算的高度见 apps/desktop/src/app/shell/overlay.rs:28–96，概念和会话接入点见 apps/desktop/src/app/pages/knowledge.rs:253、apps/desktop/src/app/shell/navigation.rs:135。会话菜单取 300 px 宽，为删除确认留出空间。图标按需打包（apps/desktop/src/app/assets.rs:47），无需新依赖。
- 产品规则写入 docs/product/capabilities-spec.md:180–183，设计文档补充操作与图标映射（docs/design/ui-design-spec.md:28–38）。点击测试覆盖保存对象及两次删除（apps/desktop/src/app/ui_tests.rs:10568、10614），源码约束见 apps/desktop/src/app/visual_lints.rs:288。
- 第一步验证通过。cargo fmt、cargo check 和 cargo test 均限定 ueberneon-desktop，393 项通过，4 项忽略。首次能力表校验发现半通行的偏移列非空，已清空并全量重跑。
- 第二步完成。阅读器按选区生成动作清单，菜单和常驻条共用动作，图标只进入右键菜单（apps/desktop/src/app/reading/view.rs:479、699–715、751–812）。三至五行由同一清单决定，面板内定位按行数计算（同文件:679–689、754–765、922–939）。八个图标的资源测试见 apps/desktop/src/app/assets.rs:125。
- 贴边验证追加了对面板实际边界的断言（apps/desktop/src/app/ui_tests.rs:7588–7595）。基线 ee38b0d 的 apps/desktop/src/app/reader_pane.rs:638–654 使用零高度画布，右下角用例中菜单底部加留白为 343 px，面板底部为 946 px。为实现计划中的面板内定位，额外调整同文件:649–659，让测量层铺满面板。同一用例复跑通过，菜单右侧与底部均留 8 px。
- 第二步格式、编译、Clippy 和桌面包测试通过，394 项通过，4 项忽略。Clippy 保留仓库其他代码的警告。
- 自查时发现确认按钮也禁用会吞掉生成中的提示。增加点击回归测试（apps/desktop/src/app/ui_tests.rs:10661–10694），首次失败后恢复由删除处理函数复核的行为（apps/desktop/src/app/shell/navigation.rs:175、apps/desktop/src/app/chat_tabs.rs:291–296）。重新格式化和编译，桌面包 395 项通过，4 项忽略。
- 审查后的补充。极小面板无法放下完整菜单，缩窗测试先复现底部越界，再验证限高、保持行高和滚动到末项（apps/desktop/src/app/ui_tests.rs:7597–7633）。仅在面板空间不足时启用菜单内部滚动（apps/desktop/src/app/reading/view.rs:759–782），不改变常驻选区条。

## 交付结果

- 三处菜单已统一，共用组件见 apps/desktop/src/app/shell/overlay.rs:28–96。规范见 docs/design/ui-design-spec.md:28–38 和 docs/product/capabilities-spec.md:180–183。能力记录见 docs/capabilities.md:144。
- 最终 cargo fmt -p ueberneon-desktop -- --check、cargo check -p ueberneon-desktop、cargo clippy -p ueberneon-desktop --tests --no-deps、cargo test -p ueberneon-desktop 通过。395 项通过，4 项按原设置忽略，包含联网、模型和手动诊断。Clippy 有警告。
- 双轴审查见 docs/reviews/2026-12-17-context-menus.md:5–23。三项可选质量工具未安装，未验证。未单独测试极窄面板的横向滚动。
- 待用户核对深浅主题、长标题、危险色、悬停反馈、独立及对话内阅读器。后续扩展动作时可考虑集中定义动作标识。本次不新增入口或快捷键。
