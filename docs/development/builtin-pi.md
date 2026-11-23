# Agentero 托管 Pi

Pi 显示在本地 Agent 列表。用户配置自定义供应商后，Agentero 按固定版本准备 Pi，并沿用现有 ACP 会话、模型切换、工具事件和取消入口。启用状态只影响 Pi，现有默认 Agent 保持原设置。

## Cindy 参考与方案

本机 Cindy 将 Pi 保存在应用数据的版本目录中。安装资源里的 `pi-manager.mjs` 将会话 I/O 通过 socket 接到子进程，并为会话准备环境。公开源码的 Pi Agent 写入私有会话目录里的 `models.json` 和 `settings.json`，以 `PI_CODING_AGENT_DIR` 指定配置，并通过 Pi RPC 驱动模型和会话。Cindy 另有权限桥接。本项目复用其版本化下载和配置隔离思路，保留 Agentero 已有的 ACP 传输，避免重写会话和工具链。参考 [Cindy 的 Pi Agent](https://github.com/makecindy/cindy/blob/main/packages/maker-core/src/agents/pi/index.ts)、[Cindy 的 Pi supervisor](https://github.com/makecindy/cindy/tree/main/packages/maker-pi-manager)、[Zed 的 Node runtime](https://github.com/zed-industries/zed/blob/main/crates/node_runtime/src/node_runtime.rs)。

## 运行时与更新

固定 Pi `1.6.0` 官方平台归档以及每个目标的 SHA-256 下载上限。校验后在 Agentero 数据目录内用临时目录解包，然后发布到版本目录。首次使用自动准备，可并发复用同一结果。Windows x64 官方下载 61,995,847 字节（59.1 MiB），Windows ARM64 54.0 MiB，macOS/Linux 45.9–56.3 MiB。100 Mbps 的 Windows x64 传输理论约 5 秒，另计延迟、校验、解包和 Node 准备。网络失败允许重试，校验异常禁止发布，并由设置调用层的 `notifyError` 与 Host 操作日志报告。Cindy 的公开实现也由版本化清单下载整目录并做 SHA-256 校验。参考 [Pi v1.6.0 官方资产](https://github.com/earendil-works/pi/releases/tag/v1.6.0)、[Cindy Pi 二进制说明](https://github.com/makecindy/cindy/blob/main/apps/desktop/src/main/maker-host/pi-host.ts)。

现有 `prepare-adapters.mjs` 继续负责锁定和分发 npm 上的 `pi-acp@0.0.35`，运行时走已经存在的 Node Doctor。使用绝对 `PI_ACP_PI_COMMAND` 启动独立 Pi，可省掉 Pi npm 运行依赖。这个 adapter 另有写入 `~/.pi/pi-acp/session-map.json` 和读取全局 prompt 的代码，必须为 Agentero 调整到 `PI_CODING_AGENT_DIR` 下，验证后才能启用托管模式。保留既有用户适配器的默认路径行为。参考 [现用 pi-acp](https://github.com/svkozak/pi-acp)。

## 自定义供应商与验收

Settings → Agent → Pi 提供名称、OpenAI Completions 或 Anthropic Messages、Base URL、API key、模型列表和默认模型。按 Settings Host 的现有模式保存并掩码，处理保留旧密钥和显式清空。密钥不进入 AgentDescriptor、事件或日志。Pi 配置生成到 `$XDG_CONFIG_HOME/agentero/pi-agent-home`，使用稳定供应商 ID 和固定的环境变量引用。仅启动受管进程时注入密钥。供应商和模型用 Pi 的 `models.json`，默认选择用 `settings.json`。保存后使旧预热会话失效，新会话读取新配置。参考 [Pi models.json](https://github.com/earendil-works/pi/blob/v1.6.0/packages/coding-agent/docs/models-configuration.md)、[Pi settings.json](https://github.com/earendil-works/pi/blob/v1.6.0/packages/coding-agent/docs/settings.md)。

本地 Pi 稳定注册，允许单独禁用，禁止 catalog 移除。区分产品内置与无需 ACP 的内建适配器，Pi 继续走 ACP。所有配置控件经双语文案和稳定的 `settings.agent.pi.*` ID 暴露。用临时 Vault、测试供应商和临时 key 验证无全局 Pi 时可用、保存、请求及模型、只读工具、取消、禁用和再启用，另测离线和校验失败。

## 诊断查询

托管 Pi 内置 `agentero_query_logs`。Pi 可用 UTC/RFC3339 时间范围、级别、关键词和操作名筛选，读取脱敏后的运行日志与错误时间线。结果包括匹配计数、按操作和错误码汇总的错误数量，以及最新的匹配记录。查询只接受筛选条件和结果数。工具由 Pi 的原生扩展注册，并启动 Agentero 的只读查询进程。Host 固定日志目录，查询只接受当前日志、轮转日志和错误时间线。

## Decoupling

- `builtin-pi` 使用独立模板和显示名称。原 `catalog-pi` 仍由现有 catalog 注册、隐藏和更新流程管理。两个 Agent 的会话、认证、模型和移除动作互相独立。托管 Pi 与适配器只从版本化目录以绝对路径加载。清除继承的所有 `PI_*` 后再注入 Agentero 选择的目录和配置。适配器的会话映射和用户提示也指向受管目录。测试在临时 HOME、全局 npm 前缀和 PATH 上布置哨兵，确认托管准备和启动不读取、执行或修改这些哨兵。
- `pi-runtime.json` 固定运行时版本、平台 URL 和 SHA-256。Agentero 只依赖 ACP 进程接口。新版本在临时目录完成下载、验证、解包和准备后原子更新当前指针。现有会话保留原路径，上一版本保留用于回滚。若删除更旧目录，必须在确认该目录已无会话持有后执行。配置和会话目录置于版本目录外。首版清单随 Agentero 发布，维护者更新此文件并发版。无需应用发布的远端更新清单需要单独决定发布地址、签名和回滚机制。
