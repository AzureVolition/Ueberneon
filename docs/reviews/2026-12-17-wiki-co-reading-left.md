# 对话历史左栏与常驻导航 · 2026-12-17

审查范围 `4149e05..b74f468`。依据变更文档第 250 行起的 A 版修订。两轴独立只读审查，主执行者负责测试与修正。桌面路径相对 `apps/desktop/src/app/`。

## Standards

- Blocker　未打开会话直接使用 `crates/storage/src/store.rs:6401` 的原始计数，未排除项目外、失效或旧 ID 歧义的文件。违反修订中“概念数取可访问的已编辑文件”。修正见 `history.rs:191` 和 `directory.rs:94`。原始计数只用于快速排除没有记录的会话，实际数字由目录筛选得出。
- Concern　按 UI 规范第 9 行，当前对话应使用对话青蓝色。已在 `history.rs:237,255` 改用 theme.neon()。
- Concern　按 UI 规范第 5、17 行，元信息和栏头应随字号缩放。`history.rs:287,350` 改用 rem。
- Concern　空间入口遗留不再使用的图标路径和回退字符。按 Speculative Generality 清理闲置字段，四个常驻空间共用一份定义，见 `shell/navigation.rs:56–67`。

初审 1 项 blocker、3 项 concern，最高 blocker。四项复核通过。

## Spec

基线核对覆盖变更文档第 256–257 行所列导航、会话、存储摘要、材料与概念计数，逐处与 4149e05 对照。未发现范围扩张。

- Blocker　未打开会话的概念总数与打开后可见条目不符。跨项目同名文件测试先复现未打开时多计，修正后验证打开前后均为 1，见 `ui_tests.rs:10145`。
- Concern　原型第 891 行要求新建时重置搜索。已在 `chat_tabs.rs:367` 进入新建流程时调用 `history.rs:80` 清空过滤并重置滚动。`ui_tests.rs:10050` 通过键盘搜索 50 条以外的历史正文，切换会话并新建，验证草稿保留和新会话可见。

初审 1 项 blocker、1 项 concern，最高 blocker。两项复核通过。

## 验证边界

GPUI 测试使用指针、键盘和布局数据，未截图。视觉效果待用户验收。crapper、dryer、mutator 未安装，三项未验证。未做大型历史库性能测试。

结论　Standards 和 Spec 复核通过，未合并。
