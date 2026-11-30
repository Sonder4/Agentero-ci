# 手机与电脑互联（服务器版本）

未实现草稿。目标是让手机 App 稳定读取电脑上的论文、笔记和处理进度，并在电脑不在线时直接读取 Google Drive 和自建 WebDAV。设计借鉴 Cindy 的设备、权限和会话恢复分层，传输沿用 Agentero 现有的 Bridge，再加 iroh 直连。调研记录在本地 `tmp/research/server-p2p.md` 与 `tmp/research/cindy-mobile-arch.md`（不进仓库）。

## 现状

- [Bridge](../backend/bridge.md) 已有扫码配对：二维码含 Host 公钥，首次连接由桌面确认，之后用 Ed25519 设备密钥应答挑战。帧在端上加密，自建 WSS 中继（`server/agentero-relay`）只转发密文。
- [手机端](../frontend/mobile.md) 已有论文列表、256 KiB 分块的 PDF 缓存、笔记、Agent 事件和权限交互。
- 缺口：没有局域网或公网直连；事件只覆盖本连接启动或载入的 Agent 会话，看不到入库、翻译和其他会话的进度；手机不能独立读 Drive 和 WebDAV。

## 参考 Cindy 的部分

Cindy 的 V1 通道经 WSS 中继并可升级到 WebRTC，自建中继能看到普通 JSON；V2 是自研 Rust 可靠 UDP，加 Noise 端到端加密，目前为 Beta。Agentero 的 Bridge 已经端到端加密，所以只借鉴设计，不引入 Cindy 的通道代码（Cindy 为 Apache-2.0，Agentero 为 MIT，复制代码需保留许可证和署名）。借鉴的设计：

| 层 | 借鉴内容 |
|---|---|
| 设备 | 多 Host 设备目录；设备身份与路由 ID、显示名分开；按设备协商能力并显示实际路径 |
| 权限 | 按 Vault 授予 `read:files`、`read:progress`、`write:notes`、`agent:operate`；权限代次递增后立即断流、作废缓存，迟到的帧丢弃 |
| 会话 | 任务、轮次和输入队列以电脑为准；手机订阅主题，重连时按序号补发有界积压，补不上就取完整快照 |
| 写入 | 手机持久发件箱，每条带 `clientRequestId`，由电脑回执对账，避免重复投递 |
| 文件 | 64 KiB 以下随消息返回；更大的走独立字节流，按 revision 做范围读取，缓存键含 revision；不向手机暴露绝对路径 |

## 分阶段

### 第一阶段：在现有 Bridge 上补齐设计

1. 设备目录与授权：桌面「设置 → 设备」列出已配对手机、最近在线、授权范围；授权按 Vault 粒度保存。撤销或缩小授权会递增权限代次，现有连接立即关闭。
2. 进度订阅：新增 `progress` 主题，覆盖入库、翻译、版面分析和全部 Agent 会话的状态。事件带单调序号；电脑端为每台设备保留有界积压（默认 128 项、512 KiB、5 分钟），超限时手机取快照。
3. 写入回执：手机写笔记、回答权限请求、发送 Agent 输入都经持久发件箱，带 `clientRequestId`；电脑按 ID 幂等处理并回执。
4. 文件读取：统一成只读的 `RemoteVaultReader`，操作为 `list(parent, cursor)`、`stat(entry)`、`read_range(entry, offset, len, revision)`、`read_text(entry, maxBytes)`。现有 256 KiB 分块改为按 revision 校验的范围读取。
5. 手机直读：同一接口实现 Google Drive（移动端 OAuth + PKCE，令牌放系统安全存储）和 WebDAV（`PROPFIND Depth:1`、`GET Range`，限制在根集合内，重定向不带凭据）。直读时没有电脑端进度。

### 第二阶段：iroh 直连试验

- 在 Bridge 的路由层下增加 iroh（QUIC）传输：能直连就直连，打洞失败时走自建 `iroh-relay`。中继只转发密文。现有 WSS 路径保留作回退。
- 中继放在 hk-rune（Debian 13，x86_64）。默认只需 HTTPS/TCP；为提高直连率可额外开放一个 UDP 端口。de-vps 上的 WSS 中继保持不动。
- 需实测：同一局域网、双方都在运营商 NAT 后、UDP 被封、Wi-Fi 与蜂窝切换、App 回到前台后的恢复，以及安装包增量。结果不达标就只保留 WSS。

### 第三阶段：`agentero serve`

- `agentero-cli` 增加 `serve` 子命令，复用 `agentero-core` 和第一阶段的 RPC、文件、进度接口，在无界面的机器上提供只读访问与进度。
- 同一个 Vault 只允许一个写入方：桌面在用时，`serve` 只读。
- 「电脑 Host」与「SSH 后端」分开建模，各有自己的 ID。

## 验收

每个阶段结束都要过：扫码配对和权限的回归；二维码重放、过期、错误的 Host 公钥；撤销后连接关闭；路径越界（含 Windows junction 和符号链接）；100 MiB 以上 PDF 的随机访问和断点续读；断线后按序号追赶。
