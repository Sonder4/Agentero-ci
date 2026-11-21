# Agent 协作设计

本文记录协作的整体设计。界面遵循 [Agent 侧栏改版](agent-panel-redesign.md) 的极简约定。协作 1 已实现，现状见 [前端 Agent 面板](../frontend/agent.md#协作者) 与 [后端 Agent](../backend/agent.md#协作者team)；下文「协作 1 与设计的差异」列出尚未做到的部分。

## Lead 与 Worker

主会话作为 Lead。用户从标题下的「＋」手动添加协作者并交代任务，也可允许 Lead 调度。预设为文献调研、精读分析、写作、审稿人、排版审阅。预设只指定任务提示与默认权限，Agent 和模型可单独选择。缺少 MCP 的 Agent 仅可作为 Worker，由 Host 转交任务和自动回报。

## Host 与调用边界

Rust Host 的 `TeamService` 复用 ACP 会话池，每个 Worker 有独立 ACP 会话。以 Vault、Lead 会话和 Worker ID 寻址。权限按 Worker 记录，不继承 Lead 的写权限。默认拒绝直接写 Vault，TeX 变更走 Papilot 副本与审阅，其他写入逐次询问用户。若适配器可绕过权限桥直接写文件，启动 Worker 时须隔离工作目录，并为需要 Vault 上下文的工具提供只读入口。

参考 `src-tauri/src/integration/context_mcp.rs` 和 `src-tauri/src/features/agent/context_turn.rs` 注入会话作用域的 stdio MCP。Host 根据注入的会话身份校验每次调用，拒绝跨团队请求。Lead 工具为 `create_worker`、`send_to_worker`、`list_workers`、`get_worker_status`、`interrupt_worker`、`archive_worker`；Worker 工具为 `send_to_lead`。UI 和 MCP 共享同一个 TeamService。

## 投递与回收

- 每个 Worker 持有 FIFO。常规消息等当前轮完成；steer 可在适配器支持时进入当前轮，否则优先排到下一轮；取消仅移除待投递项，interrupt 单独终止当前轮。
- 投递经「接收确认 → 提交」完成。适配器未接收时回滚到队头；已接收后出现异常时登记失败，避免重复执行。队列回执可区分等待、送达、取消与失败。
- Worker 每个已结束轮次生成一次回报。Lead 空闲时投递，繁忙时批量合并。手动回报与自动回报按轮次关联，避免同一结论重复发出。在 Lead 接收前保留原队列，接收后确认送达。
- 同时至多四个 Worker 运行。闲置释放 ACP 进程并保留会话 ID；切换 Vault、归档和退出都回收任务、监听和进程。代际检查丢弃迟到事件。
- 团队、角色、会话关联及回报状态按 Vault 写入应用数据目录。对话正文由现有 Agent 历史保存，`catalog.sqlite` 继续只管理论文目录。

## 界面与阶段

标题下用一行 „主会话 · 文献调研 · 精读分析 · ＋“ 切换。添加入口用浮层呈现角色、Agent、任务和权限。Lead 消息流用「已派发给精读分析 ›」「精读分析 已回报 ›」展示回执与回报；展开后可跳往对应会话。控件提供 `agent.team.session.<id>`、`agent.team.add`、`agent.team.role.<id>`、`agent.team.dispatch`、`agent.team.receipt.<id>`、`agent.team.report.<id>`、`agent.team.steer.<id>`、`agent.team.cancel.<id>`、`agent.team.interrupt.<id>` 和 `agent.team.archive.<id>`。

协作 1 交付单机团队、手动与 MCP 调度、FIFO 与 steer/cancel、终态自动回报、权限隔离和会话切换。CLI 验收用 demo Vault 验证不同会话、忙期排队、取消、四并发上限和切 Vault 回收。IPC 类型和事件同时更新 bindings、契约检查以及 CLI 能定位的控件。

协作 2 结合 Papilot 扩展工作副本、每段审阅、跨轮协作和恢复。Windows 先验证进程树回收；远程适配器待身份与权限模型能覆盖时再接入。

主要风险是 ACP 适配器的 steer/MCP 能力差异、迟到帧造成重复回报、Vault 切换与待处理任务竞态，以及工具进程绕开写入边界。验收需覆盖每种权限路径及退出回收。

## 协作 1 与设计的差异

- steer 只把任务排到队头，下一轮执行，不进入正在运行的一轮。
- 投递记录和回报只在内存里。重启应用或关闭窗口后，协作者的角色、Agent、权限和 provider 会话 ID 仍在，历史任务和回报不再显示。
- 投递没有「接收确认」阶段：Worker 一旦开始运行就记为运行中，异常登记为失败，不回滚到队头。
- Worker 的工作目录在应用数据目录下，不在 Vault 里。Vault 只能通过提示中给出的绝对路径读取；适配器若不经权限桥直接写文件，仍能写进 Vault，这一点要靠 Papilot 副本（协作 2）补上。
- 协作者没有独立的模型、推理强度和 Skill 选择，沿用该 Agent 的默认值。
- 「允许 Lead 调度」用添加浮层里的「只开启协作」按钮表达：建一个空团队，Lead 下一轮起获得团队工具。
