# 应用内模型配置：设置页可填、可测、可清

- 任务 slug：`llm-settings`
- 分支：`agent/llm-settings`
- worktree：`.worktrees/llm-settings`
- 日期：2026-11-12
- 状态：**已实现**（6 个 commit；`cargo test` 全绿；M0–M11 手动验证待跑，见 §13）
- 计划评审：`docs/reviews/2026-11-12-llm-settings-plan.md`（五轮增量；每轮 blocker 与处理见 §12）

---

## 1. 现状（代码核对结果）

「LLM 现在能用」只在一种条件下成立：**启动应用之前**在同一 shell 里
`export UEBERNEON_LLM_API_KEY=...`。除此之外没有任何入口。

| 事实 | 证据 |
|---|---|
| 配置只有一个来源：进程环境变量 | `crates/agent/src/scan.rs:42-56`（key 来自 `UEBERNEON_LLM_API_KEY` 或 `OPENAI_API_KEY`；`base_url` / `model` 缺省走 `unwrap_or_else` 默认值） |
| 每次动作重新 `from_env()`，所以「要重启」不是问题，**「没法改」才是** | 读 6 处：`apps/desktop/src/app/mod.rs:995,1643,1718,1950,2571,2742`；`llm_label` 字段在 `818`，写入 6 处：`995,1651,1726,1958,2579,2750` |
| 设置页只有一行只读文本 | `apps/desktop/src/app/pages/settings.rs:168-177`：`view.llm_label.unwrap_or("未配置（可继续阅读与手动整理）")` + 右侧空 `div()` |
| 引导文案指向环境变量 | `apps/desktop/src/app/mod.rs:4748-4753`（`"未配置模型（设置 UEBERNEON_LLM_API_KEY）"`）；另一处兜底 `4424` |
| provider 构造只有一处 | `apps/desktop/src/app/mod.rs:475-499`（`run_with_llm`），构造发生在 `runtime.block_on` 内（`484-495`） |
| 启动脚本不加载 `.env` | `scripts/dev-desktop.sh` 全文；`rg dotenv apps/desktop/src crates/` 零命中 |

`docs/prd-v1-alignment.md:328` 也把「Model Provider … env 配置」写成既成事实。
（`:478` 的「设置页的模型选择入口」属于 **UI-5-A 的 OCR 小节**，是 page-OCR 模型目录入口，
与本任务无关，本任务不改它的状态——见 §10。）

## 2. 根因（为什么是设计问题，不是漏一个输入框）

1. **配置的归属错位**：`LlmConfig` 定义在 `crates/agent/src/scan.rs`，但 `crates/agent`
   从未用过它（`rg LlmConfig crates/` 只命中定义处；`crates/agent/src/lib.rs` 无再导出）。
   agent 的 workflow 接收的是 `Arc<dyn llm::Provider>`。**配置是桌面应用的关注点，
   却住在一个被借用的知识抽取模块里**——它留在那儿，「谁保存/校验/呈现配置」就没有位置。
2. **`#[derive(Debug)]` 直接罩在含 `api_key: String` 的类型上**（`scan.rs:33`）。
   今天没人 `{:?}` 它所以没漏；做保存、写测试失败信息、`tracing::debug!` 时就会顺手打出来。
3. **没有「配置能不能用」的自检**：env 拼错一个字母，唯一反馈是任务失败时的 `HTTP 401`，
   而失败散落在 Agent 面板的「活动」页签里（`record_failure`，`app/mod.rs:3912-3922`）。

## 3. 目标与非目标

### 目标（验收面）

- **A. 能配**：设置页填 `接口地址` / `模型` / `API Key`，保存后**下一次 LLM 动作立即生效**，不需重启、不需 `export`。
- **B. 能测**：`测试连接` 用**表单里的值**（不是已保存的值）发一次最小请求；成功显示模型回话，失败显示服务端状态码与原样错误体。
- **C. 密钥不上屏、不落库、不进日志**：文件 0600，输入框默认打码，展示只给末四位。
- **D. 坏配置诚实**：说清「生效来源」与「为什么没生效」。
- **E. 与 env 的关系一条规则说完**（§4.2）。

### 非目标

- 多 profile / 供应商预设下拉 / 一键切换模型。
- 系统钥匙串（Keychain）：本轮用 0600 文件（代价记在 §9）。
- 重命名工作区的 `.app` 目录（牵动 page cache、crash.log、verify/math sidecar 与 `prefs.rs`）。
- page-OCR / 公式 OCR 的模型目录入口（`prd-v1-alignment.md:478` 的那笔债仍是债）。
- 按任务选不同模型、自定义流式输出、调整重试策略。
- 把配置写进 SQLite（`scan.rs:30-31` 已写明理由）。
- `base_url` 白名单 / SSRF 限制（今天 env 本来就能随便填，本轮不收紧，记在 §9）。

## 4. 方案

### 4.1 位置与路径：`$HOME/.ueberneon/llm.json`

```
~/.ueberneon/llm.json         # 本任务新增，0600
~/.ueberneon/settings.json    # 遗留 app 的设置，不动、不合并
~/.ueberneon/knowledge-os/    # 工作区（含 .app/ 缓存与 ui.json），不动
```

为什么是**机器级**而不是工作区里的 `.app/llm.json`：

1. `<workspace>/.app/` 装的是**可重建的派生数据与界面偏好**（`crates/storage/src/filesystem.rs:1-14`、
   `prefs.rs:6`、page cache、crash.log、math/verify sidecar）。删 `.app` 是合法的「清缓存」，
   不该顺手删掉凭证。
2. 目录名就是 `.ueberneon`：`$HOME/.ueberneon/` 已存在且正是这个语义
   （`crates/storage/src/filesystem.rs:38`、`src/settings.rs:104`）。不需要改任何既有路径，
   也不需要重命名 `.app`（重命名会得到 `~/.ueberneon/knowledge-os/.ueberneon/llm.json`，更难读）。
3. **不并进遗留的 `~/.ueberneon/settings.json`**：遗留 `src/settings.rs:134-150` 的 `save_inner`
   是「整个结构体重新序列化后覆盖写」，遗留 app 一保存设置就会把我们加的段**静默抹掉**。
4. key 是机器的凭证，不是工作区的内容（这条是**预期**，不是既成事实：多 profile 目前
   只有 `app/mod.rs:562-567` 的注释提到过）。

路径解析（**不引入 `UEBERNEON_LLM_CONFIG` 覆盖项**：测试不需要它，它自带一类新语义，见 §12-一轮 #3）：

```rust
fn default_path(home: Option<&Path>) -> Result<PathBuf, ConfigProblem>;  // 纯函数；home/.ueberneon/llm.json
```

`HOME` 缺失 → `ConfigProblem::NoHome`，不读不写。
（不用 `crates/storage/src/filesystem.rs:36-41` 那种 `HOME → /tmp` 兜底：把 API key 写进
`/tmp/.ueberneon/` 比不写更糟。）

