# 代码审查记录（2026-11）

> 状态：进行中（2026-11-27 起）。代码审查 worker 从零只读审查全部代码，每审完一批由 Lead 转给文档 worker 汇总到这里。
> 处理原则：文档写错或漏写的直接改 `docs/`；代码问题只记录，不改代码；严重问题查重后开 issue（仓库 `Sonder4/Agentero-ci`）。
> 文中的「未提交」是记录当时的状态，之后的合入情况以 `git log` 为准。
> 状态列：**已确认：有意改动**（用户确认行为是对的，文档已按新行为改）/ **待确认**（等用户决定）/ **已开 issue** / **只记录**。
> 编号：从第 8 批起每批重新编号，引用时写「第 N 批 ⑯」。

## 批次与进度

| 批次 | 范围 | 结果 | 状态 |
|---|---|---|---|
| 第 1 批 | `test/` 与 tester 提交 | 严重 2、一般 8、建议 6 | 严重 2 条已按「有意改动」改文档；第 4、5、7、10 条已改文档；其余只记录 |
| 第 2 批 | 前端 `src/` | 严重 0、一般 6、建议 11 | 第 2 条已定（11-27），已改文档（`AGENTS.md`、`workspace.md`），代码由 developer 修改中；其余只记录 |
| 第 3 批 | `cli/` | 严重 2、一般 9、建议 7 | 第 1 条（#53）已修复（未提交，CI 待推送后确认）；第 2-3 条已在 #37 评论；第 7、11 条已定：版本追踪 worker 改代码和 `cli.md`，scope 键统一用 `dunce::canonicalize`；其余只记录（本批不改文档） |
| 第 4 批 | `src-tauri/` | 严重 3、一般 9、建议 8 | 严重 3 条 #54、#55、#56 已处理（未提交），文档已同步（`bridge.md`、`mobile.md`、`server-p2p.md`）；第 12 条 a-d 已改文档（`bridge.md`、`mobile.md`），e-f 是代码注释交 developer；其余只记录 |
| 第 5 批 | `crates/` | 严重 2、一般 18、建议 11 | 严重 2 条已开 #57、#58，Lead 已定修法（第 1 条成立但范围窄，第 2 条部分成立：Windows 同步卡住、远端无损），已派 developer 修复（未提交），复现测试 `journal/repro_review_b5.rs` 将改为回归测试；第 9、29、30 条已处理（未提交）：第 9 条时限已改为 30 秒并同步文档，第 29 条另补 `oauth.*` 命名，第 30 条复核无矛盾；第 14 条同第 4 批第 2 条，已写入 `bridge.md`；第 17 条记入「待补文档」；其余只记录 |
| 第 6 批 | oauth / google_drive / sync 存储层 | 严重 0、一般 5、建议 7 | 状态见各条 |
| 第 7 批 | sync 存储层 | 严重 0、一般 9、建议 7 | 一般 ①-⑨ 已派 developer（排在 #57、#58、译文栏之后），建议项暂不处理 |
| 第 8 批 | git 凭据、engine 恢复、bridge | 一般 4、建议 6 | 一般 ⑤⑥⑧ 已派 developer，⑨ 部分升级（第 10 批，已派 developer），建议项暂不处理 |
| 第 9 批 | 第 8 批待确认项核实 + Relay | 一般 2、建议 1 | ⑪ 并入第 8 批 ⑤（已派 developer），⑫ 已修复，⑬ 暂不处理 |
| 第 10 批 | 第 9 批待确认项核实 + 移动端 RPC 幂等 | 建议 1 | ⑭ 已派平板 worker，⑨ 部分升级（见下） |
| 第 11 批 | 第 10 批待确认项核实 | 一般 1 | ⑮ 已修（Bridge 不开放，未提交） |
| 第 12 批 | 平板改动审查 + 第 11 批待确认项核实 | 一般 5、建议 3 | ⑯-⑳、㉒、㉓ 已派平板 worker，㉑ 待平板 worker 确认 |
| 第 13 批 | 第 12 批待确认项核实 + 识别合并 | 一般 2、建议 2，另确认 ⑰ 后半段 | ㉕ 已派 developer；⑰、㉖ 已派平板 worker；㉔ 待平板 worker 确认；㉗ 只记录 |
| 总览 | — | — | 全部审完后补 |

## 第 1 批

### 1. 后台任务结束后自动消失

- 现象：`docs/frontend/shell.md` 写「结束的任务留在进行中任务下方，直到用户点「清除已完成」」，代码里结束的行会到时自动移除。
- 状态：**已确认：有意改动（用户 11-27 15:17 决定）**。这是从上游移植的新设计。
- 依据：`src/lib/core/background-tasks.ts:190` `FINISHED_TASK_VISIBLE_MS = 6000`、`:196` `FAILED_TASK_VISIBLE_MS = 15000`；`finishedTaskDismissAt`（:370）只有 failed 用 15s，completed / cancelled 用 6s。「清除已完成」按钮保留（`background-tasks-panel.tsx:763-781`，只在有已结束行时显示）。
- 文档：已改 `docs/frontend/shell.md:60`。
- 代码侧待办（developer）：补一个测试，验证结束的行会到时自动消失。

### 2. 双栏翻译滚动时另一栏逐帧跟随

- 现象：`docs/frontend/pdf.md:165`、`docs/frontend/translate.md:109` 写「滚动过程中另一栏不动，停稳后跳转」，代码已改为逐帧跟随。
- 状态：**已确认：有意改动（用户 11-27 15:17 决定）**。用户要求另一栏严格逐帧跟随，并保证 120Hz。
- 依据：`src/lib/pdf/scroll-sync.ts:9-16`（跟随只写滚动位置，EmbedPDF 指标降频提交，停稳后精确对齐）；`:186` `SCROLL_LEADER_IDLE_MS = 90`（原文档写的约 180ms 不对）。
- 文档：两处都已改为「另一栏逐帧跟随，目标 120Hz」，无 `scrollend` 时的停稳判定改为约 90ms。文档只写成要求，不写「已验证」。
- 代码侧待办（developer）：排查节流、延迟跳转或写死 60Hz 的地方；每帧同步工作控制在 8.33ms 以内；补模拟 120Hz 的测试；写明平板真机测帧率的方法，打包后交 tester。
- 测试侧：新的「quiet gap」用例（`test/pdf-scroll-sync.test.ts:620`）推进 50ms+89ms，与源码 90ms 阈值一致。

### 第 1 批其余条目（tester 改动审查）

总体：没有发现作弊写法（无 `.only`、`expect(true)`、空测试体、`as any`）。

| # | 问题 | 位置 | 状态 |
|---|---|---|---|
| 1 补 | 新用例直接调用 `retireFinishedBackgroundTasks(now)`，没有验证定时器会自动触发 | `test/background-tasks.test.ts:54-100` | 只记录（并入第 1 条的代码侧待办） |
| 3 | 设置窗口启动超时继续放宽：等待 10s→45s，`beforeEach` 30s→60s，可能掩盖冷启动导入变慢；违反 `docs/test/index.md`「单独评估执行方式」 | `test/settings-window-boot.test.ts:103,120` | 只记录；建议先记录实际冷导入耗时再定上限 |
| 4 | 重排构建改为租用后台 PDF 引擎，`pdf.md:24` 仍写「另有一个按需创建的专用实例」 | `test/pdf-reflow-build-engine.test.ts`；`src/lib/pdf/reflow/builder.ts:69` | **文档已改**：`docs/frontend/pdf.md:24` 写明后台引擎按持有者计数、空闲 15s 销毁；重排构建租用它并打开源文档私有副本，失败时回退共享实例且不销毁 |
| 5 | 构建引擎空闲释放 30s→5s，「队列静置即释放」，文档未写 | `src/lib/pdf/reflow/preview.ts:44` `BUILD_DOCUMENT_IDLE_MS = 5_000`、`:776` | **文档已改**：并入 `pdf.md:24`（静置 5s 关闭私有副本并归还租约，新任务入队取消待释放） |
| 6 | 位图缓存改为 LRU + 字节预算，「替换后只计新尺寸」用例只断言 `toBeDefined()`，丢了「被替换位图返回以便释放」的覆盖 | `test/pdf-page-bitmap-cache.test.ts:26-60` | 只记录；建议补两条断言 |
| 7 | 作业级失败一律显示「部分译文」入口，`translate.md` 没讲清没有译文时归哪类 | `test/pdf-layout-translate-lifecycle.test.ts:772-794` | **文档已改**：`docs/frontend/translate.md` 片段失败一条后补「共享全文任务以失败结算时，无论是否发布过译文都走警告按钮和部分译文入口」 |
| 8 | `4853832bb fix(test)`：tester 同一提交改写了 `library.md` 列宽规则，并删掉「已保存宽度大于视口、窄窗口横向滚动」（[90, 5]）场景 | `test/library-column-widths.test.ts`；`docs/frontend/library.md` | 只记录；建议补回场景，`library.md` 措辞由功能作者确认。违反文档：无（违反的是团队角色分工约定，`AGENTS.md` 没有这条；第 2 批更正） |
| 9 | `f8c010c43 test(zotero)` 提交里含生产代码重构（`zotero-migrate-dialog.tsx` -120 行，新增 `zotero-migrate-selection.ts` +135 行） | `src/components/dialogs/`、`src/lib/paper/import/` | 只记录；建议拆出重构交开发评审。违反文档：无（违反的是团队角色分工约定，`AGENTS.md` 没有这条；第 2 批更正） |
| 10 | IR 缓存去掉整份 `layout.json` 哈希，改为按提取读取的字段判定 miss（格式版本 1→2，算法版本 5→6），属于加强 | `src/lib/pdf/reflow/cache.ts`；`test/pdf-reflow-cache.test.ts:427-668` | **文档已改**：`docs/frontend/translate.md`「字符 IR 持久化缓存」的键与读取校验两条 |
| 11 | `c34feaae4`：任务列表往返保存会改 `*` 列表标记，测试有意不断言 | `test/editor-task-list-roundtrip.test.ts` | 只记录；需确认不违反 Obsidian 兼容约定 |
| 12 | `73de85ff1`（chatgpt 引用）、`8feb1c5af`（夜间模式）提交没写清防什么故障、缺什么覆盖、运行成本 | — | 只记录；建议在 #33 确认是否长期保留 |
| 13 | 约 20 个测试文件各自补 `isTabletWorkspace: () => false`，没走 `test/helpers/tauri.ts` 的 `makeTauriPlatform` | `test/` | 只记录；后续收进 helper |
| 14 | fixture 缺失时静默跳过：`pdf-citation-dest-keys.test.ts:116,822,877`、`pdf-reflow-crop.test.ts:115` | `test/` | 只记录；需确认 CI 有这些 fixture |
| 15 | 大量未跟踪测试文件（`mobile-startup`、`tablet-*`、`plugin-command-arguments` 等），提交前要删除或写保留理由 | `test/` | 只记录 |
| 16 | `library-multi-select.test.ts` stub 了 `localStorage`，`afterEach` 没 unstub | `test/library-multi-select.test.ts` | 只记录 |

提交处理建议：`f8c010c43` 拆出重构；`4853832bb` 补回场景；其余（`5e9076d4a`、`b953f3fa1`、`1646caca9`、`94408ecab`、`0600ebf94`、`94e33a327`、`6747baf54`、`1570e70a5`、`73de85ff1`、`8feb1c5af`、`c34feaae4`）保留。

本批检查：vitest 跑了 7 个文件 178 个用例全部通过（18.66s）；全量 `pnpm test`、`cargo test` 未跑，未跟踪的新测试文件未逐个审。

## 第 2 批

共 17 条：严重 0、一般 6、建议 11。要求搜的违规模式（`origin === "api"`、用路径拼面板 id、标签处理里的 `.api.close()`、多出的 `vaultHold` 调用方、新增手拼 Vault 路径、新的重复延迟广播）都没有命中。

### 一般

