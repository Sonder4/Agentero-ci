# 开放插件平台：需求与设计

状态：M1/M2 部分落地；以下设计保留完整目标，当前能力和差异见「实施状态」。已有本地插件契约见 [docs/backend/plugins.md](../backend/plugins.md)。

## 实施状态（2026-11-26）

- 插件能力分派已下沉到 `agentero-core::plugins::broker`，桌面使用环境适配器保留未保存编辑、多窗口和写入守卫；CLI 与 MCP 使用相同 broker，无法验证桌面编辑状态的文件写入和论文移动在 headless 下拒绝。目录约束检查要求每个操作分类、每个 Stable 操作有插件 handler。权限模型为「默认开放 + 核心禁止名单」：稳定性（Internal / Experimental / Stable）只表示契约成熟度，不再决定插件能否调用；除 `PLUGIN_FORBIDDEN_OPERATIONS` 外，每个操作按自身权限类授权，名单与理由见 [plugins.md](../backend/plugins.md#核心禁止名单)。
- OAuth 账号（issue #52 B 阶段）：manifest 可用 `network.secrets` 声明 `source: oauth` 的凭据（端点、scopes、PKCE、`extraAuthorizeParams`、`identity`、`inject`），字段可省略，旧清单照常安装。broker 提供 `oauth.accounts` / `oauth.setDefault` / `oauth.reportInsufficientScopes` / `oauth.connect` / `oauth.disconnect`，权限类为 `oauth:accounts` 与 `oauth:connect`；`auth.*` 仍在禁止名单里，令牌、刷新令牌和客户端密钥都不经 broker 返回（有单测校验）。宿主按 `inject` 在 `net.fetch` 上附加 Bearer，仅限声明的域名，重定向到其他域名即丢弃。`oauth.connect` 需要交互式浏览器流程，broker 内同步返回 `plugin_operation_unavailable`，授权入口仍在应用界面。
- v2 支持版本范围、入口和包内相对 ES 模块、一次性执行限额、CLI 声明与逐域名网络授权；v1 继续使用原协议。模块只读取安装时快照，不可越出包或跟随符号链接。注册表可读取 v1/v2；更新代码时目前仍撤销旧授权，并未实现只确认新增权限。
- 命令行支持安装目录、检查、列出、启用、停用、授权、撤权、卸载、调用、查看桌面执行记录，以及无冲突的顶层命名空间。根帮助和插件子命令由声明动态生成 clap 命令；描述按 `LC_ALL` / `LANG` 选择中文或英文，缺失时回退英文。解析后由同一 `plugin run` 执行路径校验并调用；命令和参数也可从 `describe` 查到。`plugin dev/new/validate` 和安装 `.agplugin` 包仍待实现；日志目前不含插件控制台或 CLI 执行输出。
- headless 命令经独立 `agent:tools` 和命令自身的 Vault 权限授权后暴露给 MCP，命令面板提供有默认参数的命令；MCP 路由在新连接时生成，执行时再次检查当前 Vault 和权限。撤权、卸载或更新中断正在执行的 worker。命令面板对有必填参数（且无默认值）的命令弹出简单表单收集参数，宿主执行时仍按完整 schema 校验。参数 flag 冲突（重复 flag、占用全局选项、位置参数重复）在 CLI 与桌面安装/更新写入快照前即拒绝，动态加载时的检查只作兜底。

### 差距：内置 CLI / MCP 尚未走统一 handler 分派

插件 broker 的 handler 复用与 CLI、MCP 相同的 core 函数，但内置 `agentero <cmd>` 与 MCP 工具本身仍直接调用 core，没有经过 `broker::dispatch`。原因是这些入口有插件不具备的参数（`vault` 选择其他 Vault、`file_write` 的 base64、`paper_list` 的 `fields`/`full` 投影）和宿主协作（打开 Vault 的实时 wiki 索引、删除后取消后台任务），直接改走 dispatch 会改变现有输出契约。后续做法是给 handler 增加入口级参数后逐个切换。

已有插件 handler、内置入口仍独立实现：`vault.search`、`vault.list`、`paper.list`、`paper.get`、`paper.paths`、`paper.set_read`、`paper.set_meta`、`paper.tag.*`、`paper.notes.get`、`paper.notes.write`、`paper.move`、`file.list`、`file.read`、`file.write`、`layout.list`、`layout.get`、`page.read`、`table.query`、`table.upsert`、`table.update_cells`、`describe`、`feed.list`、`feed.items`、`feed.read`、`feed.remove`、`mark.list`、`mark.get`、`mark.update`、`mark.delete`。

尚无插件 handler（已开放授权，调用返回 `plugin_operation_unavailable`），按阻塞原因分组：

| op | 原因 / 需要的宿主能力 |
|---|---|
| `paper.add`、`paper.download`、`paper.parse`、`import.id`、`import.pdf`、`discover.arxiv`、`feed.add`、`feed.refresh`、`translate`、`paper.notes.fetch`、`mark.add` | core 实现是 async 长任务或联网（`mark.add` 要经 PDFium 定位文字）。broker handler 目前是同步函数，需要先定义插件侧的异步调用、进度事件与取消协议。 |
| `file.move`、`file.delete`、`paper.delete` | 需要宿主 wiki 索引更新、打开中编辑器协调和后台任务取消钩子，要先扩展 `HostEnv`。 |
| `doctor`、`doctor.wiki` | 修复模式会批量改写 Vault 并依赖打开 Vault 的 wiki 索引，需要与上一组相同的宿主钩子。 |
| `export.bib` | 契约已定：给插件时只返回 BibTeX 文本（`format`、`content`、`count`），不接受 `output`，也不直接写文件；插件要落盘就把 `content` 交给现有的 `file.write`，经同一写入守卫。core 的 `export_catalog` 要调 Translator，是 async 的，所以 handler 和第一组一起等异步协议。 |
| `vault.create` | 在 Vault 外创建目录并登记到应用级 Vault 列表，需要宿主确认流程。 |
| `open`、`paper.open`、`ui.*` | 需要桌面宿主的窗口与 UI 控制通道，headless 下没有实现。 |
| `ui.pdf-export` | 需要前台 PDF 阅读器持有的已生成重排会话和桌面授权写入通道。 |
- `agentero.net.fetch` 当前只支持公共地址的 HTTPS GET、文本响应和有限重定向；每次跳转重新检查声明和精确域名授权，限制响应大小，禁用代理和共享 cookie。流式、任意方法和私网/回环属于后续阶段。密钥已实现：manifest 声明 `network.secrets` 后，宿主按声明把凭据作为请求头附加到授权域名，插件拿不到明文，跳转到其他域名时丢弃该头（`crates/agentero-core/src/plugins/net.rs` 的 `Credential`）。插件运行时有进程隔离和限额，不是操作系统安全沙箱。
- 参考插件与隔离验证脚本位于 `resources/plugins/hf-daily/`；运行及授权示例见 [CLI 文档](../backend/cli.md#插件)。实际在线调用仍依赖本机能够直连 Hugging Face。

### 差距：移动端插件运行时

这一版 Android / iOS（平板）不支持插件，靠条件编译把插件运行时整个排除在移动端构建之外，不开 `bindgen`（见 [4.4 移动端不提供插件](#移动端不提供插件)）。以后单独立项，要解决两件事：

- rquickjs 没有 Android / iOS 的预生成绑定，移动端要开 `bindgen`，构建机需要 LLVM / libclang，交叉编译环境也要配好。
- `mark.list/get/update/delete` 依赖桌面才编译的 `features::pdf::locate::annotations`，要先让它在移动端可用，或者把标注读写拆成跨平台模块。

加了 `cfg(not(any(target_os = "android", target_os = "ios")))` 的位置（去掉条件编译时逐个恢复）：

| 文件 | 位置 |
|---|---|
| `crates/agentero-mcp/Cargo.toml` | `agentero-plugin-host`、`agentero-plugin-service` 放在 target 依赖里 |
| `crates/agentero-mcp/src/tools.rs` | `ToolRoute` / `ToolCallContext` 和 `rmcp::model::Tool` 的 import；建 router 时调用 `agentero_plugin_service::packages()` 注册插件路由；`add_plugin_routes`；测试 `plugin_tools_require_enabled_vault_and_both_grants` |
| `crates/agentero-core/src/plugins/broker.rs` | `handler_for` 里 `mark.list \| mark.get`、`mark.update \| mark.delete` 两条分派；`mark_id`、`annotation_of`、`read_mark_file`、`handle_mark_read`、`handle_mark_write` |
| `src-tauri/Cargo.toml` | 插件 crate 放在 target 依赖里（原有） |
| `src-tauri/src/integration/mod.rs` | `plugins` 模块及其命令注册（原有） |
| 前端 `src/lib/plugins/visibility.ts` | `pluginsSurfaceEnabled` 在移动端为 false（原有，非 cfg） |

验证方式：`cargo tree -p agentero --target aarch64-linux-android -e normal,build -i rquickjs-sys` 应当没有输出；`cargo check -p agentero --target aarch64-linux-android --lib` 通过。

### 差距：下载仍受同步调用限制

`net.download` 已落地（方案 2：新增下载 op，宿主流式写 Vault），解决了原来 `net.fetch` 只支持 GET、192 KiB 上限、二进制走 UTF-8 解码必然失败这三个问题。仍然是同步调用，因此：

- **没有进度**：插件无法展示下载百分比，界面只能显示「下载中」。
- **时限很短**：broker 调用计入 worker 的调用时限，所以 `DOWNLOAD_TIMEOUT` 定为 30 秒，与 `CLI_TIME_LIMIT` 一致（界面命令只有 5 秒的 `TIME_LIMIT`）。大文件在慢网络上会超时，返回 `plugin_download_timeout`（message 说明超过 30 秒、文件过大或网络较慢），临时文件被删除、Vault 里不留半个文件。**Google Drive 插件的 `gdrive download` 同样受这 30 秒限制**，大文件要等异步 handler 协议落地、把下载移出调用时限后才能解决；在那之前，设置页和浏览面板的 Drive 下载继续走核心的 `gdrive_download` 命令，不经插件。
- **没有取消**：用户取消只能等调用时限到期或调用返回。宿主侧 `tokio::select!` 绑定了插件的取消令牌，撤权、卸载、切 Vault 仍能中断，但插件自己无法主动取消。
- **上限是静态的**：512 MiB（`MAX_DOWNLOAD_BYTES`）写死，manifest 不能申请更大。

等 [异步 handler 与进度 / 取消协议](#差距异步-handler-与进度--取消协议) 落地后，把 `net.download` 改成 async op，补上进度事件与插件侧取消即可，不需要改写入路径（临时文件 + 原子改名已经就位）。

### 差距：插件无法贡献界面

manifest 的 `contributes.panels` / `plaza` / `status_bar` 目前只被解析，前端没有渲染任何一项。插件能贡献的是：CLI 命令（含 `agent:tools` 暴露给 Agent）、设置项 schema、菜单命令、事件订阅。凡是需要自有界面的功能，界面必须留在核心，插件只能提供数据与动作。

这直接决定了 Google Drive 的迁移形态：账号管理、浏览、搜索、下载的界面留在设置页与浏览面板，`resources/plugins/google-drive` 提供 `gdrive accounts|list|download` 三个命令和对应的 broker op。要做到「入口 ID 和行为不变」，界面不动、行为由插件命令承载。

随包插件的约定（C 阶段）：

- **授权**：manifest 在 `network.secrets` 声明 `key: "drive"`、`source: "oauth"`、PKCE，scope 与核心客户端一致（`openid`、`userinfo.email`、`drive.readonly`、`drive.file`），一次授权同时供设置页与插件使用。manifest 不写 `clientId` / `clientSecret`，宿主使用构建时由 `AGENTERO_GDRIVE_CLIENT_ID` / `_SECRET` 注入的内置客户端；声明了自有 `clientId` 的插件会被拒绝（`plugin_unknown_secret`）。
- **调用**：`list` 经 `agentero.net.fetch(url, {secret: "drive", account})` 访问 `www.googleapis.com`，`download` 经 `agentero.net.download(url, path, {secret: "drive", account})` 流式写入 Vault。`account` 可选，省略时用默认（第一个）账号；令牌只在宿主进程内解析并注入 `Authorization` 头，插件拿不到。
- **宿主**：桌面与无界面宿主（CLI / MCP）都支持 `secret` / `account` 和 `oauth.accounts`。无界面宿主没有编辑器协调，`download` 仍以 `plugin_cli_write_requires_editor_guard` 拒绝写入，只在桌面可用。
- **Agent 暴露**：manifest 申请 `agent:tools`，用户在该 Vault 授予后，三个命令以 `plugin__google-drive__{accounts,list,download}` 出现在 MCP 工具列表。
- **移动端**：不编译插件宿主，保持现状。

### 差距：异步 handler 与进度 / 取消协议

broker handler 目前是同步函数，所以 async / 联网 / 长任务类 op（上表第一组和 `export.bib`）还没有插件 handler。这一项单独立项，设计要点：

- **调用方式**：插件侧 `agentero.call(op, args)` 一律返回 Promise，同步 op 不变。宿主把 async op 放到 tokio 上执行，worker 通过 `request{id, method, params}` 发起、`response{id, result|error}` 收结果；一个 worker 可以同时有多个未完成调用，用 `id` 区分。长任务只在常驻 worker 里允许，一次性模式只能调同步 op 和短 async op。
- **进度事件**：宿主发 `notify{method: "progress", params: {id, done, total?, message?}}`，按固定间隔节流，插件侧以 `onProgress` 回调或 async iterator 取。进度只供展示，不保证送达。
- **取消**：插件发 `notify{method: "cancel", params: {id}}`；撤权、卸载、更新、切换 Vault、worker 退出时宿主主动取消该 worker 的全部调用。取消映射到 core 的取消令牌，已完成的副作用不回滚，返回 `plugin_cancelled`，取消之后到达的结果丢弃。
- **超时**：每个 op 有宿主默认超时，manifest 可以申请更长，但不超过宿主上限；超时先走取消，再返回 `plugin_timeout`。worker 自身的执行时间限额照常生效，等待 async 结果的时间也计入。
- **限额**：每个插件的并发 async 调用数、每个 Vault 的长任务排队（和应用自身后台任务共用同一队列，不额外开并发）、进度帧频率、结果大小，都是「宿主默认 + manifest 申请 ≤ 宿主上限」。宿主替 op 联网（如 `paper.download`）按 op 权限授权，不占插件 `agentero.net.fetch` 的域名授权。

## 1. 背景

### 1.1 现状

现在的插件系统是一个受限的本地初版：

| 方面 | 现状 | 代码位置 |
|---|---|---|
| 运行时 | QuickJS（`rquickjs`），**每次调用新起一个 worker 进程**，5 秒脚本时限（headless CLI 30 秒）、32 MiB 堆、最多 64 次 broker 调用 | `crates/agentero-plugin-host/src/{runtime,supervisor,protocol}.rs` |
| 包格式 | `manifest.json` + 入口文件（≤128 KiB）；`apiVersion: 2` 可带包内 `.js` / `.mjs` 模块（加载时快照，≤128 个，与入口合计 ≤192 KiB），无静态资源 | `crates/agentero-plugin-host/src/manifest.rs` |
| 数据接口 | `agentero.call(op, args)`，broker 手写 `match` 分派一个闭集（约 20 个 op），要求 core op 是 `Stable` 且权限匹配 | `src-tauri/src/integration/plugins/broker.rs` |
| 权限 | 4 个：`vault:read`、`catalog:write`、`vault:notes:write`、`vault:write`；按 Vault 授权 | `manifest::PERMISSIONS`、`agentero_core::ops::OpPermission` |
| UI | 只有命令面板命令和 3 个菜单槽位（`fileTree.item`、`library.row`、`pdf.selection`）；结果只能是 ≤4096 字节字符串，显示为 Toast | `src/lib/plugins/runtime.ts`、`src/lib/shell/commands/menu-contributions.ts` |
| 事件 | 5 个：`vault:opened`、`paper:opened`、`paper:imported`、`paper:assets-ready`、`paper:renamed` | `manifest::EVENTS`、`src/lib/lifecycle/public.ts` |
| 设置 | ≤32 个 string / boolean / number 字段，宿主生成表单 | `manifest::Setting` |
| 联网 | 无 | — |
| CLI | 无。`agentero` 没有 `plugin` 子命令，插件不能注册 CLI 指令，也不出现在 `agentero describe` 和 MCP | `cli/src/main.rs` |
| 平台 | 仅桌面；broker 在 `src-tauri`，CLI / MCP 无法复用 | — |

### 1.2 问题

1. **能力不够，导致功能绕开插件写回核心。** ChatGPT 生图、DeepSeek 搜索（`integration/plugins/online.rs`）和 Google Drive（`google_drive.rs`）名义上是插件，实际是写死在 Tauri 宿主里的 Rust 代码，因为插件既不能联网，也不能画界面。这违反了 AGENTS.md「插件能力不够时扩展宿主接口，不要绕开插件」的规则。Hugging Face 每日论文、AlphaXiv 等计划中的插件同样做不出来。
2. **接口是手写闭集。** 每公开一个 op 都要在 broker 里加一段 `match`，和 core ops 目录脱节（#23 就是 `paper.set_meta` 在目录里是 Stable，broker 却没实现）。
3. **broker 绑在 Tauri 上。** 违反「CLI 优先」：插件逻辑无法 headless 运行，也无法被 Agent 通过 CLI / MCP 调用。
4. **一次性进程模型** 做不了长任务、流式请求和常驻监听。

## 2. 目标与非目标

### 2.1 目标

提供**完全开放**的插件平台：基底的每项能力都有对应的插件接口，插件可以做到内置功能能做的事。

- G1 能力全覆盖：core 的所有 op 都能被插件调用，按权限分级授权；新增 core 能力自动对插件可用。
- G2 联网：插件可以发起 HTTP(S) 请求（含流式），按声明的域名授权。
- G3 显示与 UI：插件可以贡献命令、菜单、面板、侧栏、广场页面、设置页、状态栏、通知、对话框、进度，并能用自带的 HTML 界面。
- G4 CLI 注册：插件按规范声明 CLI 指令，注册进 `agentero` CLI，可 headless 调用，支持 `--json`，出现在 `agentero describe` 和 MCP。
- G5 一套实现三处使用：同一份插件代码在 GUI、CLI、MCP（Agent）下行为一致。
- G6 内置联网功能（ChatGPT 生图、DeepSeek 搜索、Google Drive）迁移为基于公开接口的随包插件，作为接口完备性的验收。

### 2.2 非目标（本期）

- 操作系统级沙箱（继续明示：插件是受信任的本地代码）。
- 在线市场、签名发布、自动更新（预留字段，不实现）。
- iOS / Android 插件宿主（移动端只显示桌面插件产出的数据）。
- 原生模块、任意子进程执行（`process` 权限保留名，不开放）。

## 3. 需求

### 3.1 功能需求

**R1 能力接口**
- R1.1 插件通过 `agentero.ops.call(opId, args)` 调用 `agentero_core::ops` 目录里的任意 op；参数与返回值的 schema 与 `agentero describe <op>` 一致。
- R1.2 每个 op 必须声明非 `Unspecified` 的权限类；invariant 测试保证这一点。新增 core op 不需要改插件宿主代码就对插件可用。
- R1.3 `Internal` op 也可公开，但必须归到高风险权限类，授权时单独确认。
- R1.4 提供类型化 SDK：`@agentero/plugin-sdk` 的 `d.ts` 由 ops 目录和 bindings 生成，不手写。

**R2 联网**
- R2.1 `agentero.net.fetch(url, init)`：由宿主（Rust，复用 `agentero_core::http`）发请求，JS 侧不直接拿 socket。
- R2.2 manifest 声明 `network.hosts`（域名 / 通配子域），授权按 Vault 逐项确认；请求和每次重定向都校验。
- R2.3 默认只允许 https；回环地址（如本机 Magpie `127.0.0.1:3425`）和内网地址需要在 manifest 中显式声明并单独授权。
- R2.4 支持流式响应（SSE / chunked），供翻译、LLM 类插件使用；有超时、静默超时、响应大小上限，取消会中断连接。
- R2.5 密钥：`agentero.secrets.get/set/delete`，存放与 Host 设置同等的 owner-only 文件（后续可接系统钥匙串），不进入插件状态、日志和 UI 自动化输出。

**R3 显示与 UI**
- R3.1 声明式贡献点（宿主用现有组件渲染，插件代码不进入主 Webview）：
  - 命令、快捷键、命令面板分组；
  - 菜单槽位扩展为可登记的开放集合（文件树、论文库行、论文库卡片、PDF 选区、PDF 页面、批注、Markdown 选区、标签页、Agent 输入框「＋」菜单等）；
  - 状态栏项、侧栏区块、设置页（JSON Schema 子集，支持 enum、secret、数组）；
  - 通知（Toast / `notifyError`）、确认框、输入框、快速选择、进度（可取消）；
  - 列表 / 树 / 卡片视图：插件提供数据，宿主渲染，用于广场页面（如每日论文）。
- R3.2 自定义界面：插件包内的 HTML/JS/CSS 在**沙箱 iframe** 中渲染，可放在 Dockview 面板、侧栏区块或广场标签。通过消息桥调用 `agentero.*`，与 worker 同一套权限。
- R3.3 插件可以打开宿主视图：打开文件 / 论文 / 笔记、跳转 PDF 页与区域、高亮，走现有 `ui open` 等语义入口。
- R3.4 文件类型渲染器（如 `.ipynb`、`.bib`）作为后续阶段贡献点，接口在设计中预留。
- R3.5 UI 可脚本化：所有插件贡献的控件由宿主自动加 `data-ui-action="plugin.<pluginId>.<contributionId>"`，能被 `agentero ui actions` 列出、`ui click` 触发；iframe 内的控件通过 `agentero.ui.registerAction` 登记后同样可触发。
- R3.6 主题与 i18n：iframe 注入主题 token（CSS 变量）与当前 locale；manifest 文案至少提供 en / zh-CN。

**R4 CLI 注册**
- R4.1 新增内置子命令族 `agentero plugin`：`list`、`info`、`install <dir|pkg>`、`uninstall`、`enable` / `disable --vault`、`grant` / `revoke --vault`、`run`、`logs`、`dev`（开发加载 + 热重载）、`new`（脚手架）、`validate`。
- R4.2 manifest 的 `cli.commands` 声明指令：名称、说明（多语言）、参数 schema（位置参数 / 选项 / 类型 / 默认值）、输出 schema、所需权限、是否 headless。
- R4.3 调用方式：
  - 固定入口 `agentero plugin run <pluginId> <command> [args…]`，永远可用；
  - 命名空间入口 `agentero <namespace> <command>`：插件声明 `cli.namespace`，不得与内置子命令和保留名冲突，冲突时拒绝注册并在 `plugin info` 说明原因。
- R4.4 与内置命令同一套约定：`--json` 输出 `emit_ok` / `emit_err` 信封、稳定退出码（插件错误码映射到 `ExitCode`）、`--vault` / `AGENTERO_VAULT` 解析、`--help` 由 schema 生成。
- R4.5 注册的指令同时：出现在 `agentero describe`（op id `plugin.<pluginId>.<command>`）；作为 MCP 工具暴露（需要 `agent:tools` 授权）；出现在 GUI 命令面板，能被 `agentero ui command` 触发。
- R4.6 headless：CLI 下没有 UI 贡献点；调用 UI 类接口返回 `plugin_ui_unavailable`，插件可据此降级。

**R5 事件**
- R5.1 事件集合与 `src/lib/lifecycle` 和 `events_contract.rs` 对齐，开放全部公开生命周期事件（Vault、论文、文件、批注、翻译、Agent 会话、设置变化等），按权限过滤 payload。
- R5.2 新增事件在契约文件登记一次，自动进入插件可订阅集合。

**R6 运行模式与任务**
- R6.1 保留一次性调用模式（现有）。
- R6.2 新增常驻模式（manifest `runtime.mode = "resident"`）：每个 Vault 实例一个长生命周期 worker，维护模块状态，处理事件、流式请求和 iframe 消息。
- R6.3 后台任务：`agentero.tasks.start({title, cancellable})` 返回句柄，可上报进度；GUI 显示在任务列表，CLI 在前台显示进度；完成后按全局设置自动消失或保留。
- R6.4 限额改为「宿主上限 + manifest 申请」：插件可以申请更长时限或更大内存，不超过宿主上限，并在授权页显示。

**R7 存储**
- R7.1 KV 存储（现有，配额放宽并可申请）。
- R7.2 插件私有目录 `agentero.storage.dir()`：用于缓存、模型、下载，按插件与 Vault 隔离，不进入 Vault。
- R7.3 写入 Vault 仍只能走 ops（保留 revision 冲突、未保存编辑、多窗口拒绝等保护）。

**R8 包与生命周期**
- R8.1 包可以是多文件目录或 `.agplugin`（zip）：`manifest.json`、ES module 入口、包内相对 `import`、`ui/` 静态资源、`locales/`。整包上限 8 MiB。
- R8.2 manifest 增加 `engines.agentero`（semver 范围）、`apiVersion: 2`；不兼容时拒绝启用并说明。
- R8.3 安装 / 更新 / 卸载、按 Vault 启用与授权语义不变；更新时只对**新增**权限重新确认（现在是全部清空，改为按差异）。
- R8.4 v1 包（`apiVersion` 0/1）继续可用，内部映射到 v2。

**R9 开发体验**
- R9.1 `agentero plugin new` 生成模板（含 `sdk.d.ts`、示例命令、CLI 指令、面板）。
- R9.2 `agentero plugin dev <dir>`：监听目录变化重新加载，日志实时输出。
- R9.3 统一日志：插件 `console.*` 和宿主拒绝记录写入应用日志，带插件 id，可用 `agentero plugin logs` 查看。

### 3.2 非功能需求

- N1 安全：权限分级（低 / 中 / 高风险），高风险项单独确认；所有 broker 调用和网络请求有审计日志；一键停用全部插件（安全模式启动）。文档保持「不是操作系统沙箱」的明确表述。
- N2 隔离：插件崩溃、超时、死循环不影响主进程；连续失败熔断（现有三次规则保留）。
- N3 性能：一次性调用冷启动保持在现有预算内；常驻 worker 空闲时不占 CPU；iframe 懒加载。
- N4 一致性：GUI / CLI / MCP 对同一插件指令结果一致，由同一个 core broker 执行。
- N5 兼容：`plugins.json` 升级到 schemaVersion 2 时保留未知字段并可回读；IPC 改动同步重新生成 `bindings.ts`。
- N6 可测试：每个接口有 headless 测试；UI 贡献点能用 `agentero ui` 驱动验收。

## 4. 设计

### 4.1 分层

```
plugin package (manifest v2 + JS + ui/)
        │
        ▼
agentero-core::plugins            ← 新：注册表、权限、broker、能力实现（不依赖 Tauri）
  ├─ registry   读 plugins.json，解析 manifest，产出命令 / CLI / 事件 / UI 贡献
  ├─ grants     按 Vault 的启用、授权、设置
  ├─ broker     能力分派：ops / net / secrets / storage / tasks / ui(trait)
  └─ HostEnv    trait：未保存编辑查询、窗口持有数、UI 能力、进度上报
        │
        ├── src-tauri  DesktopHostEnv：编辑器守卫、Dockview 面板、iframe 桥、通知
        ├── cli        CliHostEnv：无 UI，进度到 stderr，`plugin` 子命令与动态注册
        └── mcp        McpHostEnv：插件指令作为工具
        │
        ▼
agentero-plugin-host (worker 进程，QuickJS)
  一次性 / 常驻两种模式，双向 JSON 帧协议
```

要点：把 `src-tauri/src/integration/plugins/broker.rs` 的分派逻辑下沉到 `agentero-core::plugins::broker`，Tauri 只实现 `HostEnv`。这是做 CLI 注册和 MCP 的前提，也符合「CLI 优先」。

### 4.2 能力分派：从手写闭集到目录驱动

- `agentero_core::ops` 每个 `OpSpec` 增加 `handler`（core 内的函数指针或 trait 对象）。broker 不再 `match op`，而是查目录 → 校验权限和参数 schema → 调 handler。CLI、MCP、插件三处共享同一个 handler。
- 权限类扩充（`OpPermission`）：

| 权限 | 风险 | 说明 |
|---|---|---|
| `vault:read` | 低 | 现有 |
| `catalog:write`、`vault:notes:write` | 中 | 现有 |
| `vault:write` | 中 | 现有 |
| `vault:delete` | 高 | 删除、移入回收站 |
| `paper:import` | 中 | 入库、下载 |
| `translate` | 中 | 调用翻译管线（会消耗用户配置的服务额度） |
| `agent:invoke` | 高 | 启动 / 驱动 Agent 会话 |
| `agent:tools` | 中 | 把插件指令暴露为 MCP 工具 |
| `net:<host>` | 中 / 高 | 每个声明的域名一项；回环 / 内网为高 |
| `secrets` | 中 | 插件自己的密钥 |
| `ui:panel`、`ui:plaza` | 低 | 自定义界面 |
| `clipboard:read` / `clipboard:write` | 中 / 低 | |
| `process` | — | 保留，不开放 |

- invariant 测试：每个 op 的权限不是 `Unspecified`；每个 Stable op 都有 handler。#23 这类目录和实现脱节的问题由测试挡住。

### 4.3 Manifest v2

```jsonc
{
  "apiVersion": 2,
  "id": "hf-daily",
  "version": "1.0.0",
  "engines": { "agentero": ">=0.9" },
  "name": { "en": "Hugging Face Daily Papers", "zh-CN": "Hugging Face 每日论文" },
  "main": "dist/main.js",
  "runtime": { "mode": "resident", "timeoutMs": 30000, "memoryMiB": 64 },
  "permissions": ["vault:read", "paper:import", "net:huggingface.co", "ui:plaza"],
  "network": { "hosts": ["huggingface.co", "*.hf.co"], "loopback": false },
  "contributes": {
    "commands": [{ "id": "refresh", "title": { "en": "Refresh", "zh-CN": "刷新" } }],
    "menus": [{ "menu": "library.row", "command": "refresh", "order": 10 }],
    "plaza": [{ "id": "daily", "title": { "en": "Daily", "zh-CN": "每日" }, "view": "ui/daily.html" }],
    "panels": [],
    "statusBar": [],
    "settings": { "type": "object", "properties": { "limit": { "type": "integer", "default": 20 } } },
    "events": ["vault:opened", "paper:imported"]
  },
  "cli": {
    "namespace": "hf",
    "commands": [{
      "id": "daily",
      "summary": { "en": "List today's papers", "zh-CN": "列出今日论文" },
      "args": {
        "type": "object",
        "properties": {
          "date": { "type": "string", "format": "date", "x-flag": "--date" },
          "limit": { "type": "integer", "default": 20, "x-flag": "--limit" }
        }
      },
      "output": { "type": "object" },
      "permissions": ["net:huggingface.co"],
      "headless": true
    }]
  }
}
```

v1 的 `commands` / `menus` / `events` / `settings` 映射到 `contributes`；v1 权限原样保留。

### 4.4 Worker 运行时与协议

- 保留 QuickJS（体积小、启动快、已有限额与取消机制）。增加包内 ES module loader：只解析包目录内的相对路径，拒绝越界和符号链接（沿用 `read_asset` 的检查）。
- 协议从「父→子 Invocation + 子→父 Call」改为**双向请求 / 通知帧**：`request{id, method, params}`、`response{id, result|error}`、`notify{method, params}`。父方可以向常驻 worker 推送事件、iframe 消息、取消；子方可以发起 broker 调用、流式读取（`net.stream.next`）、进度上报。
- 常驻模式：每个 (插件, Vault, 窗口或 CLI 进程) 一个 worker；空闲超时回收；取消 / 撤权 / 切库时终止。一次性模式行为不变。
- 帧大小、调用次数等上限变成「宿主默认 + manifest 申请 ≤ 宿主上限」。

#### 运行时选型：QuickJS（rquickjs）

插件 worker 用 `rquickjs`（QuickJS 的 Rust 绑定），`default-features = false`，只开 `std`、`loader`。不开 `bindgen`：桌面目标（Windows / macOS / Linux 的 x86_64 和 aarch64）都有 rquickjs 预生成的绑定，开 `bindgen` 只会让构建多依赖一个 libclang。

对比过的方案：

| 方案 | 不选的原因 |
|---|---|
| V8 / `deno_core` | 预编译 V8 静态库每个目标几十 MB，安装包和编译时间都明显变大；isolate 冷启动和内存都比 QuickJS 重。插件做的是短调用和胶水逻辑，用不上 JIT。 |
| Node sidecar | 要随包分发或要求用户自己装 Node，各平台签名、公证和路径问题都要单独处理；Node 默认能访问文件系统和网络，要另外加一层沙箱才能把权限收回到 broker。 |
| WASM（wasmtime / extism） | 隔离性好，但插件作者要把代码编译成 wasm，门槛高于直接写 JS/ESM；wasmtime 本身体积不小，而要在 wasm 里跑 JS 还得再嵌一个 JS 引擎，绕回 QuickJS。 |

QuickJS 体积小（几百 KB）、启动快，能在子进程里设内存和执行时间上限，中断回调可以做取消；所有能力只能经 broker 调用，没有隐式的文件或网络访问。

#### 移动端不提供插件

Android / iOS（平板）不支持插件，插件只在电脑端提供：

- Rust：`agentero-plugin-host`、`agentero-plugin-service` 只出现在 `cfg(not(any(target_os = "android", target_os = "ios")))` 的依赖里（`src-tauri`、`agentero-mcp`），`src-tauri/src/integration/plugins` 也在同一个 cfg 下编译。移动端构建不编译、也不链接 rquickjs，可以用 `cargo tree -p agentero --target aarch64-linux-android -i rquickjs` 确认（应当没有输出）。
- Tauri 命令：插件命令在移动端不注册。bindings 由桌面构建导出，桌面和移动端用同一份 `bindings.ts`。前端在移动端不会调用这些命令。
- 前端：`pluginsSurfaceEnabled`（`src/lib/plugins/visibility.ts`）在移动端为 false。设置里的插件面板、命令面板里的插件命令和开发插件加载入口都会隐藏；插件贡献的菜单项只在加载插件时注册，移动端也不加载。

### 4.5 联网

- 实现在 core（复用 `agentero_core::http`、reqwest）。流程：解析 URL → 校验 scheme → 解析 DNS 后检查目标 IP 类别（公网 / 回环 / 内网）→ 与授权的 `net:*` 匹配 → 发请求 → 每次重定向重新校验。
- 不共享应用的 cookie / 代理凭据；User-Agent 带插件 id。
- 流式：返回句柄，worker 分块拉取，常驻模式下可边收边推送到 iframe。
- 密钥可在请求头里用占位符 `{{secrets.<name>}}` 引用，由宿主在发送前替换，插件 JS 不必读出明文（也允许 `secrets.get` 显式读取）。

### 4.6 UI

**声明式贡献点**：前端把现有 `registerCommand`、`registerMenuContribution` 扩展为统一的 `contributions` 注册表；`MenuId` 从三个字面量改成由宿主各组件登记的开放集合，未知槽位安装时提示、不报错。列表 / 卡片视图用固定的数据 schema（标题、副标题、标签、动作按钮），宿主用论文库现有组件渲染。

**自定义界面（iframe）**：

- 资源经自定义协议 `agentero-plugin://<pluginId>/<path>` 提供，只读包内文件。
- `<iframe sandbox="allow-scripts">`，opaque origin，CSP `default-src agentero-plugin:; connect-src 'none'`，不能直接联网，不能访问主窗口。
- 桥：iframe `postMessage` → 宿主校验来源与插件 id → 转给 broker（权限同 worker）或转发给常驻 worker。iframe 内注入 `agentero` 客户端对象，接口与 worker 一致。
- 布局：Dockview 新视图类型 `plugin`，id 仍用 `createViewId()`，`params` 放 `pluginId` 与 `viewId`；符合 AGENTS.md「视图 id 不编码路径」的规则。广场页面作为广场标签；侧栏区块挂到现有侧栏。
- 可脚本化：宿主为容器和声明式控件加 `data-ui-action`；iframe 内通过 `agentero.ui.registerAction({id, label, run})` 登记，`agentero ui actions` 合并列出，`ui click plugin.<id>.<action>` 经桥触发。

### 4.7 CLI 注册

- CLI 启动时只读加载 `plugins.json` 注册表（不启动 worker），用 clap 的 `Command` builder 动态追加：`plugin run` 下按插件挂子命令；声明了 `namespace` 且无冲突的，挂成顶层子命令。冲突与保留名检查在注册表里做，`plugin validate` 与安装时提前报错。
- 参数 schema → clap 参数：`x-flag` 指定选项名，`x-positional` 指定位置，类型映射到 value parser；`--help` 文案来自 summary 的当前 locale。
- 执行：解析参数 → 校验 schema → 检查该 Vault 是否启用并授权了指令所需权限（未授权返回 `plugin_permission_denied`，TTY 下可提示用 `plugin grant`）→ 用 `CliHostEnv` 启动 worker 调用 `cli.<command>` 导出函数 → 结果按输出 schema 校验 → `emit_ok` / `emit_err`。
- 同一张指令表同时生成：`agentero describe` 条目、MCP 工具（`plugin__<id>__<command>`）、GUI 命令面板条目。

插件侧导出：

```js
export const cli = {
  async daily(args, ctx) {
    const res = await agentero.net.fetch(`https://huggingface.co/api/daily_papers?date=${args.date ?? ""}`);
    return { items: (await res.json()).slice(0, args.limit) };
  },
};
```

### 4.8 存储与配置

- `plugins.json` 升级 schemaVersion 2：条目增加 `manifestVersion`、`packageHash`、按 Vault 的 `grants`（含 `net:*` 明细）、`limits`；迁移保留未知字段，旧版本读到 v2 时拒绝写入以免丢数据。
- 私有目录：`$XDG_DATA_HOME/agentero/plugins/<pluginId>/<vault-hash>/`。KV 配额默认 1 MiB，可申请。
- 密钥：`$XDG_CONFIG_HOME/agentero/plugin-secrets/<pluginId>/<vault-hash>.json`，owner-only。

### 4.9 内置功能迁移

接口完成后，把下列功能改写为随包插件（`resources/plugins/`），宿主里的专用 Rust 代码删除：

| 功能 | 现位置 | 依赖的新接口 |
|---|---|---|
| DeepSeek 搜索 | `online.rs` | net、secrets、Agent 输入框菜单、结果卡片 |
| ChatGPT 生图 | `online.rs` | net（含回环 Magpie）、secrets、预览对话框、`file.write` |
| Google Drive | `google_drive.rs` | net、secrets、OAuth（宿主浏览器 + 回环回调已实现；插件侧 `oauth.connect` 等异步 handler 协议）、`paper:import` |
| HF 每日论文、AlphaXiv | 未实现 | net、广场页面、`paper:import` |

迁移本身就是验收：迁完后行为、入口 ID（`agent.composer.add.*`、`settings.plugins.*`）保持不变。

### 4.10 参考

- VS Code 扩展：contribution points、Webview 消息桥、命令注册（贡献点与 iframe 设计的主要参考）。
- Obsidian 插件：按 Vault 启用、设置页生成。
- Logseq 插件：沙箱 iframe + 消息桥 SDK。
- Zotero 7 插件：科研场景的菜单、条目扩展。
- Deno 权限模型：按域名的 `--allow-net` 授权粒度。

实现每个阶段前按 AGENTS.md 再查一次相关开源实现，记录取舍。

## 5. 分阶段计划

| 阶段 | 内容 | 验收 |
|---|---|---|
| M1 核心下沉 | broker 移到 `agentero-core::plugins`，`HostEnv` trait，Tauri 适配；`agentero plugin list/info/install/enable/grant/run/logs` | 现有插件测试全部通过；`plugin run` headless 跑通现有示例 |
| M2 CLI 注册 | manifest v2 `cli` 段、动态 clap 注册、命名空间冲突检查、`describe` / MCP 暴露、命令面板同步 | 示例插件指令可 `agentero hf daily --json`，`describe` 可见，MCP 可调用 |
| M3 能力全覆盖 | ops handler 目录化、权限类扩充、invariant 测试、SDK 类型生成、事件全集 | 所有 Stable op 可由插件调用；新增 op 无需改宿主 |
| M4 联网与常驻 | `net.fetch` / 流式、secrets、常驻 worker、双向协议、后台任务 | 示例插件流式请求、取消、限额；审计日志 |
| M5 声明式 UI | 开放菜单槽位、状态栏、侧栏、设置 JSON Schema、通知 / 对话框 / 进度、列表视图 | 全部贡献点能被 `agentero ui actions` 列出并触发 |
| M6 自定义界面 | iframe 协议、桥、Dockview `plugin` 视图、广场标签、`ui.registerAction` | 示例面板端到端，CLI 驱动截图验收 |
| M7 内置迁移 | DeepSeek、ChatGPT 生图、Google Drive、HF 每日论文改为随包插件 | 原入口 ID 与行为不变，宿主专用代码删除 |
| 后续 | 文件渲染器、签名、市场、OS 沙箱、移动端只读展示 | — |

## 6. 待定问题

1. `Internal` op 是否全部开放（按高风险授权），还是保留一份永不开放的名单（例如清空 Vault、改 Host 设置）？本文倾向保留一份很短的禁止名单。
2. 命名空间顶层注册是否默认开启？顶层更顺手，但会和将来的内置子命令抢名字。备选：只允许 `agentero x <namespace> …`。
3. 常驻 worker 在多窗口打开同一 Vault 时共享一个还是每窗口一个？共享省资源，但要处理窗口级 UI 路由。
4. 插件之间是否允许互相调用（插件 A 暴露 op 给插件 B）？本期倾向不做，只通过 CLI / MCP 间接调用。
5. ~~密钥是否本期就接系统钥匙串？~~ **已定：接。** OAuth refresh token 自 A 阶段起存系统钥匙串（Windows Credential Manager、macOS Keychain、Linux Secret Service，`keyring` crate），不再与 client secret 一起明文写进账号记录。理由：refresh token 是长期凭据，明文文件一旦随 Vault 或备份外流就等于交出账号；插件永远拿不到 refresh token，宿主只下发短期 access token。实现见 `crates/agentero-core/src/features/oauth.rs` 的 `TokenStore` / `KeychainTokenStore`。普通插件密钥（`agentero.secrets.*`）仍按 R2.5 存 owner-only 文件，后续可复用同一抽象。

**宿主 OAuth 能力（A 阶段已实现，`features::oauth`）**：系统浏览器 + `127.0.0.1` loopback 回调 + PKCE S256 + `state` 校验；同一时间只允许一单授权，新单会取消旧单（取消令牌在任何 `await` 之前同步注册）；`state` 不匹配只给那次请求返回 400，不终止当前授权；监听失败重试 5 次（间隔 200 ms），支持 manifest 指定固定端口与回调路径；`extraAuthorizeParams` 不能覆盖 `response_type` / `client_id` / `redirect_uri` / `state` / `scope` / `code_challenge*`；token 记录 `expiresAt`（提前 60 秒）与 `grantedScope`；刷新区分 `invalid_grant`（标过期、提示重新授权）与临时失败（保留 token 重试）；账号状态 `connected` / `expired` 带原因（`grantRejected` / `clientChanged` / `missingToken`）；`scopeStale` 由声明权限与实际授予权限比对，加上 API 权限不足上报；每个账号的读写与刷新按账号加锁，并发刷新去重。对外（前端与未来的插件接口）只返回元数据 `id` / `label` / `status` / `expiredReason` / `scopeStale` / `nickname`，不含任何 token 字节。

B 阶段 broker op 已按同一组语义落地，命名空间是 `oauth.*`：`oauth.accounts` / `oauth.connect` / `oauth.disconnect` / `oauth.setDefault` / `oauth.reportInsufficientScopes`（`crates/agentero-core/src/plugins/broker.rs` 的 `handler_for`）；`auth.*` 留在核心禁止名单（`ops/mod.rs` 的 `PLUGIN_FORBIDDEN_OPERATIONS`）。`oauth.connect` / `oauth.disconnect` 目前返回 `plugin_operation_unavailable`，见「实施状态」。客户端配置写在 manifest 的 `network.secrets[].oauth` 里。

### Research Lab 已登记但尚无插件 handler 的 op

- `lab.machines.probe`、`lab.machines.exec`、`lab.runs.start`、`lab.runs.logs`、`lab.runs.status`、`lab.runs.cancel`、`lab.runs.decide` 需要宿主处理 SSH 和后台任务。状态查询带刷新时也会更新本地记录。
- `lab.machines.add`、`lab.machines.remove` 修改应用级机器注册表，需要宿主确认。
- `lab.campaigns.update`、`lab.runs.propose`、`lab.runs.metric` 需要宿主写入守卫和实验状态同步。

这些 op 的插件调用返回 `plugin_operation_unavailable`。使用 CLI 可执行对应命令。已实现的插件 handler 见 [插件权限表](../backend/plugins.md)。