目录：`create_dir_all`；**仅当本次新建**时 `set_permissions(0700)`，不改既有目录权限（与遗留数据共用）。

文件格式（`serde(default)`；**不引入 version**，见 §4.6）：

```json
{ "base_url": "https://api.openai.com/v1", "model": "gpt-4o-mini", "api_key": "sk-..." }
```

### 4.2 与 env 的优先级：一条规则

> **配置文件存在即为权威。**
> 能读、能解析、三字段齐全且 `base_url` 合法 → 用它，完全忽略 env。
> 存在但解析失败/不完整/`base_url` 非法 → **视为不可用并报出具体原因**，不回退 env。
> 不存在 → 看 env：`UEBERNEON_LLM_API_KEY`，再退 `OPENAI_API_KEY`；
> `base_url` 取 `UEBERNEON_LLM_BASE_URL`（缺省 `https://api.openai.com/v1`）；
> `model` 取 `UEBERNEON_LLM_MODEL`（缺省 `gpt-4o-mini`）。
> **空串 / 纯空白的变量一律视为「没设」**：今天只对 key 做了这层过滤（`scan.rs:42-45`），
> 而 `UEBERNEON_LLM_BASE_URL=""` 今天会原样成为空地址。搬家时顺手对齐成「视为缺失」，
> 这是有意的小幅收紧（否则一个空值会把默认值顶掉），也是步骤 2 唯一不回退旧行为的点，
> 在 M0 里显式验。
> 连 key 都没有 → 未配置。

为什么「文件优先」：用户抱怨的正是「配了不生效」。env 优先意味着 `.zshrc` 里一个陈年
`OPENAI_API_KEY` 会在用户填完表单后静默压过它——症状一样、更难查。
反过来，坏了就报错而不是偷偷用 env：用户会以为「我保存的值生效了」，实际跑的是另一个账号。

**文案只有两个出口，而且是两个类型**（评审三轮 #1 + 四轮 #1 的最终形态）：
把「操作失败」塞进 `Resolution` 的穷尽表，会让写失败/拒绝永远没有位置，
UI 侧必然长出第二套文案。所以**用类型把三个值域分开**，而不是靠文档约定：

| 类型 | 何时出现 | 文案方法 | 用在 |
|---|---|---|---|
| `ConfigProblem`（4 变体） | 只出现在 `Resolution.problem`，表示「当前没有可用配置」 | `short()` | 设置页来源行、状态栏、对话头部（`mod.rs:4424`、`4748`） |
| `WriteError { path, error }` | 只作 `save_current`/`clear_current` 的 `Err` | `message()` | 保存/清除的结果行 |
| `RejectReason`（2 变体） | 只作 `merge_form` 的 `Err`（表单校验不通过，根本没到写盘） | `message()` | 保存按钮的结果行 |
| `String` | `probe` 的错误（网络，不是配置状态） | —— | 测试连接的结果行 |

因为 `ConfigProblem` 里根本没有「写失败/被拒」，三个函数的错误类型也各不相交，
所以「哪类错误能进 `Resolution`」是**编译器保证的**，不需要注释+测试去守一条容易漂移的不变量。
（评审五轮 suggestion：早期版把 `WriteError` 与 `RejectReason` 合成一个 `OpError`，
会让 `save_current` 返回一个永远不可能是 `Rejected` 的 `Result`——多一个永不触发的分支。）

`describe()` 的规则（4 种情形 + 1 条统一后缀，**不许再加行**）：

| 情形 | 主体 | 后缀 |
|---|---|---|
| `source: File(_)`，无 problem | `<model> · <host> · 文件` | 若 `ignored` 非空：`· 已忽略环境变量 <names>` |
| `source: Env(origin)`，无 problem | `<model> · <host> · 环境变量 <origin 的变量名>` | 无（env 正在生效，没有东西被忽略） |
| `source: None`，`problem: Some(p)` | `ConfigProblem::short(p)`（4 个变体各有固定短句） | 同上 + `· 见设置 → 模型` |
| `source: None`，`problem: None` | `未配置模型` | 同上 |

- `ignored: Vec<&'static str>` 装的是**实际设置过的环境变量名**（`UEBERNEON_LLM_API_KEY` /
  `OPENAI_API_KEY` / `UEBERNEON_LLM_BASE_URL` / `UEBERNEON_LLM_MODEL`），由 `EnvView` 的字段推导。
  用「变量名列表」而不是「key 的来源枚举」是因为：**文件赢的时候，被忽略的不只是 key**——
  `export UEBERNEON_LLM_MODEL=xxx` 同样被忽略（评审四轮 blocker）。
- **但 `source: Env(_)` 时 `ignored` 强制为空**（评审五轮 concern：谓词是「设置过的」，
  不置空就会打印「环境变量 · 已忽略环境变量 …」这种自相矛盾的来源行）。
  **代价写明**：两个 key 变量同时存在时（`UEBERNEON_LLM_API_KEY` 胜、`OPENAI_API_KEY` 被它覆盖），
  后者不报告——用户改了一个不生效的变量时，只能从 README 的优先级说明里得知。
- 后缀是**统一规则**：`ignored` 非空就追加，不逐行特判。「文件好 + `.zshrc` 里有 `OPENAI_API_KEY`」
  这种最常见的组合因此有位置（评审三轮 #2）。
- `ConfigProblem::short()` 只出短句；细节（path / 变量名 / 列表）也在这一处一次给全；
  `WriteError::message()` / `RejectReason::message()` 出可操作整句。三份都不重复拼。

### 4.3 数据结构与代码落点

**搬家**：删掉 `crates/agent/src/scan.rs:28-68` 的 `LlmConfig` / `from_env` / `host_of`
（无 crate 内消费者、无再导出），新增 `apps/desktop/src/app/model.rs`。

> **实现偏差（步骤 2，已核实）**：文件叫 `model.rs` 而不是 `llm.rs`——模块 `llm` 会遮蔽同名的
> 外部 crate `llm`（`app/mod.rs` 里 `llm::Provider` / `llm::build_openai_compatible_provider`
> 会立刻报 E0405/E0425）。模块内类型名仍是 `LlmConfig`。

