# skill

Catalog, organize, mount and inspect local Skill assets across source registries and target profiles.

`aiwc skill` is the single command tree for Skill catalog observation, asset-group
composition, batch / exclusive mounting and physical mount inspection. It calls
`AppService` in-process; it never edits SQLite or symlinks directly and never renames a
conflicting Skill to make a mount succeed.

### Use this when
- Discovering Skills across one or more sources, groups, origins or keywords.
- Grouping complementary Skills into reusable asset groups and curating manual members.
- Batch-mounting Skills or groups onto one or more target profiles, or switching a profile
  to an exclusive group scene with a reviewable plan.
- Inspecting physical mount state (`mounted`, `not_mounted`, `conflict`, `broken`).
- Backing up local Skills into the Skill Library or deleting an unused Skill safely.

### Avoid when
- You manage conversation-parsing adapters or ACP provider runtimes (use `aiwc conversation`
  or `aiwc provider`).
- You want to browse command syntax by hand (run `aiwc skill --help-all` for the complete
  command map, argument contracts, affordance guidance and risk profiles in one call).
- You expect automatic renaming or a shim when two Skills share a name: same-name conflicts
  are rejected fail-fast with zero filesystem or intent changes.

### Examples
- `aiwc skill --help-all`
- `aiwc skill list --format json`
- `aiwc skill list --source "Alpha Source" --origin local_folder --query helper`
- `aiwc skill mounts --issues-only`
- `aiwc skill group list --profile codex`
- `aiwc skill mount alpha-skill --profile codex --dry-run`
- `aiwc skill reconcile --dry-run --format json`
- `aiwc skill doctor --format json`
- `aiwc skill rehydrate --lock-sha --format json`

### Output notes
- All new/modified commands (`list`, `mounts`, `mount`, `unmount`, `backup`, `delete`,
  `group *`, `group member *`, `profile list`) implement the dual-mode contract: Table mode
  prints a compact summary or plan table, `--format json` prints `{"ok":true,"data":...}`.
- List commands (`skill list`, `skill mounts`, `skill group list`, `profile list`) emit a
  record array as `data`; write commands emit a stable receipt object with counts and
  per-item details. Partial failures exit non-zero with `error.code = "PARTIAL_FAILURE"` and
  carry the structured result in `error.details`.
- Legacy commands (`builtin`, `read`, `import`, `search`, `acquire`, `remote`) keep their
  existing compatibility contract and output shape; do not assume the new receipt fields
  for them.
- `--help-all` (Markdown or `--format json`) never initializes the database or touches files.

### Related skills
- `aiwc profile list`
- `aiwc source list`
- `aiwc skill builtin read assetiweave-memory`

### Risk
Observation commands `list`, `mounts` (without `--refresh`), `group list`, `group show`,
`group member list`, `builtin *`, `read`, `search`, `remote *`, `doctor` and `profile list` are
read-only. `mounts --refresh` persists a new physical-mount snapshot and is therefore
state-mutating. `mount`, `unmount`, `backup`, `delete`, `group create`, `group update`,
`group delete`, `group mount`, `group unmount`, `group switch`, `group member add/remove/set`,
`reconcile`, `rehydrate`, `import` and `acquire` mutate catalog, group, source or mount state;
destructive commands require `--yes` or only preview under `--dry-run`, and same-name
conflicts abort the whole batch atomically.

## list

List installed Skills with source, group, origin and keyword filters.

### Use this when
- Comparing Skill assets across one or more sources with `--source`.
- Narrowing by asset group (`--group`), source origin (`--origin`) or keyword (`--query`).
- Building a cross-source complement / conflict analysis from a single JSON call.

### Avoid when
- You need physical mount state or issues (use `aiwc skill mounts`).
- You only need raw built-in Skill markdown (use `aiwc skill builtin read <name>`).

### Examples
- `aiwc skill list`
- `aiwc skill list --source "Alpha Source" --format json`
- `aiwc skill list --origin git_repo --query helper`
- `aiwc skill list --group "Writing Kit"`

### Output notes
- JSON `data` is an array of records: `id`, `name`, `source_id`, `source_name`,
  `description`, `display_path`, `groups[]` (`id`, `name`) and `mounted_profiles[]`
  (`id`, `name`, `enabled`).
- Table mode prints the same records as a compact table with Name, ID, Source, Description,
  Groups and Mounts columns plus a total line.
- `--source` is repeatable and multiple sources are OR-ed; other filters are AND-ed.
  Unknown or ambiguous references fail with a stable error code instead of guessing.

### Related skills
- `aiwc skill mounts`
- `aiwc skill group list`

### Risk
Read-only: reads catalog, source, group and mount-intent projections; never writes.

