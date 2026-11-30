# Google Drive 集成设计

## 桌面连接与论文导入

Agentero 在 Host 内通过 Drive REST v3 提供连接、账号列表、文件夹浏览、文件名搜索、下载和 Vault 导入。参考 Cindy 的账号选择和授权状态模型，采用独立实现。Cindy 的 gogcli 会增加二进制分发和版本管理，Agentero 可复用 Rust HTTP 客户端和现有导入管线。第一版不开放删除、移动、共享或任意上传。

在 Google Cloud 启用 Drive API，创建 **桌面应用** OAuth 客户端。构建可从仓库根目录被 Git 忽略的 `.env` 注入内置客户端，也可在设置中配置自定义客户端。系统浏览器使用 loopback 回调、随机 state 和 S256 PKCE。`openid` 提供稳定的账号 ID（`sub`），`userinfo.email` 提供显示用的邮箱，`drive.readonly` 用于浏览与下载，`drive.file` 用于创建同步文件夹和写入 Agentero 创建的同步对象。已有只读授权会标记为权限待更新。刷新令牌保存在系统凭据库中，IPC 只返回账号摘要。外部 OAuth 应用处于 Testing 时，刷新令牌通常七天后过期。生产分发需由 OAuth 应用所有者完成 Google 要求的审核。

下载必须有明确 Vault 内相对目标，禁止覆盖和路径逃逸。导入 PDF 使用现有论文入库逻辑。列表分页保留 Drive 返回的分页令牌，禁止客户端自行提供 Drive 查询表达式。Google 原生文档需要单独的导出能力，本阶段浏览可见。

授权 URL、回调校验与令牌交换复用同一个授权对象。回调监听器收到首个有效请求后关闭，令牌交换使用原来的 redirect URI 和 PKCE verifier。令牌端点拒绝请求时，日志记录 HTTP 状态、标准 OAuth 错误及已知描述。未知返回文本会被隐藏，以免服务端回显敏感参数。

## 账号状态与重新授权

`DriveAccount` 对外只暴露非秘密字段：`id`、`label`（显示用名称，取 Google 账号邮箱）、`nickname`、`status`、`expiredReason`、`scopeStale`、`mobileAccess`。

- `status` 为 `connected` 或 `expired`。`expired` 时带 `expiredReason`：`grantRejected`（授权被撤销、过期或密码变更，provider 返回 `invalid_grant`）、`clientChanged`（账号是用另一个 OAuth 客户端授权的，例如从自带客户端换成自己的客户端）、`missingToken`（本地没有保存刷新令牌）、`clientRejected`（provider 拒绝了这个 OAuth 客户端本身，如内置客户端配置错误；只在运行时出现，不写盘，修好客户端或换构建后自动恢复）。设置页据此提示重新授权或重新连接，不再使用旧的布尔字段。
- `scopeStale` 是提示而不是阻断：构建声明的权限没有被现有授权覆盖，或某次 API 调用报告权限不足时置位。`gdrive_report_insufficient_scopes` 让调用方把这次失败记到账号上，设置页提示重新授权。
- `gdrive_has_builtin_client` 告诉设置页这次构建是否带内置客户端；带内置客户端时提供一键连接，否则显示自定义 OAuth 客户端表单。
- 对已连接账号重新授权时，新授权替换这台电脑上保存的那份。只有换了 OAuth 客户端（自有客户端 ↔ 内置客户端，或换另一个自有客户端）时，才在新授权保存成功后撤销旧客户端签发的那份；撤销失败不影响本次连接。同一个客户端重连不撤销：Google 的撤销会作废这个账号在该客户端下的全部授权，包括刚拿到的新授权和其他电脑上的授权。
- 多账号各自独立，`label` 相同也按 `id` 区分。

验收记录（`tmp/acceptance/gdrive-e2e/report.md`，0.16.2 安装包）：内置客户端一键连接后 `status=connected`、`scopeStale=false`，scopes 为 `drive.file`、`drive.readonly`、`userinfo.email`、`openid`；「我的云端硬盘 / 与我共享 / 共享云端硬盘」三个入口分别返回 0 / 2 / 0 项。该轮未记录 token、client secret 或账号显示名。

## 桌面侧栏交互

每个账号一个顶层虚拟节点，其下固定三个范围。目录按需加载全部分页，Drive ID 保持大小写敏感。多选、右键和拖拽复用文件树框架。Drive 与本地选择分开处理，防止删除、剪切等快捷键作用于此前选中的本地文件。设置页保留登录和账号管理，移除内嵌浏览器。

