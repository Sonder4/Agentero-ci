# Agent 面板

输入框的 DOM 序列化、光标定位和 chip 构造集中在 `components/agent/composer/composer-inline-dom.ts`；`composer-inline-input.tsx` 保留 React 生命周期、IME 与输入事件处理，快捷菜单复用同一 skill 显示名规范化函数。

结构化提问复用 shadcn Questionnaire：原生 radio/checkbox 与上游导航管理答案、必填校验和焦点，选中答案后用 Next / Submit 确认，可选题用 Skip 跳过。业务只负责有序答案回传、提交失败恢复和折叠；取消与 ACP elicitation/tool 路由仍由 `AgentAskUserSurface` 管理。图片预览统一复用 Attachment + Dialog。明确的 execute 工具显示 Terminal Trace；不满足严格输入输出结构时保留通用工具卡。

BYOA：连接本机（或远程）ACP Agent。Host 协议见 [../backend/agent.md](../backend/agent.md)。

已注册但探测失败的 Agent 仍列在 Agent / 默认 Agent 选择器中，并标记「需要修复」；不会静默换成其它 Agent。设置中变更默认 Agent 后，下次新建对话使用新的默认值，已有对话保持所属 Agent。模型选择以显式用户偏好为准，点击当前显示的模型也会保存；未显式选择时跟随 ACP 的实际 current model，不保留过时显示。发送使用已保存的选择，切换失败显示错误而不继续使用旧模型。

终端工具折叠标题只缩短可执行文件的路径，保留命令参数；展开后显示完整命令、工作目录与输出。文件 diff 来自 ACP 的标准 Diff 内容；Shell 写文件没有提供 Diff 时不伪造修改前内容。

## UI 分层

```text
shadcn/ui primitives → agent/ 应用组合与 rendering/ 科研渲染
  → AgentPanel 状态机
  → invoke agent_* + 订阅 agent:* 事件
```

流式：`agent:stream`（message | thought）→ 完成 / 失败事件。写 NOTES 后统一 Diff（Keep / Revert）。

行内引用标签使用 `secondary` 按钮配套的背景与前景色，不覆盖为 `muted-foreground`，避免 Twitter 等主题下文字与背景同色。订阅正文复用同一渲染器。

**行内 citation pill / 统一跳转**：Agent 按格式输出 `[label](papers/…/<id>.pdf#section|figure|page=…)` 或 `[[papers/…/NOTES]]`。路径含空格时写成 `%20`，或用 CommonMark 尖括号包住目标（`[p.4](<papers/Quantum Error Correcting/…pdf#page=4>)`）。`prepareAgentMessageMarkdown` 会给 vault 相对 href 加 `./` 前缀，并把尖括号目标改成 `./` + 百分号编码——Streamdown 内置 rehype-harden 只把 `/` `./` `../` 当相对路径，裸 `papers/…` 或带空格的 href 会被标成 Blocked。点击时 `cleanCitationHref` 剥掉 `./`，再对路径和 fragment 做 `decodeURIComponent`，然后按 vault 相对路径打开。`MessageResponse` / `ReasoningContent` 把 `<a>` 渲成同一 citation pill：`http(s)` 开系统浏览器，vault 路径走 `openCitation`。裸 `papers/…#page|section|figure=…` 也会补成链接。`.tex` href 回退到同论文 `{id}.pdf`。残留 status tag / `blocked` 标签有显示兜底。约定不加外层 `([…])`，不用文末 `## Sources`。Host 解析：`#figure=N` 在 caption 任意位置匹配 `Fig./Figure N`（避免 OCR 把标签挤到标题中间）；`#section=N` 同时认阿拉伯与 IEEE 罗马章节号（如 `3` ↔ `III.`），并抬高短数字的相似度门槛以免误命中页眉噪声。`#formula=N` 解析编号公式；OpenUI `FigureRef` 的 kind 也统一为 `formula`（显示文案仍是 Equation），不再接受 `#equation=`。侧栏索引没有 formula 项时回退到 `layout.json` 公式文本里的 `\tag{N}`。解析失败 Toast 按 fragment 类型短提示（如「找不到 Figure：…#figure=7」）并带上 source。跳转成功后用黄色半透明高亮块闪一下目标区域（约 1.6s 淡出消失），目的是引起注意；section 标题按 header bbox 高亮，段落按 paragraph bbox 高亮，目标区域按 bbox 滚进视口。Figures 侧栏选中仍用 kind 色描边（常驻）。

章节与段落引用也支持 `[label](papers/<id>/<id>.pdf#2.1)`、`[label](papers/<id>/<id>.pdf#2.1#p3)` 和同格式的 PDF 双链。Agent 应先用 `agentero layout list <paper> --kind paragraph --json` 查询真实锚点，再引用返回的 `anchor`；`p3` 是章节内的正文块序号，子章节独立计数。聊天、普通 Markdown 链接与双链使用同一个解析器；缺少解析、目标不存在或有歧义时报告失败。Markdown 的 `#标题` 与 PDF 的编号章节分别解释。

## Zen 对话工作区

整页的多会话 Agent 工作面。入口是文件树里的 **Agent 根节点**：单击行标签在中间 Dockview 打开虚拟标签（`agentero:zen`），可以和论文分屏；行首展开箭头仍只展开 `AGENTS.md` / 技能。

- **按 harness 分组、按 session 成行**：左栏按可用的 Harness 分区，分区标题沿用文件树行样式（Agent 图标 + 名称；悬停时图标原位换成展开箭头，行内出现 `+` 为该 harness 新建会话），点击折叠 / 展开。分区内每行就是一个 Session，缩进一级（`TREE_ROW_INSET_PX + TREE_ROW_INDENT_STEP_PX`）、复用文件树行状态（`tree-row-styles.ts`：悬停 `sidebar-accent/80`，选中 `sidebar-primary/75` + 反色文字），已打开的槽会话与 ACP 历史会话（`session/list`，排除后台工作流与已删除项）按最近使用时间排在一起、地位相同。点任意一行都在右侧显示该 Session，其他 Session 保持打开并继续接收流；历史项在**新槽**中载入（已打开则只聚焦），关闭某一行只移除该 Session，槽里最后一个 Session 关掉才回收整个槽。顶部整行的「New Session」按钮在**当前激活的 harness** 下新建会话；历史在 Zen 可见时自动拉取（打开 Zen、Harness 注册表变化）。
- **会话载入态**：从列表点开一个 Session 时不显示空态建议——排队中的历史项先渲染恢复 Shimmer，真正开始 `session/load` 后由 `hydratingSessionId` 接管同一个骨架屏；建议只在 `draft`（新建对话）里出现。载入不再依赖历史探针是否成功：没有本地 transcript 就直接走 `session/load`，探针失败也不会退化成空对话；Agent 回放为空时插入「该会话没有可回放的消息」系统行。排队项只在载入真正开始后才清除，Agent 还没解析出来或当前有回合在跑时保留并重试。
- **历史列表与 ACP 开销**：`session/list` / `session/load` 每次都会另起一个 ACP 进程并 `initialize`，所以左栏只由 Zen 自己按 harness 并行拉一次历史，结果按 vault 缓存 30s（切走再回到 Zen 不重复拉取，注册表变化时缓存失效并重拉）；槽内面板用 `suppressHistoryImport` 跳过自己的 `session/list` 与历史导入，打开一个会话只付一次 `session/load` 的启动 + 回放成本。
- **会话槽**：每个槽是一块独立的对话面，所有槽同时挂载、只隐藏非当前槽，因此后台槽继续接收流事件；关闭 Zen 标签页会取消所有槽里运行中的回合并清空槽列表（`lib/agent/zen-store.ts`）。
- **独立 store**：每个槽由 `createAgentSessionStore()` 拥有一份会话 store，经 `AgentSessionScopeContext` 注入；右侧栏仍用共享的 `agentSessionStore`。槽内可各自换 Harness / 模型，规则与侧栏一致（有运行中会话时不能换 Harness）；历史弹层从 ACP `session/list` 读取，打开的会话载入当前槽。
- **从侧栏接管**：打开 Zen 时收起右侧栏；若还没有槽，用右侧栏当前 `sessions` / `activeTabId` / `draftLines` 与选中的 Agent 创建第一个槽，并把侧栏 composer 的当前草稿复制到该槽的存储命名空间。侧栏 store 不清空，重新展开仍可看到原对话；PDF 视觉批注产生的 pin 会话不接管。两边同时收到同一会话的流事件时各写各的 store（都按 `sessionId` 认领），因此不会互相污染；权限 / elicitation / ask-user 请求按 request id 只让最先收到的那一面显示（`lib/agent/interactive-claims.ts`），overlay id 带 scope 后缀，避免两面各弹一次。
- **草稿隔离**：composer 草稿 key 带 scope 前缀（`zen:<slotId>`）。**应用级输入跟随可见的对话面**：右侧栏在显示 Agent 页时优先；否则打开的 Zen 由当前激活槽接收「添加到对话」、钉选划词（`⇧⌘L`）与外部预填 prompt（`lib/agent/chat-input-surface.ts`），并自动把 Zen 标签提到前台。PDF 视觉批注草稿与 `agentChromeStore` 写入仍只由右侧栏处理；跨窗口 handoff 不影响槽。
- **原生拖入图片**：`ComposerDropTarget` 用自身元素所在的 `[data-composer-drop-shell]` / `[data-agent-panel]` 做命中测试，不再取页面第一个 composer，因此每个槽都能接住 Finder 拖入的图片。
- **整页留白**：Zen 的 `AgentPanel` 以 `wide` 模式渲染，消息列和输入框左右各留 20px（`lg` 及以上 40px）内边距，避免整页宽度下正文和 composer 贴边；右侧栏保持原来的紧凑边距。
- **默认上下文**：Zen 本身不是文档焦点，Agent 默认上下文不含它（可用 `@` 显式加文件）。

