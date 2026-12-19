# 知识页从编辑切回阅读后正文空白

## 目标与验收

复现新建概念、编辑、保存、切回阅读后正文不可见的问题。短页、多段落长页的正文区域应有可用高度，长页能滚动，反复切换和切换概念不会丢字。实际可见性由用户判断。

## 定位与范围

阅读源取自编辑器（apps/desktop/src/app/knowledge.rs:688–690）。阅读正文直接父容器限制行宽，子组件开启内部滚动（apps/desktop/src/app/knowledge.rs:740–759）。gpui-base 1.0.0 的 src/text/text_view.rs:501 要求滚动模式有确定的父容器高度。高度不足是待验证的假设。已有测试执行绘制（apps/desktop/src/app/ui_tests.rs:5413、5440–5442），需要补充布局断言。

仅改 ueberneon-desktop 的知识页、测试及对应能力记录。保留行宽、选文、公式和链接。不修改材料阅读、用户 Markdown、快照或数据库，不需要迁移。

## 步骤

1. [ ] 用临时项目和自造的多段落概念重现编辑切阅读，测量正文容器和滚动视口，先验证测试能捕获故障。
2. [ ] 根据复现结果修正正文布局，覆盖短页、长页、切换概念和空页提示。
3. [ ] 检查格式、运行测试、同步 docs/capabilities.md，完成双轴审查。视觉留待用户确认。

## 风险与回滚

注意嵌套滚动、正文截断和窄窗口。若回归，逐个撤销本任务的实现提交，无数据回滚。

## 验证与待确认项

执行 cargo fmt -p ueberneon-desktop、cargo check -p ueberneon-desktop、cargo test -p ueberneon-desktop。使用 debug_bounds 和必要的源码 lint，不截图。确认后开始修复知识页的阅读布局。
