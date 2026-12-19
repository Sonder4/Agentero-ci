# MCP Server

Streamable HTTP MCP，桌面端与 headless CLI 共用 `crates/agentero-mcp`。设置开关打开后桌面在进程内 loopback 监听；关掉即停。CLI 用 `agentero mcp serve` 前台常驻，不需要桌面 App。默认作用域是当前打开的**本地** Vault；`vault_list` 会列出允许访问的本地 Vault，其它工具可用可选参数 `vault`（绝对路径）切换到其中任意一个。

应用内 Quick Chat / 侧边栏用的是另一条会话级 stdio MCP（`agentero-context`），只读本轮授权的来源，不复用这里的全局工具面。见 [context.md](context.md)。

远端 Vault 不服务。无鉴权，只绑 loopback。

## 开关与地址

设置 → 通用 → **MCP server**。

| 设置 | 默认 | 说明 |
|---|---|---|
| `mcpEnabled` | `false` | 启停 listener |
| `mcpPort` | `8765` | 只绑 `127.0.0.1` |
| `mcpTunnelId` | `""` | OpenAI Secure MCP Tunnel ID（`tunnel_` + 32 hex） |
| `mcpTunnelApiKey` | `""` | Runtime（Restricted）API key；回显为 mask |

监听 URL：`http://127.0.0.1:{port}/mcp`。设置页端口旁绿点表示正在听；点击 URL 复制。

Host commands：`mcp_get_status` / `mcp_set_enabled` / `mcp_set_port` / `mcp_set_vault` / `mcp_set_known_vaults` / `mcp_set_parent_dir`，以及隧道相关 `mcp_tunnel_status` / `mcp_tunnel_start` / `mcp_tunnel_stop`。状态事件 `mcp:status`、`mcp:tunnel-status`。前端把 `agentero-recent-vaults` 同步给 `mcp_set_known_vaults`；`mcp_set_vault` 也会把当前 Vault 记入已知列表。

`initialize.serverInfo` 带 `title`、`websiteUrl` 和 `icons`（应用 PNG 的 data URI）。客户端可以忽略不画。

`resources/list` 不带 `icons`：resource 级图标是完整 data URI，每次调用都会重发同一张 PNG，白白占模型上下文（#1139）。品牌图标只保留在 `serverInfo.icons` 这一处。

`initialize.instructions` 指向下方 resources，并强调 `paper_list` 默认瘦字段、覆盖 NOTES 前需确认。

无鉴权。不要把端口绑到非 loopback。

## Headless（`agentero mcp serve`）

无桌面的机器上前台启动同一份工具面，交给 systemd 一类监督器。收到 SIGTERM 或 Ctrl-C 退出。必须显式给出 Vault（`--vault` 或 `AGENTERO_VAULT`），不会从当前目录向上猜。

```sh
agentero mcp serve --vault /path/to/vault --listen 127.0.0.1:8765
```

| 参数 | 默认 | 说明 |
|---|---|---|
| `--vault` / `AGENTERO_VAULT` | 无 | 当前打开的 Vault，必填 |
| `--allow-vault` | 无 | 额外允许的本地 Vault，可重复。`vault_list` 只返回这些路径加上 `--vault` |
| `--listen` | `127.0.0.1:8765` | 只接受 `127.0.0.1` 或 `::1`。跨机器用 SSH 本地转发 |
| `--expose-paper-text` | 关 | 对应桌面 `mcpExposePaperText`。打开后 `paper_text_get` 会把 PDF 正文交给客户端 |
| `--parent` | `papers` | `import_id` 的默认父目录 |
| `--note-mode` | `standard` | 入库时的 NOTES 壳：`standard` / `title-only` / `blank` / `custom` |
| `--translator-url` | 无 | 全局参数。也会读 `AGENTERO_TRANSLATOR_URL` 和 CLI 配置 |

