# 远程写作 RPC（Host 端）

> 状态：已实现，未提交（2026-11-24）。代码在 `src-tauri/src/features/writing/remote.rs`，Bridge 接入见文末「接入点」。
> 调用方：平板和手机（共用 Tauri Android 客户端，见 `docs/frontend/mobile.md`），经已配对、已认证的 Bridge 连接调用 `bridge_rpc(method, params_json)`。

平板打开电脑上的写作项目，编辑源文件，带版本号保存回电脑，请电脑编译，再分块拉回 PDF。电脑端是唯一的数据权威。

## 通用约定

| 项 | 规则 |
|---|---|
| 方法前缀 | 全部以 `writing_` 开头，由 Host 分发到 `features::writing::remote::dispatch` |
| 认证 | 与其他 Bridge RPC 相同：连接未通过配对认证时，Host 直接回 `unauthorized`，不会进入本模块 |
| 参数和返回 | JSON，字段一律 camelCase |
| 路径 | 一律是 **Vault 相对路径**，用 `/` 分隔，且必须以 `thesis/` 开头。返回值里也只有相对路径，不会出现电脑端绝对路径 |
| 路径拒绝 | 绝对路径、盘符、UNC、`..`、空路径、不在 `thesis/` 下的路径、经符号链接或 junction 指到 `thesis/` 以外的路径，都返回 `writing_path_invalid` |
| 版本号 | 文件内容的 SHA-256，小写十六进制，64 位 |
| 文本上限 | 读写的文本文件不超过 8 MiB，且必须是 UTF-8 |
| 错误 | 走 Bridge 通用错误：`RpcResult { ok: false, error: { code, message } }`。本模块的 `code` 见「错误码」 |

## 方法一览

| 方法 | 参数 | 返回 |
|---|---|---|
| `writing_project_list` | `{}` | `WritingProject[]` |
| `writing_tree_list` | `{ rootPath, depth? }` | `TreeListing` |
| `writing_file_read` | `{ path }` | `TextFile` |
| `writing_file_write` | `{ path, content, baseSha256?, operationId? }` | `WriteOutcome` |
| `writing_project_inspect` | `{ texPath, rootPath? }` | 项目信息 |
| `writing_build_artifacts` | `{ rootPath }` | 编译产物路径 |
| `writing_compile_enqueue` | `{ texPath, engine?, force? }` | `{ jobId, state, texPath }` |
| `writing_compile_cancel` | `{ jobId }` | `{ cancelled }` |
| `writing_pdf_info` | `{ path }` | `FileVersion` |
| `bridge_read_bytes`（已有） | `{ path, offset, len? }` | `{ file, offset, bytesB64 }` |

### `writing_project_list`

列出 `thesis/` 下的一级目录。跳过隐藏目录和符号链接。

```json
[{ "path": "thesis/paper", "name": "paper", "mainFile": "thesis/paper/main.tex" }]
```

- `mainFile` 先取 `agentero.project.json`（`schemaVersion: 1`）里的 `mainFile`，没有就看 `main.tex` 是否存在，都没有时为 `null`。
- 老 Vault 把唯一的项目直接放在 `thesis/` 下：如果没有子目录、但有 `thesis/main.tex`，返回 `{ path: "thesis", name: "thesis", mainFile: "thesis/main.tex" }`。

### `writing_tree_list`

| 参数 | 说明 |
|---|---|
| `rootPath` | 项目目录，例如 `thesis/paper` |
| `depth` | 递归层数，默认 8，范围 1–16；1 表示只列直接子项 |

```json
{
  "rootPath": "thesis/paper",
  "entries": [
    { "path": "thesis/paper/main.tex", "kind": "file", "size": 1830, "modifiedAt": 1764000000000 },
    { "path": "thesis/paper/sec", "kind": "dir", "size": 0, "modifiedAt": 1764000000000 }
  ],
  "truncated": false
}
```

- 同一层按文件名排序，目录项后面紧跟它的子项。
- 不返回：以 `.` 开头的项、`*.tmp`、原子写入的暂存文件、`node_modules`、`__pycache__`、`_minted*`、符号链接，以及 LaTeX 中间产物（`.aux .log .fls .fdb_latexmk .synctex(.gz) .xdv .out .toc .lof .lot .bcf .run.xml .blg .nav .snm .vrb .ilg .ind`）。PDF 会返回。
- 最多 5000 项，超出时 `truncated: true`。
- `modifiedAt` 是 Unix 毫秒。

### `writing_file_read`

```json
{ "path": "thesis/paper/main.tex", "content": "…", "sha256": "9f86…", "size": 1830, "modifiedAt": 1764000000000 }
```

客户端保存 `sha256`，下次写入时作为 `baseSha256` 传回。

### `writing_file_write`

| 参数 | 说明 |
|---|---|
| `path` | 目标文件。父目录必须已存在 |
| `content` | 完整的新内容（UTF-8，最多 8 MiB） |
| `baseSha256` | 客户端最后读到的版本。**不传或传空**表示「新建」，此时文件必须不存在 |
| `operationId` | 建议每次保存生成一个 UUID。断线重发同一个 `operationId` 时，Host 直接返回第一次的结果，不会误报冲突 |