```rust
pub struct LlmConfig { base_url: String, model: String, api_key: String }  // 手写 Debug：key 打码

/// 只有 env 有「变量名」这回事（评审三轮：KeyOrigin::File 没有产生者，已删）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOrigin { UeberneonEnv, OpenAiEnv }
impl KeyOrigin { pub fn var_name(self) -> &'static str; }

#[derive(Default)]
pub struct EnvView {                       // 纯值
    pub key: Option<(KeyOrigin, String)>,
    pub base_url: Option<String>,
    pub model: Option<String>,
}
impl EnvView {
    /// 唯一可测的构造入口（给定 pairs）；`from_process` 只是把 `std::env` 读成 pairs 的三行包装。
    /// 评审四轮 concern：没有这个口子，步骤 2 的「等价」只能靠 M0 手动项。
    pub fn from_pairs(pairs: &[(&str, String)]) -> Self;
    pub fn from_process() -> Self;
    /// 实际设置过哪些变量（给 `Resolution.ignored` 用）
    pub fn set_var_names(&self) -> Vec<&'static str>;
}

#[derive(Default, Clone)]
pub struct ConfigParts {                   // 可能残缺的一组值，也是界面回填的唯一来源
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
}

pub enum FileRead {
    Missing,
    Unreadable { path: PathBuf, error: String },   // 读不了 / JSON 坏：没有任何可信字段
    Loaded { parts: ConfigParts },                 // 解析成功；缺字段由 resolve 判
}

/// 只描述「现在没有可用配置」，所以只进 `Resolution.problem`
pub enum ConfigProblem {
    NoHome,
    Unreadable { path: PathBuf, error: String },
    Incomplete { path: PathBuf, fields: Vec<&'static str> },   // 一次报全
    /// 带来源：否则用户不知道去改 llm.json 还是 .zshrc（评审五轮 concern）
    BadBaseUrl { value: String, from: BadUrlFrom },
}
impl ConfigProblem { pub fn short(&self) -> String; }

pub enum BadUrlFrom { File(PathBuf), Env(&'static str) }

/// 只描述「写盘失败」，所以只作 save/clear 的 `Err`（永远不进 `Resolution`）
pub struct WriteError { pub path: PathBuf, pub error: String }
impl WriteError { pub fn message(&self) -> String; }

/// 只描述「表单校验不过」，只作 `merge_form` 的 `Err`（枚举而不是字符串：测试可证伪）
pub enum RejectReason { EmptyKey, BadBaseUrl }
impl RejectReason { pub fn message(&self) -> String; }

pub enum ConfigSource { File(PathBuf), Env(KeyOrigin), None }

pub struct Resolution {
    pub config: Option<LlmConfig>,
    pub source: ConfigSource,
    pub parts: ConfigParts,                     // 回填表单只读这里
    pub problem: Option<ConfigProblem>,         // config 为 None 时的唯一解释
    pub ignored: Vec<&'static str>,             // 文件权威时被忽略的 env 变量名（可为空）
}
impl Resolution { pub fn describe(&self) -> String; pub fn four_tail(&self) -> Option<String>; }
```

三层，纯逻辑 / 文件 IO / 网络分开：

| 层 | 内容 | 碰网络/磁盘 |
|---|---|---|
| 纯 | `resolve(FileRead, EnvView) -> Resolution`（步骤 2 先只有 `resolve(&EnvView)`，`FileRead` 在步骤 3 接上）、`ConfigProblem::short`、`WriteError::message`、`RejectReason::message`、`describe`、`default_path(home)`、`normalize_base_url`、`merge_form(&FormValues, &ConfigParts) -> Result<LlmConfig, RejectReason>`、`probe_request()` | 否 |
| 文件 IO | `current_at(path: Option<&Path>) -> Resolution`（`None` → `default_path()`；**唯一入口**，`current()` 是它的 `None` 包装）、`read(path)`、`save_current(&LlmConfig)` / `clear_current()`（UI 用）、`save(&Path, &LlmConfig)` / `clear(&Path)`（测试用） | 本地文件 |
| 网络 | `provider_for(&LlmConfig) -> Result<Box<dyn llm::Provider>>`、`probe(&LlmConfig) -> Result<String, String>` | 是 |

`probe` 的错误**不经过任何配置类型**：它是 `ProviderError` 的 `Display` 或超时文案，
与「配置状态」无关（评审四轮 b2）。

**`WorkspaceView` 持一个 `llm_path: Option<PathBuf>`**（`None` = 用 `default_path()`），
UI 测试注入临时路径后调 `current_at`——否则 `apply_tab` 进设置页时读的是真实 `$HOME`，
开发机上有 `llm.json` 就会渗进 UI 测试（评审四轮 suggestion）。

**六个调用点只调 `model::current()`**（`WorkspaceView::llm_config(cx)` 一处包装）；`resolve()` 只给测试用。

**表单合并规则是纯逻辑，不在 UI 里**（评审三轮 #4：写成 UI 层就没有测试落点）：

```rust
pub struct FormValues { pub base_url: String, pub model: String, pub api_key: String }
/// 空 key + 已有 key → 沿用 `stored.api_key`；空 key + 无旧 key → `RejectReason::EmptyKey`；
/// base_url 非法 → `RejectReason::BadBaseUrl`。**这条注释不能被当成 bug 删掉。**
pub fn merge_form(form: &FormValues, stored: &ConfigParts) -> Result<LlmConfig, RejectReason>;
```

**写入口分两层**（UI 只碰上层，路径解析只有 `default_path()` 一处）：

```rust
pub fn save_current(cfg: &LlmConfig) -> Result<(), WriteError>;
pub fn clear_current() -> Result<(), WriteError>;          // 文件本来不存在也算 Ok
pub fn save(path: &Path, cfg: &LlmConfig) -> Result<(), WriteError>;   // 只给测试
pub fn clear(path: &Path) -> Result<(), WriteError>;                   // 只给测试
```

**`save` 的原子写 6 步写死**（不只是写在 §9 风险表里）：

1. 父目录 `create_dir_all`；**仅当本次新建**时 `set_permissions(0700)`；
2. 临时名带 pid + 单调计数（`llm.json.<pid>.<n>.tmp`），不用固定 `.tmp`；
3. 写入后 `file.sync_all()`；
4. `rename` 覆盖目标；
5. `rename` 成功后 fsync 父目录；
6. 任一步失败：删临时文件、返回 `WriteError`，**目标文件保持原内容**。

**`provider_for` 只能在 tokio runtime 内调用**（`reqwest` 需要 reactor，GPUI executor 不是 tokio；
`app/mod.rs:469-474` 的注释已写死）。`run_with_llm` 改成调它，构造点仍唯一；`probe` 照抄
`run_with_llm` 的结构：自建 current-thread runtime，在 `block_on` 里构造 provider 并取首块。

**`probe` 取第一个 `Chunk::Text`** 即返回，其余丢弃；没有 Text 块返回「模型未返回文本」。
（`Provider` 只有 `stream()`，没有 `complete()`——`src/llm/src/provider.rs:14-17`。）

**请求构造抽成纯函数** `probe_request() -> llm::Request`（一条 user 消息、`max_tokens` 很小、
`tools` 空、`temperature` 0）。理由：`llm::Request` **没有 `model` 字段**
（`src/llm/src/provider.rs:66-72`；model 是 provider 的构造参数 `src/llm/src/lib.rs:23-31`），
所以「用的是配置里的 model」由 `provider_for(&config)` 保证，归 §8 M2/M3 手动覆盖，不为此加 seam。

