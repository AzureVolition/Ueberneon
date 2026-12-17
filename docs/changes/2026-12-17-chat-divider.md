# 对话页签下只保留一条分隔线

## 目标与验收
普通对话顶部只留一条横跨整行的细线，页签下不再多出一条短线。阅读页签外观、选中态、菜单和新建操作保持不变。

## 改动前（b1ff368）
- 对话工具栏在非专注模式下绘制底边，并在行内嵌入页签（apps/desktop/src/app/chat.rs:791、797、821）。
- 对话页签使用 TabSink::Main（apps/desktop/src/app/shell/mod.rs:1369）。Main 和 Reader 共用 tab_strip，内部无条件绘制底边（apps/desktop/src/app/shell/tabs.rs:132-152、181-182）。

## 范围与步骤
仅涉及 ueberneon-desktop，无数据或迁移变动。不改间距、配色、会话行为或阅读布局。

1. 在 apps/desktop/src/app/visual_lints.rs 加源码回归测试，验证对话外层有底边、内层仅 Reader 画底边，先在双线代码上确认失败。
2. 在 apps/desktop/src/app/shell/tabs.rs 将内层底边限定给 Reader，保留 chat.rs 的整行底边。测试与修改一起提交。
3. 运行验证并记录结果，完成代码审查。

## 风险与回滚
共用组件可能误删阅读页签底边，用测试保护。若效果不佳，回退实现提交。

## 验证
运行 cargo fmt -p ueberneon-desktop、cargo check -p ueberneon-desktop 和 cargo test -p ueberneon-desktop。最终观感只能由用户目测，检查普通对话和阅读页签。

## 决策与进度
用户已确认保留整行分隔线、去掉页签下的短线。

1. 在原实现上运行 chat_toolbar_owns_the_only_tab_divider，因内层无条件绘制底边而失败（apps/desktop/src/app/visual_lints.rs:247-273）。
2. 仅独立阅读窗口绘制页签底边（apps/desktop/src/app/shell/tabs.rs:180-182），对话保留工具栏底边（apps/desktop/src/app/chat.rs:797）。
3. 桌面端格式化、编译检查和测试通过，384 项通过，4 项忽略。未改动会话交互。观感待用户目测。
4. 根据审查建议，断言只检查 Reader 条件与闭包内底边调用（apps/desktop/src/app/visual_lints.rs:269-272）。基线样本失败，闭包参数改名样本通过。重新运行格式化、编译检查和桌面端测试，384 项通过、4 项忽略。无计划外功能变更。
