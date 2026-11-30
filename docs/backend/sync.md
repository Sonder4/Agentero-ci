# Vault 云同步（对象存储 / Git）

桌面端和 CLI 均可在多个设备间同步本地 Vault。对象存储包括支持条件写的 S3 和 WebDAV；Git 后端直接同步工作树和分支。**能连接、上传文件，不代表远端能安全地同步。**

> 桌面设置已移除 Agentero 账户同步。旧配置仍可读取与断开。core 和 CLI 保留使用显式环境凭证的后端，以及对已有写作协作数据库的保护。

引擎位于 `crates/agentero-core/src/features/sync/`（Tauri 无关），桌面端与 headless CLI 共用同一份实现——冲突处理、失败恢复与请求预算语义完全一致；CLI 侧见 `agentero sync`（[cli.md](cli.md)）。桌面端仅在 `src-tauri/src/integration/sync/` 叠加 IPC 命令与调度。

S3 / WebDAV / Google Drive（以及使用显式凭证的 CLI Agentero Cloud 后端）共用同一套状态化同步协议（内容寻址 blob + 不可变 manifest + CAS `HEAD`），契约收敛在 `store.rs` 的 `RemoteStore` trait，`SyncStore` 枚举按配置选择实现，引擎对具体后端无感知。新增这类后端 = 新客户端模块实现 trait + 枚举一个变体。Git 不走 blob store：远端就是 Git 仓库本身，见「Git 后端」。设置页可切换后端；已配置的 Vault 锁定后端选择，需先解绑再切换（换后端即指向另一个远端 store）。Azure Blob、百度网盘等无 S3 / WebDAV 对应凭据模型的服务仍不能接入。

## 模块

`crates/agentero-core/src/features/sync/`（桌面端与 CLI 共享）：

| 文件 | 职责 |
|---|---|
| `config.rs` | `SyncBackendConfig`（`backend: s3 \| webdav \| git` 判别字段，旧 `sync.json` 缺省即 S3）与凭据持久化：XDG `agentero/sync.json`（按 Vault 路径分键，0600）；`secretKey` / `webdavPassword` 出站掩码 / 回传掩码保留旧值（同 translate API key 先例）；`conditionalWrites` 持久化连接测试的条件写探测结果；`webdavUrl` 归一化（trim 尾斜杠 + 坚果云根地址展开，见 WebDAV 节）；Git 的 `gitRemote` / `gitBranch`（Git 不存密钥）；`scope` 同步范围（见下；Git 把排除项写进 `.gitignore`）；`remoteIdentity()` 给出远端 store 标识（后端 + 地址/bucket/prefix + 账号名 + Git 分支，不含密钥），供本地状态在换 store 后判失效 |
| `store.rs` | 后端无关抽象（Strategy）：`RemoteStore` trait 定义后端契约（`ensure_root` / `get` / 条件 `put` / `probe_conditional_writes`，futures 均为 `Send`），`SyncStore` 枚举是唯一的组合点（从配置选择具体客户端并转发）；engine 只依赖 trait，可用内存实现做引擎测试。另含两个客户端共享的 HTTP 工具：`send_with_retries`（幂等操作传输层 3 次重试）、`check` / `etag_of` / `error_chain` |
| `s3.rs` | 最小 S3 客户端：GET / 条件 PUT（`If-Match` / `If-None-Match`）/ DELETE / ListObjectsV2，reqwest + 手写 SigV4（HMAC-SHA256 自实现，RFC 4231 向量测试）；强制条件写（见下） |
| `webdav.rs` | 最小 WebDAV 客户端：Basic Auth + GET / 条件 PUT / DELETE / MKCOL / PROPFIND，见下节；降级模式的发布锁也在这里（见「降级模式与发布锁」） |
| `snapshot.rs` / `scope.rs` | Vault 扫描、范围统计与附件分类；`size+mtime` 未变时复用 base 哈希；统计和各后端共用分类规则（见「同步范围」） |
| `local.rs` | `.agentero/vault.json`（Vault UUID）、`.agentero/sync/{base,state}.json`（`state.json` 含 `lastError`，上次失败原因，成功即清除）、`.agentero/sync/pushed.jsonl`（已上传未发布的 blob，见「请求预算」）；`state.json` 的 `SyncMeta.skipped_names` 记上次提示过的跳过列表，只存本地；降级模式的发布锁 id 由本机 Local 目录的 `sync/install.json` 和 Vault id 算出（见「降级模式与发布锁」）；watcher 忽略 `.agentero/`，无事件回环 |
| `lock.rs` | 跨进程 pass 锁：`.agentero/sync/lock` 上的 advisory 文件锁（flock / LockFileEx），桌面端、CLI 与 cron 在同一 Vault 上串行化；锁随文件句柄释放，进程崩溃不残留 |
| `engine.rs` / `engine/apply.rs` / `engine/recovery.rs` | 分别做三方合并与发布编排、暂存与校验落盘、发布意图与检查点恢复。远端 CAS 失败不执行本地计划。 |
| `git.rs` | Git 同步（见「Git 后端」）：系统 `git` 子进程、仓库/分支/origin 校验、`.git/info/exclude`、按 scope 写 `.gitignore` ，仅撤销新增排除项的暂存、commit → fetch → merge → push、原生冲突 abort、差异计数与 catalog 刷新 |

`src-tauri/src/integration/sync/`（desktop-only 壳层）：