## builtin

Inspect built-in Skills shipped with the application.

### Use this when
- Listing bundled Skills or reading one built-in Skill's raw Markdown.
- Discovering the workflow Skills the app expects an AI agent to follow.

### Avoid when
- You want mounted catalog Skills from user sources (use `aiwc skill list`).
- You want to load a built-in Skill into the backup library (use `aiwc skill import`).

### Examples
- `aiwc skill builtin list`
- `aiwc skill builtin read assetiweave-memory`
- `aiwc skill builtin read assetiweave-conversation-organizer`

### Output notes
- `builtin list` keeps the legacy contract: JSON prints an envelope with built-in metadata;
  Table prints Name / ID / Description.
- `builtin read` prints raw Markdown to stdout unchanged.

### Related skills
- `aiwc skill read assetiweave-memory`

### Risk
Read-only: bundled assets only, zero database or filesystem writes.

## builtin list

List built-in Skills with their names, IDs and descriptions.

### Use this when
- Getting a quick inventory of bundled workflow Skills.
- Looking up the exact built-in name to pass to `skill builtin read`.

### Avoid when
- You need user-registered source Skills (use `aiwc skill list`).

### Examples
- `aiwc skill builtin list`
- `aiwc skill builtin list --format json`

### Output notes
- Legacy contract preserved: JSON prints `{"ok":true,"data":[...]}`; Table prints a
  Name / ID / Description table and a total line.

### Related skills
- `aiwc skill builtin read assetiweave-memory`

### Risk
Read-only.

## builtin read

Read raw Markdown content of one built-in Skill.

### Use this when
- Loading the full instructions of a bundled Skill for an agent workflow.
- Checking which built-in skill name exists before reading it.

### Avoid when
- You want a catalog Skill's display path or metadata (use `aiwc skill list`).

### Examples
- `aiwc skill builtin read assetiweave-memory`
- `aiwc skill builtin read assetiweave-conversation-organizer`

### Output notes
- Prints raw Markdown to stdout; unknown names fail with `SKILL_NOT_FOUND`.

### Related skills
- `aiwc skill builtin list`

### Risk
Read-only.

## read

Read raw Markdown content of a built-in Skill (top-level compatibility alias of `builtin read`).

### Use this when
- Existing scripts call `aiwc skill read <name>`.
- Loading built-in Skill instructions quickly.

### Avoid when
- You need a non-builtin catalog Skill's content; use its `display_path` from `aiwc skill list`.

### Examples
- `aiwc skill read assetiweave-memory`

### Output notes
- Prints raw Markdown unchanged; unknown names fail with `SKILL_NOT_FOUND`.

### Related skills
- `aiwc skill builtin read assetiweave-memory`

### Risk
Read-only.

## mount

Mount one or more Skills onto one or more target profiles.

### Use this when
- Overlaying several Skills onto one or more profiles in a single batch call.
- Previewing the exact mount plan before creating any symlink (`--dry-run`).

### Avoid when
- The candidate set contains same-name Skills: the whole batch is rejected fail-fast with
  structured conflicts and zero symlink changes.
- You need to unmount existing Skills (use `aiwc skill unmount`).
- You want to overlay a whole group or switch an exclusive scene (use
  `aiwc skill group mount` / `aiwc skill group switch`).

### Examples
- `aiwc skill mount alpha-skill --profile codex --dry-run`
- `aiwc skill mount alpha-skill beta-skill --profile codex --profile cursor`
- `aiwc skill mount alpha:alpha-skill --profile codex --format json`

### Output notes
- JSON emits `action` (`mount`), `dry_run`, `enabled`, `requested_count`, `updated_count`,
  `error_count`, `results[]` per profile (`profile_id`, `profile_name`, counts, `items[]`,
  `errors[]`) and top-level `errors[]`.
- Every `--profile` is paired with every resolved Skill; `--dry-run` previews without
  creating symlinks. Table mode prints a Profile / Skill / State / Mount / Target Path table.

### Related skills
- `aiwc skill unmount`
- `aiwc skill mounts`

### Risk
State-mutating when executed: writes `asset_mounts` intents and creates one-level symlinks
in target profile directories. With `--dry-run` nothing is written. Same-name conflicts
abort atomically before any change.

## unmount

Unmount one or more Skills from target profiles, or clear all managed mounts on a profile.

### Use this when
- Removing specific Skill mounts from one or more profiles.
- Clearing every managed mount intent on a profile with `--all --profile ... --yes`.

### Avoid when
- You want to delete the Skill asset itself (use `aiwc skill delete`).
- You have no `--yes` and expect `--all` to run; `--all` requires `--yes` unless `--dry-run`.