**`probe` 的超时**：重试在 provider 内部（`src/llm/src/openai/stream.rs:47` →
`retry::send_with_retry`，最多 10 次、退避上限 15s，`src/llm/src/retry.rs:5-31`），
**无法按调用关闭**。用 `tokio::time::timeout(10s, …)` 包住整个 probe；超时返回
「测试连接超时（>10 秒）：服务端可能在限流或重试」。401 不在可重试状态码里，所以
最常见的「key 填错」会立刻拿到 `HTTP 401: <body>`。

### 4.4 失败语义（写死）

| 情况 | 行为 |
|---|---|
| `HOME` 定位不到 | `ConfigProblem::NoHome`；不读写文件；动作不发起请求；设置页的保存/清除按钮置灰并提示 |
| 文件不存在、env 也没有 key | `source: None`、`problem: None`（**「未配置」不是 `ConfigProblem`**，它是 `config/source/problem` 全空的唯一状态）；动作不发起请求，`status` 用 `describe()` |
| 文件 JSON 坏 / 读失败 | `ConfigProblem::Unreadable`，**不回退 env**，不发起请求；若 env 有变量则 `ignored` 让 `describe()` 写明「已忽略环境变量 <names>」 |
| 文件缺字段 | `ConfigProblem::Incomplete{fields}`（一次报全），不回退 env；已解析字段在 `parts` 里，用于回填 |
| 坏的 JSON 时表单 | **不回填也不清空**：回填规则统一为「进设置页时，`parts` 里有的字段回填，`None` 的字段保留用户当前输入」（上一版「回填」与「不清空」看起来互斥，现在是一条规则） |
| env 只配了 key / 只配了某一个变量 | env 生效，缺的字段用默认值（§4.2）。缺这条会让存量用户从「能跑」变「未配置」 |
| env 里的 `UEBERNEON_LLM_BASE_URL` 非法 | `ConfigProblem::BadBaseUrl{from: Env("UEBERNEON_LLM_BASE_URL")}`，不发起请求。**这是相对今天的小幅收紧**：今天那个值会被直接丢给 reqwest，在请求时才报错 |
| 文件缺 `base_url`/`model` 时为什么不用默认值 | 文件由本任务写入、三字段总是齐；缺字段只可能是手改出错，用默认值会把错掩盖成「跑起来了但模型不对」 |
| 文件里的 `base_url` 非法 | `ConfigProblem::BadBaseUrl{from: File(path)}`，不回退 env |
| 保存时 `base_url` 非法 / key 为空且无旧 key | `RejectReason::BadBaseUrl` / `RejectReason::EmptyKey` |
| 保存失败（无权限等） | `WriteError`；**不动内存状态、不清空表单、不更新来源行**；原文件内容不变 |
| 清除失败 | `WriteError`；界面仍显示旧来源（不假装已清除） |
| 清除成功 | 输入框清空（`parts` 全 `None` → 回填规则清空）、来源行回到未配置/env |
| 测试连接失败 / 超时 | 结果行显示 `probe` 的 `Err(String)`（`ProviderError` 的 `Display` 或超时文案），**不经任何配置类型**、不改配置、不写盘；10 秒后超时且按钮恢复可用 |
| 0600 设置失败（非 unix） | 打日志继续；`cfg(unix)` 之外不假装修好（§9） |
| 别处改了文件（手改 / 另一个窗口） | 来源行在**下一次动作**时刷新；表单在**下次进入设置页**时回填（§4.5）。本轮不做文件监听与跨窗口广播 |

### 4.5 设置页形态与刷新

把 `pages/settings.rs:168-177` 的「模型」行扩成一个子区块：

```
模型
 ├ 来源         gpt-4o-mini · api.openai.com · 文件   （或 ConfigProblem::short + 「已忽略环境变量 <names>」）
 ├ 接口地址     [ https://api.openai.com/v1            ]
 ├ 模型         [ gpt-4o-mini                          ]
 ├ API Key      [ ••••••••••••  ]  👁   占位符：已保存 sk-…4f2a，留空表示不修改
 └              [测试连接] [保存] [清除配置]      WriteError / RejectReason / probe 的 Err(String) / 模型回话在右侧
```

- **回填规则只有一条**（所有入口共用）：`parts` 里 `Some` 的字段 → 写入输入框；
  `None` 的字段 → **保留用户当前输入**。因此「文件坏」不会把用户刚敲的内容抹掉。
- **唯一例外：清除成功 → 三个输入框显式置空**（不是靠 `parts` 全空推导出来的，
  而是这个动作自己的后置效果）。理由：否则来源行写「未配置模型」、下面输入框还留着旧网关地址，
  用户会以为它还生效（评审五轮 concern 1）。
- 「保存/清除失败」则按统一规则刷（保留用户输入）：失败不清空、不覆盖。

- **遮罩必须真的遮**：`content_type(InputContentType::Password)` 只是语义/无障碍提示，
  **不改变渲染**（`gpui-component-0.9.1/src/input/input.rs:349-353`）。真正的开关是
  `InputState::new(window, cx).masked(true)`（`gpui-base-0.9.1/src/input/base/state.rs:12621`；
  运行期 `set_masked` 在 `:12627`）。`content_type(Password)` 保留（密码管理器），
  `mask_toggle()` 只负责那只眼睛。
- **key 不回填明文**：文件里有 key 时输入框留空，占位符给末四位；
  `merge_form`（§4.3）负责「留空 = 不修改」，UI 只负责把三个字符串交过去。
- **谁来刷新表单（写死，评审三轮 #3）**：回填 `InputState` 需要 `&mut Window`
  （`set_value` / `set_placeholder`：`gpui-base state.rs:1281`、`1232`），而 5 个 LLM 动作点
  的签名是 `(&mut self, cx)`、设置页 `render` 只有 `&WorkspaceView`。所以：

  | 时机 | 做什么 | 有没有 window |
  |---|---|---|
  | `WorkspaceView::new` | `self.llm = current_at(self.llm_path.as_deref())`；按 `parts` 建三个 `InputState` 的初值（`default_value`） | 有（构造参数） |
  | **进入设置页** | **收口在 `apply_tab` 的 `TabKind::Settings` 分支**（`shell/mod.rs:699-713` 现在是空分支）：`self.llm = current_at(self.llm_path.as_deref())` + 按回填规则填三个输入框 | **有** —— `apply_tab(&mut self, ix, window, cx)` |
  | 保存 / 清除（点击回调） | `merge_form` → `save_current`/`clear_current` → `self.llm = current_at(..)` → 按回填规则刷 | 有 |
  | 5 个 LLM 动作点 | 只 `self.llm = current_at(..)`（更新来源行），**不碰输入框** | 无（因此不碰） |
  | 渲染 | 只读 `self.llm`，**不读盘** | —— |

  为什么必须选 `apply_tab` 而不是 `go_to`（评审四轮 b1）：`go_to(Settings)`（`shell/mod.rs:155`）
  先 `open_kind` → `open_tab` → `apply_tab`；而**从另一个标签切到设置标签**走
  `activate_tab`（`shell/mod.rs:648`，由 tab 条点击 `shell/tabs.rs:147` 触发）→ `apply_tab`，
  **不经过 `go_to`**（点当前已激活的标签会提前 return，所以手动验要用「切走再切回」）；
  启动 restore 也落 `apply_tab`。三条路只汇合在 `apply_tab`，只改 `go_to` 会漏掉切标签这条最常见的路。

  取舍：进页会**无条件覆盖用户尚未保存的输入**（`parts` 里 `Some` 的字段被文件值盖掉）。
  这是选「进页刷新」的代价，记在 D7；不想被覆盖就不要离开设置页。

