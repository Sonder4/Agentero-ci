# 产品与需求

用户需求、已确定的默认行为、工程规则，以及整理需求用到的会话记录索引。

| 文档 | 内容 |
|---|---|
| [应用定义](definition.md) | 定位、功能需求及状态、默认行为、工程与交付规则、待确认问题、需求时间线 |
| [Cindy 会话索引](sessions-cindy.md) | Cindy 里与 Agentero 相关的 Lead / Worker 会话：用户要求、决定、未完成事项 |
| [Claude Code 会话索引](sessions-claude.md) | `~/.claude/projects/` 里 Agentero 的 Lead / Worker 会话 |
| [Codex 会话索引](sessions-codex.md) | `~/.codex/sessions` 里与 Agentero 相关的子代理和审批审查会话 |

约定：

- 会话索引只记主题、决定、涉及文件和未完成事项，不整段抄原文。
- 密码、token、Cookie、签名密钥和个人信息一律写作「[已省略]」。
- 需求以 `definition.md` 为准；会话索引是它的来源记录。
- 各文中的状态（含「代码未提交」）按整理时间记录，之后的合入情况以 `git log` 为准。
