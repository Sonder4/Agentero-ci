# 设置与主题

## 设置窗口

「关于」中的应用更新支持稳定版和测试版通道，默认自动检查。主窗口启动约 20 秒后检查，然后每 24 小时检查。找到新版本后后台下载、验证，提示版本与发布说明；点击「重启并安装」后进入安装。状态与下载进度在所有设置窗口同步。

自动更新使用分支仓库 Sonder4/Agentero-ci。维护者配置分支签名公钥后启用。测试通道也包含预发布，切回稳定版只接受更新的正式版本。签名验证失败会拒绝安装并通知。控件 ID 为 `settings.about.update.channel`、`automatic`、`check`、`install`，主窗口提示为 `update.prompt.install` 和 `update.prompt.later`。[维护与密钥](../development/auto-update.md)

- 独立原生单例：`settings_window_open` + `?window=settings` → `SettingsNativeRoot`。
- macOS Overlay 标题栏 + 交通灯；Windows/Linux 系统原生边框。标题栏与侧栏共用 `--sidebar` 材质（macOS 标题栏 `backdrop-blur`；`prefers-reduced-transparency` 下实色）。
- 开/关：`⌘,`、菜单、齿轮；已打开时再次触发不会重复建窗，而是还原最小化并置前；`Esc` / 标题栏 X 关闭。
- 除「移动端访问」的电脑名称默认值外，不查询或展示本机 hostname / OS 身份。电脑名称的取值顺序见下表「移动端访问」。
- 保存：`settings_set` → 广播 `settings:changed` 跨窗口同步。
- 落盘：XDG `$XDG_CONFIG_HOME/agentero/settings.json`。旧配置中的 `zoteroSyncDir` 会作为 Zotero 离线同步的首选数据目录读取，并在保存其他设置时保留。未设置时沿用记住的同步目录和自动发现。
- CLI：`agentero settings` 与 UI 共用同一文件和写锁。运行中 Host 发现外部 revision 后会重新归一化、刷新领域订阅并广播 `settings:changed`，设置窗无需重启即可更新。
- 加载策略：设置 webview 不加载完整 `App`，也不加载 PDF 引擎与 KaTeX（二者随 `App` 动态 import）。各分区 pane 按 `lazy()` 分 chunk；**当前分区**的 pane 与外壳并行预热（`preloadSettingsPane`），避免窗口刚可交互时才去拉 pane 而卡一下；其余分区首次访问才加载，已访问的保持挂载。
- 通用页的「网络代理」是 Host 级配置，启用后用于 Host 创建的 HTTP(S)/SOCKS 请求，并同步注入本地与远端 Agent 进程的 `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY`，同时合并注入 `NO_PROXY=127.0.0.1,localhost,::1` 回环豁免（用户已有的 `NO_PROXY` 条目保留在前）——OpenCode 的 ACP CLI 经 127.0.0.1 访问自身 serve 子进程，回环流量不能走代理（[#638](../bug_fix/opencode-proxy-loopback-models.md)）。旧版 Settings → Agent 的代理配置会在首次启动时迁移。

### Google Drive 账户

「通用 → Google Drive」按行显示已连接的账户和授权状态。选择账户行可编辑昵称和设置平板访问权限。账户菜单提供重新授权和断开连接。重新授权时，在浏览器中选择对应的 Google 账户。平板只显示电脑端已允许配对设备访问的账户。

在「同步」选择 Google Drive 后，空账户列表会显示「连接 Google 账号」。授权成功后，当前同步表单会自动选中该账户。内置客户端可用时，连接会打开系统浏览器。没有内置客户端时，可以在通用页配置自己的 OAuth 客户端。

连接后，在桌面研究模式打开知识库，从侧栏展开 Google Drive 浏览和操作文件。设置页继续提供授权、重连、昵称和移动端访问管理。

同步连接控件为 `settings.sync.googleDrive.connect`。通用页使用 `googleDrive.accounts.select.<id>` 选择账户，使用 `googleDrive.account.menu.<id>` 打开菜单。重新授权和断开连接现在分别使用 `googleDrive.account.reconnect.<id>`、`googleDrive.account.disconnect.<id>`。

### Agent 列表的移除与恢复

常用 Agent 行的「从 Agentero 移除」只删除注册项，并记录已移除的模板；不会卸载 CLI 或 npm 包。刷新目录、重新打开设置和重启后都不会因 PATH 中仍有命令而自动恢复。已移除的常用 Agent 收在「已移除的 Agent」中，可点恢复重新注册；自定义 Agent 移除后可用下方表单重新添加。恢复常用 Agent 使用模板默认启动配置，不保留被移除注册项的自定义环境覆盖。

CLI：`ui click settings.agent.remove.<agent-id>` 移除，`ui click settings.agent.removed` 展开恢复列表，再 `ui click settings.agent.restore.<template-id>` 恢复。系统卸载仍是独立的卸载操作，清理列表时不要使用卸载按钮。

### 技能

技能页列出内置与我的技能。同名的用户技能优先。可以创建、从本地文件夹路径或 GitHub 单技能链接添加、打开目录、启用和停用。编辑和删除适用于用户技能。用户技能保存在 Agentero 数据目录的 `skills` 下。

本地 Vault 和写作项目打开时自动同步，修改设置后同步已打开的本地 Vault 以及本次打开过的写作项目。可填绝对目录并点「立即同步技能」处理其他项目。完整技能目录复制到 `.agents/skills` 和 `.claude/skills`。托管 Pi 在下次启动 ACP 进程时从 Agentero 私有目录加载全局技能。

原先自动播种的内置技能中，与历史发布完整匹配的目录会直接升级。手工改过的副本显示为项目覆盖。点「替换为内置版本」并确认后，原目录会先移动到该项目的 `.agentero/skill-backups/`。

### MCP

MCP 页管理全局的 stdio 与 Streamable HTTP 服务器，显示内置 Agentero 本机 MCP 的状态和开关。自定义服务器可编辑、启停或移除。启用状态应用于支持项目配置的所有 Agent。凭证字段编辑时保持掩码，删除字段可以清除对应值。

打开本地 Vault 或写作项目时会合并项目配置。可以输入绝对路径，点「立即同步 MCP」处理其他项目。未认领的同名项目配置会保留并提示，修复格式错误后可重试。[项目路径和信任方式](../backend/mcp.md#项目服务器管理)

### 快捷键

「快捷键」按应用 / 知识库 / 导航分组显示当前组合，平时只显示组合按钮。页顶搜索栏可输入命令文字，或按下 / 输入组合（如 `⌘L`、`cmd+l`）只显示对应绑定。悬停该行时，在组合左侧出现清除；只有用户改过的行才同时出现恢复。点击组合后直接按新键录入；Esc 取消，Tab 或失焦结束录制。标题处可恢复全部。与已有命令（含默认别名）冲突时显示命令名并保留原绑定；普通字母、输入法组合和原生编辑 / 系统窗口控制组合保留给输入与系统操作。

默认 `⌘L` 只切换右栏，`⇧⌘L` 把选区加入 Agent 并聚焦输入框；无选区时打开并聚焦 Agent。`⌘K` 继续打开页内快速对话。Windows / Linux 使用 Ctrl 对应主修饰键。修改后即时生效，PDF、网页 iframe、笔记、代码与广场共用配置；工具栏提示和 macOS 原生菜单同步。重绑定或清除某命令会同时移除其旧默认组合及别名，恢复默认时一并恢复别名。

配置保存在 `settings.json` 的 `shortcutOverrides`：缺省命令沿用默认，`null` 表示禁用，组合对象包含 `key` 与 `meta` / `ctrl` / `alt` / `shift`。通过现有 `settings:changed` 同步窗口，重启后保留。

### UI 约定（System Settings 风格）

共用件在 `src/components/settings/settings-layout.tsx`：

| 元件 | 约定 |
|---|---|
| `PageTitle` | Title 3：`text-base` + `font-semibold`（字距/行高走字号阶梯 token） |
| `SettingsSectionLabel` | Callout 大写小标题：`text-xs` + `font-medium` + muted（避免 `text-caption` 被 twMerge 与 `text-muted-*` 互斥吃掉） |
| `SettingsGroup` / `settingsCardClassName` | 圆角 inset 卡片：`rounded-xl`、淡边框、极轻阴影 |
| `SettingsRow` / `settingsRowClassName` | Body 行：`text-sm` 常规字重、`min-h-10`、柔和行间分隔 |
| `HelpLabel` | 可键盘聚焦的 `?` 按钮（Tooltip），按压有微缩反馈 |

通用页由 `panes/general-pane.tsx` 组装；EasyScholar、隐私、Connector 和 MCP 设置区块按职责放在 `panes/general/`。MCP tunnel 与 MCP 开关保留在同一模块，区块各自管理原有状态与事件订阅，页面负责传入设置和保存回调。

侧栏（`SettingsContent`）：

- 材质：`bg-sidebar` / `border-sidebar-border`；选中项滑动高亮（`sidebar-primary`）+ `font-medium`；按压 `scale(0.98)`；方向键在导航项间移动。
- 内容区：`overscroll-y-contain`；切换分区平滑滚回顶部（尊重 `prefers-reduced-motion`）；pane 进入短时 opacity 交叉淡入。
- 主题预览卡：选中 inset ring + 按压缩放；slider 带 `aria-valuetext`。

### Agent → 本地嵌入模型

Windows x64 版通过随安装器分发的 llama.cpp b11474 运行 CPU 版，也可优先试 Vulkan。把可信来源的嵌入 GGUF 绝对路径填入「模型文件」，需要投影器的模型同时填写匹配的 GGUF。应用校验并向安装根下 `local-embedding/models` 导入，已位于此目录的同一模型可直接复用；其它路径的原件保留。安装目录必须允许当前用户管理该模型目录。模型及投影器由用户自行提供，安装器只含运行时与许可。

用合成中英文成功探测后才保存选择并切换，取消或失败保留此前可用的选择。下次启动自动恢复，退出释放子进程。可用「切换到外部服务」恢复原 OpenAI 兼容服务配置。macOS、Linux、Windows ARM64 和移动端继续使用已有外部服务能力。论文语义

验证边界（2026-11-30）：0.16.10 工作区在隔离 QA Vault 上通过 CPU 与 Vulkan 加载、合成样本与真实论文库索引、模型与投影器错误回滚；真实库界面搜索在补丁快照前端复验通过（中英文查询、面板重开、与同模型 CLI 排名一致，未复现此前白屏，根因未确认）。补丁只在 `tmp/acceptance/` 快照、未合入共享分支、未发布。索引目前使用 Windows x64 的本地模型。[Library 语义搜索](library.md#论文语义搜索)

### Agent → Pi（Agentero 托管）

在 Pi 区块选择 OpenAI 兼容或 Anthropic 兼容 API，填写供应商名称、Base URL、API key、模型 ID 和默认模型，再保存。保存时 Agentero 准备清单固定的 Pi 版本。Windows x64 首次下载约 59.1 MiB。缺少可用 Node 时可用同页的 Node 设置入口。保存后的密码框只提示已有密钥，填写新值可替换，选择「清除」再保存可移除。

Agent 选择器中的 `Pi (Agentero)` 使用独立供应商和会话目录。本机安装的 Pi 保留独立条目。取消勾选「启用 Pi」并保存可禁用托管条目，现有默认 Agent 设置保留。

## 主要分类

| 分类 | 内容示例 |
|---|---|
| 使用情况 | 当前本地 Vault 在这台电脑上近 6 个月的阅读 / token 热力图（首屏卡片：期间合计、阅读 / token 分段开关、月份与图例；格子随卡片宽度放大，默认窗口内不需要横向滚动）、本周阅读 / 论文数 / Agent 次数 / token 与本周每日柱、Agent workflow，以及读得最久的论文。点一篇论文会在主窗口打开它。数据来自 `usage_board_query`，不另建库。token 只有 Agent 在回合结束报告后才出现，否则显示「未报告」。远程 Vault 不在这里统计。清除记录仍在通用设置的隐私里 |
| 通用 | 按「论文库 / 键盘 / PDF 阅读 / 广场 / 系统 / 网络 / EasyScholar / 集成 / 隐私」分节。**键盘 → Vim 模式**（`vimMode`，默认开）是单键导航的总开关：关闭后文件树、下拉列表不再响应 `j/k/h/l`，`F` 元素提示、PDF Vim 键位一并失效（PDF 分区里的 `pdfVimKeys` 与键盘分区的 `hintModeEnabled` 开关会置灰并提示需要先开启 Vim 模式），普通输入与方向键不受影响。Translator URL、EasyScholar Key（采用与翻译服务卡片一致的布局：标题行含状态色点、密钥页链接和确定按钮，下方为 Key 输入框；密钥页链接跳转到 EasyScholar 用户中心开放接口页获取密钥，输入后点确定保存并探测，色点显示可用/不可用/未配置；留空则禁用。配置后，Library 表头的「同步出版信息」会在刷新元数据后由 Host 为当前范围拉取并解析 `#easyscholar:` 分区/影响因子指标）、Connector 开关、**MCP server** 开关（loopback Streamable HTTP，默认关；同区块可填 ChatGPT Secure MCP Tunnel 的 Runtime API key / Tunnel ID 并一键起停，接 ChatGPT 见 [用 MCP 连接外部 Agent](../usage/mcp.md)）、**广场开关**（`plazaEnabled`，默认开；关闭后侧栏隐藏且不挂载广场面板）、网络代理、**机构代理**（`institutionProxyType` / `institutionProxyPrefix` / `institutionProxyCookie`，付费文献 PDF 兜底；类型默认 `auto`，按 URL 规则 + 网关指纹 + 重写探测自动识别 EZProxy、wengine 路径式和 Astraeus 子域映射，自定义地址无需手选；前缀可从常见院校快速填充，见 [backend/institution-proxy.md](../backend/institution-proxy.md)）、文件树标签/排序、**终端打开方式**（`terminalApp`，「在终端中打开」与 Agent「登录」「终端」按钮共用此选择；下拉首项固定为「系统默认」，其余只列已安装的终端并带各自图标，一个都没探测到时在行内提示；未设置等同于系统默认（macOS 为 Terminal），所选应用未安装或启动失败时仍自动回退系统默认；macOS 支持 Terminal / iTerm2 / Otty，Windows 支持 Windows Terminal / PowerShell / CMD，Linux 按 PATH 探测常见终端含 Ghostty）、**访达集成**（macOS：安装/更新/移除「用 Agentero 打开」快捷操作，状态过期时提示更新；其余平台不显示该行，见 [backend/cli.md](../backend/cli.md)）、**PDF 阅读版式**（`pdfScrollStrategy` 纵向/横向连续滚动或逐页切换（`paginated`）、`pdfSpreadMode` 单页/双页对开，见 [pdf.md](pdf.md)）、打开行为（`autoOpenPaperNotes` 默认关，打开论文只开 PDF/HTML，可按需开启自动分屏 NOTES；开关 CLI ID 为 `settings.general.auto-open-paper-notes`，已显式保存的选择保持不变；`replaceCurrentTabOnOpenPaper` 默认关，开启后打开新论文会先关闭当前标签页）、`autoIngest`（默认开，`papers/` 下新建文件夹拖入 PDF 自动收录为条目，见 [backend/paper-import.md](../backend/paper-import.md) 的 auto-ingest 小节）、隐私（PostHog `telemetryEnabled` 控制是否上报；本机 `usage.sqlite` 记录始终开启、可一键清除） |
| Appearance | 明暗、`uiTheme`、`uiScale`、**应用内提示音**（`soundEnabled`，默认开；Agent 需要你处理，或回合结束、整篇 PDF 排版翻译完成/失败时播放 Web Audio 合成的轻提示音（仅主窗口发声），可在此试听）；界面/正文/等宽字体；Markdown 字号 / 行距 / 工具栏 |
| Agent | 目录两层检测（Agent CLI / ACP；Claude / Codex 的 ACP 适配器另有**内置兜底层**随包分发——PATH 无适配器时自动启用，行内显示「内置」徽标，悬停可见版本与「PATH 安装优先」语义；CLI 来自桌面应用包时另显示「桌面内置」徽标（悬停可见实际路径），此时「安装 ACP」按钮隐藏、install/update 只刷新 host CLI；OpenCode、Kimi Code、MiniMax Code 等原生 ACP CLI 的 Agent/ACP 入口同二进制，见 [../backend/agent.md](../backend/agent.md)）、本机缺 Node.js/npm 时页首紧凑提示（一键安装 Node.js / 跳转问题诊断；`useHostNodeStatus` 只在打开页面时检测一次，安装成功、手动刷新或诊断页装完后会重新检测并重扫目录），npm/Node 生命周期（npm 适配器行的「安装 ACP」与升级、`dsh` / `minimax-code` / `mimo-code`，以及 Windows 上的 `opencode`）在缺 Node 时先引导安装 Node 而不是启动注定失败的静默安装（卸载与带原生安装器的 Agent 行为不变）、未装「安装」/ 缺 ACP「安装 ACP」/ **有可静默升到的新版本时**「升级」（本地 `--version` 对比 npm latest；探测中/失败/hermes 等无法判定时不显示）、已安装行内「升级」与「卸载」之间的**终端 icon**（在通用设置所选终端（默认系统终端）启动该 Agent 的交互式 CLI，无需回车确认；仅 host CLI 已安装且模板定义了交互式 CLI 的行显示）、已安装或已注册行「卸载」（Trash 按钮 → 确认对话框展示 logo 与清理项：npm 全局包、受管目录，或仅注册项）、安装 / 升级进行中行内显示阶段进度条与取消（X）按钮（点击静默中止安装子进程，不弹错误）、默认 Agent、自定义 Agent 的连接说明（当前 Vault 内 stdio ACP，参数按空格拆分）、权限模式、自动精读、可选 **User-Agent**（Codex 中转亲和）、个人提示词、**常用批注**（写作魔法笔的圆盘：编辑、添加、删除、恢复预设，见 [writing.md](writing.md#魔法笔)）、划词提问 Agent、精读 Agent / 模型（`paperReader`，与划词提问各自独立）、**Embedding 端点**（arXiv 每日推荐用；`source` 在「Agentero 内置」与「自定义接口」之间切换，选内置时隐藏 Base URL / API Key / Model 三个输入框以及探测色点和 Test 按钮——凭证来自构建期注入；无 key 的源码 / dev 构建默认落到「自定义接口」且为空，见 [../backend/builtin-provider.md](../backend/builtin-provider.md)）、**本地桌面应用**（检测 ChatGPT / 千问办公 / WorkBuddy / Dsh 桌面版等不支持直接 ACP 的桌面端 App 是否安装；已装行高亮并标注「自带 CLI，可接入」、点击打开该 App，未装灰度；支持 macOS / Windows，见 [../backend/desktop-apps.md](../backend/desktop-apps.md)） |
| 翻译 | **翻译图片内文字**（`translate.translateFigureText`，默认关；`settings.translate.figureText`；图题始终翻译，见 [translate.md](translate.md#图片内文字)）、默认服务选择（含**内置 provider** `agentero`：无凭证卡片，可用时与其他免费引擎一样参与下拉探测并显示色点，可见性来自 Host `builtin_provider_status`；构建未注入 key 时禁用（无色点），当前已选中则仍留在列表里；免费引擎中的 **CNKI 翻译助手** 仅中英互译、大陆网络可用，触发风控时需到 dict.cnki.net 过验证码后重试，见 [backend/translate.md](../backend/translate.md)）、商用 API 配置（OpenAI 兼容卡片的「并发数」和「额外参数」默认收在「高级」里：并发数 1–8、默认 2，只作用于该服务商的全文翻译批次；见 [translate.md](translate.md)）、**自定义翻译提示词**（`customSystem` / `customUser`，旧 `customPrompt` 仍生效；空 = 内置；引擎规则始终保留，一行短口语只作附加偏好；占位符只认 `{{targetLang}}` / `{{sourceLang}}` / `{{text}}`，其它保存失败并在输入框下提示；用户模板留空时原文用引号包住，非空时必须含 `{{text}}`；仅 Agent / OpenAI 兼容生效，「填入默认」填学术风格块）、**划词翻译结果点击外部关闭**（`dismissSelectionOnOutsideClick`，默认关；开启后在翻译结果卡外完成点击即收起，按下后拖动、滚动、翻页和阅读器工具栏不收起，见 [selection.md](selection.md)）、语言与 Agent 座、**缓存开关**（`cacheReflowIr` 默认开，允许 IR 页缓存落盘；`cacheReflowFinal` 默认关，控制译文 PDF 缓存，单篇约 25 MB；开关只停写新文件，已有缓存仍会复用，释放空间需在「关于 → 翻译缓存」清除，见 [translate.md](translate.md)） |
| 同步 | 云同步配置：存储后端下拉（对象存储 / WebDAV / Git，与服务商 logo 同行，已配置时锁定需先解绑），按后端渲染表单（Git：仓库地址/分支 + 系统凭据提示），顶部服务商 logo（按后端分组）打开官方配置指南，自动同步、同步范围逐类开关（Git 写入 `.gitignore`）；标题旁色点显示未连接 / 已连接 / 同步中 / 错误，标题右侧放置连接 / 保存 / 立即同步主操作，底部仅保留解绑 |
| 移动端访问 | 电脑名称（依次取上次保存的名称、系统主机名）、**中继地址**（`bridgeRelayEndpoint`）和**访问密钥**（`bridgeRelayAccessKey`，读回时只有掩码）。这三项在开启后锁定。没填中继地址时不能开启；中继拒绝密钥时，页面给出提示。应用不带默认中继，部署见 [server/agentero-relay](../../server/agentero-relay/README.md)。控件 ID 为 `settings.remoteAccess.relayEndpoint`、`settings.remoteAccess.relayAccessKey`、`settings.remoteAccess.toggle` |
| 知识库诊断 | 论文补齐 / 主机运行环境 / 网络连通性 / Agent ACP 连通性 / Vault / Catalog / 双链 / 论文 aliases / 视觉批注格式；本地 Vault 可确认批量修复 |
| 关于 | 版本信息与应用更新、**反馈**（问题 / 想法、描述、可选邮箱；Host 附带版本与系统，不附带文库，见 [backend/telemetry.md](../backend/telemetry.md)）、CLI 安装/卸载（状态行由结构化字段推导并全部走 i18n，不直接展示后端英文 message；安装/卸载失败 Toast 带真实错误原因；安装成功后展示可复制的验证命令 `agentero(-cli) --version`，Windows 额外说明已自动加入用户 PATH、开新终端即可、无需重启；应用更新重启后 main window 启动时自动把已安装 CLI 同步到新版本，成功静默、失败 Toast，见 [docs/backend/cli.md](../backend/cli.md)）、「打开日志文件夹」与「清理日志」（`appLogDir()` / Host `logs_clear`，见 [backend/logging.md](../backend/logging.md)）、**翻译缓存**（显示 `reflow-ir` + `reflow-build` 占用大小，可打开应用缓存目录或一键清除，`pdf-fonts/` 不受影响）；标题右侧「Star us on GitHub」打开仓库 |

> **低频配置提醒**（#658，`src/lib/settings/reminders.ts` + `use-config-reminders.ts`）：主窗口每次启动延迟约 5s 弹一次右上角 Toast（仅首次运行向导覆盖时暂停）；若版面分析后端是本地模型，提示本机模型的性能代价，带「打开版面解析设置」与「不再提醒」；网络请求失败且未启用代理时，由全局 `notifyError` / `notifyWarning` 漏斗按网络关键字触发同款代理提示。每个提醒每会话至多一次，「不再提醒」写入 `settings.dismissedReminders`（Host 侧白名单 `layout-local-model` / `network-proxy`）。

知识库诊断页调用 Host 的 Doctor 报告与论文补齐预览（预览仅内联修复本地正文状态）。检查项各自作为小标题（带一行检测说明），标题行右侧显示 icon + 问题数；模块间用非通栏次要分隔线。列表过长时（双链 / 别名 / 视觉批注）`max-h` 内滚动。视觉批注一节可将旧版 `agent-trace` mark 一键升级为 `visual` v2。

- **论文补齐**（#932）：打开本地 Vault 时预览并内联修复本地正文状态，显示补源码（联网）、解析正文（写 `PAPER.md`）、已修复状态三类计数。「检查」重新扫描并在本节下方显示论文列表，可全选/逐篇勾选，再点击「开始补齐」；诊断页不弹出启动提醒。启动提醒与诊断页共用勾选列表，提醒通过现有 Collapsible 展开。每次切回本地 Vault 都会重新检查；只有主动点击「稍后」才在本会话抑制该 Vault 的自动提醒，检查为空或被切库取消不算推迟。
- **主机运行环境**（`doctor_check_host`）：提示性检查 Node.js / npm 可用性（路径与版本）；不依赖 Vault，未打开 Vault 时也显示。不再展示 Codex 登录状态。检查失败时错误写在该分区卡片内，不弹 Toast。node 或 npm 任一不可用时显示「一键安装 Node.js」（`doctor_install_node`），点击后作为后台任务运行（进度 / 取消在任务面板），安装成功自动重新检测。设置 → Agent 复用同一检测（`src/hooks/use-host-node-status.ts`）：node/npm 不可用时页首提示并提供相同的安装入口与跳转到本页的按钮；安装完成会广播事件，Agent 页重新检测并重扫目录（不常驻轮询）。
- **网络连通性**（`doctor_check_network`）：按当前全局代理设置并行探测 Baidu / Google / Google Scholar / GitHub / arXiv / Semantic Scholar；一行一个端点，左侧状态点，右侧显示耗时或失败原因；失败时在行内展示原始错误与修复提示。不依赖 Vault，未打开 Vault 时也显示。独立加载，探测期间刷新按钮禁用。
- **Agent ACP 连通性**（`doctor_check_agents`）：探测前先 `scan_catalog` 自动注册 PATH 上已装的目录 Agent（不必先打开设置 → Agent）；再对每个已注册 Agent 执行 ACP initialize 并写回 registry（Agent 目录页同步刷新）。每个 Agent 以卡片展示：版本在上、路径在下（Agent / ACP / 登录）；失败按原因分类并给出 hint；错误写在卡片内不弹 Toast。探测中显示 shimmer。最长约 30s/Agent，独立加载；探测期间刷新按钮禁用。

- **论文别名**：勾选与编辑标题/短 alias，标题行「修复」→ 确认后批量写入 frontmatter（不改 path）。单行「忽略」或「忽略所选」把路径写入 Vault `.agentero/doctor.json`，下次诊断不再报错；列表底部可恢复。
- **双链语义**：
  1. 「探测」→ 自动建议（默认勾选）+ 可手改候选项（默认不勾选）；
  2. 每条 git 风格整行 diff：核心变更居中高亮，按设置窗宽度窗口化前后文；
  3. 标题行「全选 / 修复」应用选中项；
  4. 下方 Agent 提示词（随 UI 语言 en/zh）：复制，或「在 Agent 中打开」（关设置、打开主窗 Agent 并预填 composer）。

主窗口把未保存的 Markdown 路径同步到 Host，因此独立设置 Webview 发起修复时仍能在任何写入前拒绝脏文件。远程 Vault 首版只显示不可用。

相关代码：`src/lib/doctor/`、`src/lib/agent/composer-seed.ts`。诊断页外壳 `src/components/settings/panes/doctor-pane.tsx` 只做报告拉取与分区编排，各检查项在同目录拆分：`doctor-backfill-section.tsx`、`doctor-host-runtime-section.tsx`、`doctor-network-section.tsx`、`doctor-agent-section.tsx`、`doctor-vault-catalog-sections.tsx`、`doctor-wikilink-section.tsx`、`doctor-alias-section.tsx`、`doctor-visual-marks-section.tsx`；共用展示件（小标题、问题行、git 风格 diff）在 `doctor-sections.tsx`，整行 diff 的文本测量与窗口化在 `doctor-line-fit.ts`（单测 `test/doctor-line-fit.test.ts`）。

## 应用更新

- 正式桌面构建的主窗口会在启动后异步检查稳定版更新，不阻塞首屏或 Vault 初始化。每次检查最多等待 30 秒，启动检查遇到网络超时会重试一次，最终失败只记日志。手动检查和安装前刷新清单各请求一次。
- 设置 → 关于可手动检查。发现新版后在当前版本号右侧用绿色 `→ v<version>` 标出可更新到的版本，并显示 Release notes，用户点击「安装并重启」后才下载、验证、安装并重启；不会静默替换应用。
- 启动更新 Toast、标题栏「新版本」标签旁及设置 → 关于均提供「更新详情」入口，在系统浏览器打开待安装版本对应的 GitHub Release；即使 manifest 没有 notes 也可查看完整更新说明。
- 发现新版后标题栏右上角常驻「新版本」标签按钮（绿色胶囊 tag，`src/components/shell/update-indicator.tsx`），点击直接下载安装并重启；下载/安装中显示 spinner 与进度文案，安装完成前不消失，详情入口仍可使用。
- 安装前会重新拉取一次远端 manifest（`refreshStaleUpdate`）：应用长期驻留导致缓存的 Update 落后于最新 Release 时，直接改装最新版；re-check 失败（离线等）则回退安装缓存清单，不会因此中断（#481）。
- 更新包由 Tauri Updater 使用内置公钥验证签名，并根据当前系统/架构从 GitHub Release 的 `latest.json` 选择产物。
- 更新检查与下载复用通用页的「网络代理」设置（`src/lib/update/service.ts` 在每次检查时读取，下载沿用检查时的代理）。Host 的 `app_update_check` 使用 Tauri Updater 自带的 HTTP 客户端，并依据原始网络错误判断是否超时。应用代理地址使用 HTTP(S) 端口。
- CLI 与应用更新直接尝试下载。请求或传输发生网络错误时，错误 Toast 提供「打开网络设置」入口，打开含网络代理配置的「通用」页。CLI 下载的每个请求仍最多等待 180 秒。
- 浏览器预览、`pnpm tauri dev`、移动端不检查更新；设置页会说明该限制。
- 只有 GitHub **已发布**的稳定版 Release 可作为更新源；Draft 和 prerelease 不会推送给普通稳定版用户。

## 主题

- `uiTheme` 默认 `default`（内置外观）：Apple 系统灰材质——冷灰低饱和中性色（oklch hue ≈260），侧栏略重于画布、卡片抬起；`--brand` / `--highlight` 保留彩色强调。覆盖见 `src/index.css` `:root` / `.dark`。
- 外观设置中的配色主题以紧凑预览网格展示背景、卡片、主色和强调色；点击预览项即可应用主题。引导页与外观设置共用 `src/hooks/use-theme-previews.ts` 加载预览和构造默认色板，布局与翻译文案仍由各入口负责。
- 「精致界面」开关（`settings.appearance.refinedDesign`，默认关）：开启后在 `<html>` 写 `data-design="refined"`，启用 `src/index.css` 末尾的可选层，关闭即原版外观。偏好存在 `agentero.uiDesign.v1`（`PREFERENCE_STORAGE_KEYS.uiDesign`，随共享 settings 同步到各窗口），由 `src/lib/ui/design.ts` 在首帧前应用。这一层不改颜色，只改：按角色的动效曲线（进入 strong ease-out、退出更短的 ease-in、开关滑块小幅回弹）；菜单 / 弹层 / 对话框从触发点放大进入、更快退出；按钮按下 0.97 缩放；设置面板 4px 上浮进入；骨架屏线性扫光；Chromium 下的连续圆角（`corner-shape: superellipse(1.25)`，胶囊与圆形保持 round）；界面中英文之间自动留白（`text-autospace`，代码、输入框和 PDF 文本层除外）。减少动态效果时去掉位移与缩放。
- 「按时间自动夜晚模式」默认开启，按本机时间在 00:00–06:00 使用深色，结束后恢复外观菜单中选择的模式（包括跟随系统）。开始时间含在时段内，结束时间不含。支持 22:00–06:00 这样的跨午夜时段，两个时间相同则暂停自动切换。主窗口、设置窗、文档窗和功能窗共用此设置。窗口回到前台时会重新计算，打开的窗口也会定期检查时钟与时区变化。
- 原生窗口 chrome 跟随当前明暗模式。`src/lib/shell/native-window-theme.ts` 调用 `window.setTheme`（`system` 传 `null` 交还系统），避免深色主题在 Windows 浅色系统下顶栏仍为白色。macOS 走 Overlay 标题栏。
- 36 个 tweakcn 预设：`src/themes/tweakcn-themes.json`（清单 `tweakcn-manifest.json`）；`src/lib/ui/theme.ts` 注入 CSS 变量。
- 刷新主题数据：`node scripts/fetch-tweakcn-themes.mjs`。
- 可访问性：`prefers-reduced-transparency` 下标题栏 / Library 表头退回实色；`prefers-contrast: more` 加深边框。
- `uiScale`：80%–150% 五档，改 `html` font-size（基数仍为 **16×scale**，与编辑器字号/行距正交；不把根字号改成 13，以免 rem 间距在 Windows 125% 等缩放下整体被压扁）。
- 字号阶梯（Apple UI 光学字阶，见 `src/index.css` `@theme`；`body` 默认 `text-sm`，PaneHeader / 侧栏 / 底栏 / 顶栏 / Dock / 库表 / Agent chrome 共用）。每档是 **字号 + 行高 + 字距** 一组，不是只改 size：
  - `text-caption` → **12px**（Caption；行高 1.35，字距 +0.012em；chip / 密集元数据；禁止再写 9/10px）
  - `text-xs` → **13px**（Callout；行高 1.35，字距 +0.006em；次要控件、快捷键）
  - `text-sm` → **14px**（Body；行高 ≈1.385，字距 0；主 chrome）
  - `text-base` → **14px**（与 Body 同档；行高 1.25，字距 −0.012em；设置/对话框标题）
  - `text-lg` → **17px**（Title 2；行高 1.2，字距 −0.018em；欢迎页等大标题）
- 字重：正文 `font-normal`（400）；强调用 `font-medium`（510）/ `font-semibold`（590）；chrome 少用 `font-bold`。可变字体（SF Pro / Geist）吃得到中间档，Segoe 等会落到最近可用字重。
- 圆角基值 `--radius`：**0.5rem（8px）**；PaneHeader / Dock 页签栏高度：**2.25rem（h-9）**。
- 字体（Appearance → Fonts，对齐 Obsidian 三分法）：
  - `interfaceFontFamily`：界面 chrome（`--font-sans` / `--font-heading`）。
  - `textFontFamily`：Markdown/笔记正文（仅编辑器根节点）。
  - `monoFontFamily`：代码块与 `font-mono`（`--font-mono`）。
  - 取值：空 = **系统 UI**（macOS SF Pro / Windows Segoe UI + 雅黑等 CJK 回退）；`system` 同义；`geist` = 打包 Geist Variable；`serif` / `mono` = 内置栈；其余 = 系统字体族名。
  - 等宽默认含 Cascadia Mono / Consolas，照顾 Windows。
  - 选择器：Popover + 搜索；Host `list_system_fonts`（fontdb）枚举本机字体。
- Markdown 编辑器（Appearance → Markdown editor）：
  - `editorFontSize`：12–20 px（默认 14，阅读区可略大于 chrome）。
  - `editorLineHeight`：1.4–2.0（步长 0.1，默认 1.6）。
  - `wikiEmbedFontSize`：批注嵌入里被引用的位置行、原文和译文，以及 Markdown 嵌入正文，12–20 px（默认 13，再乘 `uiScale`）。卡片标题栏仍用 Callout。批注备注跟 `editorFontSize`，不跟这个滑块。
  - `markdownMaxWidth`：Markdown 编辑列最大宽度。`0`（默认）为面板全宽；可选 640 / 720 / 800 / 960 / 1120 CSS px，列居中。不乘 `uiScale`。导出面不使用该宽度。
- `batchImportConcurrency`：魔棒批量导入及后续资源下载的并发上限，范围 1–10，默认 5。
- `paperNoteMode`：新导入论文 NOTES.md 壳的初始化方式，四档：
  - `standard`（默认）：aliases + `# 标题` + 摘要引用块（zh-CN 机翻，失败省略）。
  - `title-only`：aliases + `# 标题`，不写摘要。
  - `blank`：仅 aliases frontmatter。
  - `custom`：渲染 vault 内 `.agentero/templates/NOTES.md`（变量 `{{title}} {{authors}} {{year}} {{date}} {{abstract}} {{arxiv_id}} {{doi}} {{url}} {{id}}`，`{{abstract}}` 为原文不翻译，未知变量原样保留；模板缺失回退 standard）。选中该项时显示模板路径与「生成起始模板」按钮（`notes_template_seed`，仅当模板不存在时写入）。
  - 所有模式产物都保证含 aliases frontmatter；只影响新导入，不改存量笔记。

## i18n

- 用户文案一律 `t()` / `react-i18next`；en 源语言，同步 `zh-CN`。
- 词条：`src/i18n/locales/`。
- Appearance → Language：`applyLocale` 在设置窗本地立即切语种（设置 webview 不挂 `useAppBootstrap`）；`settings:changed` 广播时各窗口 `subscribeSettings` 也会再应用一次，主窗另经 bootstrap 同步原生菜单。

## 代码

- UI：`src/components/settings/`
- 状态：`src/lib/settings/`
- 已迁移的写作、Agent、Zotero 和显示偏好与 CLI 共享 `settings.json` 的 `frontendPreferences`；首次迁移保留已存在的共享值。详见 [CLI 配置](../backend/cli.md#应用设置settings)。
- 更新服务：`src/lib/update/`

官方账户、云写作和账户关联的托管能力已移除。设置继续提供本地 Vault、Agent、翻译与 S3、WebDAV、Git 同步。