- 三个动作都有进行中标记，期间按钮禁用；网络请求照 `start_scan` 的写法
  （`app/mod.rs:1626-1690`：`cx.spawn` + `background_spawn` + 任务内建 tokio runtime）。
- **必须存任务句柄**：`probe_task: Option<gpui::Task<()>>`。丢弃 `Task` 会取消任务
  （`gpui-pre-scheduler-0.3.12/src/executor.rs:609`），被取消的 future 不跑完成回调，
  `llm_testing` 会永久卡在 true、按钮永久禁用。
- 测试连接**不写 `failures`**：那是「后台任务静默失败」的账本（`app/mod.rs:3912`），
  用户正盯着结果行，写进去只会污染概览的「需要处理」。

### 4.6 兼容与演进

- `llm.json` **不引入 version**；**新增字段一律 `#[serde(default)]`，缺字段按缺处理**；
  **不得**把新字段设为必填。否则将来加一个必填字段，所有存量文件立刻变成「坏配置」，
  而按 §4.2 又不回退 env——一次自伤。
- 未知字段忽略（不加 `deny_unknown_fields`）：手写多余键不该让整份配置报废。

## 5. 计划步骤（每步一个 commit）

| # | 步骤 | 可核对的产物 |
|---|---|---|
| 1 | `docs(scope)`: 本文件 + 评审报告 | 本文件、`docs/reviews/2026-11-12-llm-settings-plan.md` |
| 2 | `refactor(desktop)`: `LlmConfig` 搬到 `apps/desktop/src/app/model.rs`（见 §4.3 偏差注）；`current()` 只读 env（含 §4.2 的默认值与空值语义）；手写 `Debug` 打码；6 读 5 写点改为 `model::current()` / `describe()` | 测试 1-3（§7）；`rg LlmConfig crates/` 零命中；**M0(a)(b)** 手动验 env 的三个变量与两种 key 来源仍生效 |
| 3 | `feat(desktop)`: 文件配置（`default_path` / `read` / `save_current` / `clear_current`）+ 优先级 + 0600 + 原子写 + `ConfigProblem` / `WriteError` / `RejectReason` | 测试 4-13 |
| 4 | `feat(desktop)`: `provider_for` 抽取 + `probe`（`probe_request()` + 10s 超时） | 测试 14 |
| 5 | `feat(desktop)`: 设置页表单（`masked(true)`）+ 三动作 + `probe_task` + 来源展示 + 进页刷新 | §8 手动清单 |
| 6 | `docs`: 同步 `README.md` / `docs/prd-v1-alignment.md` / `AGENTS.md` | 见 §10 |

步骤 2 只做搬家与等价化，**不引入任何文件逻辑**；它的「等价」由测试 1-3（走 `EnvView::from_pairs`，
覆盖 `scan.rs:46-56` 的三种 env 组合）+ M0 证明，不是一句形容词。
注意：`cargo test -p ueberneon-agent` 在这里**只是一个编译门**（该 crate 对 `LlmConfig` 零依赖，
9 个 `mod tests` 无一引用），不能当作等价证据（已核实）。

## 6. 涉及文件

新增：

- `apps/desktop/src/app/model.rs`
- `docs/reviews/2026-11-12-llm-settings-plan.md`

修改：

- `crates/agent/src/scan.rs`：删 `LlmConfig` / `from_env` / `host_of`（28-68 行）
- `apps/desktop/src/app/mod.rs`：
  - 字段：`llm_label: Option<String>`（818）→ `llm: llm::Resolution`；新增
    `llm_base_url` / `llm_model` / `llm_api_key`（三个 `Entity<InputState>`）、
    `llm_busy: bool`、`llm_result: Option<Result<String, String>>`、`llm_path: Option<PathBuf>`（`None` = `default_path()`；测试注入临时路径）、
    `probe_task: Option<gpui::Task<()>>`
  - 6 处读（995/1643/1718/1950/2571/2742）与 6 处写（995/1651/1726/1958/2579/2750）
  - `run_with_llm`（475-499）改用 `llm::provider_for`
  - 4424 / 4748-4753 文案改用 `describe()`
- `apps/desktop/src/app/pages/settings.rs`：模型子区块 + **更新模块注释（1-5 行，
  「模型与索引配置还没有可写的接口」做完就不成立了）**
- `apps/desktop/src/app/shell/mod.rs`：`apply_tab` 的 `TabKind::Settings` 分支（699-713）
  新增刷新（来源行 + 三个输入框），这是手改文件后唯一的刷新入口
- 依赖表：测试**不新增**（用 `std::env::temp_dir()` + `ueberneon_storage::Store::next_id`，
  与既有 `ui_tests::ui()` 一致）。**实现偏差（步骤 4）**：`apps/desktop` 加了
  `futures = { workspace = true }`——`Provider` 只有 `stream()`，排空流要 `StreamExt`；
  workspace 里本来就有这个依赖，不引入新 crate。

数据库：**无 migration、无表结构变化**。

## 7. 测试（全部在 `apps/desktop/src/app/model.rs` 的 `mod tests`；路径由调用方传入，不读 `std::env`）

不引入 `tempfile`（`apps/desktop` 的 `[dev-dependencies]` 只有 `gpui`）；**不写进程级 env**
（edition 2024 下 `std::env::set_var` 是 `unsafe`，且 `cargo test` 并行会互相污染）。

| # | 测试 | 步骤 |
|---|---|---|
| 1 | `env_only_matches_today`（走 `EnvView::from_pairs`：只有 key → 默认 base_url/model；只有 `UEBERNEON_LLM_BASE_URL` → 默认 model；只有 `UEBERNEON_LLM_MODEL` → 默认 base_url。三条断言就是 `scan.rs:46-56` 的三种组合） | 2 |
| 2 | `describe_names_the_env_variable`（断言 `source == ConfigSource::Env(KeyOrigin::UeberneonEnv)`，
   并断言 `KeyOrigin::var_name()` 返回 `"UEBERNEON_LLM_API_KEY"`；**不靠 `describe()` 的文案**——
   来源行里 env 情形只有一个「环境变量」字样，文案里本来就没有变量名） | 2 |
