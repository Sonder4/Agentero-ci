# 0.16.10 工作区改动与验收记录

> 记录 `design/refined-v2` 工作区中这一批改动：改了哪些功能、对应到哪些文档、代码做到什么程度、有哪些验收证据。版本按 `package.json` 的 0.16.10。本文只覆盖这一轮要同步文档的功能。

## 状态口径

| 标记 | 含义 |
|---|---|
| 代码完成 | 代码已实现；提交状态以 Git 历史为准 |
| 已验收 | 有 `tmp/acceptance/` 下的实机或 QA 证据，注明包与版本 |
| 部分验收 | 只覆盖部分场景，缺口写在「未验证」 |
| 未验收 | 没有证据，或证据对应的包不包含该改动 |

已实现功能的正式说明在 [`../frontend/`](../frontend/index.md) 与 [`../backend/`](../backend/index.md)；本文只做索引，不替代功能文档。验收报告在 `tmp/acceptance/`，不纳入版本管理。

## 本轮改动与文档

| 功能 | 代码状态 | 记录到 | 验收证据 |
|---|---|---|---|
| 平板界面密度 85% / 纯图标 95%，1rem 13.6 dp；触控区保持 44 / 48 | 代码完成 | [tablet-sizing.md](../frontend/tablet-sizing.md)、[mobile.md](../frontend/mobile.md)、[usage/index.md](../usage/index.md) | 只有 `tmp/acceptance/tablet-density` 的浏览器夹具和 `test/tablet-sizing.test.ts`；**无真机验收** |
| 平板连接路径标签（直连 / 中继 + 传输 + RTT） | 代码完成 | [mobile.md](../frontend/mobile.md) | 组件在移动端侧栏和设置页；没有单独截图验收 |
| Android 本地 PDF 经 SAF 导入（`content://` 暂存后入库） | 代码完成 | [mobile.md](../frontend/mobile.md) | 0.16.9 正式包合成 PDF 导入通过（`tmp/acceptance/local-embedding/report.md`） |
| 平板翻译 / 重排 / SAF 导出 / 停止 | 代码完成 | [mobile.md](../frontend/mobile.md)、[translate.md](../frontend/translate.md) | 0.16.9 正式包：合成 2 页 PDF，翻译 21/21 段、中文重排、公式图表、对照截图；译文与双语两种 PDF 导出后回读校验。**停止后仍有新任务入队**（`result=requested` 先于 `restore=partial`），原因未查 |
| Windows 桌面译文导出（CLI `ui pdf-export`） | 代码完成 | [translate.md](../frontend/translate.md)、[cli.md](../backend/cli.md) | **未验收**：运行中的 Host 是 0.16.8，不认识新动作；带修复的重建替换 `agentero.exe` 时被 Windows 错误 5 中断（`tmp/acceptance/tablet-translate/report-0169-export-block.md`） |
| Google Drive 账号状态（`label` / `status` / `expiredReason` / `scopeStale`）与重新授权撤销规则 | 代码完成 | [development/google-drive.md](google-drive.md)、[usage/google-drive.md](../usage/google-drive.md) | 0.16.2 安装包 e2e：connected、`scopeStale=false`、三个入口；0.16.3 侧栏验收部分通过，日志脱敏问题在 09:31 构建复测通过 |
| 同步 #57 / #58、跳过提示、降级模式与发布锁 | 代码完成 | [sync.md](../backend/sync.md) | 引擎单测通过；WebDAV 双端真机未测，MinIO/WebDAV 集成测试仍忽略 |
| Windows 托管 EmbeddingGemma 2 与论文语义索引 | 代码完成 | [library.md](../frontend/library.md)、[settings.md](../frontend/settings.md)、[api.md](../backend/api.md)、[cli.md](../backend/cli.md)、[catalog.md](../backend/catalog.md) | 0.16.10 QA Vault：CPU/Vulkan 加载、合成样本、真实库索引（**76 篇中实测索引 37 篇**）。真实库界面搜索已在补丁快照前端复验（`tmp/acceptance/qa-01610-semantic/report.md` 第 8 节）：中英文 UI 查询、面板关闭/重开、与同模型 CLI 排名和分数一致，未复现此前的白屏 |
| 平板经配对电脑导入 Drive PDF | 代码完成 | [mobile.md](../frontend/mobile.md) | `tablet-drive-import.tsx` 经 Bridge 取 `gdrive_accounts`；无独立实机验收 |