| # | 问题 | 位置 | 违反文档 | 状态 |
|---|---|---|---|---|
| 1 | 过期的那次运行会停掉新 Bridge：代次检查 `run !== generation` 只在 `bridgeStop()` 之后做，`bridgeHostStatus`、`fetchSystemHostName` 两次 await 后都没查；连续切两次 Vault 时，第 1 次运行可能在第 2 次 `bridgeStart(B)` 之后才 stop，Bridge 一直停着；过期运行的异常也照样 `notifyError` | `src/hooks/use-bridge-vault-follow.ts:56-74`（:68） | 无（Vault 代次竞态） | 只记录；建议每次 await 后查代次、stop/start 串行化、过期错误静默丢弃。Lead 建议 tablet 做完设置页 UI 后修，等用户确认 |
| 2 | 关闭正文会连带关闭配对的译文栏（`readingPairCloseIds`），但 `AGENTS.md` 只写了连带关闭 NOTES；移到新窗口走 `tabsAfterMovedView`，不经过这条路径，正文移走后译文栏留在源窗口，`findTranslationSourceId` 返回 null，双栏高亮和滚动同步断开 | `src/lib/workspace/tabs/notes-split.ts:229-241`（:235） | `AGENTS.md` 窗口与布局契约「关闭、移动和阅读」 | **已确认（用户 11-27 决定）**：关闭正文时译文栏一起关闭；正文移到别的窗口时译文栏一起移过去。已写进 `AGENTS.md`「关闭、移动和阅读」和 `docs/frontend/workspace.md`（写成要求，不写已验证）；代码由 developer 修改中 |
| 3 | 在 ⌘\ 拆分副本上把模式从对照切到原文或译文，会关掉正文的译文栏并把焦点切回拆分视图：`closeTranslationTab` 只按归一化路径找 `pane === "translation"`，不判断 `paperTab.pane`；而 `findTranslationPaneForPaper` 对 split / translation 明确返回 null，两处做法相反 | `src/lib/workspace/viewer-actions.ts:770-785` | 跨视图配对应认正文视图 id 的约定 | 只记录；建议复用 `findTranslationPaneForPaper(tabs, paperTab)` |
| 4 | 用户选的 Agent 可能被临时状态改写：`selectedAgentId` 不在当前选项里就自动改选；catalog / registry 过渡时（平板在本地与 Bridge Vault 间切换、连到另一台电脑、catalog 只加载一半）会改掉用户选择。`setSelectedAgentId` 是否写进偏好未核实 | `src/components/agent/use-agent-panel.ts:311-329` | 无 | 只记录；建议只在 catalog 明确报告禁用 / 删除时回退，或只改会话选择不写偏好 |
| 5 | 平板窗口 hook 只在挂载时查一次 `[data-tablet-workspace]` / `[data-group]`（依赖 `[]`）；工作区后渲染（先显示欢迎页）或切 Vault 重挂载时，Observer 挂在 null 或已卸载节点上，手势把手不再更新 | `src/hooks/use-android-tablet-window.ts:74-99` | 无 | 只记录；建议在 document 层观察子树，或由工作区组件传 ref |
| 6 | 远端 `bridge:event:*` 固定用全局 `localEvents.listen`，忽略传入的窗口级 target，平板上的 Agent 事件不再按窗口隔离 | `src/lib/core/workspace-transport.ts:299` | `AGENTS.md`「Agent 监听按窗口订阅」（平板目前只有一个窗口，影响有限） | 只记录；建议远端事件也走 `target.listen` |

### 建议

| # | 问题 | 位置 | 状态 |
|---|---|---|---|
| 7 | `refresh()` 结果可能晚于 `listenBridgeStatus` 推送到达，用旧值覆盖新状态；`useFailRunsOnBridgeLoss` 遇一次短暂断线（含 noVault）就把运行中的会话全判失败，重连后无法恢复 | `src/components/agent/hooks/use-agent-bridge-gate.ts:38-55、86-92` | 只记录；建议结果加序号、判失败前留宽限期 |
| 8 | `tablet-ink.json` 损坏后 `JSON.parse` 抛错，每次 reload 都弹错，写入前要先读所以写入也一直失败；本地写整读整写、不带 `expectedVersion`，同步来的并发修改会丢 | `src/lib/pdf/tablet-ink.ts:35、58-67` | 只记录；建议解析失败先备份再重建，本地写带版本 |
| 9 | `paths.includes(...)` 直接比原始字符串，没归一化 | `src/components/viewer/pdf/hooks/use-tablet-ink.ts:45-51` | 只记录；建议用 `pathKey` / `normalizePath` |
| 10 | Bridge（`remote:bridge-…`）和 SFTP 路径走进 plugin-fs 的 `stat` 必然抛错，这两类 Vault 永远没有封面；每张封面把整份 PDF 读进内存，并发上限 2 只限渲染；中止的任务不出 waiting 队列 | `src/lib/pdf/library-thumbnail.ts:47-54` | 只记录；建议远端路径跳过或改走 RPC，中止时出队 |
| 11 | 每个页面层都在 document 上挂一个 `passive:false` 的 touchstart 监听，N 页 N 个（清理正确），拖慢滚动响应 | `src/components/viewer/pdf/layers/tablet-ink-layer.tsx:266` | 只记录；建议提到 viewer 级共享一个 |
| 12 | transfer 列表放的是 `.buffer`；`redacted` / `formulaPdfs` 若是同一 ArrayBuffer 的 subarray，会 `DataCloneError` 或把调用方其他数据一起 detach（需对照 `write-job.ts` 确认） | `src/lib/pdf/reflow/write-client.ts:101-108` | 只记录；建议去重，且只在 view 覆盖整个 buffer 时 transfer |
| 13 | 按路径配对，同一路径只命中第一个译文栏，与 `findTranslationSourceId` 一致，可接受 | `src/lib/workspace/tabs/translation-split.ts:77-96` | 只记录；建议补单测覆盖正文 / 拆分 / NOTES 三种关闭顺序及「关闭正文同时关闭译文栏」 |
| 14 | `getSavedTabletBridgeVault()` 排在 session 检查之前：存了 Bridge 键时，即使本窗口 sessionStorage 已有 Vault 也返回 null | `src/lib/vault/session.ts:58` | 只记录；请确认是否有意并补注释 |
| 15 | 登录后按 2/5/10/20 秒重复 refresh，卸载时不清定时器（旧代码；不是 `AGENTS.md` 说的「四次延迟广播」） | `src/components/agent/use-agent-panel.ts:362-366` | 只记录；建议记下 timer 卸载时清掉 |
| 16 | Biome 报错：`src/lib/vault/tablet-location.ts`（格式）、`src/lib/vault/tablet-vault-actions.ts:7`（import 排序），都是新文件；`test/development-plugins.test.ts` 另有 2 个同类错误 | — | 只记录 |
| 17 | Biome 警告 `useTemplate` | `src/lib/bridge/file-cache.ts:20` | 只记录 |

本批检查：`pnpm exec tsc --noEmit` exit 0；`pnpm exec biome check src test`（未加 `--write`）exit 1，4 个错误、16 个警告、9 条 info。未审：`docs/frontend/*.md` 与 `docs/bug_fix` 正文未逐篇对照；reflow 的 `write.worker.ts`、`write-job.ts`、`pdf-write.ts`、`formula-engine.ts`；mobile / settings / plugins 组件 diff；agent composer 与 editor toolbar diff；大部分 PDF hooks 与 layers diff；`dock-workspace.tsx` 捕获阶段处理（只确认 `.api.close()` 只出现在注释里）；i18n 与 CSS；未启动应用做运行时复现。

## 第 3 批（`cli/`）

共 18 条：严重 2、一般 9、建议 7。本批只记录：`docs/backend/cli.md`、`docs/backend/plugins.md`、`SKILL.md`、`commands.md` 的修改都等用户确认，确认前不动。

### 严重

| # | 问题 | 位置 | 违反文档 | 状态 |
|---|---|---|---|---|
| 1 | 随包 CLI 技能参考缺少 `## agentero plugin` 下 11 个子命令（install、list、inspect、info、enable、disable、grant、revoke、remove、logs、run），其余命令与 clap 一致；`generate-cli-skill-reference.mjs --check` 两次都报 out of date，CI cli-tests（`.github/workflows/ci.yml:129`）会失败 | `src-tauri/skills/agentero-cli/references/commands.md`；`SKILL.md:3`（`version: 23`） | `docs/backend/cli.md:814`（改 flags 后运行 `pnpm cli:skill-ref` 并提高 `SKILL.md` 整数 version） | **已开 issue #53；已修复（未提交，CI 待推送后确认）**：developer 用 `pnpm cli:skill-ref` 重新生成 `commands.md`（新增 `agentero plugin` 一节 11 个子命令，+96 行），`SKILL.md` version 23→24，`--check` 由 exit 1 变为 exit 0（见 #53 评论）。另：`commands.md` 在审查开始前有未提交修改，审查期间被覆盖，之后被 checkout 还原；现在的文件是重新生成的版本（见「团队角色分工」） |
| 2 | #37（Windows 上 `--help`、`--version`、`ui actions` 挂几小时）的修复没有证据表明有效：修复只是把 `settings.json` 读取挪到 clap 解析之后、`ui` 下跳过；但 Windows 上 `read_to_string` 读普通文件不会无限阻塞（被锁直接报错），`request_local` 修复前就有 10s 期限，都解释不了挂几小时。能复现阻塞的只有 `#[cfg(unix)]` FIFO 用例（:36、:52、:93）；Windows 用例（:98-104）只验证空配置下 `ui actions` 12s 内返回 `no_ack`，修复前也能通过 | `cli/src/main.rs:393`；`crates/agentero-core/src/features/paper/import/institution_proxy/kind.rs:151-155`；`cli/tests/cli_startup.rs:98-104` | #37 待办：复现并定位阻塞点；`--help` / `--version` 不依赖运行时连接 | **已在 #37 评论**，issue 保持 open。建议关闭前在 Windows 复现，用 procdump 抓栈；重点排查 `try_run_pdf_parse_worker`、`AGENTERO_PLUGIN_WORKER` worker 分支（`main.rs:309-315`）、被 harness 继承的 stdin / 管道句柄、已安装版 `AppData/Local/Agentero/cli` 的启动路径 |

### 一般

