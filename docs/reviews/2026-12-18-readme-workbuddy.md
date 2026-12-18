# README 与 Agent 目录审查

审查范围为 aa6ab26...db0b6b0，含 091cf46、7fc8776、ef7e4df、db0b6b0。依据为 docs/changes/2026-12-18-readme-workbuddy.md。

## Standards

无 blocker 或 concern。README.md:37、50、90–97 对应 AGENTS.md §2.1、§2.2、§2.4 和产品规格 §4。README.md:118 按 ADR-0001 将进度指向唯一权威。此次只改文档、忽略规则和本地配置的跟踪状态，无适用的代码坏味道。

## Spec

无 blocker 或 concern。用 git show aa6ab26 核对了 .gitignore:1–13、旧 README.md:42、57、96、AGENTS.md:278–280、292–293、docs/product/capabilities-spec.md:165、rust-toolchain.toml:2 及 scripts/dev-desktop.sh:18–20。基线断言成立。README 的导入、提问、保存、模型路由与备份说明符合实现。新增规则只匹配根目录，.cargo/、.github/ 和同名嵌套目录未被误忽略。四份文件已停止跟踪，工作树仍有本地副本。合并与推送由发布步骤核验。

git diff --check、36 个本地链接、脚本语法、工作区编译检查、桌面端和存储层测试通过。crapper、dryer、mutator 未安装，三项未验证。

结论为 Standards 0 项，Spec 0 项，双轴通过。
