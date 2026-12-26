# CLI（`agentero`）

Headless Vault / Catalog / Wiki 接口；**不含** BYOA / paper-reader。

## 位置

- 目录：`cli/`（crate `agentero-cli`）
  - 开发构建中，`target/debug/agentero` 是桌面程序（Windows 带 `.exe`），终端命令使用同目录的 `agentero-cli`。桌面程序收到帮助或版本参数会立即返回，收到 `ui` 子命令会提示使用 CLI。
- path 依赖 `agentero-core` 与 `agentero-mcp`（**不**依赖 `agentero_lib`，依赖树无 tauri/wry/tao）：`features::{vault,catalog,import,wiki,zotero,feeds,translate,doctor,trash,pdf_locate,open_request,sync}` + 顶层 `{error,fs}`。`agentero mcp serve` 与桌面端共用 `agentero-mcp` 的工具面
- 同版本 CLI 安装（不随桌面安装包打入，减小体积 [#285](https://github.com/poco-ai/Agentero/issues/285)；open/deep-link 仍见 [#165](https://github.com/poco-ai/Agentero/issues/165) / [#166](https://github.com/poco-ai/Agentero/issues/166)）
  - 设置 → 关于：**安装 CLI** 从 GitHub Release 下载与 App **同版本** 的 `agentero-cli-{ver}-{triple}` 归档，校验 `.sha256` 后写入用户目录并创建 PATH shim。归档里的 PDFium 共享库解到可执行文件同级；归档没有该成员时从 App bundle 拷贝。没有这份库时 `paper parse` 无法从 PDF 生成 `PAPER.md`。POSIX 写 `~/.local/bin/agentero` 软链（不静默改 shell rc）；Windows 写 `agentero-cli.cmd` 并**自动把安装目录加入用户 PATH**（`HKCU\Environment`，广播 `WM_SETTINGCHANGE`，无需重启，新开终端即可用 `agentero-cli`）。下载 404 的错误文案会带上完整资产 URL（含宿主 triple），架构/版本不匹配时自解释；`CliInstallStatus.commandName` 供前端按平台展示验证命令
  - 独立 CLI 归档仍随每次 Release 发布，供无桌面的 headless 机器使用；macOS 亦可通过 Homebrew tap `poco-ai/agentero` 安装 headless CLI
  - **启动自动安装与同步**：main window 启动时，CLI 尚未安装或版本 / shim 已过期（`!shimCurrent`，见 `syncCliWithApp`），自动复用上述同版本下载、校验与 shim 安装流程。应用内更新只替换 GUI 包，CLI 由更新重启后的新进程按编译期 App 版本同步。Release 的桌面包与 CLI 归档独立上传，首次请求暂未命中或网络短暂失败时会在 15 秒、60 秒后重试。设置 → 关于的「卸载 CLI」会写入配置目录的 `cli.removed`，后续启动不再安装；手动安装成功后清除标记。下载期间卸载会在创建 shim 前再次检查，并删掉这次刚下完的归档，避免卸载被下载写回。成功静默，最终失败 `notifyError` Toast；dev 环境跳过，不覆盖非 Agentero 管理的同名文件，遇到这种文件时启动不再重复报错。

## 命令组

| 组 | 用途 |
|---|---|
| `open` | 在桌面 App 打开本地目录为 Vault（`agentero open <PATH>`；简写 `agentero <PATH>`） |
| `vault` | create / list 等 |
| `sync` | 云同步（S3/R2、WebDAV、Git）：configure / status / test / now / disconnect，与桌面端共用引擎（见下） |
| `mcp serve` | 前台 Streamable HTTP MCP（loopback）。与桌面端共用工具面，不启动 GUI。见 [mcp.md](mcp.md) |
| `describe` | Agent 自省：策展型 op 目录与单 op 的 input/output/errors/examples（机器契约真源） |
| `paper` | `list` / `get` / `paths` / `set-read` / `set-meta` / `download` / `parse` / `add` / `move` / `delete` / `open`、`tag list\|set\|add\|rm`、`notes fetch` |
| `import` | 标识符 / BibTeX / 本地 PDF 入库；`import pdf --layout` 可在入库后顺带跑版面分析 |
| `discover` | 查询式发现：按关键词/分类/提交日期窗口抓 arXiv 候选，确定性词法排序（headless、无 embedding key） |
| `feed` | 广场订阅源（RSS / Atom / JSON Feed）：`list` / `add` / `remove` / `refresh` / `items` / `read`；与桌面端共用 `$XDG_DATA_HOME/agentero/feeds.sqlite`，无 Vault 概念 |
| `export` | `export bib`：经 Translator 导出整个 catalog；`--format bibtex\|biblatex\|ris\|csljson…`（默认 `bibtex`），`-o/--out <FILE>`（默认 `-` 即 stdout） |
| `doctor` | Vault 结构与 Catalog 诊断；含 wikilink 检查与 aliases / 视觉批注 / catalog 去重修复 |
| `layout` | 侧栏同构版面索引：`list` / `get` / `analyze`（figure / table / algorithm / formula / section / paragraph）；`analyze` 用远程 Provider 生成 sidecar |
| `mark` | 阅读标注：`list` / `get` / `add`（`--quote` 文字锚点或 `--region` 区域锚点）/ `update` / `delete` |
| `ui` | 桌面工作区操作 `open` / `close` / `window` / `split`，以及运行中窗口的 `actions` / `shortcut` / `command` / `click` / `fill` / `key` / `wait` / `slide` / `screenshot` |
| `logs` | 读取桌面 App 日志：`path` / `tail`（`--since <actionId>`、`--level`、`--grep`） |
| `settings` | 读取和修改应用、Agent、插件、Vault Doctor 与 CLI 配置 |
| `translate` | 免费机器翻译纯文本（无需 API Key，不读桌面 settings） |
| `table` | 科研表格行操作：`query` / `upsert` / `update-cells`（与桌面网格共用 `*.table.json`） |

稳定 `--json` 输出，供脚本与外部 Agent 组合。JSON 默认 **compact 单行**（省 token），`--pretty` 恢复缩进美化（[#367](https://github.com/poco-ai/Agentero/issues/367)）。

### 输出信封、错误码与退出码

`--json` 下成功与失败都写 stdout，结构固定（`cli/src/output.rs`、`cli/src/error.rs`）：

```json
{"ok":true,"data":<命令结果>}
{"ok":false,"error":{"code":"paper_not_found","message":"…","details":{…}}}
```

| 退出码 | 含义 | 典型 `error.code` |
|---|---|---|
| 0 | 成功 | — |
| 1 | 业务失败 | `paper_not_found`、`paper_ambiguous`（`details.candidates` 给出可重试的 Vault 相对路径）、`import_failed`、`export_failed`、`asset_missing`、`mark_locate_failed`、`catalog_busy`、`io`、`json`、`message` |
| 2 | 用法错误 | `usage`（未知字段、缺参数等由命令自身校验的情况） |
| 3 | Vault 不可用 | `vault_not_found` |
| 4 | 需要确认 | `needs_confirmation`：破坏性操作在 `--json` 下不提示，未带 `-y` 即返回此码 |

注意：

- clap 层的参数解析错误（未知子命令、未知 flag）在 `--json` 下也**不**包信封，直接由 clap 把带样式的用法文本写到 stderr，退出码 2。脚本应先看退出码，再解析 stdout。
- 通用错误保留 Core 的结构化错误码。SQLite busy/locked 返回 `catalog_busy`，其余 SQLite 错误返回 `sqlite`；`feed` 保持底层 `sqlite` 语义。不存在的回收站条目返回 `trash_item_not_found`，缺失的科研表格返回 `not_found`。命令输入中的无效 JSON 返回 `usage`，磁盘上的设置 JSON 损坏仍返回 `settings_invalid_json`。
- 文本模式下 `export bib` 输出到 stdout 时，stdout 只有导出内容，`exported N entries as … → -` 摘要写到 stderr（`-q` 不输出），`> lib.bib` 可以直接得到合法文件。

### 应用设置（`settings`）

`agentero settings` 默认操作与桌面端共用的 `$XDG_CONFIG_HOME/agentero/settings.json`，通过
JSON Pointer 访问嵌套配置。也可以使用 `--scope` 选择其他配置文件：

| Scope | 文件 | 备注 |
|---|---|---|
| `settings` | `settings.json` | 应用设置，读取时补充已知默认值 |
| `agents` | `agents.json` | Agent 注册、命令、参数、环境变量及默认 Agent |
| `plugins` | `plugins.json` | 已安装插件及按 Vault 保存的授权和参数 |
| `doctor` | `<vault>/.agentero/doctor.json` | 需指定 `--vault` 或使用默认 Vault |
| `cli` | `config.toml` | CLI 默认 Vault、Translator URL、已知 Vault；按 JSON 值输入，落盘为 TOML |

云同步使用已有的 `agentero sync configure`，不通过 `settings` 修改。各 scope 是独立文件；
`replace` 和 `reset` 会替换或清空所选文件内容，请先检查 scope 与备份。

```bash
# 当前共享文件、是否存在、内容 revision
agentero settings path --json

# 读取完整设置或单个字段（输出默认掩码密钥）
agentero settings get --json
agentero settings get /theme --json
agentero settings get translate.provider --json

# 全文 PDF 翻译是否包含图片 / 图表内的文字（默认 false）
agentero settings get translate.translateFigureText --json
agentero settings set translate.translateFigureText true --json

# 标量、对象、数组使用同一入口
agentero settings set /theme dark --json
agentero settings set /connectorPort 23200 --json
agentero settings set /plazaHiddenSources '["cool-papers"]' --json

# 深度合并多个字段；数组整体替换，对象逐层合并
agentero settings patch --data '{
  "networkProxyEnabled": true,
  "pdfAsk": {"agentId": "codex", "modelId": "gpt-6.2-sol"}
}' --json

# 删除覆盖值，下一次 Host 读取时恢复该字段的默认行为
agentero settings unset /theme --json

# 键路径发现
agentero settings keys --json
agentero settings keys /translate --json

# Agent 的命令、参数和环境变量；先通过 keys/get 查找实际数组下标
agentero settings --scope agents get /agents --json
agentero settings --scope agents set /agents/0/args '["--help"]' --parse-json

# 各 Agent 记住的模型、推理强度和协作模式
agentero settings set /frontendPreferences/agentModels/codex gpt-6.2-sol
agentero settings set /frontendPreferences/agentReasoning/codex high
agentero settings set /frontendPreferences/agentCollaboration/codex plan

# Windows 路径先换为正斜杠，JSON Pointer 内的 / 写为 ~1
agentero settings set '/frontendPreferences/texProjects/projects/C:~1vault~1thesis~1main.tex/autoBuild' never
agentero settings set /frontendPreferences/pdfPaperTone sepia

# 查看插件与指定 Vault 的 Doctor 配置
agentero settings --scope plugins get --json
agentero --vault /path/to/vault settings --scope doctor get --json

# CLI 自身配置和默认 Vault
agentero settings --scope cli set /translator_base_url http://localhost:1969
agentero vault use /path/to/vault
agentero vault forget /path/to/vault  # 仅从 CLI 清单移除，不删除 Vault
```

| 子命令 | 行为 |
|---|---|
| `path` | 输出共享 `settings.json` 绝对路径与内容 revision |
| `get [POINTER]` | 读取根或子树；默认把已识别密钥和 Cookie 替换为同长度 `*` |
| `set POINTER [VALUE]` | 设置一个字段；自动创建缺失父对象，并支持 `--file` / `--stdin` |
| `unset POINTER` | 删除一个字段，不对根生效 |
| `patch --data/--file/--stdin` | 对当前设置做递归对象合并 |
| `replace --yes ...` | 原子替换整个 `settings.json` |
| `reset --yes` | 写成 `{}`，恢复 Agentero 默认值 |
| `keys [POINTER]` | 输出叶子 JSON Pointer；`settings` scope 包含应用已知默认字段 |

路径以 `/` 开头时按 JSON Pointer 解析，否则按点路径解析。例如
`/translate/providerConfigs/deepl/apiKey` 与
`translate.providerConfigs.deepl.apiKey` 等价。包含点号的 key 应使用 JSON Pointer，
`~0` / `~1` 转义遵循 RFC 6901。

值按以下规则解析：

- 合法 JSON 标量、数组和对象按 JSON 写入。`dark` 这类裸文本回退为字符串。
- `--string` 强制保存完整输入为字符串，`--parse-json` 强制 JSON 语法，`--trim` 去除首尾空白。
- 密钥和 Cookie 应通过 `--stdin` 或 `--file` 输入，避免进入 shell history。
- `get` 按键名识别并脱敏常见密钥、Token、Cookie、密码、Agent 环境变量与命令参数；插件或自定义字段可能使用无法识别的名称，输出前仍应检查。
- 配置类型校验失败时只报告错误类别，不回显被拒绝的值，以免凭据出现在错误输出或日志中。
- `--reveal-secrets` 输出明文，请只在受控环境使用。

```bash
# 从 stdin 设置凭据，不在 argv 中出现
printf '%s' "$DEEPL_API_KEY" |
  agentero settings set /translate/providerConfigs/deepl/apiKey \
    --stdin --string --json
```

每次读取返回内容 SHA-256 `revision`。写操作可传
`--expected-revision <REVISION>` 做乐观并发控制，文件已被其他 CLI 或桌面端修改时返回
`settings_revision_conflict`，不会覆盖新值。

CLI 和桌面 Host 都通过同一 `settings.json.lock` 获取跨进程写锁，并使用同目录原子替换。
运行中的桌面端约每 400ms 检查文件 revision。CLI 写入成功后，Host 会重新反序列化、执行
`AppSettings` 归一化、刷新网络代理与领域订阅，并广播 `settings:changed`，无需重启 App。
核心不变量见 [settings.md](settings.md#cli-与运行中-host)。

`settings`、`agents` 和 `doctor` 在写入前按其共享的 Rust 类型校验；Agent scope 还会拒绝
当前桌面版本无法保留的未知非空字段。插件 scope 校验文档
顶层版本和结构，插件启用时仍由桌面 Host 校验 manifest、权限和参数。应用运行时，Agent 与插件
文件的变化也会触发相应的现有事件；已运行的 Agent 会话不因注册表修改而自动重启。
插件配置改变后，前端当前会重新加载该 Vault 中的已安装插件，正在执行的插件任务可能中断。
CLI 的 TOML 修改会重新格式化文件。`settings get` 显示反序列化默认值和磁盘字段的合并，
最终生效值还可能经过 Host 归一化；部分设置如遥测开关需下次启动才能生效。

`frontendPreferences` 供 CLI 设置过去仅在桌面 WebView 保存的持久偏好。已覆盖的键：

| 键 | 内容 |
|---|---|
| `agentModels` / `agentReasoning` / `agentCollaboration` / `agentFavorites` | 按 Agent id 保存的模型、推理强度、协作模式和收藏 |
| `texProjects` / `texEngines` | 按 TeX 根文件保存的构建参数、根文件选择和引擎 |
| `writingGithub` / `writingSync` | 按 Vault、项目保存的 GitHub 地址、分支和同步方式 |
| `zoteroImport` / `zoteroSync` | Zotero 导入和同步对话框记住的参数 |
| `arxivCategories` | arXiv 推荐分类 |
| `textEditorFontSize` / `pdfPaperTone` / `pdfMarkup` / `pdfCardWidths` / `texReviewWidth` | 编辑器、PDF 与写作界面记住的显示偏好 |

第一次启动新版桌面端时，旧 WebView 的这些偏好只填充共享设置中缺失的键，保留已由
CLI 写入的值；原 WebView 存储保留为本地镜像。正在运行时，TeX 配置、文字编辑器字号和
PDF 纸张色调会刷新；其他记忆参数在对应界面下次读取时生效。Agent 偏好用于后续会话或
模型选择，不会强制更改正在运行的 Agent 会话。修改 TeX 项目前，先用 `get` 查看项目根
路径和现有配置；路径区分规则与桌面端一致。

**覆盖范围**：当前命令覆盖上述持久配置，以及 `sync configure` 等已有领域命令；临时表单
输入、工作区布局与各窗口的即时状态尚未全部迁移，因此不能声称 CLI 已覆盖应用中每个输入。
它不读取 ChatGPT 的登录数据或网页会话。

### Agent 自省（`describe`）

Agent 不应背 flag 表；以 curated ops 目录为准（`agentero-core::ops`，与 MCP tool 名对齐）：

```bash
agentero describe --json
agentero describe paper.list --json
agentero describe paper_list --json   # MCP tool 名亦可
```

未知 id 返回 `usage`，并尽量提示相近 op。Skill `agentero-cli`（v16+）按**任务分支**写协议（已知 path 的问答直接读文件；探索才 `paper list`；`describe` 仅在 flag 未知时用；`set-read` 只在 paper-reader / 显式标已读后），细节仍以本命令为准。

`paper list --json` 默认每行只含 `id/path/title`；用 `--fields year,date,tags,abstract,…`（逗号分隔、可重复）按需加字段，或 `--full` 输出完整 `PaperRecord`。未知字段报 `usage` 错误并列出合法字段。text 表格不受 `--fields` 影响，其 DATE 列显示 `date`（缺失时回退 `year`）。

`paper get` / 其它接受 paper ref 的命令：优先 vault-relative **path**。bare **id** 在多 shelf 同 id 时返回 `paper_ambiguous`（`details.candidates` 为可选 path），message 会提示用 path 重试。

### 版面索引与区域批注（已实现）

侧栏 Figures 同源列表落在 `{paper}/source/layout-index.json`（raw 仍为 `source/layout.json`）。这两份 sidecar 可由桌面版面分析在 merge 后写入，也可由 headless CLI 的 `layout analyze` 用远程 Provider 直接生成（[运行版面分析](#运行版面分析layout-analyze)）；两边同 schema，可互相读取。

```bash
# 列出图 / 表 / 算法 / 公式 / 章节标题（--kind 可重复，OR）
agentero layout list papers/demo --json
agentero layout list papers/demo --kind figure --kind formula --json
# section 从 source/layout.json 的 header 区域实时合并，不写入 layout-index.json
agentero layout list papers/demo --kind section --json
agentero layout list papers/demo --kind paragraph --json
agentero layout get papers/demo '#2.1#p3' --json
agentero layout get  papers/demo figure-3 --json

# 按区域钉批注（bbox 归一，页面尺寸由 PDF 引擎测量）
agentero mark add papers/demo --region figure-3 --comment "核心图" --json
agentero mark add papers/demo --region formula-p3-… --question "推导？" --json
agentero mark list papers/demo --json
agentero mark delete papers/demo <id> -y --json
```

用 `agentero mark list papers/demo --kind visual --json` 筛选视觉批注。`mark list` 和 `mark get` 返回 `quote` 字段。视觉批注包含多个元素时，使用第一个带引用文字的元素。MCP 的 `annotation_list` 和 `annotation_get` 在已授权的 Vault 中读取相同的批注。

Mark id 是 nanoid，字母表含 `-`，约 1/64 的 id 以 `-` 开头。`mark get` / `mark update` / `mark delete` 的 id 位置参数按 `allow_hyphen_values` 接收，无需 `--` 分隔。

| `--kind`（layout list） | 含义 |
|---|---|
| `figure` | 侧栏插图分区（image + chart） |
| `image` / `chart` / `table` / `algorithm` / `formula` | 精确 kind |
| `section` | 从 `source/layout.json` 枚举章节标题；有明确编号且唯一的章节提供 `anchor` |
| `paragraph` | 编号章节直接所属的正文块，返回 `anchor`、`sectionAnchor`、`paragraphIndex`、`text`、页码与 bbox |

章节与段落查询只需 `source/layout.json`，其他查询仍需 `layout-index.json`。缺少对应文件时返回 `layout_raw_missing` / `layout_index_missing`，提示先运行版面分析——桌面 App 或下面的 `agentero layout analyze` 都能生成。

`anchor` 可原样追加到 PDF 路径，例如 `papers/demo/demo.pdf#2.1#p3`。编号先按页码排序；检测到双栏正文的水平间隙且两侧正文在垂直方向重叠时，按通栏块分带，每带先左栏再右栏、栏内从上到下，修正远端解析结果可能存在的 `readingOrder` 左右交错。无双栏证据时保留 `readingOrder`（缺失时用坐标及 id 排序），在置信度筛选前按所属章节计数；子章节独立计数。未编号标题终止上一章节的归属，标题前正文不推测章节。重复编号章节及其段落不提供可用 `anchor`；直接查询歧义锚点返回 `citation_anchor_ambiguous`，不存在返回 `citation_anchor_not_found`。同一解析结果重开保持编号；首版不重建跨页自然段，也不恢复 PDF 替换后的旧锚点。

### 运行版面分析（layout analyze）

无 GUI 的 Vault 可以自己生成版面 sidecar：CLI 读取桌面同一份 `~/.config/agentero/settings.json`，用远程 Provider（Paddle PP-StructureV3 / MinerU）分析论文根目录的 `{paper}/{id}.pdf`，写出与桌面同 schema 的 `source/layout.json` + `source/layout-index.json`。本地 ONNX（PP-DocLayoutV3）跑在 WebView / EmbedPDF 里，仍然只能在桌面 App 使用；`layout.backend` 为 `local` 时请用 `--provider` 显式指定远程引擎。

```bash
# 有完整缓存则跳过；否则分析整篇
agentero layout analyze papers/demo --json

# 指定远程 Provider（覆盖 settings 的 layout.backend）
agentero layout analyze papers/demo --provider mineru --json

# 忽略完整缓存，重新分析
agentero layout analyze papers/demo --force --json

# 只保留第 1–10 页的区域（Provider 仍处理整份 PDF；sidecar 标记为不完整）
agentero layout analyze papers/demo --force --pages 1-10 --json

# 临时覆盖 token / 自建 MinerU 端点（不落盘、不回显）
agentero layout analyze papers/demo --provider mineru \
  --api-key "$MINERU_TOKEN" --base-url http://10.0.0.5:8080 --self-hosted --json
```

| 参数 | 说明 |
|---|---|
| `<ref>` | 论文路径或 id，与 `layout list` / `layout get` 同一解析规则（path 优先） |
| `--provider paddle\|mineru` | 覆盖 `settings.json` 的 `layout.backend`；`local` 后端不能 headless 运行 |
| `--force` | 已有完整缓存也重新分析 |
| `--pages <RANGE>` | 1-based，支持 `1-10`、`3`、`1-4,7`；必须升序且不重叠 |
| `--api-key <KEY>` | 临时覆盖 Provider token；默认读 settings 中已存密钥，不回显。headless 机器优先用环境变量 `AGENTERO_LAYOUT_API_KEY`（不进 shell history / argv） |
| `--base-url <URL>` | 覆盖端点（MinerU 自建 / 中转站） |
| `--self-hosted` | 把 `--base-url` 当作**自建 MinerU** 部署（仅 MinerU；覆盖 settings 里的 `selfHosted` 开关） |

- **缓存策略**：与桌面 `layoutSidecarBlocksAnalysis` 同源——`source/layout.json` 的 completeness 完整（`processedPages` 覆盖全部页且文字层完整）时直接复用，不调 Provider；`--force` 强制重跑。缺 completeness 的旧 sidecar 视为未知，会重新分析。
- **`--pages` 语义**：远程 API 不支持只传几页，Provider 始终处理整份 PDF；CLI 只在写盘时保留列出的页，并把 sidecar 故意标记为**不完整**，桌面端打开论文时会再补分析其余页。页码 1-based 且升序、不重叠；空段、0、倒序、乱序都返回 `usage`。它只在真正跑分析时生效——完整缓存命中时请配合 `--force`。
- **Provider 配置来源**：桌面 设置 →「版面解析」写入的 `layout.backend` 与 `layout.providerConfigs.<paddle|mineru>`（`apiKey` / `baseUrl` / 语言 / 自建开关）。headless 机器可以没有桌面 App，只要把同样的值写进共享 `settings.json`。CLI 只读、不写，日志与输出都不含密钥。自建 MinerU 除了 `--base-url` 还要 `--self-hosted`（或在 settings 里打开该 provider 的「自建部署」开关），否则按官方云 API / 中转站方言请求。
- **`--json`**：`provider` / `sidecarMode` / `fromCache` / `regionCount` / `indexCount` / `pageCount` / `analyzedPages`（0-based）/ `elapsedMs` / `sidecarPath` / `indexPath`。text 模式打印一行摘要（`analyzed …` 或 `cached …`）加一行 sidecar / index 路径。
- **错误**：论文根目录没有 `{id}.pdf`（`layout_pdf_missing`）、Provider 未配置或 `layout.backend=local`（`layout_provider_local`）、未知 Provider、页数超出 PDF、请求失败都返回可读错误并带稳定 `error.code`。`import pdf --layout` 里的分析失败不算入库失败。

`import pdf --layout` 在成功入库后，对每篇有本地 PDF 的论文跑同一段分析并复用同一份 settings；单篇失败只追加一行 warning，Provider 未配置时只输出一条提示。`--json` 的 `layout` 数组按论文给出 `{path, ok, provider?, fromCache?, regionCount?, indexCount?, pageCount?, elapsedMs?, error?}`，Provider 未配置时另有 `layoutError`。

### 文字高亮 / 批注 / 翻译（已实现）

`--quote` 走 PDF 文字引擎（PDFium，与阅读器 ⌘F 同源）定位，两趟匹配：

1. **严格**：折叠空白、默认忽略大小写，并把印刷体变体折回 ASCII（`’`→`'`、各类破折号→`-`、`ﬁ`/`ﬂ` 连字展开）——Agent 的 quote 抄自 TeX/`PAPER.md`，与排版后的字符不同。
2. **宽松回退**（严格零命中才跑）：再丢掉连字符、空格，以及 PDFium 解码失败的字符（`U+FFFE` 等 noncharacter）。跨行连字符（`token-to-` 换行 `token`）和坏 ToUnicode 字体靠这趟救回。

命中后由 `FPDFText_CountRects` 取每个可视行一个框，经 `bounds_to_viewport` 翻到左上原点再归一。
CLI **不手算坐标**，也不接受外部传入坐标。跨页的句子仍搜不到（逐页搜索）。

```bash
# 高亮；加 --comment 即批注（等价于桌面划词后写评论）
agentero mark add papers/demo --kind highlight --quote "we propose a novel …" \
  --page 3 --comment "核心贡献" --mark-color yellow --json

# 同句多处命中：--page 过滤、--match-index 选第几处、--all 全标
agentero mark add papers/demo --kind highlight --quote "attention" --all --json

# 钉翻译（免费 MT）/ 提问壳
agentero mark add papers/demo --kind translate --quote "…" --to zh-CN --json
agentero mark add papers/demo --kind ask --quote "…" --question "为什么？" --json

# 改评论 / 改颜色
agentero mark update papers/demo <id> --comment "改过的批注" --mark-color green --json

# 纯文本翻译，不落 mark
agentero translate "Hello world" --to zh-CN --json
```

| 落盘 | 内容 |
|---|---|
| `{paper}/marks/annotations.json` | 高亮 / 下划线与批注（EmbedPDF annotation 传输格式，页面点坐标；annotation `type` 区分形状，CLI 追加时按 id 去重 + 原子写） |
| `{paper}/marks/<id>.json` | ask / translate（归一 0–1 rects，与桌面划词同一 schema） |

零命中返回 `mark_locate_failed`（业务错误，退出码 1）且**不落盘**——让 Agent 换更独特的
句子重试，而不是写一条没有位置的垃圾 mark。论文无本地 PDF 时返回 `paper_pdf_missing`。

定位跑在与 `PAPER.md` 解析同一套隔离 worker 子进程里（`--agentero-internal-pdf-locate-worker`，
30s 硬超时），PDFium 卡死不会拖住 CLI。翻译只用免费引擎（`translate_text` 的 FREE_PROVIDERS，
zh 目标走并行竞速）；商业 BYOK Key 只在桌面 settings 里，CLI 拿不到也不去读。
内置 provider `agentero` **刻意不在** FREE_PROVIDERS 里，所以 `--provider agentero` 会被拒：
`--provider` 就是拿这个清单门控的，随后又以 `api_key: None` 调用，加进去等于让 CLI 接受一个
它无法认证的 provider。内置凭证只编在桌面 Host 二进制里（见 [builtin-provider.md](builtin-provider.md)）。

阅读器侧：打开论文时导入 `annotations.json`，并监听该文件的**外部**变更增量导入，
所以论文开着时跑 CLI 也能在 1~2 秒内看到黄底（见 [frontend/pdf.md](../frontend/pdf.md)）。

```bash
# CLI 只依赖 agentero-core（tauri 无关），headless 构建不走 tauri-build。
# 桌面安装包不内置 CLI（`externalBin` 只有插件 worker，不含 agentero-cli；安装目录不会出现占位 agentero-cli.exe）；
# 开发机可选跑下面命令把真二进制放进 src-tauri/binaries，让 设置 → 安装 CLI 走本地路径：
pnpm cli:bundle
cargo build -p agentero-cli
cargo run -p agentero-cli -- vault list --json
cargo run -p agentero-cli -- doctor wiki papers/demo/NOTES.md --json
cargo run -p agentero-cli -- doctor --json
cargo run -p agentero-cli -- layout list papers/demo --json
cargo test -p agentero-cli
```

### Vault 列表

`agentero vault create <PATH>` 会把 Vault 绝对路径记录到共享配置目录中的 `agentero/config.toml` 的 `known_vaults` 数组中（去重追加）。路径统一经 core `paths` 解析：优先 `$XDG_CONFIG_HOME`，Unix 默认 `~/.config`，Windows 默认 `%APPDATA%`。`agentero vault list` 可列出这些已知 Vault，并标出当前 `default_vault`：

```bash
agentero vault list
agentero vault list --json
```

该配置与 GUI 设置隔离，可直接编辑 `config.toml`：

```toml
default_vault = "/Users/philfan/l/paper"
known_vaults = ["/Users/philfan/l/paper", "/Users/philfan/l/video-acc"]
```

新位置没有配置时，CLI 会校验并原样复制旧 `~/.config/agentero/config.toml`，保留旧文件；新位置已有文件时始终优先它，迁移不覆盖并发创建的文件。旧 `vaults.md` 列表合并去重并成功原子写入后才删除来源。配置解析或写入失败会返回错误，旧文件保留；保存也保留不认识的 TOML 字段，避免新版配置被旧版 CLI 丢弃。

普通保存复用 core 原子写，使用唯一同目录 `.tmp`、Unix `0600`，替换前同步文件内容；旧位置迁移使用 `tempfile::persist_noclobber` 保证不覆盖已有新配置。原子替换失败不会退化为截断写。

## 科研表格（`table`）

`version` 仍是 `1`。`table query|upsert|update-cells` 与桌面网格共用 `src/lib/research-table/model.ts` 的文件模式，直接改 Vault 里的 `*.table.json`。没有 SQLite 索引，也没有全表搜索。查询按文件中的存储顺序返回，单元格用字段名而不是字段 ID。

```bash
agentero table query data/run.table.json --json
agentero table query data/run.table.json --field 容量 --equals 2.5 --json
agentero table update-cells data/run.table.json --expected-revision 3 \
  --data '{"cells":[{"registryId":"ID-0001","field":"容量","value":2.5}]}' --json
agentero table upsert data/run.table.json --expected-revision 4 --idempotency-key batch-1 \
  --data '{"rows":[{"values":{"样品":"A"}}]}' --json
```

变更正文来自 `--data`，或者在非 TTY 时从 stdin 读取。`expectedRevision` 必须与 `table query` 看到的 `revision` 一致，不一致返回 `revision_conflict`（`details.revision` 为当前修订号）且不写盘。省略 `registryId` 的 `upsert` 追加一行并签发下一个注册编号；已有编号只更新给出的字段。可选 `idempotencyKey`（1–80 个字符、不含空白）在成功写入后记入文件的 `appliedKeys`（最多保留 50 个）。同一个键再次出现时不写盘、不增加 `revision`，返回 `replayed: true`。`file_write` 不能覆盖或追加已有的 `*.table.json`。桌面端保存时如果磁盘内容既不是上次保存的快照、也不是即将写入的正文，已有的字节冲突检查会拒绝覆盖。

## 发现（discover）

`discover arxiv` 是**查询式、无 Vault** 的发现原语，对应「抓当天 arXiv + 关键词排序」：候选来自 arXiv Atom API（`export.arxiv.org/api/query`，按提交日期倒序），用**确定性词法打分**排序——标题命中权重 3、摘要命中权重 1，每个结果带 `matches` 说明命中了哪些词、贡献多少。不需要 embedding 端点或 API key。

```bash
# 关键词 + 分类 + 日期窗口
agentero discover arxiv -k agent -k "world model" -c cs.AI --since 2026-08-01 --until 2026-08-07 --json

# 只看某分类当天最新（无关键词时按提交日期新→旧）
agentero discover arxiv -c cs.LG --top 20 --max-candidates 200 --json

# 多关键词按 OR 合并（任一词命中即可，雷达式广召回；默认 AND 会收窄到须全词命中）
agentero discover arxiv -k dance -k choreography --match any --top 20 --json
```

| 参数 | 说明 |
|---|---|
| `-k/--keyword` | 主题词或短语，可重复；多词短语按整词匹配（`all:"…"`） |
| `--match` | 多关键词如何合并：`all`（AND，默认，须全词命中）或 `any`（OR，任一词命中；雷达式广召回） |
| `-c/--category` | arXiv 分类（如 `cs.AI`），可重复 |
| `--since` / `--until` | 提交日期窗口（`YYYY-MM-DD`，映射到 `submittedDate`） |
| `--top` | 短名单条数（默认 8） |
| `--max-candidates` | 排序前抓取的候选上限（默认 100，封顶 200） |
| `--out` | 把完整短名单 JSON 写到文件 |
| `--no-dedup` | 关闭「已入库去重」 |
| `--embed-base` / `--embed-model` | 给 OpenAI 兼容 embeddings Base URL + 模型 id，启用**可选**语义加权；key 读 `AGENTERO_EMBEDDING_API_KEY`（不走 argv） |
| `--semantic-weight` | 语义余弦加到词法分的权重（默认 1.0） |

- **至少给一个 `--keyword` 或 `--category`**，否则报 `usage`（只给日期会扫无界切片）。
- 打分默认纯词法、可复现、离线可跑；`matches` 里的 `field` / `count` / `weight` / `contribution` 就是「为什么推它」。
- **已入库去重**：解析到 vault 时，候选里 arXiv id 已在 catalog 的会被**排序前**剔除（`excluded` 计数）；命令仍保持 vault-free——解析不到 vault 就静默跳过去重，只有显式传了无效 `--vault` 才报错。`--no-dedup` 可关闭。
- **可选语义排序**：给了 `--embed-base` + `--embed-model` 后，把关键词的 embedding 与候选 embedding 的余弦按 `--semantic-weight` 加到词法分上（`matches` 里出现 `field: "semantic"` 一项）。端点失败**不报错**，降级为纯词法并在 `semanticError` / 文本末行提示。默认不启用，词法仍是基线。
- 输出是可直接消费的短名单（`_shortlist.json` 的收敛版）；Agent 拿到后自行判断题相关性，再走 `import id` 入库。
- 与桌面广场的 arXiv Daily **不同**：后者是「读我的库 → 今天该读什么」的库画像 embedding 排序，依赖 catalog 与 embedding 端点；本命令是 query-first、零依赖，供 headless / 管线使用。

## 订阅源（feed）

`feed *` 是桌面广场订阅源（RSS / Atom / JSON Feed）的 headless 面，与桌面端共用同一个库 `$XDG_DATA_HOME/agentero/feeds.sqlite`（schema 见 `agentero-core::features::paper::discovery::feeds`），**不依赖 Vault、不写 catalog**。给某个 URL 订阅即可；若该 URL 是 HTML 页面，会自动跟随页面里发现的 feed 链接（与桌面端行为一致）。

```bash
# 订阅（首抓一次），随后交给定时任务
agentero feed add https://huggingface.co/blog/feed.xml --json
agentero feed add https://example.com/ --title "Example blog" --json

# 定时拉取：只抓 15 分钟内没抓过的（ETag/Last-Modified 命中 304 时不重写条目）
agentero feed refresh --stale --json
# 单个源同样可以加 --stale：只在超过 15 分钟时才抓
agentero feed refresh --id <sub-id> --stale --json

# 消费：未读条目（脚本请始终加 --json）
agentero feed items --filter unread --limit 20 --json
# 只有带 DOI / paper_url 的条目
agentero feed items --filter paper --json

# 处理完标记已读，避免下轮重复消费
agentero feed read <item-id> --json
agentero feed read <item-id> --unread --json

# 管理
agentero feed list --json
agentero feed remove <sub-id> -y --json
```

- **定时拉取推荐做法**：cron / launchd 每 15–30 分钟跑 `agentero feed refresh --stale --json`，再用 `feed items --filter unread --json` 增量消费；`stale` 阈值（15 分钟）与桌面端自动刷新一致，`--stale` 也适用于 `--id <sub-id>`（只在该源超过 15 分钟时刷新）。单源失败只记到该源的 `lastError`，不中断整批（结果里 `failed` 计数 + `subscriptions[].lastError`）。
- `items` 默认剥掉 `contentHtml` / `bodyMarkdown`（重 HTML 省 token），`--full` 恢复；条目默认每源缓存最近 200 条。`--filter` 仅接受 `all` / `unread` / `paper` / `other`，`--limit` 限 `1..=200`，越界由参数解析直接拒绝。
- 错误码：`feed_duplicate`（URL 已订阅）、`feed_not_found`、`feed_empty`、`feed_parse_error`（feed 不是合法 RSS/Atom/JSON）、`feed_not_found_in_page`、`feed_http_error`（带状态码）、`feed_fetch_failed`、`feed_too_large`；`feed remove` 在非 TTY 且未传 `-y` 时返回 `needs_confirmation`。底层 IO / JSON / SQLite 错误分别以 `io` / `json` / `sqlite` 透传。
- 桌面端仍负责完整交互面（重命名、置顶、正文解析 `resolve body`、导入论文）；CLI 面只覆盖订阅与消费生命周期（见 [#962](https://github.com/poco-ai/Agentero/issues/962)）。

## 论文导入

`import id` 通过标识符（arXiv ID / DOI / URL / 标题等）解析元数据并创建论文单元，同时尝试下载 PDF / arXiv TeX 等资源。默认放到 `papers/` 下，可用 `--parent` 指定 vault 内的父目录：

```bash
# 默认 parent = papers
agentero import id 1706.03762 --json

# 放到指定分类目录（不存在时会自动创建）
agentero import id 1706.03762 --parent papers/nlp --json
```

`--parent` 是 **vault-relative** 的父目录，最终论文目录名由 resolver 根据论文 ID 决定，不是完全自定义路径。导入成功后会返回 `path`、`id`、`title` 以及 `pdf` / `tex` / `paperMd` 等资源旗标。

付费文献 PDF 兜底：CLI 启动时读取桌面同一份 `settings.json` 的机构代理三字段（`institutionProxyType` / `institutionProxyPrefix` / `institutionProxyCookie`）并注入进程级下载链，因此 `import id` 与 `paper download` 在 OA 链路全未命中时会按桌面配置的 EZProxy/WebVPN 网关重写请求（见 [settings.md](settings.md)）。未配置时保持直连、不带 Cookie。

CLI 没有单独的 Cookie 配置命令；在桌面设置页登录并读取 Cookie 后，CLI 自动复用。无桌面环境时可编辑共享配置文件的上述三字段。

### 导入本地 PDF

`import pdf` 将本地裸 PDF 文件导入 Vault。CLI 默认会同步执行元数据识别（LiteParse probe → Zotero recognizer → DOI/arXiv 权威解析），识别成功后直接以规范 ID（如 bare arXiv ID 或 DOI slug）命名论文目录 `{parent}/{canonical_id}/`，填充真实标题、作者、年份及摘要并写入 `catalog.sqlite` 与 `NOTES.md`。若未识别出权威标识符，则回退至文件名派生元数据。可使用 `--no-recognize` 跳过识别：

```bash
# 导入单篇本地 PDF（默认 parent = papers，自动识别元数据与规范命名）
agentero import pdf /path/to/paper.pdf --json

# 批量导入多篇本地 PDF 到指定分类目录
agentero import pdf paper1.pdf paper2.pdf --parent papers/nlp --json

# 跳过元数据识别，直接以文件名派生元数据入库
agentero import pdf paper.pdf --no-recognize --json

# 入库后顺带跑 headless 版面分析（每篇有本地 PDF 的论文；失败只 warning）
agentero import pdf paper1.pdf paper2.pdf --layout --json
```

支持一次传入多个文件路径；支持相对路径与绝对路径。

`--layout` 复用 `agentero layout analyze` 的同一段实现：Provider 与凭据来自共享 `settings.json`（见 [运行版面分析](#运行版面分析layout-analyze)），单个论文分析失败不会中断其它论文，也不会让入库返回失败。`--json` 结果里 `layout` 数组按论文给出分析结果；没有配置远程 Provider 时只输出一条 warning 并带 `layoutError`，不逐篇报错。

## 论文与 Tag

Tag 写入支持桌面端相同的 8 色后缀格式：

```bash
agentero paper tag add papers/demo "survey:blue"
agentero paper tag set papers/demo "nlp:green" "must-read:orange"
```

只有合法颜色后缀会被解析为颜色；例如 `owner:alice` 仍是普通 Tag 名称。

`@zotero:`（Connector）和 `@arxiv:`（arXiv 学科分类，如 `Computer Science - Machine Learning`）是内部标签，默认不参与论文列表筛选和 Tag 汇总；需要包含它们时传 `--all`：

```bash
agentero paper list --tag topic
agentero paper list --tag "@zotero:imported" --all
agentero paper tag list --all
```

`paper delete` 默认移入可恢复回收站（由桌面端管理恢复与清空）；明确传 `--files` 才会物理删除。

### 论文语义索引（`paper semantic`）

在 Windows x64 上，用固定版本的 llama.cpp CPU/Vulkan 运行时对 Vault 中已生成的 `PAPER.md` 做批量嵌入和检索。先走常规 PDF 入库及本地 `paper parse`。桌面本地版面分析可同时生成 PDF 区域，但向量索引只需正文。每次 CLI 调用在回环地址启动独立模型进程，退出释放进程。使用安装资源 `embedding-runtime` 或构建前置脚本生成的目录。

```bash
agentero --vault E:/qa/vault paper semantic status --json
agentero --vault E:/qa/vault paper semantic rebuild --prefix papers/qa --limit 10 --runtime-dir E:/qa/embedding-runtime --model E:/models/model.gguf --projector E:/models/mmproj.gguf --json
agentero --vault E:/qa/vault paper semantic query --runtime-dir E:/qa/embedding-runtime --model E:/models/model.gguf --projector E:/models/mmproj.gguf --top-k 10 "视觉表征学习" --json
```

`--projector` 仅在模型需要时提供。默认 CPU，`--gpu` 优先 Vulkan 而后回退 CPU。已核对的 EmbeddingGemma 2 Q8_0 和 Nomic Embed Text v1.5 Q4_K_M 使用各自的文档、查询提示，其它兼容 GGUF 使用通用文本。向量空间按运行时、模型、投影器、提示方式及维度区分。

`status` 统计已保存的论文和片段，涵盖各模型。重建按 Catalog 去重后处理指定路径前缀，每批最多 50 篇，返回 `indexed`、`reused`、`skipped`、`failed`、片段数、维度和 `nextOffset`。有 `hasMore` 时用该偏移继续，批次期间应保持入库范围稳定。全库查找结果按余弦分数排序，返回 `PAPER.md` 相对路径、1 起始行号和 0 起始片段序号。结果只来自当前向量空间、仍匹配当前 Catalog 与正文的片段。修改 PDF 后可先用 `paper parse --force` 刷新正文。重建支持 `--force`，按 Ctrl+C 后已提交的论文可复用。

### 更新论文元数据（`paper set-meta` / `paper update`）

`paper set-meta`（别名 `update`）用于更新 catalog 中的论文元数据，并同步落盘到该论文目录下的 `metadata.json`。支持修改出版物/期刊会议（`--publication`）、标题（`--title`）、发表日期（`--date`）、DOI（`--doi`）、arXiv ID（`--arxiv-id`）以及作者列表（`--authors`）：

```bash
# 修改论文所属会议/期刊
agentero paper set-meta papers/demo --publication "NeurIPS 2024" --json

# 同时更新出版物、发表日期与 DOI
agentero paper set-meta papers/demo --publication "NeurIPS 2024" --date 2024-12 --doi "10.1234/demo.2024" --json

# 修改标题与作者列表（逗号分隔）
agentero paper set-meta papers/demo --title "New Title" --authors "Alice, Bob, Carol" --json
```

- **持久化机制**：更新操作会实时写入 `catalog.sqlite` 并将 `meta_source` 标记为 `"manual"`，同时原子刷新论文目录下的 `metadata.json`。
- **失效标签清理**：修改 `publication` 时，底层会自动清理历史残留且已不再匹配的 `#easyscholar:` 级别标签。
- 至少需指定一个元数据参数；可通过 `agentero describe paper.set_meta --json` 查看完整契约。

同 Vault 论文移动与桌面、本地 Connector 共用 core 用例：更新文件夹、Catalog/页数路径与已解析的 Wiki 链接；Catalog 提交失败时补偿文件和链接。CLI 为本次操作构建 Wiki 索引，无本进程未保存编辑状态；不能替另一个桌面进程保护未保存内容。移动到当前父目录为成功 no-op。目标父目录不存在时会自动创建；目标已存在或路径逃出 `papers/` 时失败且不改 Catalog：

```bash
agentero paper move papers/inbox/demo papers/archive
# 目标父目录可尚未存在：
agentero paper move papers/inbox/demo papers/new-shelf
```

相对路径（`papers/x`、`./papers/x`）一律相对于解析出的 Vault 根目录（`--vault`、`AGENTERO_VAULT`、当前目录所在的 Vault 或默认 Vault），不按 shell 当前目录拼接。只有绝对路径会按路径识别所在 Vault；绝对路径以另一个 Vault 根目录开头时，自动识别为跨 Vault 迁移（源 Vault 的 Catalog 记录会被删除并插入到目标 Vault）：

```bash
agentero paper move /path/to/src-vault/papers/inbox/demo /path/to/dst-vault/papers/archive
```

- **文件身份**：论文 id 不随移动改变，目录名、`metadata.json`、PDF/TeX/`marks` 等资产整体迁移；跨 Vault 后目标 Vault 的 Catalog 行沿用同一 id（目标已有同 id 论文时直接失败）。
- **复制/移动语义**：跨 Vault 是移动而非复制。同设备先 `rename`；跨设备回退为复制后删除源目录，复制失败会清理本次创建的目标目录，源 Vault 保持不变，可修正原因后重试。源 Vault 的 `papers/` 下条目在成功后不再存在。
- **桌面同步**：运行中的桌面通过 watcher 与 Catalog 快照跟随。同 Vault 移动把打开中的论文 / NOTES tab、标注与树选中移到新路径；跨 Vault 迁移或外部删除会关闭该论文在源 Vault 的 tab。macOS 的 FSEvents 不保证配对旧/新路径，所以以 Catalog 的 paper id 对比为准，而不是等 rename 事件。桌面未保存的编辑不受保护（该论文目录已整体移走）。

把已有论文加到另一个文件夹或另一个 Vault，源目录保留。路径规则与 `paper move` 相同：

```bash
agentero paper add papers/inbox/demo papers/archive
agentero paper add /path/to/src-vault/papers/inbox/demo /path/to/dst-vault/papers/archive
```

- **同一 Vault**：在目标父目录下建立与源目录同名的目录链接，相对路径指回原论文。`metadata.json`、笔记、PDF 仍是同一份文件。Catalog 不新增行，原路径不变。扫描会跳过这个链接；按链接路径查询时回到原来那条记录。文件树把链接显示为另一个文件夹入口。
- **另一个 Vault**：按真实文件复制论文目录，并在目标 Catalog 写入同一 id 的一行。源若本身是目录链接，复制的是它指向的内容，目标里不留下指回源 Vault 的链接。目标已有同 id 时失败。复制中途失败会删掉本次新建的目标目录。
- **结果**：成功打印 `linked <源> → <目标>` 或 `copied <源> → <目标> (<源 Vault> → <目标 Vault>)`。失败信息同样带上目标路径。`--json` 给出 `mode`（`link` 或 `copy`）、`from`、`newRel`、`fromVault`、`toVault`。
- **限制**：只加一篇论文（目录下要有 `NOTES.md` 或 `metadata.json`），不批量添加整个文件夹。对链接做 `paper delete` / `paper move` 只动链接本身，不删原文件，也不改原 Catalog 行。原论文被移走后链接会失效，这一版不自动改指向。Windows 优先目录软链接；没有创建权限时改用 junction（绝对路径，Vault 换位置后会断）。软链接用相对路径，整个 Vault 一起挪走后仍然有效。

### Cool Papers 笔记（`paper notes fetch`）

把 papers.cool 上的 Kimi 解析追加到论文的 `NOTES.md`，与桌面 NOTES 工具栏的「获取 Cool Paper 笔记」共用 `agentero-core` 实现。追加按内容幂等：同一条解析已在 `NOTES.md` 中时不再重复写入，也不改写手写内容。

```bash
agentero paper notes fetch papers/demo --json
agentero paper notes fetch 1706.03762 --json
```

解析顺序：catalog `sourceUrl`（papers.cool 链接）→ venue catalog id（如 `38818@AAAI`）→ arXiv id → 标题搜索。要求 `{paper}/NOTES.md` 已存在（由 `import` / paper-reader 生成）；未在 papers.cool 命中时返回 `found:false` 且不落盘。首次生成上游解析可能需要数十秒，CLI 同步等待（超时 180s）。

输出 `found` / `appended` / `branch` / `paperId` / `url` / `matchedBy`，可用 `agentero describe paper.notes.fetch --json` 查看完整契约。

### 从命令行打开桌面 App / 工作区

打开整个 Vault：

```bash
agentero open ~/research
agentero ~/research    # 路径简写（已知子命令名优先）
agentero .             # 当前目录
```

运行中的 App 优先通过请求文件接收 `agentero open`。收到请求后直接通过现有窗口打开 Vault；CLI 只在等待接收超时后才通过单实例、启动参数或系统深链择一唤起。重复投递沿用同一个 `actionId`，连续切换串行执行，等待期间以最新请求为准。无参数时仍打印 help。

#### 工作区操作（`ui`）

`ui open`、`close`、`window` 和 `split` 通过请求文件和 `agentero://ui?action=…` 深链投递，必要时拉起 GUI。前端在需要时先切换 Vault，再调用工作区的打开、关闭或分屏操作。

```bash
# 打开或聚焦一个 vault-relative 文档 / 文件夹 / 论文（已开则聚焦同一 tab）
agentero ui open notes/idea.md --json
agentero ui open papers/demo --json

# 关闭某个路径对应的工作区面板（论文会连同 NOTES 一起关）
agentero ui close papers/demo --json

# 打开或聚焦原生子窗口：settings / agent / annotations
agentero ui window agent --json
agentero ui window settings --section layout --json

# 分屏：省略 path 即拆分当前 active pane（等价 ⌘\）；给了 path 则在参考/当前 pane 旁打开
agentero ui split --json
agentero ui split papers/demo --direction below --json
agentero ui split notes/idea.md --direction right --reference papers/demo --json
```

`ui split` 的 `--direction` 取 `right`（默认）/ `left` / `above` / `below` / `within`，`up`/`down` 作为 `above`/`below` 的别名；`--reference` 指定参考 pane（默认当前 active pane），省略 `path` 时走 `splitActivePane()`（论文补 NOTES、TeX 补编译 PDF、否则克隆当前 pane）。

打开**某篇论文**（`ui open` 的论文语义快捷方式）：

```bash
agentero paper open 1706.03762 --json
agentero paper open papers/nlp/attention --json
```

`paper open` 先按优先 path、其次 id 解析论文（与 `paper get` 同一 ref 规则，多 shelf 同 id 时返回 `paper_ambiguous`），再投递 `open-paper` 动作。`AGENTERO_OPEN_DRY_RUN=1` 只校验并打印 `action` / `path` / `window` / `url`，不触达桌面 App（仍会校验路径与窗口名）。

> `ui open/close` 的 path 是 **vault-relative**（与 `openVaultRel` 一致），Vault 由 `--vault` / `AGENTERO_VAULT` / 目录上溯 / 默认 Vault 解析；`ui window` 不需要 Vault。一次 CLI 调用经多个通道到达桌面时只处理一次。再次执行同一命令仍会发送一个新请求。不带投递 id 的请求（旧版 CLI）1 秒内连续重复同一内容时只处理第一次。应用未消费的请求最多排队 32 个，超出时丢弃最早的并记 WARN 日志。

#### 触发运行中窗口的控件

桌面译文生成后，可用 `ui pdf-export` 直接指定保存位置。目标是当前阅读器所属本地 Vault 内的全新 `.pdf` 文件，父目录须已存在且不能含链接。导出沿用下载菜单的 PDF 构建和写入授权，已有目标返回 `pdf_export_output_exists`。用 `--window` 选择文档窗口，多处同时可导出时用 `--occurrence` 选择序号。

```bash
agentero ui wait pdf.translate.export.menu --in-viewport --timeout 120 --json
agentero ui pdf-export translated --out qa-translated.pdf --json
agentero ui pdf-export bilingual --out qa-bilingual.pdf --json
```

成功结果包含相对路径、字节数和 `actionId`。窗口不存在返回 `window_not_open`。指定窗口须显示已生成译文的「译文」或「对照」阅读器，无可见导出控件时返回 `control_not_found`。路径无效返回 `invalid_argument`，导出期间阅读会话变更返回 `pdf_export_unavailable`，生成或写入失败返回 `pdf_export_failed`。

使用同一构建版本的桌面 Host、界面和 CLI。窗口在 10 秒内未接收请求时返回 `no_ack`。已接收但 120 秒内未完成时返回 `pdf_export_timeout`，此时先查日志和目标文件再决定是否重试。日志 `ui_action accepted` 记录窗口接收，`pdf.reflow.exportBuild` 记录生成阶段耗时，`pdf.reflow.export` 记录写入结果。CLI 动作日志可按 `actionId` 查询。

`agentero ui command chatgpt.selection.ask` 直接把当前活动 Markdown 编辑器的选区加入网页聊天引用区，无需打开右键菜单。没有选区时引用当前整篇笔记（含尚未保存的修改，支持排版和源码模式）；引用带文件来源，沿用现有 24 KiB 截断限制。

没有活动的非空 Markdown 编辑器时命令不可用，返回 `command_unavailable`，不会引用其它面板、固定选区或磁盘旧稿。命令保持当前聊天站点，只添加引用，不自动附加或发送。随后可用 `ui actions` 检查 `chatgpt.quote.attach` 是否仅在 ChatGPT 出现；Claude / Gemini 的引用区仍可复制。原 `chatgpt.askSelection` 保留选区草稿入口。

```powershell
agentero ui actions --json
agentero ui shortcut toggleSidebar
agentero ui command chatgpt.open
agentero ui command chatgpt.askSelection
agentero ui command chatgpt.selection.ask
agentero ui click pdf.viewport
agentero ui key Ctrl+f
agentero ui command settings.open
agentero ui actions --window settings --json
agentero ui scroll settings.github.token --window settings
agentero ui actions --window settings --json
agentero ui actions --window settings --match 'settings.github.*' --compact --json
agentero ui actions --include commands --match 'chatgpt.*'
agentero ui click "<actions 返回的控件名称>" --window settings
agentero ui click "<同名控件>" --occurrence 2
agentero ui click "<阅读区或控件>" --right
agentero ui click chatgpt.selection.ask
agentero ui click chatgpt.page.ask
agentero ui click chatgpt.quote.attach
agentero ui wait settings.general.language --timeout 5
agentero ui wait "<对话框按钮>" --gone
agentero ui wait --idle --timeout 60
agentero ui wait settings.appearance.nightMode --state checked=true --timeout 5
agentero ui assert settings.github.token --window settings
agentero ui assert chat.site.claude --state pressed=true --json
agentero ui assert "<对话框按钮>" --gone
agentero ui slide pdf.zoom.slider 150
agentero ui slide settings.appearance.fontSize max --window settings
agentero ui slide settings.appearance.fontSize -2 --window settings
agentero ui screenshot -o step-01.png
agentero ui screenshot --window settings -o settings.png --overwrite
agentero ui screenshot -o step-02.png --no-restore
```

- `actions` 列出当前窗口可用的命令、全局快捷键和可见控件。`--json` 输出中每个控件带 `role`，有可观察状态时带 `state`：`checked`（勾选框、开关、单选，可能为 `"mixed"`）、`selected`、`expanded`、`pressed`、`focused`，输入框、文本域、下拉框和可编辑区的 `value`（最多 200 字符），滑动条的 `value` / `min` / `max` / `step`。禁用的控件不在列表中。文本输出在控件后附状态，滑动条行以 `slide` 开头。
- `wait` 等待匹配操作 ID 或名称的控件出现，加 `--gone` 等待它消失；默认 10 秒，`--timeout` 最多 120 秒。默认按已渲染且未禁用判定出现，不要求在视口内。使用 `--gone` 时，和 `ui actions --include controls` 一样，只有在当前视口能点到的控件才算存在。控件仍挂载但被遮挡、移出视口或不能接收点击时，也算消失。超时以非零状态退出。返回的 `controls` 带每个匹配控件的状态和 `visible`。等待期间同一窗口的其他 `ui` 动作排在其后，排队超过 8 秒会过期，脚本应顺序执行。`wait --idle` 由 Host 回答，不需要指定控件：等到后台任务队列（入库、解析、版面分析、翻译、同步、下载、编译等 JobCenter 任务）连续 0.75 秒没有排队或运行中的任务；超时错误列出仍在进行的任务种类和数量。Agent 回复、PDF 渲染和网络请求不在任务队列里，请用 `ui wait <结果控件>` 等待。
- `slide` 把滑动条设为数值、`min`、`max`，或按 `+N` / `-N` 移动 N 个步长（1 到 10000）。带正负号的纯整数总是步数，负的绝对值写成 `-3.0`。原生 `<input type=range>` 走与拖动相同的 input 事件；只有 ARIA `role=slider` 的控件用方向键、Home / End 驱动。超出范围的数值直接报错，不会被截断。返回值包含设置前后的值和范围；实际值按滑动条步长取整，应用拒绝时为原值。
- `screenshot` 由桌面 Host 截图。窗口最小化时先还原（与 `agentero open` 唤回窗口相同，Windows 上即 `SW_RESTORE`），等窗口离开最小化状态（最多 3 秒）并留 0.4 秒重绘，再截图；截完不再最小化，结果里 `restored` 为 `true`。加 `--no-restore` 时不还原，直接返回 `window_minimized`。Windows 上还原会把 Agentero 窗口带到前台并抢走焦点。Linux Wayland 不报告最小化状态，所以不会触发还原，直接截图。窗口隐藏或截图全黑时返回错误。Windows 上最小化的窗口仍保留 WS_VISIBLE，所以会同时看到 `IsWindowVisible` 为真、`IsIconic` 为真（`showCmd` 为 `SW_SHOWMINIMIZED`），这不代表窗口在屏幕上：
  - Windows：截取整个原生窗口，包括标题栏、PDF 画布与 ChatGPT 子 WebView，被其它窗口遮挡也能截到，按显示器实际像素输出 PNG。
  - macOS：用系统 `screencapture -l` 截取原生窗口。第一次使用时系统会请求「屏幕录制」权限，需要在「系统设置 > 隐私与安全性」中允许 Agentero（开发时是启动它的终端），未授权时返回 `capture_failed`。
  - Linux：由 WebKitGTK 截取主 WebView 的可见页面（X11 与 Wayland 均可），不含标题栏和 ChatGPT 子 WebView。

  输出文件用 `-o` / `--out` 指定（全局 `--output` 是输出格式），默认为当前目录的 `agentero-<window>-<毫秒时间戳>.png`，已有文件需加 `--overwrite`。
- 本地 `ui` 动作（`actions`、`shortcut`、`command`、`click`、`scroll`、`key`、`fill`、`wait`、`slide`、`screenshot`、`pdf-export`）的结果都带 `actionId`；已投递但失败或超时的动作，错误 JSON 的 `error.details.actionId` 给出同一 id。应用日志以同一 id 记录 `op start ui_action id=…` 与 `op end ui_action … id=…`，可用 `agentero logs tail --since <actionId>` 读取本次动作及其后的日志。`ui open/close/window/split` 的 `actionId` 记录在 `op end ui_request delivery=…`。`fill` 的文本不写入日志。控件有操作 ID 时优先使用 ID。也可使用当前界面语言的完整名称，同名控件用从 1 开始的 `occurrence` 选择。菜单或模态对话框打开时，列表以当前交互范围为准。
- CLI 的帮助和版本输出在读取共享设置、启动异步运行时之前返回。普通本地动作等待应用应答最多 10 秒，截图最多 20 秒，ChatGPT 网页操作最多 57 秒。`wait` 会在指定等待时长上再加 10 秒，用于请求投递和接收。
- 已投递的本地动作失败时，`error.code` 说明原因，退出码均为 1。超时未收到应答（`no_ack`）会清理待处理的请求文件。请确认应用在运行、目标窗口已打开。

  | `error.code` | 含义 | 脚本通常怎么做 |
  |---|---|---|
  | `control_not_found` | 没有匹配的控件 | 先 `ui wait`，或检查 ID / 名称 |
  | `control_obscured` | 控件已渲染但被遮住或不在可见区域 | 关闭遮挡的弹层，或先滚动 / 导航 |
  | `control_disabled` | 匹配的控件被禁用 | 先完成让它可用的前置步骤 |
  | `control_ambiguous` | 匹配到多个控件 | 加 `--occurrence` 或改用操作 ID |
  | `occurrence_out_of_range` | `--occurrence` 超过匹配数量 | 重新 `ui actions` |
  | `not_a_slider` / `value_out_of_range` / `slider_unresponsive` | `slide` 的目标或数值不对，或 ARIA 滑块不响应方向键 | 修正参数 |
  | `command_unavailable` / `shortcut_unavailable` | 命令当前不可用，或该窗口没有全局快捷键 | 先进入对应界面 |
  | `invalid_key_chord` / `focus_in_frame` / `no_editable_focus` | `key` / `fill` 的参数或焦点不对 | 先点击目标输入框 |
  | `wait_timeout` | `wait` 超时 | 视为失败，或加大 `--timeout` |
  | `assert_failed` | `assert` 的条件不成立（包括没有匹配） | 读 `error.details.actual`，记为失败后继续 |
  | `window_not_open` / `window_minimized` / `window_hidden` | 目标窗口不存在、最小化（`screenshot --no-restore`，或还原后 3 秒内仍未离开最小化）或隐藏 | `ui window` 打开或恢复窗口；截图去掉 `--no-restore` |
  | `capture_failed` / `capture_blank` / `unsupported_platform` | 截图失败、全黑，或平台不支持 | 见上方 `screenshot` |
  | `no_ack` | 应用在超时内没有应答 | 启动应用后重试 |
  | `action_failed` | 其它失败（包括旧版应用未给出原因） | 读 `error.message` 和日志 |

- `shortcut` 按稳定 ID 调用现有快捷键处理器，遵循快捷键开关、平台、焦点和弹层条件。`command` 使用命令面板的 ID 和可用条件。
- `click` 使用应用内键盘导航已有的控件激活流程，等待目标控件出现最多 2 秒。唯一匹配的控件若被滚动容器裁出可见区域，按名称或操作 ID 点击会先将其滚入视野。例如可用 `agentero ui click library.column.sort.date` 点击裁出的日期排序按钮。加 `--right` 触发应用自己的右键菜单。`key` 把按键交给当前焦点的应用端事件处理器，支持 `Ctrl`、`Alt`、`Shift` 和 `Meta` 组合，也能在聚焦的可编辑区执行全选。
- `fill` 替换当前聚焦的应用文本框、文本域或可编辑区，触发应用的输入逻辑，支持空值清空。密码和令牌设置使用对应的 `settings` 命令。
- `actions` 默认返回 `shortcuts`、`commands`、`controls` 和文本 `lines`，与旧版逐字节一致。加任一精简参数后由 CLI 在本地裁剪，应用端不变：`--include controls,commands,shortcuts` 选择返回的部分，未指定时只返回 `controls`；`--match PATTERN` 按操作 ID 或完整名称过滤（`*` 为通配，区分大小写，可重复）；`--fields id,label,role,state,occurrence,visible` 只保留这些键，未知键名是参数错误；`--compact` 去掉值为 1 的 `occurrence`、空 `state`，控件有操作 ID 时省略名称（同时写 `--fields label` 则保留）。文本输出按保留的条目重新生成。只关心少数控件时先用 `--match` 或 `--compact`，输出通常只有完整列表的几分之一。
- `scroll <操作ID或完整名称>` 将已渲染的目标滚到视口中央；可穿过嵌套滚动容器，不点击、不修改值或焦点。允许定位禁用控件，同名目标先用 `--occurrence N` 选择，未消歧时不会滚动。目标等待最多 2 秒，返回 `id`、`role`、`state`、`disabled` 和 `inViewport`；失败沿用 `control_not_found`、`control_ambiguous`、`occurrence_out_of_range`、`control_obscured`。滚动后再查询 `ui actions`；禁用控件仍按既有规则不出现在 actions 中。它只在当前菜单/模态范围内定位，不会打开隐藏分区或创建未渲染的虚拟列表项。
- `assert <操作ID或完整名称>` 立即判定一次，不等待：控件已渲染（不要求在视口内）且满足全部条件即通过，退出码 0，返回 `assert.pass`、`assert.matched` 和满足条件的 `controls[]`。不满足时退出码 1，`error.code` 统一为 `assert_failed`（没有任何匹配也是这个码），`error.details` 含 `expected`、`matched` 和最多 5 个候选控件 `actual`（`id`、`label`、`role`、`state`、`disabled`、`visible`）。条件参数与 `wait` 共用：`--state KEY=VALUE` 可重复、全部成立（按字符串比较；键限 `checked`、`selected`、`expanded`、`pressed`、`focused`、`disabled`、`value`、`min`、`max`、`step`，未上报的布尔键视为 `false`）；`--text SUBSTR` 要求名称或值包含该子串；`--count N` 要求恰好 N 个满足；`--gone` 要求当前视口内没有能点到且满足条件的控件（不能与 `--count` 同用）；`--occurrence N` 只判定第 N 个匹配；`--in-viewport` 只计可见区域内的控件。默认只考虑未禁用的控件，条件里写了 `disabled` 时才包括禁用控件。`--fields`、`--compact` 同时作用于 `controls[]` 和 `error.details.actual`。
- `wait` 带上述任一条件时轮询到条件成立为止，超时返回 `wait_timeout`，`details` 同样附 `expected` 和 `actual`；不带条件时行为与旧版一致。`--idle` 不能与条件参数同用。

  GitHub 验收可先执行 `agentero ui window settings --section general`，再执行 `agentero ui scroll settings.github.token --window settings`。CLI 与桌面 App 都需包含此命令的新版本；随后用 `ui actions --window settings --json` 检查该区域的可用操作。
- 默认目标为 `main`，可用 `--window` 显式指定 `settings` 或已打开的应用窗口 label。请求由当前用户的本地目录投递，等待对应窗口挂载后处理。浏览器深链无法投递这些操作。桌面确认动作分派后，界面继续处理对话框和后台任务。测试脚本可再次查询 `ui actions --json` 检查下一步控件。
- 控件范围覆盖 Agentero 渲染的界面。操作系统标题栏、系统文件对话框、网页 iframe 与 ChatGPT 子 WebView 由各自的宿主接收输入。浏览器原生文本编辑、焦点切换等默认行为仍需要实际按键。
- 在广场代理网页或 HTML 论文阅读器中，`chatgpt.page.ask` 点击工具栏的「向 ChatGPT 询问此页」。网页正文菜单已打开时，`chatgpt.page.contextAsk` 执行同一动作。添加后可用 `ui actions --json` 确认引用控件出现。`chatgpt.quote.attach` 将对应摘录上传为 Markdown 附件，`chatgpt.quote.copy` 和 `chatgpt.quote.remove` 操作本地预览。问题在 ChatGPT 网页输入框中填写。

### 内置浏览器与 Agent 窗口

- 右栏展开后，用 `agentero ui click browser.open` 切到浏览器；用 `agentero ui click browser.address` 与 `agentero ui fill <URL>` 后，再用 `agentero ui click browser.navigate` 打开页面。
- 用 `browser.tab.new` / `browser.tab.close` 管理标签页，`browser.back` / `browser.forward` / `browser.reload` 控制当前页。网页选区可用 `browser.annotate` 启动，选区几何由网页内交互确定。
- 功能窗口内的 `agent.window.pin` 切换 Agent 窗口置顶。先将 CLI 的界面请求指向该窗口，或使该窗口获得焦点。

### 读取桌面 App 日志（`logs`）

```bash
agentero logs path
agentero logs tail --since <actionId> --json
agentero logs tail --level warn -n 50
agentero logs tail --grep ui_action
```

- 日志目录与桌面端 Tauri `app_log_dir` 一致：Windows 为 `%LOCALAPPDATA%\com.poco-ai.agentero\logs`，macOS 为 `~/Library/Logs/com.poco-ai.agentero`，Linux 为 `$XDG_DATA_HOME/com.poco-ai.agentero/logs`（默认 `~/.local/share/…`）。`--log-dir` 或环境变量 `AGENTERO_LOG_DIR` 可改用其它目录。
- `tail` 按时间顺序读取轮转文件 `agentero_<时间>.log` 和当前的 `agentero.log`（每个 2 MB，保留 5 个），多行记录合并为一条。
- `--since <actionId>` 从第一条提到该 id 的记录开始（`op start ui_action id=…` 或 `delivery=…`）；找不到时返回 `action_not_found`，通常是日志已经轮转掉。`--level` 只保留该级别及更严重的记录，`--grep` 不区分大小写匹配整条记录，`-n` / `--lines` 保留最后 N 条（默认 200，`0` 为全部）。筛选在 `--since` 之后进行，`matched` 是筛选后的条数，`truncated` 表示被 `-n` 截掉了一部分。
- `--json` 的 `entries` 每条带 `date` / `time` / `level` / `target` / `message`；文本输出为原始日志行。没有日志文件时返回 `log_not_found`。

### 管理 ChatGPT 网页会话与项目

`agentero ui chatgpt` 在已打开、已登录的右侧 ChatGPT 网页执行操作。项目使用 `projects` 返回的 `target`，网页提供项目链接时为相对路径，否则为 `name:<标题>`。会话写操作使用列表返回的 `path`，移入项目后使用移动命令返回的新路径。网页打开后可能把项目名称加入地址，菜单仍以列表中的链接定位会话。同名项目请使用具体路径。

```bash
agentero ui command chatgpt.open
agentero ui chatgpt projects --json
agentero ui chatgpt recent --json
agentero ui chatgpt history --json
agentero ui chatgpt history --value continue --json
agentero ui chatgpt archived --json
agentero ui chatgpt project-chats --target "$project" --json
agentero ui chatgpt new-chat
agentero ui chatgpt send --value "Reply with QA-OK." --json
agentero ui chatgpt rename-chat --target "$chat" --value test
agentero ui chatgpt pin-chat --target "$chat"
agentero ui chatgpt share-chat --target "$chat"
agentero ui chatgpt create-project --value "Agentero QA"
agentero ui chatgpt rename-project --target "$project" --value "Agentero QA renamed"
agentero ui chatgpt project-instructions --target "$project" --value "Keep answers short."
agentero ui chatgpt project-source --target "$project" --file source.txt
agentero ui chatgpt project-sources --target "$project" --json
agentero ui chatgpt move-chat --target "$chat" --value "$project"
agentero ui chatgpt export --target "$moved_chat" --out test.json
agentero ui chatgpt archive-chat --target "$moved_chat"
```

- `projects` 返回项目标题、可操作目标和置顶状态。会话列表以当前网页已加载的项目与最近区域为准。
- `history` 滚动侧栏收集会话，按会话 ID 去重，优先保留项目路径。超时后可用 `--value continue` 从当前滚动位置继续，调用方需自行合并多次返回的 `chats`。
- `archived` 打开设置中的归档管理列表，读取链接后关闭归档弹窗。两个列表命令的 `complete: true` 仅表示网页列表已到达稳定底部。遇到超时、列表切换或归档行缺少链接时检查 `complete: false` 和 `reason`，结果可能不全。
- `send` 把提供的文字发送到空白输入区。向已有聊天发送时，使用 `--target` 指定当前会话。`--replace-draft` 仅在输入区与给定草稿完全相同时替换它，并且要求没有附件。等待回复结束再导出。
- `share-chat` 会创建网页分享链接。项目内的聊天可能受项目分享权限限制。
- `project-source` 上传调用者指定的本地文件，单次上限 16 MiB。网页账号的文件类型和配额仍适用。
- `export` 输出当前分支已渲染的用户和助手消息，包含纯文本、消息 ID 和图片替代文字。读取范围由当前网页渲染内容决定，原始 Markdown、图片文件和其他分支不在此次导出范围内。用 `--out` 创建新 JSON 文件。CLI 单次回应上限 1 MiB。
- `status` 显示当前网页路径和控件诊断信息。需要检查草稿时可以显式传入 `--value draft`。`open --target <path>` 打开当前账号的项目或会话。若菜单标签或结构随网页升级发生变化，命令会返回错误。

### 系统外壳集成（右键「用 Agentero 打开」）

除 CLI 外，文件夹也可以直接从系统外壳作为 Vault 打开。两条路径最终都走
`features::open_request::collect_open_args`（GUI argv 支持 `agentero://` URL 与**裸目录路径**，裸路径对空格、`&`、`%`、中文路径无损）：

- **Windows 资源管理器**：NSIS 安装钩子（`src-tauri/nsis/hooks.nsh`，经 `bundle.windows.nsis.installerHooks` 引入）在 `Software\Classes\Directory\shell` 与 `Directory\Background\shell` 下写入 `OpenWithAgentero` 条目，命令为 `"$INSTDIR\agentero.exe" "%1"`；卸载时仅清理指向本安装位置的条目。Win11 新式菜单中条目位于「显示更多选项」。
- **打开方式（open-with）**：`path_open_with_apps` 列出路径栏「打开方式」菜单的行：系统文件管理器、本机已安装的编辑器（Cursor / VS Code / Zed / Sublime Text）、终端；`path_open_with` 按行 id 打开（目录本身，文件取父目录）。检测只用已知位置：macOS 查 `/Applications` 与 `~/Applications` 的 `.app`；Windows 查 `%LOCALAPPDATA%\Programs`、`%ProgramFiles%`、`%ProgramFiles(x86)%` 的固定安装目录，再退回 `PATH`；Linux 只用 `PATH`。探测不到的编辑器不显示。图标是真实应用图标（PNG data URL）：macOS 用 `plutil` + `sips` 从 `.icns` 转 128px PNG，Windows 用 `SHGetFileInfoW` + `GetDIBits` 读系统图标后合成到白底；取不到时返回 `None`，界面画通用字形。实现：`src-tauri/src/app/open_with/`。产物卡片另用 `path_open_default`（系统默认应用打开单个绝对路径，桌面专用，`cfg(not(any(ios, android)))`）。
- **macOS 访达**：Finder 对目录没有「打开方式」，改用 Quick Action。桌面 App 启动时自动安装/刷新 `~/Library/Services/Open with Agentero.workflow`（`features::finder_service`，shell 动作直接调用当前 App 二进制并传裸路径）；用户显式移除后写入配置标记（`finder-service.removed`），启动时不再自动恢复。设置 → 通用 → 系统 提供安装/更新/移除入口；App 移动位置后状态显示为过期，可一键更新。

## Research Lab（`machine` / `campaign` / `run`）

纯 SSH 实验管理：机器注册表、实验、运行与指标，落盘在 Vault 的
`experiments/<experiment>/`（`campaign.json`、`results.table.json`、`STUDY.md`、
`runs/<run-id>/`）。与桌面「实验」面板共用 `agentero_core::features::lab`。

```bash
agentero machine list --json
agentero machine add a100-prod --host lab-a100 --workdir '~/work' --env 'conda activate pt'
agentero machine probe a100-prod --json
agentero machine exec a100-prod --command 'nvidia-smi -L' --json

agentero campaign create "ViT Scaling" --metric val_acc --machine a100-prod --json
agentero campaign get vit-scaling --json

agentero run propose --campaign vit-scaling --title "Cosine LR" --command 'python train.py'
agentero run start --campaign vit-scaling --title "Cosine LR" --command 'python train.py --lr 3e-4' --json
agentero run status run-0001 --campaign vit-scaling --refresh --json
agentero run logs run-0001 --campaign vit-scaling --json
agentero run decide run-0001 --campaign vit-scaling --decision keep --json
agentero run cancel run-0001 --campaign vit-scaling --json
agentero run metric run-0001 --campaign vit-scaling --step 10 --values '{"val_acc": 0.81}'
```

- 机器在 `<config>/machines.json`，可选 Vault 覆盖 `<vault>/.agentero/machines.json`；
  内置 `local` 机器始终可用。
- SSH 走系统 `ssh`（ControlMaster 复用），服务器上不需要任何守护进程。
- 运行状态：`proposed` → `queued` → `running` → `succeeded` / `failed` / `cancelled`；
  `run status --refresh` 才联网轮询一次，`run decide keep` 推进 `frontierBranch`。
- 结果自动同步进 `experiments/<experiment>/results.table.json`，可用 `agentero table query` 读取。

MCP 支持查询机器（给出 ID、名称、类型和标签）、实验与运行，工具名为 `lab_machines_list`、`lab_campaigns_list`、`lab_campaigns_get` 和 `lab_runs_list`。参数 `vault` 可选择 `vault_list` 已授权的本地 Vault。创建实验使用 CLI、桌面应用或有写入授权的插件。

Research Lab 命令可通过 `agentero describe --json` 查找，也可用 `agentero describe lab.runs.start --json` 查询单项参数。插件权限及尚待宿主接入的操作见 [插件权限表](plugins.md)。

## Google Drive 侧栏

在已打开本地知识库且已经授权 Drive 的桌面客户端中，运行 `agentero ui actions --json` 获取 Drive 文件树的控件。以下动作使用与图形界面相同的操作路径。

- 账号直接显示为侧栏顶层节点。账号、范围、目录和文件按显示名称或 `ui actions` 返回的 ID 操作。
- 在目录上使用 `ui click <目录控件> --right` 后，可调用 `vault.drive.folder.refresh` 重新加载。
- 点击第一个文件，再用 `agentero ui key ArrowDown` 移动焦点，用 `agentero ui key Ctrl+Space` 加选或 `agentero ui key Shift+Space` 选取范围。
- `agentero ui click <文件控件> --right` 打开菜单。可调用 `vault.drive.files.attach` 和 `vault.drive.files.download`。PDF 选区还可调用 `vault.drive.files.import`。
- 下载弹窗先用 `agentero ui click vault.drive.download.destination` 聚焦目录字段，再用 `agentero ui fill <相对目录>` 填写，通过 `agentero ui click vault.drive.download.confirm` 确认。留空会下载到根目录。此流程和从 Drive 拖到同一目录使用同一下载操作。

## 云同步（`sync`）

无桌面环境（服务器等）下的双向 Vault 同步；与桌面端共用 `agentero-core::features::sync` 引擎与 XDG `sync.json` 绑定。S3/WebDAV 的冲突处理（三方合并 + 冲突副本）、拒绝不可靠的条件写、断点续传与空转短路语义完全一致；Git 后端走独立的 work-tree 同步（原生 merge、冲突 abort），见 [sync.md](sync.md#git-后端)。

```bash
# 服务器首次接入已有远端库（vault 从未同步过时自动采纳远端 vaultId 完成加入）
agentero vault create ~/papers
AGENTERO_SYNC_ACCESS_KEY=xxx AGENTERO_SYNC_SECRET_KEY=yyy \
  agentero sync configure --vault ~/papers \
    --backend s3 --endpoint https://<account>.r2.cloudflarestorage.com --bucket papers
agentero sync now --vault ~/papers --json      # cron / 助理调用，退出码即成败
agentero sync status --vault ~/papers --json   # lastError 给出上次失败原因
agentero sync test --vault ~/papers --json     # 凭据/桶/条件写连通测试
agentero sync disconnect --vault ~/papers -y   # 解绑（远端数据不动）

# Git：Vault 即 work tree；认证走系统 credential helper / SSH agent
agentero sync configure --vault ~/papers \
  --backend git --git-remote git@github.com:you/papers.git --git-branch main
# 内网明文 HTTP 或自签 HTTPS：
#   --git-allow-insecure-http true
#   --git-ssl-ca /path/to/ca.pem
agentero sync now --vault ~/papers --json
```

- **凭据安全**：secret 不进 argv——flag 只收 endpoint/bucket/prefix 等非敏感字段；secret 来源为 `AGENTERO_SYNC_ACCESS_KEY` / `AGENTERO_SYNC_SECRET_KEY` / `AGENTERO_SYNC_WEBDAV_PASSWORD`、TTY 交互提示（`--json` / 管道下绝不提示），或 `--stdin` 读完整配置 JSON（camelCase，脚本友好，不落 shell history）。所有输出经掩码（`*`），日志与 `remoteIdentity()` 均不含密钥；`sync.json` 以 0600 落盘。
- **并发**：`sync now` 经 `.agentero/sync/lock` 跨进程文件锁与桌面端（及 cron）在同一 Vault 上互斥，冲突时返回 `sync_busy`（退出码 1）；进程崩溃锁自动释放。
- **状态与错误码**：未配置 → `sync_not_configured`；配置非法（缺 secret 等，非交互下无法补提示时错误里附 secret 传入门径）→ `sync_config_invalid`；引擎错误透传 `AppError` 域码。`status` 输出 `configured` / `config`（掩码）/ `lastSyncAt` / `lastVersion` / `lastError`。
- **进度**：`now` 的阶段进度（scan/pull/download/upload/finalize）打 stderr，stdout 始终纯 JSON；text 模式默认显示，`--progress` 在 `--json` 下开启。
- **同步范围**：`configure --exclude pdf,source,attachments` 排除大体积可再生资产（与设置页「同步范围」一致）；笔记、sidecar、marks 永远同步。Git 把同一组排除项写进仓库 `.gitignore`，并取消跟踪。
- **Git**：`--backend git --git-remote <url|path> [--git-branch main] [--git-allow-insecure-http true|false] [--git-ssl-ca <pem>]`；不接收 secret flag、不做 TTY 提示，使用系统 Git 凭据。HTTPS 需事先写入 credential helper；非 loopback 的 `http://` 必须显式打开 `--git-allow-insecure-http true`（令牌明文传输）。`--git-ssl-ca` 是自签 HTTPS 的绝对 PEM 路径，传给 `http.sslCAInfo`。Vault 已有仓库时要求当前分支与 `--git-branch` 一致、`origin` 与配置一致，否则报错。冲突、`.agentero` 被跟踪、历史重写等分别返回 `sync_conflict` / `git_agentero_tracked` / `git_history_rewritten`；推送被非 fast-forward 拒绝会自动重试 fetch+merge+push。认证失败与证书失败分别为 `git_auth_failed` / `git_tls_failed`。

## Doctor

`agentero doctor` 只读聚合 Vault 结构、Catalog schema、双链语义、Catalog 论文 `NOTES.md` aliases，以及 `papers/**/marks/*.json` 视觉批注格式；任一错误/待修项存在时返回 `doctor_issues` 和非零退出码。诊断会尊重设置页写入的 `.agentero/doctor.json` 别名忽略列表（这些路径不计入别名错误）。

### 双链检查

`agentero doctor wiki [<source>] --json` 使用桌面端导航、嵌入、反链和重命名事务共用的 `WikiIndex` resolver，不维护第二套正则解析器。

- 不传 `source`：检查整个 Vault。
- 传 Markdown 文件：只检查该文件，适合 paper-reader 写入后的局部验收。
- 传目录：检查该目录下的 Markdown。
- 输入必须是 Vault 相对路径；命令只读，不创建目标或重写来源。
- 派生正文 `PAPER.md` 保留为可链接目标和标题来源，但不作为出链来源参与检查。
- 全部解析成功时退出码为 0；发现 `missing`、`ambiguous`、`invalidFragment` 时返回非零，错误码为 `wikilink_check_failed`，报告位于 `error.details`。
- 批注双链 `[[target@id]]` / `[[target#@id]]`：按 path 解析 target，并校验 id 形态；**不**读取 `marks/` 判断 id 是否仍存在（与桌面 resolve 一致）。

报告包含 `checkedFiles`、四类状态计数，以及每个问题的 `source`、`line`、`targetRaw`、`syntax`、`embed`、`targetPath?`、`candidates` 和 `context?`。指定单文件作用域后，Vault 中其它历史坏链不会影响本次验收。

### 修复命令

`agentero doctor fix aliases` 在 TTY 中逐篇展示已有 alias，并允许编辑生成的标题 alias / 短 alias，最后进行一次批量确认。`-y` 接受全部安全默认值；`--json` 从不提示，未同时传 `-y` 时返回 `needs_confirmation`。修复会保留已有自定义 aliases，以内容哈希做竞态检查，并作为一个可回滚批次写入。

`agentero doctor fix visual-marks -y` 将旧版 `kind: agent-trace`（扁平 agent 字段）迁移为 `kind: visual` v2（可选嵌套 `agent`），幂等；不改 id 与裁剪图路径。详见 [doctor.md](doctor.md)。

`agentero doctor fix catalog-duplicates -y` 删除 catalog 中重复的论文行，每个论文 id 保留一条规范行（`apply_catalog_duplicate_repairs`）。没有重复时返回 `removedRows: 0`；有重复时 TTY 下提示确认，`--json` 未带 `-y` 返回 `needs_confirmation`，`details.duplicateReport` 列出将处理的重复 id 与路径。

CLI 技能来自 `src-tauri/skills/agentero-cli/`。桌面安装包递归包含 `SKILL.md` 和 `references/`，本地 Vault 与写作项目同步完整技能目录。同一份技能记录各平台的命令差异。CLI flags 变更后运行 `cargo build -p agentero-cli` 和 `pnpm cli:skill-ref`，并提高 `SKILL.md` 的整数 `version`。

## 插件

插件目录含 `manifest.json` 和声明的 JavaScript 入口。安装保存代码快照；授权、启用状态和设置按 Vault 隔离，安装本身不授予权限。

```bash
agentero plugin inspect ./resources/plugins/hf-daily --json
agentero plugin install ./resources/plugins/hf-daily --json
agentero plugin list --json
agentero plugin info hf-daily --json
agentero --vault /path/to/vault plugin grant hf-daily --permission net:huggingface.co --json
agentero --vault /path/to/vault hf daily --limit 3 --json
agentero --vault /path/to/vault plugin run hf-daily daily --args '{"limit":3}' --json
agentero plugin logs hf-daily --lines 100 --json
agentero --vault /path/to/vault plugin revoke hf-daily --permission net:huggingface.co --json
agentero plugin remove hf-daily --json
```

`enable` / `disable` 不自动授予权限；`grant` 启用该 Vault 中的插件，并只授予明确列出的权限。更新插件代码目前会撤销原授权。执行中的任务在撤权、停用、卸载或代码更新时取消。未声明的命令或权限、命名空间与内置命令冲突、参数或结果不符合支持的 JSON Schema 子集都会被拒绝。

独立安装的 CLI 使用自身创建隔离的插件工作进程，无须先安装桌面端的插件 sidecar。

`plugin logs` 按插件 ID 筛选桌面应用日志中的开始、完成和失败记录；它不包含插件 JavaScript 的控制台输出，也不收集 CLI 进程的运行记录。可用 `--log-dir` 指定日志目录。

### 插件错误码与退出码

`plugin *` 子命令和插件命名空间命令（如 `agentero hf daily`）失败时，`error.code` 原样使用插件宿主给出的码，完整含义见 [plugins.md](plugins.md)。白名单在 `cli/src/commands/plugin.rs` 的 `PLUGIN_CODES`，测试会检查 `plugins.md` 里出现的每个 `plugin_*` 码都在其中。不在白名单里的失败（文件读写、JSON、注册表损坏等）归为 `plugin_failed`。

| 退出码 | 情况 | 典型 `error.code` |
|---|---|---|
| 1 | 安装、授权、执行失败 | `plugin_not_installed`、`plugin_not_enabled`、`plugin_invalid_grant`、`plugin_invalid_package`、`plugin_install_limit`、`plugin_namespace_conflict`（`plugin install`）、`plugin_invalid_arguments`（`plugin run --args` 不合 schema 或不是合法 JSON）、`plugin_invalid_result`、`plugin_permission_denied`、`plugin_exception`、`plugin_timeout`、`plugin_cancelled`、`plugin_worker_missing`、`plugin_worker_failed`、`plugin_worker_start_timeout`、`plugin_frame_too_large`、`plugin_invalid_frame`、`plugin_call_limit`、`plugin_network_*`（`plugin_network_status` 的 message 带 HTTP 状态码）、`plugin_download_timeout`（`net.download` 超过 30 秒：文件过大或网络较慢）、`plugin_operation_unavailable`、`plugin_failed` |
| 2 | 插件命名空间解析失败 | `plugin_unknown_entry`（命名空间下没有该命令）、`plugin_namespace_conflict`、`plugin_invalid_arguments`（flag / 位置参数不合 schema） |
| 3 | Vault 不可用 | `vault_not_found` |

插件命名空间在 clap 之前解析，所以和上文「clap 层解析错误不包信封」不同：带 `--json`（或 `--output json`、`AGENTERO_OUTPUT=json`）时，命名空间的解析错误**也**写成标准 `{"ok":false,"error":{…}}` 信封，退出码 2。`plugin run` 的参数错误目前仍是退出码 1（见 `docs/development/code-review-2026-11.md` 第 3 批第 6 条）。

授权按 Vault 隔离，键是 Vault 的规范路径。Windows 上不带 `\\?\` 前缀（与 `dunce::canonicalize` 相同），CLI、MCP 与桌面端读写同一个键；旧版本用 `\\?\E:\...` 存下的授权在读取 `plugins.json` 时自动改成普通路径，不需要重新授权。

声明的 headless 命令通过 clap 动态注册到根帮助，可用 `agentero <namespace> <command> --help` 查看参数，也出现在 `agentero describe`；帮助描述按 `LC_ALL` / `LANG` 选择中文或英文，缺失时回退英文。给当前 Vault 再授权 `agent:tools` 后，新建的 MCP 连接会将允许的命令列为 `plugin__<plugin-id>__<command>`；调用时会再次校验授权。命令面板只展示必填参数都有默认值的 headless 指令。

联网仅支持 HTTPS GET，manifest 声明域名后仍须对每个实际域名单独授权；重定向也需授权。当前不支持私网地址、请求体和流式响应。插件在受限的独立进程中运行，但这不是操作系统级安全沙箱。无法验证桌面未保存编辑状态的 CLI/MCP 文件写入和论文移动会拒绝执行。

Windows 上可运行 `powershell -File resources/plugins/hf-daily/verify.ps1`：脚本在临时目录创建独立配置和 Vault，安装、授权并请求 Hugging Face 的每日论文接口。该在线验证需要本机可直连 `huggingface.co`。
