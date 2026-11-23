# 技能与 MCP 管理

技能和 MCP 各使用独立的全局库。打开本地 Vault 或写作项目、修改全局库以及手动同步都会刷新项目副本。项目自己的内容保留原位。已有 ACP 会话的 context/delegate 继续走原协议。

## 官方目录和配置

| Agent | 项目技能 | 项目 MCP |
| --- | --- | --- |
| Claude Code | `.claude/skills/<name>/SKILL.md` | 项目根 `.mcp.json` 的 `mcpServers`，按 Claude Code 的项目批准流程启用。[Skills](https://code.claude.com/docs/en/skills) · [MCP](https://code.claude.com/docs/en/mcp) |
| Codex | `.agents/skills/<name>/SKILL.md` | `.codex/config.toml` 的 `[mcp_servers.<name>]`。Codex 仅从受信任项目载入项目配置，Agentero 不授予信任。[Skills](https://developers.openai.com/codex/skills) · [Config](https://developers.openai.com/codex/config-basic) · [MCP](https://developers.openai.com/codex/mcp) |
| DeepSeek Harness | `.agents/skills` 在官方扫描范围中，`.dsh/skills` 的优先级更高并留给项目维护者 | Cordis 从官方 `--patch <path>` 入口注册 `@deepseek-ai/dsh-mcp-client`。投影路径是项目内 `.dsh/agentero-mcp.patch.yml`。Agentero 自己启动 DSH 时传入由同一全局库生成的应用私有覆层，避免自动加载项目内的执行表达式。[Skills](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/subsystems/skills.md) · [MCP Client](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/mcp/mcp-client/README.md) · [Launcher](https://github.com/deepseek-ai/deepseek-harness/blob/master/apps/cli/reference/README.md) |
| 本机 Pi | `.agents/skills`，Pi 对项目资源沿用信任判断 | Pi 1.6.0 已有官方 MCP，项目 `.pi/mcp.json` 受信任控制。更旧版本不假定支持。[Skills](https://github.com/earendil-works/pi/blob/v1.6.0/packages/coding-agent/docs/skills.md) · [MCP](https://github.com/earendil-works/pi/blob/v1.6.0/packages/coding-agent/docs/mcp.md) |
| 托管 Pi | Agentero 所有的 `PI_CODING_AGENT_DIR/skills` | 全局服务器同步到同一私有目录的 `mcp.json`。[MCP](https://github.com/earendil-works/pi/blob/v1.6.0/packages/coding-agent/docs/mcp.md) |

Cindy 安装资源里的 `system-skills` 和应用数据里的 `shared-system-skills`（含活动索引及版本目录）将发布资源与生效版本分开。Agentero 同样区分发布资源和可编辑内容。采用 [Vercel Skills](https://github.com/vercel-labs/skills) 的共享 `.agents/skills` 和 [Agent Skills](https://agentskills.io/specification) 目录名规则，从 GitHub 导入时复用原有 HTTP 下载器。

## 存储与同步

安装资源 `skills/agentero-cli` 随应用交付，Windows 位于安装目录下，macOS 位于 `Contents/Resources` 下。沿用的内置模板通过同一来源映射参与同步。用户文件位于 Agentero 数据目录的 `skills/<name>`，禁用列表记录在同级 `disabled.json`，按名称生效。用户同名技能覆盖内置版，项目自有的同名文件优先于任何投影。Vault 和写作工作目录同步 `.agents/skills` 和 `.claude/skills` 两份投影，托管 Pi 启动前在其私有 home 的 `skills` 生成一份。写作评审在取 base 与 work 快照前同步项目，两份工作副本继承技能目录。

每个生成目录包含 `.agentero-managed`，内容为 `agentero-skills-v1:<hex SHA256>`。摘要覆盖规范化路径、类型和文件字节。完整目录核对后才更新或移除。先在同一文件系统准备完整副本，更新失败时保留原副本。原有仍可用的 Claude 目录链接继续指向共享副本。远端 Vault 仍走独立的现有初始化。

旧布置的无标记技能只有完整文件树与 Git 中任一发布前版本匹配时才自动接管。历史表同时收录 POSIX 和 Windows 的 `agentero-cli`，匹配前统一文本换行符。手动编辑的旧技能在设置里显示为项目覆盖。确认替换时重新核对摘要，原目录移到该项目的 `.agentero/skill-backups/`，然后写入当前内置版本。所有链接原样保留。

## 界面、IPC 与 MCP 合并

Skills 设置页管理启用、创建、本地或 GitHub 导入、用户技能编辑与移除，并可指定已有目录立即同步。GitHub 多技能来源需定位到具体技能目录，可用原有导入语法的单技能筛选。IPC 为 `managed_skills_list`、`managed_skills_change`、`managed_skills_sync`、`managed_skills_conflicts` 和 `managed_skills_replace`。用已有 `agentero ui` 控件 ID 验收。

MCP 设置页支持 stdio、Streamable HTTP 和内置 loopback。服务器对支持的 Agent 一起启停。IPC 为 `managed_mcp_list`、`managed_mcp_change`、`managed_mcp_sync`。前端只得到固定掩码。凭证以现有 owner-only 写入模式存入 Agentero 配置目录的 `mcp-servers.json`。项目文件存储环境引用。Claude 和 Pi 用 `${VAR}`，Codex 用 `env_vars` 和 `env_http_headers`，DSH 通过 Cordis 读取进程环境。命令、参数和 URL 是公开项目字段。应用管理的 Agent 进程收到凭证。独立终端启动的 Agent 需从自身环境提供相同的变量。Codex stdio 要求使用原变量名，重复值冲突或与启动环境冲突时拒绝，避免把一个 server 的秘密交给另一端。

JSON AST 保留未改动条目的源文本，TOML 使用 `toml_edit`。旁路 `<file>.agentero-managed.json` 每条记录 `agentero-*` 键的语义摘要，写入过程记录新旧两个摘要，使配置和清单之间被中断时也能重新同步。已编辑或未认领的同名 key 保留并报告，格式损坏的文件保持原字节。DSH 使用专用覆层与整文件摘要，其他 DSH 配置保持原样。

Git 或跨机同步可能携带投影目录。技能含脚本时同步只复制，不执行。不同机器的管理配置可能不同，共用项目时应由团队约定是否提交生成副本。
