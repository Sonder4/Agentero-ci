# 挂载子 WebView 后 main 窗口的命令整体失败

**状态**：已修复（Issue #61）

## 问题

打开过 ChatGPT 侧栏后，大量功能报错直到应用重启：补全译文弹出 `current webview is not a WebviewWindow`，Drive 面板反复提示“Drive 操作失败。请刷新文件夹后重试。”（账号列表读取失败，前端把未知错误归为 `internal`）。插件、写作审阅、协作、Vault 监听与持有走同一类参数，同样失败。收起侧栏不恢复。

## 根因

侧栏用 `Window::add_child` 挂到 main。Tauri 2 的 `is_webview_window()` 要求窗口内所有 WebView 与窗口同名，一旦多出子 WebView：

- `tauri::WebviewWindow` 命令参数注入失败，命令体不会执行，Host 日志里没有对应记录；
- `get_webview_window("main")` 返回 `None`，调用处通常静默跳过（Word 引用唤起主窗口）；
- `webview_windows()` 漏掉 main，`tauri-plugin-window-state` 退出时不再刷新它的状态。

子 WebView 隐藏后仍然挂着，只有主页面卸载时的 `chatgpt_sidebar_close` 才移除。

## 修复

- 命令参数改为 `core::webview::AppWebview`：按调用方 WebView 取身份，并拒绝嵌入的子 WebView。
- 窗口查找改用 `get_window` / `get_webview`。
- `on_page_load` 忽略子 WebView，避免外部页面加载完成时唤出主窗口。
- 退出时先关闭子 WebView，再让 window-state 保存。
- `src-tauri/clippy.toml` 禁用三个旧 API，CI 的 clippy 会拦截回归。

## 约束

启用 `unstable` 多 WebView 后，`WebviewWindow` 只在窗口恰好只有一个同名 WebView 时成立。约定见 `docs/backend/api.md` §2.7。直接改用 `tauri::Window` 能消除报错，但会让子 WebView 继承宿主窗口身份，不可取。