### Examples
- `aiwc skill unmount alpha-skill --profile codex`
- `aiwc skill unmount alpha-skill beta-skill --profile codex --dry-run`
- `aiwc skill unmount --all --profile codex --dry-run`
- `aiwc skill unmount --all --profile codex --yes`

### Output notes
- `--all` is mutually exclusive with explicit `SKILL_REF` positionals and without `--yes`
  (and without `--dry-run`) fails validation non-zero, hinting the safe retry.
- JSON shares the mount view shape: `action` (`unmount` | `unmount_all`), `dry_run`,
  `enabled`, counts, `results[]` and `errors[]`. Table prints a plan/result table.

### Related skills
- `aiwc skill mount`
- `aiwc skill mounts`

### Risk
State-mutating: removes symlinks and disables/removes mount intents. `--dry-run` previews
with zero changes; `--all` additionally requires `--yes`.

## mounts

Inspect physical Skill mount status across target profiles.

### Use this when
- Auditing which managed symlinks are `mounted`, `not_mounted`, `conflict` or `broken`.
- Filtering by `--profile`, `--skill` or `--group`, or showing only issues with
  `--issues-only`.
- Force-refreshing the stored physical observation snapshot with `--refresh`.

### Avoid when
- You want the logical mount plan for a change (use `aiwc skill mount --dry-run` or
  `aiwc skill group switch`).
- You only need catalog metadata (use `aiwc skill list`).

### Examples
- `aiwc skill mounts`
- `aiwc skill mounts --profile codex --issues-only`
- `aiwc skill mounts --group "Writing Kit" --refresh`
- `aiwc skill mounts --skill alpha-skill --format json`

### Output notes
- JSON `data` is an array of status rows: `asset_id`, `skill_name`, `source_id`,
  `source_name`, `profile_id`, `profile_name`, `state` (`mounted` | `not_mounted` |
  `conflict` | `broken`), `target_dir`, `target_path`, `display_target_dir`,
  `display_target_path`, `linked_source`, `display_linked_source`.
- Table mode prints Profile / Skill / State / Target Path / Linked Source plus a total
  and issue-count line.

### Related skills
- `aiwc skill list`
- `aiwc skill mount`

### Risk
Read-only by default. `--refresh` rescans physical mount observations and persists the
snapshot, so the `skill mounts` leaf is classified as state-mutating in the `--help-all`
risk profile even though plain inspection writes nothing.

## import

Import a local Skill directory into the backup library.

### Use this when
- Copying a local directory containing `SKILL.md` into the Skill Library for cross-agent use.
- Previewing what would be imported with `--dry-run`.

### Avoid when
- The Skill is already indexed from a registered source (use `aiwc skill backup <SKILL_REF>`).
- You want to download from GitHub (use `aiwc skill acquire --url ...`).

### Examples
- `aiwc skill import --from /path/to/my-skill --dry-run`
- `aiwc skill import --from /path/to/my-skill --name my-skill`

### Output notes
- Legacy compatibility contract preserved: output shape follows the existing import payload
  rather than the new receipt view models.

### Related skills
- `aiwc skill backup`
- `aiwc skill acquire`

### Risk
Mutating without `--dry-run`: copies files into the Skill Library and records the Skill.
`--dry-run` previews without copying.

## backup

Back one or more indexed Skills into the local Skill Library.

### Use this when
- Making indexed local Skills mountable across agents by backing them up into the library.
- Batch-backing several Skills resolved by friendly references in one command.

### Avoid when
- The Skill is only a local directory not yet indexed (use `aiwc skill import`).
- You expect a preview-only mode: `backup` has no `--dry-run` and performs the backup.

### Examples
- `aiwc skill backup alpha-skill`
- `aiwc skill backup alpha-skill beta-skill --format json`

### Output notes
- JSON emits `requested_count`, `backed_up_count` and `items[]` (`requested_ref`,
  `asset_id`, `name`, `source_id`, `source_name`, `display_path`, `backup_state`,
  `display_backup_path`). Table prints a Name / ID / Source / Path / Backup State table
  and Requested / Backed up totals.
- Ambiguous or unknown references fail fast with the resolver's error code.

### Related skills
- `aiwc skill mounts`
- `aiwc skill import`

### Risk
State-mutating: writes backup artifacts into the Skill Library. No `--dry-run` or `--yes`
flag exists on this command.

## delete

Delete a Skill from the library with explicit confirmation gates.

### Use this when
- Removing an unused Skill after confirming what will be deleted.
- Previewing deletion with `--dry-run`.
- Deleting a Skill that still has enabled mounts only when intentionally passing
  `--unmount` together with `--yes`.

