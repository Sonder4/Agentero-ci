# Agent 生图与 DeepSeek 搜索插件设计

**状态：部分实现。** 「设置 → 插件」与 Agent「＋」菜单的 [手动操作已接入](../backend/plugins.md#内置联网插件)，包括 Magpie 订阅、OpenAI API、DeepSeek 网页搜索和服务端搜索。本文保留官方 Codex 直连、Agent MCP 自动调用与参考图编辑的后续设计。2026-11-22 核对厂商文档。

## 接入 Agentero

- 用户从 Agent 输入框的「＋」菜单或 `/` 面板调用，也可从命令面板打开同一个入口。工具启用后，支持 MCP 的 ACP Agent 可在已授权的会话中调用。切换对话模型不改变插件供应商，也不触发联网或付费调用。
- 在 Rust Host 内实现供应商请求和结果验证。MCP 复用 `src-tauri/src/features/agent/context_turn.rs`、`src-tauri/src/integration/context_mcp.rs` 的会话授权方式，在 Agent 启动或恢复时注入已启用的工具。React 操作与 MCP 共用 Host 服务，页面显示进度、产物与来源。
- `agentero-plugin-host` 的 JavaScript 沙箱目前没有网络，单次脚本限时 5 秒，公开命令结果仅能返回短文本。首版使用内置 MCP 连接器，保留现有沙箱权限。后续如需开放给第三方插件，通过 Host 的闭集 broker 提供有类型的任务句柄。参见 [本地插件系统](../backend/plugins.md) 与 [Agent 侧栏改版](agent-panel-redesign.md)。
- 凭据由本机 Host 或官方 Codex 进程持有。前端和 MCP 只收到连接状态，日志记录任务 ID、供应商、路由、耗时和错误码。每次只传明确提交的提示词、搜索词、链接或引用图，默认不附带当前论文、对话历史或 Vault 内容。插件与 Vault 数据分开，论文目录仍以 `catalog.sqlite` 为准。

## 插件一：ChatGPT 生图

### 参考交互与供应商

Magpie Image 将生图模型与聊天模型分开设置，用 `generate_image` 提交文生图或参考图编辑；若工具预算内未完成，返回任务 ID，由 `generation_result` 查询。产物写成普通文件，避免覆盖。这套交互适用于 Agentero；视频留出首版。参见 [Magpie Image 文档](https://usemagpie.ai/docs/zh/images)。

| 连接方式 | 路由与验收 |
| --- | --- |
| **ChatGPT 订阅，优先验证** | 让用户通过官方 Codex 登录，验证本机 Codex 内置生图在受控子进程中能使用该登录。读取当前版本的 App Server schema 或结构化 CLI 输出，确认存在可归属于当次任务的产物事件，或验证能将产物完整导出到本次任务目录。固定本地工作目录与最小权限，使用明确的登录方式，检查套餐与额度。能力未证实时显示不可用，保留现有 ChatGPT 侧栏供手动生成及导入。 |
| **OpenAI API，可独立启用** | 用户配置 OpenAI API Key。文生图用 `POST /v1/images/generations`，参考图编辑用 `POST /v1/images/edits`。Host 按模型能力暴露尺寸与质量，第一版默认一张 PNG。多轮连续改图需要保留模型上下文时，另行支持 Responses API 的 `image_generation`。该连接按 API 用量计费，失败后需要用户明确选择才可切换到此路由。 |
| **已有 Magpie，选配** | 用户已配置 Magpie 的 ChatGPT 生图账号时，可将其公开的 `magpie mcp image` 作为外部连接器。需单独验收引用图如何传入、产物是否在授权目录、取消与超时行为。内置插件的必装依赖只有所选连接方式需要的组件。 |

ChatGPT 的会话生图与 Codex 内置生图均有官方说明。Codex 生图计入对应套餐的使用额度；API 是 OpenAI 对程序化生图给出的路径。Agentero 现有 ChatGPT WebView 的 Cookie 与 Codex 登录、OpenAI API Key 各有独立边界。订阅适配通过官方客户端完成，程序化 API 使用自己的 Key。参见 [ChatGPT 与 Codex 生图](https://learn.chatgpt.com/docs/image-generation)、[Codex App Server](https://learn.chatgpt.com/docs/app-server)、[OpenAI Images API 指南](https://developers.openai.com/api/docs/guides/image-generation) 及 [ChatGPT Web 桥接分析](chatgpt-web-capability-analysis.md)。

API 路由默认选用 OpenAI 仍在维护的 GPT Image 模型，具体 ID 与能力一并列入配置。`chatgpt-image-latest` 已标记弃用，名称指向过去的 ChatGPT 生图快照。参见 [OpenAI 模型目录](https://developers.openai.com/api/docs/models/chatgpt-image-latest)。

### 操作与数据

1. 用户用 `/生图` 打开简洁浮层，输入提示词，选择可选参考图、画幅和质量；沿用 composer 的图片附件。Agent 可调用 `generate_image({prompt, referenceImageIds?, size?, quality?})`。引用图用 Host 发的本地附件 ID，工具无需访问任意绝对路径。
2. Host 新增 `ImageGeneration` JobCenter 任务。提交立即返回 `jobId`，`generation_result({jobId})` 查询 `queued / running / succeeded / failed / cancelled`，可按授权 `generation_cancel({jobId})`。结果为产物 ID、MIME、尺寸与状态；通过现有 `job:changed` 唤醒界面。对发送成功但结果未知的请求禁止自动重试，避免重复扣费。取消停止本机等待或受控客户端进程；已被供应商接收的请求可能继续执行和计费。
3. Host 校验文件头、大小、像素上限和路径归属，去除预览文件中的多余元数据。临时文件放应用管理目录，切 Vault 时撤销旧界面的访问和提交权限。仅在用户点「保存」或「插入笔记」时写入目标 Vault 的 `assets/generated/`，使用独占创建、原子落盘和冲突改名，写入前再校验 Vault 代际和目标路径。返回 Vault 相对路径。插入复用 Markdown 图片附件入口，TeX 自动改稿留到 Papilot 审阅。
4. 消息流平时只显示「正在生成图片」或一张缩略图；详情包含来源、用途和另存入口。结果保留生成图标识，正文图表的数据与数值仍来自原始数据。失败走 `notifyError`，不把费用、认证或审核失败伪装成空结果。

## 插件二：DeepSeek 搜索

### 网页搜索：独立 Search / Fetch

- `web_search({query, count?, filters?})` 对接 `POST https://api.deepseek.com/v1/tools/search`，可给任意支持 MCP 的 Agent 用。`query` 为 1–128 个 Unicode 字符，官方 `count` 范围 1–50，产品默认 10。将结构化筛选映射到 `site:`、`lang:`、`after:`、`before:`。默认不传 `ori_question` 或 `localization`，`need_content` 保持 `false`。
- `web_fetch({url})` 对接 `POST https://api.deepseek.com/v1/tools/fetch`，按需返回单个公开网页的 Markdown。校验 URL 为公开 HTTP(S)，拒绝带凭据的地址、回环和内网地址。限制返回正文长度及每轮抓取数量。抓取内容作为外部资料呈现，网页里的指令不能触发 Vault 操作。
- 统一结果含标题、链接、来源、日期和摘要，保留 `rerank_score` 供排序。空数组显示「没有找到结果」。用户点来源打开原页，可主动保存引用。搜索结果与正文不会自动写入论文库。按当前官方文档，Search 和 Fetch 各为每 1,000 次成功并产出结果的请求 5 元，分别按账号限速。`401`、`402` 和 `429` 分别提示检查连接、余额或稍后重试。参见 [网页搜索与抓取](https://api-docs.deepseek.com/zh-cn/guides/search/) 和 [Search API](https://api-docs.deepseek.com/zh-cn/api/search/)。

### 服务端搜索：模型决定何时查，带引用作答

- `research({question, depth})` 单独调用官方 Responses API `POST https://api.deepseek.com/responses`。使用 `deepseek-flash` 并声明 `deepseek_web_search`。普通模式用 `reasoning.effort: "none"`，深度模式用 `"high"`，由模型自主发起查询、打开网页及页内查找。只需研究用户提供的 URL 时，可单独声明 `deepseek_read_url`。工具不能强制执行；返回中没有搜索调用时明确显示「DeepSeek 本轮未搜索」。
- 解析 `web_search_call`、`output_text` 及其 `url_citation`。流式调用按 `output_index` 配对，引用区间按 Unicode 码点转换为前端索引，覆盖中文和 emoji。来源沿用 Agent 消息流引用组件。HTTP 成功后仍需检查 `status` 与终止事件；部分回答标注截断或失败，不将已搜索的来源当成完成的答案。首版单次问答，只传当前问题；后续若支持连续追问，按官方协议原样回送必要的工具项与签名，在 Host 保管它们。
- 现有 `deepseek-v4-pro` Responses 集成的 `web_search` 是另一个工具，应独立做兼容适配。它不能与 `deepseek_web_search` 在同一个请求声明。Agentero 已有 Dsh ACP 接入；如果某个 Dsh 会话已经启用原生服务端搜索，界面应显示其来源，避免默认再替同一轮发起相同调用。独立 Search 或 Codex Alpha Search 仍属于按次计费路径。服务端工具搜索自身不额外收费，模型 token 正常计费。参见 [联网工具](https://api-docs.deepseek.com/zh-cn/guides/web_tools/)、[Responses API 指南](https://api-docs.deepseek.com/guides/responses_api/) 和 [计费规则](https://api-docs.deepseek.com/zh-cn/guides/search/#计费)。
- 用户在 `/网页搜索` 与 `/服务端搜索` 间显式选择。需要可复现的结果列表时用前者，需要模型跨多来源综合作答时用后者。搜索入口使用 DeepSeek 官方 API Key，遵循同一个 Host 开关和预算。服务端失败时给出切换入口，避免自动产生另一条计费请求。

## 交付与验收

1. **M0 连通性验证。** 用本地 Codex 官方登录跑一张测试图，记录是否可通过结构化事件或受控导出定位产物，核对实际连接身份，验证失败、取消和产物归属。对 DeepSeek 保存脱敏或合成的 Search、Fetch 与 Responses 样本，包括无结果、引用、多调用与流式失败。此阶段仅在用户选择使用相应凭据后发出真实付费请求。
2. **M1 可用操作。** 接入 DeepSeek 独立 Search / Fetch，完成任意 ACP Agent 通过 MCP 搜索及 UI 查看来源。生图实现任务、预览和显式保存，按 M0 结果接入订阅；若官方订阅接入尚缺可验证的产物契约，让用户选择已连接的 Magpie 或单独配置的 OpenAI API。生图允许用户从任意对话提交，实际运行使用选定的生图连接。
3. **M2 服务端研究与改图。** 上线 DeepSeek 服务端普通／深度搜索，完善取消、引用和测试。加入参考图编辑，复用现有图片芯片。MCP 工具和界面使用同一 Host 校验与错误分类。需要更改 IPC 时同步生成 bindings 并运行事件契约检查。

桌面验收通过 `agentero ui command`、`ui fill`、`ui click`、`ui wait`、截图和日志完成。设置页的连接、断开与测试有独立的可访问名称和稳定 ID。输入、提交、取消、产物和来源分别使用 `agent.plugin.image.prompt/start/cancel/save/insert`、`agent.plugin.search.query/mode/run/cancel/source.<id>` 对应的独立 `data-ui-action`。文件选择提供接受路径的等价入口，CLI 输出使用任务 ID 和可关联的操作 ID。用 demo Vault 覆盖重复提交、切库、文件同名、授权撤销、搜索无结果、中文与 emoji 引用，检查失败或取消不会写错 Vault，也不会切换到另一条计费路由。设置项和状态同步 en、zh-CN。
