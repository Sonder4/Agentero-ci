# 移动端前端与 iOS 远程连接

> 状态：**M1 已实现，M2 已提交 TestFlight（内测）**；iOS 发布已冻结（2026-10-16）：不再随 tag 自动构建上传，需要时手动触发 `ios-testflight.yml`。当前移动端已包含二维码/配对链接连接、连接状态恢复、论文库搜索、PDF 分块缓存、NOTES 编辑、桌面 Agent 流式输出与权限应答、ACP Agent 切换、历史会话恢复和移动端侧栏；多主机/LAN 回退仍在后续范围。面向用户的操作说明见 [移动端](../usage/mobile.md)。

> **以实现为准**：§2–§6 保留设计阶段的方案记录，部分细节与当前代码不同：身份落盘为 `bridge/identity.json`（含 `agt_` server id）与 `devices.json`，而非 `server-id` / `keypair.json`；Host 与客户端断线后固定 2 秒重连，没有 10 秒应用层 ping 与指数退避；没有 `vault_changed` 广播、「重新生成身份」按钮或 LAN 回退。已实现的协议、RPC 列表与持久化见 [../backend/bridge.md](../backend/bridge.md)。
> 决策：iOS **不做本地 Vault**，App 是桌面端的纯远程客户端 —— 扫码配对后经 **relay + 端到端加密** 连接电脑上的 Agentero，读写电脑上的库，并驱动电脑上的 BYOA Agent。
> Android：已初始化 Tauri Android 目标（`src-tauri/gen/android`，包名 `com.poco_ai.agentero`）。手机与 iOS 相同，是桌面端的远程客户端；平板额外支持本地 Vault 存储：`src-tauri/src/app/android_storage.rs` 经原生 `gen/android/.../VaultStoragePlugin.kt` 在共享的 `Documents/Agentero` 下分配 Vault 目录、通过 SAF 选择并导入目录树、把应用私有目录复制到共享目录，Rust core 仍按普通路径读写。SAF 导入保留子项名称的前导点，`.agentero`（Catalog 与 Vault 身份）、`.agents`、`.git` 等隐藏目录原样复制，只替换非法字符并拒绝 `.` / `..`（`VaultPaths.entryName`）；新建的顶层 Vault 名才去掉前导点（`vaultName`）。复制到共享目录（`copyToShared`）和删除私有目录（`deletePrivateDir`）只接受带 `.agentero` 标记目录、直接位于应用存储根下的真实目录（`VaultPaths.privateVault`），存储根本身、嵌套路径、`databases` / `shared_prefs` / Bridge 身份目录和符号链接都拒绝；复制跳过符号链接，删除不跟随链接（`deleteTree`）。这一条是 #56 的修复。命令为 `android_storage_*`，错误以 `{code, message}` 返回，如 `CANCELLED`、`PERMISSION_DENIED`、`PERMISSION_REVOKED`）。`src/main.tsx` 经 `isMobileApp()`（`src/lib/core/tauri.ts`，iOS/Android UA 检测）加载同一移动壳；liteparse、菜单事件等桌面能力用 `cfg(not(any(target_os = "ios", target_os = "android")))` 一并排除。本地调试：`pnpm tauri android dev` / `pnpm tauri android build --apk`（需 ANDROID_HOME + NDK）。本地有 `src-tauri/gen/android/app/keystore.properties` 时，`--debug` 包也用该文件里的 release 证书签名（`build.gradle.kts` 的 `buildTypes.debug` 与 release 共用同一个 `signingConfig` 条件），这样才能 `adb install -r` 覆盖平板上已有的 release 包；没有该文件时仍用默认调试证书。`gen/android` 是 `tauri android init` 生成的目录，重新生成后要检查这条 `signingConfig` 是否还在，缺了就补回。发布：`.github/workflows/release.yml` 的 `android` job（与 `installers`/`cli` 并行，同一 draft release）在 tag 推送时构建签名 APK `Agentero_<版本>_aarch64.apk`；需 `ANDROID_KEYSTORE*` secrets，缺失则跳过该 job 而不阻塞桌面发布。