### Avoid when
- You have not passed `--yes`: a bare call (without `--dry-run`) fails validation non-zero.
- Enabled mounts exist and you did not pass `--unmount`: the command refuses rather than
  silently removing mounts.

### Examples
- `aiwc skill delete alpha-skill --dry-run`
- `aiwc skill delete alpha-skill --dry-run --unmount`
- `aiwc skill delete alpha-skill --yes --unmount`

### Output notes
- JSON emits `dry_run`, `deleted`, `asset_id`, `asset_name`, `source_id`, `source_name`,
  `display_path`, `unmount` and `enabled_mounts[]`. Table prints a delete plan/result plus
  enabled mount details and a next-step hint for dry-run.
- Without `--yes` and without `--dry-run` fails with `INVALID_PARAMETER` and a hint to add
  `--yes` or `--dry-run`.

### Related skills
- `aiwc skill list`
- `aiwc skill mounts`

### Risk
High: `--yes` permanently deletes the Skill record/library entry (and unmounts first when
`--unmount` is set). `--dry-run` is read-only and never deletes data, though mounted Skills
still require `--unmount` even in `--dry-run` mode.

## group

Compose and maintain Asset Groups over Skill assets.

### Use this when
- Curating reusable Skill sets for a workflow, combining manual members and dynamic rules.
- Previewing mount coverage per profile before batch mounting a group.

### Avoid when
- You only need a one-off mount of individual Skills (use `aiwc skill mount`).

### Examples
- `aiwc skill group list`
- `aiwc skill group show "Writing Kit"`
- `aiwc skill group --help-all`

### Output notes
- Group write operations mutate SQLite and bump the `asset_sources` state revision so the
  desktop resident host hot-refreshes. Group detail views include `name_conflicts[]` when
  members share a link name.

### Related skills
- `aiwc skill mount`
- `aiwc skill group switch`

### Risk
Read-only for `list`, `show` and `member list`; `create`, `update`, `delete`, `mount`,
`unmount`, `switch` and `member add/remove/set` mutate persisted state.

## group list

List asset groups with member composition and optional mount coverage for one profile.

### Use this when
- Seeing every group's enabled state, manual/rule member counts and description.
- Checking a group's mounted coverage on a specific target profile with `--profile`.

### Avoid when
- You need the resolved member list and name conflicts of one group (use `aiwc skill group show`).

### Examples
- `aiwc skill group list`
- `aiwc skill group list --profile codex`
- `aiwc skill group list --format json`

### Output notes
- JSON `data` is an array of rows: `id`, `name`, `description`, `color`, `enabled`,
  `manual_member_count`, `rule_member_count`, `member_count` and optional
  `mount_coverage` (`profile_id`, `profile_name`, counts and mounted/unmounted asset IDs).
- Table adds a Coverage column only when `--profile` is supplied.

### Related skills
- `aiwc skill group show`

### Risk
Read-only.

## group show

Show one asset group's rules, resolved members, origins and name conflicts.

### Use this when
- Verifying which Skills belong to a group and whether each is `manual`, `rule` or
  `manual_and_rule`.
- Detecting same-name conflicts inside a group before attempting to mount it.

### Avoid when
- You need a compact list of all groups (use `aiwc skill group list`).

### Examples
- `aiwc skill group show "Writing Kit"`
- `aiwc skill group show <GROUP_ID> --format json`

### Output notes
- JSON emits `id`, `name`, `description`, `color`, `enabled`, `rules` (`source_ids`,
  `relative_path_globs`, `name_contains`), `manual_asset_ids`, `member_count`,
  `manual_member_count`, `rule_member_count`, `members[]` (`asset_id`, `name`, `origin`,
  `source_id`, `source_name`, `description`, `display_path`) and `name_conflicts[]`.
- Table prints the group summary, rules, member table and a name-conflict table.

### Related skills
- `aiwc skill group member list`

### Risk
Read-only.

## group create

Create an asset group with dynamic rules and optional initial manual members.

### Use this when
- Creating a group in one command with rules (`--source`, `--glob`, `--name-contains`) and
  initial manual members (`--member ...` or `--members-stdin`).
- Setting color or creating the group disabled (`--disabled`).

### Avoid when
- A group with that name already exists; rename or update the existing group instead.
- You want to add members later with a declarative sync (use `aiwc skill group member set`).

### Examples
- `aiwc skill group create --name "Writing Kit" --description "Drafting helpers"`
- `aiwc skill group create --name "Writing Kit" --source "Alpha Source" --glob "docs/**" --member alpha-skill`
- `aiwc skill group create --name "Writing Kit" --members-stdin`

### Output notes
- `--members-stdin` accepts a JSON string array or one Skill reference per line and merges
  with `--member`, deduplicated in stable order.
