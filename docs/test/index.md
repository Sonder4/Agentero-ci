# 测试

PDF bbox benchmark 的单篇试标、教学答案、标注规则与文件交接见 [BBox 标注与教学样例](bbox-annotation.md)。

使用已有人工标注评测启发式融合，见 [OmniDocBench bbox 融合评测](omnidocbench-bbox.md)。

当代码依赖 Vault 路径、Markdown 双链或论文元数据时，测试应优先创建真实的临时 Vault 目录和文件。保持 `src/` 与 `test/` 解耦：应用代码不能 import 测试 fixture 或 helper。

## 测试保留原则

功能和逻辑改动需要编写并运行专门的单元测试，但**新增测试默认只用于本地验证，不提交仓库**。这也适用于 fixture、快照和 Rust 模块内新增的 `#[cfg(test)]` 用例。只有用户明确要求长期保留时，才提交新增回归测试，并说明具体故障风险、现有覆盖的缺口和运行成本。纯文档、格式与无行为变化的样式调整不新增单元测试。

本地验证优先复用已有用例与 helper，只补本次改动涉及的关键输入输出、失败路径和必要边界。临时文件优先放在已忽略的 `tmp/` 下；若测试运行器要求放在 `test/` 或源码模块内，提交前移除本次新增的临时测试与专用辅助代码，复核最终 diff，并重新运行受影响的既有检查。不要移除其他作者的未提交内容。完成后向用户报告验证命令、结果，以及新增单元测试未提交仓库。

既有测试按风险维护，不因上述默认规则自动删除：

| 处理方式 | 判断依据 |
|---|---|
| 优先保留 | 验证持久化、迁移、删除/覆盖、跨平台路径、IPC/事件契约，或能复现真实故障的行为测试 |
| 优先评估删除 | 仅匹配源码文本、锁定样式或组件结构、重复类型系统/上游行为，且不验证独立行为契约 |
| 优先合并 | 相同输入输出和失败风险已被其他用例覆盖；保留最小代表用例及独立边界 |
| 单独评估执行方式 | 真实子进程、引擎、大型 fixture、性能测量等高成本用例；有价值但昂贵不等于应删除 |

不要为满足数量或覆盖率机械增加用例，也不要为降低数量删掉唯一覆盖。静态契约检查只有在对应明确故障风险时才值得保留。CI 耗时分析应区分环境准备、依赖编译、测试收集和实际执行；删除前记录候选用例验证的行为、替代覆盖和预计节省的实测成本。本文只规定评估方式，不改变当前 CI 的执行任务。

### 取舍细则（issue #1043 清理后生效）

- **禁止假 React 运行时**：不得用 `typescript.transpileModule` + `runInNewContext` 自建 hook slots / effect 队列驱动 hook。hook 测试用 happy-dom + 真实 React（`test/helpers/mount.tsx` 的 `mountRoot` / `mountHook`），只 mock IO 边界。VM 仅允许用于执行无法 import 的注入脚本（shipped JS artifact，如 web-view selection bridge、WebView2 pinch 守卫）。
- **禁止镜像生产代码**：测试不得手工复制生产 helper 的实现再断言镜像；必须 import 真品。镜像会随源码漂移，测的不是真实行为。
- **禁止样式/像素/文案锁**：不断言 className、style 像素值、组件渲染顺序、i18n key 字面量或逐句文案；断言语义分支与可观察结果。prompt 类功能产物只保留结构性断言。
- **mock 调用断言的边界**：模块契约本身就是边界调用（如刷新波抑制、跨 vault store 清理）时允许；其余情况断言真实状态/返回值/持久化结果，不复述接线。
- **碎片合并**：同一模块的细碎用例并入主测试文件；<50 行的纯函数契约优先归并而非独立成文件。文件级 `// @vitest-environment` pragma 不同的文件不能合并。测试耗时大头在每文件模块加载与环境创建，合并小文件比删断言更能提速。
- **共享脚手架**：i18n / Tauri 平台 / deferred / 键盘事件 / observers / React 挂载 / fake timers 统一用 `test/helpers/`，不再逐文件复制（见下方目录结构）。
- **假 DOM 时序转手工回归**：依赖真实浏览器布局的时序（跨页划词、菜单/卡片像素定位、zoom/scroll 手势）不写 happy-dom 模拟测试，登记到 [发布前测试大纲](release-checklist.md) §7；可抽纯函数的（metrics、状态机）优先抽出来直测。

