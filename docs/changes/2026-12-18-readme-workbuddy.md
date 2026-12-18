# 忽略 Agent 工具的本地目录并重写 README

## 目标与验收

- 在 .gitignore 明确列出根目录 /.workbuddy/、/.hallmark/、/.pi/、/.zcode/，保留 .gitignore:2–3、10、13 对 .reasonix/、.codegraph/、.archify/、.worktrees/ 的规则。不使用 .* 通配符，不忽略 .cargo/、.github/ 等工程目录。
- 用中文重写 README.md。让新用户能从克隆、启动走到导入第一份 PDF、阅读提问和保存概念。分别说明本地能力、模型配置、可选运行时、数据位置和备份范围。为开发者保留构建、测试、目录索引和设计文档链接。
- 审查通过后从主 checkout 快进合并，清理任务工作树与分支，验证主分支，普通推送 main 到 origin/main，核对两端提交 ID。

## 基线核对

基线 aa6ab26。.gitignore:1–13 列出本地目录规则，末项为 .worktrees/。README.md:42、57 仍描述旧的候选和提案流程。AGENTS.md:278–280 和 docs/product/capabilities-spec.md:165 规定 Agent 编辑后回到修改中，保存由用户确认。README.md:96 仅列本地数据目录，AGENTS.md:292–293 另列可位于库外的项目目录。工具链与启动参数依据 rust-toolchain.toml:2、scripts/dev-desktop.sh:18–20 核对。

## 范围与非目标

改 .gitignore、README.md 及本次变更和审查记录。另停止跟踪 .hallmark/log.json、.pi/agents/plan-review.md、.pi/settings.json、.zcode/plans/plan-sess_cef3ba47-ce23-4988-a6a4-677d1e902cd6.md（基线 aa6ab26 与 origin/main 的 git ls-tree -r 核对，共四个文件）。无 crate 变更、无迁移。不改应用行为，不删除本地文件，不提交密钥和用户配置，不推送其他分支或标签。

## 步骤

1. [x] 明确列出 Agent 目录，用 git rm --cached 仅从索引移除四个文件，验证规则并独立提交。
2. [x] 对照实现重写 README，核对链接、命令、平台依赖、模型设置和能力边界，独立提交。
3. [x] 按 aa6ab26 做 Standards 与 Spec 双轴审查，记录结果。
4. 按仓库流程收尾，推送并核验。执行结果以交付回执中的远端提交 ID 为准。

## 风险与回滚

忽略规则对已跟踪文件不生效。合并前将主 checkout 的四个文件保存到仓库外，核对未变动再快进，随后原路径恢复并逐一比对内容。推送后远端最新版本不再包含这些文件，历史版本保留，其他克隆拉取时可能移除这些文件。

推送 main 会同时发布其全部未推送祖先。操作前用 git fetch origin 和 git rev-list --left-right --count origin/main...main 复核。若不能快进则停止，不强推。需撤销时对本次提交逐项 git revert，保留既有历史。

## 验证

运行 git check-ignore -v 对所有目标目录和 .cargo/、.github/ 反例检查、git ls-files -- .workbuddy .hallmark .pi .zcode、git diff --check、本地 Markdown 链接检查、bash -n scripts/dev-desktop.sh、cargo test -p ueberneon-desktop --test docs_hygiene。合并前运行 cargo test -p ueberneon-desktop，合并后复跑并运行 cargo check。用 git push origin main 和 git ls-remote origin refs/heads/main 验证发布。

## 已确认

确认扩大忽略范围、停止跟踪并保留四份本地文件，授权验证通过后快进合并、清理和推送完整 main。首次同步后本地领先 317 个提交，远端无独有提交（git rev-list --left-right --count origin/main...main，基线 aa6ab26）。

第 1 步完成。新增四条根目录规则（.gitignore:16–19），四份原件已备份并逐一比对。八个 Agent 目录探针均被忽略，两个工程目录探针未被忽略，目标目录下跟踪文件为零。用户已确认实施、合并和推送。

第 2 步完成。README.md:11–57 说明启动、独立阅读、项目绑定、选文提问与保存。README.md:59–97 说明配置、依赖和备份，README.md:99–122 为开发及许可入口。两份启动和安装脚本语法通过，检查了 36 个本地链接（含 6 个页内锚点）以及 docs_hygiene。未启动窗口或操作真实模型。

第 3 步完成。双轴审查通过，记录见 docs/reviews/2026-12-18-readme-workbuddy.md。cargo check --workspace 通过，桌面端 417 项通过、4 项忽略，存储层 125 项通过。无实现偏差，不涉及应用代码和数据迁移。未验证图形界面、外部服务和未安装的质量工具。发布前已再次同步，远端仍无独有提交。其他克隆如有需要保留的本地 Agent 配置，建议拉取前备份。
