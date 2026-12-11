# conversation

Manage normalized AI conversation records, dialogue turn trees, and memory cards.

### Use this when
- Exploring dialogue history, investigating previous architectural decisions, or retrieving past troubleshooting sessions.
- Inspecting conversation hierarchy (sessions, turns, cards) through compact outlines.
- Synchronizing recent chat sessions from local AI assistants and IDE plugins.
- Listing sessions that already reflect recent local activity: `list` syncs local sessions incrementally before querying, so no manual `sync` is needed first.

### Avoid when
- Managing mounted prompt/rule/skill assets directly (use `aiwc skill` or `aiwc asset` instead).
- Managing long-term memory digests or recall queries directly (use `aiwc memory` instead).

### Examples
- `aiwc conversation list --limit 10`
- `aiwc conversation outline <SESSION_ID>`
- `aiwc conversation search --query "tantivy index"`
- `aiwc conversation sync`

### Related skills
- `aiwc skill builtin read assetiweave-conversation-recall`
- `aiwc skill builtin read assetiweave-conversation-organizer`
- `aiwc skill builtin read assetiweave-memory`

### Risk
Mostly read-only: `search`, `outline` and `card get` query local indexes without writing state. `list` is the exception — it runs one lightweight local incremental sync (local sessions only) before listing and therefore writes local SQLite state; pass `--no-sync` to keep it a pure read. Other stateful modifications are restricted to `sync` and `data repair`.

## search

Search normalized conversation cards for memory retrieval.

### Use this when
- Searching past conversations by keyword, concept, or natural language query.
- Locating specific discussions, decisions, code snippets, or error traces across all indexed sessions.
- Filtering dialogue cards by relative time window (`--time 24h`, `--time 7d`), raw card kinds (`--kinds antigravity.mcp`), semantic roles (`--semantic-roles file-change`), or fixed Answer skeleton visibility (`--include-answers false`).

### Avoid when
- You already have a session ID, turn ID, or card ID and want the structure (use `aiwc conversation outline <ID>` instead).
- You want to fetch the exact card body without searching (use `aiwc conversation card get <CARD_ID>`).
- Dumping an entire session's messages (use `aiwc conversation outline` to inspect structure first to avoid token waste).

### Examples
- `aiwc conversation search --query "tantivy index"`
- `aiwc conversation search --query "login issue" --limit 5`
- `aiwc conversation search --query "refactor" --time 7d --timeline`
- `aiwc conversation search --query "migration" --semantic-roles file-change --include-answers false --format json`
- `aiwc conversation search --query "tool" --kinds antigravity.mcp --format json`

### Related skills
- `aiwc skill builtin read assetiweave-conversation-recall`
- `aiwc skill builtin read assetiweave-memory`

### Risk
Read-only: Safe, queries Tantivy index and SQLite cache without side effects or mutations.

## list

List normalized conversation sessions. Not an unconditional read-only command: by default it first runs one lightweight local incremental sync (local `session` records only), then reads the cache.

### Use this when
- Browsing recent conversation sessions across local IDEs and agents.
- Starting a session-inventory or memory-extraction workflow without hand-running `aiwc conversation sync` first: `list` already syncs local sessions incrementally, so newly finished local sessions show up immediately.
- Filtering dialogue history by relative time window (`--time 24h`, `--time 7d`), project path, or free-text query.
- Discovering session IDs to pass to `outline`.
- Selecting local IDE / agent sessions by source project with `--current-project`, or enumerating the subagent sessions dispatched under one parent with `--parent <SESSION_ID>`. Both belong to the JSON extension layer: they only unlock under an explicit `--format json`, otherwise the CLI rejects them with `JSON_MODE_REQUIRED`.

### Avoid when
- Searching for specific keywords or message contents across conversations (use `aiwc conversation search` instead).
- Inspecting turns or cards within a known session (use `aiwc conversation outline <SESSION_ID>` instead).
- You need a guaranteed zero-write read of the cached snapshot: pass `--no-sync` (or use `aiwc conversation search` / `outline` / `card get`, which never sync).

