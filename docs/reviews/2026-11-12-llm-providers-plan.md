# 计划评审：llm-providers

- 计划：`docs/changes/2026-11-12-llm-providers.md`
- 第一轮结论（保留）：**需修改**（blocker 5 / concern 5 / suggestion 4）
- 第二轮（增量复审，保留）：**需修改**（blocker 2 / concern 5 / suggestion 1）
- 第三轮（增量复审，保留）：**需修改**（blocker 1 / concern 3 / suggestion 0）
- 第四轮结论：**通过**（blocker 0 / concern 2 / suggestion 2）

## 第四轮（增量复审）

本轮只改四处文字。逐条核对结果：

| # | 上轮条目 | 是否落地 | 正文位置 | 核对要点 |
|---|---|---|---|---|
| 1 | 三轮 blocker 1（`ignored` 规则漏掉 `Unreadable` / 迁移后 `Incomplete`） | **落地** | 计划 `:171-184`（判据框 + 「以下每一种都带 `ignored`」的穷举 + §9 `:327-331` 把 `corrupt_file_is_reported_and_does_not_fall_back_to_env` 列入「不需要改」） | 判据从「按 `providers` 是否为空」改成「按是否回落到 env」，`Unreadable`（:179）与迁移后 `Incomplete`（:179）**明文在列**；`describe()` 只在 `ignored` 非空时追加（`model.rs:345-346`），`resolve_from_env` 三处 `Vec::new()`（`model.rs:494/:523/:537`）正是仅有的回落分支 → 规则与代码自洽，无一处需要 `describe()` 让步。残 1 条见下 C1 |
| 2 | 三轮 concern 2（`NoRoutes` 文案指向破坏性动作） | **落地** | 计划 `:191-194` | 文案改为「先给某一档选好模型（用途行）再保存；要彻底清空请用『清除全部配置』」，并写死触发场景（删掉被两档共用的 provider：provider 在、route 空、按钮可用）。残 1 条见下 S2 |
| 3 | 三轮 concern 3（`selected` 初始值未定义） | **落地（定义 + 给了理由）** | 计划 `:129-133` | 「从磁盘建草稿时 = `providers` 里按文件顺序的第一个」，与 §4.0 的 `None` 语义衔接；代价见下 S1（理由不判别顺序，但已写明选择，不再需要实现者发挥） |
| 4 | 三轮 concern 4（§11 引用旧测试号） | **落地** | 计划 `:377` | 改为「测试 17（`saved_notice`）与 11b（两档全空拒绝）」；§9 里确有 11b（`:312`）与 17（`:315`），指涉成立 |

## 第三轮 blocker 是否清零

**清零。** 三轮 blocker 1 的唯一诉求是「规则文本要对每个不回落的 `ConfigProblem` 有位置，且不许让那条测试被改绿」。计划 `:177-181` 逐项列出（正常命中、`Unrouted`、`UnknownProvider`、`ProviderUnusable`、`BadBaseUrl{from:File}`、`Unreadable`、迁移后 `Incomplete`），`:181` 明文「不许改」，§9 `:328` 把该测试钉在「不需要改」清单里。两条要求都落到了正文，不再依赖实现时发挥。