- JSON emits `operation: "create"`, `group` (detail view) and `name_conflicts[]`.
  Table prints "Created skill group: <name>" plus the group detail body.

### Related skills
- `aiwc skill group update`
- `aiwc skill group member add`

### Risk
State-mutating: creates the group and manual member links in SQLite and bumps the
`asset_sources` state revision. No `--dry-run`; name conflicts are reported in the receipt
without blocking group creation, but the group cannot mount until conflicts are resolved.

## group update

Update an asset group's name, description, color, enabled state or dynamic rules.

### Use this when
- Changing a group's metadata or enabled state without deleting and recreating it.
- Replacing dynamic rules (`--source`, `--glob`, `--name-contains`) or clearing them with
  `--clear-rules`.

### Avoid when
- You combine `--clear-rules` with rule flags; that combination fails validation.
- You only want to change manual members (use `aiwc skill group member add/remove/set`).

### Examples
- `aiwc skill group update "Writing Kit" --description "Updated helpers"`
- `aiwc skill group update "Writing Kit" --source "Alpha Source" --glob "skills/**"`
- `aiwc skill group update "Writing Kit" --clear-rules --disabled`

### Output notes
- JSON emits `operation: "update"`, `group` and `name_conflicts[]`; Table prints
  "Updated skill group: <name>" and the detail body.
- `--enabled` and `--disabled` are mutually exclusive; omitting both preserves the current
  enabled state.

### Related skills
- `aiwc skill group show`
- `aiwc skill group create`

### Risk
State-mutating: rewrites group metadata/rules in SQLite and bumps the `asset_sources`
state revision. No `--dry-run`.

## group delete

Preview or permanently delete an asset group.

### Use this when
- Removing an obsolete group without touching its Skills.
- Reviewing the deletion preview with `--dry-run` before confirming.

### Avoid when
- You omit both `--yes` and `--dry-run`: the bare command fails validation non-zero to
  prevent accidental deletion.
- You expect `--dry-run --yes` to delete: `--dry-run` always wins and only previews.

### Examples
- `aiwc skill group delete "Writing Kit" --dry-run`
- `aiwc skill group delete "Writing Kit" --yes`
- `aiwc skill group delete "Writing Kit" --dry-run --format json`

### Output notes
- `--dry-run` returns a read-only preview (`dry_run: true`, `deleted: false`) and exits 0,
  with or without `--yes`.
- Without `--yes` and without `--dry-run` fails with `INVALID_PARAMETER` and a hint to add
  `--yes` or `--dry-run`, with zero side effects.
- `--yes` (without `--dry-run`) deletes and emits `dry_run: false`, `deleted: true`.
- JSON includes `group` (detail view); Table prints a preview or "Deleted skill group".

### Related skills
- `aiwc skill group list`

### Risk
High: `--yes` permanently deletes the group and its member links. `--dry-run` or the
rejected bare command leaves the database untouched.

## group mount

Overlay-mount the union of one or more groups onto one or more target profiles.

### Use this when
- Applying several complementary groups together onto a profile in one batch.
- Previewing the union plan without creating symlinks (`--dry-run`).

### Avoid when
- Any candidate across the union shares a link name: the whole batch is rejected fail-fast
  atomically, leaving existing symlinks untouched.
- You want a mutually exclusive scene switch (use `aiwc skill group switch`).

### Examples
- `aiwc skill group mount "Writing Kit" --profile codex --dry-run`
- `aiwc skill group mount "Writing Kit" "Review Kit" --profile codex --profile cursor`
- `aiwc skill group mount "Writing Kit" --profile codex --format json`

### Output notes
- JSON emits `action: "group_mount"`, `dry_run`, `enabled`, `group_ids`, `groups[]`
  (`group_id`, `group_name`, `member_count`), counts, `results[]` and `errors[]`.
- Table prints a per-profile plan/result table and totals.

### Related skills
- `aiwc skill group unmount`
- `aiwc skill group switch`

### Risk
State-mutating when executed: writes mount intents and creates symlinks. `--dry-run`
previews with zero changes. Same-name conflicts abort atomically.

## group unmount

Unmount the union of one or more groups from one or more target profiles.

### Use this when
- Removing group-managed mounts from profiles while keeping the groups themselves.
- Previewing the unmount plan with `--dry-run`.

### Avoid when
- You omit `--yes` and `--dry-run`: the command refuses with a validation error.
- You want to delete the group definition (use `aiwc skill group delete`).

### Examples
- `aiwc skill group unmount "Writing Kit" --profile codex --yes`
- `aiwc skill group unmount "Writing Kit" --profile codex --dry-run`
- `aiwc skill group unmount "Writing Kit" "Review Kit" --profile codex --format json`

