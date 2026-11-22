# 写作

写作是独立模式。左栏顶行的「阅读 / 写作」切换（左栏收起时在标签行开头）（`workspace.mode.research` / `workspace.mode.writing`，命令 `workspace.toggleMode`）整体换掉工作区，类似 ChatGPT 桌面版的 ChatGPT / Codex 切换。阅读模式的文件树不含 `thesis/`。两个模式各存一份 dock 布局：阅读沿用 `agentero-open-tabs::{label}::{vault}`，写作在其后加 `::writing`，切换时先保存当前布局，再恢复另一模式的布局，做法与切换 Vault 相同。论文库常驻标签只在阅读模式补上。打开写作项目里的文件（文件树、Agent 回复链接、编译问题）会先切到写作模式；在写作模式里打开不属于 `thesis/` 的路径（论文、笔记、论文库）会先切回阅读模式。所选模式全局记在 `agentero.workspaceMode.v1`。写作模式没有打开的项目时，中间显示「还没有项目」和新建项目按钮（`writing.project.new`）。Agent 侧栏和会话在两种模式间共用。实现：`src/lib/workspace/mode.ts`、`mode-switch.ts`。编译、编辑器、SyncTeX 和引用能力继续复用现有实现，见 [LaTeX](latex.md)。

## 写作左栏

写作模式的左栏参照 Papilot，只围绕当前论文，不显示回收站、广场和「写作」书架（`src/components/writing/writing-sidebar.tsx`）。从上到下：

- **论文管理**（`writing.project.switch`）：点当前论文名打开论文菜单，列出 Vault 里 `thesis/` 下所有写作项目，选一篇即打开它的项目面板，当前论文带勾。每行有项目设置、归档（`writing.paper.archive`）和删除（`writing.paper.delete`）。归档只把论文收进菜单里折叠的「已归档论文」（`writing.paper.archived`），文件夹不动，可随时取消归档（`writing.paper.unarchive`）；归档状态按 Vault 记在 `agentero.writingArchivedProjects.v1`。删除需确认（`writing.paper.delete.confirm`），整个项目文件夹移到 Vault 回收站并关闭它的标签，可在阅读模式的回收站恢复；删的是当前论文时自动切到另一篇未归档的论文。菜单底部「新建论文」（`writing.paper.new`）就地展开新建表单。菜单旁仍保留当前论文的项目设置和新建项目按钮。当前论文跟随活动的写作标签（即使已归档），没有时用上次选的或第一篇未归档的论文。
- **原稿**（`writing.manuscript.open`）打开主文件；左侧箭头（`writing.manuscript.files`）在原稿下方展开这篇论文的文件，沿用文件树的重命名、移动、删除。展开状态记在 `agentero.writingFilesOpen.v1`。
- **版本管理**（`writing.sidebar.history`）打开与工具栏「历史」相同的修改历史：每篇论文是独立的 Git 仓库，可查看每一版的改动并回退；工具栏「上传」提交这篇论文并推送到它自己的远端（见下文）。**审阅改动**（`writing.sidebar.review`）与工具栏同名按钮相同。
- **任务**：「新建任务」（`writing.task.new`）在右侧 Agent 栏开一个新对话，第一条消息发出后它成为这篇论文的任务；写作模式下从 Agent 栏直接开始的对话也记到当前论文。每行显示对话标题和所用 Agent，进行中时带转圈。任务可搜索（`writing.task.search`），每行的 ⋯（`writing.task.more`）可重命名、置顶、归档和删除（`writing.task.delete`，确认后连同 Agent 对话一起删除，与会话历史里的删除相同），双击也可重命名；重命名改的就是该 Agent 会话的名称，与会话历史里的重命名相同。列表操作（`writing.task.listActions`）可全部归档，也可从会话历史把已有对话加入当前论文的任务，归档的任务折叠在「已归档任务」里。对话内容仍存在 Agent 会话历史中，左栏只按 Vault 在 `agentero.writingTasks.v1` 记录所属论文、置顶和归档（`src/lib/writing/tasks.ts`）；点任务通过 `src/lib/agent/panel-requests.ts` 让 Agent 栏打开对应会话。
- 底部保留「结构」大纲，独立滚动。窗口变矮时，展开的原稿文件列表先缩短，文件仍可滚动查看。上方空间不足时，论文和任务区域可整体滚动，仍能到达「新建任务」和搜索框。键盘或脚本聚焦屏幕外的控件时，左栏只会纵向滚动，不会横向移位。

## 项目与文件