## 验收边界（不要写成已通过）

- **平板包**：0.16.9 是正式包（`com.poco_ai.agentero`）；0.16.6 的 `com.poco_ai.agentero.translationqa` 是隔离 QA 包，因系统文件选择器过滤 PDF，端到端用例没有执行。平板 0.16.10 没有正式包验收。
- **Windows 导出**：桌面 CLI 导出尚未验收，见上表；发布前需用版本匹配的 Host 与 CLI 复测。
- **真实论文嵌入**：只对真实库做了只读索引（37 / 76 篇，实测范围），没有修改正文。真实库界面搜索已在补丁快照前端复验：中英文查询、面板关闭/重开、与同模型 CLI 的排名和分数一致，未复现此前的白屏；初次白屏的根因仍未确认，不能用非法响应单测当作根因。复验时补丁只在 `tmp/acceptance/` 快照里；语义结果校验与平板翻译停止两个修复已在 0.16.12 合入，打包版与平板实机未复验。只读核对：`catalog.sqlite` 与 `catalog.sqlite-wal` 的大小、哈希、mtime 均未变；`catalog.sqlite-shm` 的 mtime 随 SQLite 打开更新，内容哈希未变。
- **发布状态**：0.16.10 只有工作区版本号和 QA 证据，**没有 tag / release 记录，不能写成已发布**。
- **平板同步**：平板上的 Drive 导入依赖已配对电脑；平板直连 Drive / WebDAV 未交付。

## 关联文档清单

- 前端：[mobile.md](../frontend/mobile.md)、[tablet-sizing.md](../frontend/tablet-sizing.md)、[library.md](../frontend/library.md)、[translate.md](../frontend/translate.md)、[settings.md](../frontend/settings.md)、[pdf.md](../frontend/pdf.md)、[index.md](../frontend/index.md)
- 后端：[sync.md](../backend/sync.md)、[api.md](../backend/api.md)、[cli.md](../backend/cli.md)、[catalog.md](../backend/catalog.md)
- 开发/产品：[development/google-drive.md](google-drive.md)、[usage/index.md](../usage/index.md)

## 0.16.11 续记

- ChatGPT 网页侧栏支持手动和自动保存 Markdown。Windows 开发版验证了默认关闭、开启后写盘、同一会话手动回读和重复导出去重。[使用说明](../frontend/chatgpt-mode.md)
- Windows x64 安装包、更新签名和 CLI 均在本地构建。覆盖安装后 App 与 CLI 均为 0.16.11，CLI 可连接桌面窗口，已核对 PDFium、插件宿主及 CPU/Vulkan 运行时。现有模型权重完整。
- Bridge、平板和 Windows PDF 导出仍以对应的验收边界为准。

## 0.16.13 续记

- 图片内文字翻译默认关闭，图题和正文继续翻译。启用时以阅读器注释和 PDF 批注呈现图内译文，保留原图。注释写入与源图保护已做离线回读验证。Windows 旧候选包已验证默认关闭、译文对照及 PDF 导出，最终候选的注释入口未单独实测。
- 修复 PDF 公式省略号和下标裁剪。Windows 安装版回读了译文与双语 PDF，样本第 7 页两处下标恢复到接近原文字形的高度，后接正文逗号仍随译文呈现。实时画布未对该位置取得近景，旧缓存的按块补全仅有离线验证。
- 修复嵌入网页侧栏导致宿主命令无法识别窗口的问题。Windows 已验证侧栏打开时的翻译任务，并在打开和隐藏期间检查日志，未见原窗口类型错误。开启侧栏期间 Drive 读操作和退出后窗口状态恢复未完整覆盖。
- 重度 PDF 操作后的白屏仍待定位。公式复验当轮未复现。