历史版本将全部 Drive 命令限制在 settings 窗口，提交中没有额外说明。现在只读账号摘要和浏览允许主窗口与 agentero-* 工作区，账号管理仍仅限 settings。下载、导入和附件缓存检查窗口持有的本地 Vault，并在落盘前再次校验。文档窗和功能窗不开放这些调用。

上下文规划器只接纳 Vault 内路径，gdrive_cache_file 因此接收 vault_path，把新副本原子写入 .agentero/drive-cache/<每次下载的唯一快照 UUID>/<清理后的文件名>，返回 Vault 相对路径。每次添加重新下载到唯一快照目录，以 persist_noclobber 发布，已发布的历史附件不会被覆盖。保留逐层目录符号链接检查及落盘前 Vault 持有校验。缓存不显示在文件树、不参与 Agentero 同步，目前保留供历史会话引用，尚无回收入口。下载或发布失败时，只删除本次新建且仍为空的快照目录。下载目标目录接受尾部斜杠；Windows 上大小写不同的写法按磁盘上的目录名处理。

CLI 控件包含 vault.drive.folder.open.*、vault.drive.file.select.*、vault.drive.files.attach / download / import、vault.drive.folder.refresh 和下载弹窗的 vault.drive.download.destination / confirm。下载弹窗同时是 Drive→Vault 拖拽的等价入口。Google 原生文档与快捷方式仅浏览，不提供导出。

账号摘要 connectionGeneration 来自持久账号记录的 session，每次成功授权重新生成，普通 token 刷新不变。主窗口按连接代际和本地有效状态管理目录与请求；移除、过期或重连时清子树并丢弃旧请求结果，即使设置窗断开并立即重连也能识别。普通 focus 只重新读取账号摘要，不清同代缓存。

Drive 操作结果日志只记录固定动作、ok 和白名单 code；未知异常归为 internal 或 transport。错误提示使用白名单中英文文案，不写入错误原文、账号和文件 ID、名称、邮箱、URL 或令牌。通用 UI 派发成功不代表传输成功，后续 Drive operation 结果单独记录。第三方库中会带出账号 id 或主机名的 Debug 行在日志插件配置里屏蔽，见 [../backend/logging.md](../backend/logging.md)。

## Vault 同步

使用用户明确选定的 Drive 文件夹 ID 绑定。首次创建同步文件夹时写入同步布局标记、固定 Drive genesis ID 和 `vault.json` ID，其他设备按同一文件夹 ID 加入。文件夹名和搜索结果不能作为同步身份。同步数据继续使用现有内容寻址 blob、不可变清单、范围、三方合并、冲突副本、未知写结果恢复和跨进程本地锁。Drive 中这些对象是同步数据。可直接浏览的 Drive 论文仍通过导入流程获取。

Drive 同名文件不唯一，不能把按名称查找再创建当成 CAS。候选实现沿单向链发布 HEAD。每条记录包含下一条记录的预分配 Drive ID，竞争设备使用同一 ID 发布下一版本。Google 文档说明使用预分配 ID 重复创建会返回 HTTP 409。通过 ID 顺链读取，不依赖 eventually consistent 的按名称列表来判断版本。`vault.json` 同样使用固定 ID。只读不可变 blob 和 manifest 可按键名索引，发布仍须由固定 ID 的 HEAD 决定。一次连接探测验证固定 ID 的写冲突；写入传输错误交回引擎恢复。任何 HEAD 链损坏或读取范围超限应报错，避免推断删除。正式启用前需在两个独立桌面实例上验证跨设备预分配 ID、并发发布及断线恢复。

参考：[Google Drive 创建文件与预分配 ID](https://developers.google.com/workspace/drive/api/guides/create-file#use_pre-generated_ids_to_upload_files)、[Google Drive 授权范围](https://developers.google.com/workspace/drive/api/guides/api-specific-auth)。

## 手机使用

当前手机端通过加密 Bridge 使用桌面端 Vault。桌面显式给选定的 Drive 账号开放已配对设备访问后，手机可列出允许的账号、浏览与搜索文件、把所选 PDF 导入共享 Vault。OAuth access token 和 refresh token 保留在桌面。离线、无需桌面的移动端同步需增加设备本地 Vault、移动 OAuth 客户端和平台回调，再复用 Rust 同步逻辑。移动端构建和真实设备验证分别记录。
