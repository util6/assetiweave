# memory

Manage progressive Memory: topic evolution commits, project state projections, and session watermarks.

### Use this when
- Continuing or resuming a long-running project that has accumulated topic tree memory.
- Loading recent memory state before generating a new turn summary.
- Committing topic evolution (new node, status change, unexplored siblings) after a session turn.

### Avoid when
- Searching raw conversation cards or outlines (use `aiwc conversation` instead).
- Reading long-term recall digests directly (use the `assetiweave-memory` builtin skill workflow).
- Browsing command syntax by hand (run `aiwc memory --help-all` instead of reading this file).

### Examples
- `aiwc memory recent get --time 24h`
- `aiwc memory state get --current-project`
- `aiwc memory --help-all`

### Related skills
- `aiwc skill builtin read assetiweave-memory`
- `aiwc skill builtin read assetiweave-memory-generation`

### Risk
Read-only. `memory` itself never mutates memory state; mutations live in `commit`, `status`, and `watermark advance|reset`.

### Output
JSON `data` carries the memory projection payload; human mode prints the same projection as compact Markdown.

## recent get

Read the recent memory snapshot inside a time window.

### Use this when
- Resuming work and needing the latest memory nodes without knowing a project slug.
- Checking what was already recorded for the last few hours or days (`--time 24h`, `--time 7d`).

### Avoid when
- You already know the project and want the full project projection (use `aiwc memory project get`).
- You need raw un-enveloped JSON of the state payload (use `aiwc memory state get --raw`).
- You need an absolute date range: time filtering only accepts a relative `<N>h` / `<N>d` span, and the old absolute-date / range switches are gone.

### Examples
- `aiwc memory recent get --time 24h`
- `aiwc memory recent get --time 7d`
- `aiwc memory recent get --all`

### Related skills
- `aiwc skill builtin read assetiweave-memory`

### Risk
Read-only: filesystem and SQLite reads only, zero writes.

### Output
`{"ok":true,"data":{"window":..,"since":..,"until":..,"projects":[..],"nodes":[..]}}`; `window` echoes the canonical slice derived from `--time` (`24h`, `7d`, or `all`), and `since` / `until` are the resolved server-side bounds. `--all` and `--time` are mutually exclusive.

## project get

Read the full Memory projection of one project.

### Use this when
- Loading a project's whole topic tree before deciding the next action.
- Passing an explicit project path from another tool or script.

### Avoid when
- You only have a short time window and no project identity (use `aiwc memory recent get`).
- You want the strongly-typed state object rather than the projection (use `aiwc memory state get`).

### Examples
- `aiwc memory project get --current-project`
- `aiwc memory project get <PROJECT_PATH>`

### Related skills
- `aiwc skill builtin read assetiweave-memory`

### Risk
Read-only: no writes to the memory root.

### Output
`{"ok":true,"data":{"project":..,"topics":[..],"unexplored":[..]}}`; human mode prints the same tree as Markdown.

## state get

Read the strongly-typed memory state object.

### Use this when
- Machine consumption needs the raw state payload rather than a rendered projection.
- You want recent state (no `--project`) instead of a project state.

### Avoid when
- A human-readable projection is enough (use `aiwc memory recent get` or `aiwc memory project get`).
- You need to change node status (use `aiwc memory status`).

### Examples
- `aiwc memory state get --current-project`
- `aiwc memory state get --project <SLUG> --raw`

### Related skills
- `aiwc skill builtin read assetiweave-memory`

### Risk
Read-only.

### Output
`{"ok":true,"data":{...}}` where data is the state payload; `--raw` prints the same payload un-enveloped (script escape hatch, not for `--help-all` consumers).

## commit

Commit one topic evolution step into project memory.

### Use this when
- A session turn produced a new topic node, a status change, or unexplored siblings worth persisting.
- You need to seal the watermark cursor onto the turn that was just committed.

### Avoid when
- Nothing in the memory tree changed this turn (skip, do not commit empty evolutions).
- You only need to read the current projection (use `aiwc memory project get`).

### Examples
- `aiwc memory commit --project <SLUG> --topic <TOPIC_ID> --summary <SUMMARY>`
- `aiwc memory commit --payload @payload.json`
- `aiwc memory commit --file payload.json`

### Related skills
- `aiwc skill builtin read assetiweave-memory-generation`

### Risk
Mutating. Writes the memory tree and advances the watermark cursor; prefer `--payload`/`--file` so the whole evolution is atomic.

### Output
`{"ok":true,"data":{"project":..,"topic":..,"node_id":..,"status":..,"watermark":..}}` (JSON contract is flat; the application layer flattens the payload).

## status

Update the status of one memory node.

### Use this when
- Marking a node `completed`, `dismissed`, or `unexplored` after triage.
- Fixing a node status that was committed with the wrong state.

### Avoid when
- You are creating a new node (use `aiwc memory commit`).
- The node id is unknown (resolve it from `aiwc memory project get` first).

### Examples
- `aiwc memory status <NODE_ID> completed`
- `aiwc memory status <NODE_ID> dismissed --project <SLUG>`

### Related skills
- `aiwc skill builtin read assetiweave-memory-generation`

### Risk
Mutating. Rewrites node status in the memory tree; no dry-run available.

### Output
`{"ok":true,"data":{"node_id":..,"status":..,"updated":true}}`.

## watermark check

Check a session watermark without advancing it.

### Use this when
- Deciding whether a session turn was already processed before committing.
- Verifying a cursor after an interrupted generation run.

### Avoid when
- You already committed the turn and need to advance (use `aiwc memory watermark advance`).
- You want to clear all cursors for a project (use `aiwc memory watermark reset`).

### Examples
- `aiwc memory watermark check --project <SLUG> --session-id <SESSION_ID>`

### Related skills
- `aiwc skill builtin read assetiweave-memory-generation`

### Risk
Read-only.

### Output
`{"ok":true,"data":{"project":..,"session_id":..,"turn":..,"sealed":bool}}`.

## watermark advance

Advance a session watermark to a specific turn.

### Use this when
- A commit already persisted the turn and the cursor must catch up.
- Replaying a failed run that stopped between commit and cursor seal.

### Avoid when
- The turn was not actually committed (check first with `aiwc memory watermark check`).
- You need to clear cursors instead (use `aiwc memory watermark reset`).

### Examples
- `aiwc memory watermark advance --project <SLUG> --session-id <SESSION_ID> --turn <TURN>`

### Related skills
- `aiwc skill builtin read assetiweave-memory-generation`

### Risk
Mutating. Moves the cursor forward; advancing past an uncommitted turn loses work.

### Output
`{"ok":true,"data":{"project":..,"session_id":..,"previous_turn":..,"turn":..}}`.

## watermark reset

Reset session watermarks for one project or all projects.

### Use this when
- Re-processing a session from scratch after a bad commit.
- Clearing stale cursors for a project that was moved or renamed.

### Avoid when
- Normal incremental progress only needs `aiwc memory watermark advance`.
- The project slug is uncertain (`--project` omitted resets every project).

### Examples
- `aiwc memory watermark reset --project <SLUG>`
- `aiwc memory watermark reset`

### Related skills
- `aiwc skill builtin read assetiweave-memory-generation`

### Risk
Mutating and broad: omitting `--project` resets all project watermarks.

### Output
`{"ok":true,"data":{"project":..,"reset":..,"scopes":[..]}}`.