| 3 | `debug_redacts_the_key`（`format!("{cfg:?}")` 不含原 key，含 `sk-…` 形式） | 2 |
| 4 | `file_config_wins_over_environment` | 3 |
| 5 | `missing_file_falls_back_to_environment` | 3 |
| 6 | `corrupt_file_is_reported_and_does_not_fall_back_to_env`（同时断言 `ignored` 非空且含变量名） | 3 |
| 7 | `incomplete_file_reports_all_missing_fields`（一次报全，`ConfigProblem::Incomplete.fields`） | 3 |
| 8 | `incomplete_file_still_backfills_from_parts`（`resolve(Loaded{parts}).parts` 有效） | 3 |
| 9 | `ignored_lists_the_env_vars_actually_set`（文件生效 + 只设了 `UEBERNEON_LLM_MODEL` → `ignored == ["UEBERNEON_LLM_MODEL"]`，后缀出现；未设置的不出现） | 3 |
| 9b | `env_bad_base_url_is_reported`（`UEBERNEON_LLM_BASE_URL=foo` → `ConfigProblem::BadBaseUrl{from: Env(_)}`，不发请求） | 3 |
| 10 | `save_then_read_roundtrips`；`saved_file_is_0600`（`#[cfg(unix)]`：`mode() & 0o777 == 0o600`） | 3 |
| 11 | `save_failure_leaves_the_original_intact_and_returns_write_error` | 3 |
| 12 | `clear_returns_ok_and_read_becomes_missing`（并断言之后的 `parts` 全 `None`：回填规则因此清空输入框） | 3 |
| 13 | `merge_form` 三条：空 key + 旧 key → 沿用；空 key + 无旧 key → `RejectReason::EmptyKey`；非法 base_url → `RejectReason::BadBaseUrl` | 3 |
| 14 | `probe_request_is_small_and_well_formed`（`messages` 非空、`tools` 空、`max_tokens` 有上界；**不断言 model**） | 4 |
| 15 | `default_path_refuses_without_home`；`base_url_is_trimmed_and_must_be_http` | 3 |

不做、并写明原因：

- `probe` 的端到端网络测试（无网/无 key 环境不稳定）→ §8 M2/M3 手动覆盖。
- 「保存失败不改 View 状态」的 View 级断言（需真实窗口 + 只读目录，收益低于成本）→
  文件层由 #11 覆盖，界面层由 **§8 M11** 覆盖。
- `describe()` 不含 key 的断言：所有文案里根本没有 key，写了也恒真，只有 `Debug` 打码值得测（#3）。

## 8. 验证命令与手动验证

```bash
cd /Users/linjiageng/code/rust/ueberneon/.worktrees/llm-settings
cargo fmt -p ueberneon-desktop
cargo check -p ueberneon-agent && cargo test -p ueberneon-agent
cargo test  -p ueberneon-desktop
cargo check -p ueberneon          # 旧代码回归（本任务不动 src/）
```

手动（`scripts/dev-desktop.sh`，需要真实 key）：

- **M0**（步骤 2 的等价性，与文件功能无关）不建配置文件，分别验证：
  （a）只 `export UEBERNEON_LLM_API_KEY=…` → 扫描成功；（b）再加 `UEBERNEON_LLM_BASE_URL` + `UEBERNEON_LLM_MODEL`
  指向自建网关 → 扫描仍成功、来源行显示该 host 与模型（今天生效的能力，不能在搬家时静默丢掉）。
- **M1** 空配置启动 → 来源行指出未配置；扫描提示指向 设置 → 模型（不再提 `export`）。
- **M2** 填错 key → 测试连接显示 `HTTP 401: ...`；保存后扫描失败的说明与之一致。
- **M3** 填对 key → 测试连接显示模型回话；保存后不重启直接扫描成功；`ls -l ~/.ueberneon/llm.json` 为 `-rw-------`。
- **M4** 保存后重启 → 来源行显示「文件」，接口地址/模型已回填，key 框为空且占位符给出末四位。
- **M5** 文件存在时 `export UEBERNEON_LLM_MODEL=xxx` 后重启 → 仍用文件里的模型，来源行带「已忽略环境变量」。
- **M6** 手改 `llm.json` 成 `{"base_url": 1}` → **离开再进入设置页**，来源行/结果行报解析失败并写明环境变量被忽略；扫描直接提示该错误而不发请求。
- **M7** 手改 `llm.json` 删掉 `model` → 进设置页报「缺 model」，且接口地址已回填（验证 §4.5 的进页刷新）。
- **M8** 「清除配置」→ 来源行回到未配置（env 存在则显示环境变量来源），**三个输入框同时清空**。
- **M9 打码**：填 key 时输入框显示圆点，点眼睛才显示。
- **M10 超时**：接口地址填 `https://10.255.255.1/v1` → 约 10 秒后返回超时文案，按钮恢复可用。
- **M11 保存失败**：`chmod 0444 ~/.ueberneon/llm.json` 后点保存 → 显示 `WriteError` 的文案、表单内容与来源行不变；`chmod 0644` 复原后可保存成功。

## 9. 风险与回滚

| 风险 | 影响 | 对策 |
|---|---|---|
| 优先级与用户预期不符（env 优先派） | 「配了不生效」换个方向重演 | 来源行永不隐藏；M5 是显式检查项 |
| 明文 key 落盘 | 同机其它进程/备份可读 | 0600；新建目录 0700（既有目录不改，与遗留数据共用）；不落 SQLite。**明确代价**：不做 Keychain，不承诺「防同机读取」 |
| 非 unix 无权限位 | Windows 上等同明文 | macOS 优先（PDFium/GPUI）；`cfg(unix)` 外只打日志 |
| `HOME` 缺失 | 旧路径会退到 `/tmp` 落明文 | 本模块直接拒绝（`NoHome`），不写不读；按钮置灰 |
| `base_url` 可填任意 host（含内网） | probe 会向该地址发请求 | 与今天 env 能力等价，不收紧；已知行为 |
| 搬家时漏改调用点 | 编译期报错 | 步骤 2 独立 commit + 全量 `cargo check` |
| `probe` 与任务用不同客户端构造 | 测通、任务失败 | 共用 `llm::provider_for` |
| 表单与文件分叉（保存失败仍改内存） | 显示已保存、实际没存 | §4.4 + 测试 #11 + M11 |
| 手改文件后界面陈旧 | 显示 A、实际用 B，此时保存会写回陈旧值 | 进设置页即刷新（§4.5）+ M6/M7；本轮不监听文件 |
| 多窗口并发保存 | 临时文件互相覆盖 | 临时名带 pid+计数、`sync_all`、fsync 父目录、失败删临时文件 |

回滚：步骤 2-6 各自可 `git revert`；`~/.ueberneon/llm.json` 是新增文件，旧代码完全无视它
（只读 env），**不存在「回滚后旧版本读到坏配置」**。

## 10. 文档同步（与代码同一批 commit）