| 文件 | 职责 |
|---|---|
| `mod.rs` | 引擎 re-export + `SyncService` 与 `SyncRunLease`：手动、自动与退出同步共用按 Vault 的进程内占用，guard 释放覆盖正常返回、错误、超时和 task abort（跨进程占用由引擎内文件锁负责） |
| `commands.rs` | `sync_get_status` / `sync_configure` / `sync_disconnect` / `sync_now` / `sync_scope_sizes`（本地各附件分类体积，供设置页展示）；广播 `sync:state` / `sync:progress` 事件 |
| `scheduler.rs` | 自动同步：每 Vault 一个后台任务——启动时同步一次、改动静置 30s 后同步、按 `intervalMinutes`（15/30/60）定时兜底；退出时尽力推送（每 Vault 限 5s） |

## Remote 布局与一次同步

```text
<prefix>/vault.json                  { vaultId, formatVersion, encryption }
<prefix>/HEAD                        { version, manifestKey, updatedAt } ← 唯一可变对象，CAS 推进
<prefix>/manifests/<v>-<nonce>.json.gz
<prefix>/blobs/<aa>/<sha256>         gzip(内容)，内容寻址天然去重
```

一次对象存储同步：恢复未完成记录 → 刷出待写 sidecar → 扫描 → 读 HEAD → 对非空转同步检查条件写能力、身份、清单版本和路径树 → 用上次认可的 base、本地快照和远端清单三方合并。先暂存并校验下载、上传缺少的 blob 和不可变清单，再记录发布意图并 CAS 推进 HEAD。明确收到条件失败时，丢弃暂存计划，用**原始 base 和本地扫描**对新 HEAD 重算（最多五轮）。仅在发布成功或无需发布、直接采纳已读清单时，才把远端文件改动应用到工作树。

### 请求预算（空转短路 / 断点续传）

按请求数计费或限额的后端（坚果云 WebDAV 免费版 600 次/30 分钟、付费版 1500 次/30 分钟，且为**账号级**，与官方客户端共享）下，空转 pass 与失败重试的开销才是主要成本。引擎因此在三处收敛，判据均只比 **hash**（不比 mtime，见下）：

- **已是最新**：若远端标识、HEAD 版本和 manifest 键与上次成功同步一致，本地扫描与基线一致，且范围未改、无需恢复，对象协议只发 1 次 HEAD 指针 GET；云服务注册不计入此数。文件名跳过列表只存在本地 `state.json`，不写远端，不增加请求。首次绑定空远端时从本地文件建立清单；已确认的 HEAD 消失则停止，不推断为删除。
- **无需发布**：合并结果与完整远端 manifest 的路径和哈希一致时，更新本地 base/state 并沿用远端版本。这样下载时产生的 mtime 差异不会让设备反复推进 HEAD。每次覆盖或删除本地文件之前，会在网络读取之后复核该文件的内容。
- **断点续传**：`pushed.jsonl` 记录按 store 身份隔离的已上传 hash，避免同一轮或中断重试时重复传输。它不证明 HEAD 已经发布；成功落盘或采纳后清除。

`MemStore`（`engine.rs` 测试内的内存 `RemoteStore`，带请求计数与可注入的 PUT 配额）覆盖这三条：`idle_pass_costs_one_request`、`idle_devices_do_not_ping_pong_head`（含「真实改动仍会发布并被对端拉取」）、`interrupted_upload_resumes_without_resending`；日志本身的追加/去重/换 store 失效在 `local.rs` 测试内。

合并规则：单侧改动直接采纳；双侧同改 `*.md` 保留 mtime 较新者、较旧者存为 `<name> (conflict <短内容哈希>).md`，重名时追加序号，不覆盖已有副本；`*.table.json` 同样保留两份，冲突副本保留完整 `.table.json` 扩展名以便在科研表格编辑器中核对；其余文件（sidecar/marks/二进制）按 mtime LWW；删除 vs 修改保留修改。Git 使用自身合并与冲突流程。

文件名规则（#58）：内容寻址后端（S3 / WebDAV / Google Drive）按下面的规则处理文件名，Git 后端不做这些检查。

- **整份拒绝（所有平台）**：远端数据不可信。manifest 或 WebDAV journal record 里只要有一条路径满足下面任一条件，整份拒绝，报 `sync_remote_unsafe_path`，本次同步不上传、不下载，也不改本地文件：
  - 某一段去掉结尾的点和空格后为空，或是 `.`、`..`（`...`、`.. ` 在 Windows 上会解析成 `..`）；
  - 某一段去掉结尾的点和空格后是同步忽略的名字（`.agentero`、`.git`、`node_modules`、`.DS_Store`、`*.tmp`、同步存储目录名），例如 `.git.`、`x.tmp.`；
  - 含控制字符（包括 NUL）；
  - 路径以 `/` 开头（包括 `//srv/x`），或含 `\`。

  实现是 `engine.rs` 的 `validate_remote_path` 和 `unsafe_remote_segment`（:1050 附近），manifest 条目和 journal retire 共用；忽略名判断是 `snapshot.rs` 的 `is_ignored_name`，先去掉结尾的点和空格再比较。
- **只在 Windows 上按条跳过**：以点或空格结尾；`CON`、`PRN`、`AUX`、`NUL`、`COM1`–`COM9`、`LPT1`–`LPT9`（不分大小写，带扩展名也算，如 `nul.md`）；含 `< > : " | ? *`（包括 `C:x`）。这些在任何平台上都是合法的远端条目，只是 Windows 存不下（`storable_on` / `NameRules`；测试用 `NameRules::WINDOWS`，Linux CI 上也会跑这条路径）。
  - 跳过的条目不下载，也不当成删除。普通同步的 merge、force pull、force push、WebDAV journal 和 mirror 都一样：条目留在 base 和远端，其他设备照常同步。在别的设备上改名后，新名字会作为普通文件同步过来。判断「已是最新」时不比较这些条目（`same_storable_content`），所以 Windows 上不会每轮都全量拉取。
  - mirror 发布时，把 base 里本机存不下的条目原样带上（`run_mirror` 的 `carried`）。这些条目引用的是上次发布的 blob，所以只在 mirror 的 HEAD 还在时才带。这样 Vault 从 Linux 拷到 Windows 后发布 mirror，不会把这些条目发布成删除。

