# Agent（ACP Host）

Agentero 作为 **ACP Client**，stdio JSON-RPC 连接用户本机或远端 Agent（BYOA，不托管模型 Key）。

## 注册项的持久移除

`agents.json` 的 `dismissedTemplates` 记录用户从列表移除的目录模板。`agent_remove_agent` 删除注册项并记录模板，`scan_catalog` 与自动 probe 不恢复它；列表和模型/默认 Agent 选择器排除已移除项。显式 `agent_ensure_catalog` 或重新添加才恢复模板，旧文件缺此字段时沿用自动发现。并发扫描注册在写锁内再次检查移除记录，避免扫描与移除交错后把条目加回来。内置 Agent 不支持移除。此流程不调用系统卸载。

## Claude / Codex 权限模式与启动诊断

每次 prompt 前根据 Agentero 的权限设置同步 Codex 的原生 `mode`：Restricted / Ask 使用 `read-only`，由 Host 分别拒绝或展示审批；Auto 使用 `agent-full-access`。团队和审阅的独立受限回合也使用 `read-only`。不能只处理 ACP permission 请求：Codex 的 `agent` 自动审查模式可能直接批准操作而不向 Host 请求。同步失败或适配器未提供对应模式时，发送失败并保留错误，不沿用原先较宽的模式。切换模型后再同步权限，复用的 warm session 同样逐轮应用。

Claude 对应使用 `default`（Manual）和 `bypassPermissions`（Auto）；其原生 `auto` 同样不能替代 Host 的 Ask 模式。Claude 的 PATH 与内置适配器均校验宿主可执行文件，Windows npm shim 解析为真正的 `cli.js` / `claude.exe`。显式 `CLAUDE_CODE_EXECUTABLE` 失效时报告覆盖配置错误，不暗中替换用户指定的宿主；可移除后恢复注册项来重置旧覆盖。Dsh 在 ACP 启动前检查本机 launcher 的 `--version`，失效 shim 报告安装损坏及修复指引。

日志：`op start/end agent_run_once` 包含请求的 `model_id`；发送前的 `agent run model` 记录请求与实际 config model，模型切换失败会中止发送；`agent first token` 记录每轮首个正文或推理 chunk 的到达时间与启动后毫秒数，不记录 chunk 内容。

权限审计使用 INFO 目标 `agentero::permission`：`permission pending` 记录会话、请求 id、工具类型和所属窗口；`permission resolved` 记录 `option_kind`（allow/reject、once/always 或 cancelled）、`source`（Tauri 回答、桥接、策略自动批准、超时或会话销毁）以及是否送达等待者。ACP `elicitation`（包括 Claude 的 AskUserQuestion/确认表单）也记录 pending、resolved、显式回答/拒绝、来源与所属窗口；表单取消或会话销毁会取消对应 Agent 回合，空的 accept 不会变成确认。前端另记按钮/浮层关闭的响应意图与 Host 确认；不记录工具输入、文件内容、答案内容或凭据。`permission native-mode` / `native-mode-observed` 区分发送设置和 config 快照；快照不等于底层 SDK 已实际执行该模式。模型回退排查可串联 `agent model preference choice`、`sync`、`read` 与 `agent run model`，分别定位显式选择、本地/Host 同步、发送前取值和实际请求；续聊排查串联 runtime session id 与 `providerSessionId`。

## 协议与运行时

- Crate：`agent-client-protocol` 5.4（稳定 v1 线协议，不启用实验性 v2）。
- Quick Chat 和侧边栏的论文上下文走同一解析器。本地会话在 `session/new`、`session/resume`、`session/load` 上传入 `agentero-context` stdio MCP；授权指纹变化时不恢复旧会话。指纹在会话绑定上下文后、发送 prompt 前记录，因此提供方首轮请求失败后，后续仍可在指纹未变时复用会话。见 [context.md](context.md)。
- ACP `initialize` 在 run / warm / 历史 list / load 四处统一最多等待 30 秒（设置页
  探针同样保留 30 秒总预算），覆盖 BYOA 冷启动。warm 的 `session/new` 为 30 秒；
  `session/load` 独立为 60 秒，覆盖历史浏览与续聊（冷连接及池连接），容纳适配器
  启动运行时、读取和回放历史的开销；其余 session RPC 保持 15 秒预算。
  续聊在等待 load 时仍响应现有取消信号，60 秒不是强制等待时长；历史浏览仍为一次性
  IPC 请求，没有新增取消接口。初始化不计入 load 的 60 秒；load 响应标记回放完成，不再另等静默窗口。
  Host 日志以 `acp session/load` 记录 agent/session、开始与预算、结束状态
  （success/failed/cancelled）和总请求耗时 `elapsed_ms`；失败另记错误，超时含 60 秒预算。
  cancelled 表示宿主请求 future 被丢弃，不保证适配器已终止内部恢复工作。
  Host 无法区分 Pi RPC 启动至就绪、读取历史、回放历史的内部阶段；这些耗时需在
  使用的 `pi-acp` 适配器中输出（stderr，避免污染 ACP stdout）。
- **中途 steering（`_session/steering`）**：`initialize` 响应里
  `_meta.steering.supported === true` 的 Agent 会在 run / warm 两处被解析并持久化到
  注册项 `supportsSteering`（`probe` 结果同样带 `steeringSupported`）。一轮 turn 进入
  prompt 阶段后，`AgentRunController` 为该 session 绑定 steer 通道，并通过
  `agent:status`（`phase = steering`，`detail = ready|closed`）告知前端当前 turn 是否
  还能接收 steer；prompt 结束、取消或失败时解绑并补发 `closed`。
  `agent_steer_run`（`sessionId`、`prompt`）只发送纯文本 steer：Host 用
  `_session/steering` 请求携带 `{sessionId, prompt: [{type:"text",text}], _meta.steering.idleBehavior:"promptRequired"}`
  投递，并把 Agent 的 `outcome` 映射为 `injected` / `promptRequired` / `failed`。
  未绑定、已结束、通道已关闭或回复丢失一律返回 `promptRequired`，由前端退回普通队列；
  空 prompt 直接报错。steer 不会新建 turn，也不携带 envelope、skill、mention、
  selection 或图片；`/fork` 与 ACP slash command 不参与 steer。
  窗口迁移/rebind 不影响该通道：它挂在 `AgentRunController`（进程内按 session id），
  事件仍按既有窗口订阅规则广播。
- 会话 `cwd` = 当前 Vault 根（远程则为远端 Vault 根）。run / warm / list / load
  统一由 `agent_spawn_cwd()` 选择路径，并在内部调用 `core::process::windows_shell_path` 归一；history
  会将 ACP 返回的 URL 编码 Windows cwd（例如 `/C:/...`）解码并还原为本地路径，再进行 Vault
  范围过滤。Windows 把 canonicalize 出的 `\\?\D:\...` 还原为 `D:\...`，避免 Agent
  转交给 MSYS2 shell（Git Bash）时 `mktemp` / `cd` 报 ENOENT；扩展 UNC
  （`\\?\UNC\...`）与 SSH 的 POSIX 路径保持不变。详见
  [bug_fix/hermes-terminal-pending-msys2-hang.md](../bug_fix/hermes-terminal-pending-msys2-hang.md)。
- **Unix 本地 Agent 先经 shell 切到 Vault 或 scratch，再 exec**：ACP stdio
  spawn 无 cwd 字段，Finder 启动的 macOS GUI 进程 cwd 是 `/`，不能让 Agent 将其作为启动
  工作区并触发无关 TCC 弹窗（#570）。无模板例外——`dsh --profile acp` 也把启动 cwd
  作为默认 workspace root，同样需要包装。
- 本地 Vault 路径缺失或无效时，`agent_spawn_cwd()` 用 `agent_scratch_dir()`
  （`…/agentero/agent-cwd`）兜底；数据目录不可写时改用系统临时目录下的
  `agentero/agent-cwd` 专用子目录，两处均无法创建则在启动前明确报错，不回落到进程 cwd
  或整个临时目录。**Unix 探针**也复用该入口：本地用
  scratch，远端沿用目标自己的 Vault；SSH 路径不在本机检查。local-sim 新建连接前验证
  目录存在，失效时明确报错，不悄悄切到 scratch。
- **Windows cwd**：Pi、Custom、Zcode 的 run / warm / list / load 使用 `cmd /D /C`
  切到 Vault，探针不包装。Zcode 的 `server` 模式忽略 ACP `session/new` 的 cwd，
  技能列表只扫进程 cwd 下的 `.agents/skills`；不切目录时 Windows 上看不到 Vault 技能。
  其余模板仍直启，交给 ACP SDK。这三项的 `cd /d` 仍不支持 UNC Vault。