`thesis/` 下可以直接放项目，也可以按多层分类存放，例如 `thesis/2026/投稿/论文A/`。左栏论文切换旁的加号创建项目，填写名称、选择模板和引擎后，主文件生成在独立项目目录里。模板来源和打包方式见 [写作模板](writing-templates.md)。

新项目的根目录包含 `agentero.project.json`。配置保存项目 ID、名称、相对于根目录的主文件路径和编译引擎。项目行使用书本图标，右侧齿轮打开项目设置。主文件可以位于 `src/paper.tex`，正式编译默认从项目根目录解析引用。项目和分类移动后，配置中的项目 ID 随目录保留。项目内文件夹用于章节和素材，例如 `chapters/methods/`。

点击项目名称会展开其文件树并恢复该项目最近编辑的源码。本次会话没有记录时打开主文件。主文件缺失时仍可展开目录、新建文件并在项目设置中选择入口。项目内的 `.tex`、`.bib`、`.sty`、图片、Markdown 和素材 PDF 在面板左侧打开，右侧显示该项目的编译预览。每个项目只占一个 dock 面板，由项目主文件（`tab.writingRoot`）标识。旧稿件继续走原有本地流程，项目目录和文件保持原样。

点击当前编译配置生成的 PDF（包括 `main.pdf` 和自定义输出目录、文件名）恢复所属项目面板并显示该项目最近编辑的源码和预览，不另开普通 PDF 标签。其他素材 PDF 在左侧查看。各项目独立解析主文件，不会根据相同文件名跳到其他项目。

项目面板是一个普通 dock 面板，但一个项目只有一个：源码（`tab.path`，可原位替换）是左侧可收起的一栏，编译预览占主体（见下方「Agent 审阅」开头）。同一项目的另一个源文件——文件树、左侧大纲、PDF 的 ← SyncTeX 跳转、问题列表或 Agent 回复引用——只替换面板里的源码：不新增 dock 标签，右侧编译 PDF（按项目主文件缓存的 `ProjectPdf`）、页码/缩放/滚动和源码/PDF 分栏比例都保持原样，也不重新编译或重载 PDF；目标源文件已在别处打开时只聚焦那个标签。打开另一个项目则打开并激活它自己的面板。替换前先 flush 未保存编辑（被磁盘冲突拒绝时保持原文件不动），纯文本编辑器换文件后重挂载。面板的 `path` 与 `writingRoot` 一起写入 dockview params，恢复会话时重开上次的源文件。打开或切换项目不会最大化/隐藏其它分栏，也不改变论文与 NOTES 的并列关系。预览顶部沿用编译、引擎、诊断、历史和上传工具栏；分栏比例与工具排版不变。源码定位 PDF 优先使用当前项目内嵌预览。

源码与 PDF 分隔条约三分之一高度处的按钮使用随主题切换的浮层配色，悬停时显示手形光标；按钮独立于拖拽区域，点击不会调整分栏宽度。→ 按源码光标定位 PDF，不读取或同步源码选区；在源码或 PDF 中开始选择时，另一侧的选区会收起，同一时间只保留一侧的选区。在 PDF 中划选、单击或双击只选择/记录 PDF 位置，不会移动源码光标，也不会在源码编辑器里带出原生选区；反向定位只由 ← 按钮或 ⌘/Ctrl + 点击触发。← 优先使用当前 PDF 最近一次点击的页内位置。⌘/Ctrl + 点击 PDF 定位对应源码。悬停或键盘聚焦箭头时，在右侧显示跳转方向提示；← 额外提示用 ⌘/Ctrl + 点击可更准确地定位，→ 显示定位快捷键。缩放或滚动不会改变已记录的 PDF 坐标。尚未点击时，← 使用当前页可见区域中心；重新加载 PDF 后清除旧位置。此同步能力适用于编译后的 PDF，实时预览尚未接入。