## 面板行为

新建会话（`agent.session.new`）从空白 transcript 和新的 provider session 开始；已用过的暖会话不能作为 New。
首轮还在生成时，历史记录也保留本地 runtime id 与 provider id 的绑定。打开历史继续使用 provider id；
删除会先取消运行中的回合，再以最新 provider id 持久隐藏，重启后原生历史不会把它重新导入。用户的 Agent 原生会话文件保持不变。

历史行及其操作可直接由 CLI 触发，无需悬停：`agent.session.open:<rowKey>`、`agent.session.rename:<rowKey>`、`agent.session.delete:<rowKey>`；`rowKey` 为既有会话行 `id` 的 `encodeURIComponent`，不要用标题或列表序号推算。重命名弹窗使用 `agent.session.rename.input` / `.save` / `.cancel`，删除确认使用 `agent.session.delete.confirm` / `.cancel`。图标保持鼠标悬停显现，行内有焦点时也显示，触屏常显；命中区域不随透明度关闭。重命名后的行名称和删除后消失的行可用 `ui actions` 观察。操作失败走 `notifyError` 并写 `agent_session_rename` / `agent_session_delete` 日志，不记录标题正文。Zen 左侧树是打开/关闭槽的独立列表，关闭槽不等于删除会话；这里的 ID 对应 Agent 面板里的历史弹层。

- **弹出到功能窗**：Agent 面板卸载不退订事件，也不拒绝尚未回答的权限。主窗口把 Agent 交到新开的功能窗时，只在功能窗 ready 之后发一次 `agent:session-handoff` 快照。交接是这次快照被 ack 之后才 rebind。聊天行是第一帧；未发送的 composer（文本、mention、图片、视觉引用）、冻结的队列，以及尚未回答的 permission / elicitation / ask-user request id 都在这份 payload 里，因为两个 webview 不共用 localStorage。功能窗应用快照后回 ack，源窗口收到 ack 才把正在跑的 Host 事件改发到功能窗；在那之前事件仍发给源窗口。功能窗已经开着时不发送、也不用这份快照盖掉它。没收到 ack 就不算交接完成。
  - **失败路径**：ack 到了但 `agentRebindEventWindow` reject 时，`beginAgentSessionHandoff`（`src/lib/shell/workspace-broadcast.ts`）只把 phase 退回 `snapshot-sent`，不弹 Toast，也不主动重试。功能窗对每份快照只 ack 一次（`applyAgentSessionHandoffOnce`），因此 Host 事件实际一直留在源窗口。
  - **监听泄漏**：功能窗始终没发 ready 或 ack 时，交接监听会留到本次会话结束。`openFeatureWindow`（`src/lib/shell/feature-window.ts`）只在 `featureWindowOpen` 返回错误或抛异常时调用 stop，监听只有在 rebind 成功后才会自行退订。

- **Dsh 重启历史**：官方 ACP 桥仅支持 `session/resume` 时，本机历史从
  Dsh 标准落盘日志只读恢复；后台标题补全和点击历史项共用该路径。已有日志
  完整时可恢复文字、推理、工具记录，标题缺失时回退首条用户消息；  不会再向
  不支持的桥发送 `session/load`。

- **Pi 项目信任提示**：选中 Pi 且当前本地 Vault 需要信任却未信任时，输入框上方
  显示一条可关闭提示。点击「信任此 Vault」调用 Host 写入 `~/.pi/agent/trust.json`
  （合并已有条目，不改全局 `settings.json`）；成功后提示消失，Host 同时丢弃该 agent
  的 warm 连接，使下一轮以新进程加载 `.agents/skills` / `.pi/*` 项目资源（续聊的会话经 `session/load` 重新读取），并立即重新
  warm 一次，让 `/` 里的技能命令马上可用。提示可见时每 5 秒重探一次、窗口重新获焦时
  也重探，因此信任是在 pi 自己的 TUI 里授予的也能自动收起（Host 侧的 warm key 同样
  会随信任决策失效，下一轮冷启动）。提示按 agent + Vault 记住当前面板内的关闭；有
  运行中会话时按钮禁用，避免续用旧的 Agent 进程。远程 Vault 不显示该提示。文案在
  `agent.json` 的 `piTrust`。
- **ACP 通知**：面板用 Toast 显示提供方的实时信息、警告和错误，不将其写入回答。旧 Codex 的指令预算告警保留专用提示；普通 `Warning:` 文本不做过滤。

