# Driving the Agentero desktop app with `agentero ui`

Use these commands when a task needs the running GUI: opening something for the
user, checking that a UI flow works, or taking a screenshot. Every control the
user can operate is meant to be reachable this way. Do **not** fall back to
OS-level mouse or keyboard injection (CUA, SendInput, xdotool, AppleScript
clicks). Injected input lands on whatever is under the pointer; in Agentero it
has clicked destructive buttons such as an agent's uninstall.

## The loop: act → wait → check → log

```bash
agentero ui actions --json                 # 1. discover; note data.actionId
agentero ui click library.focus --json     # 2. act (prefer a stable id over a label)
agentero ui wait <next-control-id> --json  # 3. wait for the next state, never sleep
agentero ui actions --json                 # 4. assert on controls[].state
agentero ui screenshot -o step-1.png --json
agentero logs tail --since <actionId> --level warn --json   # 5. errors since step 1
```

`ui actions` returns:

- `actionId`: a UUID that marks this point in the app log. Pass it to
  `logs tail --since`.
- `controls[]`: `{id?, label, role, occurrence, state?}` for the visible,
  enabled controls in that window's viewport. `state` carries `pressed`,
  `selected`, `checked`, `expanded`, `value`, `min`/`max`.
- `commands[]`: command-palette ids for `ui command <id>`.
- `shortcuts[]`: `{id, key, enabled}` for `ui shortcut <id>`.

## Targeting controls

- Prefer `id`, the stable `data-ui-action` such as `pdf.zoom.slider` or
  `settings.appearance.language`. Ids follow `<domain>.<object>.<action>` and do
  not change with the UI language. Labels are localized and can repeat; when you
  must use one, add `--occurrence N`, which is 1-based and matches
  `controls[].occurrence`.
- `ui click <target> --right` opens the control's in-app context menu.
- `ui fill <text>` replaces the text of the **focused** input, so
  `ui click <input-id>` first. `ui key <chord>` sends to the focused control:
  `Enter`, `Escape`, `Ctrl+f`, `Shift+Down`, digits.
- `ui slide <target> <value|min|max|+N|-N>` sets a slider.
- `ui command <id>` runs a command-palette entry, for example `view.toggleChat`.
  `ui shortcut <id>` invokes a global shortcut by id, not by key chord.
- Select-style dropdowns take two clicks: the trigger id, then the option id
  (e.g. `settings.appearance.language` → `settings.appearance.language.en`).

## Windows

- `--window main` is the default. Settings, the detached Agent and annotations
  are separate windows: `ui window settings [--section <id>]`, `ui window agent`,
  `ui window annotations`, then pass `--window settings` (etc.) on every
  following `ui` command.
- If an expected control is missing from `ui actions`, check that you are in the
  right window and section, that it is not scrolled out of the viewport, and that
  it is enabled. `control_not_found` means it is not visible;
  `control_disabled` means it is visible but disabled.

## Workspace commands (no `ui actions` needed)

```bash
agentero ui open papers/cv/2006.11239 --json     # open or focus a Vault-relative path
agentero paper open <ref> --json                 # same, resolved like `paper get`
agentero ui close papers/cv/2006.11239 --json
agentero ui split papers/b --direction right --reference papers/a --json
agentero open "<absolute folder>"                # open a folder as a Vault in the app
```

## Waiting

- `ui wait <target>` waits for a control to appear; `--gone` waits for it to
  disappear.
- `ui wait --idle` waits until no import, parse, layout, translate, sync,
  download or compile job has run for 0.75 s.
- `--timeout` is in seconds (default 10, maximum 120). A timeout is a failed
  step: report it, and do not loop on it forever.

## Screenshots and logs

- `ui screenshot -o <file>.png [--overwrite]` saves the window. Visibility in
  `ui actions` is judged by the web viewport; with mixed-DPI monitors trust the
  screenshot.
- `logs tail` filters: `--since <actionId>`, `--level warn|error|info|…`,
  `--grep <text>`, `-n <lines>` (default 200; 0 = all). `logs path` prints the
  log file location.

## Rules

- One step at a time: act, wait for the result, then continue. Do not chain
  blind clicks.
- Ask the user before any destructive control: delete, uninstall, reset,
  "remove all", or confirm buttons in dialogs. In Settings → Agent, never click
  inside agent rows unless the user asked for that exact action. If an
  unexpected confirmation dialog opens, dismiss it with `ui key Escape` and tell
  the user.
- Do not leave the app in a different state than you found it without saying
  so: theme, language, open windows, the current Vault.
- When you report, give the command sequence, the screenshots and the relevant
  log lines.