### Examples
- `aiwc conversation list --limit 10`
- `aiwc conversation list --time 24h`
- `aiwc conversation list --no-sync --limit 10`
- `aiwc conversation list --no-sync --offset 15 --limit 15`
- `aiwc conversation list --format json --current-project`
- `aiwc conversation list --format json --adapter codex`
- `aiwc conversation list --format json --parent 8f3a1c2b`

### Output notes
- Human options are `--time`, `--project`, `--query`, `--limit` and `--no-sync`; `--format table` prints a compact session table.
- The implicit pre-list sync is deliberately narrow: `mode=incremental`, `record_kind=session` (local sessions only — never a `web` adapter), no on-demand online price lookup, and a 10-second budget after which the sync is cancelled. Passing `--adapter <ID>` narrows the sync to that one adapter.
- `--no-sync` skips the implicit sync entirely: the command reads the existing SQLite snapshot and writes nothing; JSON `meta.sync.status` becomes `skipped`, while `meta.last_sync_at` still reports the historical record.
- The table always ends with a `Last sync:` line, including when the list is empty. Three states: a relative time = latest successful sync in the current scope; `never` = no successful sync record within the current scope (this scope simply has none — it does not mean the machine has never synced anything); `—` = the scope is a `web` adapter, for which the local session sync time is meaningless (this third state is deliberate: web records are collected by the web pipeline, so showing `never` would wrongly imply that a sync is missing). Reachability caveat: `—` requires a web adapter scope, and `--adapter` is a JSON extension parameter, so the human table today can only ever show a relative time or `never`; the web scope surfaces in JSON as `meta.last_sync_at: null` with `meta.sync.status: "empty"`.
- `--format json` keeps `data` as the session array and adds an optional sibling `meta` object: `meta.last_sync_at` is an RFC3339 string or `null`, and `meta.sync.status` is one of `ok` / `partial` / `failed` / `empty` / `skipped`, with `meta.sync.warning` holding `null` or a one-line summary. Commands that do not opt into this contract keep the two-key envelope byte-for-byte.
- `partial` means at least one source succeeded but something else did not: either a source errored **or** a plugin was skipped (`skippedPlugins` non-empty). The skipped-plugin part is a deliberate extension of the spec's `errors`-only wording — reporting `ok` there would silently present a stale list, so the skipped plugin and its reason are named in `meta.sync.warning` instead.
- `failed` outranks `partial`: a timeout/cancellation makes the run `failed` even when another source succeeded, because the run was cut short rather than partially complete.
- Degradation never blocks the list: on `partial` (some local adapters errored) or `failed` (overall error, SQLite lock contention, or the 10-second timeout) the command still prints the cached sessions with exit code `0` and emits a single-line warning on `stderr` — no next-step guidance. `empty` means no installed / enabled / usable local session adapter, and is also exit code `0`. Reading the last-sync time is likewise non-blocking: if that read fails, `Last sync` degrades to `never` with a single-line `stderr` note and the command still exits `0` (in that case `never` is indistinguishable from "no successful sync record", so check `stderr`).
- `--offset`, `--unprocessed`, `--parent`, `--adapter` and `--current-project` are registered JSON extension parameters: `--help` hides them from human mode and running them without `--format json` fails with the `JSON_MODE_REQUIRED` error code plus a copy-pasteable hint. `aiwc conversation list --help-all` lists them under `JSON-mode Options (requires --format json)`.

### Related skills
- `aiwc skill builtin read assetiweave-conversation-recall`
- `aiwc skill builtin read assetiweave-conversation-organizer`

### Risk
Writes local state by default: the implicit pre-list incremental sync updates the local SQLite index and sync cursors before the query runs, so `--help-all` reports it as `mutates_state=yes` in Markdown (and as `derived.mutates_state: true` in its JSON form). Use `--no-sync` for a pure read of the cached snapshot.

## outline

Inspect conversation structure with compact columnar outline.

