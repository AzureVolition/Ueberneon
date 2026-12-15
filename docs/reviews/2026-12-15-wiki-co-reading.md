# Wiki 共读重构交付审查 · 2026-12-15

审查范围从 `d34067c` 到 `24f1370`。按两轴独立审查，初审和追加复核均只读，修正由主执行者逐项核实。下文桌面路径相对 `apps/desktop/src/app/`，旧行号按相应受审版本定位。两个轴的发现有重叠，不合并计数。

## Standards

依据为 AGENTS.md、产品能力规范、界面规范及决策 0009、0012。

### 初审至 9e3e8d9

- Blocker　`crates/knowledge/src/lib.rs:463–467` 和 `crates/storage/src/store.rs:121–127,1547–1552` 按全局标题共用英文名。先做范围隔离，再按确认的新要求由 3b25d86 改为页面索引。跨项目同名和同项目不同目录同名均有测试。
- Blocker　`watch.rs:161`、`knowledge_actions.rs:130`、`reader_pane.rs:303–309` 外部更新未进入运行中的阅读器。8bfb67f 接入启动对账和监听，保护本地编辑。
- Blocker　`reader_pane.rs:415`、`agent_loop.rs:171,279,304` 在流式回答结束时清空整批编辑。236857e 限定为已送达的记录 ID。
- Blocker　`shell/mod.rs:1207` 忽略保存快捷键焦点。86e3a53 限定到相应编辑字段。
- Concern　`directory.rs:205,379`、`chat.rs:1073,1889` 完整目录逐项查库且长列表全量构建。7f9c746 按项目读取文件并按可见范围绘制。
- Concern　`directory.rs:557`、`chat.rs:1011` 动效和键盘焦点。86e3a53 修正目录动效和气泡焦点。
- Concern　`docs/capabilities.md:57,117,123–124` 证据不够具体。已补测试名、决策及迁移路径，通过证据检查。
- Concern　`knowledge.rs:625` 与 `concept_text.rs:28` 重复采集字段。86e3a53 复用采集逻辑。

### 追加复核

- Blocker　`crates/storage/src/store.rs:1060,2091–2100`、`watch.rs:236–244`、`wiki_link.rs:47–55` 可跟随链接。1409c38 使文件扫描、读写与链接解析共同拒绝符号链接。
- Blocker　`crates/knowledge/src/lib.rs:223–227,456–468`、`crates/storage/src/store.rs:1672`、`watch.rs:162` 旧 ID 可改错首个页面、覆盖共享字段。1409c38 对多候选拒绝写入，兼容字段仅针对一对一旧记录。
- Concern　`chat.rs:1326–1345` 和 `crates/agent/src/chat.rs:667–680` 材料引用无法指定概念。按新需求，无唯一概念引用时明确提供目录，保留选文检索，不推断关联。
- Concern　长列表及微光。7f9c746 接入 GPUI 列表和减少动态效果设置。
- Concern　最后复核发现分组遍历还会跟随目录软链。修正见 `crates/storage/src/store.rs:1316`，回归见 `ui_tests.rs:9504`。

Standards 累计 6 项 blocker、7 项 concern，最高为 blocker。修正后无遗留项。

## Spec

核对 `docs/changes/2026-12-15-wiki-co-reading.md:22–31,47,137` 的原状，按 d34067c 的源码、归档前规范、原型和锁定依赖源码逐处查证。第 157–159 行按 8bfb67f 核对关联写入、全局索引、关联表和工具调用点。各项与所列基线相符。第 149–171 行经确认后替代旧标题去重方案。

### 初审至 9e3e8d9

- Blocker　第 10、56 行项目范围和旧记录首项问题，由 3b25d86、1409c38 改成文件定位和歧义保护。
- Blocker　第 71 行生产监听缺失，8bfb67f 接入。
- Blocker　第 54 行一次发送与回答期间新增编辑，236857e 按 ID 确认。
- Blocker　第 51 行引用发送后丢失，原 `chat.rs:152–159,531–539` 和 `agent_loop.rs:271–275`，236857e 将原文引用跟随问题保存。
- Concern　第 51、54 行讨论导航和阅读入口，86e3a53 补齐上一轮和概念入口。
- Concern　第 41、43 行动效及焦点，86e3a53、7f9c746 处理。
- Concern　第 47 行列表虚拟化，7f9c746 处理。

### 文件身份方案复核

- Blocker　第 166 行符号链接绕过项目边界，1409c38 修正，补测覆盖项目内、外软链和已登记旧路径。
- Blocker　第 164 行旧 ID 歧义提示和页面选择，`chat.rs:1679–1688`、`directory.rs:196–218`，1409c38 优先历史页面 ID，无法唯一定位转目录选择。
- Blocker　第 10、165 行会话切换范围仍带出旧编辑，`agent_loop.rs:171–178` 现按本轮项目过滤。
- Concern　第 51 行同页不同选文难区分，1409c38 显示引用摘录。
- Concern　第 47 行全量生成，7f9c746 增加 180 条回答的首尾可见性验证。
- Concern　第 164 行限定项目下缺页面 ID 的多候选记录从近期目录消失。`directory.rs:211` 列出候选并按范围筛选，`ui_tests.rs:9661` 验证同名两页均能选取。

Spec 累计 7 项 blocker、6 项 concern，最高为 blocker。修正后无遗留项。未发现超出确认范围的产品能力。

## 验证边界

两项末轮目录测试在修正前均失败，修正后复跑五包。自动检查仅验证结构、布局、交互和文件行为。未截图，未连接真实模型验收，视觉效果待用户判断。环境未安装 crapper、dryer、mutator，三项均未验证。

结论　Standards 与 Spec 代码审查通过，未合并。