## 发布前验收

产品发布 / 打 tag / 分发安装包前的完整流程与 Checklist：

- **[发布流程](release.md)** — 桌面版与 iPadOS 版的 bump、tag、Release 资产、签名与公证要求。
- **[macOS 签名与公证](macos-signing.md)** — Developer ID、notarytool 与 stapler。
- **[iOS TestFlight](ios-testflight.md)** — iOS 签名、上传、App Store Connect 元数据与审核说明（无登录、配对 Notes）。
- **[发布前测试大纲（Checklist）](release-checklist.md)** — 按功能域（Vault、Library、入库、PDF、Agent、远程、CLI、平台矩阵）勾选；含 5 分钟冒烟与明确非目标说明。

## 目录结构

```text
test/
├── helpers/
│   ├── create-test-vault.ts   # 临时目录真实 Vault
│   ├── i18n.ts                # react-i18next mock（t: key => key）
│   ├── tauri.ts               # makeTauriPlatform 平台 mock 工厂
│   ├── deferred.ts            # deferred<T>() promise 控制
│   ├── keyboard.ts            # keyEvent / pressKey 构造
│   ├── observers.ts           # ResizeObserver / matchMedia stub
│   ├── mount.tsx              # mountRoot / mountHook（需 DOM pragma）
│   └── timers.ts              # useFakeTimers 注册
├── scripts/
│   └── create-demo-vault.mjs   # 本地 demo / 手工验收用 Vault
└── *.test.ts
```

- `test/helpers/create-test-vault.ts` 用临时目录创建真实文件形态的 Vault。
- mock 类 helper 经 `vi.mock` 工厂使用：`vi.mock("react-i18next", () => import("./helpers/i18n"))`、`vi.mock("@/lib/core/tauri", async () => (await import("./helpers/tauri")).makeTauriPlatform({ platformOS: "macos" }))`。`vi.mock` 工厂被 hoist，不能引用顶层 import；自定义行为用 `vi.hoisted` 或 async 工厂内 dynamic import。
- `test/scripts/create-demo-vault.mjs` 生成符合 catalog + 嵌套 paper 文件夹约定的 demo Vault（含 `.agentero/catalog.sqlite`，以 schema_version 3 写入，应用或 CLI 打开时迁移到当前版本）。`--verify` 接受 3 到 `catalog/schema.rs` 当前版本之间的任意值。
- 测试文件可以从 `src/` import 生产代码，但生产代码不能从 `test/` import。
- 优先在每个测试内声明最小必要 Vault 文件，让测试数据和断言靠近。

### Demo Vault 脚本

```bash
# 默认写到仓库 tmp/agentero-demo-vault
pnpm demo:vault

# ~/Downloads/agentero-demo-vault（嵌套 papers + catalog 样本数据）
pnpm demo:vault:downloads

# 仅 Create Vault 骨架（无样例论文 / 无 loose media）
pnpm demo:vault:empty -- ~/Downloads/agentero-empty-vault

# 校验已有目录
pnpm demo:vault:verify -- ~/Downloads/agentero-demo-vault
```

Demo 完整包内容（`--empty` 除外）：

| 类别 | 路径示例 | 用途 |
|---|---|---|
| 嵌套 paper 单元 | `papers/nlp/transformers/1706.03762/` | Library / NOTES / 双链 |
| paper 根 PDF | `{paper}/{id}.pdf` | 本地优先 PDF 预览 |
| 非 papers PDF | `assets/sample.pdf`、`notes/attachments/reading-list.pdf` | 任意路径 PDF 预览 |
| 图片 | `assets/figures/*.{png,jpg,gif,webp,svg,bmp,ico}` | 中间栏图片预览 |
| Catalog | `.agentero/catalog.sqlite` | 以 schema v3 写入（含 `is_read` / Translator 列）+ 样例 paper 行，打开时迁移到当前版本 |