- `README.md:96-104`：把「怎么配模型」从 `export OPENAI_API_KEY` 改成「设置 → 模型 里填，或 env
  （优先级：文件优先）」，附路径与 0600。
- `README.md:62`：把「或在设置 → page ocr 中选择模型目录」**改写**为
  「…（该入口尚未实现，见 `docs/prd-v1-alignment.md` UI-5-A）」——**不删**：按 AGENTS.md，
  未做的部分要留在原地，它是这笔债唯一的用户可见记载。单独一个 `docs` commit。
- `docs/prd-v1-alignment.md`：
  - `:328`「Model Provider … env 配置」→「文件 + env（文件优先）」
  - **新增**一行 LLM 配置的完成项，证据写测试名 + §8 M3/M4/M9；`✅` 的门槛按 AGENTS.md
    （M0-M11 未跑就标 `🟡`）
  - `:478` 的「设置页的模型选择入口」（**OCR**）**保持未做**
- `AGENTS.md` §5「本地数据目录」补一行 `~/.ueberneon/llm.json`（0600，不进仓库）。
- `AGENTS.md` §0 新增「让用户手动验证时：给出 worktree 的一行启动命令」——这条是本次
  沟通里补的约定（用户要求），不属能力本身。
- `docs/refactor-plan.md`：若 §18/§19 附近有配置相关记录，补一条执行记录。

## 11. 需要用户拍板的决策点

| # | 决策 | 我的建议 |
|---|---|---|
| D1 | 配置放机器级 `~/.ueberneon/llm.json` 而不是工作区级 `<workspace>/.app/llm.json` | **机器级**（key 是机器凭证；`.app` 是可清的缓存目录；目录名正是 `.ueberneon`） |
| D2 | 文件优先于 env | **文件优先** + 来源行常显；理由 §4.2 |
| D3 | 文件坏了报错且不回退 env | **严格**，且必须同时显示「已忽略环境变量 X」 |
| D4 | API Key 不回填明文，留空 = 不修改 | **这样**（避免肩窥；「只改模型」成为常见路径） |
| D5 | 把 `LlmConfig` 从 `crates/agent` 搬到 `apps/desktop`（动 12 处读写点） | **搬**：配置是应用关注点 |
| D6 | 不引入 `UEBERNEON_LLM_CONFIG` 覆盖项 | **不引入**：测试不需要，它自带「指定路径不存在算不算配了」的新语义 |
| D7 | 文件的刷新时机：**进设置页刷新**（而不是实时监听/每次动作） | **进页刷新**，收口在 `apply_tab`（唯一三条路都经过的点）；代价是手改文件后要离开再进入设置页 |
| D8 | §8 的 M0-M11 由谁跑 | 需要你确认：合并前你跑一遍（`✅` 才成立），或先标 `🟡` |

## 12. 评审处理对照表

> 说明：本轮评审子智能体超出了「只写报告」的约定，直接改过本文件的 §4.2/§4.3（把 `Problem` 拆成
> `ConfigProblem` / `OpError`、`ignored` 改成变量名列表、新增 `current_at` / `llm_path`、重排测试表）。
> 这些改动被采纳（它们确实收紧了设计），并由我逐段复核一致性、补齐了它列在报告里的 concern。

### 第一轮（blocker 5 / concern 7 / suggestion 3）

| # | 处理 |
|---|---|
| b1 遮罩 | §4.5 改用 `masked(true)`；`content_type(Password)` 降级为语义提示；新增 M9 |
| b2 类型装不下四种状态 | §4.2 与 §4.3 重写；但一轮只修了形状，二轮记为残余 b1/b2 |
| b3 覆盖项缺失败语义 | **删掉 `UEBERNEON_LLM_CONFIG`**（D6）；`HOME` 缺失改为拒绝 |
| b4 测试落不到 desktop | §7 全部传路径、不读 `std::env`、不引入 `tempfile`；View 级断言移出 |
| b5 认错欠账 | §1 与 §10 改为 `:478` 保持未做 |
| c6 唯一入口 | `model::current()`；`resolve()` 仅测试 |
| c7 runtime 约束 | §4.3 写明 `provider_for` 只能在 runtime 内调用 |
| c8 probe 无超时 | `tokio::time::timeout(10s)`；M10 |
| c9 任务句柄 | `probe_task`；§4.5 说明丢 Task 会取消 |
| c10 目录 0700 / `HOME` | §4.1 只对新建目录设置；`HOME` 缺失拒绝；§9 同步 |
| c11 并发写 | §4.3 的原子写 6 步 |
| c12 格式演进 | §4.6 |
| s13/s14/s15 | probe 取首个 `Chunk::Text`；`describe()` 单出口；更新 `settings.rs` 模块注释 |

### 第二轮（blocker 4 / concern 4 / suggestion 3）

| # | 处理 |
|---|---|
| b1 `parts` 没有通路 | `Resolution.parts`；测试 8；M7 有触发点（并在三轮补上触发器，见三-b3） |
| b2 四行表装不下 | 三轮进一步收敛成「4 情形 + 1 统一后缀」+ 把操作失败拆去 `Problem::message()`（三-b1） |
| b3 probe 断言的字段不存在 | `probe_request()` 纯函数；测试 14 不再断言 model |
| b4 env 缺 base_url/model | §4.2 + §4.4 写死默认值；测试 1 |
| c5 线程与刷新点 | §4.5 的刷新时机表 |
| c6 M-note 悬空 | 新增 M11 |
| c7 save/clear 两层矛盾 | `save_current`/`clear_current`（UI）与 `save(path)`/`clear(path)`（测试） |
| c8 原子写只在风险表 | 搬进 §4.3 的 6 步 |
| c9/s10/s11 | 删掉恒真断言；README:62 改写而非删除；`NoHome` 时按钮置灰 |

### 第三轮（增量）

| # | 级别 | 处理 |
|---|---|---|
| 1 | blocker | 文案拆两个出口：`short()` 给 `describe()`、`message()` 给结果行 |
| 2 | blocker | `describe()` 后缀统一规则（就 `ignored` 非空就追加） |
| 3 | blocker | §4.5 新增「刷新时机表」 |
| 4 | blocker | 「空 key 沿用旧 key」下沉成 `merge_form()` |
| 5 | concern | `FileRead::Loaded` 只带 `parts`，缺字段由 `resolve` 一次判全 |
| 6 | concern | `BadBaseUrl` 与保存时的拒绝分开描述 |
| 7 | concern | 删掉 `KeyOrigin::File` |
| 8 | concern | 步骤 2 的「行为等价」落到测试 1-3 + M0 |
| 9 | concern | 不再引用 `EnvView::empty()` |

### 第四轮（增量）