### Output notes
- Without `--yes` (and without `--dry-run`) fails with `INVALID_PARAMETER` and a hint.
- JSON emits `action: "group_unmount"`, `dry_run`, `enabled`, `group_ids`, `groups[]`,
  counts, `results[]` and `errors[]`.

### Related skills
- `aiwc skill group mount`
- `aiwc skill mounts`

### Risk
State-mutating: removes symlinks and disables mount intents for group members. `--dry-run`
previews safely; executing requires `--yes`.

## group switch

Switch a target profile's scene to the union of one or more groups using exclusive-mount
semantics.

### Use this when
- One-shot changing a profile's active Skill scene: keep the intersection, mount new
  members, unmount managed Skills outside the selected groups.
- Re-reviewing the plan safely by omitting `--yes` or passing `--dry-run`.

### Avoid when
- Any selected candidate shares a link name: the switch is rejected fail-fast.
- You only want additive mounting without removing other managed mounts (use
  `aiwc skill group mount`).

### Examples
- `aiwc skill group switch "Writing Kit" --profile codex`
- `aiwc skill group switch "Writing Kit" "Review Kit" --profile codex --dry-run`
- `aiwc skill group switch "Writing Kit" --profile codex --yes --format json`

### Output notes
- Without `--yes` or with `--dry-run`, returns a read-only plan (`dry_run: true`,
  `applied: false`) and exits 0 with zero side effects.
- `--yes` executes the convergence (`dry_run: false`, `applied: true`) and reports
  post-apply `statuses[]`.
- JSON emits `action: "group_switch"`, `profile_id`, `profile_name`, `group_ids`, `groups[]`,
  `selected_skill_ids`, `keep[]`, `mount[]`, `unmount[]`, `skipped[]`, counts, `statuses[]`
  and `errors[]`. Table prints a plan/result table and totals.

### Related skills
- `aiwc skill group mount`
- `aiwc skill mounts`

### Risk
State-mutating when applied with `--yes`: creates and removes symlinks and updates intents.
Plan mode (no `--yes` or `--dry-run`) is strictly read-only.

## group member

Curate the manual membership of an asset group.

### Use this when
- Adding, removing or declaratively replacing manual group members in batches.
- Keeping dynamic rules and manually selected members separate.

### Avoid when
- You want to edit group metadata or rules (use `aiwc skill group update`).

### Examples
- `aiwc skill group member list "Writing Kit"`
- `aiwc skill group member set "Writing Kit" alpha-skill beta-skill`
- `aiwc skill group member --help-all`

### Output notes
- All member write receipts return structured counts and `name_conflicts[]`; group member
  changes bump the `asset_sources` state revision for desktop hot refresh.

### Related skills
- `aiwc skill group show`

### Risk
`member list` is read-only; `member add`, `member remove` and `member set` mutate manual
membership in SQLite.

## group member list

List the resolved members of a skill group.

### Use this when
- Inspecting manual and rule-resolved members with their origins and sources.
- Scripting membership checks without parsing the full group detail UI text.

### Avoid when
- You want group-level metadata and rules only (use `aiwc skill group show`).

### Examples
- `aiwc skill group member list "Writing Kit"`
- `aiwc skill group member list <GROUP_ID> --format json`

### Output notes
- Same detail payload as `skill group show`: JSON emits the group object including
  `members[]` and `name_conflicts[]`; Table prints the group summary and tables.

### Related skills
- `aiwc skill group show`

### Risk
Read-only.

## group member add

Add one or more manual members to a skill group idempotently.

### Use this when
- Extending a group without removing existing manual members.
- Feeding a long list of Skill references via `--members-stdin` (JSON array or one per line).

### Avoid when
- You want to replace the entire manual member set (use `aiwc skill group member set`).
- The resulting reference set is empty; empty input fails validation unless `set --clear`.

### Examples
- `aiwc skill group member add "Writing Kit" alpha-skill beta-skill`
- `aiwc skill group member add "Writing Kit" --members-stdin`
- `aiwc skill group member add "Writing Kit" "Alpha Source:alpha-skill" --format json`

### Output notes
- JSON emits `group_id`, `added[]`, `already_present[]`, `name_conflicts[]`; each ref
  summary carries `asset_id`, `name`, `source_id`, `source_name`.
- Table prints added / already-present counts and reference summaries plus name conflicts.
- Duplicate and existing references are idempotent and reported under `already_present`.

### Related skills
- `aiwc skill group member set`
- `aiwc skill group show`

### Risk
State-mutating: updates manual membership in SQLite and bumps the `asset_sources` state
revision. Same-name conflicts are reported in the receipt and do not block membership.

## group member remove