### Use this when
- Gaining an overview of conversation turns, participants, and cards with minimal token overhead.
- Navigating hierarchical conversation structure using any identifier (session ID, turn ID, or card ID / 8-hex prefix).
- Identifying target card IDs before pulling detailed message contents.
- Drilling from a parent turn into the subagent session dispatched there: a turn whose `activities` ends with `Subagent(<role> -> <short_id>)` can be inspected via `aiwc conversation outline <short_id>`.

### Avoid when
- Broadly discovering unknown sessions or searching by topic keyword (use `aiwc conversation list` or `aiwc conversation search` first).
- You already know the exact card ID and only need its raw text (use `aiwc conversation card get <CARD_ID> --raw`).

### Examples
- `aiwc conversation outline <SESSION_ID>`
- `aiwc conversation outline <TURN_ID>`
- `aiwc conversation outline <CARD_ID>`

### Output notes
- Session rows carry only real turns: `[index, turn_id, prompt, activities, cards, answer?, started_at]`. `--prompts` narrows to `[index, turn_id, prompt, started_at]`, `--full` keeps `answer`, and `--layer outline|process|detail` selects the progressive evidence tiers. Pseudo-turn columns `turn_kind` / `agent_role` / `parent_turn_id` no longer exist.
- Turn-level card rows end with `child_session_id`, filled only for `kind = "subagent"` dispatch anchors.
- Inspecting a subagent session itself surfaces `parent_session_id` and `agent_role` at the top level for a breadcrumb back to the parent.

### Related skills
- `aiwc skill builtin read assetiweave-conversation-recall`
- `aiwc skill builtin read assetiweave-conversation-organizer`

### Risk
Read-only: Safe, performs matrix projection on SQLite store without side effects.

## card

Inspect and read individual conversation cards.

### Use this when
- Inspecting or extracting the exact message content/payload of a specific conversation card.
- Outputting raw card markdown/text directly (`--raw`) to pass into prompt context.

### Avoid when
- Browsing conversation turn sequences or parent-child hierarchy (use `aiwc conversation outline` instead).
- Searching for cards by keywords (use `aiwc conversation search` instead).

### Examples
- `aiwc conversation card get <CARD_ID>`
- `aiwc conversation card get <CARD_ID> --raw`

### Related skills
- `aiwc skill builtin read assetiweave-conversation-recall`

### Risk
Read-only: Safe, returns exact card content without mutation.

## card get

Get exact content for one conversation card.

### Use this when
- Extracting the complete raw or formatted message body of a known conversation card.
- Passing verbatim dialogue turns or card snippets into another AI agent.

### Avoid when
- You do not have the card ID or hex prefix (use `aiwc conversation outline` or `aiwc conversation search` first).

### Examples
- `aiwc conversation card get <CARD_ID>`
- `aiwc conversation card get <CARD_ID> --raw`

### Related skills
- `aiwc skill builtin read assetiweave-conversation-recall`

### Risk
Read-only: Safe, returns exact card record content without side effects.

## sync

Incrementally synchronize conversations from local adapters.

### Use this when
- Pulling and normalizing the latest conversation sessions from local IDE / agent adapters into AssetIWeave (`--incremental` by default).
- Forcing a full re-parse and resync of all discoverable sessions (`--full` or `--force`).
- Previewing sync operations safely without persisting changes to SQLite (`--dry-run`).
- Filtering synchronization by record kind (`--kind session` or `--kind web`).
- Updating local SQLite tables and search indexes after new chat turns in external tools.

### Avoid when
- Just inspecting or querying already synchronized conversations (use `list`, `search`, or `outline`).
- Repairing damaged conversation indexes or recovering from corrupted state (use `aiwc conversation data repair`).
- Running `--full` when routine incremental synchronization is sufficient (full reparsing incurs much higher resource/time cost).
- Running large-scale synchronizations in unknown environments without testing with `--dry-run` first.

### Examples
- `aiwc conversation sync`
- `aiwc conversation sync --adapter codex`
- `aiwc conversation sync --full`
- `aiwc conversation sync --incremental`
- `aiwc conversation sync --dry-run`
- `aiwc conversation sync --kind session`
- `aiwc conversation sync --force`