- 空态建议 chips → workflow：`summary` / `qa` / `related_work`。
- **Agent 切换器列表**：App 启动即 `scanCatalog` + soft-probe（`prefetchAgentCatalog`，不依赖侧栏挂载）；面板挂载与 vault 变化时再 `listAgents + scanCatalog` 刷新。Settings 探测 / 安装 / 卸载 / 改默认会改 registry，Host 广播 `agent:registry-changed`（已纳入 lifecycle typed bus，见 [../architecture.md](../architecture.md) 的「生命周期」），面板经 `lifecycle.on` 防抖刷新——面板常驻不卸载，否则探测成功后切换器仍是旧列表。catalog 项仅 `acpStatus === "ready"`（ACP 握手成功）才显示，不可用项直接隐藏而非置灰。
- **当前论文默认 context**（可 X 移除）；`@` 提及或文件树拖入 → 在输入正文光标处插入行内 mention chip（见下）。写作界面改为当前打开的稿件文件。空对话在写作时换成续写、收紧、检查论证和从文库起草引用，这些是普通提问，不走阅读工作流。
- **选区上下文**：划词本身**不会**进入对话。划词工具栏顺序为 **翻译 → 复制（图标，成功后原地换成对勾，不弹 toast）→ 加入对话（`⇧⌘L`）（下拉含快速对话 `⌘K`）**。**加入对话** / 默认 `⇧⌘L` 直接把选区固定成输入框里的行内引用块并打开 Agent、聚焦输入框（文件树 / 文库「添加到对话」、视觉批注和已保存的文字批注「加入侧边栏对话」同样聚焦，`presentAgentComposer`），不经过批注框；**快速对话** / `⌘K` 打开页内 Ask 浮层，不写入 composer。`⌘L` 始终开关侧栏；无选区时 `⇧⌘L` 打开并聚焦 Agent。快捷键可在设置中修改。聚焦走 `src/lib/agent/composer-focus.ts`。发送时，文字批注和视觉批注按在正文里的出现顺序共用编号：所在位置写成 `[Annotation N]`，文末追加同一编号的 `## Annotation N`。文字批注的条目仍是 `Selected text from {path} (page N):`（PDF）或 `Selected text from {path} (lines A-B):`（CodeMirror 纯文本/代码划词，以及 Plate Markdown 笔记划词——源码行号由 `serializeBlocksAsMarkdown` 前缀计数 + frontmatter 偏移得出，与磁盘行一致；算不出时省略行号）+ `> 引用`；视觉批注的条目是页码和备注，裁剪图按这些视觉批注的编号顺序附上。chip 标签同样为 `文件名 A-B行`（`composer.selectionChipWithLine(s)`）。笔记块六点菜单「加入会话」序列化当前块（多选时为整组）并走同一条固定路径。选区与块引用插在输入框当前光标之后，与前后文字同一行内联（这一行放不下时整块换行），最大宽度省略。Backspace / Delete 整块删除；悬停查看原文：PDF 原文沿用笔记嵌入的高亮色，有译文时一并显示，引文可以框选；删除也在卡片里。悬浮卡片右缘停在窗口内侧；单击不移除。随该轮消费清空；不落 localStorage，超长截断 4000 字符。Store：`src/lib/agent/selection-store.ts`（`active` 仅作 ⇧⌘L 暂存，不展示、不发送）。实现：`src/lib/markdown/selection-source-lines.ts`。
- **批注与引用块**：选区 token 直接写入对话草稿，插在当前光标之后，并在正文输入区渲染为行内引用块。悬停引用块查看该条原文和来源：PDF 原文沿用笔记嵌入的高亮色，有译文时一并显示，引文可以框选，删除也在卡片里。悬浮卡片右缘停在窗口内侧；单击引用块不移除。输入框上方不再显示批注计数。仅有引用块时不显示空态占位。删除同步清除该条引用的原文临时高亮、浏览器选区和临时锚点，不影响其他选区。选区 chip 不再提供批注输入，也不在原文旁画编号角标；PDF 高亮 / 视觉批注自带的备注仍通过「加入侧边栏对话」随引用一起发送。DOM Range / PDF 页面几何仅作为窗口内临时锚点，不写入提示词。Markdown / 聊天引用另存原文和前后邻近文字，点击来源路径可打开并定位原文。原文改变或匹配含糊时提示定位失败，仍保留原始引用。聊天同时保留 provider 会话标识和消息 ID，PDF 按页码、归一化区域复用已有引用跳转。
- **发送后保留引用**：本地 `ChatLine.selections` 保存本轮引用快照，用户消息可展开查看原文、批注及来源定位；复制、编辑后重发、非 resume 模型的本地上下文回放均带上对应引用。提示词在引用所在位置写入 `[Annotation N]`，文末按同一编号附上原文，并明确引文是参考资料、批注只针对其对应原文。此验证覆盖数据与提示词，不等于保证模型逐条回答。应用重启或 ACP 远端 `session/load` 不保证恢复这些本地字段，尚未引入永久批注存储；PDF 文件被替换后的几何有效性仍需重新确认。回看时若消息正文里仍有发送时的附录或 Host 上下文快照，`[Annotation N]` 下方展示该快照；没有快照则保持编号，不编造内容。
- **PDF 选区 → 对话卡片**：来自 PDF 且带页内几何（`rects` + `paperAbsPath`）的选区，在 **Agent 发送该轮** 时写入 `kind: ask` 对话线程（`anchor.quote` = 选中原文，`messages[]` = 用户问题 + Agent 回复）。页边针与浮层为**提问对话卡**（MessageSquare），**不是**视觉批注 `agent-trace`。Markdown 选区或缺少几何时仍只作对话引用，不落盘。
- **Quick Chat 与侧边栏上下文**：两条入口把选区、当前论文和 `@` 提及交给同一个 Host 解析器（`src/lib/agent/context-request.ts`），不再各自把论文路径或引文拼进 prompt。Prompt 里只有 paper ref、标题、页/章节和引文。本地会话可以按 metadata → 章节/页继续读；工具返回的来源显示在回复下方，点击沿用引用跳转。远程会话会标明无法继续展开。广场和网页划词不进这层。见 [backend/context.md](../backend/context.md)。
- **图片附件**：Composer 支持粘贴 / 点选 / 从 Finder、预览或其它 App 窗口拖入图片（`image/*` 与 macOS image UTI，最多 8 张、单张 ≤ 10 MiB）。拖入图片且指针在 Agent 面板/输入框上时显示虚线 overlay；能判定为非图片（`.md` / PDF）或**文件树内部拖拽**则不显示、不抢落点。窗口 `dragDropEnabled: false`，走 HTML5（Windows 上 Tauri 原生拖放会吞掉 HTML5）；`FileList` 有数据时直接附加，否则按路径读盘。不抢成 `@` 路径 chip。提交时转为 ACP `ContentBlock::Image`（与 PDF 视觉批注同一 `runOnce.images` 通路）；会话气泡以缩略 chip 展示，纯图消息无文字气泡。contenteditable 输入框从剪贴板 `items` / `files` 读取图片并交给同一附件校验；无文件时才走纯文本粘贴。图片仅会话本地保留，不随 `session/load` 历史回放。工具：`src/lib/agent/prompt-image.ts`。
- `@`：空时优先最近路径与浅层目录；› 进入子目录；论文标签与 `paperTreeLabelMode` 一致。输入标题关键词还可命中**广场条目**（arXiv Daily 当日推荐 + Feeds 最近 60 条，虚拟路径 `agentero:plaza/…`，图标与广场来源一致）；空 `@` 不罗列广场条目，仅以最近使用出现，文件夹钻取也不含。选中后同为行内 mention chip（显示截断标题）。发送时广场条目不进"读取知识库文件"路径列表，而是把标题 / 来源 / URL / 摘要展开进 prompt（Feeds 摘要超过 600 字截断并在 prompt 里标注，其余读原文 URL）；广场条目的「加入对话」与列表卡拖拽写的是同一个虚拟路径，所以同样不进读取列表；这类 chip 点击打开 Plaza 对应条目（Feeds 直接进详情页），hover 出预览卡（摘要保留段落/列表结构，走 `MessageResponse` 渲染；卡内文字可框选，框选不关卡片），删除走卡片按钮或 Backspace；Vault 路径的 mention chip 点击同样打开对应文件 / 论文（目录则定位到 Library），所有 mention chip 都不再点击删除；**带 arXiv 链接的条目还会在发送前由 Host 准备全文**：PDF 下载到 Vault 之外的 `<cache>/agentero/plaza-scratch/{id}/` 并用与入库相同的 liteparse 管线转成 `PAPER.md`，prompt 中给出该只读副本的绝对路径 + "不要下载论文 / 不要写入 Vault"的硬指令——Agent 读全文无需入库（未准备成功时降级为仅摘要；条目已过期时降级为不可用提示行，均不静默丢弃）。准备限时 60s、串行下载、论文不可变可复用，缓存总量 500 MB 按 LRU 淘汰（流式下载，单篇上限 100 MB，超限即中断清理；并发准备经互斥串行）；设置 → 关于提供"论文全文缓存"清除入口（`plaza_scratch_*` 命令）。另有一个**整体引用**条目「今日推荐（N 篇）」：空 `@` 常驻一行，发送时展开为全部当日推荐的编号摘要目录（`[n] arxivId · 标题 · 摘要`，约 30–40 KB）并注入两步编排指令——Agent 先仅凭摘要筛选；需深读时在回复首行输出 `NEED_FULLTEXT <id>…`（≤3 篇）并停止，前端检测到标记后自动准备全文并发送续轮，用户从提问到最终报告无需手动操作；模型不输出标记则直接出报告（优雅降级）。聚焦广场 tab **不会**把集合挂成默认上下文（避免开页即注入全部摘要），plaza 上下文只经显式 `@` 触发。工具：`src/lib/agent/plaza-mention.ts`（虚拟路径 + 注册表 + prompt 展开 + NEED_FULLTEXT 解析）、`hooks/use-plaza-mention-source.ts`（数据加载，静默失败）、`src/lib/agent/plaza-scratch.ts`（全文准备）、Host `crates/agentero-core/src/features/paper/discovery/scratch.rs`。`@`、`$` 与 `/` 候选菜单由 viewport 碰撞处理定位，空间不足时翻转并在可用高度内滚动。
- ACP `plan` 事件使用 AI Elements `Plan` / `PlanStep` 展示，可折叠查看步骤；步骤状态由图标、完成态和无障碍文案表达。
- ACP tool 更新按 `toolCallId` 回写所属 Agent 消息，即使 completion 晚于回合结束也能修正原卡片；回合完成、失败或取消时，仍为 pending / in-progress 的卡片先收敛为 failed，避免永久 spinner。迟到的内容和 completed / failed 状态仍可更新原卡片，pending / in-progress 不会让已结束回合重新转圈。回合进行中默认沿用紧凑流式样式：顶部一行显示最新思考文本 / 工具标题 / 阶段 + 耗时，正文只显示回答文本。点击该行展开为同步输出视图，reasoning / plan / tool / text 按顺序实时渲染；思考块默认折叠，可单独展开。再次点击该行折叠回单行视图，展开状态随虚拟化行提升到 `ChatTranscript` 保存。
- ACP 结构化提问工具会解析为 AI Elements `Tool` 内的可选回答；完成选择后以正常的下一用户轮提交，并继续同一 ACP 会话。支持多 harness 的 rawInput 形状（见下表）。
- 运行中可继续输入 → Queue waitlist（「等待发送」）；标题保持简洁，条目等宽并可单独移除；Esc / 停止中止。队列排在输入壳**上方**的正常文档流里（不绝对定位遮挡输入框）；可调高度只作用在输入壳本身，队列另占一行高度。紧凑模式下队列自身也会收紧 padding。
- **中途 steer（立即发送）**：只有 `AgentDescriptor.supportsSteering` 为真、当前 turn 正在运行、且 Host 已通过 `agent:status`（`phase = steering`、`detail = ready`）声明可 steer 时，`canSteerCurrentRun` 才成立；turn 结束、取消、失败（`closed`）立即收起按钮。输入框右侧的发送图标（`data-ui-action="agent.composer.steer"`）与队列条目上的同图标是同一动作：只把**纯文本**经 `agent_steer_run` 送进正在跑的 turn，不新建消息轮。带 `@` 提及、`$skill`、`/` ACP 命令（含 `/fork`）、选区、视觉批注或图片的草稿不显示 steer，改走正常提交/排队。`outcome` 为 `injected` 时把该用户消息按时间顺序插进对话：当前助手气泡还没有输出就插在它前面；已有输出则冻结该气泡并在用户消息下方新开一个 continuation 气泡，后续流式内容只进 continuation，完成时不会用整轮 `content` / `reasoning` 回填出重复段落，空的 continuation 会被丢弃。`promptRequired`（turn 刚好结束 / 通道未绑定）时把草稿退回普通队列，`failed` 用 `notifyError` 提示并保留草稿。写入前先 flush 该 session 的流式缓冲，避免注入点被滞后 chunk 打乱。
- **队列编辑 / 撤回 / 顺序**：队列卡片与输入壳同色、同圆角（`rounded-2xl`），整行标题可折叠（`data-ui-action="agent.queue.toggle"`）；每行仅悬停或聚焦时出现操作：立即发送（`agent.queue.steer`）、编辑（`agent.queue.edit` → 行内输入 `agent.queue.editInput`，`agent.queue.save` / `agent.queue.cancelEdit`，Enter 保存、Esc 取消、IME 组合中不提交）、移除（`agent.queue.remove`）。编辑保留原有 `@` / `$` / `/` chip（只换纯文本部分），空文本但仍有附件/视觉批注的行仍可保存。顺序即数组顺序：drain 只取队首，steer 成功后从队列移除该条；撤回按 id 过滤，不打乱其余条目。