不读桌面 `settings.json`（`--translator-url` 仍走 CLI 全局解析，包括 `AGENTERO_TRANSLATOR_URL` 和 CLI 配置）。进程一直占着前台，监听地址打到 stderr；`--json` 的成功包在进程退出时才写到 stdout。OpenAI 隧道、stdio 传输、非 loopback 监听仍只在桌面端。导入后的解析/版面任务、删除时取消进行中的任务、打开中的 Vault 的内存双链索引，只在桌面进程内的宿主钩子上发生。

## ChatGPT Secure MCP Tunnel

App 开着且 MCP 开关打开后，设置区按界面顺序填写：先 **Runtime API key**，再 **Tunnel ID**，装好 `tunnel-client` 后点 **Start**。Agentero 随即 spawn 并持有 `tunnel-client run`。按钮旁绿点表示隧道已连通控制平面；**注意 `/readyz` 返回 200 不代表认证成功**，真正的 ready 信号是 `tunnel-client health --require-control-plane-poll` 的 `control_plane_poll.ok=true`。

隧道子进程随 Agentero 退出而停止（`RunEvent::Exit` 里 kill），设置区 **Stop** 与关闭 MCP 开关也会真正结束进程；宿主异常退出（崩溃、强杀）遗留的孤儿会在下次启动时按 `--profile-dir` 清扫。找不到 `tunnel-client` 时按钮禁用，并提示可复制安装命令 `brew install openai/tools/tunnel-client`，不会自动安装。该状态不是进程级缓存：`mcp_tunnel_status` 在未运行时重新 `resolve_command`，设置页在缺失期间每 2 秒拉一次状态，二进制出现后相位回到 `stopped`，不必重启应用。

Agentero 用独立 `--profile-dir`（`$XDG_CACHE_HOME/agentero/mcp-tunnel`）运行 tunnel-client，避免串到用户已有的 `~/.config/tunnel-client/*.yaml`；API key 只通过子进程 env `CONTROL_PLANE_API_KEY` 注入，不出现在命令行参数或 UI 日志。

Codex / Inspector 也可直接打 loopback URL。stdio 子进程不是这条通路。详细逐步教程见 [用 MCP 连接外部 Agent](../usage/mcp.md)。

## Resource

| URI | MIME | 内容 |
|---|---|---|
| `agentero://vault` | Markdown | 当前路径、schemaVersion、papers、unread，以及已知 Vault 列表 |
| `agentero://agent-invariants` | Markdown | MCP 专属规则 + `agentero-core::ops` 的通用 agent invariants（不含 CLI 命令；CLI 指引在 bundled Skill 正文，见 #1141） |
| `agentero://skills/agentero-cli` | Markdown | `src-tauri/skills/agentero-cli/SKILL.md` 的跨平台正文，参考文件随已安装或投影技能提供 |

CLI flags 更新后运行 `pnpm cli:skill-ref`，并提高技能入口的整数 `version`。

## 项目服务器管理

