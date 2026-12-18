# 忽略 WorkBuddy 本地目录并重写 README

## 目标与验收

- 在 .gitignore 增加 /.workbuddy/，保留磁盘上的本地文件，确认 Git 忽略该目录且没有跟踪其内容。
- 用中文重写 README.md。让新用户能从克隆、启动走到导入第一份 PDF、阅读提问和保存概念。分别说明本地能力、模型配置、可选运行时、数据位置和备份范围。为开发者保留构建、测试、目录索引和设计文档链接。
- 审查通过后从主 checkout 快进合并，清理任务工作树与分支，验证主分支，普通推送 main 到 origin/main，核对两端提交 ID。

## 基线核对

基线 aa6ab26。.gitignore:1–13 列出本地目录规则，末项为 .worktrees/。README.md:42、57 仍描述旧的候选和提案流程。AGENTS.md:278–280 和 docs/product/capabilities-spec.md:165 规定 Agent 编辑后回到修改中，保存由用户确认。README.md:96 仅列本地数据目录，AGENTS.md:292–293 另列可位于库外的项目目录。工具链与启动参数依据 rust-toolchain.toml:2、scripts/dev-desktop.sh:18–20 核对。

## 范围与非目标

只改 .gitignore、README.md 及本次变更和审查记录。无 crate 变更、无迁移。不改应用行为，不删除本地文件，不提交密钥和用户配置，不推送其他分支或标签。

## 步骤

1. [ ] 验证忽略规则和本地目录保留，独立提交。
2. [ ] 对照实现重写 README，核对链接、命令、平台依赖、模型设置和能力边界，独立提交。
3. [ ] 按 aa6ab26 做 Standards 与 Spec 双轴审查，记录结果。
4. [ ] 获得合并授权后按仓库流程收尾，推送并核验。

## 风险与回滚

推送 main 会同时发布其全部未推送祖先。操作前用 git fetch origin 和 git rev-list --left-right --count origin/main...main 复核。若不能快进则停止，不强推。需撤销时对本次提交逐项 git revert，保留既有历史。

## 验证

运行 git check-ignore -v .workbuddy/probe、git ls-files -- .workbuddy、git diff --check、本地 Markdown 链接检查、bash -n scripts/dev-desktop.sh、cargo test -p ueberneon-desktop --test docs_hygiene。合并前运行 cargo test -p ueberneon-desktop，合并后复跑并运行 cargo check。用 git push origin main 和 git ls-remote origin refs/heads/main 验证发布。

## 待拍板

确认上述方案并授权验证通过后快进合并、清理和推送完整 main。首次同步后本地领先 317 个提交，远端无独有提交（git rev-list --left-right --count origin/main...main，基线 aa6ab26）。