- **本机新发布的名字必须各平台都能建**：`crates/agentero-core/src/features/sync/engine.rs` 的 `check_publishable`（:1220 附近）逐段检查路径，规则在 `portable_segment`（:1244 附近）。在所有平台上，下面这些都不能新发布：Windows 保留设备名 `CON`、`PRN`、`AUX`、`NUL`、`COM1`–`COM9`、`LPT1`–`LPT9`（不分大小写，带扩展名也算，如 `nul.md`）；以 `.` 或空格结尾的段；含控制字符或 `< > : " | ? * \` 的段。只检查这一轮新发布的条目：远端清单里已有、哈希相同的条目原样保留，所以从别的设备收到这种名字的设备照常同步（测试 `remote_names_pass_and_only_new_unportable_publications_are_refused`、`received_unportable_name_keeps_syncing`）。调用点：普通同步 `run_sync`、本地覆盖远端 `force_push`、镜像发布 `run_mirror`、WebDAV journal 的 `journal::run`（journal 把所有新增都当成新发布检查）。
- **大小写或 Unicode 形式不同、但本机文件系统当成同一个文件的路径，在下载前拒绝**：`engine/apply.rs` 的 `check_name_collisions`（:153 附近）在 `prepare_local` 开头执行，先于任何下载和本地写入，远端两份都保留。是否折叠由 `local::name_folding` 在同步目录里建一个临时文件实际探测本机文件系统得到：Windows 和默认 macOS 折叠大小写，macOS 还折叠 NFC / NFD；Linux 等区分大小写的文件系统不拒绝，两份照常同步（比较用的键由 `engine.rs` 的 `collision_key` 计算；测试 `case_only_twins_sync_on_a_case_sensitive_vault`、`case_only_twins_are_refused_on_a_case_insensitive_vault`）。普通同步、远端覆盖本地 `force_pull` 和 WebDAV journal 都经过这一步。
- **用户看到什么、怎么处理**（整份拒绝、新发布被拒、大小写重名）：只要有一个文件不通过，整个 Vault 这次同步就失败，设置页「同步」标题旁的状态点变红，状态文字换成出错（`sync.statusError`），鼠标悬停状态点能看到同一段提示；手动点同步时还会弹出错误提示（`src/components/settings/panes/sync-pane.tsx`：同步状态事件和 `reportSyncError` 都写入 `syncError`，状态点由 `syncStatusDotClass` 决定）。提示按错误码本地化，转换在 `src/lib/sync/sync-errors.ts` 的 `localizeSyncError`。同步命令返回的错误（`ApiError.code`）和后台、定时同步的 `sync:state` 事件（`payload.errorCode`）都走它，不认识的错误码显示 Host 原文。三类文件名错误的错误码、原文开头和提示（`settings.json` 的 `sync.*`）：
  - `sync_remote_unsafe_path`，原文 `remote has an unsafe file name …`：`remoteUnsafePath`，附原文。
  - `sync_unportable_name`（`check_publishable`），原文以 `sync path {path} cannot be stored on every device` 开头：`unportableName`，写出文件名，请在本机改名后重新同步。
  - `sync_name_collision`（`check_name_collisions`），原文以 `sync paths {a} and {b} differ only in letter case` 开头：`nameCollision`，写出两个文件名，请到能同时保存两份的设备上改掉其中一个，再重新同步。

  前端从原文的固定开头取出路径，这几个词由 Rust 测试固定。取不出路径时改用 `unportableNameUnknown` / `nameCollisionUnknown`，提示末尾附原文。镜像行不走这套：`sync:mirror` 事件不带错误码，镜像发布被 `check_publishable` 拒绝时，行内显示的是英文原文（`liveState.error`）；只有持久化状态（`status.lastError`）时显示 `sync.mirrorError`。

  处理办法：名字不可移植时，在本机把那个文件或目录改名；大小写重名时，到能同时保存两份的设备上（如 Linux）改掉其中一个，然后重新同步。远端名字不安全时改名解决不了，见下一条。
- **远端清单里有不安全的名字时怎么恢复**：远端 manifest 或 journal 里只要有一条不安全的路径（如 `x.tmp.`、`node_modules.`），所有普通同步都停在 `sync_remote_unsafe_path`。每台设备读到的是同一份远端清单，都会停在同一处，所以在任何一台设备上改名都发布不出去。设置页提示（`sync.remoteUnsafePath`）原文：「远端有不安全的文件名，同步已停止。改名解决不了，因为每台设备都会停在这里。请在一台设备上用「本地覆盖远端」重新发布（仅 WebDAV），或把同步改为指向一个空的存储。（{{detail}}）」。恢复办法有两个：
  - 在一台设备上用「本地覆盖远端」重新发布。覆盖流程只支持 WebDAV（`engine.rs` 的 `ensure_webdav_overwrite`）。force push 读旧远端清单时遇到 `sync_remote_unsafe_path`，退回到空的旧清单继续发布（`load_manifest_for_overwrite`，记一条 warn）。旧清单只用来去重上传、带上本机存不下的条目，所以代价最多是多上传一些文件。测试：`force_push_republishes_over_a_remote_unsafe_name`。
  - 把同步改为指向一个空的存储。
  - 「远端覆盖本地」（force pull）会把这些名字装到本地，遇到这个错误仍然拒绝。
- **Git 后端的已知限制**：上面的新发布检查和大小写重名检查目前只在 engine 后端（S3 / WebDAV / Google Drive）生效。Git 后端里，Windows 存不下的名字在 Windows 上拉取时报一条没有分类的 git 错误（没有错误码，显示原文）；只差大小写的两个路径在大小写不敏感的设备上可能互相覆盖。Git 的这两项检查已排期，补上后更新这一条。
- **本地扫描**：本地文件只因为去掉结尾的点和空格才变成忽略名（如 `node_modules.`、`x.tmp.`、`.git `）时不同步，并记一条 warn（`snapshot.rs` 的 `ignored_after_trim`）。这类文件以前会同步。
- **跳过提示**：
  - 引擎每一轮都返回完整的跳过列表：跳过的远端条目（`SyncOutcome.unstorable`）和本地不同步的条目（`ignored_names`）。另外返回 `skipped_changed`：这两类合在一起，和本地 `state.json` 里的 `SyncMeta.skipped_names` 不同时为 true（`engine.rs` 的 `fill_skipped`）。同步本身**不写** `skipped_names`。
  - 去重在桌面端「立即同步」做：只有 `skippedChanged` 为 true 时才弹提示，提示之后调用 `sync_acknowledge_skipped`（`src-tauri/src/integration/sync/commands.rs`，引擎是 `engine::acknowledge_skipped`），把这次显示的名字写回 `state.json` 的 `skipped_names`。这个命令要拿 Vault 的同步锁，有同步在跑时报 `sync_busy`，前端忽略这次失败，下次再提示。自动同步和 CLI 都不写回，所以没人看到的后台同步不会吞掉提示。
  - 列表只存在本地，不写远端。空闲快速路径（「已是最新」那一条）也报告跳过项，包括本地新出现的、名字以点或空格结尾的文件（如刚改名成 `x.tmp.` 的文件，本地扫描不变），这一轮仍然只发 1 个请求（测试 `idle_pass_reports_a_new_trailing_dot_name`）。
  - 两个方向的覆盖流程（force push / force pull）完成后，每次都完整提示跳过项，不去重，也不写回记录（`report_overwrite_skips`；设置页在覆盖完成后直接调 `notifySkipped`）。
  - 设置页把两类合成一条警告提示（`sync-pane.tsx` 的 `notifySkipped`，文案 `sync.unstorable` 和 `sync.ignoredNames`）。每类最多列 5 个，其余写「等 N 个」（`sync.moreFiles`）。
  - CLI 每次都打印全部跳过项，用黄色的 `skipped:` / `not synced:` 标签逐条列出，不去重，退出码仍是成功。这是有意的：CLI 不写回 `skippedNames`，所以每次运行都会列出全部跳过项和未同步项。

升级后老 Vault 的情况：

- **Windows**：`foo.`、`CON.md`、`a ` 这类文件按条跳过，其余照常同步。桌面端「立即同步」对同一份跳过列表只提示一次；CLI 每次都列出。远端有 `...`、`.git.`、`x.tmp.` 这类名字时整份被拒，同步停止，按上面「远端清单里有不安全的名字时怎么恢复」处理。
- **Linux / macOS**：合法条目照常同步。本地叫 `node_modules.`、`x.tmp.` 的文件以前会同步，现在不同步，桌面端「立即同步」对同一份列表提示一次，请改名。远端已经有这类名字时整份被拒，恢复办法同上。

WebDAV journal 不删除从没发布过的本地文件（#57）：`engine/journal.rs` 的 `plan_install`（:207 附近）安装远端视图时，合并基线只放 journal 记录里**同一路径、同一哈希**被某条记录 add 过的本地文件。journal 从没见过的本地文件（因范围被跳过，或者还没发布）没有基线，远端视图里没有它就当成本地新增保留。只有 journal 记录过、又被所有 add 它的记录 retire 掉的版本，才会在本地删除（测试 `unpublished_local_file_is_not_deleted`、`only_recorded_versions_can_be_deleted`）。

## 同步范围（Sync Scope）

范围开关控制论文的 PDF、源码和附件，可减少本机传输和新上传占用的远端空间。笔记、`metadata.json`、`marks/` 和 `assets/` 始终同步。内容寻址后端按设备应用范围。Git 把 `# agentero-sync-start` / `# agentero-sync-end` 区块随仓库版本同步。