每次生成会**重建** `catalog.sqlite`（避免重复跑脚本留下旧 schema）。依赖本机 `sqlite3` CLI。

## CI 与提交前检查

提交前的 lint-staged 对暂存的 TypeScript、JavaScript（含 `.mjs` / `.cjs`）等文件运行 `biome check --write`，统一检查格式、lint 与 import 顺序。`pnpm format:ts` 仅格式化，不能代替完整检查。

CI 的 TypeScript quality 任务分别显示发布同步测试、ACP adapter staging、Biome、类型检查和依赖边界检查；测试分片独立运行。Release 复用同一 CI 工作流检查 tag 对应的提交，全部通过后才创建 Draft Release 和构建产物。CI 使用只读仓库权限，并按调用工作流与 ref 隔离 concurrency，避免普通 CI 与 Release 的验证互相取消。

当前日常 CI 在 macOS 与 Windows 运行桌面 Rust 检查，并在 Linux runner 检查 Android lib 的 target cfg；Linux 桌面完整编译由 Release 构建覆盖。

## 前端测试

运行 TypeScript 单元测试：

```bash
pnpm test
```

Vitest 适合验证纯 TypeScript 逻辑；以下是验证范围示例，不是新增提交测试的清单：

- 双链解析与预览链接重写；
- Vault-relative 路径规范化与目标解析；
- settings、shortcuts、metadata、viewer 等 helper。

涉及 DOMPurify 的 HTML 渲染测试使用 `// @vitest-environment jsdom`（如 `paper-title.test.ts`）。DOMPurify 上游不支持 `happy-dom`，不要用 sanitizer mock 替代标签、属性与活动内容的实际过滤验证。

测试 Vault 语义时，创建临时 Vault 目录，不要在 `src/` 中引入全局 mock 数据：

```ts
const vault = await createTestVault({
 "notes/Source.md": "See [[notes/Target]].",
 "notes/Target.md": "# Target",
});

try {
 const files = await vault.listMarkdownFiles();
 // assertions
} finally {
 await vault.cleanup();
}
```

## Rust 测试

在仓库根目录运行 Host、共享基础层与 CLI 测试：

```bash
cargo test -p agentero
cargo test -p agentero-core -p agentero-mcp -p agentero-cli
```

CI 的 `agentero-tests` 任务运行 Host 与 `agentero-plugin-host` 测试，包含真实插件子进程的取消、超时和资源限制；`cli-tests` 任务同时运行 `agentero-core`、`agentero-mcp` 与 CLI 自身的测试，并保留 CLI 构建检查。仅测试 Host/CLI 不会执行依赖 crate 的单元测试，因此必须显式选择共享 crate。三个 headless 包复用同一任务的 Rust 构建产物与 PDFium provisioning，不执行桌面 ACP adapter staging；PDFium 的构建与运行时路径由现有 CI provisioning 统一设置。桌面 `cargo test -p agentero` 与 `cargo clippy --workspace` 还要先有 `pnpm plugin-worker:stage` 放进 `src-tauri/binaries/` 的 sidecar，否则 `tauri-build` 会像缺少 `src-tauri/pdfium` 一样失败；`cargo test -p agentero-core -p agentero-mcp -p agentero-cli` 不编译 `agentero`，不需要该文件。