| # | 问题 | 位置 | 违反文档 | 状态 |
|---|---|---|---|---|
| 3 | `--help` 路径新增读取 `plugins.json`：任一参数等于 `--help` / `-h` / `help` 就读取并解析插件注册表，`help` 只是普通参数值也会触发（如 `agentero paper search help`）；`cli_startup.rs` 只把 `settings.json` 换成 FIFO，没覆盖 `plugins.json` | `cli/src/main.rs:374-376`；`cli/src/commands/plugin_clap.rs`（register → `plugin::packages()`）；`crates/agentero-plugin-service/src/lib.rs:38-40` | #37 待办：`--help` 不依赖运行时 IO | 已并入 #37 评论；建议只在第一个位置参数是未知命名空间或根命令 `--help` 时加载插件，补 `plugins.json` 为 FIFO 的 unix 用例 |
| 4 | 又出现按错误消息字符串猜错误码：`failure()` 用 `message.split(':').next()` 映射；`main.rs:342` 对 `rewrite_namespace` 返回的 String 再拆一次；`plugin.rs:300` 先 `map_err(\|e\| e.to_string())` 把 CliError 变成 `"code: message"`（`error.rs:105-108` 的 Display）再交给 main 拆。根源是 `agentero-plugin-service` 公开 API 返回 `Result<_, String>` | `cli/src/commands/plugin.rs:63-78`、`:300`；`cli/src/main.rs:342`；`cli/src/commands/plugin_clap.rs:139-197`；`crates/agentero-plugin-service/src/lib.rs:38-51` | `79ee92f54` / #15：类型化错误，不从消息猜错误码 | 只记录；建议给 plugin-service / plugin-host 定义带 `code()` 的 `PluginError` 枚举，`rewrite_namespace` 直接返回 CliError |
| 5 | 插件错误码大多被归并成 `plugin_failed`：`failure()` 白名单缺同文件产生的 `plugin_invalid_package`、`plugin_install_limit`；文档列出的 `plugin_timeout`、`plugin_exception`、`plugin_worker_failed`、`plugin_worker_start_timeout`、`plugin_frame_too_large`、`plugin_invalid_frame`、`plugin_call_limit`、`plugin_network_status`、`plugin_operation_unavailable` 也都会变成 `plugin_failed` | `cli/src/commands/plugin.rs:65-76`、`:180`、`:184` | `docs/backend/plugins.md:176-208` 错误码表 | 只记录；建议与第 4 条一起改类型化错误，改造前至少补全白名单 |
| 6 | 插件参数错误退出码是 1 不是 2：`failure()` 一律返回 Business(1)，`plugin run --args 'bad json'` 得到 `plugin_invalid_arguments` + 1，而 `agentero hf daily --limit x` 得到同一错误码 + 2 | `cli/src/commands/plugin.rs:77`、`:373`；`cli/src/main.rs` 命名空间错误分支 | `docs/backend/cli.md:49-59`（参数错误退出码 2） | 只记录；建议 `invalid_arguments`、`unknown_entry`、`invalid_schema` 统一返回 Usage |
| 7 | `cli.md` 错误码表没有任何 `plugin_*`；`:59` 写「clap 层参数解析错误在 `--json` 下不包信封、退出码 2」，但插件命名空间的解析错误在 `--json` 下会包信封（`main.rs` 的 Err 分支），两条路径行为不同，文档没写 | `docs/backend/cli.md:40-59` | 同左 | **已定（11-27）**：由版本追踪 worker 改代码并补 `cli.md`（插件错误码与退出码，注明命名空间解析错误包信封） |
| 8 | `sync configure` 静默删掉桌面端配置的镜像：写入用 `VaultSyncConfig::new(cfg.clone())`，而 `new()` 固定 `mirrors: Vec::new()`；`status` 只输出 primary，看不到 mirrors | `cli/src/commands/sync.rs:242-245`、`:198-202`；`crates/agentero-core/src/features/sync/config.rs:539-550` | 无明确条目，有数据丢失风险 | 只记录；Lead 已问用户是否提前单独修。建议保留 `existing.mirrors` 只换 primary，`status` JSON 加 mirrors（敏感字段掩码），补「configure 后 mirrors 不丢」测试 |
| 9 | `describe` 的插件条目与动态注册不一致：插件追加进 ops，但标题仍是 `{summaries.len()} curated ops`，不计插件；插件条目字段结构（cli、input、output、stability）与内置 op 不同；`descriptions().unwrap_or_default()` 吞掉注册表损坏；`descriptions()` 不像 register 那样过滤无效包和命名空间冲突包，会列出实际调用不了的命令 | `cli/src/commands/describe.rs:16`、`:21-24`、`:78`；`cli/src/commands/plugin.rs:97-114` | `docs/backend/cli.md:841`（describe 与动态注册一致） | 只记录；建议复用 register 过滤，标题分开计数，注册表出错时在 lines / warnings 提示 |
| 10 | `cli/tests` 没有任何插件集成测试（`grep plugin cli/tests/*.rs` 无结果）：install、grant、命名空间分发、`--help` 动态注册、内置命令优先于插件命名空间、JSON 信封、退出码都没覆盖 | `cli/tests/` | 无 | 只记录；建议用临时 `XDG_CONFIG_HOME` + 不联网的最小插件补冒烟测试 |
| 11 | 授权 scope 键在 Windows 上可能和桌面端对不上：键用 `canonicalize()` 后的路径，Windows 上是 `\\?\E:\...`；CLI 与 service 一致，但没找到桌面端写 scope 键的代码，若桌面端用非 verbatim 路径，两端授权互相看不到（`sync.rs` 的 `entry_for` 注释处理过同类问题） | `cli/src/commands/plugin.rs:116-120`（`vault_key`）；`crates/agentero-plugin-service/src/lib.rs:319-320` | `docs/backend/cli.md:818-820`（授权按 Vault 隔离、两端共享注册表） | **已定（11-27）**：两端统一用 `dunce::canonicalize`，由版本追踪 worker 改代码和 `cli.md` |

### 建议

| # | 问题 | 位置 | 状态 |
|---|---|---|---|
| 12 | 命名空间匹配用精确比较，而冲突检测（:144）和 `builtin_namespace` 忽略大小写；`agentero HF daily` 会落到路径简写分支，报错难懂 | `cli/src/commands/plugin.rs:296` | 只记录；建议统一比较方式 |
| 13 | `packages()` 出错时回退普通参数解析；`plugins.json` 损坏时 `agentero hf daily` 被当成路径简写或未知子命令，用户看不到 `plugin_invalid_registry` | `cli/src/commands/plugin.rs:288-291` | 只记录 |
| 14 | `describe` 的 summary 固定取 `"en"`，帮助按 `locale()` 选语言（`plugin_clap.rs:10`），与 `cli.md:841`「按 LC_ALL / LANG 选择」不一致 | `cli/src/commands/plugin.rs:105` | 只记录 |
| 15 | 非测试路径用 `expect("validated registry")`，不变式目前由 `PluginsDocument::from_value`（`crates/agentero-core/src/plugins.rs:87-90`）保证，但万一 panic 会以 101 退出、不走 JSON 信封；`ui.rs:374、390、481、496、613` 的 expect 是固定结构序列化或取 clap 值，可保留 | `cli/src/commands/plugin.rs:164、181、204、246、351` | 只记录；建议改 `ok_or_else(\|\| failure("plugin_invalid_registry"))` |
| 16 | 超时后只删 `.request`，应用晚到写出的 `.response` 要等最大存活期才清理；`request_local` 在 async run 里调用阻塞的 `std::thread::sleep`，以后并发执行需注意 | `cli/src/commands/ui.rs:676-690` | 只记录 |
| 17 | 帮助类用例超时只有 3s，debug 冷启动加 Defender 扫描易偶发失败；`ui actions` 用例 12s 对 CLI 内部 10s 只剩 2s 余量；只隔离 `XDG_CONFIG_HOME`，Windows 上 data / cache 仍写真实 AppData | `cli/tests/cli_startup.rs:22、63、78` | 只记录；建议放宽超时并隔离 data / cache |
| 18 | 新增两行超过 100 列，像是没跑 rustfmt，`cargo fmt --check` 可能失败 | `cli/src/commands/sync.rs:124`；`cli/src/main.rs:393` | 只记录 |

本批检查：`generate-cli-skill-reference.mjs --check` 失败（第 1 条）；grep 非测试路径的 unwrap / expect 和按字符串映射错误码（第 4、15 条）；`ui` 的 `--fields` / `--match` / `--compact` / assert / scroll 与文档、技能参考对照一致；`cargo test -p agentero-cli`（独立 target-review 目录）15:14 仍在编译，结果放进总览。未审：`cli_mvp.rs`、`cli_sync.rs` 逐条用例；ui wait / assert 判定细节；`6231e45b4`、`ac1e6ea8e` 的前端实现；新的插件命令面板入口能否由 `agentero ui` 触发（`AGENTS.md` 要求所有 UI 控件都能由 `agentero ui` 触发）；其他未改动的 `commands/*`；`mcp.md`、`api.md` 与实现逐条对照；桌面端 scope 键格式（第 11 条）。

## 第 4 批（`src-tauri/`）

共 20 条：严重 3、一般 9、建议 8。最大风险在移动访问的安全边界上。

### 严重

| # | 问题 | 位置 | 违反文档 | 状态 |
|---|---|---|---|---|
| 1 | 旧 Bridge RPC 能读写隐藏文件和托管文件：`vault_relative_path` 只拒绝 `..`、根和盘符，不拒绝以 `.` 开头的路径和 `marks`、`metadata.json` 等托管文件。已配对设备可写 `.agentero/catalog.sqlite`、`.agents/skills/*/SKILL.md`（相当于向 Agent 注入指令）或 `.git/*`，也能分块读出整个 `catalog.sqlite`。新的平板代码（`tablet_rpc.rs:189-252` 的 `visible_relative` / `editable_path`，测试在 `:286-293`）已禁止这些路径，新旧规则不一致，新边界等于没加 | `src-tauri/src/integration/bridge/host.rs:1493-1513`（`vault_read_text` / `vault_write_text`）、`:1514-1537`（`bridge_file_info` / `bridge_read_bytes`）、`:1878-1916`（`vault_relative_path`） | `docs/backend/bridge-direct.md:27`（任意路径不在注册表范围内） | **已处理（未提交）**，#54。11-27 核对：`vault_read_text` / `vault_write_text` / `bridge_file_info` / `bridge_read_bytes` 改走 `tablet_rpc::editable_path`，`bridge_paper_pdf_info` 走 `resolve_relative` 并跳过以 `.` 开头的 PDF（`host.rs:1564-1605` 分发，`:1855-1915` 实现）；`paper_get` 等的 `path` 经 `visible_relative`（`:1612`、`:1628`、`:1639`）；回归测试 `legacy_rpcs_refuse_hidden_and_managed_paths`（`:2144-2175`）。`vault_relative_path` 只剩 `workspace.rs:254` 在用。`bridge.md:76`、`:122`、`:130`、`:172` 已同步 |
| 2 | 吊销设备后，已认证的 Relay 数据通道不断开：只有离线直连 `run_offline_direct_session` 订阅了 `device_revoked`；`run_data_channel` 认证后不记录 `device_id`，也不监听吊销信号，被吊销设备在断线前保有完整的 RPC 和事件访问权，挂在这条通道上的直连链路也一样 | `host.rs:435-445`、`:580`、`:599`、`:681` 起的 `run_data_channel` | `docs/backend/bridge.md:36` 的吊销语义；文档没写已有连接怎么处理 | **已处理（未提交）**，#55。用户 11-27 定为：吊销后立即断开该设备的所有已有连接，之后的请求一律拒绝。11-27 核对：`revoke_device` 写表后发 `device_revoked`（`host.rs:435-444`）；`RevocationWatch` 认证后绑定设备 id，设备表读不出按已吊销处理（`:572-616`）；`run_data_channel` 的 select 分支关闭直连链路（`close(b"revoked")`）并 `dual.close()`（`:798-803`），同一轮已读到的消息处理前再查一次（`:866-872`）；离线直连会话同样监听（`:628`、`:647`）；测试覆盖其他设备被吊销时不断开（`:2114-2125`）。`bridge.md:72` 已改为已修复（未提交），`server-p2p.md:9` 删去旧缺口 |
| 3 | Android SAF 导入去掉前导点，`.agentero` 变成 `agentero`：`copyTree` 对每个子项调用 `sanitizeName`，其中有 `.trimStart('.')`；导入后 `.agentero/`、`.agents/`、`.git/` 前导点都丢，Catalog 和 Vault 标识随之丢失，`storageInfo`（:142）也认不出导入的库。`:255-290` 没读，`importTree` 是否另行处理不确定 | `src-tauri/gen/android/.../VaultStoragePlugin.kt:314`、`:551-559` | `AGENTS.md`「论文结构化 metadata 以 `.agentero/catalog.sqlite` 为准」 | **已处理（未提交）**，#56。11-27 核对：SAF 子项改用 `VaultPaths.entryName`，只替换非法字符、拒绝 `.` / `..`，保留前导点（`VaultPaths.kt:44-53`，`VaultStoragePlugin.kt:314-321` 的 `copyTree`）；只有新建的顶层 Vault 名用 `vaultName` 去前导点（`VaultPaths.kt:28-40`）；`copyToShared` / `deletePrivateDir` 只接受直接位于应用存储根下、带 `.agentero` 标记目录的真实目录（`VaultPaths.kt:71-90` 的 `privateVault`，`VaultStoragePlugin.kt:407-418`）。`mobile.md:7` 已同步 |

### 一般