- **分类**（`scope.rs`）支持 `papers/` 下任意层级的集合和子类。论文根级 PDF 通过同名目录或 `NOTES.md` / `metadata.json` 识别，并兼容原有一级论文目录中的 PDF。进入论文的 `source/` 或 `attachments/` 后，子树归入对应类别。进入 `assets/` 或 `marks/` 后，文件始终同步。 已有后代论文证据时，集合本身即使叫 `source` / `attachments` 也不算论文资产；缺证据时保留一级目录的旧规则。
- **内容寻址后端**：关闭的类别跳过本地上传、下载和删除，保留远端清单已有条目供其他设备使用。本地 base 只记录本设备参与同步的文件。重新开启后，可从远端下载仍存在的文件。旧版远端 manifest 的 `scope` 字段继续保护曾被过滤而缺失的条目。
- **Git**：范围开关影响共享 `.gitignore` 和尚未提交的新文件，不是设备私有的下载过滤器。已跟踪文件继续接收编辑、拉取及用户主动删除。关闭类别不产生删除提交，不回写旧历史。已被旧版本移除的资料需从备份或已知正常的 Git 提交恢复。
- **重取**：PDF/TeX 可从 `metadata.json` 的来源字段（arXiv ID / DOI / `pdf_url`）重新下载——`job_download_assets_enqueue`（DownloadAssets 后台任务；库表格右键「从来源下载 PDF」、打开论文时自动补下均走此路径）。库列表的 `has_pdf` 由 `paper_list` 经 CapsCache 投影。
- **配置**：`SyncBackendConfig.scope`（缺省全量，兼容旧配置）；设置页以「同步范围」小标题分组展示逐类开关（附本地体积 `sync_scope_sizes`），默认全部开启。