| # | 级别 | 处理 |
|---|---|---|
| 1 | blocker | 刷新入口从 `go_to` 改到 **`apply_tab` 的 `Settings` 分支**：`go_to` / `activate_tab`（`shell/tabs.rs:147`，点已存在的设置标签）/ 启动 restore 三条路只在这里汇合 |
| 2 | blocker | `probe` 的错误类型定为 `Result<String, String>`，不经 `ConfigProblem`/`OpError` |
| 3 | blocker | §4.2 补齐 `UEBERNEON_LLM_BASE_URL` / `UEBERNEON_LLM_MODEL`；测试 1 改成三种 env 组合；M0 分 (a)(b) |
| 4 | concern | 「未配置」统一为 `problem: None` 的唯一状态 |
| 5 | concern | 回填规则统一成一句 |
| 6 | concern | `RejectReason` 枚举，测试断言变体而不是字符串 |

### 第五轮（结论：**通过，0 blocker**）

第五轮报回的 4 条 concern / 4 条 suggestion 已全部落地：回填规则加了「清除成功后清空」这唯一例外；
§4.2 写死空值语义；测试 1 改成「key 恒定 + 另两变量三态」并覆盖 `OPENAI_API_KEY` 回退；
`ConfigProblem::short()` 的值域删掉「未配置」；表格措辞改成「切到设置标签」并修正行号；
进页覆盖未保存输入的取舍写进 §4.5 与 D7；步骤 2 的产物对齐 M0(a)(b)；
`probe` 失败文案无自动断言这件事写在 §7 的「不做」里。

| # | 级别 | 处理 |
|---|---|---|
| 1 | blocker | `ignored_env: Option<KeyOrigin>` 装不下「文件赢 + env 只设了 `_MODEL`」→ 换成 `ignored: Vec<&'static str>`（实际设置过的变量名，由 `EnvView::set_var_names()` 推导）；后缀改成「非空就追加」；测试 9 改成断言具体变量名（并排除未设置的） |
| 2 | concern | `Problem` 一个枚举同时服务两个值域仍然含混 → **拆成两个类型**：`ConfigProblem`（只进 `Resolution`，`short()`）与 `OpError`（只作 `Result` 的 `Err`，`message()`）。「哪类错误能进 `Resolution`」变成编译器保证，不再靠注释+测试守一条容易漂移的不变量 |
| 3 | concern | §4.4 补 `UEBERNEON_LLM_BASE_URL` 非法的行为，并**诚实标注这是相对今天的小幅收紧** |
| 4 | suggestion | 清除成功后表单清空：写进 §4.4，测试 12 断言 `parts` 全 `None` |
| 5 | suggestion | `llm_path` + `current_at(Option<&Path>)` 隔离 UI 测试与真实 `$HOME`（§4.3 + §6） |

### 第六轮（本轮，收口）

评审结论：**0 blocker**。以下 5 条已落地：

| # | 级别 | 处理 |
|---|---|---|
| 1 | concern | `source: Env(_)` 时 `ignored` 强制为空，并写明代价（两个 key 变量同时存在时，被覆盖的那个不报告） |
| 2 | concern | 测试 2 不再试图从文案里断言变量名，改为断言 `ConfigSource::Env(KeyOrigin::UeberneonEnv)` + `KeyOrigin::var_name()` |
| 3 | concern | `ConfigProblem::BadBaseUrl { value, from: BadUrlFrom }`（`File(path)` / `Env(变量名)`）：否则用户不知道去改 `llm.json` 还是 `.zshrc` |
| 4 | suggestion | 把一个 `OpError` 拆成 `WriteError`（只给 save/clear）与 `RejectReason`（只给 `merge_form`），消掉永不可达的分支 |
| 5 | suggestion | `current_at(path: Option<&Path>)` 统一签名；`current()` 退化成它的 `None` 包装，`default_path()` 依旧只有一处调用 |

---

## 13. 收尾记录（实现完成后的实际结果）

| # | commit | 内容 |
|---|---|---|
| — | `d48d536` | `docs(scope)`：本文件定稿 |
| 2 | `5a56af6` | `refactor(desktop)`：`LlmConfig` 搬到 `apps/desktop/src/app/model.rs`；`EnvView::from_pairs`；手写 `Debug`；6 读 2 写点改为 `model::current_at()` / `describe()` |
| 3 | `33c0d1b` | `feat(desktop)`：文件层（`default_path` / `read` / `save` / `clear` / `save_current` / `clear_current`）+ 优先级 + 0600 原子写 + `ConfigProblem` / `WriteError` / `RejectReason` / `merge_form` |
| 4 | `dddb9d9` | `feat(desktop)`：`provider_for` 抽取 + `probe` / `probe_request` / 10s 超时 |
| 5 | `d43f397` | `feat(desktop)`：设置页面板 + 三动作 + `apply_tab` 回填 + `probe_task` |
| 6 | `32e81c3` | `docs`：README / prd-v1-alignment / AGENTS.md / refactor-plan |

### 与计划的偏差（均已在上文对应处标注）

1. **文件名 `model.rs` 而不是 `llm.rs`**：模块 `llm` 会遮蔽同名的外部 crate，`run_with_llm`
   里的 `llm::Provider` 立刻 E0405。
2. **步骤 2 的 `resolve()` 只收 `&EnvView`**，`FileRead` 参数在步骤 3 接上：让「搬家」这一步
   真的不含文件逻辑。
3. **`FileRead::Loaded` 带 `path`**：`ConfigProblem::{Incomplete,BadBaseUrl}` 要把路径说给用户听。
4. **`RejectReason` 多一个 `EmptyModel`**：模型名留空的表单不该写出一个「下次打开就变不完整」的文件。
5. **`apps/desktop` 新增 `futures` 依赖**：`Provider` 只有 `stream()`，排空流要 `StreamExt`；
   workspace 里本来就有，没有引入新 crate。
6. **`api_key_placeholder()` 进 `model.rs`**：「末四位」的文案规则和 `four_tail` 放一起，
   视图不再自己拼字符串。
7. **保存/清除走注入路径**：`save_model` / `clear_model` 在有 `llm_path` 时调 `model::save(path, ..)`，
   否则 `save_current()` —— 否则 UI 测试会把真实 `$HOME` 里的配置改掉。

### 验证结果

```
cargo fmt -p ueberneon-desktop -p ueberneon-agent        # 无 diff
cargo check -p ueberneon-agent                           # ok
cargo test  -p ueberneon-agent                           # 81 passed
cargo check -p ueberneon-desktop                         # 0 warning
cargo test  -p ueberneon-desktop                         # 94 单元 + 16 集成，全绿（2 ignored 为手动诊断）
cargo check -p ueberneon                                 # ok（旧代码不回归）
```

### 仍未做（明确留给用户 / 后续）

- **§8 的 M0–M11 手动验证没有跑**：需要真实 key 与一个可用窗口。因此
  `docs/prd-v1-alignment.md` 的 5-C 只标 🟡，`✅` 的门槛（能在 UI 里真正验证）没达到。
- 文件监听 / 跨窗口广播（手改文件后要离开再进入设置页）。
- Keychain、多 profile、按任务选模型（§3 非目标，未动）。