平板沿用桌面工作区：顶部的图标可直接打开设置；文件树和 PDF 支持滑动滚动，静止长按分别打开菜单或选择文字。文件树菜单不显示 Android 无法使用的文件管理器和终端入口。连接电脑的 Vault 时，还会隐藏当前客户端未接通的文件夹新建、剪切粘贴、移动、重命名、清空回收站及部分论文库批量操作；普通文件新建和删除仍可用。广场内嵌页面使用 Android WebView 可识别的代理地址。Android WebView 的自定义协议拿不到请求正文（[Wry #1448](https://github.com/tauri-apps/wry/issues/1448)），ModelScope 代理页面把同源 `/api/` 写请求的正文（上限 64 KiB）放进 `x-agentero-body` 请求头，Host 只接受来自本代理页面的该请求头。列表加载失败时，用页面工具栏的按钮在系统浏览器打开。

平板界面沿用桌面样式，但按 85% 密度显示（`--tablet-ui-scale`），纯图标按钮及其图标用 95%（`--tablet-icon-scale`）：外观设置 100% 时 1rem 为 13.6 dp，纯图标按钮视觉宽约 34.2 dp，触控区仍按 44 / 48 dp 计算，不随密度缩小。字号、控件、栏高和左侧栏宽度的完整规则见 [tablet-sizing.md](tablet-sizing.md)。

移动端侧栏和「设置 → 移动端访问」在连上电脑后显示连接路径标签（`src/components/mobile/connection-path-label.tsx`）：直连 / 中继、传输类型（IPv6、局域网 IPv4、公网 IPv4、iroh relay、WSS relay）和往返延迟，如「直连 · 局域网 IPv4 · 12 ms」。直连为绿点，中继为琥珀点。配对后自动尝试直连，连不上才走中继。

版面解析（插图、表格、文字）在平板本机运行：模型约 130 MB，首次使用时下载，经 `http://agentero-model.localhost` 提供给 WebView。本地 Vault 上导入论文会自动排队解析，打开已有论文不会自动解析，点图表面板的解析按钮手动运行；电脑端 Vault 只有链路断开时才要求连接电脑，强制重新解析按钮在这类 Vault 上不显示（桥接不转发该任务）。PDF 正文解析仍只在电脑上进行。

设置里没有 Agent 分类，arXiv Daily 和 Agent 输入框不显示打开 Agent 设置的入口。

全文翻译和重排也在平板本机运行：`translate_text` 由平板 Host 用平板自己的 `settings.json` 发出，所以平板设置里有「翻译」分类（默认服务、目标语言、检测连接、导入后自动翻译、缓存开关），默认服务列表不含 Agent。本地 Vault 不连电脑即可在阅读器里切到译文视图，得到保留图表和公式的重排译文，再从下载菜单导出。导出用系统「新建文档」对话框（SAF），写入用户选定的 `content://` 文档。字体首次从 ModelScope 下载，缓存在应用缓存的 `pdf-fonts` 下；缓存写不进去时仍用已校验的字体继续。翻译服务连不上时，提示里写明原因（超时、域名解析、TLS、连接被拒等），并给出打开翻译设置的按钮；换服务后重新点译文即可重试，不会自动改用另一家服务。重启后恢复上次的译文或对照视图只显示已缓存的译文，不会重新发送论文；要继续翻译缺的部分，点「部分译文」提示里的补全或重新点「译文」。点停止会取消这篇论文所有排队和运行中的全文翻译任务，停止后才返回的译文不再写入；0.16.9 验收观察到停止后仍有新任务入队的反例，见下面的验证边界。电脑端 Vault 的翻译、译文写回与导出没有单独验证，不要当作已支持。

导入本地 PDF：魔术棒的文件选择在 Android 上返回系统选择器的 `content://` 文档，Host 先把每个文档暂存到应用缓存再入库（`src-tauri/src/features/paper/import/commands/android_pdf.rs`）：同一文档按 URI 去重，切换到别的 Vault 或取消任务时中止传输并清理暂存目录，成功后走与桌面相同的本地 PDF 入库和元数据识别，全程不申请全盘存储权限。平板还可以从配对电脑已连接的 Google Drive 导入 PDF（`src/components/sidebar/tablet-drive-import.tsx`），账号和授权都在电脑端。

验证边界（2026-11-30）：平板正式包 0.16.9（`com.poco_ai.agentero`）上，合成的 2 页 PDF 完成导入、翻译（21/21 段写入）和中文重排，公式与图表正常显示，并截到对照视图；译文与双语两种 PDF 经 SAF 导出后回读校验通过。停止翻译后仍观察到新的任务入队：日志先出现翻译的 `result=requested`，之后才出现 `restore=partial`，原因待查（`tmp/acceptance/local-embedding/` 的 `l-log-stop.txt`），不能写成「停止后保持零请求」。0.16.6 的隔离 QA 包（`com.poco_ai.agentero.translationqa`）因为系统文件选择器过滤 PDF，端到端用例未执行。平板 85% / 95% 密度目前只有浏览器夹具和单元测试，没有真机验收记录；发布前需在平板上复核字号、按钮和触控区。

---

## 1. 背景与决策

### 1.1 为什么改方案

原 iOS 预留方案（`src-tauri/src/app/handlers.rs` 的 `common_commands!` 集）假设 iOS 设备**本地持有 Vault**：iOS 分支注册了 `vault_tree_build`、`paper_list`、`vault_search` 等本地磁盘命令，但不含 `agent_run_once`（BYOA 需要 spawn 本机 CLI 子进程，iOS 沙箱做不到）、不含全部 `remote_*`（SSH 依赖系统 OpenSSH，iOS 没有）。

这条路线的问题：

- iOS 上没有可用的 ACP Agent（无法 spawn `claude` / `codex` 等 CLI）→ 核心能力缺失；
- 本地 Vault 需要 iCloud/文件同步方案，与 local-first 的「catalog.sqlite 单写者」冲突；
- 手机上维护第二份库，与「电脑是科研工作台」的产品定位不符。

### 1.2 新定位

**iOS = 电脑端 Agentero 的远程遥控器 + 阅读器**：

- 文件与 catalog 权威**始终在电脑**；iOS 只有缓存，没有事实来源；
- Agent 全部在电脑上运行（复用现有 ACP/BYOA 链路），iOS 只发指令、看流式输出、答权限弹窗；
- 配对与连接体验照搬 paseo：**桌面出二维码 → 手机扫码 → relay 中转 + E2EE**，任何网络环境可用，无需公网 IP / 端口转发 / VPN。

---

## 2. paseo 机制调研摘要

调研对象：**源码仓库** [`getpaseo/paseo`](https://github.com/getpaseo/paseo)（monorepo，clone 于 `~/f/paseo`，约 0.2.3）+ 本机 `@getpaseo/cli` 0.1.53 发行产物 + 本机 `~/.paseo/` 运行时数据。下文路径均相对 `~/f/paseo`。

> **许可证约束（重要）**：当前 `getpaseo/paseo-relay` 仓库为 **Apache-2.0**；Agentero 是 **MIT**（`LICENSE`）。Relay 的维护 fork 为 [`poco-ai/paseo-relay`](https://github.com/poco-ai/paseo-relay)，保留上游许可证、归属与 fork 关联。Bridge 与应用协议仍由 Agentero 独立实现，不能把 Paseo 的其他 AGPL 组件或源码带入本仓库。

### 2.1 三方架构

| 角色 | 说明 |
|---|---|
| Client | 移动 App（Expo/React Native，`packages/app`）/ Web App（`app.paseo.sh`），协议 `role=client` |
| Server（daemon） | Node 守护进程（`packages/server`），默认监听 `127.0.0.1:6767`，同时**主动出站**连 relay |
| Relay | 官方 relay 是**独立开源 Elixir 服务** [`getpaseo/paseo-relay`](https://github.com/getpaseo/paseo-relay)；monorepo 内另有 Cloudflare Workers + Durable Objects 适配（`packages/relay/src/cloudflare-adapter.ts`，按 `(版本, serverId)` 一个 DO 实例）。两者都只做 WS 帧转发，**不持有明文** |

选路（`public-docs/security.md`）：**relay 为推荐路径**（daemon 出站，无需开端口）；直连支持 TCP / Unix socket / named pipe，其中 socket/pipe 仅 CLI 可用，移动端与 Web 必须走网络。直连**不加密**，官方建议配合 Tailscale + 密码认证。

### 2.2 二维码内容

daemon 首次启动生成两个长期身份（`$PASEO_HOME`，默认 `~/.paseo/`）：

- `server-id`：`srv_` + 9 随机字节 base64url，兼作 relay 会话 ID；
- `daemon-keypair.json`：Curve25519（NaCl box）静态密钥对，`0600`。

`paseo onboard` / `paseo daemon pair` 组装 **ConnectionOfferV2**（`packages/protocol/src/connection-offer.ts:9-17`）并渲染二维码：

```
https://app.paseo.sh/#offer=base64url({
  v: 2,
  serverId: "srv_…",
  daemonPublicKeyB64: "<32B 公钥>",
  relay: { endpoint: "relay.paseo.sh:443", useTls?: true }
})
```

QR = App URL + fragment 中的 offer；解析入口 `parseConnectionOfferFromUrl`（同文件 :56）。**没有 token、没有挑战值、没有局域网 IP**——offer 是 relay-only。

### 2.3 配对与 E2EE 握手

1. App 解析 `#offer`，连 `wss://relay…/ws?serverId=…&role=client&v=2`；relay 分配 `connectionId` 并通过 daemon 的控制通道通知它；
2. daemon 为该 connectionId 建一条 `role=server&connectionId=…` 数据 WS；
3. App 生成临时 NaCl 密钥对，发**明文** `{"type":"e2ee_hello","key":<clientPub>,"capabilities":{"binaryCiphertext"?}}`；双方 X25519 ECDH 得共享密钥，daemon 回 `{"type":"e2ee_ready"}`（`packages/relay/src/encrypted-channel.ts:41-68`）；
4. 之后全部流量 XSalsa20-Poly1305 加密（`[24B nonce][密文]`，按 capability 走二进制帧或 base64 文本帧）；
5. 握手可重试：client 未收到 `e2ee_ready` 时可重发 `e2ee_hello`，daemon **重发 ready 但不换密钥**（同文件 :44-51 注释）。

**认证模型**（`public-docs/security.md` 明确承认）：daemon 在握手完成前不处理任何命令，故 relay 无法冒充；但**客户端不被认证**——「QR 码/配对链接就是密码，拿到即可连接」。轮换方式：重启 daemon 生成新会话。直连路径另有可选**密码认证**：bcrypt 存 `config.json`，HTTP 用 `Authorization: Bearer`、WS 用 subprotocol 认证，`/api/health` 豁免。

### 2.4 移动端配对实现（源码）

| 关注点 | 证据 |
|---|---|
| 扫码界面 | `packages/app/src/app/pair-scan.tsx`：`expo-camera` `CameraView`，`barcodeTypes:["qr"]`；只接受含 `#offer=` 的载荷；扫到后先 `connectToDaemon` 探活拿 hostname，再 `upsertConnectionFromOfferUrl` 落库 |
| 三种添加方式 | `packages/app/src/components/add-host-method-modal.tsx`：**直连**（手动 host:port）/ **扫码**（F-Droid 构建下隐藏）/ **粘贴配对链接**（`components/pair-link-modal.tsx`）。无 mDNS 发现 |
| 多台电脑 | `packages/app/src/types/host-connection.ts:40-48` `HostProfile{serverId,label,connections[],preferredConnectionId,...}`；一台 host 可有多条通道（`relay` / `directTcp` / `directSocket` / `directPipe`），按候选顺序回退；`orderHostsLocalFirst` 本机优先 |
| 持久化 | `packages/app/src/runtime/host-runtime.ts:1362` —— host 列表落 **AsyncStorage**（非 Keychain/SecureStore）；`utils/client-id.ts` 的 clientId 同样 AsyncStorage |
| 深链 | `packages/app/src/app/_layout.tsx:618-655` `OfferLinkListener`：App 外点配对链接可直接入库 |
| 首启 | `packages/app/src/components/welcome-screen.tsx` → `pair-scan?source=onboarding` → 成功后 `router.replace(hostRoot)` |

### 2.5 应用协议与推送

- 协议 schema 集中在 `packages/protocol/src/messages.ts`（zod，被 server/client/app 共享，另有 `generated/`）：外层 `hello`（clientId / clientType / protocolVersion / capabilities）+ `ping/pong` + `session` 包裹；内层大 discriminated union（agent 流式 timeline、权限请求/应答、文件浏览、终端 PTY、git/PR、schedule/loop…），`requestId` 关联，`clientId` 作会话键支持断线恢复。
- 传输抽象在 `packages/client/src/`：`daemon-client-websocket-transport.ts`（直连）与 `daemon-client-relay-e2ee-transport.ts`（relay + E2EE）实现同一 `daemon-client-transport-types.ts` 接口，`daemon-client.ts` 之上不感知选路。
- 推送：App 上报 Expo push token（`register_push_token`）→ daemon 持久化 `push-tokens.json` → agent 需关注且**无前台活跃客户端**时，`packages/server/src/server/push/push-service.ts` 直接 POST Expo Push API。

### 2.6 借鉴与不照搬

| 借鉴 | 不照搬 |
|---|---|
| offer-in-QR（serverId + 公钥 + relay 地址），无账号体系 | Paseo 的其他 AGPL 组件和源码；Relay fork 仅使用 Apache-2.0 授权部分，并保留上游 LICENSE 与 fork 关联 |
| relay 只转发密文、daemon 出站连接（无公网暴露面） | 客户端零认证（「QR 即密码」）：我们加**配对确认 + 设备密钥**（见 §5.3） |
| E2EE：静态 daemon 公钥 + 临时 client 密钥 ECDH，握手前不受理命令 | 直连明文 + 可选 bcrypt 密码：我们的直连也走同一套 E2EE |
| 多 host / 多通道 profile + 候选回退 + 深链配对 | host 凭据存 AsyncStorage：我们存 **iOS Keychain** |
| 双层 WS 协议、requestId 关联、断线会话恢复；transport 接口统一 | Expo 推送与 Node daemon：我们是 Tauri iOS + Rust Host（见 §8.4） |


---

## 3. 总体架构

```
┌─────────────┐   wss (E2EE 密文)   ┌──────────────┐   wss (出站)   ┌───────────────────────┐
│  iOS App    │ ◄────────────────► │    Relay      │ ◄───────────► │  桌面 Agentero (Host)  │
│  (Tauri 2,  │                    │ (Elixir/OTP,  │               │  features/bridge/      │
│   复用 src/) │                    │  仅密文转发)  │               │   ├ RPC → 现有命令面    │
└─────────────┘                    └──────────────┘               │   ├ 事件转发 agent:* 等 │
      扫码 ▲                                                       │   └ 设备配对/密钥       │
          └── 桌面 Settings → 远程访问 → 显示二维码 offer            └───────────────────────┘
```

- **桌面 Bridge**（新 feature `src-tauri/src/features/bridge/`）：桌面 App 内的连接端点，不是独立进程。开关在 Settings → 远程访问（默认关）。开启后向 relay 建立控制通道，并为每个已配对设备的连接建数据通道。
- **Relay**：**自建**（决策已定，见 §3.1）。使用本仓库 `server/agentero-relay/` 的 Node.js Paseo-compatible relay，由用户部署在自己的服务器上；拓扑沿用 `serverId` 路由 + 纯密文转发，Agentero 的 Bridge/E2EE 仍独立实现。
- **iOS App**：Tauri 2 iOS 壳 + 复用现有 React 前端；不注册任何本地 Vault 命令，所有数据经 Bridge RPC。

### 3.1 Relay 服务（自建）

relay 解决的唯一问题：手机在外网、电脑在 NAT 后面，双方都无法主动连对方 —— relay 是公网**会合点**。它不存数据、不解密、无数据库；因为上层已 E2EE，relay 只见 IP / 时间 / 包大小。本质是一个按 `serverId` 配对两条 WebSocket 的交换机。

**技术选型**：本仓库 `server/agentero-relay/` 使用 Node.js + `ws` 实现单节点 Paseo-compatible relay，作为独立服务运行，由 Caddy 终止 TLS。它只做 `serverId` 路由、控制消息和密文帧转发；后续需要多节点时可在不改变 Bridge 接口的前提下替换实现。Relay 不解析上层协议，只处理 query 参数、控制消息和帧转发。

**路由与角色**（Paseo Relay v2）：

```
GET /ws?v=2&serverId=<agt_…>&role=server                       → server-control（每 serverId 唯一）
GET /ws?v=2&serverId=<agt_…>&role=server&connectionId=<conn_…> → server-data（每设备连接一条）
GET /ws?v=2&serverId=<agt_…>&role=client                       → client（relay 分配 connectionId）
```

- client 接入 → Relay 分配 `connectionId`，经 server-control 下发 `{type:"connected",connectionId}`；Bridge 建对应 server-data 通道后按 connectionId 一对一转发；
- `e2ee_hello.key` 使用标准、带 `=` 填充的 Base64（客户端发送、桌面 Host 解析保持一致）；二维码 offer 与设备身份字段仍使用 base64url。Relay 会以 `1008 Invalid handshake key` 拒绝不符合编码要求的握手；传输层保留非正常关闭的状态码与原因。
- 断开时 Relay 向对端发 `{type:"disconnected",connectionId}`；Bridge 控制通道重连后经 `{type:"sync",connectionIds:[…]}` 对账；
- Bridge 控制通道每 10s 应用层 ping，30s 无响应视为掉线；client 侧指数退避重连（1s→30s，带抖动）。

**relay 只认证电脑**：电脑（`role=server`）连接时要带访问密钥，没有密钥的电脑不能借用别人的 relay。手机不带密钥，只能连到已经在线的电脑。`serverId` 是路由键不是秘密，内容安全仍由 Bridge 侧的 E2EE + 设备验签负责（§5.3）。relay 另做**滥用防护**：每 serverId 并发 client 上限、每 IP 建连速率限制、单帧大小上限、空闲会话回收。

**运维与自托管**：应用不带默认 relay，公网入口是用户自己的 `wss://<域名>:2054/ws`，其 `GET /healthz` 用于存活检查。TLS 终止层必须支持 WebSocket Upgrade 且保留 query 参数；入口层负责按 IP 限制新建连接速率与帧大小。协议与 Relay 源码开源；在 设置 → 移动端访问 填写中继地址和访问密钥后才能开启。offer 里携带 `relay.endpoint`，所以换 relay 只需重新出二维码。日志只记连接元数据（serverId 前缀哈希、时长、字节数），不记内容，不记完整 IP。

---

## 4. 桌面端 Bridge

### 4.1 身份与持久化

存放在 XDG 配置目录（与 `settings.json` 同级）：

| 文件 | 内容 |
|---|---|
| `bridge/server-id` | `agt_` + 随机 base64url，长期不变 |
| `bridge/keypair.json` | X25519 静态密钥对（`{v, publicKeyB64, secretKeyB64}`，0600） |
| `bridge/devices.json` | 已配对设备列表：`{deviceId, name, devicePublicKeyB64, pairedAt, lastSeenAt, revoked}` |

Rust 侧密码学选型：`crypto_box`（X25519 + XSalsa20-Poly1305，与 NaCl box 兼容）或 `x25519-dalek` + `chacha20poly1305`；nonce 24B 前置，密文走 WS 二进制帧（不做 base64，省流量）。

### 4.2 生命周期

- Settings 开启「远程访问」→ Bridge 随桌面 App 启动/停止；桌面 App 退出即失联（iOS 端显示「电脑离线」）。
- 控制通道：`wss://<relay>/ws?v=2&serverId=…&role=server`，应用层 ping 10s 保活，断线指数退避重连。
- relay 经控制通道下发 `{type:"connected", connectionId}` → Bridge 建对应数据通道并做 E2EE 握手。
- 后续（0.8+）：可选「无界面常驻」模式复用 `agentero-cli`（`agentero bridge serve`），电脑不开 GUI 也能连——依赖 CLI 侧补 agent 能力，暂不承诺。

### 4.3 与 Vault 的绑定

Bridge 服务的是**桌面当前打开的 Vault**（多窗口时取发起开关的窗口 session）。切换 Vault 时向已连接设备广播 `vault_changed`，iOS 端清空面板并重新拉树。不做「iOS 挑选任意历史 Vault」——保持单写者与心智简单。

---

## 5. 二维码配对

### 5.1 Offer 格式

```jsonc
// QR 内容：agentero://pair#offer=base64url(JSON)
{
  "v": 1,
  "serverId": "agt_…",
  "hostPublicKeyB64": "…",         // Bridge 静态公钥
  "relay": { "endpoint": "relay.example.com:2054" },
  "hostName": "Phil 的 MacBook Pro", // 展示用
  "pin": false                       // 预留：true 时要求确认码
}
```

- 主 scheme 用 `agentero://pair`（App 已安装场景，Universal Link 域名后置）；桌面同时提供**可复制配对链接**，iOS 侧支持「粘贴链接」与深链直接入库（照 paseo 的三入口：扫码 / 粘贴 / 手动直连）。
- 与 paseo 同构：offer 不含 token、不含局域网 IP；但拿到 offer ≠ 拿到访问权（见 5.3，与 paseo 的关键差异）。

### 5.2 UX 流程

桌面：Settings → 远程访问 → 开启 → 显示二维码 + 可复制配对链接（含「重新生成身份」按钮，等价踢掉所有设备）。

iOS 首启：

1. 欢迎页只有一个动作：「扫码连接电脑」（`NSCameraUsageDescription`）；
2. 扫码 → 解析 offer → 生成本机长期设备密钥对（存 Keychain）→ 连 relay → E2EE 握手；
3. 发送 `pair_request {deviceId, deviceName, devicePublicKeyB64}`；
4. **桌面弹确认**：「iPhone 15 Pro 请求连接，确认码 483-921」，iOS 同屏显示相同确认码，用户在桌面点允许；
5. 桌面把设备写入 `devices.json`，回 `pair_ok`；iOS 保存 `{offer, deviceKeypair}`，进入主界面。

再次启动：直接用保存的 offer + 设备密钥静默重连；Relay 断线后客户端会持续重试。连接状态变化会主动同步到移动端 UI，App 从后台回到前台时也会重新检查并触发恢复；失败时显示离线态与「重新扫码」入口。

**多台电脑**：借鉴 paseo 的 `HostProfile` 模型 —— iOS 侧保存 `hosts[]`（每台 `{serverId, label, connections[], preferredConnectionId}`，一台 host 可同时有 relay 与 LAN 两条通道，按候选顺序回退），顶部可切换当前电脑。与 paseo 不同：凭据（设备私钥 + host 公钥）存 **iOS Keychain**，不落 AsyncStorage 明文。

### 5.3 客户端认证（对 paseo 的安全修正）

paseo 不认证客户端（见 §2.3），我们补三层：

1. **配对确认**：首次连接必须桌面侧人工允许 + 双端确认码比对（防 offer 泄露后被静默配对）；
2. **设备密钥**：E2EE 握手后加一步挑战签名——Bridge 发随机 nonce，设备用长期 Ed25519 设备私钥签名，Bridge 对照 `devices.json` 中登记的公钥验签；未登记/已吊销设备只允许发 `pair_request`；
3. **设备管理**：Settings → 远程访问列出已配对设备（名称 / 最近在线），可单个吊销；「重新生成身份」全量作废。

### 5.4 无 relay 兜底

relay 不可达时（自托管用户 / 断网内网）：offer 的 `relay.endpoint` 可换成 `lan:<host>:<port>` 直连桌面 Bridge 本地监听端口，E2EE 与设备认证流程**完全相同**——这优于 paseo（其直连不加密，只有可选 bcrypt 密码，官方建议叠 Tailscale）。iOS 需 `NSLocalNetworkUsageDescription`；同样支持手动输入 `host:port`（Tailscale IP 场景）。此项为 P2，不进 MVP。

---

## 6. 应用协议（RPC over E2EE WS）

### 6.1 封装

沿用 paseo 双层结构，JSON 编码：

```jsonc
// 外层
{"type":"hello","deviceId":"…","protocolVersion":1,"appVersion":"0.7.0"}
{"type":"ping"} / {"type":"pong"}
{"type":"rpc","id":"req_42","method":"paper_list","params":{…}}       // iOS → 桌面
{"type":"rpc_result","id":"req_42","ok":true,"data":{…}}              // 桌面 → iOS
{"type":"event","name":"agent:stream","payload":{…}}                  // 桌面 → iOS 推送
```

`hello` 后桌面回 `server_info {serverId, hostName, appVersion, vault:{name, root}}`。`deviceId` 作会话键：短暂断线重连不丢 agent 订阅。

### 6.2 RPC 方法 = 现有 Tauri 命令面

Bridge 不发明新领域 API：`method` 直接映射到现有 `#[tauri::command]` 背后的领域函数（`features/paper/catalog/papers.rs`、`features/vault/tree.rs`、`features/markdown/search/mod.rs` 均以 `&Path` 为根、不依赖 Tauri State，天然可复用）。白名单制：

| 组 | 方法（首批） |
|---|---|
| Vault | `vault_tree_build` / `vault_tree_children` / `vault_read_text` / `vault_write_text` / `vault_search` |
| Catalog | `paper_list` / `paper_get` / `paper_set_tags` / `paper_set_is_read` |
| 文件 | `bridge_read_bytes`（分块拉 PDF/图片，见 6.3） |
| Agent | `agent_list_agents` / `agent_run_once` / `agent_cancel_run` / `agent_respond_permission` / `agent_list_sessions` / `agent_load_session` |
| Wiki | `wiki_backlinks` / `wiki_graph`（P1） |

**不暴露**：`remote_*`（SSH）、window/terminal/finder、Zotero connector、settings 写入、任意绝对路径读写（所有 path 参数强制 Vault 相对路径 + canonicalize 防逃逸）。

### 6.3 大文件

`bridge_read_bytes {path, offset, len}` 分块（256KB）传输，iOS 端拼装后存 App 沙箱 LRU 缓存（对齐现有 `blob_cache.rs` 语义），PDF/图片预览走本地 blob。带 `{size, mtime, sha256}` 头做缓存校验。

### 6.4 事件转发

桌面 Host 现有按窗口 emit 的事件（`events.rs`）增加一路 Bridge sink，按订阅转发给设备：

- `agent:stream` / `agent:completed` / `agent:failed` / `agent:tool` / `agent:plan` / `agent:usage` / `agent:permission-request`；
- `vault:file-changed`（驱动 iOS 端打开中的 NOTES.md 自动重载）；
- `vault_changed`（§4.3）。

---

## 7. iOS 客户端

### 7.1 复用现有前端

- Tauri 2 iOS 工程（`src-tauri/gen/apple/` 已有 `tauri ios init` 骨架），前端仍是 `src/` 的 React 代码；
- 关键抽象：在 `src/lib/core/` 加 **transport 层** —— 桌面构建下 `invoke` 直连本地命令；iOS 构建下同名调用路由到 Bridge RPC（WS 客户端可放 Rust 侧、经本地 `invoke("bridge_rpc")` 代理，密钥不出 Rust）；
- Vault handle 采用伪路径 `bridge:<serverId>`，复用现有 `isRemoteVaultHandle` 式分流经验（远端已有 `remote:<sessionId>` 先例）：跳过 fs-watch、跳过本地 wiki 索引（wiki 数据改从 RPC 拿）。

### 7.2 数据与代码边界

- **不新建手机 Vault 或 catalog**：文件、`catalog.sqlite` 和 Agent 会话仅在桌面存在；手机的读写一律经 Bridge RPC 回到桌面。
- **不新建独立前端仓库**：Library、阅读与 Agent 等业务界面继续复用 `src/` 中的 React 代码；仅新增扫码配对、主机切换、离线态和窄屏导航等 iOS 专用页面/组件。
- **手机本地只保存最小状态**：设备私钥与配对凭据存 iOS Keychain；PDF、图片和最近阅读内容可放 App 沙箱的可丢弃缓存，离线时只读，不建立写回队列。

### 7.3 界面裁剪（手机优先）

不搬桌面三栏 Dockview。iOS MVP 四个面板：

| Tab | 内容 | 复用 |
|---|---|---|
| Library | 论文列表与搜索；进入单篇论文后切换 PDF / NOTES | `paper_list`、Bridge 文件 RPC |
| Agent | 对话面板、ACP Agent 切换、历史会话、权限应答 | AI Elements |
| 侧栏 | 连接状态、当前电脑/Vault、断开、重新配对 | Bridge status |

iPad 后续可回到双栏（Library + 阅读/Agent 分屏）。

### 7.4 handlers.rs 收敛

原 `common_commands!` iOS 分支的本地 Vault 命令**移除**；iOS 目标只注册：`bridge_pair_scan`（相机结果入口）、`bridge_connect/disconnect/status`、`bridge_rpc`、`settings_get/set`（仅 App 本地偏好）、translate（可选，走免费 MT 直连）。桌面命令集不变。

### 7.5 离线行为

- 已缓存的 PDF / 最近打开的 NOTES 只读可看；
- 一切写操作与 Agent 需在线；离线时置灰并提示「电脑离线」；
- 不做离线写回队列（单写者原则，避免冲突语义）。

### 7.6 前端组件结构

移动壳位于 `src/components/mobile/`，入口 `mobile-app.tsx` 是薄容器：持有 tab 路由、配对门禁与壳布局，业务逻辑全部下沉到 hooks 与页面组件。Android 短边小于 600 CSS px 时启动移动壳。首屏先显示配对或论文库，选区弹层独立加载。

| 模块 | 职责 |
|---|---|
| `mobile-app.tsx` | 根容器：tab/侧栏/阅读器状态、header 装配、配对门禁 |
| `mobile-pairing.tsx` | 配对首屏：扫码（zxing）、粘贴配对链接、进度 toast、待确认验证码 |
| `mobile-agent-page.tsx` | Agent 聊天页 + 历史会话/权限弹窗 |
| `mobile-library-page.tsx` / `mobile-reader-page.tsx` | 论文列表 / PDF+NOTES 阅读页 |
| `mobile-header.tsx` / `mobile-header-actions.tsx` / `mobile-nav.tsx` / `mobile-sidebar.tsx` / `mobile-gestures.tsx` | header 壳、header 动作区（阅读模式切换、Agent 后端切换）、导航、侧栏、手势 |
| `hooks/use-bridge-status.ts` | bridge 状态订阅、启动恢复、回前台重连 |
| `hooks/use-pair-offer-links.ts` | `agentero://pair` deep-link 配对入口 |
| `hooks/use-mobile-papers.ts` | 论文列表拉取与轮询 |
| `hooks/use-mobile-agents.ts` | Agent 列表合并（注册列表 + catalog 扫描）与默认选择 |
| `hooks/use-mobile-agent-chat.ts` | 聊天状态机：事件订阅、时间线恢复、发送与权限应答 |
| `agent-sources.ts` / `chat-lines.ts` / `types.ts` | 纯逻辑（可单测）与 bridge agent 协议类型 |

约定：历史会话弹窗的开关由根容器经 props 下传（header 按钮与聊天页共享）；切换 Agent 后端时根容器清空会话 id，聊天页经 `key` 重挂载。阅读页在任何宽度下都只挂载一个 `PdfViewer` 和一个笔记编辑器，窄屏用样式隐藏不看的那个：查看器会注册窗口级 PDF 命令，同时挂载两个会因命令重复而抛错。内容区包在 `ErrorBoundary` 里并按页面重置，一页出错不会让整个应用变白。纯逻辑模块的回归网在 `test/mobile-*.test.ts`。

---

## 8. Agent 使用（核心场景）

### 8.1 执行位置

Agent **只在桌面**运行：iOS 发 `agent_run_once` RPC → 桌面走完全现成的链路（`resolve` 默认 agent → ACP spawn → `build_prompt` envelope，含 `agentPersonalPrompt`）→ 事件经 §6.4 流回 iOS。iOS 不装、不 spawn 任何 CLI。

### 8.2 对话体验

- iOS Agent 面板：流式 markdown、Agent 后端选择、tool call 折叠、plan 展示，全部复用 AI Elements 组件；
- 上下文 chips：当前打开论文默认加入（与桌面一致）；`@` 提及数据源改走 `vault_tree_children` RPC；
- 运行中锁屏/切后台：桌面侧继续跑（这是远程执行的天然优势）；回前台经 `agent_load_session` 补齐时间线。

### 8.3 权限弹窗

`agent:permission-request` 事件转发到 iOS → 原生风格弹窗（Allow / Deny）→ `agent_respond_permission` RPC 回传。全局权限模式沿用桌面设置（`restricted/ask/auto`），iOS 只读展示当前模式、不可改（避免手机上误开 auto）。

### 8.4 通知（分期）

- **P0**：App 在前台时应用内横幅（agent 完成 / 需权限）；
- **P1**：本地通知——iOS 的 WS 后台存活受限，效果有限，明确不承诺；
- **P2**：APNs 远程推送。参考 paseo 的 attention 策略（有前台活跃客户端就不推）；需要一个推送微服务（可与 relay 同部署）持有 APNs key，推送体只含「需要你的关注」级别信息，不带正文（保持 E2EE 语义）。

---

## 9. 与现有 SSH 远程 Vault 的关系

两条远程链路**并存、不合并**：

| | `remote:` (现有) | `bridge:` (本方案) |
|---|---|---|
| 拓扑 | 桌面 Agentero → SSH → 服务器 | iOS → relay → 桌面 Agentero |
| 传输 | 系统 OpenSSH/SFTP | WS + E2EE（自实现） |
| catalog | work mirror + push-back | 无镜像，RPC 直查桌面 |
| Agent | 远端 SSH spawn | 桌面本机 spawn |
| 客户端 | macOS/Linux 桌面 | iOS |

组合场景天然成立：iOS → 桌面 → （桌面已打开 `remote:` Vault）→ 服务器。Bridge 的 RPC 打到桌面当前 Vault 的命令面即可，无需感知底层是本地盘还是 SFTP（首版可先限制为本地 Vault，验证后放开）。

## 10. 安全模型小结

- **relay 零信任**：只见密文与握手公钥；serverId 是路由键不是秘密；
- **握手前不受理命令**（与 paseo 一致）：E2EE + 设备验签未完成时，Bridge 只接受 `pair_request`；
- **offer 泄露**：对方最多能发 `pair_request`，需桌面人工允许 + 确认码（**优于 paseo 的「QR 即密码」**）；
- **设备被盗**：桌面端可吊销单个设备；「重新生成身份」全量作废；
- **命令面**：白名单 + Vault 相对路径校验，无 shell、无任意文件系统访问；Agent 的写操作仍受桌面权限模式约束；
- **密钥存放**：桌面 0600 文件；iOS 设备私钥进 Keychain（`kSecAttrAccessibleAfterFirstUnlock`），不落明文 storage。

## 11. 里程碑

| 阶段 | 内容 | 验收 |
|---|---|---|
| M0 Relay | `server/agentero-relay/`：Node.js Paseo-compatible 三角色路由与帧转发 | `GET /healthz` 通过；两个 WebSocket 客户端经 relay 互通；断线重连与 sync 对账通过 |
| M1 Bridge 内核 | `features/bridge/`：身份/密钥、v2 `server` 控制+数据通道、E2EE、设备配对与验签、RPC 白名单映射；Settings 开关 + 二维码 | **已完成**：已通过公网 relay 完成加密双向帧联调，Bridge 单元测试覆盖协议、加密、认证与 Agent 会话过滤 |
| M2 iOS MVP | 扫码配对 + Library / 阅读（PDF+NOTES）/ Agent 对话 + 权限应答 | **功能已实现**：扫码/粘贴链接、Library 搜索、NOTES 编辑、Agent 切换、流式输出与权限应答、PDF 分块缓存、会话恢复（`agent_list_sessions` / `agent_load_session` 已入 Bridge 白名单，iOS 回前台自动补齐时间线）；下一步进入 TestFlight 内测 |
| M3 打磨 | NOTES 编辑（含保存冲突检查）、标签/已读、wiki backlinks、多主机切换、iPad 双栏 | — |
| P2 之后 | APNs 推送、LAN 直连兜底（含 Tailscale 手动地址）、headless `agentero bridge serve`、`remote:` Vault 透传 | — |

## 12. 开放问题

- 协议 schema 的单一来源：Rust 定义 + 生成 TS 类型（`ts-rs`/specta），避免手写两份；
- iOS 端 Markdown 编辑器裁剪范围（桌面 CodeMirror 栈在移动端的可用性）；
- 多设备同时在线的写并发（MVP：允许多设备连接，写入走桌面现有保存冲突检查即可）。

## 13. iOS 本地开发与构建

### 13.1 新电脑初始化

iOS 构建必须在 macOS 上进行，并需要安装 Xcode、Node.js、pnpm 和 Rust
stable。克隆仓库后执行：

```bash
pnpm install
rustup target add aarch64-apple-ios-sim
pnpm tauri ios init
```

`src-tauri/ios-project.yml`、`src-tauri/tauri.ios.conf.json` 和
`src-tauri/Info.ios.plist` 是 iOS 工程的可复现配置。`src-tauri/gen/apple/`
是 Tauri 根据模板生成的本机 Xcode 工程，不应手工维护或提交本机生成的
`libapp.a`、开发者 Team 和 scheme 噪声。

### 13.2 模拟器开发

启动指定的 iOS Simulator：

```bash
pnpm tauri ios dev "iPhone 17 Pro"
```

开发模式使用 Vite 的 `http://localhost:1420`。开发服务器必须在 App
运行期间保持启动；不要使用会在部署完成后退出并关闭 Vite 的一次性命令。
首次启动时，如果 iOS 请求本地网络权限，需要允许 Agentero 访问本地网络。

### 13.3 真机开发

真机不能访问 Mac 的 `localhost`，需要使用 Mac 的局域网地址：

```bash
pnpm tauri ios dev --host <Mac局域网IP> "<设备名称>"
```

例如：

```bash
pnpm tauri ios dev --host 192.168.1.20 "Philfan iPhone"
```

Mac 和 iPhone 必须处于可互通的网络中。真机调试还需要在 Xcode 中配置
Apple Development Team 和签名证书。

### 13.4 正式构建

正式构建会把前端打包进 App，不依赖 Vite 或 `localhost:1420`：

```bash
pnpm ios:release:check
pnpm tauri ios build
```

手机加载的原生库（iOS 是静态库 `libagentero_lib.a`，Android 是动态库 `libagentero_lib.so`）由
`crates/agentero-mobile` 链接，代码仍在 `src-tauri/`。`pnpm tauri android|ios build|dev|run` 经
`scripts/tauri.mjs` 自动选中这个 crate，所以手机构建都要走 `pnpm tauri`。

TestFlight 的签名、构建号和上传流程见
[iOS TestFlight Release](../test/ios-testflight.md)。应用无账号、不需要演示登录页；
审核侧填 **Sign-in required = No**，用 **App Review Notes** 说明如何与桌面端配对
（见该文档 [Beta review: no login, no fake test page](../test/ios-testflight.md#beta-review-no-login-no-fake-test-page)）。

## 相关文档

- 调研来源：paseo `@getpaseo/{cli,server,relay}` 发行产物（§2 有函数/文件级证据）
- [../backend/remote.md](../backend/remote.md) · [../backend/agent.md](../backend/agent.md) · [../backend/catalog.md](../backend/catalog.md)
- [release.md](../test/release.md)（iPadOS/iOS 上架清单）

平板普通 PDF 阅读模式下，左上角的大纲、参考文献、图表工具条保持可见，不依赖鼠标悬停；点击图标打开或关闭对应面板。沉浸阅读仍隐藏工具条与面板。脚本入口为 `pdf.panels.outline.toggle`、`pdf.panels.references.toggle`、`pdf.panels.figures.toggle`，`aria-expanded` 反映开关状态。

PDF 左侧的大纲、参考文献和图表面板共用顶部留白，平板按触控工具条高度留位。图表操作和书签保存状态在工具条下方，窄阅读栏内面板宽度随阅读区收窄。桌面工具条隐藏时，可以通过命令面板或 `agentero ui command` 使用与按钮同名的 `pdf.panels.outline.toggle`、`pdf.panels.references.toggle` 和 `pdf.panels.figures.toggle`。手写可用时同样提供 `pdf.ink.eraser.toggle` 命令。