- Claude Code 从项目根的 `.mcp.json` 读取 `mcpServers`，按自己的项目服务器批准流程启用。[Claude Code MCP](https://code.claude.com/docs/en/mcp)
- Codex 从可信项目的 `.codex/config.toml` 读取 `[mcp_servers.*]`。信任由 Codex 管理，Agentero 不自动授予。[Codex MCP](https://developers.openai.com/codex/mcp) · [Codex 配置优先级](https://developers.openai.com/codex/config-basic)
- DeepSeek Harness 的项目文件为 `.dsh/agentero-mcp.patch.yml`，使用 Cordis launcher 的 `--patch` 与 `@deepseek-ai/dsh-mcp-client`。从终端手动启动时须显式传该覆层路径。Agentero 启动 DSH 时使用同源的应用私有覆层。[DSH launcher](https://github.com/deepseek-ai/deepseek-harness/blob/master/apps/cli/reference/README.md) · [DSH MCP client](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/mcp/mcp-client/README.md)
- 本机 Pi 1.6.0 的官方 MCP 集成从可信项目的 `.pi/mcp.json` 读 `mcpServers`，较早缺少官方 MCP 的版本无法读取。托管 Pi 从 Agentero 所有的 `PI_CODING_AGENT_DIR/mcp.json` 读取。[Pi MCP](https://github.com/earendil-works/pi/blob/v1.6.0/packages/coding-agent/docs/mcp.md)

项目配置的 `agentero-*` 条目由相邻的 `*.agentero-managed.json` 记录所有权。手改的同名条目和无法解析的用户文件保留原样并报告。应用数据中的凭证按现有 owner-only 模式保存。项目文件只含引用，由 Agentero 启动的本地 Agent 接收环境变量。外部进程需自行提供对应变量。内置 loopback 与 ACP 每会话的 context/delegate 各自管理。

无 Vault 时 `agentero://vault` 仍列出，`resources/read` 返回「未打开 Vault」正文。`initialize` instructions 提示先读 vault → invariants，再调用 tools。

`resources/list` 与 `resources/read` 都带 SEP-2549 缓存字段 `ttlMs: 0`、`cacheScope: "private"`：MCP `2026-07-28` 把它们列为必填，而部分客户端（如 Qoder）即使协商到旧版本也按新 schema 校验；值为 0/private 表示 Vault 内容随时可能变化、且只允许本客户端缓存。字段无条件发送，旧客户端会忽略未知字段。

## Tools

`ref` = paper id 或 vault 相对路径（如 `papers/1706.03762`）。禁止 `..`。

每个 tool 都声明 `outputSchema`，成功时走 MCP `structuredContent`（ChatGPT 需要这份才能理解结果）。

| Tool | 作用 |
|---|---|
| `vault_list` | 列出用户打开过的所有本地 Vault（绝对路径、`name`、`exists`、`open`）。把返回的 `path` 作为其它工具的 `vault` 参数即可切换作用域；未出现在列表里的路径会被拒绝 |
| `paper_list` | 列表。**默认**每行只有 `id/path/title`（省 token）。`fields[]?` 按需加字段（`year`/`date`/`tags`/`authors`/`isRead`/…）；`full?` 恢复完整 metadata 行。另有 `query?`、`tag[]?`、`unread?`、`limit?`（默认 50，封顶 200）。abstract 只在 `paper_get`。 |
| `paper_get` | 单篇 metadata（含 abstract） |
| `paper_paths` | 相关路径：论文目录、`NOTES.md`、`PAPER.md`、`marks/`、本地 PDF、TeX 存在时的 `source/`；不读正文 |
| `paper_set_read` | 设置 catalog `isRead`（默认 true） |
| `paper_set_meta` | 更新论文元数据（`publication`、`title`、`date`、`doi`、`arxivId`、`authors`），同步更新 `catalog.sqlite` 与 `metadata.json`；同一操作也可由已授予 `catalog:write` 的本地插件调用 |
| `import_id` | 魔棒入库（arxiv / DOI / URL）。`parent?` 默认当前 Library 作用域或 `papers` |
| `discover_arxiv` | 查询式发现：`keywords[]?` / `keywordMatch?`（`all` 默认 AND / `any` OR）/ `categories[]?` / `since?` / `until?` / `top?` / `maxCandidates?`，确定性词法排序，返回短名单（含 arXiv id，供后续 `import_id`）。`dedup?`（默认 true）剔除已在库的论文；无 Vault 时也可用（跳过去重）。不写 Vault |
| `paper_notes_get` | 读 `{paper}/NOTES.md`（文件不存在则空字符串） |
| `paper_notes_write` | 写 `NOTES.md`。`mode`: `replace`（默认）或 `append` |
| `paper_tag_add` | 加标签；可用 `topic:blue` 色后缀 |
| `paper_tag_rm` | 删标签 |
| `paper_tag_set` | 整体替换用户标签（保留内部 `@zotero:` / `@arxiv:` 标签）；增量修改仍用 add/rm |
| `paper_tag_list` | 全库标签清单（`name` / `color` / `count`）；`all?` 包含内部标签 |
| `paper_move` | 论文/组织目录移动到另一个 `papers/` 父目录，保留 basename；同 Vault 更新双链与 catalog，`toVault?` 时跨 Vault 迁移。重命名或非论文路径用 `file_move` |
| `paper_text_get` | **opt-in**（#676，默认关闭）：读取论文 PDF 的分页文本。`ref` + `pages?`（1-based，缺省全篇）+ `max_chars?`（每页字符预算，默认 20000、上限 50000）。需在设置中开启 `mcpExposePaperText`，未开启时调用直接报错；开启即意味着正文文本将发送给隧道另一端的外部客户端 |
| `layout_list` | 侧栏版面索引（需 `{paper}/source/layout-index.json`）。`kind[]?`、`minScore?` |
| `layout_get` | 按 region id 取一条（如 `figure-3`） |
| `annotation_list` | 按论文 `ref` 读取批注及引用文本，可用 `kind` 筛选。桌面平台及其 headless CLI 可用，Android 和 iOS 不注册此工具 |
| `annotation_get` | 按论文 `ref` 和批注 `id` 读取一条批注及引用文本。桌面平台及其 headless CLI 可用，Android 和 iOS 不注册此工具 |
| `lab_machines_list` | 查询 Research Lab 机器的 ID、名称、类型和标签 |
| `lab_campaigns_list` | 列出 Research Lab 实验 |
| `lab_campaigns_get` | 按 `campaign` 读取实验、运行记录和结果表相对路径 |
| `lab_runs_list` | 列出运行记录，可按 `campaign` 或 `status` 筛选 |
| `page_read` | 按**物理页**读一篇论文正文（需 `{paper}/source/layout.json`，schemaVersion 3；桌面端跑过版面分析）。`ref` 必填，`page` 为 1-based 物理页。返回该页**阅读顺序**下的全部 region，外加 `textRegions`（段落级）；`pageCount` 为布局页数，越界页返回空数组而非报错 |
| `vault_search` | 只读全库关键词 AND 搜索（大小写不敏感，非语义检索），包含 Markdown 和科研表格 `*.table.json`。命中的 `path` 可以是 `*.table.json`。`query` 必填；`limit?` 默认 60，限制到 1–200。根目录由当前作用域 Vault（`vault?`，缺省为打开的 Vault）决定，不接受任意客户端路径。返回 `hits`（相对 `path`、`snippet`、1-based `line`、`title`、`score`、可选 `paperPath`、可选 `page`）及 `truncated`；`PAPER.md` 正文命中会带上由 `source/layout.json` 映射出的 1-based 物理页码 `page`（无法唯一确定时省略）。Markdown 命中用 `file_read {"path": hit.path}` 回读；表格命中用 `table_query` 读匹配行。可选元数据过滤 `year`（精确）、`publication` / `doi`（大小写不敏感子串）、`isRead`（bool）：一旦给出，只保留能映射到 catalog 论文且全部匹配的命中，表格命中一律丢弃 |
| `file_list` | 列一层目录。`path?` 为 Vault 相对路径，空则根目录。跳过 `.agentero`、隐藏目录和 LaTeX 编译产物。`limit?` 默认 200，最多 500 |
| `file_read` | 读一个 UTF-8 文本文件（如 `drafts/main.tex`、`notes/idea.md`）。不限 `papers/`。科研表格超过 2 MiB 时改用 `table_query` |
| `file_write` | 写 Vault 相对路径。`encoding`: `utf8`（默认）或 `base64`（图片等二进制）；`mode`: `replace`（默认）或 `append`（仅文本）。父目录不存在会在 Vault 内创建。覆盖前需用户确认。不能追加或覆盖已有 `*.table.json`；新建缺失的表格时正文必须能通过表格校验。frontmatter 为 `type: experiment` 且 `status: locked` 的 Markdown 不能替换或追加（错误码 `experiment_locked`，不写盘）；新建文件允许 |
| `table_query` | 按存储顺序读取已有 `*.table.json`。可选 `registryId`、`field` + `equals`、`includeArchived`（默认 false）、`limit`（默认 50，夹到 1–200）、`offset`。单元格按字段名返回。不写盘。`table_upsert` / `table_update_cells` 的 `expectedRevision` 来自这里 |
| `table_upsert` | 已有科研表格的写路径之一。每行是 `{ registryId?, values }`，`values` 按字段名。省略 `registryId` 则追加并签发下一个注册编号。`expectedRevision` 必填。写入前需用户确认 |
| `table_update_cells` | 已有科研表格的另一条写路径。每个单元格是注册编号、字段名和值（`string` / `number` / `boolean` / `null`）。一次调用全成或全不成。`expectedRevision` 必填。写入前需用户确认 |
| `file_move` | 移动/重命名 Vault 内一个文件或目录。`from` / `to` 都是 Vault 相对路径，目标必须不存在；同时更新可解析的 wiki 链接与 `papers/` catalog 路径。覆盖前需用户确认 |
| `file_delete` | 删除一个或多个 Vault 路径。默认移入回收站（`.agentero/.trash`，可撤销；`papers/` catalog 行随文件快照/恢复）；`permanent=true` 永久删除文件与 catalog 行。删除前需用户确认 |

除 `vault_list` 外，所有工具都接受可选 `vault`（绝对路径）：缺省 = 当前打开的 Vault；给值时必须命中 `vault_list` 返回的本地 Vault。

语义边界：

- `paper_move` 是论文库语义：参数是 `ref` + `toParent`，保留目录 basename，只能落到 `papers/`，可带 `toVault` 跨 Vault；`file_move` 是通用路径语义：`from` → 完整目标 `to`，可重命名，也可处理 `papers/` 外的文件。二者对 `papers/` 的 catalog/双链更新复用同一套 core 事务。
- `file_delete` 覆盖 CLI `paper delete` 的两种模式：默认回收站，`permanent=true` 对应 `--files`；不再单独提供 `paper_delete` 别名的工具。
- `paper_tag_set` 是替换，`paper_tag_add` / `paper_tag_rm` 是增量；三者共用 core 的标签写入函数，不会各自实现一套。

`vault_search` 复用 Host 搜索算法，不建索引；在遍历/读取前沿用 `file_read` 的路径过滤与符号链接边界。扫描大小写不敏感的 `*.md`（含 `PAPER.md` / `NOTES.md`）以及 `*.table.json`（扩展名是 `json`，只认这个后缀，不索引其它 JSON）。跳过隐藏/系统目录、`source`、超过 2 MiB 的文件；沿用深度 16、最多 20,000 文件的扫描上限。空白 query 返回空结果。`truncated` 仅表示匹配数超过 limit，不是扫描完整性或游标分页的保证。Markdown snippet 会去除常见前缀、最多约 200 字符。表格命中的 `title` 是表的 `name`；匹配落在某一行时 snippet 带注册编号和字段名，否则是表名。每个文件最多一条命中，条件仍是全部词都出现（AND）。catalog 元数据过滤会丢掉表格命中。表格正文用 `table_query` 读取，不用 `file_read` 代替行查询。回读 Markdown 后用 line 定位原行。

`vault_search` 的 `page` 与 `page_read` 都是**启发式**的：`PAPER.md` 命中行与 `layout.json` 的 `text` region 做归一化（小写 + 折叠空白）后的等式/包含匹配，只有所有匹配 region 落在**同一个** `pageIndex` 时才返回页码，否则留空——绝不返回猜测。语义检索不在 MCP 范围（由外部索引承担），这里只补"页码语义 + 结构化元数据过滤"。

复现（macOS 未 stage 打包资源时可仅为测试设置 `TAURI_CONFIG='{"bundle":{"resources":[],"macOS":{"frameworks":[]}}}'`）：

```bash
cargo test -p agentero-mcp
cargo test -p agentero-mcp --lib vault_search_ -- --nocapture
cargo test -p agentero-mcp --lib page_read_ -- --nocapture
cargo test -p agentero-core --lib features::markdown::search -- --nocapture
cargo test -p agentero-core ops::tests
cargo test -p agentero-core pdf::layout_index
```

`vault_search_protocol_round_trip_reads_fixture_hits` 使用 `test/fixtures/mcp-search` 测试资料，实际运行内存 JSON-RPC 的 initialize、tools/list、tools/call 与 file_read 回读；不启动 listener，不代表 Streamable HTTP / App UI / Tunnel 的端到端验收。

`paper_notes_write`：

- 只写 `NOTES.md`，不动 `PAPER.md` / `source/` / `marks/`
- 原子写
- `replace`：新内容没有 YAML frontmatter 时保留原 aliases 头
- `append`：追加正文，保留 frontmatter
- 编辑器有未存改动时走现有 `vault:file-changed` 冲突逻辑

二进制写入示例（保存三个字节 `00 ff 80`；真实图片使用完整文件的 Base64）：

```json
{"path":"assets/data.bin","content":"AP+A","encoding":"base64"}
```

`file_read` / `file_write` / `file_move` / `file_delete`：

- 路径是 Vault 相对路径，禁止 `..`；符号链接解析后必须仍在 Vault 内
- `file_read` 与默认的 `file_write` 只接受 UTF-8 文本，单次最多 2 MiB，拒绝二进制扩展名及 NUL。`file_write` 的 `encoding: "base64"` 可保存图片、PDF、压缩包等二进制，使用标准带填充 Base64（不带 `data:` 前缀），仅支持 `mode: "replace"`，解码后最多 2 MiB；返回的 `bytes` 是实际写入字节数。解码失败或超限不创建目录、不修改文件。Markdown 仍须为 UTF-8 文本，NOTES、表格、锁定实验及托管路径保护同样生效。`file_move` / `file_delete` 不读取内容，可移动/删除目录和二进制附件。`*.table.json` 超过 2 MiB 时 `file_read` 失败，改用 `table_query`（行操作最多读 32 MiB）
- `file_write` 不能追加 `*.table.json`，也不能覆盖已有的 `*.table.json`（错误码 `use_table_ops`，不写盘）。创建尚不存在的 `*.table.json` 时，正文必须是合法表格，非法 JSON 不会落盘。已有 Markdown 若第一个 frontmatter 块是 `type: experiment` 且 `status: locked`，替换和追加都返回 `experiment_locked` 且不写盘；新建该文件允许。判断是行扫描，不是 YAML 解析
- 与文件树相同，拒绝 `.agentero`、`.` 开头的隐藏项（`.agents` 除外）、`target` 等忽略目录，以及 `.aux` / `.log` 等 LaTeX 编译产物
- 不写 `NOTES.md`（仍走 `paper_notes_write`，以保留 frontmatter）、`marks/annotations.json`、`source/layout-index.json`、`source/layout.json`、`catalog.sqlite`
- 原子写。编辑器打开同一文件时走 `vault:file-changed`
- `file_move` 复用 Host 的 wiki 重命名事务：先移动，再重写链接，失败会回滚；`papers/` 下的路径同步更新 catalog
- `file_delete` 默认进入 Vault 回收站（undoable）；`permanent=true` 时永久删除，调用方必须先取得用户确认

批注编辑和 Research Lab 执行命令见 [CLI 文档](cli.md)。`paper_text_get` 的分页文本提取需要单独授权。

机器契约与 CLI 共用 `agentero-core::ops`；CLI 侧用 `agentero describe` 自省。

## Ops 目录

`crates/agentero-core/src/ops/` 是人工维护的机器契约目录，不是 clap 反射。CLI、MCP 和插件 broker 共用它。

| 文件 | 内容 |
|---|---|
| `catalog.rs` | 全部 `OpSpec`，顺序稳定；条目默认 internal / `unspecified` / `"0"` |
| `classify.rs` | 每个 id 的 stability / permission / since 总表，构建时由 `apply` 写回 catalog；漏列或重复列都会使测试失败 |
| `invariants.rs` | `common_invariants_markdown` 与 `mcp_invariants_markdown`，拼成 `agentero://agent-invariants` |
| `events.rs` | `public_events()`：插件可见的 5 个 lifecycle 事件（`vault:opened`、`paper:imported`、`paper:assets-ready`、`paper:renamed`、`paper:opened`）及字段。只做描述，不发送也不订阅 |

`OpSpec` 字段：`id`（如 `paper.list`）、`cli?`（以 `agentero` 开头的完整命令）、`mcpTool?`（如 `paper_list`）、`summary`、`sideEffects`（`none` / `read` / `write` / `destructive`）、`stability`、`permission`、`since`、`surfaces`（`cli` / `mcp`）、`supportsDryRun`、`requiresConfirmation`、`input` / `output`（JSON 形状示意）、`errors`、`examples`。`ops::get` 同时接受 id、MCP 工具名和 CLI 命令；查不到时 `suggest` 按子串返回最多 8 个候选。

- `stability`：`internal` / `experimental` / `stable`，只有 stable 是公开契约。
- `permission`：wire 值为 `vault:read`、`vault:notes:write`（只限 `NOTES.md`）、`catalog:write`、`vault:write`（`file.write`、`paper.move`）；不公开的操作为 `unspecified`。
- `since`：契约代次，由 stability 推出：internal 为 `"0"`，experimental / stable 为 `"1"`。

stable 集合由测试 `stable_set_is_the_v0_allowlist` 锁定：

- `vault:read`：`vault.list`、`vault.search`、`paper.list`、`paper.get`、`paper.paths`、`paper.notes.get`、`paper.tag.list`、`file.list`、`file.read`、`layout.list`、`layout.get`、`page.read`
- `catalog:write`：`paper.set_meta`、`paper.set_read`、`paper.tag.add`、`paper.tag.rm`、`paper.tag.set`
- `vault:notes:write`：`paper.notes.write`
- `vault:write`：`file.write`、`paper.move`

experimental 只有 `paper.notes.fetch`。删除、导入、`mark.*`、`ui.*`、`file.move` 都是 internal；`table.*` 虽标了权限，也仍是 internal。

消费方：

- **CLI `agentero describe`**：不带参数时列出 `OpSummary`，其中不含 stability / permission / since；`describe <id>` 返回完整 `OpSpec`。`cli/src/main.rs` 的测试 `stable_ops_cli_paths_match_registered_commands` 检查每个 stable op 的 `cli` 路径都已注册到 clap。
- **MCP**：工具实现不读 catalog；`agentero://agent-invariants` 取自 `invariants.rs`。`crates/agentero-mcp/src/tools.rs` 的测试 `stable_ops_mcp_tools_match_registered_names` 保证 stable 且标了 MCP surface 的 op，其 `mcpTool` 一定是已注册的工具名。
- **插件 data API**：`src-tauri/src/integration/plugins/broker.rs` 的 `authorize` 先调用 `ops::get`，非 stable 返回 `plugin_operation_denied`；再拿 `permission` 的 wire 值和插件已授予的权限比对，缺少则返回 `plugin_permission_denied`。通过后才进入 broker 自己的闭集分派；非 `vault:read` 操作成功后发 `plugins:data-changed`。权限表见 [plugins.md](plugins.md)。`paper.set_meta` 虽是 stable / `catalog:write`，broker 目前没有对应分支，插件调用会得到 `plugin_operation_denied`。

## 代码

`crates/agentero-mcp/`：`McpController` + Streamable HTTP（`rmcp`）+ tools/resource。论文工具直接调 `agentero-core` 的 catalog、import、vault、`pdf::layout_index`；全文搜索在 `agentero-core` 的 `features::markdown::search`；`file_*` 复用 Vault 路径检查与原子写，支持 UTF-8 文本和 Base64 二进制写入；读取仍限文本。桌面侧 `src-tauri/src/integration/mcp/` 只留 Tauri 命令、状态事件、ChatGPT 隧道，以及导入后续任务、双链索引、删除取消任务、`mcpExposePaperText` 这些宿主钩子。CLI 入口是 `agentero mcp serve`。

## 安全

- 仅 `127.0.0.1`；默认关
- `ref` / `parent` / `file_*` 的 `path` 消毒，解析后的真实路径必须留在 Vault 内
- `vault` 只接受当前打开或前端同步过的本地 Vault 绝对路径；远程 handle、相对路径和任意目录都被拒绝
- 不暴露 PDF 二进制、不读 `.agentero` 与 XDG API key