Remove one or more manual members from a skill group.

### Use this when
- Pruning curated manual members while leaving dynamic rules intact.
- Passing a batch of references via positionals or `--members-stdin`.

### Avoid when
- You want to declare the complete final member set (use `aiwc skill group member set`).

### Examples
- `aiwc skill group member remove "Writing Kit" alpha-skill`
- `aiwc skill group member remove "Writing Kit" --members-stdin`
- `aiwc skill group member remove "Writing Kit" alpha-skill --format json`

### Output notes
- JSON emits `group_id`, `removed[]`, `not_present[]`, `name_conflicts[]`. References not
  currently manual are reported under `not_present` rather than failing.
- Empty reference input fails validation non-zero.

### Related skills
- `aiwc skill group member add`
- `aiwc skill group member set`

### Risk
State-mutating: removes manual member rows in SQLite and bumps the `asset_sources` state
revision.

## group member set

Declaratively replace all manual members of a skill group.

### Use this when
- Syncing a curated final manual member list in one idempotent command.
- Clearing all manual members explicitly with `--clear`.

### Avoid when
- You have no target references and did not pass `--clear`: validation fails.
- You only want to append without removing existing manual members (use
  `aiwc skill group member add`).

### Examples
- `aiwc skill group member set "Writing Kit" alpha-skill beta-skill`
- `aiwc skill group member set "Writing Kit" --members-stdin`
- `aiwc skill group member set "Writing Kit" --clear`

### Output notes
- JSON emits `group_id`, `added[]`, `removed[]`, `unchanged[]`, `name_conflicts[]`.
- Table prints the counts and reference summaries plus name conflicts.
- An empty resolved target set requires `--clear`; otherwise the command fails validation.

### Related skills
- `aiwc skill group member add`
- `aiwc skill group show`

### Risk
State-mutating: replaces manual membership in SQLite and bumps the `asset_sources` state
revision. Dynamic rules and rule-derived members are not modified.

## search

Search internet providers for Skill candidates.

### Use this when
- Discovering Skill repositories/candidates on a provider before acquiring them.
- Adjusting result count (`--limit`) or choosing a provider (`--provider`).

### Avoid when
- You already have a GitHub URL and want to download/import it (use `aiwc skill acquire`).
- You want local catalog results (use `aiwc skill list --query ...`).

### Examples
- `aiwc skill search --query "git workflow"`
- `aiwc skill search --query "rust cli" --provider github --limit 5`
- `aiwc skill search --query "docs" --format json`

### Output notes
- Legacy compatibility contract preserved: output shape follows the existing search payload
  rather than the new receipt view models.

### Related skills
- `aiwc skill acquire`

### Risk
Read-only against local state: performs an external provider query and writes nothing locally.

## acquire

Download and import a Skill candidate from a URL.

### Use this when
- Importing a Skill from a GitHub repository, tree or blob URL after reviewing it.
- Previewing the fetch/import plan with `--dry-run` before downloading.

### Avoid when
- You have not passed `--yes`: the destructive download/import step requires explicit
  confirmation (use `--dry-run` to preview safely).
- The Skill is already on local disk (use `aiwc skill import`).

### Examples
- `aiwc skill acquire --url https://github.com/org/repo --dry-run`
- `aiwc skill acquire --url https://github.com/org/repo/tree/main/skills/demo --yes`
- `aiwc skill acquire --url https://github.com/org/repo --branch main --path skills/demo --name demo --yes --format json`

### Output notes
- Legacy compatibility contract preserved: JSON/Table follow the existing acquire payload
  rather than the new view models.
- `--dry-run` previews resolution without cloning/importing; `--yes` confirms download and
  import.

### Related skills
- `aiwc skill search`
- `aiwc skill remote list`

### Risk
State-mutating with `--yes`: downloads repository content, imports the Skill into the local
library and updates remote-source records. `--dry-run` is read-only.

## remote

Inspect acquired Skill remote sources.

### Use this when
- Auditing where acquired Skills came from and checking remote-source updates.
- Scripting source tracking without accessing the desktop UI.

### Avoid when
- You want local catalog list (use `aiwc skill list`) or fresh search results (use
  `aiwc skill search`).

### Examples
- `aiwc skill remote list`
- `aiwc skill remote check`
- `aiwc skill remote --help-all`

### Output notes
- Legacy compatibility contract preserved: remote subcommands keep their existing payload
  shapes.

### Related skills
- `aiwc skill acquire`

### Risk
`remote list` is read-only; `remote check` inspects acquired remote sources and may consult
upstream metadata, so review its reported results before acting.

## remote list

List acquired Skill remote sources.

### Use this when
- Seeing which remote Skill sources were previously acquired and their tracking metadata.

