# 运行日志

| 层 | 实现 |
|---|---|
| Host | `tauri-plugin-log` + `log`；`crates/agentero-core/src/log_util.rs` |
| 前端 | `src/lib/core/logger.ts` |
| CLI | `env_logger` |

- 与用户 Toast / `ApiResult` **分层**：日志不替代错误 UX。
- 关键操作记录 op start/end。
- 原生启动：`app-built` 记录 PID 和 Rust 启动入口的 `run_epoch_ms`，`since_run_ms` 从该入口计时。用 `app_setup`、`app_ready` 和 `main-page-finished` 看构建、窗口初始化后的应用配置，以及首页加载时的窗口可见状态。Windows 主窗口配置为创建时可见。
- 前端启动：`op start/end frontend_boot` 之间的 `boot stage` 记录入口、设置、主题、语言和模块加载。后续的 `workspace-commit`、`main-frame`、`vault-scope`、`vault-load-settled` 分别标记工作区挂载、桌面外壳的两帧回调、Vault 作用域开始和首轮读取结束。前端 `ms` 从页面导航起算，`epoch_ms` 是事件触发时取的时间，可与原生启动时间对照。日志行前缀是 Host 收到日志的时间。多窗口时用 `frontend_boot` 末尾的 `window` 字段区分。dev 环境的 Webview console 日志桥接异步附加。
- 全局异常：`main.tsx` 监听 `window` 的 `error` 与 `unhandledrejection` 事件，将未捕获的前端运行时报错与未处理 Promise 拒绝路由至 Host logger，便于排查界面未预期崩溃或白屏/黑屏问题。
- 日志目录由插件约定（Windows 为 `%LOCALAPPDATA%\<identifier>\logs\agentero.log`；macOS 为 `~/Library/Logs/<identifier>/`）。Release 版本默认最高输出 `Info`，不输出 `Debug`/`Trace`。Debug 版本里 `keyring_core` 和 `hyper_util::client::legacy::pool` 同样限制在 `Info`，它们的 Debug 行会记录凭据库用户名（Google Drive 账号 id）和连接的主机名。
- 文件轮转策略：单文件 2 MB，最多保留 5 个近期文件（当前 + 4 个归档），避免日志无限累积。
- Settings → About「运行日志」提供：
  - **打开日志文件夹**：`appLogDir()` + opener `openPath`，便于报错时上传日志。
  - **清理日志**：Host `logs_clear` 删除目录内 `agentero*.log`（含轮转归档）；当前仍被 logger 占用的 `agentero.log` 删除失败时改为截断为空，返回清理的文件数。
- 用户可见错误写入同一日志目录的 `agentero-errors.json`。时间线接收 `notifyError`、失败的 Host `OpTimer`、Rust panic 和 ACP 进程驱动错误。每条有 UTC 时间、来源、操作、错误消息或代码、应用版本和平台。能识别的会话/窗口也会写入。正常结束和用户取消不作为进程异常记录。
- 时间线使用私有原子文件，保留最新至多 256 条、512 KiB。Settings → About「运行日志」的「清理日志」也会删除时间线。
- 内置 Pi 的 `agentero_query_logs` 查询只读日志与时间线。它接受 UTC/RFC3339 时间范围、精确级别、关键词、操作名和行数上限，并返回脱敏片段和按操作/错误码计数。见[托管 Pi](../development/builtin-pi.md#诊断查询)。
- 设置 → 关于 → 导出诊断。可将最近的脱敏日志和错误时间线、版本与平台、白名单设置快照和可编辑 Issue 草稿保存为 ZIP。填写 ZIP 路径后可直接导出，也可留空打开保存对话框。ZIP 不覆盖已有文件。可复制草稿，并在指定的 GitHub 仓库打开新 Issue 页面。对外分享前请检查草稿和诊断包。
- 后续接入 GitHub 直接提交时，在 `about-diagnostics.tsx` 的草稿操作区增加独立的提交按钮。用户确认目标仓库、标题和正文后，用这些值调用 `github_create_issue`。凭据由 Host 读取。请求结果不明时不自动重试，草稿仍可复制或在浏览器里提交。
- 设了 `AGENTERO_PERF_TRACE` 时，同一条 `OpTimer` 会再写一行 JSON 到该文件。前端 span 走 `PERF {json}` 日志，由 Host 追加进同一个文件。用法见 [性能测试轨迹](../test/performance.md)。