`#[cfg(windows)]` 不会出现在 macOS job 里。`rust-windows`（`windows-latest`）跑同一组任务：quality（`cargo fmt --all --check` 与 `cargo clippy --workspace --all-targets -- -D warnings`）、`agentero-tests`、`cli-tests`。Windows 上 `tesseract-rs` 的 Debug `*d.lib` 和空 `eng.traineddata` 见 [CONTRIBUTING.md](https://github.com/poco-ai/agentero/blob/main/CONTRIBUTING.md)；测试任务因此使用 `--release`，让 CMake 产出并链接与 crate 匹配的库名。这里只借用库名，不验证发布优化，所以 job 用环境变量关掉 LTO 并改为 16 个 codegen unit：整包 LTO 让 Windows 上的应用编译从约 23 分钟增加到约 33 分钟，还曾让 rustc 内存不足。

### 本地编译产物

编译产物都在仓库根的 `target/`。根 `Cargo.toml` 的 dev profile 不生成调试信息：崩溃回溯仍有函数名，需要文件和行号时临时设 `CARGO_PROFILE_DEV_DEBUG=line-tables-only`。全部依赖带完整调试信息时，Windows 上的 `target/debug` 曾涨到约 50GB。

Cargo 不会删除用不到的旧产物，下面几处改动是为了不让 `target/` 越积越大：

- crate 版本固定为 `0.0.0`，应用版本由 `crates/app_version.rs` 在编译时从 `tauri.conf.json` 读入，代码里的 `env!("CARGO_PKG_VERSION")` 仍是应用版本。Cargo 会把 crate 版本算进产物文件名；以前每升一次版本，跑一遍构建、测试和 clippy 就多出约 7GB。新增要用版本号的 crate 时，在它的 `Cargo.toml` 写 `build = "../app_version.rs"`。
- `Cargo.lock` 或编译器变化后，下一次 `pnpm tauri dev` / `build`（包括 `build-all.mjs`）先用 `cargo clean` 清掉项目 crate 的旧产物（`scripts/clean-stale-output.mjs`）；它们本来就要重编。只跑 cargo 命令时不会触发，需要时手动运行 `cargo clean --workspace`。
- iOS 的静态库和 Android 的动态库只由 `crates/agentero-mobile` 生成，桌面构建不产出。手机一律用 `pnpm tauri android|ios` 构建；绕过它直接调用 Tauri CLI，会找不到原生库或用到上一次的旧库。
- `agentero` 的 dev-dependencies 不启用正式依赖没有的 feature。`cargo build` 和 `cargo test` 的 feature 不同，Cargo 就会把依赖它的 crate 各存一份。
- 构建脚本只在 `.env` 存在时监听它。监听一个不存在的文件，会让每条 cargo 命令都重编项目 crate。

Linux 上从空目录跑完桌面构建、CLI、两组测试和 clippy，`target/debug` 约 12GB；rustc 给每个增量缓存保留最近两次，所以重编一轮后稳定在约 16GB。明显超过时先查是不是又有产物换了名字。想一次清空，运行 `pnpm clean`。

想让后续编译都是增量编译：

- 不要随手 `cargo clean` 或删除 `target/`，删掉后下一次是全量编译。
- 尽量重复使用同一组命令。`pnpm tauri dev`、`cargo test -p <包>` 和提交钩子里的 `cargo clippy --workspace --all-targets` 选中的包和 feature 不同，依赖会按不同 feature 组合各编一份。每种组合第一次运行时编译，之后复用。把 `agentero` 和 `agentero-cli` 写进同一条 `cargo build` 也算新组合，会多存约 1.7GB，平时分开跑。
- 本地不要用 `--release` 跑测试。release 是另一整套产物，只有 CI 的 Windows 测试任务需要它。
- 暂存区含 `src-tauri/**/*.rs` 时，pre-commit 会运行 `cargo fmt --all` 与 workspace clippy。提交前先关闭 `pnpm tauri dev` 启动的应用：运行中的 sidecar 会被锁住（os error 32），钩子会因此失败。

解析器和 resolver 的临时边界用例可以放在对应 Rust 模块的 `#[cfg(test)]` 中，本地验证后按上述保留原则移除本次新增内容；用户明确要求保留的回归测试除外。依赖 Vault 的 graph/index 测试应创建临时目录和文件，不依赖已提交的缓存文件。

子进程测试应在超时范围内等待就绪信号，避免用固定短 sleep 假定启动完成。ACP 终端测试等待 `ready` 输出，同时单独限制每次 output 调用耗时，继续验证运行中的输出读取和取消能力。

给子进程设定截止时间时要避开 Windows PowerShell 冷启动（CLR + 程序集加载）：在满载的 CI runner 上它可能远超 10 秒。不依赖 PowerShell 语义的测试应直接 spawn 快速命令（如 `cmd /C echo`）；必须用 PowerShell 的测试（如终端 stdio 探针）要给出宽裕预算并轮询就绪信号。

定量对比与瓶颈定位用可选的 JSONL 轨迹，不改变默认启动。见 [性能测试轨迹](performance.md)。

## 手动验证

纯逻辑优先用单元测试验证，新增测试的提交遵循上述保留原则。涉及 UI 或桌面流程时，还需要启动应用检查受影响路径。如果 dev 端口被占用或无法做浏览器/桌面验证，汇报时需要明确说明。

建议用 `pnpm demo:vault` 生成的 Vault 做冒烟：

| 场景 | 预期 |
|---|---|
| 打开 demo vault | catalog 5 篇、Library 可见、tags 可筛 |
| 点 `assets/sample.pdf` / `notes/attachments/*.pdf` | 中间栏 PDF 预览（非 papers 路径） |
| PDF 工具栏：页码 / 底部缩放滑动条 / 大纲 / `⌘F` | 跳页、缩放、书签跳转、命中高亮 |
| PDF 划词 | 平滑蓝色选区 + 操作菜单（高亮/笔记/提问/翻译） |
| 点 `assets/figures/*` 图片 | 中间栏图片预览 |
| Notes / `.md` 中粘贴图片 | 生成 `{mdDir}/assets/*`，正文 `![](./assets/…)`；文件树可见新文件 |
| 选中文档中的图片节点 | 显示 Markdown 源码而非位图；取消选中恢复预览 |
| 删除文档中的图片节点 | 若无其它引用，磁盘 `./assets/` 文件同步删除并刷新树 |
| 文件树删除一项 | 无确认弹窗；项进回收站；Library 下虚拟节点 Trash 打开中间栏可恢复 |
| Library Rescan | 盘上有 catalog 无的 paper 重新出现在表中 |
| 外部编辑器改打开的 `.md` | 应用内编辑器自动重载为磁盘内容 |
| 打开多 tab 后连按 `⌘W` | 无弹层时逐个关 tab；仅剩全库后再按关窗口 |
| 打开设置后 `⌘W` / `Esc` | 先关设置，不关标签 |
| 命令面板 `⌘P` / `⇧⌘P` 打开后再按同键或 `⌘W` | 关闭面板 |
| 触发删除失败 / 无 Vault 操作等 | 右上角 Toast，不出现侧栏 header 错误条 |

## CLI 驱动的桌面测试

桌面流程优先用 `agentero ui` 指令驱动，按「操作 → 等待 → 截图 → 读日志」逐步验证，不用 CUA 模拟点击。要求与缺口见 [../development/cli-ui-automation.md](../development/cli-ui-automation.md)。

1. 启动应用：`pnpm tauri dev`。vite 已在 1420 端口运行时，可用 `pnpm tauri dev --config '{"build":{"beforeDevCommand":""}}'` 复用它（资源需已 stage 过）。
2. 使用与源码同版本的 CLI：`cargo run -p agentero-cli -- <args>`，或 `cargo build -p agentero-cli` 后运行 `target/debug/agentero-cli`。已安装的 CLI 可能落后于工作区。
3. 列出当前窗口可操作的控件：`agentero ui actions --json`（`--window settings` 指定其它窗口）。
4. 触发：`ui click <id|名称> [--occurrence N]`、`ui fill <文本>`、`ui key <组合键>`、`ui slide <id|名称> <值>`、`ui shortcut <id>`、`ui command <命令面板 id>`；打开文档与窗口用 `ui open` / `ui window`。
5. 等待下一状态：`ui wait <下一步要用的控件> [--gone]`，不用固定 sleep；入库、翻译等后台任务用 `ui wait --idle`。需要断言状态时读 `ui actions --json` 中控件的 `state`；失败时按 `error.code` 决定重试还是终止。
6. 截图：`ui screenshot -o <步骤>.png`（Linux 只含页面内容，macOS 需先授权屏幕录制）。`ui actions` 判定的「可见」只看网页视口，混合 DPI 多屏下以截图为准。
7. 日志：应用日志目录中的 `agentero.log`（Windows 为 `%LOCALAPPDATA%\com.poco-ai.agentero\logs\`，其它平台为 Tauri `app_log_dir`）。用 `agentero logs tail --since <actionId> --level warn` 只读本步之后的 WARN / ERROR，再检查有无失败的 `op end … ok=false`。

汇报时列出执行的指令序列、截图和相关日志行；CLI 无法覆盖的步骤（系统对话框、拖拽、视觉细节）单独说明用了什么方式验证。

## 验收脚本（`scripts/acceptance/`）

实机验收优先用脚本跑，不手敲 `agentero ui`。脚本只用 Windows PowerShell 5.1 和 Node，不依赖 Pester；所有 `ui` 调用都带 `--json`，按退出码和 `error.code` 判断结果，不解析文本。

### 构建：debug + no-bundle

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/acceptance/build.ps1
```

- 依次执行 `pnpm tauri build --debug --no-bundle` 和 `cargo build -p agentero-cli`（debug）。产物在 `<target>\debug\agentero.exe` 和 `<target>\debug\agentero-cli.exe`，`<target>` 取 `CARGO_TARGET_DIR`，未设置时为仓库下的 `target`。
- `pnpm install --frozen-lockfile` 只在 `pnpm-lock.yaml` 的哈希变化、或 `node_modules` 不存在时执行；`-ForceInstall` 强制执行。
- 目标盘剩余空间低于 `-MinFreeGB`（默认 15）时不构建。`-ConfigPath` 透传给 `tauri build --config`；`-SkipCli` 只构建 App。
- 输出 `build.json`（提交、是否有未提交改动、每步耗时和退出码、磁盘前后），各步日志写在同一目录。任一步失败时退出码非零。
- 参考耗时：在已有 debug 产物上增量构建，App 约 4.5 分钟，CLI 约 1 分钟；release 打 MSI+NSIS 每轮约 30 分钟。
- debug 构建与安装版共用同一份应用数据（日志、settings、最近打开的 Vault），资源（pdfium、字典、adapters、plugin-host）都在 exe 旁边。两者同时运行时，单实例机制会把请求转给先启动的那个，所以开跑前要关掉安装版。

### 开跑前检查：`preflight.ps1`

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/acceptance/preflight.ps1 -RequireControls chat.site.chatgpt,chat.site.claude
```

一次调用，输出一行 JSON `{ok, checks:[{name, ok, detail}]}`，并写 `preflight.json`。全部通过时退出码为 0，否则为 1。检查项：

| 检查 | 内容 |
|---|---|
| `disk` | 目标盘剩余空间不低于 `-MinFreeGB` |
| `exe` | exe 存在，且修改时间晚于 `-Commit`（默认 `HEAD`）的提交时间 |
| `resources` | exe 旁有 `pdfium\pdfium.dll`、`dictionary\lexicon.sqlite`、`adapters\manifest.json`、`agentero-plugin-host.exe` |
| `instances` | `-Exe` 正在运行，且没有别的 Agentero 窗口实例（常驻 CLI 进程不算） |
| `lock` | GUI 锁空闲，或持有者就是 `-Owner` |
| `foreign` | Host 日志最近 `-ForeignMinutes` 分钟内的 `ui_action`，都能在本机脚本的 `commands.ndjson` 里找到 |
| `controls` | `-RequireControls` 列出的控件 id 都在 `ui actions --json` 里 |
| `zotero` / `zotero-unchanged` | 可选。`-ZoteroDir` 记录 `zotero.sqlite` 的修改时间；结束时再传 `-ZoteroBaseline <开跑时的 preflight.json>` 比对，确认真实目录没被改动 |

“构建是否包含目标提交”目前按 exe 修改时间判断。`agentero ui build` 合入后改为比对它返回的提交。

### 脚本化 playbook

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/acceptance/chat-sites.ps1 -Note notes/live-quote.md -Phases sites,quote,sidebar
```

- 每个阶段由若干步组成：动作（`click`、`command`、`open`）只执行一次，不重试；断言最多重试 3 次，间隔 500 ms。每步写一行到 `results.ndjson`：`{phase, step, result, attempts, ms, evidence}`。只在 FAIL 时截图，报告里只写文件名。
- 业务错误（退出码 1，例如 `control_not_found`）记为 FAIL，继续下一步。用法错误（2）、Vault 错误（3）、输出不是 JSON（CLI 不存在或连不上 App）直接中止本轮，退出码 2。
- 结束时 `summarize.mjs` 把 `meta.json` 和 `results.ndjson` 汇总成不超过 40 行的 `report.md`。有 FAIL 时退出码为 1。
- `chat-sites.ps1` 覆盖：站点互斥选中（`sites`）、引用当前 Markdown 后各站点的附加和复制按钮（`quote`，需要 `-Note`）、收起右栏和切到 Agent 时隐藏站点按钮（`sidebar`）。登录、重启后记住站点、PDF 提问卡片、跨窗口打开仍按手动 playbook 做。
- 脚本运行期间持有 GUI 锁，不改设置，结束时切回 ChatGPT 站点。

### 参数与默认路径

脚本里不写死任何本机路径。顺序是：参数 → 环境变量 → 默认值。

| 参数 | 环境变量 | 默认值 |
|---|---|---|
| `-Exe` | `AGENTERO_EXE` | `<target>\debug\agentero.exe` |
| `-Cli` | `AGENTERO_CLI` | `<target>\debug\agentero-cli.exe` |
| `-LogPath` | `AGENTERO_LOG` | `%LOCALAPPDATA%\com.poco-ai.agentero\logs\agentero.log` |
| `-OutDir` | `AGENTERO_ACCEPTANCE_OUT` | `tmp\acceptance\runs\<run-id>` |
| `-Owner` | `AGENTERO_ACCEPTANCE_OWNER` | `tester` |
| —（GUI 锁） | `AGENTERO_GUI_LOCK` | `tmp\acceptance\GUI.lock` |

验证安装版时传 `-Exe <install-dir>\agentero.exe`。

### 哪些必须用安装包，哪些只在 CI 验证

- **必须用安装包**：安装、升级和卸载（NSIS 钩子）；自动更新（debug 构建没有发布版本号，更新检查返回 404）；文件关联和 `agentero://` 深链接注册；签名相关检查；首次启动的安装目录布局。这些项用 `build.ps1` 以外的 release 打包流程，按 [release-checklist.md](release-checklist.md) 做。
- **只在 CI 验证（ci-only）**：已经下沉为单元测试的项不再实机复验，tester 只看 CI 结果。包括夜晚模式的跨零点、到边界切换、睡眠唤醒、时区和 DST（vitest），以及已有回归测试覆盖的落盘问题。
- **其余功能**用 debug no-bundle 构建加脚本验证即可。

### 测试

`node --test scripts/acceptance/summarize.test.mjs` 覆盖汇总逻辑：NDJSON 解析、阶段判定、报告行数上限、磁盘差值、BOM。PowerShell 部分（参数解析、`ui` 调用封装）没有加 Pester 测试：Windows 自带的是 Pester 3.4，语法与现行 5.x 不兼容，引入 Pester 5 要给开发机和 CI 都加一个依赖；而且这部分的主要行为是调用一个正在运行的 App。可单测的逻辑尽量放进 `summarize.mjs`，PowerShell 只负责调用 CLI 和写 NDJSON。

## 文档验证

修改 docs 或 `mkdocs.yml` 后运行：

```bash
mkdocs build --strict
```

如果本地未安装 MkDocs，先创建文档环境：

```bash
python3 -m venv .venv-docs
. .venv-docs/bin/activate
pip install mkdocs-material==9.7.1
mkdocs build --strict
```

设置窗口启动用例把每次冷导入放进有独立超时的夹具，保留对 Host hydration 和设置广播的原有断言。
