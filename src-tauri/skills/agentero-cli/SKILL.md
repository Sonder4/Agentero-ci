---
name: agentero-cli
version: 24
description: >-
  Operate an Agentero research Vault through the `agentero` CLI (Windows:
  `agentero-cli`): find and inspect papers, import by arXiv id / DOI / URL /
  BibTeX / PDF, edit catalog metadata and tags, read layout regions and
  paragraph anchors, add reading marks, export BibTeX, discover new arXiv
  papers, edit research tables, read or change settings, and drive the running
  desktop app (`ui`) with logs. Use whenever a task touches the Vault catalog,
  papers/, marks, layout, settings or the Agentero window, instead of editing
  `.agentero/` files by hand. Not for running agents or writing NOTES.md prose.
---

# Agentero CLI

The CLI is a stable machine interface to a local Agentero Vault. It reads and
writes the Catalog (`.agentero/catalog.sqlite`), paper folders, marks, layout
indexes and settings, and can drive the desktop app. It does **not** run agents,
chat, or the paper-reader workflow. Writing `NOTES.md` and answering questions
is your job; the CLI gives you the facts and the paths.

## 1. Before the first call

- **Command name.** `agentero` on macOS/Linux, `agentero-cli` on Windows (a
  `.cmd` shim). Examples below say `agentero`; substitute on Windows. Check with
  `agentero --version`. If it is missing, tell the user it is installed from
  Settings → About → Install CLI (new terminals then see it), and meanwhile read
  Vault files directly. Never invent catalog rows.
- **Prefer MCP tools when present.** If your tool list already has Agentero MCP
  tools (`paper_list`, `paper_get`, `layout_list`, `vault_search`,
  `file_read`, …), use them: same engine, no shell quoting. Use the CLI for
  everything MCP does not expose (marks, import pdf/bib, parse, download,
  export, settings, ui, logs).
- **Always pass `--json`.** Output is one compact line; it also disables
  interactive prompts. `--pretty` is for humans only.
- **Find the Vault.** Resolution order: `--vault <path>` → `AGENTERO_VAULT` →
  walking up from the cwd to a folder with `.agentero/catalog.sqlite` →
  `config.toml` default. Inside Agentero the cwd is often a paper or writing
  folder *inside* the Vault, and walk-up handles that. If your prompt names the
  Vault root, or the cwd is outside the Vault, pass `--vault "<root>"`. Do not
  start with `vault list` when you already know where you are.
- **Paths are Vault-relative**, with forward slashes, e.g.
  `papers/nlp/1706.03762`, even on Windows.
- **Quoting.** Quote any argument with spaces. PowerShell: single quotes, and
  JSON arguments as `'{"rows":[...]}'`. cmd: double quotes with `\"` inside.
  In Git Bash on Windows, an argument starting with `/` is rewritten into a
  Windows path; avoid leading slashes, or prefix the command with
  `MSYS_NO_PATHCONV=1`.

## 2. Result contract

```text
stdout  {"ok":true,"data":…}                                       exit 0
stdout  {"ok":false,"error":{"code":"…","message":"…","details":{…}}}  exit 1–4
stderr  progress and diagnostics only
```

| Exit | Meaning | Do this |
|---|---|---|
| 1 | Business error (`paper_not_found`, `paper_ambiguous`, `mark_locate_failed`, `catalog_busy`, …) | Act on `error.code` (see §6) |
| 2 | Usage error (`usage`), or a clap parse error printed as **plain text on stderr, not JSON** | Fix the flags; check `<cmd> --help` |
| 3 | `vault_not_found` | Pass `--vault` |
| 4 | `needs_confirmation`: a destructive op without `-y` | Ask the user, then rerun with `-y` |

Check the exit code first, then parse stdout.

## 3. Read papers with progressive disclosure

Stop at the first level that answers the question.