### Avoid when
- You want to check for updates (use `aiwc skill remote check`).

### Examples
- `aiwc skill remote list`
- `aiwc skill remote list --format json`

### Output notes
- Legacy compatibility contract preserved: existing payload shape is unchanged.

### Related skills
- `aiwc skill acquire`
- `aiwc skill remote check`

### Risk
Read-only.

## remote check

Check acquired Skill remote sources for updates.

### Use this when
- Determining whether an acquired remote Skill has upstream changes.
- Auditing previously acquired sources before refreshing or re-importing.

### Avoid when
- You only need the local list of tracked sources (use `aiwc skill remote list`).

### Examples
- `aiwc skill remote check`
- `aiwc skill remote check --format json`

### Output notes
- Legacy compatibility contract preserved: existing payload shape is unchanged.

### Related skills
- `aiwc skill remote list`
- `aiwc skill acquire`

### Risk
Read-only against local catalog state: queries upstream metadata and reports differences.

## reconcile

Reconcile manifest projections and physical symlinks for one or all enabled target profiles.

### Use this when
- Repairing drift such as a missing `inherits` entry in a target manifest (`~/.gemini/config/skills.json`) or missing physical symlinks.
- Previewing pending projection or symlink changes with `--dry-run --format json`.

### Avoid when
- You want a strictly read-only cross-domain diagnosis including git sources and loose `app_import` copies (use `aiwc skill doctor`).

### Examples
- `aiwc skill reconcile --dry-run --format json`
- `aiwc skill reconcile --target antigravity`
- `aiwc skill reconcile --format json`

### Output notes
- Dual-mode output: `--format json` emits `{"ok":true,"data":{"dry_run":...,"target_count":...,"changed_count":...,"applied_count":...,"removed_count":...,"results":[...]}}`.
- Table mode prints per-target strategy, change flag, applied count, removed count, and skipped conflicts.

### Related skills
- `aiwc skill doctor`
- `aiwc skill mounts --issues-only`
- `aiwc profile list`

### Risk
Writes target manifest projection files, target entry `inherits` links, or symlinks, and updates `last_reconciled_*` on targets. `--dry-run` performs zero disk or database writes.

## doctor

Run a strictly read-only health diagnosis across Skill sources, manifests, and mounts.

### Use this when
- Checking for missing `inherits` manifest links, residual legacy symlinks, broken or conflicted mounts, `missing_local` Git sources, polluted library paths, or unmanaged `app_import` loose Skills.
- Integrating health checks into scripts or pre-flight automation with `--format json`.

### Avoid when
- You want to apply repairs immediately (run `aiwc skill reconcile` or `aiwc skill rehydrate` after reviewing doctor issues).

### Examples
- `aiwc skill doctor`
- `aiwc skill doctor --format json`

### Output notes
- Dual-mode output: `--format json` emits `{"ok":true,"data":{"healthy":...,"issueCount":...,"errorCount":...,"warningCount":...,"checkedTargets":...,"checkedSources":...,"checkedSkills":...,"issues":[...]}}`.
- Each issue includes `category`, `severity`, `message`, `remediation`, and optional `targetId` / `sourceId` / `skillId` / `path`.

### Related skills
- `aiwc skill reconcile`
- `aiwc skill rehydrate`

### Risk
Strictly read-only: performs zero filesystem modifications and zero SQLite writes.

## rehydrate

Rehydrate missing local `git_repo` checkouts and loose `skill_upstreams` downloads, rescan with zero ID drift, and reconcile targets.

### Use this when
- Restoring an entire workspace on a new machine or after a local repository checkout was removed (`missing_local`).
- Recovering pinned commits using `--lock-sha` (or `--mode commit_sha`) or previewing recovery steps with `--dry-run`.

### Avoid when
- The local repositories are already present and you only need to repair target links (use `aiwc skill reconcile`).

### Examples
- `aiwc skill rehydrate --dry-run --format json`
- `aiwc skill rehydrate --source my-git-skills --lock-sha --format json`
- `aiwc skill rehydrate --format json`

### Output notes
- Dual-mode output: `--format json` emits `{"ok":true,"data":{"dryRun":...,"mode":...,"sources":[...],"upstreams":[...],"rescannedSkillCount":...,"reconcileResults":[...]}}`.
- Pass `--no-reconcile` to skip automatic target reconciliation after cloning and rescanning.

### Related skills
- `aiwc skill doctor`
- `aiwc skill reconcile`
- `aiwc source list`

### Risk
Clones remote repositories to local checkout paths, updates source git metadata in SQLite, rescans skills, and reconciles enabled targets unless `--no-reconcile` or `--dry-run` is passed.
