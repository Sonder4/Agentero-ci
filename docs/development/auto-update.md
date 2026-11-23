# Agentero 自动更新

稳定通道从 `https://github.com/Sonder4/Agentero-ci/releases/latest/download/latest.json` 获取清单。测试通道读取同一仓库 `updater-beta` 预发布的 `latest.json`。只有真实发布公开后，工作流才选择最高 SemVer 的可用发布并刷新滚动清单。滚动发布本身是 prerelease，因此不会占用稳定通道的 latest。包仍位于原始版本的 Release，客户端无需访问 GitHub API。

## 更新与信任

主窗口启动约 20 秒后首次检查，然后每 24 小时检查。设置决定稳定或测试通道与是否自动检查。Host 负责下载和验签，保存当前通道的已验证字节。用户在提示或「关于」点击重启安装时，Host 再检查通道和版本，Tauri 安装入口再次验证签名。Windows 由 NSIS 被动安装并重启。更新检查在启动完成后调度。

「关于」的更新状态使用 `role=status` 与稳定 ID `settings.about.update.status`，可由 `agentero ui actions --window settings --json` 读取检查中、已是最新、下载/验签、已就绪与错误（含阶段说明和版本）。失败保留在页面上；手动请求失败通过 `notifyError` 提示，后台失败保持静默。IPC 异常同样进入错误状态。前端阶段变化写入 `updater_status channel=… version=… outcome=…`，Host 保留 `updater_check` / `updater_download` / `updater_verify` / `updater_install` 日志。

后台自动检查失败只更新状态并写 WARN，不弹 Toast；手动检查失败才通过 `notifyError` 提示。状态载荷的 `automatic` 随 Host revision 传播到所有窗口，避免设置窗口把后台事件当成手动失败。稳定清单返回 404 时显示中性的「未找到可用的发布版本」（`no-release`），手动检查也不弹错误。其它 HTTP 状态、超时、连接/DNS、TLS、重定向拒绝、无效清单或签名错误只记录粗粒度 reason/状态码，不记录 URL、响应正文或请求头。

Tauri 2.14.1 的 `check()` 丢弃非成功 HTTP 状态码，因此 Host 用相同超时、代理、HTTPS 和重定向白名单读取一次清单，再调用插件公开的 `restore_update()` 做原有目标和版本选择；下载、验签、签名版本绑定与安装仍由插件执行。没有第二次清单请求，也没有放宽安全策略。

Tauri 验证 minisign 包签名与可信注释中的 `version:`，并强制该版本字段存在。Agentero 另外检查签名的文件名与发布资源名，Windows/Linux 资源名还必须包含对应版本。macOS 的签名原始文件名可能是未带版本的 `.app.tar.gz`，依靠签名认证的 `version:`。检查忽略 SemVer 构建元数据的优先级，稳定通道拒绝预发布，任何通道都只接受严格更新版本。

清单起点和包地址限制在指定 GitHub 仓库的 Release 路径。所有重定向也逐跳检查，仅接受 HTTPS 和明确的 GitHub Release CDN 主机。不信任的清单可以阻断更新或改写说明文字，无法为外来包生成可接受的签名，也无法把旧签名的版本重新标成新版本。说明以纯文本显示。版本证书是更新层的 minisign 公钥。Windows Authenticode 可日后接入当前 Tauri release job，当前安装可能遇到 SmartScreen。

参考 [Tauri updater](https://v2.tauri.app/plugin/updater/) · [Tauri CLI 可信注释](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.12.4/crates/tauri-cli/src/helpers/updater_signature.rs)。

私钥或构建流水线被攻破后，攻击者能够签发被信任的包。已被篡改的本机程序也可绕过自身校验。这些情况需要保护 CI、审查发布权限与操作系统防护。公开清单允许观察版本与说明，签名保护安装包与可信注释。滚动清单替换中的短暂 404 会表现为检查失败，可手动重试。

## 密钥与发布

当前分支已使用 fork 自有签名密钥：key ID B5C407F02747F18D 已写入 `src-tauri/tauri.conf.json`，`TAURI_SIGNING_PRIVATE_KEY` 与 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 已配置在发布仓库 Secrets。以下命令用于未来生成并上传轮换密钥；私钥只存 GitHub Secrets 与离线备份。

```bash
pnpm tauri signer generate -w <path>
gh secret set TAURI_SIGNING_PRIVATE_KEY -R Sonder4/Agentero-ci < <path>
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD -R Sonder4/Agentero-ci
```

将 `<path>` 替换为实际文件路径。Windows PowerShell 可用 `Get-Content -Raw -LiteralPath $keyPath | gh secret set TAURI_SIGNING_PRIVATE_KEY -R Sonder4/Agentero-ci`。最后一步在 gh 提示时交互输入密码。仍使用上游签名密钥的已安装版本无法直接验证 fork 包，首次切换需要手动安装 fork 版本。

桌面配置开启 updater 产物，发布流水线拒绝上游公钥和缺失的签名 Secrets。检查 Draft 的版本、平台资产、签名和 CDN URL，确认后公开真实 Release。稳定版成为 GitHub latest，预发布标为 prerelease。公开发布触发滚动 beta；若工作流生成的发布事件未触发，可在默认分支手动运行刷新。不要把 tag `updater-beta` 用作正常版本。

发布预检拒绝上游公钥 ID，只有 fork key ID 才允许发布。已验证包保留在 Host 内存中，关闭应用后下一次检查会重新下载。没有更改 `com.poco-ai.agentero`，用户数据沿用原位置。

轮换时保留旧私钥，用它签发一版嵌入新公钥的过渡安装器。用户先安装该版，新版由新私钥签发。若要支持跳过中间版本的客户端，必须继续提供旧密钥签名的过渡包及对应清单或安排手动安装。如果旧私钥遗失，旧客户端必须手动重新安装。
