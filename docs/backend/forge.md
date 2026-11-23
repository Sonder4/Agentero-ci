# Git 托管连接

设置 → 通用 → 集成 → GitHub 支持保存个人访问令牌、检测账号、测试连接、显式导入本机 `gh` 登录和断开。`gh` 缺失或没有可用的本机登录时导入按钮禁用。导入先验证账号，成功后才替换原凭据；不会自动导入环境里的 `GH_TOKEN` / `GITHUB_TOKEN`。

凭据使用 Settings Host 的 `githubToken` 字段：读回及 `settings:changed` 都只有等长星号掩码，回传掩码保留原值，空字符串显式清空。前端提交直接调用设置命令，只把 Host 返回的掩码写入设置缓存；令牌不广播给本地订阅者。Host 导入在文件锁内从最新设置更新单个字段，验证期间凭据被改动则拒绝导入。令牌不进入 AgentDescriptor、Agent 环境或日志。

Host 命令 `github_auth_status()` 返回 configured、account、ghCliAuthenticated 和安全错误码 problem；`github_auth_test()` / `github_auth_import_gh()` 返回账号 id、login、name。原始令牌没有读取 IPC。账号测试使用 `agentero_core::http::shared_client()` 和全局代理，固定访问 `api.github.com/user`、20 秒超时、64KB 响应上限。gh 子进程隐藏窗口并在 10 秒后终止进程树。错误只记录操作名和错误码，不回显请求或响应正文。

令牌所需权限由操作决定；读取账号公开资料无需额外 fine-grained 权限。写作仓库与 issue 的权限在对应操作接入时独立校验。参考 [GitHub 当前用户 API](https://docs.github.com/en/rest/users/users#get-the-authenticated-user)、[gh auth token](https://cli.github.com/manual/gh_auth_token)。

稳定 UI ID：`settings.github.token`、`.save`、`.test`、`.disconnect`、`.importGh`、`.status`。验收需在 tester 独占的测试配置中用专用令牌验证：保存→账号显示→设置掩码往返→测试→断开→重开仍断开；无效令牌、离线和过期响应不应恢复旧账号。所有失败显示错误 Toast 并记录安全诊断。真实账号与桌面流程由 tester 验证，单元验证不访问用户账号。

## Provider 与 Issue 契约

Tauri 无关的 `GitHostingProvider` 位于 `crates/agentero-core/src/features/forge/`，统一当前用户、仓库分页与创建 Issue；GitHub 实现用现有 HTTP 客户端，不引入额外 SDK。读取复用共享客户端；写入由同一全局代理工厂构建客户端，明确禁用 HTTP 重定向和重试。凭据只放敏感请求头，provider 的 Debug 输出也不含令牌。

- `github_list_repositories(query?, page?, perPage?)`：空查询读取 `GET /user/repos`，按更新时间倒序；非空查询读取 `GET /search/repositories`。默认第 1 页、每页 50，单页最多 100，查询最多 256 字符。返回精简仓库信息及 `nextPage`、`total`、`incomplete`，不跟随响应提供的分页 URL。搜索最多读取前 1000 个结果；推送权限未返回时保持 `null`，由调用方在绑定时另行核验。
- `github_create_issue(owner, repo, title, body, labels) -> ApiResult<ForgeIssue>`：独立 Host 命令，`ForgeIssue` 仅含 `number` 和 `url`。它从 Settings Host 获取凭据，向 `POST /repos/{owner}/{repo}/issues` 提交；日志报告调用方必须先显示脱敏草稿并由用户确认。标题最多 256 字符，正文最多 64KiB，标签最多 100 个、每个最多 50 字符。GitHub 的权限规则决定标签是否可应用；fine-grained PAT 需目标仓库的 Issues 写权限。

仓库路径经过验证，输出的网页与 clone URL 固定构造为 GitHub 地址，不采信响应内任意链接。读取结果在凭据已改变时丢弃；写入已经确认成功时保留 Issue URL，避免把成功误报为失败。`forge_auth`、`forge_forbidden`、`forge_rate_limit`、`forge_not_found`、`forge_invalid_request` 表示可分类的拒绝；写入时断连、5xx、成功响应损坏或超出上限返回 `forge_write_unknown`。调用方此时保留草稿并先检查远端，不能自动重发。服务端正文不进入错误、通知或日志。

参考 [仓库列表 API](https://docs.github.com/en/rest/repos/repos#list-repositories-for-the-authenticated-user)、[仓库搜索 API](https://docs.github.com/en/rest/search/search#search-repositories)、[创建 Issue API](https://docs.github.com/en/rest/issues/issues#create-an-issue)。

## 单元验证

`cargo test -p agentero-core --lib features::forge::` 运行六项保留回归测试。测试只构造请求和内存响应流，不建网络连接、不读取 gh 登录、不依赖真实账号或新增依赖；覆盖凭据隔离、URL 与权限裁剪、中文 JSON、单次提交、写入结果未知，以及响应大小和中断。既有 HTTP 基础测试不覆盖这些 Git 托管写操作契约，因此这些用例按明确要求长期保留。编译后执行约 0.01 秒；真实服务权限和桌面操作仍由 tester 用专用连接验收。