## WebDAV 后端

`webdav.rs` 用 reqwest 手写（不引第三方 WebDAV 库），Basic Auth（坚果云应用密码 / Nextcloud 应用令牌 / NAS 账号均兼容）：

- **目录模型**：WebDAV 需显式建目录。PUT 前按需逐级 `MKCOL`（405 = 已存在），已建目录在客户端内缓存，稳态零额外请求；连接测试 `PROPFIND Depth:0` 根目录，404 则连目录一起创建——用户可直接指向一个不存在的目录（如 `https://dav.jianguoyun.com/dav/agentero/`）。坚果云根地址（`https://dav.jianguoyun.com/dav/`）自动展开为专用文件夹 `agentero/`：根集合可列表但拒绝创建文件（PUT 一律 404 ObjectNotFound），而它恰是官方文档给出的地址；展开是纯函数（trim 尾斜杠 + 根地址映射），`normalized()` 与客户端构造共用——新配置回显实际地址，旧配置无需重存即自愈。
- **连接测试**：PROPFIND / MKCOL 确认目录可用，随后用一次性 key 检查创建和替换条件；认证、权限和服务错误向上传递。详见「条件写与恢复」。
- **兼容性**：已有 HEAD 必须提供强 ETag。即使服务器支持 `If-Match`，忽略 `If-None-Match` 仍不能保证两台设备首次建立 HEAD 时不会互相覆盖。
- **重试**：GET 等操作可重试传输错误；条件 PUT 返回不明确时不透明重发，由下一轮对账。

