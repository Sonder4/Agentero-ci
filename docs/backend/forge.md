# Git 托管连接

设置 → 通用 → 集成 → GitHub 支持保存个人访问令牌、检测账号、测试连接、显式导入本机 `gh` 登录和断开。`gh` 缺失或没有可用的本机登录时导入按钮禁用。导入先验证账号，成功后才替换原凭据；不会自动导入环境里的 `GH_TOKEN` / `GITHUB_TOKEN`。

凭据使用 Settings Host 的 `githubToken` 字段：读回及 `settings:changed` 都只有等长星号掩码，回传掩码保留原值，空字符串显式清空。前端提交直接调用设置命令，只把 Host 返回的掩码写入设置缓存；令牌不广播给本地订阅者。Host 导入在文件锁内从最新设置更新单个字段，验证期间凭据被改动则拒绝导入。令牌不进入 AgentDescriptor、Agent 环境或日志。

Host 命令 `github_auth_status()` 返回 configured、account、ghCliAuthenticated 和安全错误码 problem；`github_auth_test()` / `github_auth_import_gh()` 返回账号 id、login、name。原始令牌没有读取 IPC。HTTP 使用 `agentero_core::http::shared_client()` 和全局代理，固定访问 `api.github.com/user`、20 秒超时、64KB 响应上限。gh 子进程隐藏窗口并在 10 秒后终止进程树。错误只记录操作名和错误码，不回显请求或响应正文。

令牌所需权限由操作决定；读取账号公开资料无需额外 fine-grained 权限。写作仓库与 issue 的权限在对应操作接入时独立校验。参考 [GitHub 当前用户 API](https://docs.github.com/en/rest/users/users#get-the-authenticated-user)、[gh auth token](https://cli.github.com/manual/gh_auth_token)。

稳定 UI ID：`settings.github.token`、`.save`、`.test`、`.disconnect`、`.importGh`、`.status`。验收需在 tester 独占的测试配置中用专用令牌验证：保存→账号显示→设置掩码往返→测试→断开→重开仍断开；无效令牌、离线和过期响应不应恢复旧账号。所有失败显示错误 Toast 并记录安全诊断。真实账号与桌面流程由 tester 验证，单元验证不访问用户账号。
