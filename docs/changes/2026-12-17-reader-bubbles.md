# 阅读器上的悬浮对话

## 目标与验收

阅读模式让气泡叠在阅读器内容上，默认右下角。各窗口宽度下，显示、换边、放大、隐藏气泡均不改变正文可用宽度、缩放和阅读位置。保留对话输入框位置与清晰度。

阅读时气泡与工具条整体不透明度 25%，悬停预览 60%，移出回到 25%。点击气泡或输入框后维持 100%，直到点击或滚动正文。支持键盘聚焦讨论，滚动正文优先于残留焦点。滚动气泡不触发正文翻页。约 200 ms 平滑过渡，减少动效时直接切换。保留青蓝色微光。Agent 流式回复和完成都不切换状态。

## 基线与范围

基线 c30c293。apps/desktop/src/app/chat.rs:915–932 在可用宽度大于 980 px 时为气泡预留宽度加 28 px，946–950 按左右侧绝对定位。该文件 933–941、1046–1059 在正文滚动后淡至 59%，悬停恢复。发送时重置 quiet（同文件 544），状态见 apps/desktop/src/app/dialogue.rs:18。原交互描述见 docs/design/ui-design-spec.md:13。

只改 ueberneon-desktop 阅读模式及相应文档。讨论、历史栏、材料和概念操作、模型请求及存储不变，无数据迁移。

## 步骤

1. [ ] 在 apps/desktop/src/app/chat.rs 去掉正文占位。用 ui_tests.rs 比较宽窄窗口的阅读器和气泡边界，检查换边、隐藏、放大不挤正文。
2. [ ] 在同目录 dialogue.rs、chat.rs 处理每个会话的阅读、预览与交互状态和过渡。测试正文、输入框和气泡间切换、快速反向、焦点、滚动和回复更新，按需补 visual_lints.rs。
3. [ ] 同步 docs/design/ui-design-spec.md、docs/product/capabilities-spec.md 与 docs/capabilities.md，运行 cargo fmt -p ueberneon-desktop -- --check、cargo check -p ueberneon-desktop 和 cargo test -p ueberneon-desktop，完成双轴代码审查。

## 风险与回滚

透明气泡仍需可点击，不能让气泡内滚动穿透正文。检查输入框保留焦点时正文滚动的优先级，避免流式刷新重启动画。用 GPUI 事件和 debug_bounds 验证，实际遮挡、可读性和动效由用户判断。回滚按逆序撤销本任务提交。

## 确认项

用户已指定气泡直接叠在阅读器上。确认本方案时以右下角为默认位置，透明度只作用于悬浮气泡及其工具条，输入框始终清晰。