PDF 上方一行的左边是编译按钮和黄色叹号入口。编译中按钮保持主色，文字是「正在编译…」，加载指示和右侧下拉外观一致；菜单里的再次编译、强制重建和清理不可用，停止编译仍可用。编译结束、失败或取消后按钮马上回到「编译」，成功时短暂显示「编译成功」，不会一直转圈；成功后右侧 PDF 原地刷新为新内容，保持当前页码与缩放。编译按钮旁的下拉菜单里，「实时预览」上方是 LaTeX 引擎列表，显式项目在项目设置中更改引擎，旧项目可直接从下拉菜单选择。实时预览需要 LuaLaTeX 和 realtime-tex 支持文件，打开后 PDF 右上角显示带状态圆点的「实时预览」卡片；点叹号打开问题小卡片，列出编辑器检查与编译日志里的警告和错误，卡片底部的「编译日志」进入完整列表：左边是问题，右边是原始日志，点一条会跳到源文件并滚到对应日志。编译失败时叹号变红，错误留在卡片里，不再另弹 toast；改好后重新编译，叹号恢复黄色。最右侧是带文字的历史与上传按钮。源文件保存后自动编译，⌘S 手动保存也会触发一次编译。旧项目沿用主文件的 `% !TEX program`、上次选择和模板要求推断引擎。新项目创建时可使用模板默认引擎，也可手动选择。每个项目单独绑定自己的 GitHub 仓库：还没连接仓库时，点上传打开设置对话框，在里面填这个项目的仓库、选上传时机并上传。上传可以是手动、每次编译后，或每 5、15、30、60 分钟。默认是每次编译后；还没填写仓库时不会上传，定时上传跟随当前打开的项目。PDF 底部悬浮页码、缩放滑动条和页面背景，位置与顺序和阅读里的 PDF 一致。论文库、笔记与写作文档共用工作区。

「历史」打开修改历史对话框：左边是每次上传，右边是这一版改动的文字。可以回退到选中的那一版，回退只改工作区里的文件，不删掉之后的上传记录。列表顶部是还没上传的修改。保存源文件不会另记一份本地快照。历史差异由 `loadWritingGitDiff` 读取 Git patch，前端直接展示，不再维护本地快照的行差异算法。上传只提交当前项目的目录（仓库根就是当前项目目录）并推送到它自己的仓库，编译产物和 PDF 不上传。项目之间各有独立仓库和上传记录，不会混进彼此的结果，历史也只列出这个项目。没有改动时不会多出一条记录。还没登录时，由本机 Git 打开系统登录窗口。没有 Git，或写作目录和远端改动对不上时，不会覆盖任何一边，自动上传也会停下来，等你再点一次上传。

项目文件夹在应用外移走或删除后，文件树随文件监听刷新。`thesis/` 这一层是书架，不当作项目。Windows 上编译把引擎输出写到临时文件再读，避免 pdfTeX 在管道上 `fflush` 失败。

## Agent 与同步边界

文件树上不再提供编译。写作时 Agent 的默认上下文是当前打开的稿件，不再沿用阅读里的论文。空对话提供续写、收紧文字、检查论证，以及从文库起草带引用的下一段。源码和编译后的 PDF 都可以划词后加入对话或快速提问。编译后 PDF 的划词浮条只用图标，名称和快捷键放在悬停提示里，从左到右依次是：

- 定位源码（`pdf.selection.source`，`S`）：按选区锚点做 SyncTeX 反向定位，展开源码栏并跳到对应的 LaTeX 行。之后按分隔条上的 ←（`writing.sync.source`）也会用这个位置。
- 让 Agent 改写（`pdf.selection.rewrite`，`R`）：把选区加入对话，并在输入框预填「改写选中的这段：」，会替换输入框里原有的草稿。
- 魔法笔（`pdf.selection.magic`）：在选区处打开魔法笔圆盘，见下文「魔法笔」。
- 复制。
- 加入对话（`selection.addToChat`）。
- 下拉箭头：快速对话等。编译问题列表里可以把这一条交给 Agent，并带上所在文件和行。Agent 回复里指向 `thesis/` 源文件的链接会在所属项目面板里原位打开对应源码。同步不会替你创建 GitHub 仓库，也不会在应用里保存密码。

在源码栏划选 LaTeX，松手即用选区起点查找当前编译 PDF 中的对应行并短暂高亮。预览保持在同一个项目面板，焦点留在源码栏。分隔条上的 →（`writing.sync.pdf`）可显式定位光标所在行。定位使用编译 PDF 对应的 SyncTeX，修改后可重新编译以更新行号映射。

## 魔法笔

魔法笔沿用 Papilot 的魔法笔（MIT，Copyright 2026 Cui Chen）的设计、预设和措辞，代码按 Agentero 的组件重写。它是一圈常用批注，选一条就把选区和这条指令作为一轮对话发给 Agent。