### Related skills
- `aiwc skill builtin read assetiweave-conversation-organizer`
- `aiwc skill builtin read assetiweave-web-conversation-repair`

### Risk
Low to Medium: Updates local SQLite cache and conversation index; does not delete external IDE original history.

## adapter

Manage conversation adapters.

### Use this when
- Inspecting installed conversation adapters (e.g. Codex, OpenCode, Claude Code, Antigravity).
- Checking adapter runtime paths, enabled status, and environment health.
- Enabling or disabling an adapter without uninstalling it, so the change reaches both the desktop switch and the CLI without a restart.
- Promoting an edited adapter package after changing its scripts (fingerprint re-hash) or installing a brand-new adapter package for the first time.

### Avoid when
- Synchronizing conversation sessions (use `aiwc conversation sync` instead).
- Managing target application profiles (use `aiwc profile` instead).

### Examples
- `aiwc conversation adapter list`
- `aiwc conversation adapter inspect codex`
- `aiwc conversation adapter disable claude-code`
- `aiwc conversation adapter enable claude-code --format json`
- `aiwc conversation adapter upgrade --developer`
- `aiwc conversation adapter upgrade -d codebuddy`
- `aiwc conversation adapter upgrade ~/my-codex-v2 --dry-run`
- `aiwc conversation adapter upgrade ~/my-codex-v2 --yes`
- `aiwc conversation adapter unregister <ADAPTER_ID> --yes`

### Output notes
- `enable` / `disable` are the symmetric switch: both atomically update SQLite `plugin_enablements`, the single declarative enablement truth source, and bump the `adapters` state revision across all tenants so any process sees the change without a restart. They never mutate `conversation_adapters.enabled`.
- `upgrade` is the only promotion entry point; there is no separate `register` subcommand. The same command refreshes an already-installed adapter and imports a brand-new one.
- Developer mode (`-d` / `--developer`) syncs `builtin-assets/adapters` (all, or only the named target) and never needs `--yes`; user mode needs `--yes` for a first import because the package is being trusted for the first time. `--dry-run` always takes precedence and never needs `--yes`.
- JSON mode emits `dry_run`, `developer`, `developer_synced`, `summary{total,upgraded,installed,unchanged,skipped,actionable}` and `upgraded[]` with the four bulky `package` / `adapter` / `validation` / `preflight` objects stripped down to canonical fields plus a structured `file_diff`. Human mode prints a one-line summary, then a compact table for changed / warned items only and folds unchanged items into a single line.
- `adapter enable/disable` JSON mode emits exactly `adapterId`, `enabled`, `pluginId`, `source`; human mode prints one confirmation line plus an actionable next step.

### Related skills
- `aiwc skill builtin read assetiweave-conversation-organizer`

### Risk
Low to Medium: `list`, `inspect` and `adapter enable/disable` are reversible; `upgrade` and `unregister` update active adapter registrations. `upgrade` is the single entry point for both refreshing an installed adapter and importing a brand-new one, so a first user-mode import needs `--yes` (or `--dry-run` first).

## adapter enable

Enable a conversation adapter in SQLite `plugin_enablements`.

### Use this when
- Restoring an adapter you previously disabled without reinstalling its package.
- Making an installed adapter participate in `aiwc conversation sync` again.

### Avoid when
- The adapter package is missing or untrusted; repair or reinstall it with `aiwc conversation adapter upgrade` instead.
- You want to remove the adapter entirely (use `aiwc conversation adapter unregister <ADAPTER_ID> --yes`).

### Examples
- `aiwc conversation adapter enable claude-code`
- `aiwc conversation adapter enable claude-code --format json`

### Output notes
- Writes SQLite `plugin_enablements` (`enabled = 1`) and bumps the `adapters` revision across all tenants atomically; no process restart is needed.
- JSON mode emits `adapterId`, `enabled`, `pluginId`, `source`. Human mode prints one confirmation line and suggests `aiwc conversation sync --adapter <id>`.

### Related skills
- `aiwc skill builtin read assetiweave-conversation-organizer`