1. **L0** `AGENTS.md` in the Vault root (usually already in your context).
2. **L1** `agentero paper list --json`: rows are only `id/path/title`. Narrow
   with `--query <text>`, `--tag <t>` (repeatable, AND), `--unread`; add
   `--fields year,date,tags,abstract` only when needed; `--full` is heavy.
   Skip L1 when the user already named or `@`-mentioned the paper.
3. **L2** `{paper}/NOTES.md`. `agentero paper get <ref> --json` adds catalog
   metadata (including the abstract); `paper paths <ref>` lists the files.
4. **L2.5** Layout and marks: `layout list <ref> --kind …`, `mark list <ref>`.
5. **L3** `{paper}/PAPER.md` (parsed text), when there is no TeX.
6. **L4** `{paper}/source/**`; TeX is the most faithful source when present.

Never dump a whole PDF, `PAPER.md` or TeX tree into context by default. Read
the section you need.

**Refs.** `<ref>` is a Vault-relative path or a bare id. Prefer the path. A bare
id that exists on several shelves returns `paper_ambiguous`; retry at once with
a path from `error.details.candidates`.

## 4. Common tasks

```bash
# Find / inspect
agentero paper list --query "diffusion" --unread --json
agentero paper get papers/cv/2006.11239 --json
agentero paper tag list --json

# Import (default parent: papers; pick a shelf with --parent papers/<shelf>)
agentero import id 2006.11239 --json                # arXiv id, DOI or URL
agentero import pdf ./a.pdf ./b.pdf --parent papers/inbox --json
agentero import bib refs.bib --json                  # `-` reads stdin
agentero paper download papers/cv/2006.11239 --json  # fetch PDF / arXiv TeX
agentero paper parse papers/cv/2006.11239 --json     # PDF → PAPER.md (no TeX)

# Catalog edits
agentero paper set-meta <ref> --publication "NeurIPS 2020" --date 2020-12 --json
agentero paper tag add <ref> "diffusion:blue" "to-read" --json
agentero paper tag rm <ref> "to-read" --json
agentero paper tag set <ref> --clear --json          # @zotero:/@arxiv: tags survive

# Bibliography (whole catalog, via the Translator service; needs network)
agentero export bib -o refs.bib --json               # writes the file; data.count / data.writtenTo
agentero export bib --format biblatex --json         # content returned in data.content

# New papers (no Vault needed; library duplicates dropped by default)
agentero discover arxiv -k "world model" -c cs.LG --since 2026-11-01 --top 10 --json
```

Full flags for every group: [references/commands.md](references/commands.md).
When a flag is unknown, use `agentero describe <op-id> --json`
(`agentero describe --json` lists all op ids with side effects). Use it only
when you are unsure; do not call it before every command. Never invent
subcommands: there is no `agentero graph`, `agentero search` or
`agentero notes write`.

## 5. Layout, anchors and marks

```bash
agentero layout list <ref> --kind figure --json          # figure = image + chart
agentero layout list <ref> --kind section --kind paragraph --json
agentero layout get <ref> '#2.1#p3' --json               # region id or exact anchor
agentero mark list <ref> --json
agentero mark add <ref> --quote "verbatim sentence from the PDF" --comment "why it matters" --json
agentero mark add <ref> --region figure-3 --comment "…" --json
agentero mark add <ref> --quote "…" --kind ask --question "Is this assumption needed?" --json
```

- `--quote` is located with the PDF text engine. Copy the sentence verbatim;
  add `--page <n>` or `--match-index <i>` when it occurs more than once.
- **Citations.** For a claim-level citation, query `--kind paragraph`, check
  the returned `text`, `sectionAnchor`, page and bbox, then cite the exact
  `anchor` appended to the local PDF path. `#2.1#p3` is the third body block
  owned directly by Section 2.1; subsections count separately. Never derive
  paragraph numbers from filtered results. A row without `anchor` cannot be
  cited by shorthand. Anchors apply to PDFs only.
