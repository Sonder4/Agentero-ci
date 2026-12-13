# 本地插件系统

桌面应用支持从本机目录安装 JavaScript 插件，在每个本地 Vault 单独启用、授权和配置。插件代码不进入 React Webview，不自动执行 Vault 内代码。iOS、Android 与远程 Vault 不提供本地插件宿主。

设置页「插件」、命令面板的开发插件加载，以及 Vault 打开后的自动激活由 `src/lib/plugins/visibility.ts` 的 `pluginsSurfaceEnabled` 控制。当前桌面配置启用了该入口。

操作教程见 [使用本地插件](../usage/plugins.md)。

## 内置联网插件

打开本地 Vault 后，在「设置 → 插件」中启用 **ChatGPT 生图**或 **DeepSeek 搜索**。两者随应用提供，按 Vault 保存启用状态和凭据。从 Agent 输入框的「＋」菜单使用。

- **ChatGPT 生图**默认提供 Magpie 订阅连接。在本机 Magpie 登录 ChatGPT，并将「网关」页的密钥填入 Agentero。Host 请求固定的本机 Magpie 网关 `127.0.0.1:3425` 和 `codex/gpt-image-2.5`。也可以显式选择 OpenAI API 并填写该服务的 API Key。两条连接独立，切换连接需要重新输入对应密钥。每次生成一张 PNG，预览确认后可保存到 `assets/generated/`，不覆盖已有文件。参见 [Magpie Image](https://usemagpie.ai/docs/zh/images) 和 [OpenAI Images API](https://developers.openai.com/api/docs/guides/image-generation)。
- **DeepSeek 搜索**使用官方 API Key。网页搜索使用独立 Search/Fetch，分别返回网页列表与网页正文；普通和深度服务端搜索用 Responses API 的 `deepseek_web_search`，返回回答及来源。独立请求按厂商规则按次计费，服务端搜索按模型 token 计费。参见 [Search/Fetch](https://api-docs.deepseek.com/zh-cn/guides/search/) 和 [联网工具](https://api-docs.deepseek.com/zh-cn/guides/web_tools/)。

密钥保存于应用配置目录，使用与 Host 设置相同的 owner-only 文件选项，从未通过插件状态或 UI 自动化返回。配置页入口为 `settings.plugins.image.configure` 与 `settings.plugins.search.configure`；Agent 菜单入口为 `agent.composer.add.generateImage` 与 `agent.composer.add.deepseek.<mode>`。取消会停止本机请求；供应商收到的请求可能继续处理。当前入口由用户手动操作，Agent 的 MCP 自动调用及参考图编辑见 [后续设计](../development/agent-image-search-plugins.md)。

## Google Drive

内置 Google Drive 连接由 `src-tauri/src/integration/plugins/google_drive.rs` 管理。Rust core 执行 Drive REST 请求，桌面使用系统浏览器、随机 state 和 PKCE 完成 OAuth。账号摘要只含稳定 ID、邮箱、昵称和连接状态。下载要求 Vault 内的明确相对路径，并以原子方式保留已有同名文件。PDF 导入沿用本地论文入库管线。

默认仅桌面可使用连接。在桌面为账号打开移动访问后，已配对客户端可列出该账号、查看文件列表、将 PDF 导入共享 Vault。OAuth 凭据保留在桌面。使用方式见 [Google Drive](../usage/google-drive.md)。

## 使用

1. 运行 `pnpm tauri dev`，打开本地 Vault，在「设置 → 插件」选择「从文件夹安装…」。示例目录是 `examples/plugins/reading-tools`。
2. 安装后默认停用。打开开关，选择需要授予的权限并保存。授权只作用于设置窗口对应的 Vault；其他 Vault 需要单独授权。
3. 命令面板可执行插件命令；示例也向论文库行、文件树行和 PDF 选区菜单贡献操作。
4. 关闭开关撤销当前 Vault 的授权并取消执行。卸载删除包与授权，保留本机私有数据供重装使用。重新安装同 ID 的包视为更新，所有旧授权失效，需要重新启用。

debug 构建另有「加载开发插件…」：捕获目录源码快照，临时授予当前窗口只读权限。需要写权限的包应通过设置页安装和授权。改动源目录不会静默修改已安装/已加载的代码，需重新安装/加载。

## 包格式与 SDK

固定文件为 `manifest.json` 与 `main.js`。Manifest 上限 16 KiB，源文件上限 128 KiB；解析后的路径必须在所选目录内。支持单文件 ES module，不提供 Node、DOM、网络、文件 IO 或原生模块 loader。`apiVersion: 2` 的包可以带包内模块：入口文件（`main`，默认 `main.js`，上限 128 KiB）之外，加载时一次性快照包目录里的 `.js` / `.mjs` 文件交给 worker（`crates/agentero-plugin-host/src/manifest.rs` 的 `snapshot_modules`）。不跟随符号链接；最多扫描 2048 个目录项、128 个模块，入口与模块合计上限 192 KiB，超出报 `plugin_asset_limit` / `plugin_asset_too_large`。worker 拿不到文件系统访问，改动源码后要重新加载目录。

- `apiVersion`：当前为 `1`；兼容早期 `0`，拒绝更高代际。
- `id`、`version`、`name`：包身份、显示版本、多语言名称。
- `permissions`：声明权限；安装本身不授予这些权限。
- `commands`：最多 16 项，包含 `id` 与 en / zh-CN `title`。
- `menus`：将命令贡献到 `fileTree.item`、`library.row`、`pdf.selection`，可指定 `order`。
- `events`：订阅公开生命周期事件闭集，需要 `vault:read` 授权才接收数据事件。
- `settings`：最多 32 个 string / boolean / number 字段；包含多语言标题与默认值，宿主生成配置表单。

插件示例与 `sdk.d.ts` 类型声明已移出仓库（`chore: remove plugin examples`）；当前以本文与 `crates/agentero-plugin-host` 为准。公开导出：

```js
export async function activate(context) { /* 可选：本次会话初始化 */ }
export async function run(commandId, context) { /* 返回字符串或空值 */ }
export async function onEvent(event, context) { /* 可选：处理订阅事件 */ }
export async function deactivate(context) { /* 可选：尽力清理 */ }
```

**每次调用使用新的 JS 进程**，模块变量不跨调用保留。跨调用状态使用私有存储。`deactivate` 仅在空闲、仍有效的窗口卸载时尽力执行；忙碌、撤权、关窗或崩溃时直接取消，不能依赖该钩子保证数据持久化。不支持常驻后台进程或任意插件 React/HTML 界面。

上下文包含 `windowId`、`vaultId`（opaque 会话授权标识）、`paperRef`、`locale`、`relPath`、`selectionText`、`settings`、`event` 和 `payload`。菜单取点击对象的快照，命令面板取当前论文；不会因为稍后切换焦点而重新定位。插件结果只能是 JSON null，或最多 4096 字节的字符串，仅作为 Toast 文本显示。其它 JSON 值在宿主 `run()` 即为 `plugin_invalid_result`（桌面命令层仍保留同样的 4096 检查）。

## 数据 API 与权限

统一入口为 `await agentero.call(operation, args)`；错误为带 `code` 的 Error。宿主显式分派闭集操作，不透传 Tauri invoke，也不接受插件指定 Vault 或窗口。

| 权限 | 操作 |
|---|---|
| `vault:read` | `vault.list`、`vault.search`、`paper.list`、`paper.get`、`paper.paths`、`paper.semantic.status`、`paper.semantic.query`、`paper.notes.get`、`paper.tag.list`、`file.list`、`file.read`、`layout.list`、`layout.get`、`page.read`、`table.query`、`describe`、`mark.list`、`mark.get`（含选中文字）、`lab.machines.list`、`lab.campaigns.list`、`lab.campaigns.get`、`lab.runs.list`、`lab.runs.logs`† |
| `catalog:write` | `paper.set_read`、`paper.set_meta`、`paper.tag.add`、`paper.tag.rm`、`paper.tag.set`、`paper.semantic.rebuild` |
| `vault:notes:write` | `paper.notes.write` |
| `vault:write` | `file.write`、`paper.move`、`table.upsert`、`table.update_cells`、`mark.update`、`lab.campaigns.create`、`lab.campaigns.update`†、`lab.runs.propose`†、`lab.runs.start`†、`lab.runs.status`†、`lab.runs.cancel`†、`lab.runs.decide`†、`lab.runs.metric`† |
| `vault:delete` | `mark.delete` |
| `system:read` | `feed.list`、`feed.items`（订阅是应用级数据，不属于某个 Vault）、`lab.machines.probe`† |
| `system:write` | `feed.read`、`feed.remove`、`lab.machines.add`†、`lab.machines.remove`†、`lab.machines.exec`† |
| `oauth:accounts` | `oauth.accounts`、`oauth.setDefault`、`oauth.reportInsufficientScopes` |
| `oauth:connect` | `oauth.connect`、`oauth.disconnect` |
| 插件自身命名空间 | `storage.get`、`storage.set`、`storage.delete` |

† 标记的 Research Lab op 已登记授权，插件调用返回 `plugin_operation_unavailable`。运行入口及限制见 [CLI 文档](cli.md)。

`vault:delete`、`system:read`、`system:write`、`network:provider`、`ui:control`、`agent:tools`、`oauth:accounts`、`oauth:connect` 仅 `apiVersion: 2` 可声明。

`oauth:accounts` 只返回账号元数据（`id`、`label`、`status`、`scopeStale`、`isDefault`），用于让插件列出账号、设默认、上报权限不足；`oauth:connect` 用于发起和断开授权。两者都不返回访问令牌、刷新令牌或客户端密钥——令牌留在宿主，见下方「OAuth 账号」。

业务操作采用「默认开放 + 核心禁止名单」：core ops 的 stability 只表示契约成熟度，不决定能否调用；不在禁止名单里的操作都按其权限类授权（每个操作的权限见 `agentero describe <op>` 的 `permission`）。已授权但宿主尚无插件实现的操作返回 `plugin_operation_unavailable`，清单见 [插件平台差距](../development/plugin-platform.md#差距内置-cli--mcp-尚未走统一-handler-分派)。`vault.list` 只返回当前授权 Vault 的名称，不枚举其他 Vault。`page.read` 读取已有布局数据，不隐式启动 OCR。`paper.move` 复用 core 的目录、Catalog 与双链事务。表格写入与文件写入一样要经过宿主写入守卫，headless（CLI / MCP）下拒绝。

`paper.semantic.status` 接受空对象并返回已保存在授权 Vault 的索引计数。`paper.semantic.rebuild` 接受可选的 `prefix`、`offset`、`limit`、`force`。`paper.semantic.query` 接受 `query` 和可选的 `topK`。后两项使用桌面 Host 当前已就绪的本地模型，权限由上表控制。宿主校验目标范围，索引写入遵守 Vault 写入守卫。

### 核心禁止名单

`agentero_core::ops::PLUGIN_FORBIDDEN_OPERATIONS`，任何授权都无法打开，目录里对应操作的权限为 `reserved`。以 `.*` 结尾的项覆盖整个命名空间，包括以后新增的操作。

| 项 | 理由 |
|---|---|
| `credentials.*`、`secrets.*`、`auth.*`、`settings.credentials.*`、`provider.credentials.*`、`agent.credentials.*` | 读写用户的 API Key、令牌和登录态；泄露后影响超出 Vault。插件自己的密钥走插件私有存储。OAuth 账号元数据走独立的 `oauth.*` 命名空间（见上表），令牌本身永远不对插件开放。 |
| `vault.delete`、`vault.migrate` | 整库删除或迁移不可撤销，且会让其他窗口、同步和授权记录失效。 |
| `app.install`、`app.update` | 更新安装会替换宿主二进制，等于获得执行任意代码的能力。 |
| `plugin.*` | 插件管理（安装、授权、启停）必须由用户发起，否则插件可以给自己或其他插件提权。 |

`ops` 的 invariant 测试保证：名单很短（≤ 12 项）、不含裸 `*`；目录里只有命中名单的操作是 `reserved`，且没有 handler；`file.delete`、`paper.delete` 等普通破坏性操作不在名单内，而是要求单独的 `vault:delete` 授权。

文本读取返回 `content` 与 SHA-256 `revision`。写入必须提供 `expectedRevision`，不匹配返回 `plugin_revision_conflict`；替换 NOTES 保留原 frontmatter。正文上限 128 KiB，支持 replace / append。隐藏目录、AGENTS.md、路径越界、符号链接及通过普通文件写接口改 NOTES 均拒绝。

执行时的未保存路径快照和编辑器状态更新共同保护未保存内容。同一 Vault 同时被多个窗口持有时，插件文本写入和论文移动直接拒绝；这版不尝试跨窗口编辑事务。磁盘版本检查是乐观并发控制，不提供对外部编辑器的文件锁。已经开始的 blocking 业务事务可能完成，取消不回滚已完成写入；进程结果会被丢弃。

### OAuth 账号

插件需要用户授权的外部账号时，在 manifest 里声明，宿主负责浏览器授权、令牌保存和请求注入，插件只拿到账号元数据。

```json
"network": {
  "hosts": ["www.googleapis.com", "oauth2.googleapis.com"],
  "secrets": [{
    "key": "drive",
    "label": { "en": "Google Drive", "zh-CN": "Google 云端硬盘" },
    "source": "oauth",
    "inject": {
      "header": "Authorization",
      "format": "Bearer {value}",
      "hosts": ["www.googleapis.com"]
    },
    "oauth": {
      "authorizeUrl": "https://accounts.google.com/o/oauth2/v2/auth",
      "tokenUrl": "https://oauth2.googleapis.com/token",
      "scopes": ["https://www.googleapis.com/auth/drive.file"],
      "pkce": true,
      "extraAuthorizeParams": { "access_type": "offline" },
      "identity": {
        "url": "https://www.googleapis.com/oauth2/v3/userinfo",
        "labelPath": "email"
      }
    }
  }]
}
```

`network.secrets` 可省略，旧清单照常安装。字段含义：

| 字段 | 说明 |
|---|---|
| `key` | 插件在 `oauth.*` 和 `net.fetch` 的 `secret` 参数里使用的名字 |
| `source` | 目前只有 `oauth`；其他值会被宿主拒绝，为将来留出扩展位 |
| `inject` | 宿主注入凭据的方式：`header` 名称、`format` 模板（`{value}` 换成访问令牌）、允许接收该头部的 `hosts` |
| `oauth.clientId` / `clientSecret` | 可选，仅用于插件自带客户端；`clientSecret` 会被解析但不读取——写在插件里的密钥等于公开。不填则用宿主内置客户端 |
| `oauth.pkce` | 是否使用 PKCE（`S256`） |
| `oauth.extraAuthorizeParams` | 额外授权参数，如 `access_type=offline` |
| `oauth.identity` | 授权后用来取账号标签的端点与字段路径（如 `email`） |
| `oauth.callbackPort` / `callbackPath` | 可选固定回调端口与路径；不填则用临时端口 |

`net.fetch` 和 `net.download` 都可以带 `secret` 指定用哪份凭据，`account` 指定用哪个账号（省略则用默认账号）：

```js
await agentero.call("net.fetch", {
  url: "https://www.googleapis.com/drive/v3/files",
  secret: "drive",
  account: "user@example.com",
});
```

宿主只在目标主机命中 `inject.hosts` 且该主机也在 `network.hosts` 里时附加头部；重定向到别的主机会丢弃该头部。插件始终看不到令牌值。

### 下载到 Vault：`net.download`

`net.fetch` 只处理文本，响应上限 192 KiB。下载论文、附件这类二进制文件用 `net.download`：

```js
const result = await agentero.net.download(
  "https://www.googleapis.com/drive/v3/files/abc?alt=media",
  "papers/demo/paper.pdf",
  { secret: "drive", account: "user@example.com" },
);
// { path: "papers/demo/paper.pdf", bytes: 1048576, sha256: "…", url: "…" }
```

| 项 | 说明 |
|---|---|
| 参数 | `url`、`path`（Vault 内相对路径）、可选 `secret` / `account` |
| 返回 | `path`、`bytes`、`sha256`、`url`；**不含文件内容** |
| 写入方式 | 先写同目录临时文件，全部收完并校验大小后原子改名；失败、超限或超时删除临时文件，目标路径不留残片 |
| 路径校验 | 走与其它插件写入相同的 `target` 规则（拒绝隐藏路径、`AGENTS.md`、符号链接、越界），并过宿主写入守卫 |
| 大小上限 | 512 MiB（`MAX_DOWNLOAD_BYTES`） |
| 超时 | 30 秒（`DOWNLOAD_TIMEOUT`），与最长的调用时限 `CLI_TIME_LIMIT` 一致。broker 等待时间计入调用时限，所以实际上限是两者中较小的那个：headless CLI 调用最多 30 秒，界面命令只有 5 秒（`TIME_LIMIT`）。下载途中超时（无论是下载自身的时限还是 worker 的调用时限先到）都返回 `plugin_download_timeout`，message 为 `the download took longer than 30 s; the file is too large or the network is too slow`，临时文件随之删除 |
| 域名 | 与 `net.fetch` 相同：manifest 声明 + 逐跳 `net:<host>` 授权，重定向到未授权域名即拒绝 |
| 状态码 | 非 2xx 返回 `plugin_network_status:<code>`，不写文件 |

**已知限制**：`net.download` 是同步 broker 调用，没有进度和取消，超时是唯一的时限手段。异步 handler 与进度 / 取消协议见 [plugin-platform.md](../development/plugin-platform.md#差距异步-handler-与进度--取消协议)。

权限分两级：`oauth:accounts` 列出账号、设默认、上报权限不足；`oauth:connect` 发起和断开授权。授权流程由宿主执行（打开浏览器、等待回调、保存令牌）。broker handler 目前是同步函数，`oauth.connect` 与 `oauth.disconnect`（要联网撤销授权）都返回 `plugin_operation_unavailable`；交互式授权入口由应用界面提供，等异步 handler 协议落地后再开放给插件。

## 存储、会话和故障处理

`plugins.json` 与 settings.json 同目录，沿用 schemaVersion 1，并保留未知顶层/条目字段。已安装条目保存 manifest、源码快照以及以 canonical Vault 路径为键的 scopes（enabled / grants / settings）。最多 32 个包；更新清空 scopes。

私有存储在 `$XDG_DATA_HOME/agentero/plugins/<pluginId>/<vault-path-hash>.json`，按插件和 Vault 隔离，配额 128 KiB。配置和存储不写入 Vault，不随 Vault 同步，不是密钥保险库。

宿主以实际 IPC 调用窗口定位授权，并检查该窗口仍持有 Vault。切库/关窗撤销实例；启停、授权变化、更新或卸载广播刷新各窗口的注册。前端 generation 与串行恢复队列过滤迟到加载和结果，命令注册与菜单订阅均可释放。

- 每个实例只允许一个在途进程；前端队列最多 16 项。
- 连续三次调用失败时暂停该窗口的实例，提示用户重新启用。
- JS 堆 32 MiB、栈 256 KiB。用户脚本时限 5 秒（`TIME_LIMIT`）；headless CLI 调用（invocation `context.kind == "cli"`）放宽到 30 秒（`CLI_TIME_LIMIT`），给已授权的 IO 留出等待时间。时限从子进程写完 `ready`、开始执行用户代码时起算，期间等待 broker 调用的时间也计入；QuickJS interrupt 与父进程剩余交换共用这一时刻。进程启动、装载运行时和读取 invocation 不计入这 5 秒，另有 30 秒启动预算，超时为 `plugin_worker_start_timeout`。
- 协议帧：Call 的回复、Done、Failed 单帧 256 KiB。第一条父→子 Invocation 单独限额 2 MiB（128 KiB 源码经 JSON 转义后会膨胀，再加上已有上限的 selection / payload / settings）。超过 2 MiB 返回 `plugin_frame_too_large`，且不启动进程。Done 超过 256 KiB 时子进程改写 Failed，而不是直接退出。
- 最多 64 次 `Call`（broker 调用）。`ready` 不计。第 65 次 Call 不调用 broker，终止子进程并返回 `plugin_call_limit`。64 次调用后的 Done 仍然成功。
- 子进程在装好内存、栈和 interrupt 之后、执行用户代码之前写一帧 `{"type":"ready","cleanEnv":true|false}`。`cleanEnv` 仅表示子进程里 `std::env::vars()` 是否为空，不暴露给访客 JS。`run()` 会清空子进程环境。
- 失败码只由 worker / supervisor 选择，访客脚本文本不能冒充。`run()` 的 `Err` 在 release 中只有码；debug 构建在 message 非空时为 `code: message`。`throw "plugin_permission_denied"` 是 `plugin_exception`，不是 `plugin_permission_denied`（该码仍只出现在访客可见的 broker 拒绝里）。
  - `plugin_exception`：访客抛错或 QuickJS 异常。message 为访客文本，换行改空格，最多 500 字符。
  - `plugin_timeout`
  - `plugin_worker_start_timeout`
  - `plugin_frame_too_large`
  - `plugin_invalid_frame`
  - `plugin_invalid_result`
  - `plugin_call_limit`
  - `plugin_cancelled`
  - `plugin_worker_missing`
  - `plugin_worker_failed`：其余 spawn / IO 失败。码不用操作系统原文；message 可带简短清洗后的系统说明。
- 桌面进程不再把 GUI 可执行文件重新执行成插件 worker。解析顺序：`AGENTERO_PLUGIN_WORKER`（已设置且该路径是文件）、当前可执行文件同目录的 `agentero-plugin-host`（Windows 同时接受 `.exe`）、debug 构建再找 workspace `target/debug` 与 `src-tauri/target/debug`。都没有则 `plugin_worker_missing`，不会回退到 GUI。spawn 仍附带 `--agentero-plugin-worker`，以免路径误指向 GUI 时打开窗口（GUI 在 Tauri 与 single-instance 之前仍会走 worker 早退）。worker 是普通控制台子系统二进制；Windows 上 supervisor 仍设 `CREATE_NO_WINDOW`。
- 解析顺序仍是：`AGENTERO_PLUGIN_WORKER`（已设置且该路径是文件）、当前可执行文件同目录的 `agentero-plugin-host`（Windows 同时接受 `.exe`）、debug 构建再找 workspace `target/debug` 与 `src-tauri/target/debug`。都没有则 `plugin_worker_missing`，不会回退到 GUI。桌面发行包用 Tauri `bundle.externalBin`（`binaries/agentero-plugin-host`）附带真正的控制台二进制：macOS 放在 `Contents/MacOS/agentero-plugin-host` 并按可执行文件签名，Windows/Linux 放在 exe 旁边，所以上面的同目录查找在安装包里也能命中。开发和 CI 在 `tauri-build` 之前用 `pnpm plugin-worker:stage`（release 为 `pnpm plugin-worker:stage:release`，即 `scripts/prepare-plugin-worker.mjs`）把 `src-tauri/binaries/agentero-plugin-host-<triple>` 准备好；`tauri-build` 再复制到应用 exe 同目录。`cargo test -p agentero-plugin-host` 仍直接跑 crate bin。iOS/Android 的平台配置保持 `externalBin: []`，`beforeBuildCommand` 仍只是 `pnpm build`，没有插件宿主。
- 子进程清空继承环境；超时、取消和协议错误均终止并回收子进程。

这是受限 API 与进程故障隔离，**没有实现抵御引擎/native 漏洞的操作系统沙箱**。应只启用信任的本地代码。

## 验证与范围

```bash
cargo test -p agentero-plugin-host
cargo test -p agentero --lib integration::plugins
AGENTERO_UPDATE_BINDINGS=1 cargo test -p agentero export_typescript_bindings
pnpm exec vitest run test/development-plugins.test.ts test/menu-contributions.test.ts test/command-registry.test.ts test/lifecycle-vault-scope.test.ts
pnpm typecheck
pnpm tauri dev
```

也可用 `cargo run -p agentero --features bindings-export --example export_bindings` 单独生成 IPC 类型。

验收应覆盖安装默认停用、按 Vault 授权、菜单对象与选区、事件/存储、修改设置、停用/重启恢复、更新撤权和卸载；异常场景包括未授权调用、旧版本写入、未保存编辑、多窗口写入拒绝及失控脚本取消。

2026-10-22 macOS 开发版验收：`pnpm tauri dev` 编译启动当前源码；为 UI 自动化附加临时 `.app` 外壳，使用同一 debug 二进制与 `localhost:1420` Vite 服务，独立 XDG 配置/数据和临时 demo Vault。实际通过：目录安装默认停用、权限说明与设置保存、论文行标记已读、PDF 选区追加 NOTES 并实时刷新、事件阅读计数、命令面板执行、进程重启后恢复、撤销写权限返回 `plugin_permission_denied`、停用移除命令、同 ID 更新清空授权，以及卸载保留私有存储。首次冷启动曾触发当时的 5 秒超时保护（启动耗时算进了访客预算）；现已把进程启动放到单独的 30 秒预算里，访客脚本仍是 5 秒，限额没有放宽。那次验收里的 `plugin_permission_denied` 是 broker 拒绝进入访客 `error.message`；进程级失败现在只用上面的闭集错误码。

自动化验证覆盖 8 个 Host 插件测试、`cargo test -p agentero-plugin-host` 的 18 个通过（库内 4、`tests/process.rs` 14；该二进制与 doc 测试均为 0）、39 个前端相关测试，以及 IPC 类型导出检查。类型检查、前端生产构建和 Rust Clippy 通过。未保存编辑和多窗口写入拒绝尚未完成 GUI 手工复测，不能把上述验收视为跨平台发布验收。

后续范围：Windows/Linux 实机验收、操作系统沙箱、常驻长任务、跨窗口编辑事务，以及在线市场、自动更新、签名发布。市场与发布不属于本地初版。

插件 `paper.set_meta` 接受 `ref` 与 MCP 元数据工具相同的字段。标题变化可能更新 NOTES aliases，因此也遵守宿主的未保存编辑与路径校验。