成功：

```json
{ "status": "written", "path": "thesis/paper/main.tex", "sha256": "60303a…", "size": 1842, "modifiedAt": 1764000001234 }
```

冲突（磁盘没有任何改动）：

```json
{ "status": "conflict", "path": "thesis/paper/main.tex", "currentSha256": "b5bb…", "currentContent": "…" }
```

| 情况 | `currentSha256` | `currentContent` |
|---|---|---|
| 文件存在 | 磁盘当前版本 | 磁盘当前内容；超过 8 MiB 或不是 UTF-8 时为 `null` |
| 文件不存在（传了 `baseSha256`） | `null` | `null` |

注意：冲突是**正常返回**（`ok: true`），不是 RPC 错误。客户端必须检查 `status`。

写入规则：

1. 同一个 Host 进程内，远程写入串行执行；比较版本和替换文件在同一把锁里完成。
2. 磁盘 SHA 与 `baseSha256` 不一致（含「新建但文件已存在」「有 base 但文件不存在」）→ 返回冲突，不写。
3. 一致 → 先写同目录的暂存文件 `.<文件名>.agentero-rename-<uuid>.tmp`，再改名覆盖目标。
4. 新内容和磁盘内容完全相同时不动文件，直接返回 `written`，桌面端不会收到文件变化事件。
5. 不能经符号链接写入。

### `writing_project_inspect`

封装 `latex_project_inspect`。`texPath` 是当前打开的源文件，`rootPath` 可选，用来指定主文件。

```json
{
  "rootPath": "thesis/paper/main.tex",
  "candidates": ["thesis/paper/main.tex"],
  "texFiles": ["thesis/paper/main.tex", "thesis/paper/sec/intro.tex"],
  "bibFiles": ["thesis/paper/refs.bib"],
  "dependencies": ["thesis/paper/sec/intro.tex"]
}
```

Vault 以外的路径（例如 TeX 发行版里的 `.cls`、`.sty`）会被去掉，不返回。

### `writing_build_artifacts`

封装 `latex_build_artifacts`，使用默认构建选项。`rootPath` 是主 `.tex`。

```json
{ "pdfPath": "thesis/paper/main.pdf", "logPath": "thesis/paper/main.log", "synctexPath": "thesis/paper/main.synctex.gz", "flsPath": "thesis/paper/main.fls", "outDir": "thesis/paper", "auxDir": "thesis/paper" }
```

某个产物路径在 Vault 以外或为空时，对应字段为 `null`。

### `writing_compile_enqueue`

封装 `job_latex_compile_enqueue`，进入桌面端同一个任务队列（与桌面端点「编译」相同）。

| 参数 | 说明 |
|---|---|
| `texPath` | 要编译的 `.tex`（一般是主文件） |
| `engine` | `pdflatex` / `xelatex` / `lualatex`，默认 `xelatex` |
| `force` | 强制重新编译，默认 `false` |

```json
{ "jobId": "5a0c…", "state": "queued", "texPath": "thesis/paper/main.tex" }
```

`state` 取任务快照当时的值（`queued`、`running` 等）。之后的进度看下面的事件。

### `writing_compile_cancel`

封装 `job_cancel`。只允许取消**本 Vault 的 LaTeX 编译任务**，其他任务返回 `writing_not_compile_job`。

```json
{ "cancelled": true }
```

任务已经结束时返回 `{ "cancelled": false }`。

### `writing_pdf_info` + `bridge_read_bytes`

`writing_pdf_info` 的返回字段和 `bridge_paper_pdf_info` 完全相同，平板可以复用 `download_host_pdf` 的下载逻辑：

```json
{ "path": "thesis/paper/main.pdf", "size": 482113, "modifiedAt": 1764000005000, "sha256": "e3b0…" }
```

下载流程：

1. 调 `writing_pdf_info` 拿到 `size`、`modifiedAt`、`sha256`。
2. 以 256 KiB 为一块，循环调现有的 `bridge_read_bytes { path, offset, len: 262144 }`。
3. 每块检查返回的 `file.size / modifiedAt / sha256` 与第 1 步一致；不一致说明下载中途重新编译了，从头开始。
4. 拼完后校验整文件 SHA-256，原子写入本地缓存。

`compile:finished` 事件里也带了 PDF 版本（见下），编译成功后可以跳过第 1 步。

## 事件

Host 把 `compile:log` 和 `compile:finished` 转发给**发起这次编译的那条连接**。桌面端自己点的编译、其他设备发起的编译都不会转发。事件仍是 Bridge 通用格式 `event { name, payload }`，客户端映射为 `bridge:event:<name>`。

订阅范围：`writing_compile_enqueue` 成功返回后，这个 `jobId` 加入该连接的订阅；收到它的 `compile:finished` 后自动移除。连接断开后订阅失效，重连后用 `writing_build_artifacts` + `writing_pdf_info` 取最新结果。

### `compile:log`