- Never hand-edit `marks/annotations.json`, `layout-index.json` or
  `.agentero/catalog.sqlite`. Always write through the CLI.

## 6. Error recovery

| `error.code` | Recovery |
|---|---|
| `paper_ambiguous` | Retry with a path from `details.candidates` |
| `paper_not_found` | `paper list --query …`; do not guess paths |
| `mark_locate_failed` | Retry with a longer verbatim quote and/or `--page`. **Never** invent coordinates |
| `layout_index_missing` | Ask the user to open the paper in Agentero and run figure analysis, or run `layout analyze <ref>` if a provider is configured. Do not invent boxes |
| `layout_raw_missing` | Layout analysis has not run; ask for it. Do not invent paragraph anchors |
| `paper_pdf_missing` / `asset_missing` | `paper download <ref>` first |
| `catalog_busy` | The desktop app holds the database; wait a second and retry once or twice |
| `revision_conflict` (settings, tables) | Re-read to get the new revision, reapply, pass `--expected-revision` |
| `needs_confirmation` | Ask the user; rerun with `-y` only after they agree |

## 7. Safety

- **Destructive: ask the user first.** `paper delete` runs without `-y` and
  moves the folder to the recycle bin; `paper delete --files` deletes
  permanently and needs `-y`. `mark delete`, `feed remove` and
  `settings replace` / `reset` return `needs_confirmation` until you pass `-y`.
  `doctor fix …` without `-y` only reports what it would change; show the user
  that report before rerunning with `-y`.
- **Writes the user notices**: `paper set-read` only after a finished reading
  workflow that completed `NOTES.md`, never after a plain Q&A or summary.
  Re-imports must not overwrite a user's `NOTES.md`.
- **Secrets**: `settings get` masks keys and cookies. Do not use
  `--reveal-secrets` unless the user explicitly asks, and never echo secrets.
- **MCP server**: run `agentero mcp serve` only when the user asks for it. It
  blocks in the foreground, and other commands work without it.
- Keep Obsidian `[[wikilinks]]` intact when you edit Markdown. Never fabricate
  catalog metadata; trust the CLI and the files.

## 8. Settings, tables and logs

```bash
agentero settings keys layout --json                         # list valid keys under a prefix
agentero settings get translate.provider --json
agentero settings set aiResponseLanguage zh-CN --json        # bare text → string; true/42/{…} parsed as JSON
agentero settings unset aiResponseLanguage --json            # back to the default
agentero settings --scope agents get --json                  # scopes: settings|agents|plugins|doctor|cli

agentero table query data/runs.table.json --field Sample --equals A --json
agentero table upsert data/runs.table.json --expected-revision 3 \
  --data '{"rows":[{"values":{"Sample":"B","Score":0.91}}]}' --json
```

- Use **dotted paths** (`translate.provider`). JSON Pointers (`/translate/provider`)
  also work, but Git Bash/MSYS on Windows rewrites a leading `/` into a Windows
  path (`D:/Git/translate/provider` → `settings_path_not_found`).
- Unknown keys are rejected with `settings_invalid_schema`. Find real keys with
  `settings keys <prefix>`.
- Take `--expected-revision` from the previous `settings path` / `table query`
  result.

## 9. Driving the desktop app

Only when the task needs the GUI (open a paper for the user, verify a UI flow,
take a screenshot). The app must be running.

```bash
agentero ui open papers/cv/2006.11239 --json   # open/focus a Vault path
agentero ui actions --json                     # controls, commands, shortcuts + actionId
agentero ui click <action-id-or-label> --json
agentero ui wait <action-id> --timeout 20 --json
agentero logs tail --since <actionId> --level warn --json
```

Rules for the action loop, windows and screenshots are in
[references/desktop-ui.md](references/desktop-ui.md).

## 10. Activation names

Codex `$agentero-cli`, Claude Code `/agentero-cli`, Pi `/skill:agentero-cli`.
Other agents read this file directly.
