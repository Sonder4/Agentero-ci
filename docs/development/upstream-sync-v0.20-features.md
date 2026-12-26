# 上游新功能盘点（v0.17.0 → v0.20.3）

> 历史快照，范围截止 v0.20.3。文中的 `upstream/main` 和移植状态均指盘点当时。
>
> 工程参考文档。用途：为「是否、以何种粒度同步上游」提供事实依据，并把上游的产品行为、实现落点与和本仓库契约的冲突点一次写清。
>
> - 盘点基线（本仓库与上游共同祖先）：`d4e53e2b5`（2026-11-19，合入 PR #1172 `codex/acp-upgrade`）
> - 盘点目标：`upstream/main` = `74144e21e`（2026-12-11 11:58，v0.20.3）
> - 规模：827 commits（192 `feat` / 339 `fix` / 67 个 PR 合并），1662 个文件变更，+165369 / −67828
> - 本文只读整理，不含任何实现改动；结论以 `upstream/main` 的代码与新文档站为准

## 目录

1. [版本时间线](#一版本时间线)
2. [Agent 与 Agent 窗口](#二agent-与-agent-窗口)
3. [PDF 阅读、批注与翻译](#三pdf-阅读批注与翻译)
4. [工作区、标签、布局与终端](#四工作区标签布局与终端)
5. [内置浏览器与网页批注](#五内置浏览器与网页批注)
6. [文献库、导入与发现](#六文献库导入与发现)
7. [笔记、证据、数据表与写作](#七笔记证据数据表与写作)
8. [多设备与网络访问](#八多设备与网络访问)
9. [远程实验与 Research Lab](#九远程实验与-research-lab)
10. [CLI、MCP 与工程基建](#十climcp-与工程基建)
11. [与本仓库契约的冲突](#十一与本仓库契约的冲突)
12. [同步建议与后续](#十二同步建议与后续)
13. [附录 A：关键模块索引](#附录-a关键模块索引)
14. [附录 B：主要 PR 索引](#附录-b主要-pr-索引)

---

## 一、版本时间线

| 版本 | 时间 | 主题 |
|---|---|---|
| v0.17.0 | 2026-11-19 15:58 | PDF 原文/译文/对照三视图，版面元素选择移到底栏，逐页译文标签 |
| v0.18.0 | 2026-11-22 15:59 | ACP 会话 plan mode；CLI/MCP 声明式重构；AlphaXiv 导入；Cloudflare/Turnstile 与网页快照；外链预览 |
| v0.18.1 | 2026-11-23 01:10 | 北大 WPN 预设；只读镜像 + 降级同步；文献库卡片视图与文件夹；双语更新说明 |
| v0.18.2 | 2026-11-24 01:13 | 仅版本号 |
| v0.18.3 | 2026-11-25 00:28 | PKU WPN 登录；HF Papers trending；AlphaXiv 私有批注；Windows 标题栏并入 chrome；批注 gutter 模式 |
| v0.18.4 | 2026-11-26 01:06 | Agents Window 工作区；译文 PDF 落论文目录；快速打开进标题栏 |
| v0.19.0 | 2026-11-27 11:41 | 侧栏持久标签页；macOS 隔离浏览器标签；Agent 欢迎首页；Zen 历史预取压缩 |
| v0.19.1 | 2026-11-27 19:01 | 仅版本号 |
| v0.19.2 | 2026-11-29 02:59 | 侧栏浏览器补 Windows/Linux 后端；PDF 区域框选与多元素组合批注；设置搜索；MinerU 200 页拆分 |
| v0.19.3 | 2026-12-01 00:50 | 仅版本号 |
| v0.19.4 | 2026-12-04 00:36 | Agent 会话侧栏重做（分组/归档/fork/subagent/遥测）；CARSI；浏览器 cookie 管理；research-chart |
| v0.19.5 | 2026-12-07 00:22 | host 化布局持久化；远程实验落地；artifact 卡片；被引量刷新；tag picker |
| v0.20.0 | 2026-12-08 00:47 | 发布批次（含 0.19.5 收尾与依赖/文档整理） |
| v0.20.1 | 2026-12-09 01:26 | 纯 SSH Research Lab；嵌入式 PTY 终端；OS 通知；写作 GitHub 同步；MCP `paper_export` |
| v0.20.2 | 2026-12-11 03:06 | CCF 截稿面板（星标/搜索）；ACP steering + 队列消息；侧栏论文行展开与笔记拖入 |
| v0.20.3 | 2026-12-11 06:38 | 仅 CI（Windows CLI 用 `Expand-Archive` 解包） |

---

## 二、Agent 与 Agent 窗口

### 2.1 Agent 窗口（Agents Window）

独立窗口身份 `feature-agent`，从标题栏搜索框右侧进入，把「和 Agent 研究」当成一个完整工作区而不是右栏抽屉。

- 左侧按知识库 / Agent 分组列会话历史，每个打开的会话是中间一个标签页，可并排多个。
- 会话菜单切换 Agent 与其支持的模型；「显示全部」翻某个 Agent 的完整历史。
- `⌘D` / `⇧⌘D`（Windows / Linux `Ctrl+D` / `Ctrl+Shift+D`）向右 / 向下分屏，`⌘W` 关标签，`⇧⌘T` 重开。
- 右侧可折叠 rail；进入窗口时自动打开会话 rail。

### 2.2 会话 ↔ 论文绑定

会话元数据记录论文边，论文是会话的一等归属对象。

- 回到论文、右栏 Agent 停在新会话时，底部列出「相关会话」，未读回复优先，点一条接回对话。
- 论文重命名、合并、删除后边仍保持（删除时收敛），不会出现断链会话。
- ACP 不提供历史时回退到本机记录的会话历史（`agent scrollback` 缓存）。

### 2.3 欢迎首页、工作状态与 Zen

- 新建会话页升级为欢迎首页：可配置 CCF 截稿 widget，可把广场列表/卡片直接开成 Agent 窗口内的标签页（与对话并行，不切回工作区）。
- 宽会话新增 work status rail（工作状态卡片），会话 header 可开关并记住隐藏状态。
- Zen 面板补「新会话」按钮，历史预取并压缩，避免长会话打开卡顿。

### 2.4 ACP steering 与队列消息

运行中的会话可以中途修正方向，而不是等它跑完。

- 新增 Host `steer` 命令与 steering UI；队列消息面板显示排队内容，可编辑、撤回。
- 每轮生成 `ContextPlan`：本轮最少证据、可打开的源、预算、指纹；turn 级 CLI 依据 grant 校验，禁止越权读取。
- 与全局 Vault MCP 的权限模型分离，不复用。

### 2.5 fork、subagent、遥测与产出物

- **fork**：原生 ACP fork，从某一轮分叉出新会话；在会话里分屏时可选「新会话」而非复制。
- **subagent 卡片**：展示子代理调用与状态；角色预设可动态配置（不再写死）。
- **turn telemetry**：每轮 token / 耗时等元数据进入 UI 与会话记录。
- **artifact 卡片**：Agent 产出的文件按轮次做成卡片，带打开 / 定位等文件操作，并进入会话目录（toc）。
- 会话可保存为笔记、导出 Markdown、把会话窗口 pin 住；视觉引用可路由回它所属的会话。

### 2.6 输入框上下文（composer）

- `+` 菜单插入论文、文件、feed / 广场条目、Skill 与命令。
- `@` 把论文 / 资料逐篇加进同一条消息做多篇对比；回复中可定位的来源点一下跳回 PDF。
- `$` 选已安装 Skill，`/` 看当前 Agent 提供的命令。

### 2.7 精读与后台任务

- 侧栏论文项「精读论文并写入笔记」，可单独指定模型，也可开「入库后自动精读」；成功后标记已读并把速览写进笔记开头。
- 后台任务完成发系统通知，已完成的自动从任务栏收起（`src/lib/lifecycle/job-notifications.ts`、`src-tauri/capabilities/notifications.json`）。

---

## 三、PDF 阅读、批注与翻译

### 3.1 原文 / 译文 / 对照 三视图

主区与右栏的 PDF 都支持三种阅读视图：

- **译文**覆盖在原文页上；**对照**在同栏拆出同步滚动的译文面板，宽度不足时上下排列。
- 悬停一句时另一栏标出同一句，便于逐句核对。
- 逐页有「翻译本页」，阅读器有「全文翻译」；页边保留带标签的翻译阶段入口。

### 3.2 缺段补全与导出

- 从「原文」切到「译文」时自动补全缺译段落；仍有缺段时，黄色「部分译文」提示里可「补全」或「重新解析并翻译」。
- 打开已停在译文的论文只显示既有译文，不自动补全（需要切回原文再切译文触发）。
- 支持导出「译文 PDF」与「双语 PDF」；译文中的编号引文保留方括号，可悬停预览、点击跳转。

### 3.3 批注以版面元素为单位

- 「选择版面元素」可点选句子 / 段落 / 图表，连续点击多选并成组批注。
- 按住 `Alt` / `⌥` 拖拽可框选任意区域——扫描件、无文本层 PDF 也能批注。
- 注释内支持 `$…$` 行内公式与 `$$` 独立公式。
- 中键查看译文块的原文、中键按住临时看原页；批注显示可在「卡片」与「gutter 悬停图标」之间切换。
- 支持导出「带批注的 PDF」；书签写入 PDF 目录（可改名、排序、调层级）。

### 3.4 引用、图表与文献

- 正文引用 / 交叉引用点击跳转到参考文献、图、表、算法、公式，并能「返回跳转前」。
- 引文悬停看摘要（作者超过三位时滚动查看，箭头展开详情）；编号引用组（如 `[4–7]`）可逐条导入，识别出 DOI / arXiv 编号即可入库。
- 正文外链先显示完整地址，停留后变成可滚动、可点击的小窗预览；站外链接交给系统浏览器。
- 左上「参考文献」面板可筛选并「导入文库」；「解析」面板列出图表与公式条目直接跳页。

### 3.5 翻译服务与 PDF 缓存

- 翻译服务三档：内置免费、在线服务、自有 OpenAI 兼容 API（端点 / 模型 / Key + 高级参数 + 测试结果）。
- 「离线优先」查本机词典，未收录才交给翻译服务。
- 译文与翻译 PDF 默认写进论文文件夹，默认不参与同步；论文进回收站时清掉 reflow cache。
- 扫描件可「解析 PDF 正文」（OCR）；MinerU 云解析对 200 页以上任务自动拆分。
- 同期修的 PDF 底层问题：位图内存上限、idle 引擎回收、滚动卡顿、瓦片锐化、句子高亮交叉淡入。

### 3.6 实验性：智能高亮

`features/jev`（TypeSafe jEV 集成）+ `features/decision`（共享 SystemOne provider，凭据惰性读取）驱动前端 `use-pdf-smart-highlights.ts`，入口在设置「实验性」面板。

---

## 四、工作区、标签、布局与终端

### 4.1 标签、标签组与分屏

- 把标签拖到工作区边缘，出现分栏预览再松手即并排比较。
- 右键「新建标签组」，单击组名折叠 / 展开，双击改名。
- 「收进右侧栏」把内容移到右栏；右键「移动至新窗口」把论文或笔记放到另一块屏（论文移出时其笔记留在原工作台；右栏可单独开一个默认 Agent 小窗）。
- 重新打开同一知识库时恢复上次保存的标签与布局。

### 4.2 右栏成为第二工作区

- 标签旁 `+` 或 `⌘T` 在右栏开新标签（即使右栏已收起）：新建 Agent 会话、打开当前论文笔记（跟随主区）、搜索打开 PDF / Markdown / HTML。
- 拖动右栏标签排序，重启后保留；拖进主区即在落点分屏。
- 同一内容两侧只保留一份，未保存草稿先落盘再移动。

### 4.3 布局预设与沉浸阅读

- 标题栏「布局」在 Agent / 笔记 / 阅读之间一键切换；阅读布局会最大化当前面板，再选一次退出。
- PDF「沉浸阅读」隐藏侧栏与工具栏，`Esc` 恢复；`Shift+F11` 直接进入。

### 4.4 布局持久化改为 Host 主导

- 新增 host-backed layout store + IPC bindings + 单例窗口几何 + flush hooks：布局、子面板宽度、文件树状态统一由 Host 保存，写入前 flush。
- 目的：多窗口互抢布局、退出丢布局、跨窗口几何不一致。
- `src/lib/workspace/` 相应拆出 `identity`、`navigation`、`dock-transfer`、`agent-rail-surfaces` 等模块。

### 4.5 快速打开与命令面板

- `⌘P` 按标题 / 别名找论文、笔记、数据表，也能搜 Markdown 正文。
- `⇧⌘P` 按名称找操作（如「导出带批注的 PDF」）。
- 按住 `⌘` 显示窗口快捷键；快捷键可逐项修改与恢复默认；界面缩放支持 50–200%。

### 4.6 嵌入式终端

右栏可开基于真实 PTY 的终端（`features/terminal_session` + xterm.js）：

- 每个 rail 标签一个 PTY，读线程按 16 KB 块读取，约 1 MiB 有界队列做背压（`yes` 之类不会拖死 webview）。
- 提供 write / resize / kill 命令；会话状态留在 Host，拖动 Dockview 面板不会重启 shell。

---

## 五、内置浏览器与网页批注

### 5.1 技术选型：系统原生 WebView，不是 iframe / Electron

上游用 **wry 0.57** 在 Tauri 窗口里挂一个原生子 WebView，按 React 面板测出的矩形绝对定位；不打包 Chromium。

| 平台 | 引擎 | 接入方式 |
|---|---|---|
| macOS | WKWebView（系统 WebKit） | `WebViewBuilder::build_as_child`，`WKWebViewConfiguration` 复用 `WKWebsiteDataStore::nonPersistentDataStore` |
| Windows | WebView2（Edge Chromium） | `build_as_child` + 复用宿主窗口 `ICoreWebView2Environment`（共享应用可写数据目录，避免装在 Program Files 时初始化失败），并 `with_profile_name` 建独立 profile |
| Linux | WebKitGTK（`webkit2gtk` features `v2_40`） | 把 `WebKitWebView` 从临时 `gtk::Box` 摘出，`add_overlay` 到包住 `default_vbox` 的 `gtk::Overlay`，靠 `get-child-position` 信号定位（X11 与 Wayland 均不新建顶层窗口） |

运行时依赖系统组件（Windows 需 WebView2 运行时，Linux 需 WebKitGTK 2.40+）。非桌面平台调用直接返回 `Embedded browsing is available on desktop`。

### 5.2 与主 WebView 的隔离

- 每个页面 `with_incognito(true)`、`with_permission_handler(|| Deny)`、禁下载、禁 devtools。
- 每个窗口先建一个隐藏的「session anchor」WebView 承载私有站点数据；其余标签通过 `with_related_view`（Linux）/ 共享 data store（macOS）/ 同 profile + environment（Windows）挂到该上下文。
- 绝不复用应用主 WebView 的 cookie 与存储。

### 5.3 标签页生命周期

- `BrowserRegistry` 按窗口 label 分组；每个窗口最多 2 个活 WebView。
- 隐藏超过 10 分钟的标签 `dormantize`：销毁 WebView，保留 URL 与标题，下次显示重建；超预算时淘汰最久未激活的隐藏视图。
- 前端 `sidebar-browser-panel.tsx` 用 `getBoundingClientRect` 计算 bounds，在显示/隐藏、侧栏滑出、Dockview 拖动时同步（`flushSync` 保证时序）。

### 5.4 Cookie：Host 私有、钥匙串加密

- 读写走各平台原生 API（`NSHTTPCookieStore`、`ICoreWebView2CookieManager`、WebKit cookie manager），Cookie 结构不进入 IPC 类型，也不写日志。
- 落盘文件以 `AGCOOKIE\x01` 开头，用 `crypto_box::SalsaBox`（X25519 + XSalsa20-Poly1305）加密；密钥存系统凭据库（`keyring`，service `app.agentero.preview-cookies`，account `snapshot-key-v1`）。
- 快照损坏或换钥匙时拒绝覆盖，给出明确错误而不是静默重写。
- 导入支持 Cookie-Editor 导出的 JSON 与 Netscape 格式，上限 16 MiB / 20000 条；可按域名精确清除或全部清除。

### 5.5 网页批注与截图

- 注入初始化脚本 `sidebar_browser/selection.js`（`window.__agenteroBrowserPicker`）：悬停高亮、点击选元素、拖选文字、`Alt` / `⌘` 框选区域，`Esc` 退出。
- 选区结果经 `with_ipc_handler` 回传，限制 32 KB，校验请求 id 与导航代次；页面跳转或隐藏时取消请求。
- 选区下方写评论后「加入对话」插入输入框，提交才发送。
- 跨源 iframe 等无法直接选择的场景用原生截图兜底（`screenshot_native`：macOS 快照、Windows `CapturePreview`、Linux WebKit 截图），产出 PNG ≤ 16 MiB 的 `PromptImage`。

### 5.6 与 `agentero-web://` 代理的区别

`src-tauri/src/features/web/` 的 HTML 论文代理**不是**这套浏览器：它是 reqwest 代理 + 按论文 allowlist 剥离 `X-Frame-Options` / CSP 并注入 selection bridge，用来把跨源 HTML 论文嵌进主 WebView。两者共用「划词进对话」的产品语言，但技术栈不同，修改时不要混。

---

## 六、文献库、导入与发现

### 6.1 库视图与整理

- 默认卡片视图（可切表格并记忆选择），文件夹卡片叠放最多三张首页并显示论文总数。
- 文件夹感知导入：右键处即目标目录，对话框打开后换浏览位置也不改变目标。
- 拖卡片到文件夹卡片或路径栏上级目录移动论文，已选中的会一起移动，底部「撤销」恢复原位置。
- 批量选择后底部工具栏：加入对话、移动、复制、移到回收站。
- 表格视图自定义单选 / 文本列；标题旁「阅读热力」显示高亮 / 对话 / 翻译次数；「被引量 → 刷新被引量」按当前范围联网更新。
- 侧栏论文行可像文件夹一样展开，笔记可拖入或粘贴进论文行。

### 6.2 导入

- **魔棒**：多编号换行批量；粘贴一段对话或公开的 ChatGPT 分享链接自动扫描编号成清单；粘贴普通网页链接作为「网页论文」入库并保留可读快照（可右键「刷新网页快照」）。
- **OpenReview**：用登录会话 + Cloudflare / Turnstile 验证窗口下载 PDF。
- **网页归档**：导入网页时归档可读快照，抓取失败可重试。

### 6.3 AlphaXiv 集成

- 设置 → 通用 → 集成 填 API key 并「测试连接」；知识库菜单或右键「从 AlphaXiv 导入」按文件夹勾选批量导入（后台任务）。
- 文件夹名默认成为标签（可取消）；已在库里的论文不重复下载、不被搬动。
- 勾选「同时导入高亮和笔记」：可定位高亮进入 PDF，独立笔记 / 网页高亮 / 无法定位的高亮写入该论文笔记；补导不覆盖已改批注。
- 私有标注通过 `features/alphaxiv` 读取并映射。

### 6.4 发现

- 广场聚合 Cool Papers、ModelScope、Hugging Face、Papers with Code。
- **Hugging Face**：热门 / 每日 / 每周 / 每月榜单，已加载条目内可搜索、排序、「只看有 GitHub 仓库」，支持加载更多。
- **CCF 截稿**：按领域与级别筛选、会议名搜索、持久星标与过滤；在 Agent 窗口里作为标签页打开，对话继续运行不被切走。
- **发现引用我的新论文**：右键论文库，勾选候选导入。
- **EasyScholar**：可选展示哪些排名、按排名排序；库内日期格式可选。

### 6.5 元数据与引用

- 「重新分析版面」动作与截断 PDF 路径回退。
- 引用数刷新与回填（`#1303`）。
- BibTeX / BibLaTeX / RIS 导出（MCP 侧，需联网开关）。

---

## 七、笔记、证据、数据表与写作

### 7.1 笔记

- 笔记可就地改名，tab 上显示类型图标与所属论文名；rail tab 可直接切换论文笔记。
- Markdown 渲染改为 mdast 管线（修 `#1361`），笔记导出图片（修 `#1369`）。
- 可视化与源码互转保留双链、嵌入、提示框；公式支持 `$…$`、`$$…$$`、`\(…\)`、`\[…\]`（KaTeX，带 `\tag` 建议独立成段）。

### 7.2 批注即证据

- 批注菜单「复制双链」跳回原文，「复制嵌入」在笔记里直接渲染批注卡片。
- 批注显示模式可切「卡片 / gutter 悬停图标」。

### 7.3 科研数据表与实验记录

- 数据表：单选 / 数值（带单位）/ 日期字段、排序筛选、复制嵌入到任意笔记、导出 CSV。
- 实验记录：右键数据文件夹新建，自动生成同名笔记 + 数据表并打开，笔记内「目的 / 步骤 / 结果」结构，结果小节已嵌表格；记录可归档与恢复。
- core 另有 `features/research_table` + DuckDB 只读分析（单条只读 SQL、禁外部文件与网络、仅显式导出 Parquet），偏内部能力，文档未展开。

### 7.4 写作（LaTeX）

- 编译引擎创建后可随时切换（PDF 上方编译菜单直接切换并写回项目设置）。
- `features/rtex` 提供实时 LuaLaTeX 预览：常驻引擎、display list、后台 pass；每个项目根一个 Session，`rtex:event` 推到所属窗口，字体与图片字节走白名单读取。
- 源码 ↔ PDF 双向定位（源码工具栏「在 PDF 中定位」，双击 PDF 跳回源码）；问题面板给文件与行号，可看完整日志。
- 审阅评论：选中源码加评论、回复、标为已解决；可「加入对话」交给 Agent。
- GitHub 同步：项目设置连接仓库，手动 / 编译后 / 定时同步；设置存 `agentero.project.json`，上传带源码与附件、跳过编译产物；「历史」可比较与恢复。
- 插入引用：按标题 / 作者 / 年份 / DOI 检索论文库，插入引用命令并按需写入参考文献条目。

---

## 八、多设备与网络访问

### 8.1 同步

- 三种远端：对象存储（S3 兼容）、WebDAV、Git。
- 笔记、元数据、标注始终同步；PDF / 源码 / 支撑材料 / 译文在「同步范围」里选，译文默认关。
- **降级同步**：服务不支持标准同步方式时可开启，手动覆盖式写入；可能产生冲突副本，已删除文件可能重新出现（文档明确警告）。
- **只读镜像**：可配置镜像后端，CLI 可选后端并报告镜像 pass。
- 传输：并行 blob 下载 + resume cache；字节级进度与速度上报。
- 安全性契约：未完成对象同步时要求先恢复 binding 或显式断开，避免半同步状态破坏本地数据。
- 新增「无本地知识库直接恢复云端知识库」。

### 8.2 远程知识库（SSH）

- 知识库菜单「打开远程…」，填 `user@host` 或 `~/.ssh/config` 别名 + 远端绝对路径。
- 文件留在服务器，客户端在线读写，界面标「远程」；要使用 Agent 需在服务器安装并登录对应 Agent。

### 8.3 移动端访问

- 桌面端设置 → 移动端访问开启，移动端扫码或粘贴配对链接，核对设备与确认码，桌面端允许配对。
- 手机可搜索论文、看 PDF、保存笔记、调用桌面端 Agent；同一设置页可撤销设备。
- 前端 `src/components/mobile/*`（`mobile-app`、`mobile-agent-page`、papers/agents hooks、library filters）。

### 8.4 机构代理

- 设置 → 通用 → 机构代理：学校预设（含北大 WPN）、统一身份认证登录并自动保存会话、「测试」当前会话能否打开校内页面。
- **CARSI**：按出版商显示访问状态并静默重试；下载需要机构权限的论文时复用该会话。

---

## 九、远程实验与 Research Lab

### 9.1 服务器

- 设置 → 服务器 → 添加：可从 `~/.ssh/config` 选主机，也可填别名或 `user@host`。
- 补充默认工作目录、环境激活命令、数据集与用途说明（作为 Agent 选机依据）。
- 「刷新状态」检查连通性与 CPU / 内存 / 磁盘 / GPU 占用。
- 只走本地 SSH，远端不安装任何守护进程或 Agentero 组件；实验与服务器管理在 0.20.1 收进对话框。

### 9.2 实验与运行

- 两种实验：**计算实验**（远端执行命令、Git worktree 隔离改动、自动记录指标曲线）与**记录实验**（手工或 CSV）。
- 创建后生成：

```text
experiments/<experiment>/
├── campaign.json       # 目标、指标、服务器、预算
├── results.table.json  # 自动同步的结构化结果表
├── STUDY.md            # 实验笔记
└── runs/<run-id>/      # run.json、metrics.jsonl、RUN.md
```

- 新建运行时填服务器、GPU 数、工作目录、命令、是否立即启动；运行按状态分组（待审批 / 运行中 / 已完成），可批准、启动、终止、标记采纳或舍弃。
- 看板显示实时日志、最新指标、参数与最佳指标趋势；结果表自动汇总每次运行的指标。

### 9.3 Research Lab（0.20.1 统一）

- core `features/lab`：machines / campaigns / runs / metrics，纯 SSH 多机 runner，自动写入 `results.table.json`。
- 资源门控 + 排队 + Git worktree 隔离；实验数据与「数据」合并命名。
- CLI 入口：

```sh
agentero machine list --json
agentero campaign create "ViT Scaling" --metric val_acc --machine a100-prod
agentero run start --campaign vit-scaling --title "Cosine LR" --command "python train.py"
agentero run status run-0001 --refresh --json
```

---

## 十、CLI、MCP 与工程基建

### 10.1 CLI 重构为声明式 op 目录

- 命令定义从 clap derive 迁到 `crates/agentero-core/src/ops/cli.json`（参数、帮助、示例、行为），MCP 侧对应 `ops/mcp.json`。
- 执行层 `ops/execute/{analytics,annotations,catalog,documents,lab,tables,registry}.rs`；`cli/src/interface.rs` 提供 `Operation` / `Decode`，`cli/src/dispatch.rs` 统一派发。
- 现存命令族：`acp_wrap`、`desktop`、`doctor`、`export`、`feed`、`import`、`layout`、`mcp`、`open`、`paper`、`sync`、`translate`、`vault`。
- CLI 首次启动自动安装，也可 `brew tap poco-ai/agentero && brew install agentero`。

### 10.2 core 能力扩展

| 模块 | 作用 |
|---|---|
| `features/evidence` | 版本化科研来源：`paper_brief`、`paper_detail`、`search`、`read`、`relations`、`page_revision`，带 `execute_scoped` 授权 |
| `features/context` | 每个 ACP turn 的只读研究上下文：`ContextRequest` → `ContextPlan`（证据、可打开源、预算、指纹），turn 级 grant |
| `features/research_table` | 结构化结果表读写 |
| `features/analytics` | DuckDB 只读分析（单条只读 SQL，禁外部文件 / 网络，仅显式导出 Parquet） |
| `features/lab` | 纯 SSH 多机实验 |
| `features/sync` | 同步引擎（对象存储 / WebDAV / Git、镜像、降级） |
| `features/open_request` | 深链 / 第二实例 / CLI 请求文件打开 Vault 与 4 个 UI 动作 |

### 10.3 MCP

- 设置里开 MCP 服务器，复制 HTTP 地址 + 访问令牌配置到客户端。
- 读全文 / 修改知识库 / 联网三个开关默认关闭，按需开。
- 导出 BibTeX / BibLaTeX / RIS 需联网；筛选无结果返回空文本，不调用引文转换服务。
- `paper_export` 暴露在 online grant 之后。
- 支持 ChatGPT 隧道（隧道客户端 + 隧道 ID + Runtime API Key）与 `agentero mcp serve --vault ./research-vault`。

### 10.4 文档站与发布

- 旧 markdown 文档整套删除，换成 fumadocs 站点：`docs/app/*`、`docs/content/docs/usage/*`（getting-started、import-papers、library、discovery、read-and-organize、translate、agents、notes-and-tables、writing、workspace、vault、advanced、help），带截图/视频组件、API 搜索、sitemap、robots。
- 发布时通知落地页重建（`ci: notify landing site to rebuild on release publish`）。

### 10.5 平台与构建

- `agentero://open` 深链、CLI open-request 文件、裸目录 argv（访达快速操作 / Explorer 右键）三条打开通道，覆盖深链未注册与第二 GUI 进程的场景。
- 新增 `agentero://ui` 深链，但只承载 `open-paper` / `open-path` / `open-window` / `close-path` 四个动作。
- release profile 改 `strip = true` + `lto = true` + `codegen-units = 1`（此前 GUI 76 MB、headless CLI 31 MB 未 strip 未 LTO）。
- `tesseract-rs` 用 `poco-ai` fork 的 rev 打 patch，规避安全软件阻断构建脚本缓存复制。

### 10.6 一批社区修复（按类别）

- Markdown / frontmatter：缩进围栏、引号转义、UTF-8 转义引号、mdast 渲染重写。
- 引用与数学：KaTeX 宏归一、代码宏、`$` 在纯文本中的边界。
- BibTeX：值内百分号、连字符拼接空格、参考文献表 UTF-8。
- 编辑器与输入：CJK 相邻词数统计、IME 回车发送、TeX 列表回车续写与结束。
- 同一轮合并的交互性能：workspace、PDF 与 chat 交互改进。

---

## 十一、与本仓库契约的冲突

这一节是同步决策的直接依据。**不是建议「不要同步」，而是同步时哪些东西必须原样保住。**

| # | 上游现状 | 本仓库契约 | 处理原则 |
|---|---|---|---|
| 1 | 插件系统整体不存在：`crates/agentero-plugin-host`、`crates/agentero-plugin-service`、`src-tauri/src/integration/plugins`、`src/lib/plugins`、`plugins.json`、`docs/backend/plugins.md`、`docs/development/plugin-platform.md` 全部删除；workspace members 仅剩 `src-tauri`、`cli`、`agentero-core`、`agentero-mcp` | `AGENTS.md` 要求保留插件系统，上游删除/改写插件系统的提交不移植 | 冲突时先保住插件系统；上游对 core / broker 的重构要逐个 op 重新登记到 broker |
| 2 | `agentero ui` 命令族删除（`cli/src/commands/ui.rs` 不存在），前端 `data-ui-action` 计数为 0；替代物只有 `agentero://ui` 的 4 个动作 | 「UI 可脚本化」整条契约依赖 `agentero ui actions/click/fill/key` 与 `data-ui-action` | 上游 CLI 重构不能整包合并，需要在新的 op 目录里重建 `ui` 命令族与非桌面等价入口 |
| 3 | `docs/` 换成 fumadocs 站点，旧 `docs/frontend`、`docs/backend`、`docs/bug_fix`、`docs/test`、`docs/architecture.md` 全删 | `AGENTS.md` 文档地图与大量说明直接引用这些路径 | 文档体系替换需单独决策；不要因为合并代码而连带删除本仓库文档 |
| 4 | `crates/agentero-bridge`、`scripts/build-all.mjs`、`tablet/` 在上游不存在 | 本仓库依赖 bridge crate 与统一构建脚本 | 保留本地版本，不跟随删除 |
| 5 | CLI 调用模型变化（JSON op + `interface.rs`），不再逐命令 clap | 文档里大量 `cargo run -p agentero-cli -- vault list --json` 用法 | 迁移时保留向后兼容的常用命令，并同步文档 |
| 6 | 依赖层面 `@embedpdf/*` 2.14.4、React 19、Tauri 2 与本地一致 | — | 冲突主要在 Rust 侧结构与 CLI 接口，不在前端库版本 |

---

## 十二、同步建议与后续

### 12.1 建议的切分顺序

1. **低风险、可独立验证**：PDF 阅读与批注、翻译缺段补全、导出、解析面板跳转、引用悬停与文献面板。
2. **前端为主**：右栏第二工作区、标签组、布局预设、快速打开 / 命令面板、文献库卡片与文件夹、CCF 截稿、research-chart。
3. **需要 Host 配合**：host 化布局持久化、PTY 终端、OS 通知、内置浏览器、`agentero-web://` 代理。
4. **产品或基础设施级**：Agent 窗口与 ACP steering / fork / artifacts、同步引擎演进、远程实验与 lab、CLI/MCP 声明式重构。
5. **不随上游删除**：插件系统、`agentero ui` 命令族与 `data-ui-action`、`agentero-bridge`、`build-all.mjs`、`tablet/`、现有文档树。

### 12.2 每个切片的最低验证

- Rust 侧：`cargo test -p agentero-core`、`cargo test -p agentero -p agentero-plugin-host`、`cargo test -p agentero-cli -p agentero-mcp`；改动 IPC 时重新生成 `src/lib/core/bindings.ts` 并跑 `export_typescript_bindings` 与 `events_contract`。
- 前端侧：`pnpm typecheck`、`pnpm lint`、`pnpm deps:check`、相关 vitest。
- UI 行为：按「UI 可脚本化」用 `agentero ui` 驱动并截图；CLI 覆盖不到的真实指针交互才用 CUA。
- 内置浏览器这类平台相关代码：macOS / Windows / Linux 三端都要真机跑一遍，不能只看编译通过。

### 12.3 尚需上游侧确认的问题

- `agentero://ui` 是否会继续扩展动作集合（决定我们能否把它当成 `agentero ui` 的替代实现基础）。
- 同步的「降级模式」是否会在后续版本被默认禁用（影响我们是否把非 CAS 存储写进文档推荐）。
- `features/analytics`（DuckDB）是否计划对外暴露 CLI / MCP op。
- 实验 / lab 的数据目录是否会在后续版本迁移（当前 `experiments/<exp>/` 与 `results.table.json` 已被 CLI 依赖）。

---

## 附录 A：关键模块索引

| 能力 | 上游落点 |
|---|---|
| Agent 窗口 / 会话 / steering / artifacts | `src-tauri/src/features/agent`、`cli/src/commands/acp_wrap.rs`、`crates/agentero-core/src/features/context` |
| Agent 关联论文 | `crates/agentero-core/src/features/paper`、`src/lib/agent/*` |
| PDF 阅读 / 批注 / 翻译 | `src-tauri/src/features/pdf`、`src-tauri/src/features/translate`、`crates/agentero-core/src/features/{pdf,translate}`、`src/components/viewer/pdf/*` |
| 智能高亮 | `src-tauri/src/features/jev`、`src-tauri/src/features/decision`、`src/components/viewer/pdf/hooks/use-pdf-smart-highlights.ts` |
| 布局持久化 | `src-tauri`（layout store + bindings）、`src/lib/workspace/*` |
| 终端 | `src-tauri/src/features/terminal_session` |
| 内置浏览器 | `src-tauri/src/app/sidebar_browser.rs` 与 `sidebar_browser/*`、`src/components/shell/sidebar-browser-*.tsx` |
| 网页论文代理 | `src-tauri/src/features/web/*` |
| 文献库 / 导入 / 发现 | `src/components/library/*`、`src-tauri/src/features/paper`、`crates/agentero-core/src/features/{paper,vault}` |
| 笔记 / 数据表 | `src-tauri/src/features/markdown`、`crates/agentero-core/src/features/{markdown,research_table}` |
| 写作 / LaTeX | `src-tauri/src/features/{writing,compile,rtex}` |
| 同步 | `crates/agentero-core/src/features/sync`、`cli/src/commands/sync*` |
| 远程 Vault / 打开请求 | `crates/agentero-core/src/features/open_request`、`src-tauri/src/features/vault` |
| 远程实验 / Lab | `src-tauri/src/features/experiments`、`crates/agentero-core/src/features/lab`、`ops/execute/lab.rs` |
| CLI / MCP op 目录 | `crates/agentero-core/src/ops/{cli.json,mcp.json,catalog.rs,execute/*}`、`cli/src/{interface,dispatch}.rs`、`crates/agentero-mcp/src/*` |
| 文档站 | `docs/app/*`、`docs/content/docs/usage/*` |

## 附录 B：主要 PR 索引

按版本归组的合并 PR（标题即上游 commit 主题，便于对照 `git log --merges` 复核）：

- **v0.18.0**：`#1229` 引文预览作者披露、`#1210` HF 每日论文、`#1209` CLI/MCP 重构、`#1200` ACP plan mode、`#1198` PDF 选区对话快捷键、`#1195` 工具栏与翻译重叠、`#1184` 翻译重开、`#1182` PDF 滚动条、`#1181` 工作区本地 PDF、`#1201/1202/1203/1208` PDF 高亮 / 元数据状态 / 附件显示 / 批注数学、`#1219` 参考文献 arXiv。
- **v0.18.1**：`#1232` PKU WPN、`#1221` WebDAV 降级同步。
- **v0.18.3**：`#1261` PKU WPN 登录、`#1256` 广场 HF trending、`#1254` 角标目标、`#1253` 图片 alt、`#1252` Agent 链接端口、`#1248` 笔记阅读位置、`#1245` OCR MSVC release、`#1224` 补充材料预览。
- **v0.19.0**：`#1275` 侧栏滚动、`#1269` PDF idle 引擎回收、`#1263` OCR 构建。
- **v0.19.2**：`#1286` Windows 打开目录、`#1280` S3 降级同步、`#1279` 布局证据去重。
- **v0.19.4**：`#1325` 引用导入文件夹宽度、`feat/carsi`、`#1311` OSS 修复、`#1300` PDF 标记按源 PDF 归属、`#1310` Android 库过滤 PDF、`#1305` EasyScholar 排序、`#1307` Android 状态栏内边距、`#1302` 库日期格式。
- **v0.19.5**：`#1346` 布局持久化重构、`#1349` IME 回车发送、`#1347` PDF 滚动卡顿、`#1328` 库标签选择器、`#1314` 远程实验。
- **v0.20.1**：`#1359` core 工作流重构、`#1348` MCP 论文导出、`#1355` 数学宏归一、`#1356` CJK 词数、`#1354/1357/1350/1352` frontmatter 与 BibTeX 修复、`#1358` UTF-8 转义、`#1363` KaTeX 任务、`#1364/1353` 侧栏笔记改名与恢复、`#1329` 性能与布局重分析。
- **v0.20.2**：`#1373` CCF 截稿星标、`#1375` 笔记 mdast、`#1377` 笔记导出图片。