```json
{ "jobId": "5a0c…", "rootPath": "thesis/paper/main.tex", "line": "This is XeTeX, Version 3.141592653-2.6-0.999996" }
```

### `compile:finished`

```json
{
  "jobId": "5a0c…",
  "rootPath": "thesis/paper/main.tex",
  "success": true,
  "pdfPath": "thesis/paper/main.pdf",
  "logPath": "thesis/paper/main.log",
  "synctexPath": "thesis/paper/main.synctex.gz",
  "dependencies": ["thesis/paper/sec/intro.tex"],
  "diagnostics": [
    { "path": "thesis/paper/main.tex", "line": 3, "column": 1, "severity": "error", "message": "Undefined control sequence.", "source": "latex" }
  ],
  "pdf": { "path": "thesis/paper/main.pdf", "size": 482113, "modifiedAt": 1764000005000, "sha256": "e3b0…" }
}
```

- 所有路径都是 Vault 相对路径；Vault 以外的依赖会被去掉，诊断里 Vault 以外的 `path` 为 `null`。
- `pdf` 只在 `success: true` 且 PDF 存在时给出，否则为 `null`。失败时旧 PDF 可能还在，但不会被当成这次的结果。

## 冲突处理流程

```
平板                                 Host
 │ writing_file_read(path) ───────────▶ 读文件
 │ ◀─────────── content, sha256 = A
 │ （用户编辑，草稿保存在本机）
 │ writing_file_write(path, new, base=A, op=U1) ─▶ 加锁，读磁盘 SHA
 │                                      ├─ 等于 A：原子写入 → written, sha256 = B
 │                                      └─ 不等于 A（桌面已改为 C）：不写 → conflict, currentSha256 = C, currentContent
 │ written：把 B 记为新的 base
 │ conflict：保留平板草稿，给用户看「平板草稿 / 电脑当前内容」对比
 │   ├─ 用电脑版本：丢弃草稿，base = C
 │   └─ 用平板版本（或合并后）：writing_file_write(path, merged, base=C, op=U2)
 │ 断线重试：用同一个 op=U1 重发，Host 返回第一次的结果
```

## 与桌面端编辑器的配合

- 桌面编辑器保存前会读一次磁盘：磁盘内容既不是它上次保存的内容、也不是它自己刚写的内容时，提示保存冲突，不会覆盖（`src/lib/workspace/persistence.ts` 的 `markdownDiskConflicts`）。所以平板写入后，桌面端有未保存修改时会弹冲突提示，而不是静默覆盖平板的内容。
- 桌面端没有未保存修改时，文件监听收到 `vault:file-changed` 后会原地重新加载，显示平板刚写入的内容。这是正常的外部修改，不是误判。
- 暂存文件名带 `.agentero-rename-` 标记，文件监听会把这次替换当成目标文件的内容修改，不会弹「未验证的外部重命名」提示（`src-tauri/src/features/vault/watcher/mod.rs` 的 `is_agentero_atomic_temp`）。
- 内容不变时不写文件，避免桌面端无谓地重新加载。

## 错误码

| code | 含义 |
|---|---|
| `unauthorized` | 设备未配对或未认证（Host 通用） |
| `writing_path_invalid` | 路径不合法：绝对路径、`..`、不在 `thesis/` 下、经链接越界、类型不对（要文件给了目录、要 PDF 给了别的文件、`texPath` 不是 `.tex`） |
| `writing_not_found` | 文件、父目录或编译任务不存在 |
| `writing_not_text` | 文件不是 UTF-8 文本 |
| `writing_too_large` | 文件或内容超过 8 MiB |
| `writing_invalid_params` | 参数格式不对，例如 `baseSha256` 不是 64 位十六进制、`engine` 不支持 |
| `writing_not_compile_job` | 要取消的任务不是本 Vault 的 LaTeX 编译 |
| `writing_compile_failed` | 调用编译相关命令失败（例如找不到 LaTeX 主文件） |
| 其他 | 参数 JSON 缺字段等走通用错误码（如 `json`、`io`） |

## 接入点

| 位置 | 改动 |
|---|---|
| `src-tauri/src/features/writing/mod.rs` | 新增 `pub mod remote;` |
| `src-tauri/src/features/writing/remote.rs` | 全部实现 |
| `src-tauri/src/integration/bridge/host.rs` | 共 5 处、约 15 行：事件监听列表追加 `remote::FORWARDED_EVENTS`；每条连接新建 `CompileSubscriptions`；事件循环里 `compile:*` 走 `compile_jobs.forward`，其他事件逻辑不变；RPC 返回后调 `compile_jobs.observe_rpc`；`dispatch_rpc` 把 `writing_` 前缀转给 `remote::dispatch` |

## 未做

- SyncTeX 正反向定位（`latex_synctex_forward/backward`）还没有暴露，属于平板文档里的 P2。
- 写入后不会自动触发编译；客户端保存成功后需要自己调 `writing_compile_enqueue`。
- 编译使用默认构建选项和默认引擎，不读取桌面端为单个项目设置的 recipe。
- 写入不支持新建目录、删除和重命名。
- `operationId` 只在内存里保存最近 256 条，Host 重启后失效。
