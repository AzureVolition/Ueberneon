# 知识页内对照阅读 Wiki

## 目标和验收

用户已指定唯一入口为「知识 → 阅读」。打开一个概念就能左侧读正文，右侧预览洞见、问题、关联等多张卡片，支持同项目双向链接、分组筛选、展开、独立打开与返回。材料页移除已保存 Wiki 入口和视图。保留「编辑」页签和对话气泡。测试案例为概念「细胞」及单向指回它的已保存洞见「细胞膜体系」，只在临时项目生成样例。

## 现状核对

- 在 71ab1c5，材料页挂载 Wiki 视图及入口（apps/desktop/src/app/pages/materials.rs:24–25、117–118），知识页调用独立正文组件（apps/desktop/src/app/pages/knowledge.rs:96、159、183）。
- 在 71ab1c5，对照阅读按同项目双向链接匹配（apps/desktop/src/app/saved_wiki.rs:66–79），相关页创建按钮位于 apps/desktop/src/app/reader_pane.rs:759。产品口径见 docs/product/capabilities-spec.md:35、137。
- 在 dfd0ab4，知识页滚动正文的父容器占满可用空间（apps/desktop/src/app/knowledge.rs:743–744）。

## 范围、步骤与决定

1. [x] 在本任务分支引入 71ab1c5 的 Wiki 功能和 dfd0ab4 的阅读高度修复与测试，保留已有分支，不合并到 main。
2. [x] 改造 desktop 的 saved_wiki.rs、knowledge.rs、pages/knowledge.rs 等，知识页阅读复用当前概念选择和正文，右栏按当前项目后台读取已保存关联页。未保存的新页也能预览自己的正文，其他页面只能看到它最近一次显式保存的内容。切页、保存和返回时避免展示过期关联。保留对话编辑、复制链接和回看讨论。
3. [x] 移除 pages/materials.rs、library.rs、shell/mod.rs、mod.rs 中材料专属入口、视图切换及刷新逻辑。同步 README.md、docs/product/capabilities-spec.md、docs/capabilities.md 等使用口径。
4. [x] 补充 ui_tests.rs 的入口、正文高度、关联、切换和编辑隔离测试。执行双轴代码审查并记录结果。

本次只变更阅读位置及必要交互。沿用四种页型、简短提示、稳定 ID、阅读快照与草稿规则。无需迁移，不改用户文件、不新增模型调用。待确认的是上述入口调整和两份既有实现一起交付。

## 风险、回滚与验证

关注窄窗口、滚动区域高度、异步结果串页和丢失草稿。出错时回到原分支，按提交逆序撤销本任务修改。运行 cargo fmt -p ueberneon-desktop、cargo check --workspace 和 cargo test -p ueberneon-desktop -p ueberneon-agent -p ueberneon-domain -p ueberneon-storage -p ueberneon-knowledge。用 debug_bounds 验证布局，实际画面与滚动由用户确认。无截图。

## 实施与验证

- 6f5627f、e880e28 在任务分支引入两个既有实现，主分支和原工作树未改动。
- 步骤 2 和 3 一起切换唯一入口，避免材料页与知识页共用两套冲突的阅读状态。按当前项目后台扫描阅读快照，只保留相关卡片。独立阅读使用知识页签，清除搜索和返回时保留原草稿。功能测试与入口同步迁移。
- 桌面格式检查和 workspace 编译通过。五包单元及集成测试 650 项通过，4 项忽略。并行工作树的共享构建缓存曾引起类型和依赖缺失，重新编译后四个库的文档测试单独重跑通过。
审查补测使用真实文件名搜索，覆盖未保存主页面、跨页切换、发布前后验证。桌面端复跑 421 项通过，4 项忽略。

双轴审查通过，见 docs/reviews/2026-12-19-knowledge-wiki-reading.md。工作树内 cargo build -p ueberneon-desktop 通过。计入补测后五个包合计 651 项通过，4 项忽略。crapper、dryer、mutator 未验证。

用户手验时打开「知识 → 细胞 → 阅读」，确认右栏可展开「细胞膜体系」，独立阅读后可返回，长文可正常滚动，切换到材料时没有 Wiki 入口。后续可根据大型项目实测考虑关联索引优化。未合并至 main。