### Risk
Low: Reversible declaration change only; conversation records are untouched.

## adapter disable

Disable a conversation adapter in SQLite `plugin_enablements`.

### Use this when
- Pausing an adapter's participation in sync while keeping its package and conversation history.
- Silencing an adapter that keeps failing without uninstalling it.

### Avoid when
- You need to delete the adapter and its managed files (use `aiwc conversation adapter unregister <ADAPTER_ID> --yes`).
- The adapter is already disabled; the command is idempotent but changes nothing.

### Examples
- `aiwc conversation adapter disable claude-code`
- `aiwc conversation adapter disable claude-code --format json`

### Output notes
- Writes SQLite `plugin_enablements` (`enabled = 0`) and bumps the `adapters` revision across all tenants atomically; no process restart is needed.
- JSON mode emits `adapterId`, `enabled`, `pluginId`, `source`. Human mode prints one confirmation line and suggests `aiwc conversation adapter inspect <id>`.

### Related skills
- `aiwc skill builtin read assetiweave-conversation-organizer`

### Risk
Low: Reversible declaration change only; existing conversation records are preserved.

## data

Audit and repair normalized conversation data.

### Use this when
- Auditing conversation database integrity and derived search indexes (`data audit`).
- Repairing broken references, normalizing legacy formats, or clearing corrupt entries (`data repair`).
- Rolling back from a previous maintenance backup (`data rollback`).
- Previewing which sessions are cleanup candidates before any destructive action (`data candidates`).
- Deleting selected sessions or a whole candidate category with cascade cleanup (`data cleanup`).

### Avoid when
- Performing normal queries or daily exploration (use `list`, `search`, `outline`).
- Routine conversation updates (use `aiwc conversation sync`).

### Examples
- `aiwc conversation data audit`
- `aiwc conversation data audit --source <SOURCE_ID>`
- `aiwc conversation data repair --dry-run`
- `aiwc conversation data repair --yes`
- `aiwc conversation data rollback --backup-path <PATH>`
- `aiwc conversation data candidates --format json`
- `aiwc conversation data cleanup --session <SHORT_ID>`

### Related skills
- `aiwc skill builtin read assetiweave-web-conversation-repair`

### Risk
High: `repair`, `rollback` and `cleanup --yes` mutate local SQLite tables and conversation indexes. Always execute with `--dry-run` first before applying `--yes`. `data candidates` is strictly read-only.

## data candidates

List read-only cleanup candidates across three categories: migration residue (`missing_migrated`), stale missing sessions (`missing_stale`), and low-value probe conversations (`low_value_noise`).

### Use this when
- Inspecting which old native UUID sessions were taken over by `t3code:<threadId>` threads before cleaning them up.
- Finding `missing` zombie sessions that exceeded the retention grace period.
- Spotting low-value single-turn probe conversations without tool execution, file changes, or subagent derivation, whose estimated size stays below the byte guard (default 4096).
- Checking whether a candidate is referenced by a project memory topic-tree anchor (`PROTECTED`) before asking a human to confirm cleanup.

### Avoid when
- Expecting any deletion: this command never writes, never tombstones, never bumps the search revision, and never rewrites or deletes memory `.json` / Markdown files.
- Needing actual deletion (use `aiwc conversation data cleanup`; this command only previews).
- Hunting for high-value short conversations: keep `--low-value-max-chars`, `--low-value-max-turns` and `--low-value-max-bytes` conservative and review the first prompt in the preview.

### Examples
- `aiwc conversation data candidates`
- `aiwc conversation data candidates --format json --category missing_stale`
- `aiwc conversation data candidates --claimed-native-id <NATIVE_UUID> --claimed-native-id <NATIVE_UUID>`
- `aiwc conversation data candidates --stale-grace-days 30 --low-value-max-turns 1 --low-value-max-chars 8 --low-value-max-bytes 4096`
- `aiwc conversation data candidates --source <SOURCE_ID> --limit 50 --offset 0`