- **Windows ACP 使用 SDK 启动**：run / warm / probe / history 均使用
  `agent-client-protocol::AcpAgent`。自定义 `windows-spawn` / Job transport 因环境变量名称
  含 `=` 时拒绝启动而回退（Windows 的 `=C:` 等特殊条目可能触发；见
  [故障记录](../bug_fix/windows-acp-orphan-processes.md)）。`ExitRequested` / `Exit` 仍关闭
  warm 池；SDK 5.4 的进程传输在 Windows 只结束直接子进程，launcher 后代与宿主异常退出后的
  ACP 进程可能残留，无法保证退出时完整回收。该限制由
  [#774](https://github.com/poco-ai/Agentero/issues/774) 跟踪，后续评估 SDK 的 Windows 进程树能力。
- Windows Pi / Custom / Zcode 包装的 cwd 与完整 Agent 命令通过环境变量展开，cwd 始终携带双引号，
  防止无空格路径中的括号等 CMD 元字符被当作语法；盘符扩展前缀再幂等剥除一次（#458）。
  该旧包装仍不支持 UNC cwd，不能将其他模板保持直启等同于所有 Windows Agent 都支持 UNC。
- **Login-shell 环境注入**：本地 ACP agent 启动时会合并当前进程环境变量、用户 login-shell
  环境变量（`SHELL -lic 'env -0'`）以及 `AgentDescriptor.env`。这样 macOS/Linux 上从
  GUI 启动 Agentero 也能读到 `.zshrc` / `.bashrc` 里 `export` 的 `OPENAI_API_KEY`、
  `OPENAI_BASE_URL` 等变量；`AgentDescriptor.env` 优先级最高，可覆盖 shell 值（#478）。
  ACP、命令探测和安装器共用 core 的 shell 环境快照；安装前刷新，安装结束（含失败/取消）后失效，
  下次启动重新读取安装器可能修改的 PATH。快照不写入日志。
- **AppImage 环境清理**：Linux AppImage 会给自身注入 `LD_LIBRARY_PATH` /
  `LD_PRELOAD`，直接传给外部 Node/npm 会让它们加载 AppImage 内的旧库并启动失败。
  `agentero-core::process` 提供 `strip_appimage_library_env` 与 `SanitizeAppImageEnv`，
  在 ACP、Doctor、lifecycle、MCP tunnel、终端和 Node 探测的启动路径统一剥离；
  非 AppImage 安装保留用户自己的 loader 变量。见
  [复盘](../bug_fix/appimage-ld-library-path-leak.md)。
- 统一接口：OpenCode、Hermes、Claude ACP、Codex ACP、Cursor Agent、Antigravity ACP、Qoder、Qoder CN、Grok、Pi、Dsh（DeepSeek Harness）、Kimi Code、ZCode、MiniMax Code、MiMo Code、CodeBuddy、自定义 `command`/`args`/`env`。自定义项不探测安装器，保存后按同一 stdio 路径拉起；前端把参数字符串按空白拆开。设置表单用 `agent.form.hint` 说明这一约定。
- Dsh：umbrella CLI `@deepseek-ai/dsh`（npm，需 0.1.2+）内置 ACP profile——
  `dsh --profile acp` 以 ACP stdio 服务，首次启动从内置模板自动初始化 profile
  （`$DSH_HOME/profiles/acp`），无需手写 `cordis.yml` 或受管 launcher 目录。
  - 旧的独立包方案（`@deepseek-ai/dsh-acp-demo` 固定 `0.1.1-rc.2` + App 管理目录
    `~/.agentero/dsh-acp`）已废弃：上游停止发布该包（配套插件已发到 `0.1.5-rc.2`
    而 demo 停更，锁步 prerelease semver 无法混搭），uninstall 仍会清理该遗留目录。
  - 安装/更新走 `npm i -g @deepseek-ai/dsh@latest`（Unix `--prefix "$HOME/.local"`），
    检测/版本对比用 `dsh --version` vs npm latest，与其他 npm 模板一致。
  - Windows 标准 npm 安装的 ACP 启动直接读取 `@deepseek-ai/dsh` 的 `bin.dsh`
    入口，优先用 Agent 合并 PATH 中的兼容 Node，再尝试 shim 同目录的 Node。
    运行时需 Node 22.19+ / 24.2+（或更高版本）并支持 `import.meta.main`；没有
    兼容运行时则在启动前报出升级提示，避免旧 Node 静默退出后仅显示协议失败。
    自定义包装脚本与桌面端注册的命令保持原有启动方式。
  - Windows 卸载按实际 `dsh.cmd` 所属 npm prefix 设置子进程的
    `npm_config_prefix`，不依赖当前 npm 的默认 prefix；删除后仍有 Dsh 命令
    留在 PATH 时报告未完成。不会删除 `DSH_HOME` / `~/.dsh` 用户数据。
    复现与验证见 [Windows Dsh 运行时和卸载复盘](../bug_fix/windows-dsh-runtime-and-uninstall.md)。
  - 会话：当前版本声明 `sessionCapabilities` 的 `close`/`list`/`resume`，多轮续聊
    走标准 resume 路径，连接也可进入 warm 池。
    这些能力不代表支持历史回放：当前官方桥没有 `loadSession` / `session/load`。
    本机 Dsh 在缺少该能力时，只读 `$DSH_HOME/sessions`（默认 `~/.dsh/sessions`）
    中的标准 v2–v4 JSONL / Zstd 日志，恢复文字、推理、工具记录与标题；按会话
    UUID 和 workspace 核对 header，优先最新已提交格式，不改写或迁移日志。
    标题仍由现有前端回退首条用户消息。远端、自定义存储根目录、v0/v1 和未来
    格式不走该兼容读取；支持 `loadSession` 的新版 Dsh 优先用 ACP 回放。
  - API Key：官方 CLI 的分层 env（`~/.dsh/.env` 等）由 `dsh` 自身加载，ACP
    profile 同样受益；也可在注册项 env 中 export `DEEPSEEK_API_KEY`。
- Kimi Code：原生 ACP（`kimi acp`）。官方 installer（`code.kimi.com/kimi-code/install.sh`）
  是单二进制、默认装入 `~/.kimi-code` 并写 PATH 进 shell rc；npm 包
  `@moonshot-ai/kimi-code`（需 Node 22.19+）作回退。`kimi upgrade` 是交互式的，静默
  `update` 重跑幂等的官方 installer。登录在终端完成（`kimi` → `/login`，OAuth 或
  Moonshot API key），skill 走 slash mention。
- Cursor Agent：原生 ACP，且**没有** `--acp` flag，必须用隐藏子命令
  `cursor-agent acp`（`--acp` 会报 unknown option）。官方 installer
  （`curl https://cursor.com/install -fsS | bash`，Windows 为
  `irm 'https://cursor.com/install?win32=true' | iex`）安装原生二进制，Unix 落到
  `~/.local/share/cursor-agent/versions/<release>` 并软链 `~/.local/bin/{agent,cursor-agent}`，
  Windows 落到 `%LOCALAPPDATA%\cursor-agent`；没有 npm 包。静默 update 优先
  `cursor-agent update`，失败再重跑官方 installer。登录复用本机 Cursor 登录态
  （`cursor-agent login`），因此 `detect_command` / ACP 入口都是 `cursor-agent`，
  skill 走 slash mention。ACP 的 `cwd` 由 `session/new` 传，不要加 `--workspace`。
- MiniMax Code：原生 ACP（`mcode acp`）。npm 包 `@minimax-ai/code`（需 Node 22.19+
  或 24+）安装后提供 `mcode`，detect/ACP 入口同二进制，静默 install/update 走
  `npm install --global @minimax-ai/code@latest --ignore-scripts=false
  --include=optional --allow-scripts=@minimax-ai/code,better-sqlite3
  --registry https://registry.npmjs.org/ --foreground-scripts`，登录命令为
  `mcode login`，skill 走 slash mention。除 npm 全局目录外，Windows 官方安装器的
  `%USERPROFILE%\.minimax-code`（`mcode.cmd`）及 POSIX 的
  `~/.minimax-code/bin` 也会被 GUI 扫描，即使应用启动时没有继承新开的终端 PATH。
- MiMo Code：Xiaomi 的 OpenCode fork，原生 ACP（`mimo acp`）。npm 包 `mimocode`
  （bin `mimo`，需 Node 22+），install/update 走 `npm i -g mimocode`（Unix
  `--prefix "$HOME/.local"`），uninstall 走 `npm uninstall -g mimocode`；detect/ACP
  入口同二进制，登录在 CLI 内完成（`mimo providers`，即 opencode auth login 流程）。
- CodeBuddy：腾讯 CodeBuddy Code，原生 ACP（`codebuddy --acp`）。官方 installer
  （Unix `https://copilot.tencent.com/cli/install.sh`，Windows
  `irm https://copilot.tencent.com/cli/install.ps1 | iex`）安装原生二进制，Unix 落到
  `~/.local/bin/codebuddy`，Windows 落到 `%USERPROFILE%\AppData\Local\codebuddy\bin`；
  npm 包 `@tencent-ai/codebuddy-code`（需 Node 18.20+）作回退。静默 update 优先
  `codebuddy update`，失败再重跑官方 installer / npm。卸载会
  `npm uninstall -g @tencent-ai/codebuddy-code` 并清理受管原生入口，但不删除
  `~/.codebuddy` 里的登录和配置（可用 `CODEBUDDY_CONFIG_DIR` 覆盖）。首次登录在交互式
  CLI 里选择中国站 / 国际站 / 企业站 / iOA；skill 走 slash mention。
  WorkBuddy 桌面端自带同一 CLI（`Resources/app.asar.unpacked/cli/bin/codebuddy`）：PATH 上没有
  `codebuddy` 时目录扫描、可用性判断和拉起都会回退到这个绝对路径（PATH 安装优先）。
- Qoder CLI：原生 ACP（`qodercli --acp`）。官方 installer（`https://qoder.com/install`，
  Windows PowerShell 为 `irm https://qoder.com/install.ps1 | iex`）安装原生 `qodercli`；
  npm 包 `@qoder-ai/qodercli`（需 Node 20+）作回退。静默 update 优先 `qodercli update`，
  失败再重跑官方 installer。卸载会 `npm uninstall -g @qoder-ai/qodercli`，并删除官方脚本写入的
  `~/.qoder/bin/qodercli`、`~/.qoder/entry` 和 `~/.local/bin/qodercli`（只删这个链接；Windows 同位置
  再试 `qodercli.exe` / `qodercli.cmd`）。没有 npm 时仍删除这些路径。不删除 `~/.qoder` 里的会话和登录，
  不改 shell rc，也不处理 Homebrew cask。登录在终端完成（`qodercli login`）。
  桌面端不回退：国际版 `QwenWork.app` 目前内置的是大陆版引擎 `qoderclicn`（Qoder CLI CN），
  接到 `qodercli` 会连错区域，所以这个模板只认 PATH 上自己装的 `qodercli`。
- Qoder CN：Qoder CLI 中国大陆版，原生 ACP（`qodercn --acp`）。官方 installer
  （`https://static.qoder.com.cn/qoder-cli-cn/install.sh`，Windows 为
  `irm https://static.qoder.com.cn/qoder-cli-cn/install.ps1 | iex`）安装原生 `qodercn`；
  npm 包 `@qodercn-ai/qoderclicn`（需 Node 20+）作回退。静默 update 优先 `qodercn update`，
  失败再重跑官方 installer。卸载会 `npm uninstall -g @qodercn-ai/qoderclicn`，并删除官方脚本写入的
  `~/.qoder-cn/bin/qoderclicn`、`~/.qoder-cn/entry` 和 `~/.local/bin/qoderclicn`（只删这个链接；
  Windows 同位置不含该链接）。没有 npm 时仍删除这些路径。`~/.qoder-cn` 里的会话和登录保留，
  不改 shell rc。登录在终端完成（`qodercn login`）。GUI 启动或静默安装后尚未继承 shell rc 时，
  Agentero 也会直接扫描 `~/.qoder-cn/entry`。
  千问办公大陆版（`QwenWorkCN.app`）在应用包 `Contents/Resources/bin/qoderclicn` 里自带同一引擎：
  PATH 上没有 `qodercn` 时，目录扫描、可用性判断和拉起都会回退到这个绝对路径（PATH 安装优先）。
  国际版 `QwenWork.app` 内置的也是这份大陆版引擎，因此只装国际版桌面端同样能接入 `qoder-cn`。
- Antigravity ACP：原生 ACP（`agy acp`）。Google Antigravity CLI（`agy`）原生内置 ACP stdio server。
  直接复用本机 `agy` 的登录凭据（无需写入 `settings.json`），登录命令为 `agy acp --login`。
  模板 id 仍是 `antigravity-acp`（catalog preset，不再是独立的 ACP server / 适配器）。
  静默 install 先下载官方 installer 到临时文件，再由 bash / PowerShell
  `-NoProfile -ExecutionPolicy Bypass -File` 执行，不执行 `iex` 字符串：下载校验后把扁平 `agy` 装进
  `~/.local/bin`（Windows 为 `%LOCALAPPDATA%\agy\bin`），再由 `agy install` 写 PATH；
  该 installer 在二进制已存在时是 no-op，所以 update 调用检测到的绝对路径 `agy update`；
  更新失败直接报告，不用 installer 的 no-op 掩盖失败。下载、校验和文件替换交给官方 CLI，
  Agentero 不自行替换或回滚文件，退出成功后重新核对 `agy --version`，也不打包或固定其版本。
  设置行显示本机和官方平台清单最新版本（15 分钟缓存），仅较新版本出现更新按钮。
  Windows 默认安装目录、Unix `~/.local/bin` 均支持免重启重探。
  更新/卸载会先拒绝运行中的 Antigravity 回合，阻止新进程，停止闲置 warm/history 连接并等待退出。
  外部自更新以文件身份变化失效 probe 和 pool key；当前回合不中断，下个回合重新 initialize，日志
  `agent_version_changed template=antigravity-acp from=... to=...`。
  卸载只删当前解析出的 `agy` 二进制/链接，保留备份及 `~/.gemini/antigravity-cli`
  里的登录/会话/设置与 shell rc 的 PATH 行。成功的 IDE 复用认证不强制登录；只有实际认证错误显示登录入口。
  参考：[安装](https://antigravity.google/docs/install)、[CLI reference](https://antigravity.google/docs/cli/reference)、
  [Unix installer](https://antigravity.google/cli/install.sh)、[Windows installer](https://antigravity.google/cli/install.ps1)。
- ZCode：host CLI 无原生 ACP，走社区适配器 `zcode-acp-server server`（桥接无头
  `zcode app-server --stdio`，声明 `session/load` 续聊）。zcode CLI 内置在 ZCode
  桌面应用中、通常不在 PATH 上，适配器会自动发现桌面应用内置 CLI；若装在其他盘符或
  更深层目录，可将 `ZCODE_BIN` 设为实际的 `zcode.cjs` 路径。凭据直接复用 `~/.zcode`
  的桌面登录——无需额外 API key。Catalog 将桌面
  CLI 与 ACP 适配器分层探测：桌面版可从 PATH 的 `zcode` 或应用内置的 `zcode.cjs`
  识别；只有两层齐备才会自动注册并允许 initialize，缺少适配器时显示安装 ACP。
  `zcode-acp-server`（npm 安装，需 Node 22+）是唯一由 Agentero 管理的组件，静默
  install/update 走 npm（Windows 加 `--ignore-scripts` 跳过包内不兼容 cmd 的通知脚本；
  Unix 侧装入 `~/.local` 前缀）；卸载只移除该适配器，不删除
  ZCode 桌面应用、登录或 `~/.zcode` 数据。
  - spawn 时 Host 注入环境变量（注册项 env 可覆盖）：`ZCODE_BUILTIN_PROVIDER_CONFIG_FILE`
    指向 `~/.zcode/v2/runtime/provider/*/*/endpoint-*/zcode-builtin.json` 中最新一份——
    缺少它内置 CLI 的 provider 层不启动（backend dead）；同时注入
    `ZCODE_PERSONAL_PROVIDER_CONFIG_FILE`（`~/.zcode/v2/provider_config.json`），两变量
    齐备 CLI 才原样使用注入表，否则会改道自同步副本并使适配器的 provider 注册作废
    （zcode-acp#202，0.42.4 起适配器自身注入同组变量）；`ZCODE_BIN` 选用最新可读的
    remote-assets 或桌面应用 `zcode.cjs`，不再依赖已从较新 app-server 移除的
    `workspace/updateProviderRegistry` 标记，避免启动时直接关闭 ACP transport。
    均不存在时回落适配器默认发现逻辑。注入仅在**本地** spawn 生效：SSH 远端 Vault 不做
    该注入（本地发现的路径对远端无意义），远端沿用适配器自身的发现逻辑，上述坑在
    远端同样存在；Windows 上注入的候选根为 `%LOCALAPPDATA%\Programs\ZCode`、
    `%APPDATA%\ZCode` 缓存、`C:\Program Files\ZCode`，以及系统盘根目录下一级自定义目录中的
    `ZCode\resources\glm\zcode.cjs`（例如 `C:\Sofware\ZCode`）；并在可解析时额外注入 `ZCODE_NODE`（适配器
    在 Windows 上解析 Node 不可靠）。
  - Windows 会话启动用 `cmd /D /C` 把进程 cwd 切到 Vault。`zcode-acp-server server`
    是 serve 模式，忽略 ACP cwd，只从进程 cwd 的 `.agents/skills` 建技能索引。
    探针仍直启。UNC Vault 不能 `cd /d`，与 Pi / Custom 相同。
- Pi：无原生 ACP，走社区适配器 `pi-acp`（内部 spawn `pi --mode rpc`）；detect 用 host `pi`、
  ACP 入口用 `pi-acp`。pi 的 skill 以 `/skill:<name>` 暴露，故 Agentero 不发 `/<name>`
  mention，只注入 `SKILL.md` 正文。
- **Pi（Agentero 托管）** `builtin-pi` 是独立的本地 ACP Agent。安装资源携带锁定的适配器，首次配置或启动需要准备运行时时，Host 从 `src-tauri/pi-runtime.json` 的平台条目获取 Pi 官方发行包并验证 SHA-256。Pi 和适配器固定在同一版本目录并以绝对路径启动。原 catalog Pi 的二进制、会话、认证和配置仍使用原有路径。
- 托管 Pi 只从 Agentero 的 `pi-agent-home` 读取供应商和会话数据。供应商密钥在 Host 私有设置文件中保存，前端只读是否已配置，生成的 Pi 配置只引用进程环境变量。托管适配器清理继承的 `PI_*` 并使用 Agentero 指定的路径。设置保存可准备应用内清单的目标版本，成功后原子更新当前版本记录。当前可用版本在下载或校验失败时继续可用，旧版本目录保留供已启动的会话使用。
- Pi 启动横幅：`pi-acp` 在 `session/new` 后把 pi 的启动信息（`pi vX.Y.Z` +
  `## Context` / `## Skills` / `## Extensions` 清单）当作普通 agent message 推送。Host
  在本轮首个 message chunk 上识别该横幅并丢弃，不写入内容缓冲、不发 `agent:stream`，
  避免它出现在回答之前。
- Host 声明 `session.notices`，把实时 notice 的严重程度和原文交给当前会话的 Toast，不写入历史。旧 Codex 仅对已知的 `project_doc_max_bytes` 指令总量告警使用专用提示，普通 `Warning:` 文本照常显示。
- **Pi 项目信任（#936）**：`pi-acp` 以 headless RPC 启动 pi，pi 的
  `defaultProjectTrust` 默认为 `ask`；无 UI 可回答时按不信任处理，于是 Vault 的
  `.agents/skills` 与 `.pi/*` 项目资源被静默跳过（pi-acp 0.0.33/0.0.34 也不转发
  `--approve`）。Host 按 pi 的规则判断当前**本地** Vault：
  1. 从 Vault 向上查找 `~/.pi/agent/trust.json` 中最近的 `true` / `false` 条目（`null`
     条目忽略；路径比较在 Windows 上不区分大小写）；
  2. 没有条目时读取同一 agent 目录 `settings.json` 的 `defaultProjectTrust`
     （`always` / `never`；缺省、非法或 `ask` 都按 ask）；
  3. ask + headless（无 UI）= 不信任。
  只有 Vault 根存在 `.pi/{settings.json,mcp.json,extensions,skills,prompts,themes,SYSTEM.md,APPEND_SYSTEM.md}`，
  或 Vault 及其祖先存在 `.agents/skills`（排除用户级 `~/.agents/skills`）时才需要信任；
  没有任何需信任资源时直接视为可信（与 pi 的 `hasTrustRequiringProjectResources` 一致）。
  `PI_CODING_AGENT_DIR` 从 ACP 子进程的合并环境读取，确保与 pi 实际使用的配置目录一致。
  `agent_pi_project_trust_status` 只读返回 `{required, trusted}`；前端只在选中 Pi 且
  `required && !trusted` 时显示可关闭提示。`agent_pi_project_trust_grant` 仅写入当前
  Vault 的 `true` 条目：带与 pi 相同的 `trust.json.lock` 目录锁读取并合并已有条目、
  保留其他 key 与 `null` 值，不修改全局 `settings.json`，不自动信任；成功后丢弃该 agent
  的 warm 连接（排队中的 warm 也取消），下一轮冷启动后加载项目资源。warm 池的
  key 还包含 Pi 的**有效信任决策**（`pi-trust:trusted|untrusted`）：pi 只在进程启动时
  读取 trust，因此即使信任是在 pi 自己的 TUI 里授予或通过改 `settings.json` 生效，
  下一轮也会因变体不匹配而冷启动，不会复用启动时未信任的旧进程。远程 Vault 拒绝该操作。
- **内置 ACP 适配器（bundled 兜底层）**：`@agentclientprotocol/claude-agent-acp` 与
  `@agentclientprotocol/codex-acp` 的纯 JS 依赖树（平台二进制裁掉，约 64 MiB 未压缩）作为应用
  资源随包分发，离线开箱即用。Host CLI（`claude` / `codex`）**永不内置**，仍由用户 PATH
  或 lifecycle 安装。
  - Staging：`scripts/prepare-adapters.mjs`（版本和完整依赖树锁在 `scripts/acp-adapters/`；`pnpm adapters:stage`，
    已挂入 `beforeDevCommand` / `beforeBuildCommand`），临时目录系统 `npm ci`
    `--omit=optional --omit=dev --ignore-scripts` 安装到共享单树
    `src-tauri/adapters/node_modules/` + `manifest.json`（id/package/version/entry/nodeMajor）；
    护栏：无 symlink / 原生二进制、单文件 ≤5MB、总量 ≤80MB（`AGENTERO_ADAPTER_MAX_MB` 可调）。
    该目录进 `.gitignore`，pin 不经 pnpm-lock（对应用是惰性数据）。
  - CI：Rust `quality` / `agentero-tests` 任务各自准备 Node 22 并执行
    `node scripts/prepare-adapters.mjs`；直接运行 Cargo 不触发 Tauri 前置命令，
    TypeScript 任务的 staging 产物也不会跨 runner 共享。`cli-tests` 不依赖这些资源。
    Rust 任务只需 Node/npm，`setup-node` 显式关闭包管理器自动缓存，避免根据
    `package.json` 的 `packageManager` 字段调用未安装的 pnpm。
  - 运行时（`registry/bundled.rs`）：`init` 在 app setup 时定位资源根（打包
    `Resources/adapters`；dev 回退源码树），`adapter_at` 读 manifest。解析顺序全局唯一：
    **PATH/lifecycle 安装的适配器永远优先**，`resolve_command` 命中即走原路径，miss 才回落
    内置层。
  - Spawn（`acp/client.rs plan_local_launch`）：内置层为 `node <abs>/dist/index.js
    [descriptor args…]`，node 从合并后的 agent 环境（含 login-shell PATH）解析；Unix 的
    `cd <vault> && exec` 包装（#570）自动覆盖 node 命令。裁剪后的适配器通过注入 env 找到
    host CLI——claude 适配器 `CLAUDE_CODE_EXECUTABLE`、codex 适配器 `CODEX_PATH`——均
    优先解析用户在注册项 env 里显式配置的目标，再注入经过校验的绝对路径；无效覆盖不回退。
    Windows Claude host 必须为原生 `.exe` 或 `.js` 入口：npm 的 `.cmd` / `.bat` / `.ps1`
    shim 优先解析同目录 `node_modules/@anthropic-ai/claude-code/bin/claude.exe`（新版 npm
    包，校验 PE 头），否则解析 `node_modules/@anthropic-ai/claude-code/cli.js`，让 SDK 使用
    Node 启动。显式配置 shim 同样转换；缺少入口时在启动内置适配器前提示修复 npm 安装、使用
    原生安装器或配置 `CLAUDE_CODE_EXECUTABLE`。通用命令发现仍支持 shim，PATH 安装的
    ACP 适配器仍优先且不受此校验影响。
    详见 [Windows Claude npm shim 的 spawnEINVAL](../bug_fix/windows-claude-bundled-spawn-einval.md)。
    Windows 下传给 Node 的入口脚本参数先经 `windows_shell_path` 去除本地盘符路径的
    `\\?\` 前缀，避免安装包资源路径触发 Node 的 `EISDIR` 并在 ACP 握手前退出；
    详见 [Windows 内置 ACP 启动失败](../bug_fix/windows-bundled-acp-node-path.md)。
  - Node 门槛：claude-agent-acp 需 Node ≥22（manifest `nodeMajor`）；node 缺失或版本不足
    时该层静默关闭（`bundled_spawnable` = false），catalog 的 `last_probe_error` 显示
    `node_blocker_message` 提示，安装按钮回归 npm 路径。Codex 的 `codex-acp` 同样是 Node
    包：Codex 官方安装器只装 host CLI，不能替代适配器，因此 Codex 接入仍然要求
    Node.js/npm；生命周期守卫会在首次 host 探测返回后再决定是否启动 npm 安装。
  - Lifecycle 跳过（`registry/lifecycle.rs`）：`bundled_tier_active`（PATH 无适配器且内置层
    可 spawn）时 install/update 只装/升级 host，不再 npm 安装适配器；PATH 装上适配器后自动
    恢复双装语义。uninstall 不受影响（npm 卸载只作用于 PATH 安装）。
  - Catalog / registry：PATH 中的完整适配器优先；内置层仅在适配器、合格 Node 和 host CLI 均可用时计入 `acpCommandAvailable` / `available`。host 使用启动时的合并环境解析，显式 `CLAUDE_CODE_EXECUTABLE` / `CODEX_PATH` 优先且必须可执行；无效覆盖不回退其他 host。`binaryAvailable` / `resolvedPath` 同步反映该 host。
    缺少依赖时不自动注册，已有注册及默认 ID 保留，但当前 Missing / unavailable 优先于历史探测成功，引导和聊天不能因旧注册记录重新放行。`acpBundled` / `acpBundledVersion` 仅表示资源来源（Settings「内置」徽标），不表示 Agent 已安装。远程（SSH）无内置层，行为不变。
  - **macOS 打包陷阱**：`tauri.macos.conf.json` 的 `bundle.resources` 会整体覆盖主 conf，
    必须同步包含 `adapters/**/*`，否则 macOS 包静默丢掉内置层。
- 设置页会将 ACP 探测中的认证错误（如 `invalid_grant` / `failed to authenticate` /
  `authentication required` / `not logged in`）
  显示为「未登录」，其他握手或进程错误仍显示为「ACP 失败」。
- 「登录」按钮（`doctor_open_agent_login_terminal`）在确认式终端里执行模板
  `login_command`；写入脚本前先把命令首个可执行文件解析为绝对路径（用注册 Agent 的合并
  env / login-shell PATH），避免 `bash -lc` 看不到 zsh 的 `~/.local/bin` 而报
  `command not found`（#686）。终端只打印命令、等回车确认后才真正执行。
- 「登录」「终端」两个按钮都读取「设置 → 通用 → 系统 → 终端打开方式」（`settings.terminalApp`），
  与「在终端中打开」使用同一个终端；未设置或所选终端不可用时回退系统默认（#1116）。
- 「终端」按钮（`doctor_open_agent_cli_terminal`，仅已安装 Agent 行显示，位于「升级」与
  「卸载」之间）**直接**在该终端启动该 Agent 的交互式 CLI（无需回车确认）：命令取
  模板的交互式 CLI（`registry::interactive_cli`，通常等同 `detect_command`，如 `claude` /
  `codex` / `opencode` / `agy`；Dsh 需显式 profile，使用 shipped 的 `dsh --profile tui`）；
  ZCode 只有 ACP 适配器、无面向用户的 CLI，故不显示该按钮。二进制解析逻辑与登录按钮共用
  （注册 Agent 合并 env / login-shell PATH，#686）。
- 后台熔断（`AgentWarmGate`）：`agent_warm` / `agent_list_sessions` 失败后进入
  120s 冷却，冷却期内直接返回上次错误、不再 spawn；成功或用户消息
  （`agent_run_once`）成功后清除。

```text
spawn 用户配置的 agent
  → ACP initialize（读 loadSession / sessionCapabilities.resume）
  → session/new  或  继续：resume 优先，否则 session/load（Grok 仅 load）
  → available_commands_update → `agent:commands`
  → build_prompt（workflow + 可选 agentPersonalPrompt）
  → session/prompt → 流式 agent:stream
  → 权限请求 → 前端（ask 模式）
  → 完成（含 providerSessionId）/ 失败
```

流式 chunk 合并（`runtime/stream.rs`）：agent 通常每秒推 20–100 个小 chunk，
逐条 emit 会让 webview 每 token 重渲染一次（Windows 卡顿主因）。Host 用
~40ms 窗口合并连续同 kind 的文本 chunk 再发 `agent:stream`；kind 切换
（message ↔ thought）、tool/plan 等有序事件、`agent:completed` / `agent:failed`
之前都会先 flush，保证顺序与文本无损。`agent:tool` 的 `input`/`output` 超过
32KB 时截断为「头部 + truncated 标记」（前端只做预览渲染）。

**产物（artifacts）**：`agent:completed` 的 `AgentResultPayload.artifacts` 是这一轮在
Vault 内写过的文件，元素为 `PresentedFile { vault, path, title }`（`path` 已归一为
Vault 相对路径）。来源是 ACP `ToolCall` / `ToolCallUpdate` 的 diff 路径：Host 只在
本地 Vault（非远程、非 `remote:` 句柄）收集，先按 Vault 前缀换算相对路径，再统一走
`agentero_core::features::context::present_files` 复核——必须 `canonicalize` 后仍在
Vault 内、是普通文件、且不在 `.agentero` 下；越界、缺失或托管目录里的路径直接丢弃，
不做兜底写入。去重按 `path`，同一轮内不重复。远程/委派 turn 不产出 artifacts。
Host 同时把 `(answer_hash, sources, artifacts)` 写成 turn receipt
（`agentero_config_dir()/agent-receipts/<key>/<messageId>.json`，目录按
`(vault, agent, provider session)` 哈希）；`agent_load_session` replay 后按答案文本
哈希回填 sources / artifacts，只有该答案文本在会话里唯一时才回填，多义时不猜。
`agent_delete_session` 一并删掉该会话 receipts 目录。前端把 artifacts 渲染成产物卡片，
卡片动作见 [frontend/agent.md](../frontend/agent.md)。

ACP `terminal` 能力（Kimi Code 等 Agent 借它执行 shell 命令）见下文「ACP 终端（terminal/*）」。

run / warm / list / load / probe 共用 `agentero_acp_builder!`（name + terminal
handler）；各入口自行挂 notification / permission 回调。

**warm 与空会话**：模型列表来自 Session Setup 的 `configOptions`（协议不在
`initialize` 提供），故 warm 仍需 `session/new`。连接在池中复用，空闲 TTL 为 10 分钟。
无续聊 id 的新会话只允许领取从未使用过的 warm 会话；已使用的 slot 会被回收并走冷启动
`session/new`，不能把上一段正文或工具结果带入 New。明确携带 provider id 的后续回合仍可复用连接。
切换 warm 目标会取消旧的未完成 setup、回收不匹配的空闲 slot；已借出的连接继续服务正在执行的
prompt，结束后仍受 TTL 与退出清理约束。setup 总预算为 60 秒，超时或请求 future 被取消会
取消后台任务，禁止迟到发布；错误/超时返回前等待任务完成回收。
slot 替换、evict 和 shutdown 均有独立取消 token，不依赖 slot 是否还在池中。
取用时只有匹配的 setup 正在执行才等待（最多 5 秒），由发布/取消/退出通知唤醒；无匹配任务、
连接已被其他请求取走或池已关闭时立即走冷启动。并发取用只允许一个请求领取同一连接。
预热在收到 `session/new` 并应用首选项后立即发布连接；空闲期间的模型和用量通知更新同一份缓存，不依赖固定等待时间。标准模板使用类型化响应，Hermes、OpenCode（含 MiMo）和自定义适配器保留旧模型列表兼容读取。Unix 启动时 cwd、可执行文件和参数作为独立 argv 传递，不插入 shell 源码。

warm 的 `session/new` 在用户发出 prompt 之前只是临时会话：`session/list` 会跳过这些 id。槽位退出、setup 失败，或这条连接改去续聊另一条会话时，若 Agent 声明 `sessionCapabilities.delete` 就 `session/delete`；删不掉的 id 记在本机，重启后仍然不出现在历史里。真正发出 `session/prompt` 后，这条会话才进入历史。前端若 `session/load` 到一份没有正文的旧会话，也会把它从列表里拿掉并记住。用户在历史里删除一条会话时，Host 先把 provider session id 写入 `dismissed-acp-sessions.json`，之后的 `session/list` 会跳过它，并拆掉仍绑着这个 id 的空闲 warm 槽。若这次 initialize 声明了 `sessionCapabilities.delete`，再发 `session/delete`；没声明或 RPC 失败时，Agentero 不再显示，Agent 自己的 transcript 可能还在。
取消清理最多允许 1 秒，之后无论 RPC 是否响应均丢弃连接，由 SDK 执行进程清理：
Unix 终止进程组，Windows 仅结束直接子进程。已有残留不会按进程名自动清扫，需确认路径与
归属后清理。Windows 完整进程树回收仍为已知限制（#774）；SSH 远端宿主的进程需独立管理。

**历史查询连接池**：`session/list`、`session/load`、`session/delete` 走独立的
`AgentQueryPool`，按 `(agent, cwd, remote, 启动 variant)` 缓存一条已 `initialize` 的连接
（最多 4 条，空闲 5 分钟后回收，超限先淘汰最久未用的；`agent:registry-changed` 不主动清，
Pi 项目信任决策作为 variant 参与 key）。`session/load` 的重放通知按 `session_id` 路由给
调用方注册的 `ReplayBuilder`，因此同一连接可服务并发加载；权限请求一律拒绝，与冷启动路径一致。
`initialize` 能力（`session/list` / `loadSession` / `session/delete`）在连接建立时缓存，不再每次
重新协商。进程异常退出时连接被标记不可用，下一次调用重新 spawn；应用退出与 warm pool 一同 shutdown。
此前每次历史请求都要 spawn → initialize → teardown，打开 Zen 或点开一条会话会连续付多次冷启动成本。

Kimi Code ACP 会把 `Bash`/`Glob`/`Grep` 等工具实现为 `terminal/create`。[当前实现](https://github.com/MoonshotAI/kimi-cli/blob/main/src/kimi_cli/acp/tools.py)
会把完整 shell 文本放进 `command`；Host 对可解析的可执行文件继续按 `command + args`
直接 spawn，对无法解析且没有 `args` 的命令在 Windows 用 PowerShell、Unix 用
`/bin/sh -c` 执行，以兼容 `pwd`、`echo ...` 等 shell 命令；请求没有显式 `cwd`
时使用当前 ACP session 的 Vault cwd。若 Host 没有声明 `terminal` 能力，或 Kimi Code 版本过旧，这些工具会
直接失败并报 `ACP runtime only supports interactive Bash tool processes`。
此外 Kimi Code 的权限请求目前只返回通用 `"bash"` 字符串（[MoonshotAI/kimi-code#800](https://github.com/MoonshotAI/kimi-code/issues/800)），不会给出具体命令，因此 Agentero 默认的 Restricted 策略会拒绝、Ask 模式也只能看到 `bash`，需要用户在 Kimi 侧或 Agentero 侧开启自动批准（YOLO）才能静默执行。

多轮续聊必须传 **provider session id**（不是 Agentero runtime id）。Grok Build ACP
声明 `loadSession: true`、**不**声明 `resume`；对 Grok 调用 `session/resume` 会
`Method not found`，Host 应改走 `session/load`。

暖连接上发 `session/prompt` 若得到 `connection is no longer running` /
`failed to send outgoing request`，说明这一轮还没送到 Agent。Host 把这次失败
当成 prompt 之前的错误：丢掉这条连接，换新进程，再用已有 provider session id
走 `session/load` 重发同一条 prompt。下一轮如果没有可恢复的 provider session，
或上一轮已经失败，前端会把屏幕上已有的对话附进 prompt，避免新会话丢掉上文。

进入 prompt 阶段前，Host 先通过既有 `agent:session-info` 发出 runtime id 与 provider id 的绑定，
不依赖可选标题或首轮完成。前端在 accepted id 发布前暂存该事件，随后按序重放；标题被用户锁定也不阻断身份更新。
本地 hydrate 与删除读取 store 中的最新绑定（取消时再次读取），删除仍将 provider id 写入 Agentero 的持久隐藏表，
不改写 Agent 原生 transcript。生成中取消时，只要 provider session 已创建或本轮正在恢复，取消结果仍携带 `providerSessionId`。前端保留该 ID，并写回视觉批注 mark，使下一条消息和重启后的 pin 续聊继续同一会话；在 `session/new` 返回前取消时尚无可恢复的 provider session。

`session/load` 会把历史以 `SessionNotification` 回放。Host 在
`session/prompt` 之前 **suppress** 回放中的 stream/tool/plan（不 `agent:stream`、
不写入本轮 content buffer），避免第二轮气泡开头重复上一轮回答；usage /
commands / config 仍可在 load 期间转发。

`agent_load_session` 以 `session/load` 的响应为回放完成边界。
[ACP 协议](https://agentclientprotocol.com/protocol/v1/session-setup)要求先发送全部历史通知再返回响应，
SDK 按序等待通知 handler 完成后再处理下一条消息，因此不需要额外 200–800ms 静默等待。
没有 `session/load` 能力的 Dsh 仍沿用其本地历史读取兼容路径。

回放聚合（`ReplayBuilder`）会丢弃 Agent 侧的合成占位文本：Claude Code 在
turn 未产生回复（如被中断）时会往 transcript 里拼接合成 assistant 消息
（"No response requested."、"[Request interrupted by user]" 等），
`claude-agent-acp` 等适配器在 `session/load` 回放时原样转发。这些占位不是
真实回答，Host 在聚合历史行时按整段精确匹配过滤，避免被当作 Agent 回复渲染
（#411）。

`agent_list_sessions` 必须**跟随 `nextCursor` 翻页**。codex-acp 按全局时间窗口分
页、再在每页内部按 `cwd` 过滤，因此属于当前 Vault 的会话会散落在多页里，中间
夹着大量「空页但仍有 nextCursor」的页。只取第一页会让 Codex 历史只剩少数几条、
甚至完全为空（#338）。Host 在单条 ACP 连接内走完 cursor，按 `sessionId` 去重，
并受三重封顶保护：5s 预算、200 页、500 条；因未走完而中断时把 cursor 一并返回。
cursor 不再推进（`next == prev`）时视为走完，避免死循环。

## ACP 终端（terminal/*）

终端命令以 Windows Job Object 或 Unix 进程组持有。终止、释放或根进程退出时回收组内子进程。Windows 的启动与 CLI 版本探测隐藏控制台。

实现在 `src-tauri/src/features/agent/acp/terminal.rs`。Host 在 `initialize` 声明 `terminal: true`（`acp/client.rs` 的 `client_initialize_request`），本地实现 `terminal/create`、`terminal/output`、`terminal/wait_for_exit`、`terminal/kill`、`terminal/release`。每条 ACP 连接由 `acp_terminals` 建一个 `AcpTerminalManager`，按 UUID `TerminalId` 管理。run / warm / 历史查询的 manager 带 Vault cwd，probe 不带。

- **命令解析**（`command_and_args`）：
  - 有 `args`：`command` 经 `resolve_command` 解析成绝对路径后直接 spawn，解析不到就用原名。
  - 没有 `args`，但 `command` 本身能解析成可执行文件：直接 spawn。
  - 其余情况把整串 `command` 当 shell 源码执行：Windows `powershell.exe -NoLogo -NoProfile -NonInteractive -Command <command>`，Unix `/bin/sh -c <command>`。不经 `cmd.exe`，也不加载用户 profile。
- **cwd**：请求里的 `cwd` 优先，原样传给 spawn，不归一化，也不检查是否在 Vault 内。请求没给时用 manager 的默认 cwd，即会话的 Vault 根（`agent_spawn_cwd()` 的结果）。probe 连接没有默认 cwd，继承 Host 进程 cwd。目录不存在时 spawn 失败，返回 internal error。
- **env**：继承 Host 环境，叠加请求里的 `env`，最后用 `sanitize_appimage_env` 去掉 AppImage 的 loader 变量。这一步只在 AppImage 内运行时生效（#1002）。
- **输出**：stdout 和 stderr 由两个 reader 按 4 KiB 块写入同一缓冲区，按到达顺序交错，不区分流。上限取请求的 `outputByteLimit`，缺省 1 MiB。超限时从头部丢弃，对齐到 UTF-8 字符边界，并置 `truncated = true`。`terminal/output` 只快照当前缓冲区，以 lossy UTF-8 解码，不等待进程退出；进程已退出时附带 `exitStatus`。
- **wait_for_exit**：每个 terminal 由一个独立的控制任务独占 `Child`。进程退出后，先给两个 reader 各最多 250ms 读完剩余输出（子孙进程仍持有管道时到时即 abort），然后才发布退出状态。`exitCode` 取自 `ExitStatus::code()`，进程被信号杀死时为空；`signal` 不填。ACP 分发是串行的，所以 wait / kill / release 在分发时先拿到句柄，再经 `connection.spawn` 异步响应；等待退出时不会堵住同一连接的其它请求。
- **kill**：经控制通道调用 `start_kill` 并等待回收。terminal 本身保留，输出和退出状态仍可读。进程已经退出时直接返回成功。
- **release**：先从 manager 移除，再 kill 仍在运行的进程；之后再用这个 id 会得到 `terminal not found`。连接结束、manager 被 drop 时，控制通道关闭，控制任务同样 kill 并回收仍在运行的命令，`kill_on_drop` 作兜底。
- 单条命令没有超时，何时结束由 Agent 的 kill / release 决定。

### 已知限制

- 用普通 `tokio::process::Command` 启动，没有经过 `agentero-core::process::ProcessTree`。`kill`、`release` 和连接关闭都只结束直接子进程（shell 或可执行文件本身），Unix 上也不建进程组。shell 拉起的孙进程会继续运行，例如 `npm run dev` 启动的 `node`。
- Windows 上 spawn 没有设 `CREATE_NO_WINDOW`。release 构建是 GUI 子系统，每次 `terminal/create` 都会闪一下控制台窗口。
- 截断时要求剩余字节整体是合法 UTF-8。输出里含非 UTF-8 字节（如 Windows 本地代码页）时，一旦截断，会一直丢到最后一个非法字节之后，剩下的输出可能很少甚至为空。

## 协作者（Team）

实现在 `src-tauri/src/features/agent/team/`，前端见 [../frontend/agent.md](../frontend/agent.md#协作者)。

- **TeamService**：按团队 ID 持有团队，团队属于一个窗口和一个 Vault；跨窗口、跨 Vault 的调用一律拒绝。`agent_team_open` 打开或恢复团队，`agent_team_action` 执行 `create` / `send` / `cancelQueued` / `interrupt` / `archive`，每次变化递增 `revision` 并发 `agent:team-changed`（只发给所属窗口）。
- **队列与并发**：每个协作者一条 FIFO；`steer` 推到队头，下一轮执行。全应用同时最多 4 个协作者在跑（`MAX_RUNNING`），其余排队。`cancelQueued` 只移除排队项，`interrupt` 取消正在跑的一轮，`archive` 两者都做。
- **运行**：每轮是一次 `run_once`，`session_id` 用派发 ID，事件发往团队所属窗口；有 provider 会话 ID 时续用同一个 ACP 会话。协作者不走 warm 池，`initialize` 不声明 terminal 能力，Host 终端也被禁用。工作目录是 `<config>/agent-teams/<sha256(vault)>/work/<team>/<worker>`；提示里给出 Vault 绝对路径，只作参考，不得写入，TeX 改动只给建议。
- **权限**：`TeamReadOnly` 拒绝所有权限请求；`TeamAsk` 拒绝没有路径或涉及 `.tex` 的请求，其余交给用户确认。
- **团队 MCP**：Host 在本机回环地址起一个 TCP 桥，为每个 Lead 回合和每次 Worker 派发写一份只有本人可读的授权文件（`<config>/team-grants/<token>.json`），以应用自身可执行文件加 `--agentero-team-mcp <授权文件>` 作为 stdio MCP（`agentero-team`）注入 ACP 会话。Lead 工具：`create_worker`（`agentId` 省略时用默认 Agent）、`send_to_worker`、`list_workers`（同时列出可用 Agent）、`get_worker_status`、`interrupt_worker`、`archive_worker`；Worker 工具：`send_to_lead`。Lead 回合结束、Worker 派发结束、团队释放时撤销授权并删除文件。只有带 `teamId` 的本地 ACP Lead 才注入；内置模板和远程 Agent 不能当 Lead。
- **回报**：Worker 一轮结束后生成回报，优先用 `send_to_lead` 提交的文字，否则用该轮回答。回报进入待投递队列；`agent_team_claim_reports` 一次认领全部待投递回报，`agent_team_finish_reports(accepted)` 确认或退回。已归档的协作者不再产生回报。
- **持久化与回收**：`<config>/agent-teams/<sha256(vault)>/<team>.json` 只保存协作者的角色、Agent、权限、归档状态和 provider 会话 ID；投递记录和回报只在内存里。窗口关闭或切换 Vault 时释放该窗口的团队，取消运行和排队任务；应用退出时全部取消并停掉 TCP 桥。

| Command | 说明 |
|---|---|
| `agent_team_open` | 按 Vault + 团队 ID 打开或恢复团队，返回快照 |
| `agent_team_action` | 新建协作者、派发、取消排队、中断、归档 |
| `agent_team_claim_reports` / `agent_team_finish_reports` | 认领一批待投递回报；确认或退回 |

## 命令（摘要）

| Command | 说明 |
|---|---|
| `agent_probe` / `agent_warm` | 探测与预热 |
| `agent_run_once` | 发起一轮；`sessionId` 时按能力 resume 或 load；可选 `images[]`（base64 + mime）→ ACP `ContentBlock::Image` |
| `agent_list_sessions` / `agent_load_session` | 会话历史 |
| `agent_list_skills` | Vault skill 列表 |
| `agent_pi_project_trust_status` / `agent_pi_project_trust_grant` | 读取 / 写入 Pi 的项目信任状态；grant 合并 `trust.json` 并丢弃该 agent 的 warm 连接，见上文「Pi 项目信任」 |
| `agent_steer_run` | 对正在运行的 session 发送 ACP `_session/steering`（纯文本），返回 `injected` / `promptRequired` / `failed` |
| `agent_respond_permission` | 回答权限请求 |
| `agent_respond_elicitation` | 回答 form elicitation（Codex `request_user_input`） |
| `agent_respond_ask_user` | 回答 Grok `_x.ai/ask_user_question` |
| `agent_run_tool_lifecycle` | 静默安装/升级/卸载 catalog CLI（及 Claude/Codex ACP 适配器）；内置适配器兜底层活跃（PATH 无适配器且可 spawn）时 install/update 只刷新 host、跳过适配器 npm 安装（见上方「内置 ACP 适配器」）；本机 lifecycle 串行执行，设置页在对应 Agent 行内展示安装 / 扫描 / 探测进度（#250），Windows 使用唯一临时 `.bat` 并按 UTF-8/GBK 解码错误输出；安装失败会将 npm 缓存目录 EPERM 转成可操作的缓存迁移提示；npm 不在 PATH 导致安装失败（Windows `'npm' is not recognized...` / Unix `command not found`）时 Toast 附带「一键安装 Node.js」动作，复用后台安装通道（见 [doctor.md](doctor.md)）；受管安装探测到系统 npm 缓存不可写时自动注入独立缓存目录（`npm_config_cache`），可写的缓存不动；Unix 上所有 npm 全局安装/卸载（host、ACP 适配器及 npm fallback）统一带 `--prefix "$HOME/.local"`，避开 root-owned `/usr/local` prefix 的 EPERM（#791）；Windows 探测 `.exe` 时校验 PE 头，避免把文本 shim 当作 16 位程序执行；`uninstall` 做 best-effort npm 卸载 + 受管目录删除（不改 shell rc），成功后联动删除 catalog 注册项；见 [api.md](api.md) 与 [#225](https://github.com/poco-ai/Agentero/issues/225) |
| `agent_check_catalog_updates` | PATH scan + 版本对比：本地 `detect --version` vs npm latest；写入 `installedVersion` / `latestVersion` / `updateAvailable`。设置页「升级」仅在 `updateAvailable === true` 时显示；hermes 等无稳定 npm 源或探测失败时不显示。不塞进同步 `agent_scan_catalog`（避免 Doctor / 切换器打网络） |
| `agent_tool_lifecycle_supported` / `agent_tool_install_commands` / `agent_tool_uninstall_info` | 是否支持静默安装；平台手动安装文案；卸载清理项清单（确认对话框展示） |

ACP slash command 不是独立的 `session/compact` RPC。Host 转发 Agent 广播的
`available_commands_update`；前端提交命令时设置 `isAcpCommand`，Host 跳过
Agentero prompt envelope、skill/context 注入，并将原始 `/command` 作为
`session/prompt` 发送到当前 provider session。

## 权限

全局 `agentPermissionMode`，前端经 `runOnce({ permissionMode })` 下发（优先字段；
旧 `autoApprove` 仅 Host 侧兼容读取）：

| 模式 | 行为 |
|---|---|
| `restricted` | 默认；收紧写/敏感操作 |
| `ask` | `agent:permission-request` → 用户选择 → `agent_respond_permission` |
| `auto` | 自动批准策略项 |

## Elicitation（不稳定协议）

- Host 依赖 `agent-client-protocol` feature `unstable_elicitation`。
- `initialize` 声明 `elicitation.form`，否则 codex-acp 对 `request_user_input` 直接返回空 answers。
- 收到 `elicitation/create` → 事件 `agent:elicitation-request` → 前端表单 → `agent_respond_elicitation`。
- 确认表单的显式 `Decline` 与 `Cancel`、`Deny`、`Reject`、`No` 一样走取消；即使表单回复过期或失败，仍请求停止对应回合。普通肯定答案保留 ACP `accept` 加字段内容的语义。
- 枚举数组保留为 `kind: multiselect` 与选项列表，不降级成文本字段。`agent_respond_elicitation.content` 的字段值为字符串或字符串数组，多选按上游原生 `StringArray` 回传；显示标签在业务适配层映射回选项 value，不拼接再拆分。Grok / 普通 tool 提问仍在各自协议边界转换成原有字符串回答。

## 结构化提问（多 harness）

ACP **没有**统一的 ask-user tool 规范：各 harness 的字段名、挂载点（tool / elicitation / ext method）都不一样。Agentero 作为 ACP Client 做三件事：

1. **打开交互能力**：`initialize` 声明 `elicitation.form`（依赖 crate feature `unstable_elicitation`）；否则 Codex 等对 `request_user_input` 会直接空答。
2. **Client adapter 归一**：把不同 rawInput / 事件解析成同一套 `AskUserQuestion` 页（`parseAskUserQuestions` 等），前端只渲染一张表。
3. **Harness 特例**：OpenCode spawn 时注入 `OPENCODE_ENABLE_QUESTION_TOOL=1`；Grok 的 `_x.ai/ask_user_question` 由 Host JSON-RPC 处理（`acp/ask_user.rs`），再经 `agent:ask-user-request` / `agent_respond_ask_user` 与前端对齐；tool 镜像与 ext 去重。

| Harness | 形态 | 回答通路 |
|---|---|---|
| Codex | tool `variant: AskUserQuestion` 或 elicitation form | tool → 提升到 **底部问卷** → 下一用户轮；elicitation → `agent_respond_elicitation` |
| Claude | tool `questions[]`（含 Other 伴生页合并） | 同 tool 提升 → 下一用户轮 |
| OpenCode | tool `question` → `questions[]` | 同 tool 提升；spawn **默认 env** `OPENCODE_ENABLE_QUESTION_TOOL=1`；turn 阻塞时 cancel+drain 立刻送出答案 |
| Grok | ext method `_x.ai/ask_user_question` | Host → `agent:ask-user-request` → `agent_respond_ask_user`；与 tool 镜像去重 |

**UI 约定**：可交互表单只在 **`AgentAskUserSurface`（底部问卷）**；与 free-text composer **互斥**；transcript tool 卡不嵌选项。优先级 elicitation > Grok ext > tool 提升。

详见 [frontend/agent.md](../frontend/agent.md)。

## 工作流与 Skill

- workflow：`summary` / `qa` / `related_work` 等（面板 chips 映射）。
- `translate`：**不套 envelope**（无 `## Sources`、无 CLI 政策、不注入回答语言与个人偏好）。翻译 prompt 自己已指定目标语言并要求「只返回译文」，envelope 会与之冲突。
- Skill：Claude 倾向 `/id`；其它注入 `SKILL.md` 文本（`SkillMentionStyle`）。激活语法**只由 Host 判定**（`skill_mention_style` + `paper_reader_skill_line`）；前端不得重复推断，否则同一条 prompt 的两半会互相矛盾。
- paper-reader：写 NOTES + `paper_set_is_read`；前端任务条编排。
- Host `build_prompt` envelope **只**负责：本轮 workflow 角色、回答语言、个人偏好、可选的只读 UI skill 短指针（`translate` 不注入）、`User request`（`paper_reader` 另带激活句）。**不**再塞引用格式、CLI 政策、论文阅读顺序，也**不**在 free/qa 等 workflow 里重复 skill-follow-hint（激活靠 `skill_activation_prefix` + 注入的 `SKILL.md`；cwd 为 vault 根时 Agent 自载 `AGENTS.md`）。
- 引用约定（`AGENTS.md` / `paper-reader`）：**阅读**可用 TeX/`PAPER.md`，citation **href 优先本地 PDF + fragment**；笔记用 `[[papers/<id>/NOTES]]`；不加外层 `([…])`、不用文末 `## Sources`。路径含空格时写成 `%20`，或用 `<>` 包住目标。前端负责 pill 渲染、`.tex`→PDF 回退、百分号解码，以及残留 `blocked` 标签的显示兜底。Host `agent_resolve_citation`：`#figure=N` 在 caption 任意位置匹配 `Fig./Figure N`；`#section=N` 认阿拉伯与 IEEE 罗马章节号（如 `3`↔`III.`），纯数字不走模糊 overlap；失败时前端按 fragment 类型 Toast（短分类 + source）。
- 自由模型选择：`preferred_model_id` 可指向 ACP catalog 外的任意模型 id；Warm / Run 时始终尝试 `session/set_config_option`，失败不阻断会话。

## 模型协商

- `session/new`（及 config 更新）中的 `SessionConfigOption`（category=Model 或 name 回退）解析为 `agent:models`。
- Grok Build 的 `session/new` 可能先返回启动时的占位目录（如只有 4.6/4.5），真实目录在鉴权完成后通过 `_x.ai/models/update` 扩展通知推送（同一秒到达，标准 ACP schema 会丢弃）。Host 按 `grok_models.rs` 解析该通知并转为 `agent:models`，否则选单会一直停在占位目录、与 `grok models` 不一致。
- 若 `current_value` 不在 selector 选项中（第三方网关 / cc-switch 等只改默认 model、目录仍是官方列表），Host **注入**该 current id，避免 UI 丢失。
- `preferred_model_id`（warm / run_once）在与 current 不同时 **始终尝试** `session/set_config_option`，不要求 id 已在上报列表中；失败仅 debug 日志，不阻断会话。
- Codex `collaboration_mode`（Default / Plan 等）解析为 `agent:collaboration`；`collaboration_mode_id` 在选项内且与 current 不同时尝试 `session/set_config_option`。UI 称「模式」。Plan 才能用 `request_user_input`。不解析 / 不暴露 ACP `category: mode` 沙箱档。
- 推理强度：识别 `category: thought_level`（兼容 id `reasoning_effort` / `effort`），转为 `agent:effort`。默认值和支持的档位由 Agent/适配器决定，ACP 不规定 low/high 枚举或跨会话持久化；前端保存用户选择；面板无已存选择时传 `preferHighestReasoningEffort: true`，Host 在模型和模式协商完成后选择最高可识别档位，覆盖 warm 未完成就发送的首轮。显式 `reasoningEffort` 优先；未知档位无法排序时不覆盖 Agent 当前值，其他调用者缺省不开启此策略。`run_once` 在 new/resume/load 后、prompt 前应用 `reasoningEffort`。先完成模型和模式切换、读取完整 `configOptions`，再仅对仍在列表中且与 current 不同的档位调用 `session/set_config_option`；不支持时沿用 Agent 当前值。参见 [ACP Session Config Options](https://agentclientprotocol.com/protocol/v1/session-config-options)。
- Fast 开关（`fast-mode` model_config 选项）与上述一致：仅当会话当前值与请求值不同时才发 `session/set_config_option`，未变化的配置不再每轮重复下发（#271）。

## User-Agent（中转站亲和）

部分中转站用 `User-Agent` 做客户端亲和（new-api Codex 通道常见 `codex-cli/<version>`；Claude 侧常见 `claude-cli/*` / `claude-code/*`）。

Agentero 是 ACP **Client**：模型 HTTP **不**经 Host 转发，因此只能在 **spawn ACP 子进程时** 注入 env/config（与 bb 等 Host 一致），不能像 cc-switch 本地代理那样中途改头。

- 设置 → Agent → **User-Agent**（预设下拉 + 可手填）+ **Codex Provider id**（可选）。
- Host 在 registry snapshot 时按模板注入：
  - 所有模板：`AGENTERO_USER_AGENT=<value>`
  - `codex-acp` / `custom`：`CODEX_CONFIG.model_providers.<id>.http_headers.User-Agent`
  - `claude-acp`：`ANTHROPIC_CUSTOM_HEADERS` 中 upsert `User-Agent: …` 行
- Codex Provider 目标：显式列表；否则 `CODEX_CONFIG` 已有 keys、`MODEL_PROVIDER`、或回退 `openai`。
- 远程 SSH 转发：`AGENTERO_USER_AGENT` / `CODEX_CONFIG` / `MODEL_PROVIDER` / `ANTHROPIC_CUSTOM_HEADERS`。
- 命令：`agent_set_user_agent`；`agent_scan_catalog` 回传当前值。

说明：是否生效取决于底层 Agent 是否认上述 env/config；OpenCode/Grok 目前仅带 `AGENTERO_USER_AGENT`（多数忽略）。

**new-api 侧（源码）在做什么：**

- 读的是 **客户端请求** 的 `User-Agent`（`c.Request.UserAgent()`），不是 model id。
- 通道亲和规则可选 `user_agent_include`：子串匹配（大小写不敏感）；**默认规则该项为 nil = 不按 UA 过滤**。
- Codex 默认亲和规则还匹配路径 `/v1/responses`、模型 `^gpt-.*$`，并把客户端的 `User-Agent`、`Originator`、`Session_id` 等 **透传** 到上游。
- new-api **自己** 调上游 Codex 模型列表时会设 `User-Agent: codex-cli/<version>`（`service/codex_models.go`）——那是网关出站，不是你的客户端。

因此：若限制来自「亲和规则要求 UA 含 `codex-cli`」或上游看透传 UA，我们的 spawn 注入 **有机会** 解决；若还校验其它 Codex 专有头/路径/鉴权形态，仅改 UA **不够**。

## 注册表（非模型 BYOK）

配置「如何启动本机 Agent」：id、name、template、command、args、env、默认 id、可选 User-Agent。  
持久化在应用配置目录；**不**要求填写模型 API Key。

## 远程

远程 Vault 时在 **SSH 远端** 启动 Agent。见 [remote.md](remote.md)。远程 agent catalog 的扫描/探测/安装命令属 agent 域（`registry/remote.rs` + `commands/remote.rs`），复用 `agent::models` / `probe_agent` / `templates`；agent 域不直接依赖 `integration::remote`，而是经反转 trait `agent::remote_host::{RemoteAgentHosts, RemoteAgentLaunch}`（由 remote 域 `RemoteRegistry` / `RemoteSession` 实现，app 启动时注册为 State）走 SSH。命令壳与 bridge RPC 共用 `agent::service` 门面。

本机 ACP 会话（含 warm）另外挂 `agentero-delegate`。本机 Agent 只能把任务交给已经打开的远程 Vault，以及本机注册表里的 Agent。Host 另起一条 SSH stdio ACP，不进当前聊天流，也不和聊天 warm pool 共用连接。权限固定 Ask。默认等待 10 分钟，上限 30 分钟；超时不杀掉远端进程。`local-sim` 在本机以远端目录为工作目录，供测试。Windows 客户端与远程 Vault 一样不提供这条能力。

## 代码

`src-tauri/src/features/agent/`  
前端：[../frontend/agent.md](../frontend/agent.md)

### Windows 桌面应用内置 CLI

正常 PATH 安装优先；通过已注册安装位置（含 MSIX）定位桌面应用，再查其 `resources`，不扫描下载缓存：ChatGPT 使用 `resources/codex.exe`，Dsh 使用 `resources/runtime/cli/bin/dsh.cmd`，千问办公沿用 `resources/bin/qoderclicn.exe`，WorkBuddy 沿用 `resources/app.asar.unpacked/cli/bin/codebuddy` 的 Windows 可执行文件 / shim 解析。国际版 Qoder 不回退到 CN 引擎。

ChatGPT 的 `resources/cua_node/bin/node.exe` 与 Dsh 的 `resources/runtime/primary-runtime/dependencies/node/bin/node.exe` 可作为内置 ACP 适配器的 Node 回退；独立 Node 仍执行原有版本检查，不把桌面 GUI 当 Node，也不要求捆绑 npm。发现、可用性检查和子进程 PATH 使用同一组目录。新手引导移除独立 Node 安装步骤，设置中的主机诊断仍可用于安装或排查系统 Node/npm。

ChatGPT/Codex 与官方 Dsh 的上述 Windows 布局已在本机核对；千问办公和 WorkBuddy 本机未安装，目录沿用现有适配规则，安装检测不等于 ACP 连接成功，仍须探测实际 CLI。

仅 ChatGPT 的隔离验证：固定版本 `@agentclientprotocol/codex-acp@1.12.0`，运行 PATH 只保留 Windows System32，使用 ChatGPT 自带 Node v24.22.1 与 Codex 0.169.0-alpha.11.1，在独立空 Codex 配置目录完成 ACP `initialize`。运行时无系统 Node/npm 或 Dsh 依赖。此结果只验证带上述组件的 ChatGPT 版本，旧版纯聊天客户端未必携带这些组件；不能仅凭 GUI 已安装就报告 CLI 可用。

Pi 项目信任从 Vault 检查项目级 ancestor skills，抵达配置的 home 时停止；测试让临时 Vault 位于合成 home 下，不依赖真实用户配置。

### 本地会话工作目录

新建写作任务默认使用所选论文的目录，第一条消息发出前切换到别的论文，目录和任务归属仍是原论文。这一标记只在内存中，发出前重启应用就会丢失，之后的对话按写作模式下的当前论文处理。任何本地新对话都可在输入框底部通过文件夹按钮选择系统目录，或输入路径并按 Enter。相对路径以当前 Vault 为基准。CLI 可操作 `agent.workingDir.open`、`agent.workingDir.vault`、`agent.workingDir.paper`、`agent.workingDir.path` 和 `agent.workingDir.current`。草稿选择按对话面板和 Vault 隔离。

本地 ACP 的启动、续聊及历史加载共用会话工作目录。找不到所选目录时，发送前提示错误并保留草稿。Vault 仍用于解析上下文和权限；自定义目录脱离 Vault 时，历史按 Vault、Agent 和 provider 会话 ID 记住目录。旧会话没有目录记录时沿用 Vault 根目录，有 ACP cwd 的会话使用 ACP 提供的目录。远程会话仍取远程 Host 的目录，写作审阅仍使用隔离副本。本地会话的工作目录不是 Vault 根时，提示词在「User request:」之前写明 Vault 根路径（`working_folder_note`），让 Agent 按 Vault 根解析 Vault 相对路径和 `AGENTS.md`。对话记录里不显示这一行。