- 入口：编译 PDF 划词浮条上的魔法笔图标（`pdf.selection.magic`）；项目面板工具行的魔法笔开关（`writing.magic.tool`，只在 PDF 视图显示）；源码栏选中 LaTeX 后选区旁的小魔法棒按钮（`source.selection.magic`），或命令面板「对 LaTeX 选区使用魔法笔」（`writing.magic.source`，需要写作源码编辑器里有选区）。没法拖选时（CLI 验收），用查找栏的「选中这处匹配」（`pdf.find.select`，见 [pdf.md](pdf.md)）在 PDF 上造出选区，之后浮条、魔法笔按钮和锁定都与拖选走同一条路径。
- 圆盘：按指针方向点亮一格，点击发送。数字键 1–8 按顺时针从顶部开始直接选，方向键加 Enter 也可以，Esc 或点圆盘外关闭。每格是 `writing.magic.slot.<id>`，打开时能被 `agentero ui actions` 列出。中心（`writing.magic.free`，「改为自己写批注」）与「让 Agent 改写」相同：选区放进输入框，预填改写提示，由你自己写指令。点亮一格时，中心显示名称，下方显示完整指令。点亮的格子会稍微外移，系统开启减少动态效果时只变色。
- 锁定：开关打开后，PDF 上每次划完词都直接打开圆盘，不再出划词浮条。此时按数字键 1–8 把一条固定在笔上，之后每次划词直接发送这一条。工具行显示锁定标签「魔法笔：名称」，按 0、Esc 或标签上的关闭按钮（`writing.magic.unlock`）解除。工具开着时，PDF 的 Vim 键（数字页码前缀和 Esc）让出这些键，所以划词或「选中这处匹配」之后焦点停在页面上，也能直接按。输入框、源码编辑器里打字时数字键不生效。
- 发送：指令进入主窗口 Agent 右栏的待发队列。会话空闲时立即发送，正在运行时排在后面，与手动排队的消息相同。正文是指令，选区作为引用附上。PDF 选区用首行和末行矩形中心做 SyncTeX 反向查找，得到 LaTeX 文件和行号；查不到时退回论文路径和 PDF 页码并写 WARN 日志。源码选区直接带文件和行号（终点落在行首时不算那一行）。写作审阅进行中时，这一轮和其它审阅回合一样进入审阅副本。Agent 弹出到独立窗口时无法发送，提示把 Agent 放回主窗口。每次发送写 INFO 日志 `magic pen: note queued`（含批注 id、源文件和行号）。
- 设置：设置 → Agent →「常用批注」可以改名称、指令和图标（固定的 20 个 lucide 图标），添加（最多 8 条）、删除，或恢复预设；右侧是圆盘预览，高亮正在编辑的那一条。名称或指令为空的行不保存。控件 id 为 `settings.quickNotes.add`、`settings.quickNotes.reset`、`settings.quickNotes.name.<id>`、`settings.quickNotes.instruction.<id>`、`settings.quickNotes.iconPicker.<id>`、`settings.quickNotes.icon.<id>.<icon>`、`settings.quickNotes.remove.<id>`。
- 存储：只在本机 localStorage 的 `agentero.magicPen.v1` 里保存与五个预设（润色 / 精简 / 孤行 / 衔接 / 核实）不同的字段。没改过的预设跟随界面语言，全部恢复预设时删除这个键。设置窗口和主窗口通过 `storage` 事件同步。

## Agent 审阅

项目面板以 PDF 为主。活动项目把写作工具放进文件标签所在的一行，依次是「源码」开关（`writing.source.toggle`，在左侧展开或收起 LaTeX 编辑器，开关状态记在 `agentero.writingSourceOpen.v1`；收起时编辑器仍挂载，自动保存照常），审阅进行中再加一个「PDF | 改动 n」切换（`writing.view.pdf` / `writing.view.changes`），右边是编译工具或审阅工具。Windows 和 Linux 的窗口控件在右上角分组的这一行末尾，布局按钮旁有全屏入口（`workspace.fullscreen.toggle`，与 Shift+F11 相同，阅读论文时也在同一位置）。空间不足时，同一行的「写作工具」按钮（`writing.tools.toggle`）打开包含源码、编译、问题、历史等操作的浮层。主体是整页 PDF 或改动列表。

全屏阅读复用 PDF 的沉浸模式（见 [壳](shell.md)）：收起左右栏、最大化当前项目面板并进入窗口全屏。写作工具改为浮在页面顶部，正常阅读时隐藏；指针在面板里移动、按下或键盘聚焦时出现，空闲约 1.8 秒后淡出。指针停在工具栏上、焦点在工具栏里或有弹出菜单 / 浮层（如编译下拉、应用确认）打开时不隐藏。隐藏时工具栏不接收指针，源码与 PDF 之间的同步箭头也一起隐藏；右键菜单和设置弹窗照常可用。按 Esc 或 Shift+F11 退出，也可在 PDF 底栏显现时点击退出。

