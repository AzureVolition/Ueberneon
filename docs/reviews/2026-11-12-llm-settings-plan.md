# 计划评审：llm-settings（第五轮，收口）

- 计划：`docs/changes/2026-11-12-llm-settings.md`
- 范围：只审本轮声称改动的 6 处（`ignored: Vec<&'static str>` / `ConfigProblem` + `OpError` 拆分 /
  §4.4 env `base_url` 失败语义 / 清除后清空表单 / `llm_path` + `current_at` / §5 等价证据）。
  未改动段落不重跑；前四轮结论按计划 §12 视为已处理。
- 结论：**通过（0 blocker）**，3 concern / 2 suggestion —— 均不阻塞开工，但 concern 1-3 必须在计划里补一句话。

## A. 第四轮 blocker（`ignored_env: Option<KeyOrigin>` 装不下「文件赢 + env 只设了 `_MODEL`」）

**已清零。** `ignored: Vec<&'static str>`（§4.3 `:215`）在容量上覆盖任意「文件赢时被忽略的变量组合」，
后缀规则收敛成「非空就追加」（§4.2 `:143`），测试 9 断言 `ignored == ["UEBERNEON_LLM_MODEL"]` 并排除未设置的
（§7 `:418`），M5（`:441`）有对应手动项。这一条不再是 blocker。
留下的是**推导谓词**问题（下面 concern 1），不是容量问题。

## 发现

| # | 级别 | 位置 | 问题 | 依据 | 建议 |
|---|---|---|---|---|---|
| 1 | concern | §4.2 `:138`（`ignored` 定义）+ `:172` `set_var_names()` vs §4.2 表第 2 行 `:134` | `ignored` 的**谓词从「被忽略的」换成了「设置过的」**，于是它在 `source: Env(_)` 时必然非空：env 来源成立的前提就是 key 变量存在，`set_var_names()` 至少含 1 个名字。这与表第 2 行「`Env` 无后缀，因为没东西被忽略」和统一规则「非空就追加」直接冲突——`describe()` 会说「… · 环境变量 · 已忽略环境变量 UEBERNEON_LLM_API_KEY」，即「正在用」和「已忽略」同时成立。执行者只能临场选一种，且没有任何测试能发现选错 | 计划 `:134`、`:138`、`:143`、`:172`；`EnvView.key` 是 `Option` 且 `:110-111` 写明「连 key 都没有 → 未配置」 | `:138` 改一句：`ignored` = 在**文件权威（`source: File` 或 `problem: Some`）**时实际设置过的变量名；`resolve` 在 `source: Env(_)` 时把它置空（并在同一句承认「两个 key 变量同时存在时，被压过的 `OPENAI_API_KEY` 不报」这个已知代价） |
| 2 | concern | §7 #2 `describe_names_the_env_variable`（`:411`） | 这条验收标准**无法落成断言**：它要求「断言变量名」且步骤 2 就得上，可步骤 2 的 `describe()` 只有 env 一条路径，而表第 2 行给 env 来源的只有字面量「环境变量」（`:134`），任何变量名都不出现在输出里。断言只能改成断言 `source`，那测试名就名不副实；或者为了让测试绿而改文案——两条都不是计划写的意思 | 计划 `:411`、`:134`、`:220`（`ConfigSource::Env(KeyOrigin)`）、`:167`（`KeyOrigin::var_name`） | 二选一写死：① 改成 `env_source_names_the_key_variable`，断言 `source == ConfigSource::Env(KeyOrigin::UeberneonEnv)` + `KeyOrigin::UeberneonEnv.var_name()`（用 `var_name`，不靠 `describe` 文本）；② 若确实要文本证据，把「文件脏时忽略 env」的断言（#9）挪来承担，本条删除 |
| 3 | concern | §4.4 `:292` + `:294` 与 `ConfigProblem::BadBaseUrl`（`:194`） | 本轮新加「env 的 `base_url` 非法 → `ConfigProblem::BadBaseUrl`」之后，同一个变体有两个产生者（文件 / env），但类型里没有区分信息，而这两种情况下 `source` 都是 `None`、`describe()` 第 3 行只出 `short(p)` 短句。「接口地址非法」因此不告诉用户该改 `~/.ueberneon/llm.json` 还是 `.zshrc`——正是 §3-D「坏配置诚实」要避免的形态；对照 `Unreadable` / `Incomplete` 都带 `path` | 计划 `:292`、`:294`、`:194`、`:135` | `BadBaseUrl { value: String, from: BadUrlFrom }`，`enum BadUrlFrom { File(PathBuf), Env(&'static str) }`，`short()` 里带上文件路径或变量名（与第 3 行「细节在这里一次性给全」一致） |
| 4 | suggestion | §4.2 两出口表 `:123`「只作 `save_current`/`clear_current`/`merge_form` 的 `Err`」 | 类型是三个函数错误集的**并集**而非交集：`save_current(&LlmConfig)` 收到的是已校验的配置，`Rejected` 在它和 `clear_current` 上不可达，只有 `merge_form` 会产。所以「编译器保证」在配置状态那一维度成立，在这一维度仍靠文档，UI 侧会写出一个永不触发的 `Err(Rejected)` 分支，日后被 `_ =>` 收掉就吞掉真错误 | 计划 `:123`、`:249-252`、`:243` | 收一句即可：`save_current`/`clear_current` 返回 `Result<(), op::WriteError>`（或写明「只会是 `Write`，`Rejected` 分支标 `unreachable!`」），`merge_form` 返回 `Result<LlmConfig, RejectReason>` |
| 5 | suggestion | §4.5 刷新表 `:333`/`:334` 调 `current_at(self.llm_path)` vs §4.3 `:225` `current_at(&Path)` | 本轮同时引入 `llm_path: Option<PathBuf>` 与 `current_at(&Path)`，两处拼不上：执行者要么给 `current_at` 改成 `Option<&Path>`，要么在调用点 `as_deref().unwrap_or_else(default_path)` 而这条 `default_path` 调用又出现在 `current()` 之外的第二个位置，「路径解析只有一处」的说法就不再成立 | 计划 `:225`、`:232`、`:333` | `:225` 写成 `current_at(&Path)` + 另一个 `current_home() -> Result<Resolution, ConfigProblem>`（内部 `default_path` + `current_at`），UI 只调后者；或直接写明 `current_at(path: Option<&Path>)` 内部转 `default_path` |

