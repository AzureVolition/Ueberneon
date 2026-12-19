# 知识页对照阅读审查

双轴独立检查 `git diff e880e28...6cd8087`。基线已整合 71ab1c5 与 dfd0ab4，两者的审查分别记录于 docs/reviews/2026-12-19-wiki-inline.md 和 docs/reviews/2026-12-19-knowledge-read-body.md。规格依据为 docs/changes/2026-12-19-knowledge-wiki-reading.md。

## Standards

无 blocker。1 项 concern，已补测。初审 apps/desktop/src/app/ui_tests.rs:11517 用 rows.retain 模拟搜索，搜索框实际为空，删除 saved_wiki.rs:125 的清空搜索操作仍可能通过。按 AGENTS.md:98 回归要求，改为搜索「细胞.md」，断言结果唯一，跳转后搜索框已清空，返回仍保留草稿。复核 apps/desktop/src/app/ui_tests.rs:11518–11533。

## Spec

无 blocker。已通过 git show 核实 71ab1c5、dfd0ab4 的现状引用。1 项 concern，已补测。按计划「未保存的新页也能预览自己的正文」「切页、保存和返回时避免展示过期关联」，初审 apps/desktop/src/app/ui_tests.rs:11484–11535 先保存两页，切换之间未渲染。新增 knowledge_previews_publish_only_after_save_and_refresh_on_return，在每次导航后绘制并等待后台读取，断言未保存的主概念能预览自己的正文，已关联的问题页在主概念保存后才显示反向卡片。复核 apps/desktop/src/app/ui_tests.rs:11595–11665。

## 验证边界

界面测试检查布局与应用状态。像素、滚动和窄窗口需用户手验。crapper、dryer、mutator 未安装，三项未验证。

结论为 Standards 1 项，最高 concern，已解决，通过。Spec 1 项，最高 concern，已解决，通过。