- **产物卡片（artifacts）**：完成的助手气泡在 sources 下方渲染 `line.artifacts`，每条一张卡片（`src/components/agent/artifact-card.tsx`）。卡片按扩展名给图标着色（PDF / 图片 / HTML / Markdown / 代码 / TeX·Bib），显示标题或文件名 + 类型两行；点击卡片在工作区打开该 Vault 相对路径（`openVaultRel`，PDF 走 PDF 视图）。右侧「⋯」菜单：用默认应用打开（`path_open_default`，绝对路径）、在工作区打开、在文件管理器显示、复制相对路径 / 绝对路径；失败统一 `notifyError` 并写日志。卡片来自 `agent:completed.artifacts`；`session/load` 恢复历史时由 Host receipts 回填同一字段。控件 ID：`agent.artifact.open`、`agent.artifact.actions`、`agent.artifact.openDefault`、`agent.artifact.openInWorkspace`、`agent.artifact.reveal`、`agent.artifact.copyRelativePath`、`agent.artifact.copyAbsolutePath`。
- **输入区**：标题栏显示会话标题和历史、新建会话等操作。一个圆角输入框容纳当前文件、图片、技能与选区提示。底部「＋」打开文件或论文引用、图片、技能；TeX 项目另外可附加当前错误：按当前标签的写作根文件取错误，与 PDF 栏的问题角标一致，依次是编辑器检查（根文件或当前文件）、编译日志、编译失败；没有错误时提示并写日志。Agent 与模型胶囊打开同一个浮层，可切换 Agent、模型、推理强度、会话模式、权限和 Fast。压低输入区时保留两侧操作按钮与模型胶囊。
- **输入区高度**：展开模式从两行开始，随内容增高；拖动手柄或聚焦手柄后使用方向键调整上限。超过上限时输入区滚动。紧凑模式始终保持单行输入。
- **输入与输出**：消息在独立区域内滚动，用户消息用右对齐的淡色气泡，Agent 正文沿左侧排版。底部输入框保持圆角和可见边框，高度调节横线分隔输入区和消息区。
- **配置浮层**：与窗口边缘保持至少 8 px 间距，当前模型旁显示推理强度。Agent 设置入口放在浮层底部。
- **空白会话**：内容列左侧显示简短标题与操作建议，建议只在悬停时高亮。
- **快捷菜单**：`@` 按最近、文件与论文、广场、会话分组；选中已有对话会将近期可见正文作为引用。`/` 按应用内置、Agent 命令、技能分组；暂不可执行的命令显示原因。`$` 仍直接查技能。方向键选择，Enter 确认，Esc 关闭。技能标签显示 SKILL.md 的名称与说明，来源分为知识库、用户和 Agent。
- 引用上下文：`@` 提及、`$skill`、`/command` 选中后在输入正文里**行内插入**小 pill（contenteditable；`/` 菜单同时提供本地 skill 与 ACP 命令；行高贴近正文、`max-w` 较短；点击或 Backspace 整颗删除）。Skill pill **只显示图标 + 名称**（去掉 `$` / `skill :` 前缀）；`@` 仍带 `@`，`/` 仍带 `/`，ACP `$` 命令仍带 `$`；选区与笔记块引用在输入正文里显示为行内引用块（插在光标后，引文片段、最大宽度省略，Backspace / Delete 整块删除，悬停查看，单击不移除）。草稿 marker：`{{m:path}}` / `{{s:skillId}}` / `{{c:name}}` / `{{sel:…}}` / `{{vis:id}}`；发送时 m/s 从 ACP 正文剥离（路径和 skillIds 走原通路），sel/vis 在原位置换成 `[Annotation N]`、详情附在文末，c 展开为命令广播的前缀（`/name` 或 `$name`）进 ACP 正文。用户气泡和等待队列仍按原位置画出 @ / $ / / chip，原稿记在 `ChatLine.markup`；这只留在本机会话，ACP `session/load` 不带回。Composer 外部草稿同步不能在 IME / 语音输入 composition 或等待父状态回显用户输入时重建 `contenteditable` DOM，避免首次语音输入被初始化 draft 覆盖；`@` / `$skill` / `/command` 的 token commit 仍立即渲染。当前文件显示在输入框内顶部，使用图标、文件短名与移除按钮。视觉批注（一个视觉 mark 至多一个，重复「加入侧边栏对话」只刷新不追加）同样是行内引用块，图标为图片，插在光标之后；悬停查看裁剪图并编辑备注，点击图片放大，删除在悬浮卡片里，单击不移除。悬浮卡片上的序号与发送时的 `[Annotation N]` 相同，按正文从左到右把文字批注和视觉批注一起编号。每段会话各自保存尚未发送的视觉批注。切换会话不会删掉另一段里的引用块，也不会把那段的裁剪图带过来。在当前会话加入同一条视觉批注，只在当前输入框插入或刷新这一块。删除、发送或排队只动当前这段输入。发送后裁剪图只进入提示词，PDF 上的视觉批注不写入这轮对话。图片附件仍在边框内。紧凑一行模式**按内容撑开**（不写死壳高，避免输入行下留白）；触发条件：composer 高度 ≤ 160px（拖拽分隔条可随时进出）。应用窗口高度 < 600px 时**默认压到紧凑高度**（打开侧栏或窗口由高变矮时），但不锁死，用户仍可拖高退出紧凑。紧凑模式下图片收成图标圆片，输入区保持一行，底部仍有添加、配置及圆形发送键。右侧栏 composer 顶部的分隔条可调整高度上限。
- 会话空闲时 hover 用户消息可 **Edit** 后重发。
- **长会话虚拟化**：transcript 行数 ≥ 80（`use-transcript-virtualizer` 的 `VIRTUALIZE_MIN_LINES`）时切换 `@tanstack/react-virtual` 窗口化渲染，复用 `Conversation` 暴露的 Message Scroller viewport ref。短会话每行注册 Item，长会话将整个虚拟画布注册为一个 Item，历史索引导航继续由 virtualizer 处理；上游负责自动跟底与滚动按钮，不启用发送后顶对齐锚点。Reasoning / Tool / Plan 折叠态提升到 `ChatTranscript` 统一管理，行卸载不丢。
- **流式合帧与窄订阅**：`agent:stream` chunk 先按 session 进缓冲，每动画帧合并为一次 store 更新（tool / plan / complete / fail 前强制 flush 保序，监听器卸载时 flush 残留）；面板不订阅整个 `sessions` 数组（identity 随每个 chunk 变化），改用布尔 selector（是否有运行中会话）+ `store.subscribe` 镜像 ref，历史弹层自行订阅——流式期间只有变化的消息行重渲染，不再每 token 重渲染整个面板（含 composer）。
- **新建对话 / 历史恢复**：新建草稿不会清空刚离开的本地 transcript；历史项同时存在 Agentero runtime id 与 ACP provider id 时，`session/load` / 后续续聊只使用 `providerSessionId`；连续续聊产生的新 runtime 行会按 provider id 合并回同一个历史项；远端历史项会先激活空 transcript 并显示 Shimmer/骨架占位，加载结果再通过一次原子 store 更新替换为真实内容，避免列表刷新后出现空白会话。详见 [Codex 历史恢复误用 runtime id](../bug_fix/codex-history-runtime-session-id.md)。会话标题优先用 ACP `session/list` / `session/load` 返回的 title，缺失时回退首条用户消息（本地已有 transcript 时立即从首条 user turn 推导；外部会话无 title 时先留空并由后台 `session/load` **预加载**补全——切 Agent / 打开历史弹层时对无标题项并发 hydrate，结果写入 `localStorage` 标题缓存，下次列表可秒开；**不再**用 session id 前缀占位以免挡住回退，见 #484）。历史列表在行上 hover 时显示铅笔图标以 **重命名**（#710）：新标题写入 store 的 `titleLocked` 与 `localStorage` override 缓存，之后 ACP 列表 / `session_info_update` / 后台 hydrate 都不再覆盖。重命名输入框的 Enter 走 `useImeGuard`，中文输入法确认候选不会直接保存标题。同一行可以删除：确认后先取消仍在跑的回合，再从列表移除；删的是当前会话时回到空白草稿。Host 把 id 记入本机，之后 `session/list` 不再列出。Agent 声明 `sessionCapabilities.delete` 时另外发 `session/delete`；调用失败时对话仍从 Agentero 消失，并用 Toast 说明 Agent 自己的副本还在。历史列表按当前 ACP 后端过滤，行内不显示后端名。已完成会话只显示标题与时间；运行中、失败、已中止在标题前显示状态点，悬停提示对应状态文案。会话 id 不出现在行内，只在标题完全缺失时作为最后兜底。运行中 Agent 经 `session_info_update` 推送的新标题由 `agent:session-info` 事件实时写回历史项（按 runtime id 或 providerSessionId 匹配；视觉批注与用户重命名的标题不被覆盖）。
- Slash 命令来自当前 ACP session 的 `available_commands_update`，同时 `/` 菜单也列出本地 `.agents/skills` 的 `SKILL.md`（与 `$` 菜单同一份数据）；Agentero 不再注册本地 action/template。选择本地 skill 仍插入 skill token、走 `skillIds` 与 Host 的 SKILL.md 注入；选择 ACP 命令才展开成命令文本。映射时剥离名称前导 `/` 与 `$` 用于 id / 过滤，但保留 Agent 广播的原始前缀：`/name` 仍是普通命令，`$name`（部分 Agent 把 skill 以 `$name` 广播）仍按 `$name` 插入并发送。选择 ACP 命令时 Composer 用广播前缀插入 pill；手动输入 `/skill` 或 `$skill` 都会命中同一个 ACP 命令，发送前归一成该命令广播的前缀，再在当前 provider session 中原样发送。
- **模型选择（含第三方）**：列表来自 ACP `agent:models`；若 Agent 当前模型或用户偏好不在固定目录中（如 Codex + 中转 / cc-switch DeepSeek），仍会并入可选列表，并支持在搜索框输入任意 model id 作为自定义模型（`warm` / `run_once` 会尝试 `SetSessionConfigOption`，即使 id 未出现在上报目录中）。偏好按 agent 持久化。配置浮层中当前模型名称与推理强度保持一行；搜索与模型目录在下方独立滚动。点击当前模型名称即清空搜索并滚动到完整目录中的当前模型、短暂高亮（不跳到收藏副本），无常驻定位按钮；打开时聚焦搜索。选择模型后弹层保持打开，可继续调整强度，点击外部或 Esc 关闭；协商期间暂停再次选择模型。
- **会话模式（capability-driven）**：Codex `collaboration_mode`（Default / Plan 等）。Plan 下才开放 `request_user_input`。事件 `agent:collaboration`；`warm` / `run_once` 携带 `collaborationModeId`。配置浮层按 Agent 上报显示「模式」下拉；偏好按 agent 持久化。不暴露 ACP `category: mode` 沙箱档（Read-only / Agent 等）。
- **推理强度**：紧跟顶部当前模型名称，无分隔点、无常驻标签、无独立配置行；点击档位名称打开单选菜单。ACP 提供的档位名称与顺序原样展示（不翻译 Low / High / Max 等 Agent 数据），标签仅用于 Tooltip / 无障碍名称。没有已存选择时，默认当前模型支持的最高可识别档位（none/off → minimal → low → medium → high → xhigh → max → ultra）；ACP 不定义强度排序，自定义档位无法排序时采用 Agent 当前值。手动选择按 Agent 持久化，重新打开、切换 Agent 或模型后仍支持该档位时继续使用；不支持时采用 Agent 当前值，保留原偏好供切回时恢复。发送前 Host 按最终模型能力校验；未手动选择时传 `preferHighestReasoningEffort`，保证在 warm 尚未完成时首轮也应用最高档策略。快捷工作流切换 Agent 时采用目标 Agent 的偏好。

