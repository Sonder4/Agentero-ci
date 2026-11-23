# Google Drive

Google Drive 是 Agentero 自带的连接。桌面端可浏览和搜索云盘、把普通文件下载到当前 Vault、将 PDF 导入论文库，以及把整个 Vault 或选定范围同步到一个 Drive 文件夹。

## 连接账号

1. 在 Google Cloud 项目中启用 **Google Drive API**，配置 OAuth 同意屏幕，并创建类型为 **桌面应用** 的 OAuth 客户端。若项目的发布状态为 Testing，把实际登录的账号加为测试用户。Testing 状态下的刷新令牌通常七天后过期。
2. 在 Agentero 打开本地 Vault，进入 **设置 → 常规 → 集成 → Google Drive → 配置**，填写自己的 OAuth 客户端 ID 和客户端密钥。选择连接，在系统浏览器完成登录，并同意两项 Drive 权限。
3. 回到 Agentero，选中要用的账号。昵称可修改。客户端密钥和令牌保存在本机配置中。重新连接同一账号可续上已有设置。断开操作只移除本机连接。若要撤销 Google 端的授权，可从 Google 账号的第三方应用连接页面移除 Agentero 所用的 OAuth 应用。

## 浏览与导入

进入 Google Drive 的浏览器，可打开文件夹、按文件名搜索和翻页。下载普通文件时，填写相对于 Vault 根目录的目标路径，例如 `papers/readme.txt`。上级目录须已存在，目标文件须是新文件。PDF 可通过 **导入论文** 进入库，并沿用本地 PDF 的论文索引流程。Google 原生文档和快捷方式可在列表中看到，目前无导出入口。

## 同步 Vault

在 **设置 → 同步** 选择 **Google Drive** 和已连接的账号。首次设置可创建专用同步文件夹，记下返回的文件夹 ID。第二台电脑连接同一个有权限的 Google 账号，绑定同一文件夹 ID。选定同步范围后保存并执行同步。Drive 文件夹中保存的是用于合并与恢复的同步对象。要从已有 Drive 文件夹直接获取论文，请用浏览器导入。

## 在手机上使用

在桌面 Google Drive 设置中，给所选账号打开 **允许已配对设备访问**。在 Android 或 iOS App 配对并连到桌面后，从手机论文库打开 Google Drive，选择账号并搜索或浏览，点选 PDF 导入。它会出现在配对电脑的 Vault 和手机论文库里。手机端使用时需保持桌面在线。

## 本地构建

Google Drive 随桌面 App 一同安装。从仓库根目录执行 `pnpm install --frozen-lockfile` 安装依赖。Windows 本机测试包运行 `pnpm tauri build --bundles nsis --config tmp/gdrive/local-bundle.json`，其中覆盖配置是 `{"bundle":{"createUpdaterArtifacts":false}}`，安装程序产出在 `target/release/bundle/nsis/`。安装后进入 Google Drive 设置，完成 OAuth 授权。移动端使用包含 Drive 入口的 iOS 或 Android 构建并连接已更新的桌面端。
