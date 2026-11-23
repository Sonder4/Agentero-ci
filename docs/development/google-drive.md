# Google Drive 集成设计

## 桌面连接与论文导入

Agentero 在 Host 内通过 Drive REST v3 提供连接、账号列表、文件夹浏览、文件名搜索、下载和 Vault 导入。参考 Cindy 的账号选择和授权状态模型，采用独立实现。Cindy 的 gogcli 会增加二进制分发和版本管理，Agentero 可复用 Rust HTTP 客户端和现有导入管线。第一版不开放删除、移动、共享或任意上传。

在 Google Cloud 启用 Drive API，创建 **桌面应用** OAuth 客户端，在 Agentero 设置中填写本机配置。系统浏览器经过 loopback 回调、随机 state、S256 PKCE；账号用 Drive `about.user.permissionId` 区分，email 仅展示。授权使用 `drive.readonly` 浏览和下载，以及 `drive.file` 写入 Agentero 创建的同步对象。凭据保存在 Agentero 配置目录的私有存储，IPC 只返回账号摘要。外部 OAuth 应用处于 Testing 时刷新令牌通常七天过期。生产分发需由 OAuth 应用所有者完成 Google 要求的审核。

下载必须有明确 Vault 内相对目标，禁止覆盖和路径逃逸。导入 PDF 使用现有论文入库逻辑。列表分页保留 Drive 返回的分页令牌，禁止客户端自行提供 Drive 查询表达式。Google 原生文档需要单独的导出能力，本阶段浏览可见。

## Vault 同步

使用用户明确选定的 Drive 文件夹 ID 绑定。首次创建同步文件夹时写入同步布局标记、固定 Drive genesis ID 和 `vault.json` ID，其他设备按同一文件夹 ID 加入。文件夹名和搜索结果不能作为同步身份。同步数据继续使用现有内容寻址 blob、不可变清单、范围、三方合并、冲突副本、未知写结果恢复和跨进程本地锁。Drive 中这些对象是同步数据。可直接浏览的 Drive 论文仍通过导入流程获取。

Drive 同名文件不唯一，不能把按名称查找再创建当成 CAS。候选实现沿单向链发布 HEAD。每条记录包含下一条记录的预分配 Drive ID，竞争设备使用同一 ID 发布下一版本。Google 文档说明使用预分配 ID 重复创建会返回 HTTP 409。通过 ID 顺链读取，不依赖 eventually consistent 的按名称列表来判断版本。`vault.json` 同样使用固定 ID。只读不可变 blob 和 manifest 可按键名索引，发布仍须由固定 ID 的 HEAD 决定。一次连接探测验证固定 ID 的写冲突；写入传输错误交回引擎恢复。任何 HEAD 链损坏或读取范围超限应报错，避免推断删除。正式启用前需在两个独立桌面实例上验证跨设备预分配 ID、并发发布及断线恢复。

参考：[Google Drive 创建文件与预分配 ID](https://developers.google.com/workspace/drive/api/guides/create-file#use_pre-generated_ids_to_upload_files)、[Google Drive 授权范围](https://developers.google.com/workspace/drive/api/guides/api-specific-auth)。

## 手机使用

当前手机端通过加密 Bridge 使用桌面端 Vault。桌面显式给选定的 Drive 账号开放已配对设备访问后，手机可列出允许的账号、浏览与搜索文件、把所选 PDF 导入共享 Vault。OAuth access token 和 refresh token 保留在桌面。离线、无需桌面的移动端同步需增加设备本地 Vault、移动 OAuth 客户端和平台回调，再复用 Rust 同步逻辑。移动端构建和真实设备验证分别记录。