## 权限 UI

设置与输入区配置浮层共享全局权限模式 `restricted` / `ask` / `auto`。
模型按钮旁常驻权限芯片（窄工具栏只显示图标），点击打开三档单选菜单；自动批准使用主题警告色。模式在下一轮请求生效，不更改正在执行的请求。输入框聚焦时 `Ctrl+Shift+Y`（macOS `⌘⇧Y`）循环切换，保留 `Shift+Tab` 的反向焦点导航。CLI 可先点击 `agent.composer.input`，再执行 `ui shortcut cycleAgentPermission`；菜单入口为 `agent.composer.permission`，选项为 `agent.composer.permission.restricted` / `.ask` / `.auto`，原配置入口 `agent.composer.config.permission` 保留。Agentero 只控制收到的权限请求；Claude/Codex 继续使用已有原生模式映射，dsh 等 Agent 的内部操作并不因此获得同等沙箱保证。
收到 ACP 权限请求时，输入区原位显示请求、路径与允许或拒绝选项。回复经 `agent_respond_permission` 送达后恢复输入，保留草稿和图片。结构化问卷仍使用既有表单。

CLI 可用 `agent.composer.add`、`agent.composer.add.reference`、`agent.composer.add.image`、`agent.composer.add.skill`、`agent.composer.add.diagnostic`、`agent.composer.modelPill`、`agent.composer.send`、`agent.composer.stop` 与 `agent.permission.allow` / `agent.permission.deny`。

