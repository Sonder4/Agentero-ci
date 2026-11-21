# Agent 侧栏改版

## 极简验收标准

1. 只有输入框外壳有边框。消息区无卡片，无头像的助手消息直接排文。用户消息靠右，用浅色填充；内容列最大约 560 px。
2. 过程信息收为一行弱色文字，如「已工作 38 秒 ›」「2 个文件已修改 +12 −4 · 审阅 ›」「精读分析 已回报 ›」。点击后展开。工具条目为带箭头的单行。
3. 复制、重试、分叉和存笔记仅在悬停或键盘聚焦时显示。
4. 标题栏仅放会话标题、历史和新建会话。Agent、模型、推理强度、协作与权限集中到输入框底部的一枚胶囊按钮和一个浮层。
5. 协作者共用聊天区域。标题下的「主会话 · 文献调研 · 精读分析 · ＋」切换当前会话。
6. 有计划时输入框上方显示一行可展开文字；有权限请求时原位展示允许和拒绝，不弹模态框。
7. 正文约 14 px，辅助文字约 12 px。使用两档灰度，状态色留给成功、警告、错误，四周保留空白。

本文记录分阶段设计。已交付的界面行为以 [Agent](../frontend/agent.md) 为准。借鉴 Cindy 的组件安排和交互，使用 Agentero 的主题色、Tailwind、shadcn 和 AI Elements。

## 现状与差距

| 现状 | 目标 |
| --- | --- |
| 技能藏在 `$` 与 `/`；`@` 候选扁平 | `＋` 让技能可发现；引用按最近、文件与论文、广场、会话分组 |
| 聊天里不能用插件 | 优先接入 MCP 连接器，之后接入插件宿主命令 |
| 工具详情主要是卡片，计划内嵌在消息中 | 工作过程默认收为单行，当前计划放到输入框上方 |
| 权限请求是模态窗口 | 在输入框原位处理 |
| 缺少每轮文件变更与完整的消息操作 | 增加可展开的变更摘要，复制、重试、分叉与存为笔记按能力呈现 |

## 阶段和组件映射

交付顺序为 A 输入框 → B 消息流 → 协作 1 → [Papilot M1](papilot-integration.md) → C 插件 → 协作 2 与 Papilot M2–M3。

| 阶段 | Cindy 参考 | Agentero 落点 |
| --- | --- | --- |
| A | ChatInput、ComposerCard、AtMentionPanel、SlashCommandPalette、UnifiedModelPanel、PermissionPrompt | `agent-composer.tsx`、`composer/`、`use-agent-composer.ts`；同一个 AgentPanel 支持 Zen 与独立功能窗 |
| B | UserMessage、AssistantMessage、WorkGroupBlock、ToolCallCard、ThinkingCard | `chat-transcript.tsx` 与消息、工具渲染组件；保留虚拟列表、流式合帧与结构化块 |
| B | PinnedPlanPanel、TurnChangesCard、MessageActionBar、JumpToBottomChip | `agent-panel.tsx`、`chat-transcript.tsx`；轮次变更与消息操作使用现有会话状态 |
| 协作 1 | OrcaWorkerPanel、OrcaSplitView、AgentActionRow | 标题下会话切换、回执与回报行，以及 [Host 会话编排](agent-collaboration.md) |
| C | composer 的附件与命令入口 | 先接 MCP 连接器，权限随会话；插件宿主命令经现有 broker 注册，执行结果进消息流 |

阶段 A 保留独立会话草稿、引用与选择区域、视觉批注、图片上限、队列、IME、紧凑模式和跨窗交接。技能显示名称、说明和来源；文件面板支持键盘浏览。暂未声明的 Agent 能力不可选，并说明原因。

阶段 B 在运行时呈现最近五项活动，结束后合为用时行。思考、工具和计划可展开。保留引用、来源链接、AskUserQuestion 与迟到工具更新。出错或中断时显示状态；长会话提供回到底部和上一问入口。消息操作仅在可用时呈现，存笔记走 Vault 现有写入路径。

Papilot 在 TeX 项目中提供编译诊断附件。阶段 B 的变更行先留出「审阅 ›」位置，等 M1 可打开审阅时启用。审阅任务使用同样的单行样式。Codex 为首个适配器；按 hunk 选中修改后一次应用；保存约一秒后出正式 PDF；先在 Windows 验收。

## CLI 验收入口

| 区域 | `data-ui-action` |
| --- | --- |
| 输入框 | `agent.composer.input`、`agent.composer.add`、`agent.composer.add.<item>`、`agent.composer.modelPill`、`agent.composer.send`、`agent.composer.stop` |
| 引用 | `agent.mention.select.<id>`、`agent.slash.select.<id>` |
| 权限 | `agent.permission.allow`、`agent.permission.deny` |
| 消息流 | `agent.workgroup.toggle`、`agent.plan.toggle`、`agent.turnChanges.toggle`、`agent.turnChanges.review` |
| 消息操作 | `agent.message.copy`、`agent.message.retry`、`agent.message.fork`、`agent.message.saveNote` |
| 跳转 | `agent.jump.bottom`、`agent.jump.prevQuestion` |

使用 demo Vault 以 `agentero ui actions/click/fill/key` 验收。窄栏和宽栏分别截图；每个浮层验证键盘进入、选择、关闭和返回焦点。权限审批单独验证允许、拒绝和切窗后待处理请求。