预览栏的「审阅」（`writing.review.start`）先保存打开的编辑器，再让 Host 把项目复制成修改前（base）和工作副本（work），并编译修改前副本，Agent 输入框获得焦点，提示变为「接下来要修改什么？」。审阅进行中，输入框上方显示「正在修改审阅副本 · 第 n 轮」（`agent.review.show`，点击切到改动）。这时发出的每条消息都在工作副本里运行，不带论文或选区上下文，也不带协作者。回合结束后自动编译工作副本；有改动时面板切到「改动」。

「改动」视图像代码 diff 一样排在一张连续的纸面上（参考 Papilot 的排版 diff），不再每处一张卡片。未改动的部分取自工作副本 PDF：每处改动上下各保留 3 行上下文（`CONTEXT_LINES`）；两处改动之间不超过 6 行时整段显示，更长的部分折叠成「n 行未改动」，点击（`writing.review.expand.<segmentKey>`）原位展开；换页处显示页码分隔。每处改动是一行细标题加两条排好版的文字：修改前（base 副本，左侧红线、浅红底）和修改后（work 副本，左侧绿线、浅绿底）。改动的词直接标在页面上：删去的词红底加删除线，新增的词绿底。

定位：按 SyncTeX 正向查找这几行所在的页面位置，扩展到整行，用共享的 headless PDFium 引擎只裁出正文栏宽度（`src/lib/writing/review-pdf.ts`）。词级标记取 PDFium 的字形框和文本，按词做差异（`diff` 的 `diffArrays`）。分段和上下文由 `src/lib/writing/review-layout.ts` 计算。新文件没有修改前一条；导言区、注释或文档没有包含的文件在页面上没有位置，这类改动排在最后，只显示 LaTeX。

标题是 ‹ / ›（`writing.review.previous.<hunkId>` / `next.<hunkId>`）、「改动 n」（`writing.review.select.<hunkId>`）、所在章节和 `文件:行`，以及已接受 / 已拒绝的状态。接受、拒绝（`writing.review.accept.<hunkId>` / `reject.<hunkId>`，再点一次取消）、评论（`writing.review.comment.<hunkId>`）和 LaTeX（`writing.review.source.<hunkId>`）只在悬停、聚焦或选中时出现，阅读时保持干净。处理过的改动只留下保留的一侧，点「改动 n」可重新对照两侧。LaTeX 展开后是带行号、`-` / `+` 和词级高亮的源码 diff。评论写在改动下方的输入框（`writing.review.note.<hunkId>`），汇总在 Agent 输入框上方的「审阅意见」里（`agent.review.note.<hunkId>` 跳到该改动，`agent.review.removeNote.<hunkId>` 删除），随下一条消息一起发给 Agent，发出后清空。

改动视图的工具栏是轮次和已接受数量、上一处 / 下一处（`writing.review.previousHunk` / `nextHunk`）、全部接受 / 全部拒绝（`writing.review.acceptAll` / `rejectAll`）、应用（`writing.review.apply`，确认 `writing.review.apply.confirm` / `apply.dismiss`）和结束审阅（`writing.review.cancel`）。工作副本编译失败时，列表顶部出现提示和「让 Agent 修复」（`writing.review.retry`），把错误位置和信息填进输入框。

应用前先保存编辑器。Host 发现 Vault 里的文件在审阅期间被改过时拒绝应用并提示，需要重新开始审阅。应用后修改前副本随之更新并重新编译，剩下没处理的改动成为下一轮；全部处理完回到 PDF。实现：`src/lib/writing/review.ts`、`src/components/writing/writing-change-review.tsx`，Host 部分见 [LaTeX 编译与项目服务](../backend/latex.md#写作审阅)。

诊断共享类型定义在 `src/lib/tex/editor-diagnostic.ts`，编辑器 UI 和 lint bridge 均依赖该契约，避免 lib 层反向依赖组件。

文件或目录移动后，Writing 会话与 TeX 编译根设置共用 `lib/core/path.ts` 的 `createPathRemapper` 更新路径；保留按顺序首个匹配、忽略大小写与目录边界匹配语义，未命中路径保持原样。

官方账户、项目云协作与云编译已移除。已有项目副本可继续作为本地项目打开，应用保留 Vault 内的原始文件和旧协作数据。