## 发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| C1 | concern | §4.1 `:183` 「只有 `resolve_from_env` 那一支返回空 `ignored`（它现在是三处 `Vec::new()`）」 | 事实少算一处：`current_at` 在 `default_path` 失败时也返回空 `ignored`，且带 `ConfigProblem::NoHome`。按新判据的字面（没有回落到 env → `set_var_names()`），这一支**应当**带 `ignored`，而 `:177-181` 的穷举里没有 `NoHome`——实现者只能在「照规则加」和「照注释不动」之间临时选一个，正好是上轮同一个洞的残留（只是影响仅限无 HOME 的一行提示） | `apps/desktop/src/app/model.rs:547-561`（`problem: Some(problem)` + `ignored: Vec::new()`，:558）；`describe()` 会对这一支追加文案（:344-346）；计划 `:177-181` 穷举未含 `NoHome` | `:183` 改成「空 `ignored` 只有两处：`resolve_from_env` 的三条回落分支，以及路径无法确定（`NoHome`）的早退——后者 `config` 为空、也从未读过 env，保持空」；或把 `NoHome` 写进 `:177-181` 的穷举并同步改 `current_at`。二选一写死即可 |
| C2 | concern | §9 `:327-331`「不需要改」清单 | 只钉住了判据的一半。`ignored_lists_the_env_vars_actually_set`（`model.rs:938-951`）断言的正是**另一半**「回落到 env → `ignored` 为空」（`model.rs:948-950`），而它调用的是步骤 5 要删掉的 `resolve(FileRead, ...)`，因此既不在「不需要改」也不在「改写」清单里；删掉后「回落 → 空」在重构后没有任何断言落点，实现把 env 那一行也印上「已忽略环境变量」不会被测出来 | `model.rs:938-951`（`:948-950` 断言 `fallback.ignored.is_empty()`）；计划 `:183` 依赖这一不变量；§7 步骤 5「**删除旧 API**」；§9 测试 15 `ignored_env_vars_listed_per_purpose` 只覆盖非空一侧 | 在 §9 里给测试 15 补一句「含回落分支 → `ignored` 为空」，或把该断言并进测试 5（`empty_v2_file_falls_back_to_environment`），二者都只需一行断言 |
| S1 | suggestion | §4 `:131-133` | 「取 `providers[0]`，因为进设置页要能立刻看到并改一个 provider」——这个理由对任何非 `None` 的选择都成立，不判别顺序；两档都不指向 `providers[0]` 时，三个输入框里的地址与「来源」两行不一致，而 §5 约束 2 的安全前提正是「三框只由选中项驱动」 | 计划 `:131-133`；§5 `:218-221` 约束 2 | 一行改成 `routes[Chat].provider → routes[Extract].provider → providers[0] → None`（迁移后两者相同，行为不变）；不愿意改也可以，但把「可能显示未被任何用途使用的 provider」这句代价写进 §4 |
| S2 | suggestion | §4.2 `:191-194` | 文案方向已修，但没有任何断言：`NoRoutes` 的提示词是一句纯文案，若以后被改回「清除全部配置」，测试全绿 | §9 11b（`:312`）只断言拒绝，不断言 `short()` 文本 | 11b 里加一行 `assert!(RejectReason::NoRoutes.short().contains("设为"))`；不必新开测试 |

## 核实过的现状（本轮新增核对）

- 计划称「`describe()` 只在 `ignored` 非空时追加」→ `model.rs:344-346`，属实；无「`source: Env` 就清空」的代码，那条不变量由构造保证（`model.rs:317-322` 的注释 + `:494/:523/:537`）。
- 计划称「`ignored_env = env.set_var_names()`」→ `model.rs:425`，且 `set_var_names()` 只收实际设置过的变量（`:135-147`），属实。
- 计划称 `corrupt_file_is_reported_and_does_not_fall_back_to_env` 断言坏文件必须带 `ignored` → `model.rs:895-908`（`:904` 断言 `vec![ENV_API_KEY]`、`:907` 断言文案），属实，也已进 §9 的「不需要改」。
- 计划称「`Incomplete` 语义不变、一次报全」→ `model.rs:911-924` 现行测试即此语义，属实。
- 计划称 `default_path_refuses_without_home` 不需要改 → `model.rs:1055-1062` 只调 `default_path()`，不经过 `resolve`/`current_at`，属实（这也是 C1 影响面被限制在 `current_at` 早退的原因）。

## 无法判断

- N1–N9 手动清单仍未实跑（同前三轮），本轮不做判断。
- C1 的最终取舍（带 `ignored` 还是保持空）我没有倾向：两者都能自圆其说，只要计划写死一句；如果不写，实现者大概率保持 `Vec::new()`，那样 `:183` 的「只有 `resolve_from_env`」就是错的。
