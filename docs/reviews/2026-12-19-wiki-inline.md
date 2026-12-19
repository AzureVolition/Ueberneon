# Wiki 对照阅读和气泡编辑审查

初审范围为 `git diff e114b62...3397566`，两轴独立审查。修正复核截至 0a7561a，包含后台读取目录的 6cfc33a。变更依据为 docs/changes/2026-12-18-wiki-inline.md。

## Standards

- blocker，已解决。初审 crates/storage/src/wiki.rs:117–140 在无快照时直接读取旧 saved 文件，外部改动会绕过 docs/product/capabilities-spec.md:35 的显式保存规则。88c50af 删除回退和首次编辑前的补写。复核 crates/storage/src/wiki.rs:122、169，缺少旧快照时不展示，用户保存后再读。
- blocker，已解决。初审 apps/desktop/src/app/reader_pane.rs:503–514、apps/desktop/src/app/knowledge.rs:631–637 与 crates/storage/src/store.rs:1600–1607 分两步写正文和发布。Agent 在中间改写会让未确认正文进入阅读版，违反 AGENTS.md 第 2.1 条。8947c25 将两个编辑入口接到同一写入方法，在同一 Store 写锁内核对原文，用返回的字节发布。复核 apps/desktop/src/app/concept_text.rs:99、crates/storage/src/store.rs:1674、1697 及 crates/storage/src/wiki.rs:185。
- concern，已解决。初审 crates/agent/src/tools/concept.rs:181–203 和 crates/storage/src/wiki.rs:37–48 都判断项目、active 和文件存在，属于可能的 Duplicated Code。0a7561a 将检查集中到 crates/storage/src/wiki.rs:40，调用见 crates/agent/src/tools/concept.rs:180。

## Spec

逐行核对基线 e114b62。变更文档第 16–18 行关于页面类型、模板、链接、对话范围与提示词的依据，以及第 40 行关于阅读气泡的依据均相符。未发现额外范围。

- blocker，已解决。变更文档第 32 行要求「外部编辑冲突不得覆盖用户文件」。初审 apps/desktop/src/app/concept_text.rs:5–9、72–77 只比较三个输入字段，外部只改标题或 ID 时仍可能覆盖。初审 crates/agent/src/tools/concept.rs:452–458、513–520 对同标题下的外部正文变更也缺少保护。8947c25 和 0a7561a 改用完整 Markdown 基线，注册的编辑工具核对本轮读取结果，再由存储层核对。复核 crates/agent/src/tools/concept.rs:459、519、1131 和 crates/storage/src/wiki.rs:185。
- concern，已解决。变更文档第 23、48 行要求阅读显示最近一次用户保存版。初审 crates/storage/src/wiki.rs:117–140 对没有快照的旧页回退到当前内容。88c50af 改为等待用户显式保存一次，升级行为已写入 README.md。

## 验证边界

写锁覆盖同一 Store 内的应用写入。外部程序不共享该锁，文件系统最后一次校验与原子替换之间仍有极短的竞争窗口。自动测试覆盖可重复的交错写入与外部修改。未用截图判定视觉。crapper、dryer、mutator 未安装，三项未验证。

结论为 Standards 初审 3 项，最高 blocker，剩余 0 项，通过。Spec 初审 2 项，最高 blocker，剩余 0 项，通过。