| # | 问题 | 位置 | 违反文档 | 状态 |
|---|---|---|---|---|
| 4 | Android 私有目录的删除和复制范围过宽：`privateDir` 接受 dataDir、filesDir 和外部 files 目录下任意子目录；`deletePrivateDir` 可递归删掉 `databases`、`shared_prefs` 或 Bridge 身份目录，`copyToShared` 可把放着 Ed25519 私钥的目录复制到公共 Documents | `VaultStoragePlugin.kt:368-388`、`:392-399`、`:401-411` | `docs/backend/bridge.md:31`（身份文件只允许 owner 读取） | 只记录；建议只允许专用 Vault 容器目录，并要求目标里有 `.agentero` 标记 |
| 5 | 同步的覆盖和预览没有附加 Agentero 会话：`sync_configure`（:211）、`perform_sync`（:298）都调 `attach_agentero_session`，覆盖和预览没调且 binding 不可变，对 Agentero 云后端缺凭据；预览不拿 `SyncLock`，可能与进行中的同步并发 | `src-tauri/src/integration/sync/commands.rs:401-415`、`:434-457` | 无 | 只记录；建议两处 `let mut binding` 并附加会话，预览也拿锁或租约 |
| 6 | async RPC 里直接做阻塞 IO（`files::write`、`read_resolved_text`、`marks::*`、`update_meta`、`purge_item`、`purge_all`、`list_trash`；`fs::write` 最多 8 MiB），`purge_all` 递归删除整个回收站；同批代码 `workspace.rs:142`、`tablet_paper_ops.rs:263`、`:309` 用了 `spawn_blocking`，写法不统一 | `tablet_rpc.rs:63-155`；`tablet_paper_ops.rs:86`；`host.rs:1493-1537` | 无 | 只记录；建议 dispatch 里给同步分支统一包 `spawn_blocking` |
| 7 | `bridge_read_bytes` 每读一块（256 KiB）都对整个文件重新算 SHA-256，100 MB PDF 约全量读 400 次，总 IO O(n²)，且在 async 里阻塞（既有问题） | `host.rs:1825-1826`、`:1860-1869` | 无 | 只记录；建议按 `(path, size, mtime)` 缓存哈希，或分块只比对 size / mtime、读完再校验 |
| 8 | 等待配对时数据通道整体卡住最长 300s：`wait_for_pairing(...).await` 写在 select 循环体内，期间不响应 stop、不回 Ping、不读帧，`bridge_stop` 要等配对结束；配对请求没有频率限制，每个新连接都能触发一次 `bridge:pair-request` | `host.rs:880` | 无 | 只记录；建议改成 select 分支与 `stop.changed()` 竞争，按 serverId 或连接限制待处理配对数 |
| 9 | 编译状态和清理比对 Vault 路径的方式不一致：status 用 `Path::new(&job.vault_path) != root.canonicalize()?` 精确比较，Windows 上 canonicalize 加 `\\?\` 前缀，桌面端入队的普通路径匹配不上；clean 两边都用 `canonicalize_best_effort` | `src-tauri/src/features/writing/remote_compile.rs:167`，对照 `:205-210` | `AGENTS.md` Windows 路径规则 | 只记录（需确认）；建议比较前两边都 `canonicalize_best_effort` |
| 10 | 带 `\\?\` 前缀的 Bridge 根路径被 `to_string_lossy()` 作为 `vault_path` 传给 `wiki_move`、`import_local_pdfs`；若 `WikiIndexState` 等按路径字符串作键，会与桌面端打开的同一 Vault 对不上 | `host.rs:263`；`tablet_fs.rs:110`；`tablet_paper_ops.rs:90` | Windows 路径规则 | 只记录（需确认）；建议用 dunce 风格简化路径或在入口统一规范化 |
| 11 | Bridge 核心硬编码 Google Drive RPC：`gdrive_accounts`、`gdrive_list`、`gdrive_import` 直接调 `integration::plugins::google_drive`，只查账号的 `mobile_access`，不查当前 Vault 是否启用了 google-drive 插件 | `host.rs:1430-1476` | `AGENTS.md`「产品范围与插件系统」（其他服务做成插件、按 Vault 启用，核心不依赖插件） | 只记录；建议改为经插件宿主暴露，至少检查该 Vault 是否启用插件 |
| 12 | 文档与代码不一致（6 处） | 见右 | — | 见下表 |

第 12 条逐处处理（都先核对了当前源码）：

| 处 | 不一致 | 处理 |
|---|---|---|
| a | `docs/backend/bridge.md:15-19` 仍把 `protocol.rs`、`identity.rs`、`crypto.rs`、`messages.rs`、`relay.rs` 列在 `src-tauri/src/integration/bridge/` 下，实际已移到 `crates/agentero-bridge/src/`；表里缺 `tablet_*.rs` 和 `workspace.rs` | **文档已改**：模块表拆成 `crates/agentero-bridge/src/`（含 `direct.rs` / `direct_network.rs`、`client.rs` 核心）和 Tauri 侧两张表，补上 `workspace.rs`、`tablet_rpc.rs` 及其下挂的 `tablet_fs.rs` / `tablet_marks.rs` / `tablet_paper_ops.rs` |
| b | `bridge.md:31` 说身份文件经 `write_private_json` 以 owner-only 原子写入，`:138`「已知限制」却说先 `fs::write` 再 chmod、写入不是原子的 | **文档已改**，以 `:31` 为准：`write_private_json`（`crates/agentero-bridge/src/identity.rs:431`）调用 `agentero_core::fs::json_store_with` + `AtomicOpts::OWNER_ONLY`，经同目录临时文件再 `fs::rename` 替换（`crates/agentero-core/src/fs/store.rs:57-82`），Unix 临时文件建时即 `0600`。「已知限制」改为：写入中断不会留下残缺 JSON；Windows 不单独收紧权限、继承目录 ACL；已存在但损坏的文件仍会让 `load_or_create` 失败 |
| c | `bridge.md` 的 RPC 表缺约 19 个平板方法，也没写它们的路径规则 | **文档已改**：按 `tablet_rpc.rs:22-42` 的 `METHODS` 和 `dispatch`（:63-155）补「平板 Vault 方法」表；写明 `dispatch_rpc` 的分发顺序（`host.rs:1406-1427`）、`visible_relative` / `resolve_relative` / `editable_path` 三层路径规则（`tablet_rpc.rs:189-252`），注明 `writing_compile_status` 靠 `writing_` 前缀兜底、旧方法仍只经 `vault_relative_path` |
| d | `docs/frontend/mobile.md:7` 仍说 Android 是「纯远程客户端」，实际已有本地 Vault 存储 | **文档已改**：手机仍是远程客户端；平板经 `android_storage.rs` + `VaultStoragePlugin.kt` 在 `Documents/Agentero` 下分配 Vault、SAF 导入、私有目录复制到共享目录 |
| e | `src-tauri/src/integration/bridge/mod.rs:1-5` 的模块注释仍说本模块持有身份、配对表和 offer 格式 | 只记录：代码注释，不由文档 worker 改，交 developer |
| f | `src-tauri/src/app/bindings_test.rs:8-13` 说 client 命令「只在 iOS 分支注册」，实际 Android 分支也注册了（`handlers.rs:293-302`）；Android 的 12 个命令（`android_storage_*`、`set_android_*`）不进 bindings，排除说明里也没写 | 只记录：代码注释，交 developer |

### 建议

| # | 问题 | 位置 | 状态 |
|---|---|---|---|
| 13 | `update_meta` 里两行完全一样，都是 `resolve_relative(root, &format!("{relative}/metadata.json"), true)?;`，疑似复制粘贴，原意可能是检查 marks 等另一个文件 | `tablet_paper_ops.rs:159-160` | 只记录；请确认本意后修正（当前源码确认仍是两行相同） |
| 14 | `move_args` 禁止移动 `papers`，但 `path_trash` 只走 `resolve_relative`，可以把整个 `papers` 放进回收站 | `tablet_paper_ops.rs:256-260`，对照 `tablet_fs.rs:97-98` | 只记录；建议两边规则对齐 |
| 15 | `paper_get`、`paper_set_is_read`、`paper_set_tags` 不校验 path，`paper_update_meta` 却校验；`bridge_paper_pdf_info` 用 `is_file()`，会跟随符号链接、选中隐藏 PDF，后面 `file_info` 的 `strip_prefix` 只做字面比较，可能返回 Vault 外目标的 size 和 sha256 | `host.rs:1538-1570`、`:1795-1811` | 只记录；建议统一走 `visible_relative`，选 PDF 时排除符号链接和隐藏文件 |
| 16 | `vault_info` 先放 `CAPABILITIES` 再 `extend(METHODS)`，有 10 项重复；`writing_compile_status` 列在 `METHODS` 里，`dispatch` 没有这个分支，靠 `host.rs:1425` 的 `writing_` 前缀兜底 | `workspace.rs:44-96`；`tablet_rpc.rs:22-42` | 只记录；建议能力列表只保留一个来源 |
| 17 | `vault_read_text_versioned` 先把全文读进内存再序列化，之后才查 12 MiB 上限 | `tablet_rpc.rs:74-76` | 只记录；建议先用 metadata 查大小 |
| 18 | `visible_relative` 不拒绝 `CON`、`NUL`、`AUX`、`COM1`、`LPT1` 等 Windows 保留设备名（带扩展名的也不拒绝） | `tablet_rpc.rs:189-201` | 只记录；违反 Windows 路径规则，建议补上 |
| 19 | `AGENTERO_GDRIVE_CLIENT_SECRET` 编译期注入，可从安装包提取 | `src-tauri/build.rs:42-45` | 只记录；建议文档注明它不算机密，并确认用的是 PKCE |
| 20 | `open_with` 用 `cfg(not(ios))` 门控，Android 也编译进来，落进 `all(unix, not(macos))` 分支调 `xdg-open`，Android 上没有；违反「cfg 门控与 Cargo target 一致」（未编 Android 目标，未验证） | `src-tauri/src/app/mod.rs:22-23`；`app/open_with/mod.rs:456-457` | 只记录；建议先确认 Android 是否注册了 `path_open_with*`，再决定改成 `cfg(not(any(ios, android)))` |

本批检查：`cargo check -p agentero`（独立 target-review 目录）通过，6 分 34 秒，只编 Windows 主机目标，Android / iOS 的 cfg 未验证；`handlers.rs` 与 `bindings_test.rs` 对比，桌面命令无缺漏，只在 handlers 里的是移动端命令（有意排除）；构建 WebviewWindow 的命令（`window_new`、`settings_window_open`、`feature_window_open`、`doc_window_open`、`chatgpt_sidebar_open`、`institution_proxy_login_open`）都是 async；子进程走 `prepare_command`（`compile/tools.rs:17-18` 设 `CREATE_NO_WINDOW`），`open_with::launch_cli` 隐藏控制台，范围内无漏网；删除的文件无残留引用（`host.rs:2` 的 `super::messages` 来自 `mod.rs` 对 crate 的重新导出）；E2EE 与认证：解密失败关闭通道（`host.rs:752`），未认证 RPC 被拒（:1022），事件只转发给已认证连接（:783、:791），设备挑战验签仍生效；unwrap / expect 在范围内只出现在测试里。未审：`tablet_marks.rs`（561 行）；`host.rs` 的直连、控制循环和 Agent RPC 部分；`client.rs`、`client_commands.rs`；`crates/agentero-bridge` 内部加密实现；`integration/plugins/`（broker、packages、google_drive）；`sync/scheduler.rs`；`features/agent/*` 改动；`writing/remote.rs` 大部分；`menu.rs`、terminal、vault_session、`android_theme.rs`；Android 的 `TabletWindowController.kt`、`WindowThemePlugin.kt`，`VaultStoragePlugin.kt` 的 :1-295（含 `importTree` 主体）和 :436 以后大部分；`tauri.android.conf.json`、`tauri.ios.conf.json`；文档 `remote.md`、`writing-remote.md`、`plugins.md`、`sync.md`、`agent.md`、`settings.md`、`logging.md`、`docs/bug_fix/windows-*` 与 `macos-*`。没跑测试，没编 Android / iOS 目标。

### 第 3 批补充（`cargo test -p agentero-cli` 结果）

exit 0。看到的部分全部通过：二进制单元测试 36、`cli_mvp` 22、`cli_startup` 2、`cli_sync` 6（只看了输出最后一段，前面可能还有测试目标没看到）。不改变第 3 批结论：
- `cli_startup` 在 Windows 上只跑 2 个用例，两个 `cfg(unix)` 阻塞用例没编译进来，证明不了 #37 已修好（第 2 条）。
- `disconnected_ui_action_times_out…` 用时 10.05s，离 12s 上限约 2s，加强第 17 条。
- 插件命令仍没有集成测试（第 10 条）。

## 第 5 批（`crates/`）

共 31 条：严重 2、一般 18、建议 11。插件开放的覆盖关系检查通过。与前几批重复两处：第 14 条即第 4 批第 2 条（#55），这次从 crate 侧补充；第 30 条再确认第 4 批第 12 条 b（`bridge.md:31` 与代码一致，已改）。

### 严重

| # | 问题 | 位置 | 违反文档 | 状态 |
|---|---|---|---|---|
| 1 | WebDAV journal 合并会删掉被跳过发布的本地文件：`merge(&local, &local, &files, …)` 把 local 同时当 base，本地有、目标视图没有的文件全部进入 `delete_local`；`local_changes` 在 `state.before` 命中（:256-259）或 `old.is_none() && same_file`（:263）时跳过发布，这些文件不经复核就被删 | `crates/agentero-core/src/features/sync/engine/journal.rs:356` | `journal.rs:3` 注释「A directory omission is never a removal operation」；`docs/backend/sync.md:51`「覆盖 / 删除前复核」 | **已开 issue #57**。**Lead 已定修复，已派 developer（未提交）**。结论：成立，但范围很窄（误删的是从未上传过的本地 PDF）。修法：`local_changes` 和 `merge` 用同一套 paper roots（按 base ∪ local ∪ target 计算）；删除前核对 journal 历史里有该文件的 hash，核对不到就一个都不删，直接报错。复现测试在 `crates/agentero-core/src/features/sync/engine/journal/repro_review_b5.rs`，修复时改成回归测试（并入第 18 条） |
| 2 | 校验不拦跨平台不安全路径；在不区分大小写的 vault（Windows NTFS）上，只差大小写的两个路径会让同步永久失败，并在报错前写入一部分文件。复现时远端数据没有受损、没有发布删除。保留名、结尾点或空格、非法字符、NFC/NFD 的端到端写入还没测。 | `engine.rs:974-991`（`validate_manifest`）、`:1006-1018`（`validate_tree`）；`snapshot.rs:135-143` | `docs/backend/sync.md:108` | **已开 issue #58**（第 4 条一并写入）。**Lead 已定修复，已派 developer（未提交）**。结论：部分成立，实际表现是 Windows 上同步永久卡住，远端数据没有受损。修法：apply 写入前先做大小写和 NFC 冲突预检，有冲突就一个文件都不写，报错时写出冲突路径；所有平台都拒绝发布 Windows 不可移植的文件名。远端已有路径的自动改名和迁移以后单独做，这次不做。复现测试同在 `repro_review_b5.rs`，修复时改成回归测试 |

### 一般

| # | 问题 | 位置 | 违反文档 | 状态 |
|---|---|---|---|---|
| 3 | `_ => return discard(vault)` 把 HEAD 不存在、HEAD 倒退、同版本但 `manifest_key` 不同（分叉）三种情况都当成「丢弃 pending 后继续」 | `sync/engine/recovery.rs:103` | `sync.md:108`（应先备份再停下等用户决定） | 只记录；建议只有能证明本端没发布成功才 discard，其余返回 domain error |
| 4 | `path.ends_with(".md")` 区分大小写，同一行判 `.table.json` 却先转小写；`README.MD` 两端同时修改直接 LWW，不生成冲突副本 | `engine.rs:1165` | `sync.md:56` | 并入 #58；建议统一转小写再比 |
| 5 | 刷新 token 的请求在锁外发出，回来后只比 `latest.session`；两个并发请求用同一 refresh token 刷新，提供方轮换 refresh token 时晚到的收到 `invalid_grant`，账号被误标 `GrantRejected` | `google_drive.rs:659`、`:691` | 无 | 只记录；建议按账号 single-flight，或判 `GrantRejected` 前重读 keychain |
| 6 | `derive(Debug)` 的结构体里有 `secret_key`、`session_token`、`webdav_password`、`agentero_token`，只有 `masked()` 脱敏，任何 `{:?}` 都打出明文 | `sync/config.rs:32` | `sync.md` 凭据保护要求 | 只记录；建议手写 Debug 或换 `Secret<String>` |
| 7 | `OAuthProvider`（:57）、`AuthorizedTokens`（:154）、`RefreshedToken`（:440）都 `derive(Debug)`，带明文 `client_secret`、`access_token`、`refresh_token`（目前没搜到输出处） | `oauth.rs` | `oauth.rs:14` 注释 | 只记录；建议手写脱敏 Debug |
| 8 | `webdav-journal.json` 原样写入 `remote_identity()`（URL + 用户名），recovery 用的却是哈希后的 `store_id`（`engine.rs:525`） | `journal.rs:42`、`:124` | `config.rs` 注释「callers hash it before it reaches the vault」 | 只记录；建议改存 `hash_bytes(identity)` |
| 9 | broker 调用被包在 worker 总时限里（非 CLI 5s、CLI 30s），`net.download` 的 600s 实际达不到 | `plugin-host/src/supervisor.rs:76`，对照 `plugin-host/src/lib.rs:21、23`、`core/src/plugins/net.rs:21` | `docs/backend/plugins.md:174`、`plugin-platform.md:57`（都写 600 秒） | **已处理（未提交）**：用户 11-27 定为改短。`DOWNLOAD_TIMEOUT` 改为 30 秒，与 `CLI_TIME_LIMIT` 一致（`core/src/plugins/net.rs:26`，`plugin-host/src/lib.rs:23`）；`plugins.md`、`plugin-platform.md` 已同步，不再有 600 秒描述 |
| 10 | `net.fetch` 允许 192 KiB 响应体，回复帧上限 256 KiB，JSON 转义最多膨胀 6 倍，超限时整次调用以 `plugin_frame_too_large` 失败，guest 拿不到可处理的错误 | `net.rs:13`，对照 `plugin-host/src/lib.rs:16` | `plugins.md:156` | 只记录；建议按编码后长度限制，或回专门错误帧 |
| 11 | async 函数里同步执行 tempfile / `write_all` / `sync_all` / `persist`，下载最大 512 MiB，期间占着 tokio 线程 | `net.rs:384-414` | 无 | 只记录；建议改 `tokio::fs` 或 `spawn_blocking` |
| 12 | 认证前读 hello 帧按对端声明的长度直接 `vec![0; len]`，最多 16 MiB（`MAX_DIRECT_FRAME`，:60），并发未认证连接可造成内存 DoS | `bridge/src/direct.rs:273-276` | 无 | 只记录；建议握手阶段上限约 8 KiB |
| 13 | 两个方向共用同一把 SalsaBox 密钥，帧里没有方向标记和计数器，不可信 Relay 可重放、重排或反射帧；定级要看 `messages.rs:191` 的 Seq / Ack 是否覆盖所有改数据的 RPC | `bridge/src/crypto.rs:17-43` | `bridge.md:5`「Relay 不可信」 | 只记录（需核实）；建议按方向派生密钥，nonce 用单调计数器 |
| 14 | 吊销设备不断开已认证通道；文档与代码一致，但不符合吊销的安全预期 | `bridge.md:63` | — | **已处理（未提交）**：同第 4 批第 2 条，并入 #55。revoke 时关闭该 deviceId 的 relay 和 direct 通道（`host.rs:435-444`、`:572-616`、`:798-803`）；`bridge.md:72` 已改为已修复 |
| 15 | 设备私钥以明文 JSON 存储，Windows 上只继承目录权限，没用 DPAPI 也没收紧 ACL（`bridge.md` 已知限制已写明） | `bridge/src/identity.rs:431-437` | — | 只记录；建议用 DPAPI 或只允许当前用户访问的 ACL |
| 16 | `set_read`（:482-491）、`tag.add/rm/set`（:538-562）写 `metadata.json` 前没调 `target()`，同类 `handle_paper_set_meta`（:511-512）调了；风险低，守卫不一致 | `core/src/plugins/broker.rs` | `AGENTS.md`「插件写入必须经过 target」 | 只记录；建议统一 `target(root, "<row.path>/metadata.json")` |
| 17 | `sync.md` 缺 WebDAV v2 journal 一节 | `docs/backend/sync.md` | — | 见下方「待补文档」，本次不补写 |
| 18 | 弱测试：`journal.rs`、`recovery.rs` 没有 `mod tests`，record id 幂等、checkpoint 丢失后的恢复、recovery 的 accept / discard 都没覆盖 | 同左 | — | 只记录；优先覆盖第 1、3 条场景（已写入 #57） |
| 19 | 弱测试：S3 / WebDAV 端到端测试都标 `#[ignore]`，CI 永远不跑 | `engine.rs:2068`、`:2155` | — | 只记录；建议用 mock HTTP 或内存 store 覆盖 `PreconditionFailed` |
| 20 | 弱测试：100ms 后取消，子进程还没 ready 也返回 `plugin_cancelled`，测试照样通过，证明不了死循环子进程被杀 | `plugin-host/tests/process.rs:264-278` | — | 只记录；建议先等 broker 收到一次调用再取消 |

### 建议

| # | 问题 | 位置 | 状态 |
|---|---|---|---|
| 21 | `CallbackListener::bind` 重试用 `std::thread::sleep`，调用方 `src-tauri/src/integration/plugins/google_drive.rs:88` 在 async 里直接调，阻塞 runtime | `oauth.rs:678` | 只记录；建议放进 `spawn_blocking` |
| 22 | async 里的其他阻塞 IO：`recovery.rs:107` `scan_vault` 全量哈希；`engine.rs:1232-1239` `read_blob`；`engine.rs:1218-1224` SQLite 重建；`direct.rs:671-679` `devices.list()`；`plugin-service/src/lib.rs:469-481` 每 400ms 同步读一次 `packages()` 且比较整个包，别的 Vault 改设置也会误取消当前调用 | 同左 | 只记录 |
| 23 | 先上传全部 blob 再检查 `JOURNAL_LIST_LIMIT`，超限时已上传 blob 成孤儿 | `journal.rs:320-345` | 并入 #57；建议把检查移到上传前 |
| 24 | `outcome.version = records.len()`，与 `sync.md` 里「版本」含义不一致 | `journal.rs:386` | 只记录；改文档还是加字段待定 |
| 25 | `AGENTERO_PLUGIN_WORKER` 在 release 构建也生效，可指定任意可执行文件并把插件源码和设置交给它；第 3 批第 2 条（#37 排查点）也提到这个变量 | `supervisor.rs:233-237` | 只记录；建议只在 `debug_assertions` 下读取，或校验与当前程序同目录 |
| 26 | v2 的 `RpcError.message` 把 broker 完整错误原样交给 guest，可能带出本机路径 | `supervisor.rs:145-155` | 只记录；建议 release 只返回错误码 |
| 27 | 工具名 `plugin__{id}__{cmd}` 的 id 可能含 `.`，长度上限 128，部分 MCP 客户端只接受 `^[a-zA-Z0-9_-]{1,64}$` | `mcp/src/tools.rs:45-66`、`:98-99` | 只记录；建议替换 `.`、长度限 64 |
| 28 | `is_redirection()` 把 300 / 304 也算进去，没有 Location 时误报 `plugin_network_invalid_redirect` | `net.rs:273`、`:365` | 只记录；建议只处理 301 / 302 / 303 / 307 / 308 |
| 29 | 文档过时：`plugin-platform.md:29` 说密钥属于后续阶段，但 `net.rs:140-149` 已实现；`:86-87` 说只支持单文件，但 v2 已支持包内模块（`manifest.rs:318-360`）；`plugins.md` 没写 CLI 30s 时限和模块总量上限 192 KiB | 同左 | **文档已改**（都先核对源码）：`plugin-platform.md` 密钥一句改为已实现（宿主按 `network.secrets` 附加请求头、插件拿不到明文、跨域跳转丢弃）；现状表的运行时补「headless CLI 30 秒」、包格式改为入口 ≤128 KiB + v2 包内模块（≤128 个、合计 ≤192 KiB）；`plugins.md` 包格式段补 v2 模块快照规则，时限段补 `CLI_TIME_LIMIT` 30 秒与「等待 broker 的时间计入」。**已处理（未提交）**，11-27 复核：上述各处仍与代码一致；另把 `plugin-platform.md` 第 6 节「宿主 OAuth 能力」段后的 B 阶段 op 从设计中的 `auth.*` 改为已落地的 `oauth.*`（`broker.rs:159-163`，`auth.*` 在 `ops/mod.rs:27` 禁止名单），4.9 迁移表的 Google Drive 行去掉「需新增 `auth.openBrowser`」 |
| 30 | `bridge.md:31` 与 `:138` 自相矛盾，代码与 `:31` 一致 | `docs/backend/bridge.md` | **已处理（未提交）**：在第 4 批第 12 条 b 改好；11-27 复核，现为 `bridge.md:40`（身份与持久化）与 `:169`（已知限制），两处都写原子替换、Unix `0600`、Windows 继承目录 ACL，与 `bridge/src/identity.rs:431-437`、`core/src/fs/store.rs:57-82` 一致 |
| 31 | 非测试代码里的 panic：`google_drive.rs:630、657、679、692`、`oauth.rs:999、1008` 的 `lock().expect`；`plugins.rs:63-71` 的 `expect("validated schemaVersion")` | 同左 | 只记录；建议 `unwrap_or_else(\|e\| e.into_inner())` 或返回错误 |

### 插件开放覆盖检查（通过）

- catalog 里每个 op 都在 classify TABLE 中，并且有 handler（31 个）、在禁止列表里，或列在 `plugin-platform.md:23-28` 的差距表里（`ui.*`、`open`、`translate`、`doctor`）。
- `oauth.connect` / `disconnect` 返回 `plugin_operation_unavailable`，与 `plugins.md:180` 一致。
- 禁止列表 11 项，没有裸 `*`，与 `plugins.md:87-90` 一致。
- `file.write`、`paper.notes.write`、`table.update_cells` 都经过 `guard_write` + `target` + `expectedRevision`；`paper.move`、`mark.delete` 经过 `guard_write` + `target`。唯一例外是第 16 条。

本批范围：审了 core 的 ops、plugins、`features/sync`、`oauth.rs`、`google_drive.rs`，以及 plugin-host、plugin-service、bridge、mcp。未审：`sync/` 下的 `git.rs`、`lock.rs`、`local.rs`、`scope.rs`、`agentero.rs`；`sync/google_drive.rs` 大部分（CAS、`validate_link`）；`s3.rs`、`webdav.rs` 大部分；`apply.rs` 完整逻辑；bridge 的 `client.rs`（配对码熵）、`relay.rs`；`messages.rs` 去重语义；oauth 的 PKCE 与 state 比较实现；`server-p2p.md`、`google-drive.md`、`docs/bug_fix/*` 正文。`cargo test -p agentero-core --lib -- ops::` 没拿到结果，成败未知。

## 第 6 批（未审范围补审：oauth / google_drive / sync 存储层）

本批共 12 条：严重 0 条，一般 5 条，建议 7 条。另外有 3 条是对前几批状态的更新。

原文结论：**invalid_grant 的修复没有在 `google_drive.rs` 里生效。** 这个文件的 mtime 是 14:15:09，比第 5 批还早，刷新请求现在仍然在锁外发出，具体见第 1 条。（11-27 Lead 按当前文件核对：第 1 条已修复，未提交，见下。）

标「已复核」的条目，代码审查按当前文件 grep 或 sed 核对过；标「未复核」的只有子代理的读取结果。

### 状态更新（前几批）

> 只是补充说明，第 5 批的原表格不改。

- 第 5 批第 1 条（journal 合并误删）：当前 `journal.rs:207` 的 `plan_install` 已经改成由 records 推出 base，再调用 `merge(&base, local, target, …)`（:220），:392 走的就是它。原来的 `merge(&local, &local, …)` 只留在测试里（:544），用来对照旧行为。原问题看起来已经堵住，是否完整由 developer 复核，这里不再重复报。
- 第 5 批第 2 条（大小写、保留名、NFC 冲突）：tablet 正在按 #58 修，16:18 改过 `engine.rs`，这批不重复报。
- 第 5 批第 6 条（`SyncBackendConfig` 的 Debug 会泄露凭据）：已复核，问题仍在。`config.rs:32` 是 `derive(Debug)`，里面有 `secret_key` 和 `session_token`（:52、:55 附近）。

### 一般

**1. `google_drive.rs:623-627`、`:656`（已复核；行号是旧版本的）**
- 问题和证据：注释写着「a second caller blocks here rather than starting a duplicate token request」，但 `refresh_guard` 只在 :626-634 读缓存的那个块里持有，块结束就释放了。:656 的 `oauth::refresh_access_token(&provider, &refresh_token).await` 在锁外执行。两个并发调用会用同一个 refresh token 各刷新一次，提供方一旦轮换 token，后到的会拿到 `GrantRejected`。:691-692 会把账号持久标记成过期，用户只能重新连接。
- 违反文档：代码自己的注释；`docs/development/google-drive.md` 里写的「刷新串行化」。
- 建议：改用按账号的 `tokio::sync::Mutex`，从查缓存一直持锁到刷新完成；拿到锁后再查一次缓存。另一种做法是判定 `GrantRejected` 之前重新读一次 keychain：如果 refresh token 已经变了，就当作并发刷新，改用新 token 重试一次。
- **状态：已修复（未提交）。** Lead 11-27 核对当前文件：`access_token` 在 `crates/agentero-core/src/features/google_drive.rs:655-694`（原文的 :623-627、:656 是旧行号），现在用按账号的 `tokio::sync::Mutex`（`refresh_lock`，:126-133），从查缓存一直持锁到刷新结果写入；拿到锁后会再查一次缓存（:675-683）。

**2. `google_drive.rs:645-650`（已复核）**
- 问题和证据：迁移旧版内联 refresh token 的 `store.put` → `load` → `migrated.refresh_token.clear()` → `save(&migrated)` 都在 ACCOUNTS 锁外执行，也不检查 session。和断开连接并发时，`save` 可能把刚删掉的账号文件写回去，token 也会重新进钥匙串。
- 违反文档：无。
- 建议：迁移放进 ACCOUNTS 锁内，并在锁内核对 session。
- **状态：已派 developer，先核对是否已经修好。**

**3. `google_drive.rs:639-641`、`:617-700`（已复核前半）**
- 问题和证据：自定义的 `client_secret` 一直明文留在账号 JSON 里（`record.client_secret`）。迁移只清掉了 `refresh_token`。Windows 下账号目录没有设置 ACL，测试 :916-917 只在 Unix 上检查权限位。
- 违反文档：`oauth.rs:12-14` 只承诺 refresh token 不离开钥匙串，所以不算违反，但保护不一致。
- 建议：`client_secret` 也放进钥匙串，或者给账号目录设置只有当前用户可访问的 ACL。
- **状态：已派 developer，先核对是否已经修好。**

**4. `google_drive.rs:617-700`（已复核）**
- 问题和证据：在 `async fn token` 里同步执行 load/save 文件 IO 和钥匙串 get/put。从 :657 开始，持有 `std::sync::Mutex`（ACCOUNTS）期间还会写文件和调用钥匙串。Windows 钥匙串较慢时，会卡住 runtime 的工作线程，所有 Drive 调用都排在这把锁后面。
- 违反文档：无。
- 建议：把文件和钥匙串操作放进 `spawn_blocking`，缩小持锁范围。
- **状态：已派 developer，先核对是否已经修好。**

**5. `src-tauri/src/integration/plugins/google_drive.rs:122-125`（未复核）**
- 问题和证据：`spawn_blocking` 返回的 `JoinError`（也就是 `wait_for_code` panic 了）被映射成 `"gdrive_timeout"`，panic 被伪装成超时。
- 违反文档：无。
- 建议：单独返回 `gdrive_internal` 并记日志，日志里不要带回调 URL。
- **状态：已派 developer，先核对是否已经修好。**

### 建议

| # | 问题 | 位置 | 状态 |
|---|---|---|---|
| 6 | `parsed.scheme() != "https" && parsed.host_str() != Some("127.0.0.1")`，只要 host 是 127.0.0.1，任何 scheme 都能通过（比如 `ftp://127.0.0.1`）。这是给测试开的口子，但生产代码也会走到。建议只允许 http，并限制在 `cfg(test)` 或 debug 构建下（已复核） | `oauth.rs:83` | 暂不处理 |
| 7 | 先 `seen.insert(id)`，再判断 `count() >= JOURNAL_LIST_LIMIT`，所以同一前缀实际只能放 limit-1 条。如果 LIMIT 的含义是「服务端单次列举上限，达到就可能被截断」，那 `>=` 是故意的，只需补一行注释；否则改成先检查再插入（已复核，语义待确认） | `journal.rs:356-357` | **已在第 7 批撤回**（理由见第 7 批开头的撤回说明） |
| 8 | 只对 `record.adds` 调了 `validate_manifest`（:255 附近），retire 里的路径没有经过同样的校验。建议 retire 也走路径校验（未复核） | `journal.rs` 记录加载段 | **已派 developer**（sync 第 5-7 批修复里的 A2） |
| 9 | `CallbackListener::bind` 重试时用 `std::thread::sleep`，调用方在 async 里直接调它。:770 还有一处 50ms 的 sleep，要确认是不是在 `spawn_blocking` 里（已复核，和第 5 批第 21 条重复） | `oauth.rs:674-678` | 暂不处理 |
| 10 | 锁中毒：多处 `lock().expect`（和第 5 批第 31 条同类，这里补充位置） | `google_drive.rs:627`、`:630` 等多处，`oauth.rs:999`、`:1008` | 暂不处理 |
| 11 | `expect("validated OAuth URL")` 依赖构造时已经校验过 URL。建议返回 Result，防止以后加了绕过校验的构造路径 | `oauth.rs:228` | 暂不处理 |
| 12 | WebDAV 测试是 `#[ignore]`，坚果云根路径 404（`docs/bug_fix/webdav-jianguoyun-root-404.md`）没有离线回归测试。建议用 mock 服务器让 PROPFIND 根返回 404 | `engine.rs:2155`（测试） | 暂不处理 |

### 已确认没问题的部分

- PKCE：verifier 是两个 UUID v4 simple 拼接，64 个十六进制字符，大约 244 bit 熵，字符集合法；challenge 用 S256（`oauth.rs:204`、`:236`）。
- state：UUID v4（:205），严格比对，state 或 code 重复时直接拒绝（:276、:280）。state 比较不是常量时间，但 state 不算机密，影响可以忽略。
- 回调监听只绑 `Ipv4Addr::LOCALHOST`（:687）。
- 刷新结束后核对 session，防止断开后又写回 token（`google_drive.rs:659`）。只有 `GrantRejected` 才会把账号标为失效，瞬时失败会保留 token 供下次重试（:691）。

### 已审 / 未审 / 检查

- 已审：`oauth.rs` 大部分（50-1030），`google_drive.rs:600-700`，`sync/engine/journal.rs`、`recovery.rs`、`apply.rs`，`snapshot.rs`，`webdav.rs` 和 `s3.rs` 的部分段落，src-tauri 的 google_drive 插件 80-130。
- 未审：`sync/git.rs`、`local.rs`、`lock.rs`、`scope.rs`、`agentero.rs`、`sync/google_drive.rs`；`webdav.rs` 和 `s3.rs` 里条件写（If-Match/ETag）和分页的完整逻辑；锁文件崩溃残留的回收；bridge 的 client、relay、messages。（其中 `git.rs`、`lock.rs`、`local.rs`、`agentero.rs`、`sync/google_drive.rs`、条件写、bridge 已在第 7、8 批补审。）
- 检查：只读 grep、sed、ls、git diff --stat。没跑 cargo，没有写操作。

## 第 7 批（sync 存储层）

> **撤回说明**：第 6 批第 7 条（`journal.rs:356-357`，`JOURNAL_LIST_LIMIT` 差一位）已撤回。理由：`webdav.rs:23-25` 写明服务器最多返回 750 行且包含集合本身，所以常量取 749；`journal.rs:357` 和 `webdav.rs:612` 都用 `>=`，边界一致。

共 16 条：一般 9 条，建议 7 条。

### 一般

| # | 问题 | 位置 | 状态 |
|---|---|---|---|
| ① | URL 里的 `user:pass` 会进日志和错误信息 | `webdav.rs:144`、`store.rs:247-266` | 已派 developer（排在 #57、#58、译文栏之后） |
| ② | 路径段里的 `.`、`..` 没有拒绝，agentero 的 key 也没编码 | `webdav.rs:626-628`、`agentero.rs:106` | 已派 developer（同上） |
| ③ | 锁时间戳只精确到秒，同一秒内两台设备可能都拿到锁 | `webdav.rs:377-392` | 已派 developer（同上） |
| ④ | 用本机时钟和服务器时间戳比较 | `webdav.rs:387` | 已派 developer（同上） |
| ⑤ | device id 跟着 Vault 走，Vault 复制后两台设备 id 相同 | `local.rs:113-129` | 已派 developer（同上） |
| ⑥ | S3 的 `session_token` 没有发出去 | `s3.rs` | 已派 developer（同上），顺带补 ⑯ 的测试 |
| ⑦ | s3、webdav、agentero 的 HTTP client 都没设超时 | `s3.rs`、`webdav.rs`、`agentero.rs` | 已派 developer（同上） |
| ⑧ | `staged_manifests` 只在内存里，重启后丢失 | `google_drive.rs:87`、`:519-524` | 已派 developer（同上） |
| ⑨ | href 没有先解码再比较 | `webdav.rs:590-601` | 已派 developer（同上） |

### 建议

| # | 问题 | 位置 | 状态 |
|---|---|---|---|
| ⑩ | 把 409 也当作 CAS 冲突 | `agentero.rs:158` | 暂不处理 |
| ⑪ | `list_locks` 读取没有上限，也没校验命名空间 | `webdav.rs:458-475` | 暂不处理 |
| ⑫ | bucket 和 prefix 没做校验和编码 | `s3.rs:44-46` | 暂不处理 |
| ⑬ | list 不分页，注释也不准确 | `s3.rs:77-104` | 暂不处理 |
| ⑭ | 错误信息里带了服务器响应体 | `store.rs:270-281` | 暂不处理 |
| ⑮ | 乱序窗口和 unacked 没有上限 | bridge `direct.rs:1073-1081` | 暂不处理 |
| ⑯ | s3 缺少 SigV4 官方向量测试 | `s3.rs` | 随 ⑥ 由 developer 补测试 |

### 已确认没问题的部分

- 条件写只接受强 ETag，412 才算 `PreconditionFailed`。
- WebDAV 的 `lock_key` 不能逃出目录。
- `sync/lock.rs` 用的是 OS 建议锁，没有残留需要回收。
- Drive 的 CAS 严格。
- bridge 配对没有可以暴力枚举的码，seq 会去重。

## 第 8 批（git 凭据、engine 恢复、bridge）

共 10 条：一般 4 条（⑤⑥⑧⑨），建议 6 条（①②③④⑦⑩）。③ 原为一般，第 9 批核实后撤回前半句、降为建议。另有一条不编号的附建议，见 B 部分。

### A. `git.rs` 凭据路径

结论：没有自实现 askpass，没有临时凭据文件，凭据不经过 argv 或环境变量。依据：`git.rs:357-371` 关掉了交互提示；`config.rs:399`、`:421-431` 拒绝带凭据的 URL 和以 `-` 开头的值；`check_origin`（`git.rs:638-645`）的错误里不放 URL。

| # | 级别 | 问题 | 位置 | 状态 |
|---|---|---|---|---|
| ① | 建议 | `SCRUB_ENV` 没清 `GIT_ASKPASS`、`SSH_ASKPASS`、`GIT_CONFIG_COUNT` / `KEY_*` / `VALUE_*`、`GIT_CONFIG_PARAMETERS`、`GIT_SSH_COMMAND`。这些都来自同一用户自己的环境 | `git.rs:32-41`、`:362-364` | 暂不处理 |
| ② | 建议 | 错误信息带完整 argv 和最多 500 字符的 stderr，会显示 `sslCAInfo`、vault 路径和主机名 | `git.rs:344-348`、`:377`、`:381`、`:1287-1294` | 暂不处理 |
| ③ | 建议（原为一般，第 9 批降级） | ~~超时只杀 git 主进程，Windows 上孙进程会残留~~ **前半句已撤回（第 9 批核实）**：`git.rs:373` 用的是 `crate::process::command_output`（`process/mod.rs:81-94`），Windows 下先用 `CREATE_SUSPENDED` 创建进程，再加入 Job Object 并设置 `KILL_ON_JOB_CLOSE`（`process/windows_job/mod.rs:22-28`、`:66-92`），`sync.md:96` 也写了这一点。剩下的问题：被杀的 add、commit、merge 可能留下 `.git/index.lock`，没有自动清理 | `git.rs:356`、`:373`、`:379-382`、`:1299-1300` | 暂不处理 |
| ④ | 建议 | pathspec 临时文件在崩溃时残留，里面只有相对路径 | `git.rs:839-852` | 暂不处理 |

### B. engine 两点确认

- `manifest_key` 在 `engine.rs:853-859` 读取时校验前缀、字符和后缀，不会逃逸。恢复流程经过 `recovery.rs:106`。`validate_manifest` 对其他 key 也会校验（第 9 批核实）：`engine.rs:974-1004` 校验路径和 64 位小写 hex hash，blob key 由 hash 拼出（`:1326-1328`）。第 7 批 ⑤ 仍按纵深防御做。
- 恢复流程（`recovery.rs:68-122`）只读 HEAD，不重新 PUT manifest，也不调 `put_head`，所以第 7 批 ⑪ 不会让恢复必然失败。代价是可能留下孤儿 manifest。Drive 的 put(manifest) 会真的上传（`google_drive.rs:776-807`，第 9 批核实），崩溃后会留下孤儿文件；读取只认 HEAD 链（`:707-723`），不影响正确性。这和 `sync.md:86`、`:173` 记录的「GC 未实现」是同一个缺口：孤儿 manifest 与孤儿 blob 同属未实现的 GC。
- 附建议（不编号）｜`recovery.rs:98-101`｜HEAD 被别的设备推进后，直接报 outcome unknown；可以先查链上有没有这次的 `manifest_key` 再决定｜暂不处理

### C. bridge

| # | 级别 | 问题 | 位置 | 状态 |
|---|---|---|---|---|
| ⑤ | 一般 | 配对没有频率限制。被拒后循环继续，可以刷配对弹窗；pending 没有上限、不去重；`request_id` 由客户端给 | `host.rs:889-1024`、`:1353-1389` | 已派 developer |
| ⑥ | 一般 | `wait_for_pairing` 最长等 300 秒，期间不读 relay socket，Ping 没人回，stop 信号也收不到。注（第 9 批）：违反 `bridge.md:68`。`relay.mjs:232-241` 每 30 秒 ping 一次，所以连接大约 30 到 60 秒就会被断开，到不了 300 秒。**确认（第 10 批）**：`relay.mjs:76-80` 收到 pong 时置 `isAlive`；`:232-241` 每 30 秒检查一次，连续一个周期没回 pong 就 terminate。Host 在 `wait_for_pairing` 期间不读数据通道，所以大约 30 到 60 秒就会被断开，随后 `cleanupClient`（`:201-228`）会把客户端也一起关掉 | `host.rs:944`、`:1391-1406` | 已派 developer |
| ⑦ | 建议 | `device_id`、`device_name` 没有长度和字符集限制；`device_id` 相同就直接替换公钥。注（第 9 批）：`bridge.md:68` 写明同一个 deviceId 会覆盖并恢复 revoked，属于设计如此。建议弹窗提示「该设备曾被吊销」或「将替换已配对设备」 | `host.rs:947-956`、`:1360` | 暂不处理 |
| ⑧ | 一般 | 重连时，认证完成前发出的 Rpc 会收到「请先配对」 | `client.rs:411-418`、`:452-469`，`host.rs:1092-1103` | 已派 developer |
| ⑨ | 一般 | Host 没有按 RPC id 做幂等，连接在结果返回前断开时，重试会重复执行会改数据的 RPC。结论（第 9 批）：Rust（`client.rs:200-221`、`:612`）和 TS（`client.ts:89-98`、`vault-scope.ts:119-131`）都没有自动重试。会改数据、又不幂等的移动端 RPC 清单见第 10 批。**部分升级（第 10 批）**：不做通用的 RPC 幂等表，只针对 `gdrive_import`（`host.rs:1533-1546`）、`paper_import_local_pdf`（`tablet_rpc.rs:122-124`）、`agent_run_once`（`host.rs:1701-1723`）三个方法：客户端生成 `operation_id`，Host 按 `(device_id, operation_id)` 短期去重。`tablet_rpc.rs:97` 的 `WriteArgs` 里已经预留了 `operation_id` 字段 | `host.rs:652`、`:1104` | 部分升级，已派 developer |
| ⑩ | 建议 | tungstenite 用默认的 64 MiB 消息上限；连接没有超时；Relay 的 close reason 原样显示 | `relay.rs:20-23`、`:49-58`、`:66-70` | 暂不处理 |

### 已确认没问题的部分

- E2EE 方向。
- 撤销检查（`host.rs:870-876`、`:647`）。
- 验证码。

## 第 9 批（第 8 批待确认项核实 + Relay）

共 3 条：一般 2 条（⑪⑫），建议 1 条（⑬），编号接着第 8 批往下排。第 8 批待确认项的核实结果已直接写进第 8 批对应条目：③ 撤回前半句并降为建议，B 部分两点，⑥、⑦ 加注，⑨ 定为记录不修。

| # | 级别 | 问题 | 位置 | 状态 |
|---|---|---|---|---|
| ⑪ | 一般 | 多条连接可以同时配对，pending 是全局的且没有上限 | `host.rs:502-507`、`:704-727`、`:234`、`:1376-1386` | 并入第 8 批 ⑤，已派 developer |
| ⑫ | 一般 | Relay 不认证 server 角色，知道 serverId 就能顶掉 Host 的控制连接和数据通道。有 E2EE，所以只造成 DoS；Host 每 2 秒重连（`host.rs:536`），两边会互相顶掉。不违反文档（`bridge.md:161`）。补充（第 10 批，级别保持一般）：serverId 是 16 字节的 UUID v4（`identity.rs:42-45`），猜不到；但它长期固定，并且以明文出现在配对二维码或 URL（`protocol.rs:17-38`）、Relay 连接的查询参数（`:131`）和 Relay 日志（`relay.mjs:112`、`:153`）里，泄露一次就能一直把 Host 挤下线。建议提供「重置 serverId」入口。补充（第 11 批）：serverId 没有任何轮换入口（`identity.rs:190-205`；`bridge.md:44`；`mobile.md:5`）。如果要做重置入口，应当整体重置：同时换 serverId 和 Host 密钥，清空 `devices.json`，所有设备重新扫码 | `server/agentero-relay/relay.mjs:84-102`、`:106-113`、`:135-153`、`:176-188` | 已修复（0.16.31）：Host 连接必须带访问密钥，只知道 serverId 不能再顶掉 Host。没有加重置 serverId 的入口 |
| ⑬ | 建议 | client 连接数没有上限，也没有建连限速 | `relay.mjs:8`、`:58`、`:135-153` | 暂不处理 |

### 待确认

- ~~`relay.mjs:1-80` 的 pong 回调~~：第 10 批已核实，见第 8 批 ⑥。
- ~~`identity.rs` 里 serverId 的熵~~：第 10 批已核实，见 ⑫。
- ~~前端对 `git_index_locked` 的提示~~：第 10 批已核实，没有专门提示，见第 10 批。
- ~~会改数据的移动端 RPC 清单（同第 8 批 ⑨）~~：见第 10 批。

## 第 10 批（第 9 批待确认项核实 + 移动端 RPC 幂等）

共 1 条：建议 1 条（⑭），编号接着第 9 批往下排。前几批的核实结果已直接写进对应条目：第 8 批 ⑥ 改为确认、⑨ 改为部分升级，第 9 批 ⑫ 补充 serverId 的说明。

### 第 9 批待确认项的核实结果

- pong 回调：见第 8 批 ⑥。
- serverId 的熵：见第 9 批 ⑫。
- `git_index_locked` 前端提示：没有专门提示。`sync-pane.tsx:429-440` 只映射了 `git_auth_failed` 和 `git_tls_failed`，其它情况直接显示 git 的英文 stderr。级别是建议，暂不处理。

### 第 8 批 ⑨：移动端 RPC 清单

决定：不做通用的 RPC 幂等表，只对 A 类里的 `gdrive_import`、`paper_import_local_pdf`、`agent_run_once` 做去重（客户端生成 `operation_id`，Host 按 `(device_id, operation_id)` 短期去重；`tablet_rpc.rs:97` 的 `WriteArgs` 已预留 `operation_id`），已派 developer。

| 类别 | 方法 | Host 侧 | 调用方 | 说明 |
|---|---|---|---|---|
| A 不幂等（共 5 个） | `gdrive_import` | `host.rs:1533-1546` | `mobile-drive.tsx:227`（待复核） | 本次去重 |
| A | `paper_import_local_pdf` | `tablet_rpc.rs:122-124` | `import-actions.ts:723` 一带（待复核） | 本次去重 |
| A | `agent_run_once` | `host.rs:1701-1723` | `use-mobile-agent-chat.ts:188`（待复核） | 本次去重 |
| A | `writing_compile_enqueue` | 原文待补 | 原文待补 | 第 11 批确认不幂等；代价只是多编译一次，暂不处理 |
| A | `path_purge_trash` | 修之前 `tablet_rpc.rs:130` → `tablet_paper_ops.rs:221-229` → `core/vault/trash/mod.rs:712-718` | 移动端目前没有调用方 | 第 11 批确认不幂等；已修：Bridge 不开放，`tablet_rpc.rs:69` 调 `refuse_unsupported`（`:165-173`）返回 `bridge_unsupported`，列表在 `:156-163`，未提交（第 11 批 ⑮） |
| B 重放会失败或报假冲突 | 原文待补 | — | — | — |
| B（第 12 批确认） | `restore`、`purge_item` | 原文待补 | 原文待补 | 重放会失败 |
| C 天然幂等 | 原文待补 | — | — | — |
| C（第 11 批确认） | `paper_mark_apply` | `tablet_marks.rs:313-369` | 原文待补 | id 由客户端给，按 id upsert |
| C（第 11 批确认） | `agent_respond_*`（3 个） | `gates.rs:109-131`、`:241-253`、`:302-312` | 原文待补 | 重复回应返回 `resolved:false` |
| C（第 12 批更正，原归 B） | `path_trash` | `tablet_rpc.rs:223`、`trash/mod.rs:394-422` | 原文待补 | `allow_missing=true` 时忽略缺失路径，plan 为空时返回 count 0，重放是空操作 |

> A 类 5 个已在第 11 批全部确认。两条导入路径都不去重：每次 Bridge 调用都新建 tempdir（`tablet_paper_ops.rs:84`；`plugins/google_drive.rs:253`），所以批内去重（`mod.rs:699-711`）不起作用；Bridge 也不传 doi、arxiv（`tablet_paper_ops.rs:93`；`google_drive.rs:299-304`），`ByIdentifiers` 查不到。结论：developer 的 `operation_id` 去重必须做。B、C 类的完整清单和各方法的调用方还没有随消息转来，仍标「原文待补」。

### 新条目

| # | 级别 | 问题 | 位置 | 状态 |
|---|---|---|---|---|
| ⑭ | 建议 | 移动阅读页保存用的是旧接口 `vault_write_text`，不检查版本，会静默覆盖桌面端在这期间做的修改。平板和 `vault/fs.ts` 已经改用 `vault_write_text_versioned`（`fs.ts:110`） | `host.rs:1571-1582`，调用方 `mobile-reader-page.tsx:88` | 已派平板 worker |

### 待确认

- ~~`import_pdf` 是否按文件去重~~：第 11 批核实，不去重，见上表注。
- ~~`paper_ops` 里 trash、restore、purge 的实现~~：purge 第 11 批已核实（见 ⑮）；trash 第 12 批更正为幂等（C 类）；restore 和 purge_item 是 B 类（重放会失败）。
- ~~`marks::apply` 的 id 由谁生成~~：第 11 批核实，由客户端给，按 id upsert，确认幂等。
- ~~agent gate 被重复回应时怎么处理~~：第 11 批核实，返回 `resolved:false`，确认幂等。
- ~~有没有 serverId 的轮换入口~~：第 11 批核实，没有，见第 9 批 ⑫。
- 几个 `invokeVaultRpc` 调用点分别对应哪个方法。

## 第 11 批（第 10 批待确认项核实）

共 1 条：一般 1 条（⑮），编号接着第 10 批往下排。第 10 批的核实结果已直接写进对应位置：RPC 清单的 A 类 5 个全部确认，`paper_mark_apply` 和三个 `agent_respond_*` 改为确认幂等，第 9 批 ⑫ 补充「没有轮换入口」。

### 新条目

| # | 级别 | 问题 | 位置 | 状态 |
|---|---|---|---|---|
| ⑮ | 一般 | `path_purge_trash` 只校验固定字符串 `confirm=="purge-all"`，然后整个删除 `.agentero/trash`。从用户点「清空」到 Host 执行之间新进回收站的内容会一起被永久删除，重放也一样。移动端目前没有调用方，但已配对的客户端都能调 | `tablet_paper_ops.rs:221-229` → `core/vault/trash/mod.rs:712-718`。修之前 Host 入口在 `tablet_rpc.rs:130`，现在 `dispatch` 里已没有这个分支 | 已修：Bridge 不开放，返回 `bridge_unsupported`。`dispatch` 在 `tablet_rpc.rs:69` 先调 `refuse_unsupported`（`:165-173`），不开放的方法列表和注释在 `:156-163`；测试 `purging_the_whole_trash_is_refused_and_keeps_its_contents` 在 `:318-338`（断言 `:328-337`）。未提交 |

### 仍待确认

- ~~`paper_commit` 遇到同名 `base_id` 时怎么处理~~：第 12 批基本确认，会分配一个带后缀的新文件夹，不会覆盖；分配器没有逐行读过。
- ~~后台识别出标识符后，重复论文会不会被合并~~：第 12 批核实，`recognize::apply` 只有识别到标识符时才合并重复，没有标识符的副本会一直留着，所以 `operation_id` 去重仍然要做。~~`merge_placeholder_into` 的内部逻辑仍待确认~~：第 13 批核实，它会删掉占位副本，PDF 最后放在已有条目的主 PDF 位置或它的 `attachments/` 里。重放导入的重复论文最后会合并成一个附件，不会一直是两篇，但占位副本里的用户数据会丢，见第 13 批 ㉕。
- ~~`path_trash` 重放时是报错还是空操作~~：第 12 批核实，是空操作，已从 B 类改到 C 类，见第 10 批的表。
- `vault_mkdir` 遇到已存在的目录。
- `vault_write_bytes_versioned`。

## 第 12 批（平板改动审查 + 第 11 批待确认项核实）

共 8 条：一般 5 条（⑯-⑳），建议 3 条（㉑-㉓），编号接着第 11 批往下排。第 11 批待确认项的结论已直接写进第 11 批的「仍待确认」，`path_trash` 的更正写进了第 10 批的表。

| # | 级别 | 问题 | 位置 | 状态 |
|---|---|---|---|---|
| ⑯ | 一般 | 保存任务捕获的是旧的版本表，会产生假冲突 | `use-pdf-highlights.ts` 约 `:400-430`、`:485` | 已派平板 worker |
| ⑰ | 一般 | bridge 保存分支的 `.catch`：保存失败时提示没有去重、没有本地化；本地新建但保存失败的标注看起来像已保存（后半段第 13 批已确认，见第 13 批） | `use-pdf-highlights.ts`（bridge 保存分支） | 已派平板 worker |
| ⑱ | 一般 | `timed out` 匹配范围太宽，去重状态会卡住 | `load-notice.ts:20-41`、`:52-56` | 已派平板 worker |
| ⑲ | 一般 | 断线没有防抖，正在运行的会话会被误标为失败 | `use-agent-bridge-gate.ts:44-58` | 已派平板 worker |
| ⑳ | 一般 | 没带 `vault_path` 时会自动选最近打开的 Vault，但界面上没显示要共享的是哪个 Vault | `remote-access-pane.tsx` | 已派平板 worker |
| ㉑ | 建议 | 没按平板隔离的桌面改动，共 4 处，都待确认：a) `background-tasks-panel` 完成的任务自动消失、focus 样式改成 `ring-1`（失败任务也会被清掉，第 13 批记为 ㉔）；b) `composer-model-selector` 窄栏只显示图标、弹层宽度改成 24rem；c) `activity-pane` 字号 11px 变成 12px；d) `general-pane` 新增两项 PDF 设置（第 13 批：两个字段已核实没问题，只剩是不是有意不按平台隔离） | 见各文件 | 待平板 worker 确认 |
| ㉒ | 建议 | 每个调用方都重复订阅一次，读取结果可能乱序 | `use-bridge-connection.ts` | 已派平板 worker |
| ㉓ | 建议 | 4 处小问题：`host-only` 在 `connected===null` 时的判断、平板设置页回退到 appearance、`vaultPath` 参数没有用到、`resetBridgeLoadNotices` 没有 unlisten | 见各文件 | 已派平板 worker |

## 第 13 批（第 12 批待确认项核实 + 识别合并）

共 4 条新条目：一般 2 条（㉔、㉕），建议 2 条（㉖、㉗），编号接着第 12 批往下排。另外第 12 批 ⑰ 的后半段从待确认改为确认。第 11 批遗留的 `merge_placeholder_into` 已写进第 11 批的「仍待确认」。

| # | 级别 | 问题 | 位置 | 状态 |
|---|---|---|---|---|
| ㉔ | 一般 | failed 任务 15 秒后（`FAILED_TASK_VISIBLE_MS`）会被自动清掉，大部分失败类型不弹 toast，错误文字就找不到了。这也是桌面行为改动，跟代码自己的注释（:191-194）相矛盾 | `src/lib/core/background-tasks.ts:186-196`、`:369-414`，调用方 `background-tasks-panel.tsx:703-719` | 待平板 worker 确认是不是它改的（第 12 批 ㉑a）；是它改的就由它修 |
| ㉕ | 一般 | 识别合并时会 `remove_dir_all` 整个占位目录，用户写的 `NOTES.md`、`marks/` 和自己放进去的文件会被直接删掉，不进回收站，也没有提示 | `src-tauri/src/features/paper/import/recognize/apply.rs:272-340`（`merge_placeholder_into`） | 已派 developer |
| ⑰（后半段确认） | 一般 | 保存失败的新建标注不在 refresh 的 removed 里，`planAnnotationItemImport` 也不会删，所以会一直留在视图里 | `use-pdf-highlights.ts`（bridge 保存分支） | 已派平板 worker |
| ㉖ | 建议 | `unavailable` 复用了 `switching` 这个 prop，平板断线时可能没法取消正在跑的会话。`ComposerSubmitControl` 还没核实 | `agent-composer.tsx:721` | 已派平板 worker |
| ㉗ | 建议 | 没经过 `updateBackgroundTask` 就进入终态的任务没有 `finishedAt`，期限会跟着 `updatedAt` 往后推。影响小 | `background-tasks.ts:398` | 只记录，不派 |

### 第 12 批待确认项

- ㉑a：失败任务也会被清掉，记为 ㉔，仍待平板 worker 确认是不是它改的。
- ㉑d：两个字段已核实没问题，只剩「是不是有意不按平台隔离」待平板 worker 回答。

### 已确认没问题的部分

- `general-pane` 后半部分只是加了 `{!tablet && ...}` 包裹。
- `pdfSentenceHover` 和 `pdfCommentDisplay` 的定义、默认值、校验和使用都齐全。
- `host-name.ts`、`path.ts`、`connection-path-label.tsx` 没问题。
- `agent-composer` 在 `unavailable` 时，输入、菜单和提交都被拦住。
- 第 12 批新加的 40 个 i18n key，en 和 zh-CN 都有。

## 待补文档

| 文档 | 缺什么 | 来源 | 状态 |
|---|---|---|---|
| `docs/backend/sync.md` | WebDAV v2 journal 一节：`webdav-journal.json`、只适用于全新 Vault、`JOURNAL_LIST_LIMIT`、`formatVersion == 2`、如何解绑；标注为实验功能 | 第 5 批第 17 条 | 待补（Lead 要求本次不写） |
| `docs/backend/cli.md` | 插件错误码与退出码；命名空间解析错误在 `--json` 下包信封 | 第 3 批第 7 条 | 已定，由版本追踪 worker 补（文档 worker 不动 `cli.md`） |
| `docs/backend/bridge.md` | 吊销设备后已有连接怎么处理 | 第 4 批第 2 条、第 5 批第 14 条（#55） | **已补（未提交）**：吊销后立即断开该设备所有已有连接，之后请求一律拒绝；#55 已修复（未提交），`bridge.md:72` 已写明实现 |
| `docs/backend/sync.md` | 补一句：超时或取消后可能残留 `.git/index.lock`，需要手动删除 | 第 8 批 ③（第 9 批核实） | 待补 |
| `docs/backend/bridge.md` | 补一句：配对没有频率限制（修复前） | 第 8 批 ⑤、第 9 批 ⑪ | 待补 |

## 其他决定（用户 11-27）

| 事项 | 决定 |
|---|---|
| Google Drive scope | 保持 `drive.readonly` + `drive.file` |
| C 阶段下载 | 用已落地的 `net.download` |
| 提交时机 | 真机测试后按功能分开提交；#54–#58 的修复目前未提交 |

## 团队角色分工

| 事件 | 说明 | 状态 |
|---|---|---|
| tester 越过职责范围 | tester 改动了职责以外的内容。用户 11-27 15:17 要求严格约束 tester 的任务；tester 已确认只做编译、打包、安装、跑测试与检查、实机验收、截图、收日志、在 `tmp/` 写报告，不改源码 / 测试 / 文档 / 配置 / lockfile，不提交，不碰 issue | **违反团队角色分工约定**；规则已写入 [definition.md](../product/definition.md) 第 7 节 |
| 审查子代理写了文件并动了 git | 第 3 批审查时，一个只读子代理不带 `--check` 运行生成脚本，覆盖了 `src-tauri/skills/agentero-cli/references/commands.md`，随后 `git checkout -- src-tauri/skills` 还原到 HEAD。Lead 确认该文件在审查开始前有未提交的修改，这些修改已经丢失；文件由脚本生成；developer 已用 `pnpm cli:skill-ref` 重新生成，现在的 `commands.md` 是重新生成的版本（未提交，并入 #53） | **违反团队角色分工约定**（审查只读）；后续批次已要求严格只读 |
