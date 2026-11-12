# 计划评审：llm-routing-delta（v3.1）

- 计划：`docs/changes/2026-11-12-llm-routing-delta.md`
- 结论：**需修改**（blocker 4 / concern 1 / suggestion 0）

## 发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| 1 | blocker | 计划 §2.1（自动保存的失败语义） | `llm_busy` 期间自动保存会**静默不写盘**：拉取模型（10s 超时）/测试连接期间用户改的任何一项都只改内存，状态栏还在说「正在获取模型列表…」，没人知道没保存 | `apps/desktop/src/app/mod.rs:4543`（`save_model` 开头 `if self.llm_busy { return; }`，无任何提示）；`mod.rs:4453`、`mod.rs:4443` 设 busy | §2.1 增一条：`llm_busy` 时改动要么排队重试、要么状态栏明说「未保存：正在拉取模型」，禁止静默 return |
| 2 | blocker | 计划 §2.1「`Rejected` 不写盘，草稿留在内存继续编辑」 | 这个承诺被两个现有路径破掉：(a) 进设置页必 `reload_model`，把内存草稿换回磁盘 → 被拒的改动静默消失（现在没有保存按钮，用户再也看不到它）；(b) 拒绝理由是**字符串嗅探**成 Ok/Err，`NoEnabledTask`「至少给一档任务选好主模型…」不含「失败/不能/先给」→ 被拒的写盘显示为成功 | (a) `apps/desktop/src/app/shell/mod.rs:716` → `mod.rs:4212 refresh_model_form` → `mod.rs:4204 self.llm_draft = loaded.draft`；(b) `mod.rs:4563-4571` + `model.rs:1197` | §2.1 写死：拒绝时 `llm_result` 必须是 `Err`（按 `SaveFailure` 变体，不按文案），并在拒绝对话/来源行标「草稿未保存」；同时说明换页/切标签时草稿的下场（丢弃要提示） |
| 3 | blocker | 计划 §2.2 迁移段 | 自相矛盾且会导致**旧翻译路由静默丢数据**：迁移要读 `tasks.*.translation`，但同段又说「`translation*` 读时就丢」——`tasks` 就是按新 `TaskRoute` 反序列化的，字段删了读不到；且 `read_settings` 只认 `fast`/`advanced`，新的 `translate` 键落进 `_ => None` 被丢掉。配合「改动即保存」，下一次点击就把丢掉的翻译档写死进磁盘 | `apps/desktop/src/app/model.rs:982-990`（`TaskRoute`）、`model.rs:1395-1401`（`"fast"`/`"advanced"`/`_ => None`） | §2.2 明确新增一个**读盘用 DTO**（`TaskRouteDto { enabled, primary, translation, translation_enabled }`），迁移在 `read_settings` 里做，并加 `"translate"` 分支；§4 补一条「旧 v3 文件的 translation 迁移后仍在 `tasks.translate`」的往返断言 |
| 4 | blocker | 计划 §2.2「`resolve_translation` 退化成 `resolve_task(read, Translate, env)`」 | 这不是纯退化，是**行为变更**：今天文件缺失时翻译明确报「未配置翻译模型」，退化后 `resolve_task` 会走 `resolve_from_env`，于是只要 `.zshrc` 里有 key，翻译就开始用 env 里那个 chat 模型（没选过、没验证过）烧 token，且 `ignored` 语义也跟着变 | `model.rs:1651-1662`（Missing → `NoTranslationModel`，注释「env 里没有翻译模型这种东西」）vs `model.rs:1591`（Missing → `resolve_from_env`） | 计划里写清翻译档**没有 env 兜底**：要么 `resolve_task` 给 Translate 单独一条 Missing 分支，要么在设计上承认并写明这个改变（以及它对「不该开始烧 token」的既有约定了什么） |
| 5 | concern | 计划 §3 下拉弹层 | 两个弹层是**两个独立的 Option、没有任何互斥**：`editor_overlay` 还没关时下拉可以开着（或反之），`set_model_tab`/`close_model_editor` 只清 `llm_editor`；遮罩 `.occlude()` 会把下面还开着的下拉卡片吃掉点击，剩下的是一层关不掉/看不见的残留状态 | `mod.rs:4217-4221`（只清 `llm_editor`）、`mod.rs:4296-4300`、`pages/settings.rs:992`（backdrop `.occlude()`） | §3 加一句收口：打开任一弹层前先清另一个（`llm_select = None` / `llm_editor = None`），并把「点空白关下拉」写在同一个函数里；另外说明 `set_task_*` 这些只拿 `cx` 的 handler 要改成拿 `&mut Window`（`apply_model_parts` 签名 `mod.rs:4168`）才能保存后回填 |

## 核实过的现状

- **C（删能力）无 blocker**：全仓无 `deny_unknown_fields`（`rg` 无源码命中），旧文件的 `capabilities` 键会被忽略，不会反序列化报错；§4 测试 1 的断言成立。
- **C 的守卫**：`resolve_model` 只查 provider（启停/协议/key/base_url），**从不查 `model.enabled`**，`model.has(need)` 是唯一模型侧判据（`model.rs:1726-1790`）→ 删掉后确实无守卫，但 §5 已把「接受不校验」写成风险并给了理由，按非目标处理，不重复报。
- **A 的写盘路径**：`save_draft` 已经是「校验失败不写、原子写失败原文件不变」（`model.rs:1290-1345`），§2.1 的写盘部分属实。
- **D 的 window 依赖**：`apply_model_parts` / `reload_model` 确实要 `&mut Window`（`mod.rs:4168`、`mod.rs:4200`）；`set_task_primary` 目前只有 `cx`（`mod.rs:4504`）。

## 无法判断

- 旧 v3 文件在用户机器上的实际存量（有多少人配了 translation）：仓库内查不到，只能按「假设有人配过」设计迁移与测试。