## 协作者

主会话是 Lead，可以添加若干协作者（Worker），各自用独立的 ACP 会话处理任务。设计背景见 [Agent 协作设计](../development/agent-collaboration.md)，Host 实现见 [后端 Agent](../backend/agent.md#协作者team)。

- **切换行**：标题下一行文字「主会话 · 文献调研 · 精读分析 · ＋」。点角色名切到该协作者的会话，点「主会话」回到 Lead。已归档的协作者不显示。
- **添加浮层**：「＋」打开浮层，选择角色（文献调研、精读分析、写作、审稿人、排版审阅）、Agent、权限（只读 / 询问）和可选的第一项任务。还没有团队时，底部「只开启协作」只建一个空团队，Lead 从下一轮起获得团队工具，由 Lead 自己派活。
- **Lead 消息流**：输入框上方用灰色单行显示最近的「已派发给 X · 状态」和「X 已回报」，点开查看任务原文或回报正文，回报里可跳到对应协作者。
- **协作者会话**：显示每次派发的任务、状态和回答。运行中的回答实时流式显示，结束后以回报正文为准。输入框可派发新任务；运行中另有「插队」（排到队头，下一轮执行）和「中断」；排队中的任务可取消；「归档」取消该协作者的运行和排队任务。询问权限模式下，权限请求在协作者会话的输入框位置原位显示。
- **自动回报**：Lead 空闲时，前端认领一批待投递回报，按角色分节拼成一条用户消息发给 Lead；发送成功后确认；失败或 Lead 已切走时退回队列，等团队状态再变化或 Lead 跑完下一轮后重试。Lead 运行中到达的回报会合并进下一批。
- **会话关联**：团队 ID 按「Vault + Lead 会话」记在 `localStorage`（`agentero-team::{vault}::{session}`），会话的本地 ID 和 ACP provider 会话 ID 各记一份，从历史打开时先按 provider ID 查。打开历史会话时恢复对应团队，新建会话时清空。切换 Vault 时 Host 释放团队并取消运行中的任务，面板回到新对话；切回后从历史打开原会话才恢复它的协作者，之前的派发记录和回报不再显示。Lead 发送时带上 `teamId`，Host 才注入团队工具。
- **代码**：`components/agent/agent-team.tsx`（切换行、Lead 活动行、协作者会话）、`components/agent/hooks/use-agent-team.ts`（快照、事件、回报投递）。

CLI 控件：`agent.team.session.lead`、`agent.team.session.<workerId>`、`agent.team.add`、`agent.team.role` / `agent.team.role.<role>`、`agent.team.agent` / `agent.team.agent.<agentId>`、`agent.team.permission` / `agent.team.permission.readOnly|ask`、`agent.team.task`、`agent.team.create`、`agent.team.enable`、`agent.team.receipt.<dispatchId>`、`agent.team.report.<reportId>`、`agent.team.report.open.<reportId>`、`agent.team.worker.input`、`agent.team.dispatch`、`agent.team.steer.<workerId>`、`agent.team.interrupt.<workerId>`、`agent.team.cancel.<dispatchId>`、`agent.team.archive.<workerId>`。

## 表单 Elicitation / AskUserQuestion（同一 UI）

「Agent 向用户结构化提问」**共用** `AskUserQuestionForm`（AI Elements `Suggestion` 选项芯片）。

**背景**：ACP 无统一 ask-user tool 格式。Client 先声明交互能力（`elicitation.form`），再用 adapter 解析各 harness 的 tool / elicitation / ext；个别 provider 还需 Host 侧 RPC（Grok）或 spawn env（OpenCode `OPENCODE_ENABLE_QUESTION_TOOL`）。详见 [backend/agent.md](../backend/agent.md)「结构化提问」。

各 harness 经 client adapter 落到同一表单：

| 来源 | 协议 / rawInput | UI 位置 | 备注 |
|---|---|---|---|
| Codex tool / Claude / OpenCode `question` | `agent:tool` + 可解析 questions | **底部问卷**（从 tool 提升） | Transcript 作答前显示 tool 行 +「请在下方问卷中作答」；作答后在原 tool 卡展开显示问题与答案 |
| Codex `request_user_input` | `elicitation/create` → `agent:elicitation-request` | **底部问卷** | Client 须声明 `elicitation.form` |
| Grok `_x.ai/ask_user_question` | ACP **ext method** → `agent:ask-user-request` | **底部问卷** | 提交 → `agent_respond_ask_user`；若同时有 tool 镜像则**抑制** tool 表单 |

**单一交互面**：优先级 `elicitation` > Grok ext > tool 提升；任意时刻只显示一张表单。表单在 **`AgentAskUserSurface`**（transcript 下方）。问卷与 free-text **composer 互斥**：有可渲染问卷时隐藏 resize 手柄与 `AgentComposer`（草稿状态仍由 session composer state 保留），提交或取消后恢复输入壳。解析：`parseAskUserQuestions` / `questionsFromElicitationFields` / `questionsFromAskUserDtos`。

多题为 **翻页**：一页一题，上一题 / 下一题，末题显示「提交」；单选且无 Other 时选项点击后自动进下一题。多选（`multiSelect` / `multiple`）可点多个芯片，答案以 `, ` 拼接。单题仅「提交」。底部「取消」右对齐。

键盘（焦点在问卷区、非自由文本框）：`↑`/`↓` 移动选项焦点，`Space` 勾选/切换，`Enter` 确认当前焦点并下一题（末题提交），`←`/`→` 切题。

Client 声明 `elicitation.form`；用户提交 elicitation → `agent_respond_elicitation`（accept + content）或 cancel。映射：`elicitationContentFromAnswers`。

Tool 提升的作答：`formatAskUserAnswers` 后作为下一用户轮。若当前 turn 仍 `running`（OpenCode 等阻塞在 question tool），会先入队再 **取消该 turn**，以便队列立刻排空发送——避免卡在「等待发送」还要点停止。Grok ext / elicitation 不走此路径。

作答结果按 `toolCallId` 记到 transcript 的 tool part（`ToolUiState.askUser`，含 `questions` / `answers` / `cancelled`），tool 卡展开即可看到问答；provider 后续的 tool 更新不会覆盖该记录。表单内取消也会记录为 cancelled；尚未作答时 tool 卡保留「请在下方问卷中作答」。该记录仅存在当前会话的本地 transcript，ACP `session/load` 恢复的远端历史以 provider 返回为准。

## 精读（paper-reader）

| 触发 | 条件 |
|---|---|
| 手动（NotebookPen） | 有 PDF +（TeX 或 `PAPER.md`）且未读 |
| 自动 | `autoPaperReader`（默认关）；魔棒/单篇 Download 后 |

成功写 `NOTES.md`，`is_read = true`；进度在后台任务条。批量导入不连跑。  
后台运行使用设置里的 **精读论文** 席位（`paperReader`：`agentId` + `modelId`，与「PDF 划词提问」各自独立）；留空则回落到默认 Agent + 该 Agent 上次在输入区选择的模型（`registry.defaultId` + `loadModelPref`）。不显式指定模型时，ACP 会话会落在 Agent CLI 自身的默认模型上（如 OpenCode 的免费 Zen 模型，额度用尽即 429），因此工作流始终带 seat 发 `runOnce`。
Skill 语法由 Host 按 provider 分流（Claude `/id`，其它注入 `SKILL.md`）。  
用户提示会按当前 App 语言（设置里的 `en` / `zh-CN` / 跟随系统解析后）注入一句输出语言说明：正文跟 App 语言，skill 固定的中文 `##` 结构标题保持不变。

`NOTES.md` 须带 YAML frontmatter：

- `aliases`（至少：**论文全称** + **一个短标题**），以便双链 `[[…]]` 按标题提示到该 NOTES
- `created: YYYY-MM-DD`（语言中性键；ISO 日期，Properties 按值识别为日期；已有创建日期则不覆盖）

保留用户已有 frontmatter 键与自定义 alias，不重命名 `NOTES.md` 文件名。约定见 vault 内 `paper-reader` skill。
作者联系方式、外链、OpenReview 与详细人物档案等联网检索规则拆到 `paper-reader/author-lookup.md`，主 `SKILL.md` 只负责精读入口与路由。

## 个人偏好

`agentPersonalPrompt`：非空时经 Host `build_prompt` 注入 envelope。

## 消息 Markdown 渲染

消息列最大约 560 px。助手正文直接排版，用户消息靠右并使用浅色背景。运行时显示最近五项工具或思考活动，完成后折叠为用时摘要。早期历史缺少计时数据时显示「工作详情」。点击可展开，长会话滚动后仍保留展开状态。当前计划固定在输入区上方，点击一行摘要可查看明细。失败和手动中止分别显示状态提示。

ACP 提供文件差异时，已完成轮次显示修改文件数及增加、删除行数。展开文件可查看前后差异；同一文件在一轮内多次修改时合并为净差异。大文件为部分预览。TeX 审阅随 Papilot M1 接入。

悬停消息或用键盘聚焦后显示复制和保存为笔记。最近一轮可通过重试重新发送原问题，沿用原引用及图片。保存笔记时在当前 Vault 的 `notes/` 创建 Markdown 并打开。当前 ACP 会话没有分叉入口。跳转控件可回到底部或定位上一问。

`MessageResponse` / `ReasoningContent` 用 Streamdown；表格与代码块走自研轻量壳，交互对齐：

| 块 | 组件 | 悬停操作 |
|---|---|---|
| 表格 | `PlainTable` | 复制（Markdown / CSV / TSV）、下载（CSV / Markdown）、全屏 |
| 代码块 | `PlainCodeBlock` | 左上角语言小标签；悬停复制/下载（按语言后缀）；无外侧卡片、无全屏 |
| Mermaid | `MermaidBlock` | 默认只显示图形；悬停右上角出现源码、缩放和全屏操作；源码模式使用带语言标题的高亮代码块，并显示复制按钮；图形可拖拽平移，无法编译时自动回退源码 |

表格复制或下载为 Markdown 时，从 KaTeX 的 TeX annotation 恢复行内公式，保留 `$…$` 分隔符、TeX 反斜杠和单元格内的管道符转义。

表格全屏是应用内覆盖层（portal），保留粘性表头、Esc 关闭和复制/下载操作；不再对 `<table>` 直接调用 Fullscreen API，避免浏览器把表格拉伸到视口高度、露出透明背景。

`mermaid` 代码块不再交给 `@streamdown/mermaid` 的默认卡片：`MessageResponse` 的 `AgentCodeBlock` 在 code renderer 里拦截该语言，复用编辑器的 `MermaidCodeRenderer` / `MermaidBlock`。`MarkdownSurface` 的 `renderers` 在这里不会生效，因为 `components.code` 已替换 Streamdown 内置渲染器。渲染配色、字体与排版由 `lib/markdown/mermaid-theme.ts` 按亮/暗主题生成（主题令牌的 sRGB 等价色，Mermaid 的取色库无法解析 `oklch()`）。

落盘：`src/components/agent/rendering/plain-table.tsx`、`plain-code-block.tsx`；正文与推理统一复用同目录的 `message-response.tsx`。Mermaid 走 `src/components/markdown/mermaid-diagram.tsx`（`MermaidBlock` / `MermaidDiagram` / `useMermaidSvg`）。代码高亮复用 shadcn 的 `use-highlighted-code` 与 `lib/ui/highlighter`，复制经业务适配调用 Tauri 兼容剪贴板。

Mermaid 聊天块使用固定高度的变换视口，缩放和平移只改变图形的 `transform`，不会在拖动或触控板缩放时重新排版消息。工具栏提供放大、缩小、百分比重置、适应视图和全屏；全屏使用应用内 Dialog，Escape 关闭并恢复焦点。编辑器预览与导出仍使用被动的完整图形布局。

Streamdown 的 `mode` 由 `isAnimating` 派生：流式中 `"streaming"`（跑 remend 补全未闭合标签），消息落定后 `"static"` 跳过 remend——否则公式里 `x_{<n}` 的 `<n…` 会被当成未闭合 HTML 标签截掉，KaTeX 报 `Expected '}', got 'EOF'`（#584，复盘见 [bug_fix/agent-message-math-less-than](../bug_fix/agent-message-math-less-than.md)）。

**复制**：单击回复中的公式可复制不带定界符的 LaTeX 源码。公式块悬停时显示按钮式背景和复制光标；复制成功后短暂切换为对勾光标并播报，失败才弹 Toast。公式块可用 Tab 聚焦后按 Enter / Space 复制。拖选或滚动不触发复制，右键单个渲染公式同样可复制源码。消息悬停的复制按钮复制该轮原始 Markdown（Agent 返回的就是 Markdown 文本，公式保持原样）；正文划词复制时，若选区包含渲染出来的公式，会先把 KaTeX 还原为 `$…$` / `$$…$$` 再写入剪贴板（否则浏览器只能拷到 KaTeX 字形、丢失 TeX）。不含公式的划词仍是默认纯文本复制。实现：`src/lib/markdown/rendered-math-copy.ts`，`MessageContent` 用 `data-markdown-copy` 标记作用域，并用 `src/lib/markdown/rendered-math.ts` 读取 KaTeX 源码。


## 结构化 UI 块（只读 v1）

助手回复里行首独立的 \`\`\`openui-lang 围栏（兼容 \`\`\`openui）会渲染为只读 UI 块；`<openui-lang>…</openui-lang>` 标签先归一化成同一围栏。围栏内容由 `@openuidev/lang-core` 1.1.0（MIT，精确版本）解析，组件只使用现有 Base UI / 主题 token，不引入图表库。识别只在显式开启的助手正文表面进行：用户消息、推理、工具输出、错误行和**代码块内部**的围栏都不识别。v1 不包含表单、字段或需要提交答案的交互组件；来源跳转按钮只是导航。

```
root = Stack([title, table])
title = Text("Results", "heading")
table = Table(["Model", "Score"], [["A", "91"], ["B", "87"]])
```

目录目前 21 个只读组件，按“Markdown 表达不了的结构”取舍，而不是凑数量：

| 组 | 组件 |
|---|---|
| 布局 | `Stack`、`Row`、`Card` |
| 文本与状态 | `Text`（Markdown）、`Badge`、`Callout`、`KeyValue` |
| 数据 | `Table`、`Stat`、`Progress`、`BarChart`、`LineChart` |
| 论文阅读 | `PaperCard`、`FigureRef`、`ClaimList`、`Outline`、`Timeline`、`Tree`、`TagList`、`SourceList` |
| 流程 | `Steps` |

`Text` 接受 Markdown，因此公式、围栏代码、引用、分隔线和列表都不再是独立组件：`Math`、`Code`、`Quote`、`Divider`、`List` 已移除，统一走 `MarkdownSurface`。`Callout.body`、`Steps` 的步骤、`Timeline` 的描述和 `ClaimList` 的 claim/evidence 也按 Markdown 渲染，citation pill 仍可点击。

科研组件：

- `PaperCard`：标题、作者、年份、venue、阅读状态、标签和 Vault 路径；路径可跳转。
- `FigureRef`：图 / 表 / 公式 / 算法 / 章节引用卡；caption 支持 Markdown，source 可跳转到 PDF fragment。
- `ClaimList`：claim + supports / contradicts / mixed / unclear 状态 + evidence + source，适合“列出关键主张与证据”工作流。
- `Outline`：章节层级、页码和可选 source，适合论文结构导航。
- `Timeline` / `Tree` / `TagList` / `SourceList` 继续承担时间线、分类树、标签和来源列表；`SourceList` 的 source 可点击。

块内视觉收敛到一套 token 规则（`src/components/agent/rendering/openui/styles.ts`）：卡片用上游 `Card`（`rounded-xl`），内嵌表面与空态用 `rounded-lg` + `bg-muted/20`，状态胶囊 / 标签用 `rounded-md`；标题、caption 与来源链接共用同一套 class。状态色不再写死 emerald / amber：`info` / `danger` 跟 `--primary` / `--destructive`，`success` / `warning` 用 `index.css` 的 `--success` / `--warning` 语义 token（暗色单独定义），切换 tweakcn 主题时块内颜色和圆角一起变化。图表的网格值同时作为 y 轴刻度渲染，描边与填充全部走主题 token。

`source` / `path` 只接受 Vault 相对文件路径、`http(s)` URL 或 `path#page=` / `#figure=` / `#section=` 等 citation 目标；像 “Table 3, Section 4.2” 这样的人类可读标签应放在 `label` / `caption` / `detail`。`isOpenUiSourceTarget` 会拒绝无法识别的目标，组件将其显示为普通 muted 文本，不再生成会打开成文件路径的错误链接。

完整的位置参数签名、嵌套规则和示例在 bundled skill：`templates/vault/.agents/skills/openui-blocks/SKILL.md`。新 Vault 会自动播种到 `.agents/skills/openui-blocks/`，已有 Vault 在下次打开时补种（缺失才写，不覆盖用户改动）。Host `build_prompt` 不再注入完整目录，只追加一段很短的 `openui_guidance.generated.txt` 指针：需要富 UI 时读该 skill，每轮最多一个 `openui-lang` 块，能 Markdown 就 Markdown。这样组件增加不会线性膨胀每轮 system prompt；代价是首次使用需要一次读文件。`translate` 是封闭变换，连指针也不注入。

组件目录的单一源是 `src/lib/agent/openui/catalog.ts`：Zod `blockProps` + `createLibrary` 同时产出 parser JSON Schema、后置形状校验和签名，不再维护手写 JSON Schema。`scripts/generate-openui-catalog.mjs` 从该源生成：

- `src/lib/agent/openui/generated/catalog.ts`（组件名 / 签名）
- `test/fixtures/openui-catalog.snapshot.json`（快照测试）
- `templates/vault/.agents/skills/openui-blocks/SKILL.md`（组件章节）
- `src-tauri/src/features/agent/prompt/openui_guidance.generated.txt`（Host 短指针）

CI 的 `node scripts/generate-openui-catalog.mjs --check` 会挡住 stale 生成物。改目录后如果希望已有 Vault 升级该 skill，需要把模板 frontmatter 的 `version` 加 1；`ensure_vault` 只升级版本更高的 managed skill。

流式时使用累计源码增量解析，`partial` 节点保留上一次结构有效解析的 props；围栏结算后做最终解析。未知组件、非法参数、未解析引用、未闭合围栏、state/query/mutation 或超限数据都回退为源码块并显示一句短原因，不静默截断。限制（超过即回退）：源码 24,000 字符、节点 200、子节点 40、单段 Text 4,000 字符、Table 8 列 / 60 行 / 400 格、BarChart / LineChart 24 点、Steps 12 步、Callout 正文 2,000 字符、Stat 字段 200 字符、KeyValue 24 项、Timeline 20 项、Tree 60 项、TagList 20 个、SourceList 20 项、PaperCard 标签 20 个、ClaimList 20 条、Outline 50 节；路径类字段上限 500 字符。

块源文本始终保留在 `AgentPart.text`；渲染、消息复制、导出与历史回放都走同一个 `MessageResponse` / `AgentPart` 路径，回退时也直接展示该源码。固定文案在 `agent.json` 的 `uiBlock` key（en + zh-CN）。

能力总开关是内部常量 `AGENT_OPENUI_BLOCKS_ENABLED`（`src/lib/agent/openui/config.ts`）。设为 `false` 时不归一化标签、不注册 UI 块渲染，助手正文完全按原 Markdown 路径显示。实现：`src/lib/agent/openui/`（catalog / config / parse / format / chart）、`src/components/agent/rendering/openui/`（`openui-node.tsx` registry + 每个组件一个文件）；Markdown 由 `markdown-surface.tsx` / `markdown-text.tsx` 复用，不再有 Math / Code 组件。`MessageResponse` 的 `components.code` 会覆盖 Streamdown 内置 code 渲染器，因此 OpenUI 在 code 组件内按语言拦截，并用 `useIsCodeFenceIncomplete()` 取得与 Streamdown 自定义 renderer 相同的流式信号。

依赖审计：pnpm 默认不执行其 postinstall，`pnpm-workspace.yaml` 显式 `allowBuilds: false`；运行时遥测需 `OPENUI_RUNTIME_TELEMETRY_ENABLED` 显式开启，浏览器 bundle 不上报。

## 代码

- UI：`src/components/agent/`（`agent-panel.tsx` / `agent-composer.tsx` / `agent-config-bar.tsx` 外壳、`hooks/` 面板与 composer 状态、`composer/` 输入区子件：附件 / 队列 / context chip / @ 与 $ 与 / 菜单 / 模型选择 / 工具条）
- 状态：`src/lib/agent/`（chat-state、composer-state、stream-parse、mention）
- 精读编排：`src/lib/paper/reader.ts`

- **选区的最小上下文**：Markdown / 聊天截取选句所在文本块的前后各最多 240 字符、最近标题最多 120 字符；聊天回答额外携带前一条用户问题最多 200 字符。PDF 仅复用当前页已有布局解析中唯一匹配的文本块，不触发额外解析；无法可靠匹配时标记辅助上下文不可用。上下文与原文、批注分别序列化为 reference material，提示 Agent 按路径 / 页码 / 会话消息标识按需查阅来源；这些标识不保证所有 Agent 都具备读取能力。不会自动附上整篇论文或整段聊天历史。

- **含公式的聊天角标**：原文定位按保存时的 DOM 文本锚点校验，不将浏览器的可见选区文本与 KaTeX 的 DOM 文本直接比较；避免行内公式的辅助标记使有效批注角标消失。

## 论文相关对话

在论文打开时提交的 ACP 回合成功完成后，Agentero 将论文的目录 ID 与可恢复的会话 ID 关联。回合进行中切换论文时，关联仍使用提交时的论文。打开该论文并进入空对话，Agent 面板会显示当前 Agent 的相关对话。CLI 可通过 `agentero ui actions --match agent.history.related.open` 列出入口。