- **安全约束同 S3**：`https://` 强制（仅 loopback 放行 http），密码掩码同 `secretKey`。NAS 场景的明文 http 与自签名证书 https 均不可用。
- **兼容性（实测）**：路径段 percent-encode、请求带尾斜杠集合形式。坚果云特性：MKCOL 对根 `/dav` 返回 403 OperationNotAllowed（按「已存在/受保护」容忍）；根 `/dav` 不允许创建文件（PUT 一律 404 ObjectNotFound，[#681](https://github.com/poco-ai/Agentero/issues/681)），故根地址自动落到 `agentero/` 子文件夹（见「目录模型」）；顶层目录名长度有限制（`sandbox name is too long`）；顶层目录不可经 WebDAV 删除、非空目录删除需先清空子项——`sync_disconnect` 本就不动远端数据，仅测试清理需注意；**请求按账号限频**（免费 600 次/30 分钟、付费 1500 次/30 分钟），空转成本见「空转短路」。这些历史互操作记录不是当前服务对条件写的保证，以实际探测为准。
- **集成测试**：`engine.rs` `two_device_roundtrip_against_webdav`（`#[ignore]`，env `AGENTERO_SYNC_WEBDAV_TEST_URL` / `_USERNAME` / `_PASSWORD`，连接测试 + 发布/加入/编辑/分歧冲突/收敛全流程，镜像 MinIO 测试）。

## Google Drive 后端

- 通过 `sync::google_drive::create_sync_folder(account_id, name)` 在 My Drive 新建专用同步文件夹。使用已授权的账号 ID 和该文件夹的明确 ID 绑定。CLI 使用 `agentero sync configure --backend google-drive --google-drive-account-id ID --google-drive-folder-id ID`。`--stdin` JSON 对应的字段是 `backend: "googleDrive"`、`googleDriveAccountId` 和 `googleDriveFolderId`。同一文件夹的 ID 在不同设备和已授权账号间标识同一个远端；每台设备须能以自己的授权访问该文件夹及其对象。
- 文件夹标记保存固定的 genesis 和 `vault.json` ID。每次读取 HEAD 从 genesis 按 ID 顺链验证版本、前序摘要、文件夹归属和所有引用的 ID。每条发布记录保存下一槽位的预分配 ID、Vault 身份摘要、以及清单的 Drive ID 和 SHA-256。竞争写入使用同一槽位 ID；只有 Drive 返回 HTTP 409 才按条件写冲突处理，请求结果不明时由引擎对账。连接探测用独立生成的 ID 创建对象，验证重复创建被拒绝并检查原值，随后清理探测对象。
- blob 用内容哈希索引。并发上传和搜索索引延迟可能留下同内容的副本或使刚发布的 blob 暂不可见。读取时验证下载体的 Drive SHA-256，解压内容还须通过引擎的大小和哈希检查，缺失或校验失败会中止同步。同步对象须始终留在原文件夹中。Drive 对不可见的对象也可能返回 404，因此已有设备依赖本地检查点识别回退，首次加入时无法辨别不可见的末端与尚未创建的下一槽位。
- 单次 HEAD 遍历最多验证 4,096 个发布版本并检查链尾，限时 180 秒。每次元数据响应最多 16 KiB，单个压缩 blob 或 manifest 上传和下载最多 272 MiB，blob 查找最多 16 页。遍历开销随历史长度增长，达到版本或时间上限时停止同步。当前没有链压缩或远端垃圾回收。两个独立设备上的并发发布与断线恢复仍需用真实 Drive 验证。

## Git 后端

- **形态**：Vault 根目录就是 Git work tree；远端名固定 `origin`，分支由 `gitBranch` 指定（默认 `main`）。不经过 blob/manifest 引擎，Git 自己保存历史与合并。
- **要求**：本机安装 Git 并可通过 PATH 找到（桌面 GUI 也走 `resolve_command` 的补充路径）。Vault 不能位于另一个 work tree 内、不能是 bare repo / detached HEAD；已有仓库的当前分支必须与配置一致、已有 `origin` 必须与配置 URL 一致，否则同步报错而不静默改仓库。
- **忽略**：`.agentero/`、`.DS_Store`、`*.tmp`、`node_modules/` 通过 `.git/info/exclude` 排除，不写进 `.gitignore`；本地或远端已跟踪 `.agentero` 直接报 `git_agentero_tracked`。`catalog.sqlite` 仍可由 sidecar 重建。同步范围关闭的 PDF / `source/` / `attachments/` 写在 `.gitignore` 的标记区块里，已跟踪文件不因开关而移出索引。
- **一次 pass**：更新范围规则 → 暂存并提交范围内的改动 → 查询远端分支并按需 fetch → 合并 → push。远端无分支时直接推送；本地没有提交时用 `checkout --no-overwrite-ignore -B` 采纳远端，无共同祖先时走 Git 三方合并。检出或合并前先检查远端路径是否与本地未跟踪且被忽略的文件重叠；重叠则停止，请先备份并移开该文件。push 被非 fast-forward 拒绝时重新获取和合并（最多 3 次 push）。
- **冲突**：使用 Git 原生三方合并；有冲突时收集 `--diff-filter=U` 路径、`git merge --abort` 并返回 `sync_conflict`，**不 push、不 auto-resolve**。本地提交保留，用户用 Git/编辑器解决后再同步。
- **认证**：不把 token 写入 `sync.json`；使用系统 credential helper / SSH agent。子进程设置 `GIT_TERMINAL_PROMPT=0`、`GCM_INTERACTIVE=never`、`SSH_ASKPASS_REQUIRE=never`（Unix 未自定义 `GIT_SSH_COMMAND` 时加 `ssh -o BatchMode=yes`），非交互环境失败而不是挂起。HTTPS 没有凭据时设置页按 `git_auth_failed` 提示先用 `git credential approve` 或系统凭据助手存 token，SSH 则提示 `ssh-add`。URL 内嵌凭据、`ext::`、`git://` 一律拒绝。非 loopback 的明文 `http://` 默认关闭，设置页「允许明文 HTTP」（`gitAllowInsecureHttp`，CLI `--git-allow-insecure-http true`）打开后才保存，令牌以明文传输，只适合没有 HTTPS 的内网。自签 HTTPS 可填 CA 证书的绝对 PEM 路径（`gitSslCaInfo`，CLI `--git-ssl-ca`），每次 Git 命令带 `-c http.sslCAInfo=<path>`；留空用系统信任库。证书校验失败为 `git_tls_failed`。不提供关闭证书校验的开关。
- **Windows 进程回收**：每次 Git 命令经 `process::command_output` 先暂停创建、加入独立 Job Object 后恢复运行，避免 Git 启动器派生的 HTTPS / SSH 后代逃逸。命令正常结束、超时（网络命令 600s）或同步任务取消时均关闭 Job，终止该次命令留下的完整进程树；不按进程名清理，不影响其它仓库的 Git。同一守卫也用于写作目录同步、Doctor / 安装器、编译工具和 MCP tunnel。非 Windows 保持原有执行方式。全局 `http.postBuffer` 等用户 Git 配置仍由 Git 自身读取，本修复不会修改；过大的上传缓冲可能放大单次 HTTPS 推送内存占用。
- **触发**：复用自动同步调度（打开 Vault、静置 30s、定时间隔）。退出 flush 跳过 Git——5s 预算可能中断 commit/push 并留下 `index.lock`，下次启动补推。`.git` 与 `.agentero` 已被 watcher 忽略，不会事件回环。
- **限制**：不会清理既有 Git 历史，也不节省已跟踪文件的拉取流量；Git LFS、partial clone 和 sparse-checkout 未接入。

## 条件写与恢复

多设备升级时，先暂停旧客户端的自动同步并备份 Vault，再升级所有写入端。远端格式仍兼容旧版本，但新客户端无法约束旧版本的无条件写入。升级不会找回旧版已传播的删除。

S3 / WebDAV 在绑定时和非空转同步前实测一次性对象：仅创建成功、读出强 ETag、重复创建被拒绝、按当前 ETag 替换成功、按过期 ETag 替换被拒绝。任一条件不成立或探测出错，都不会回退到普通 PUT。唯一的例外是对 WebDAV 显式打开的降级同步，见下节。`conditionalWrites` 是上次连接测试结果，不是写入授权；既有不兼容端点需迁移至支持条件写的远端。Agentero Cloud 依赖服务端对象 API 的条件写契约，不执行临时对象探测。

- **正常落盘**：文件写入临时区并校验声明大小与 SHA-256；应用时重新核对本地文件，再删除已确认的阻挡项、移除空目录、安装新文件。目录含未跟踪文件或符号链接时拒绝替换，不递归清除。多文件应用并非单个文件系统事务。
- **进程中断**：`.agentero/sync/pending.json` 保存目标 HEAD 和受影响路径的原始条目；明确成功后改名为 `accepted.json`。丢失成功响应时核对远端 HEAD；能确认采纳时，用已发布清单与当前磁盘重建路径基线，重新合并未落盘变更，再写 `base.json` / `state.json`。
- **不能判定时停止**：未知发布结果且 HEAD 已越过目标版本、同版本换清单、HEAD 倒退或从既有远端消失、检查点损坏，都不会被解释成远端删除。先备份整个 Vault（含 `.agentero/sync/`），核对远端及其他设备后再决定是否解绑重建基线。恢复中不要切换至旧版客户端。不可变对象和 HEAD 的远端格式不变。
- **Catalog**：落盘或 Git 采纳/合并前写 `catalog.dirty`；重建与清理均成功才移除。失败返回错误并在后续同步重试，SQLite 本身不参与传输。
### 降级模式与发布锁（WebDAV）

- **适用范围**：WebDAV 服务器不支持条件写（例如 fnOS 内置 WebDAV 忽略条件头）。默认关闭，要在每台设备的设置页单独打开「允许降级同步」（`allowDegradedSync`，存 `sync.json`）。只支持 WebDAV（`engine.rs` 的 `resolve_degraded`）：存储支持条件写时走正常协议；不支持条件写且没打开开关时，照旧停止同步。
- **发布流程**（`engine.rs` 的 `publish_head_locked`）：拿发布锁 → 重新读 HEAD，和预期版本不同就放弃本轮 → 锁的年龄达到 TTL 的一半也放弃 → 普通 PUT 写 HEAD → 尽力检测有没有并发的发布方。拿不到锁（Busy）时等「300 ms × 次数 + 随机抖动」后重试，有上限。
- **抢锁**（`webdav.rs` 的 `try_acquire_publish_lock`，Joplin 式软锁，只用 GET、PUT、PROPFIND）：
  1. 本机这个 id 的锁还活着（同一安装打开了同一 Vault 的另一份拷贝，或本机崩溃留下的锁），判 Busy，不覆盖。
  2. PUT 自己的锁文件（内容含 id、获取时间、随机 nonce）。
  3. 列一次 `locks/`，最老的活锁是临时赢家。输了就删掉自己的锁，判 Busy。
  4. 临时赢家等 max(1.1 秒, PUT 耗时的 2 倍)（`LOCK_CONFIRM_DELAY`）后再列一次，仍然赢才算赢。服务器的 `getlastmodified` 只精确到秒，所以看到别人的活锁和自己的时间相差 1 秒以内算平局：两边都释放，加随机抖动后重试。
  5. 赢了之后再 GET 自己的锁文件：nonce 是本次写入的才算拿到锁。nonce 是别人的（同 id 的另一方覆盖了文件），判 Busy，不删锁。文件不见或读不出时删掉自己的锁，判 Busy。
- **年龄和过期**：锁的年龄从 PUT 之前开始算，所以引擎按 TTL 的一半检查时不会高估剩余时间。TTL 是 90 秒（`store.rs` 的 `PUBLISH_LOCK_TTL_SECS`）。
- **释放**：只有锁文件里还是本次获取的 nonce 时才删。别人的 nonce、文件不见、读不出或读取失败时都不删，等它过期。
- **锁 id**（`local.rs` 的 `ensure_device_id`，只用于发布锁）：hash(安装级 id, Vault id) 的前 32 位十六进制。安装级 id 存在本机 Local 应用数据目录的 `sync/install.json`（Windows 上是 `%LOCALAPPDATA%\agentero\sync\install.json`，不随漫游配置同步）。首次使用时创建，文件损坏时换一个新 id。所以 Vault 拷到别的机器或别的安装后 id 就不同。旧版存在 Vault 里的 `.agentero/sync/device.json` 会随拷贝一起带走，现在既不读也不写。旧 id 留下的锁不清理，最多 90 秒后过期。
- **同一安装的多份拷贝**：同一安装打开同一 Vault 的多份拷贝时 id 相同，靠第 1 步（本 id 的活锁还在就判 Busy）和第 5 步的 nonce 校验区分。
- **mirror**：mirror 没有降级协议。mirror 的 HEAD 没有强 ETag 时直接停止，不上传 blob 和 manifest。

## 身份与 Catalog 联动

- `vault.json`（远端）与 `.agentero/vault.json`（本地）配对：从未同步过的 Vault 可加入既有 remote（采纳其 id）；有同步历史的 Vault 拒绝外来 remote。
- 论文权威字段已 sidecar 化：每次 `upsert_paper` 同步投影到 `papers/<id>/metadata.json`；`paper_rescan` 优先从 sidecar 恢复（sidecar 较新则回灌 DB）。因此同步只处理普通文件，`catalog.sqlite` 不出 Vault；拉取后引擎自动 `rebuild_from_disk` + `prune_missing`。

## 前端

设置窗口「同步」pane：`src/components/settings/panes/sync-pane.tsx`；命令封装 `src/lib/sync/api.ts`。仅本地 Vault 可配置（`remote:` 句柄显示提示）。标题旁用小色点展示连接状态（灰=未连接，绿=已连接，蓝=同步中，红=最近一次同步/连接失败）。后端选择为与服务商 logo 同行的下拉框（对象存储 / WebDAV / Git；已配置时禁用并提示先解绑），随后按后端渲染表单（S3：endpoint/bucket/AK/SK + 高级项；WebDAV：服务器地址/用户名/密码；Git：仓库地址/分支、明文 HTTP 开关、CA 证书路径，并说明 HTTPS 需预先存好凭据）。服务商 logo 按钮按后端分组（S3：AWS/R2/MinIO/OSS/BOS；WebDAV：坚果云/Nextcloud；Git：GitHub/GitLab），打开官方配置指南，不会通过外链自动创建或回填凭据。同步范围（见上）在同一 pane：小标题 + 逐类开关（行内显示本地体积，默认全开）。Git 下说明改为写入 `.gitignore`。 切换 Vault 重建表单；后台状态刷新不覆盖未保存的输入。

## 自动同步

配置项 `autoSync`（默认开）与 `intervalMinutes`（15/30/60，默认 30）随凭据存 `sync.json`。调度任务在 `sync_configure` 后（重新）启动、`sync_disconnect` 时停止、应用启动时按配置恢复；每次触发都重读凭据，改配置无需重启。触发器：调度启动即同步一次（≈打开 Vault）、Vault 改动静置 30s、定时间隔兜底；`RunEvent::Exit` 时对所有自动同步 Vault 尽力推送（超时 5s/Vault）。

同一 Vault 的手动、自动、退出同步共用 `SyncRunLease` 占用；不同 Vault 可独立运行。退出 flush 若该 Vault 已在同步则记录并跳过，避免并发改写本地 base/state。正常成功/失败先释放占用再广播既有终态，超时或 task abort 通过 guard 自动释放，后续同步可重新取得占用。

停止或替换调度器会阻止下一轮，不主动中断正在执行的同步。watcher 不可用时保留定时触发。退出时仍为限时的尽力同步，不是落盘完成保证。

## 并发（跨进程）

配置、解绑、同步均先取得该 Vault 的 `.agentero/sync/lock` 再读取或修改绑定。解绑清除已知基线和恢复记录，保留锁文件、Vault 身份、用户数据和远端；全局 `sync.json` 的读改写另由同目录的 `sync.lock` 串行化。

- 拿不到锁立即失败，域码 `sync_busy`（CLI 退出码 1，桌面端记入 `sync:state` error）；使用 `fs2` 的平台锁冲突错误码识别占用，避免 Windows 的 `ERROR_LOCK_VIOLATION` 被误报为普通 IO 错误。
- 正常释放 guard 时显式解锁，再关闭文件句柄，避免复制的句柄（包括 Unix 并发 `fork` / `dup` 继承的描述符）延迟释放同一把锁。进程退出、崩溃或被杀时仍由系统在最后一个相关句柄关闭后释放，无陈旧锁文件清理。
- 桌面端手动 / 自动 / 退出同步与 CLI `sync now` 均走该入口；`SyncRunLease` 仅叠加进程内 UI 状态（`running`）。
- 该锁不约束其他编辑器。应用前按路径重新校验本地内容，不将 Vault 锁当作整个文件系统的事务。

## CLI（headless）

`agentero sync`（[cli.md](cli.md)）面向无桌面环境的服务器：同一引擎、同一 `sync.json` 绑定、同一冲突与断点续传语义。典型服务器侧接入（vault 从未同步过，引擎自动采纳远端 `vault.json` 的 id 完成加入）：

```bash
agentero vault create ~/papers
AGENTERO_SYNC_ACCESS_KEY=… AGENTERO_SYNC_SECRET_KEY=… \
  agentero sync configure --vault ~/papers \
    --backend s3 --endpoint https://<account>.r2.cloudflarestorage.com --bucket papers
agentero sync now --vault ~/papers --json   # cron / 助理调用，退出码即成败
agentero sync status --vault ~/papers --json  # lastError 给出上次失败原因

# Git：Vault 即 work tree；认证走系统 credential helper / SSH agent
agentero sync configure --vault ~/papers \
  --backend git --git-remote git@github.com:you/papers.git --git-branch main
# 内网明文 HTTP（令牌明文传输）与自签 HTTPS：
# agentero sync configure --vault ~/papers --backend git \
#   --git-remote http://git.lan/you/papers.git --git-allow-insecure-http true
# agentero sync configure --vault ~/papers --backend git \
#   --git-remote https://git.lan/you/papers.git --git-ssl-ca /path/to/ca.pem
agentero sync now --vault ~/papers --json
```

凭据安全：secret 不进 argv（flag 只收 endpoint/bucket 等非敏感字段），来源为 `AGENTERO_SYNC_*` 环境变量、TTY 交互（`--json` 下绝不提示）或 `--stdin` JSON；所有输出经 `masked()` 掩码，`remoteIdentity()` 与日志均不含密钥。Git 不接收 secret flag，也不做 TTY 提示；使用系统 Git 凭据。`--exclude` 对三种后端通用；Git 把排除项写进仓库 `.gitignore`。

## 安全约束

远端对象视为不可信输入，引擎在应用前统一校验：

- **manifest / journal 路径净化**（`engine.rs` 的 `validate_manifest` / `validate_remote_path`）：路径必须非空，不能以 `/` 开头，不能含 `\`；每一段去掉结尾的点和空格后不能为空，不能是同步忽略的名字，也不能含控制字符。否则整份拒绝（`sync_remote_unsafe_path`，见「文件名规则」）——杜绝经 `vault.join` 越界写/删文件。
- **hash 校验**：manifest 中 hash 必须是 64 位小写 hex（sha256），防止畸形 key  panic 或索引到 `blobs/` 之外。
- **解压限流**：blob 解压上限为 manifest 声明 size（sha256 校验兜底），manifest 解压上限 256MiB，防 gzip bomb。
- **强制 TLS**：`validate()` 要求 S3 endpoint 与 WebDAV URL 均为 https；仅 loopback（`localhost` / `127.0.0.1` / `::1`）放行 http（本地 MinIO 测试场景），避免 SigV4 / Basic 凭据明文传输。Git 的非 loopback `http://` 另有显式开关，默认关闭；自签 HTTPS 只接受用户指定的 CA 文件，不关闭校验。WebDAV 仍不接受明文 http 与自签证书。

## 边界（后续分期）

状态栏指示、孤儿 blob GC、E2EE、官方托管凭据 provider 均未实现，见设计草稿分期表。Git 后端的 LFS、按论文按需拉取（partial clone / sparse-checkout 或 `sync_fetch_papers`）同样属于后续 Phase（#781 暂不关闭）。同步范围已通过 `.gitignore` 排除，不清理已有历史。