## 核实过的现状

- **本轮新接口有代码落点**：`config` 四变量的当前读法确是 `crates/agent/src/scan.rs:41-56`（`UEBERNEON_LLM_API_KEY`→`OPENAI_API_KEY`，key 有 trim 判空 `:45`，另两个 `unwrap_or_else` 默认值），与 §4.2 `:107-110` 一致；§4.2 `:110` 已补「空串/纯空白视为没设」，第四轮报告 concern 2 已清。
- **搬家的前提成立**：`rg -n LlmConfig` 只命中 `crates/agent/src/scan.rs:34,40`（定义）与 `apps/desktop/src/app/mod.rs:31,475,995,1643,1718,1950,2571,2742`（1 import + 1 签名 + 7 调用点）；`crates/` 内无其它消费者、无再导出，与 §2.1 / §5 步骤 2 描述相符。
- **设置页现状属实**：`apps/desktop/src/app/pages/settings.rs:170-177` 仍是「模型」一行 `view.llm_label.unwrap_or("未配置…")` + 空 `div()`；§6 要求同步模块注释（`:1-5`）是必要的。
- **「cleared → 表单清空」有断言落点**：§4.4 `:298` 与测试 12（`:422`，断言 `parts` 全 `None`）互指，第四轮报告 concern 1 已清。
- **`EnvView::from_pairs` 使步骤 2 可测**：§4.3 `:171` 提供 `from_pairs`，§7 #1 `:410` 三条组合走它，§5 `:343-346` 明写 `cargo test -p ueberneon-agent` 只是编译门 —— 第四轮报告 #7 已清。
- **`ConfigProblem` / `OpError` 的边界本身站得住**：`resolve()` 可能产出的三类「无可用配置」（`NoHome` / `Unreadable` / `Incomplete`）都在 `ConfigProblem`；env 的 `base_url` 非法导致「没有可用配置」也确实属于配置状态而非操作结果，放 `ConfigProblem::BadBaseUrl` 成立（缺的是来源信息，见 concern 3；不是放错类型）。`merge_form` 的两种拒绝（`EmptyKey` / `BadBaseUrl`）是「刚才那次保存被拒」，放 `OpError` 成立，且与文件里的 `BadBaseUrl` 是两个不同类型、不混。
- **`ignored` 与 `ConfigSource::Env(KeyOrigin)` 不重复**：`KeyOrigin` 只回答「哪个 key 变量在用」，`ignored` 只在文件权威时有内容；两者值域**按设计**互斥，重复的是 `ignored` 的**推导来源**（见 concern 1），按 §4.2 `:138` 加一句过滤即可接受，不必改类型。
- **§7 无残留的已删类型**：通读 #1-#15 / #9b（`:410-433`），引用的 `ConfigProblem::{NoHome,Unreadable,Incomplete,BadBaseUrl}`、`OpError::{Write,Rejected}`、`RejectReason::{EmptyKey,BadBaseUrl}`、`parts`、`ignored`、`merge_form` 在 §4.3 里都存在；旧名 `Problem` / `Problem::message` / `SaveRejected` / `WriteFailed` 在本轮文本中已零命中。唯一对不上的是 #2 的断言（concern 2）。

## 无法判断

- **`Resolution::four_tail()`**（§4.3 `:221`）：全文除声明外没有定义、调用点或测试，语义无从核对。不是本轮引入，但实现时需要有人拍板它是什么——若已废弃，删掉比发明便宜。
- **M0-M11 谁跑**（D8 `:473`）仍是用户拍板项；不跑，`prd-v1-alignment.md` 那行只能 `🟡`。
