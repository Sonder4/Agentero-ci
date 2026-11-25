# 开放插件平台：需求与设计

状态：草稿，未实现。已实现的本地插件契约见 [docs/backend/plugins.md](../backend/plugins.md)，本文只写要扩展的部分。

## 1. 背景

### 1.1 现状

现在的插件系统是一个受限的本地初版：

| 方面 | 现状 | 代码位置 |
|---|---|---|
| 运行时 | QuickJS（`rquickjs`），**每次调用新起一个 worker 进程**，5 秒脚本时限、32 MiB 堆、最多 64 次 broker 调用 | `crates/agentero-plugin-host/src/{runtime,supervisor,protocol}.rs` |
| 包格式 | 固定 `manifest.json` + 单文件 `main.js`（≤128 KiB），无模块加载、无静态资源 | `manifest.rs` |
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
| Google Drive | `google_drive.rs` | net、secrets、OAuth 回调（需新增 `auth.openBrowser` + 回环回调能力）、`paper:import` |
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
5. 密钥是否本期就接系统钥匙串（macOS Keychain、Windows Credential Manager）？