### Output notes
- JSON uses the standard `{"ok":true,"data":...}` envelope; `data.items[].category` is one of `missing_migrated`, `missing_stale`, `low_value_noise`.
- `memory_referenced` and `protected` are true when a project memory topic-tree node anchors the session; protected candidates stay in the list so humans can see why.
- Default rules are conservative: 14-day missing grace, at most 1 turn, probe keyword whitelist or first prompt shorter than 8 characters, no tool/file-change/subagent activity, and estimated size below 4096 bytes.

### Related skills
- `aiwc skill builtin read assetiweave-conversation-organizer`
- `aiwc skill builtin read assetiweave-memory`

### Risk
Read-only: no session rows, tombstones, or search revisions change. Use `--format json` for scripting.

## data cleanup

Controlled cascade cleanup: delete explicit sessions (`--session`) or every session of a candidate category (`--category`). **Dry-run by default** — nothing is written without `--yes`.

### Use this when
- Removing old native UUID sessions already taken over by `t3code:<threadId>` (`--category missing_migrated --claimed-native-id ...`).
- Clearing `missing` zombie sessions that exceeded the retention grace period (`--category missing_stale`).
- Purging low-value probe conversations after reviewing them in `data candidates` (`--category low_value_noise`).
- Deleting a specific session by full id or 8-char short id (`--session <ID>`).

### Avoid when
- You have not reviewed `aiwc conversation data candidates` yet: always preview first.
- You expect memory-anchored sessions to be deleted: they are skipped as `PROTECTED` unless you add `--force-referenced`.
- You pass both `--session` and `--category`: they are mutually exclusive and the command errors out.
- You pass an `external_id` (e.g. `t3code:<threadId>`) to `--session`: it only accepts a full session id or the 8-char short id; read `session_id` from `data candidates --format json` first.

### Examples
- `aiwc conversation data cleanup --format json --session <ID_OR_SHORT_ID>`
- `aiwc conversation data cleanup --session <ID_OR_SHORT_ID> --yes`
- `aiwc conversation data cleanup --category missing_stale --stale-grace-days 30 --yes`
- `aiwc conversation data cleanup --category low_value_noise --low-value-max-bytes 4096 --yes`
- `aiwc conversation data cleanup --category missing_migrated --claimed-native-id <NATIVE_UUID> --yes`
- `aiwc conversation data cleanup --session <ID> --force-referenced --yes`

### Output notes
- JSON uses the standard `{"ok":true,"data":...}` envelope with `dry_run`, `confirm`, `requested`, `resolved_count`, `deleted{sessions,subagent_sessions,turns,parts}`, `targets`, `skipped_protected`, `not_found`, `tombstoned_count`, `search_revision`, `index_status` and `post_check{orphan_turns,orphan_parts}`.
- Without `--yes` (or with `--dry-run`) the database is untouched: no rows, no tombstones, no search revision bump; `deleted` stays zero and `index_status` is `dry_run`.
- Cascade deletes every descendant subagent session, turn and part, writes a tombstone per root session so a later full sync will not resurrect it, and bumps the search source revision.
- Threshold flags (`--stale-grace-days`, `--low-value-max-turns`, `--low-value-max-chars`, `--low-value-max-bytes`, `--low-value-keyword`) are shared with `data candidates` with identical names, meaning and defaults (the byte guard defaults to 4096). `--source` only filters the `--category` path. There is no page limit on `--category`: every matching session is deleted.
- After `--yes` the index status is reported as `stale_scheduled` (a background rebuild was scheduled, not necessarily finished) or `ready`; `post_check` re-runs the orphan checks used by `data audit`.
- `not_found` identifiers are reported but never fail the command (exit code 0). An empty selection (neither `--session` nor `--category`, or a category that matches nothing) is an error.

### Related skills
- `aiwc skill builtin read assetiweave-conversation-organizer`
- `aiwc skill builtin read assetiweave-memory`

### Risk
**Destructive.** `--yes` irreversibly deletes conversation rows and writes cleanup tombstones that block future re-imports. Always run once without `--yes` to inspect the `targets`, `skipped_protected` and `not_found` lists. Memory-anchored sessions are protected by default; `--force-referenced` overrides that protection.

