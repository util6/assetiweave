# provider

Manage ACP provider runtimes, the independent ACP marketplace, and provider instance health.

`aiwc provider` is a self-contained domain tree. It talks to the provider control plane
(`control_plane.sqlite`) in-process through `ProviderService`; it never goes through
`aiwc conversation adapter`, which owns dialogue-parsing adapters and shares no state here.

### Use this when
- Checking which ACP runtimes are installed on this host and whether each default provider instance is healthy.
- Browsing or searching the independent ACP marketplace before installing a long-tail agent.
- Installing, upgrading or removing an app-managed ACP runtime from the terminal.
- Enabling or disabling one provider instance without opening the desktop app.
- Running an active handshake against a provider and inspecting its model catalog.

### Avoid when
- Managing conversation-parsing adapters (use `aiwc conversation adapter` instead).
- Editing provider credentials or isolated directories by hand; those belong to the desktop workspace.
- Removing an external runtime the app did not install: `uninstall` refuses with `RUNTIME_MANUAL_ONLY`.

### Examples
- `aiwc provider list`
- `aiwc provider list --kind acp --enabled`
- `aiwc provider inspect claude`
- `aiwc provider market list --query code`
- `aiwc provider install mock-acp --dry-run`
- `aiwc provider install mock-acp --yes`
- `aiwc provider check claude --deep`
- `aiwc provider models claude --refresh`

### Output notes
- Every subcommand implements the dual-mode contract: human mode prints a compact table or
  status summary plus one next-step hint; `--format json` prints the standard
  `{"ok":true,"data":...}` envelope with stable camelCase fields and no decoration.
- Errors use the shared envelope with a stable `error.code` and a copy-pasteable hint; they exit 1.
- `list`, `inspect`, `market list`, `market inspect` and `models` are read-only.
- `install`, `upgrade`, `uninstall` and `market refresh` are preview-by-default: without `--yes`
  they resolve the plan, print its preview token and write nothing.

### Related skills
- `aiwc skill builtin read assetiweave-conversation-organizer`

### Risk
Read-only for `list`, `inspect`, `market list`, `market inspect` and `models`. `check` may spawn a
short-lived provider handshake. `install`, `upgrade`, `uninstall` and `market refresh` write
`control_plane.sqlite` and the managed runtimes directory, and only run with `--yes`.

## list

List installed runtimes with the health status of each driver's default instance.

### Use this when
- Getting the one-screen truth of what is installed and whether it is usable.
- Filtering to long-tail ACP runtimes (`--kind acp`) or to rows that are actually enabled (`--enabled`).

### Avoid when
- You need capability flags, account identity or the model catalog of one provider (use `aiwc provider inspect <id>`).
- You are looking for something not installed yet (use `aiwc provider market list`).

### Examples
- `aiwc provider list`
- `aiwc provider list --kind builtin`
- `aiwc provider list --enabled --format json`

### Output notes
- JSON emits `providers[]` with `id`, `driver`, `kind` (`builtin` | `acp`), `displayName`,
  `version`, `enabled`, `status` (`ready` | `warning` | `error` | `disabled` | `installed` | `uninstalled`)
  and a `runtime` object (`source`, `form`, `version`, `path`) or `null` when no runtime is installed.
- Rows come from the control-plane ledger: one row per installed runtime, plus rows for
  seeded provider instances whose runtime is still missing (`status: "error"`).

### Related skills
- `aiwc provider --help-all`

### Risk
Read-only: reads the runtime ledger and the cached status table, never probes or writes.

## inspect

Inspect one provider instance or installed runtime.

### Use this when
- Reading the resolved binary path, install form, auth state and capability flags of one provider.
- Seeing the model catalog already known for that provider without paying for a re-probe.

### Avoid when
- The provider is not listed at all (run `aiwc provider list` first).
- You need a fresh handshake (use `aiwc provider check <id> --deep`).

### Examples
- `aiwc provider inspect claude`
- `aiwc provider inspect mock-acp --format json`

### Output notes
- JSON emits `id`, `driver`, `kind`, `displayName`, `enabled`, `status`, `authStatus`,
  `installed`, `version`, `accountIdentifier`, `runtime`, `capabilities` (only the enabled
  capability names) and `models[]` (`slug`, `name`, `isDefault`, `contextWindow`).

### Related skills
- `aiwc provider --help-all`

### Risk
Read-only: hydration never spawns a provider process.

## market

Browse the independent ACP marketplace.

### Use this when
- Discovering ACP agents the app can manage on this host.
- Checking whether an entry is already installed, and whether an upgrade is published.

### Avoid when
- You already know the entry id and only want to install it (use `aiwc provider install <id>`).
- You need the desktop workspace's richer market view (open the app).

### Examples
- `aiwc provider market list`
- `aiwc provider market list --distribution binary --offline`
- `aiwc provider market inspect mock-acp`
- `aiwc provider market refresh --yes`

### Output notes
- `list` JSON emits `source` (`remote` | `revalidated` | `cached_offline` | `builtin_fallback`),
  `offline`, `fetchedAt`, `count`, `notice` and `entries[]` with `id`, `name`, `version`,
  `description`, `installed`, `managed`, `localVersion`, `update` and `distributions[]`.
- `--offline` serves the last cached snapshot only and fails with `MARKET_CACHE_MISSING` when
  the cache was never populated; it never touches the network.
- First-class drivers (Codex / Claude / Antigravity) are filtered out of the market: they are
  managed by `provider list` and `provider check` instead.

### Related skills
- `aiwc provider --help-all`

### Risk
Low: the catalog is read-only. A live read performs one conditional registry request and may
revalidate the on-disk cache.

## market list

List or filter ACP marketplace entries from the registry snapshot or local cache.

### Use this when
- Discovering installable long-tail ACP agents and seeing which forms (`binary`, `npx`, `uvx`) fit this host.
- Checking offline cached entries with `--offline` in air-gapped or sandboxed runs.

### Avoid when
- You already know the exact entry ID and want all distribution URLs/packages (use `aiwc provider market inspect <id>`).

### Examples
- `aiwc provider market list`
- `aiwc provider market list --query code --distribution binary`
- `aiwc provider market list --offline --format json`

### Output notes
- JSON emits `source` (`remote` | `revalidated` | `cached_offline` | `builtin_fallback`),
  `offline`, `fetchedAt`, `count`, `notice` and `entries[]`.

### Related skills
- `aiwc provider --help-all`

### Risk
Read-only catalog query. Live reads only refresh the HTTP ETag cache when needed; `--offline` never uses the network.

## market inspect

Inspect one ACP marketplace entry and every declared distribution form.

### Use this when
- Checking which artifact URL, package spec, host platforms, or update status an ACP market entry publishes before installing.

### Avoid when
- Searching across all entries by keyword (use `aiwc provider market list --query <TEXT>`).

### Examples
- `aiwc provider market inspect mock-acp`
- `aiwc provider market inspect mock-acp --format json`

### Output notes
- JSON emits `entry` with `id`, `name`, `version`, `description`, `installed`, `managed`,
  `localVersion`, `update` and `distributions[]` (`kind`, `available`, `package`, `archive`, `platforms`).

### Related skills
- `aiwc provider --help-all`

### Risk
Read-only: inspects one synthesized marketplace entry without downloading artifacts or mutating `control_plane.sqlite`.

## market refresh

Re-fetch the ACP registry snapshot and rewrite the on-disk cache.

### Use this when
- The catalog looks stale and you want to pull newly published ACP agents now.
- A previous degraded read (`cached_offline` / `builtin_fallback`) needs a retry.

### Avoid when
- You only need the current view (use `aiwc provider market list`, which already revalidates with an ETag).

### Examples
- `aiwc provider market refresh --yes`
- `aiwc provider market refresh --yes --format json`

### Output notes
- Requires `--yes`; without it the command fails with `CONFIRMATION_REQUIRED` and writes nothing.
- JSON emits `refreshedAt`, `source`, `offline`, `count` and `notice`.

### Related skills
- `aiwc provider --help-all`

### Risk
Low: writes only the registry cache under `$ASSETIWEAVE_HOME/cache/plugin-registry`; the runtime ledger is untouched.

## install

Preview, then install an ACP runtime from the marketplace.

### Use this when
- Adding a long-tail ACP agent to this host as an app-managed runtime.
- Pinning a specific distribution form (`--distribution binary | npx | uvx`) or version (`--version`).

### Avoid when
- The runtime is already installed at the target version (use `aiwc provider upgrade <id>`).
- The runtime is a first-class driver (Codex / Claude / Antigravity); those are discovered, not installed this way.

### Examples
- `aiwc provider install mock-acp --dry-run`
- `aiwc provider install mock-acp --distribution binary --yes`
- `aiwc provider install mock-acp --yes --preview-token <TOKEN>`

### Output notes
- Without `--yes` (or with `--dry-run`) nothing is downloaded and nothing is written: the command
  prints the resolved plan and its `previewToken`.
- `--yes` applies the plan; `--preview-token <TOKEN>` additionally requires the freshly resolved
  plan to still match, otherwise it fails with `PREVIEW_MISMATCH`.
- JSON emits `action` (`install`), `dryRun`, `applied`, `id`, `driver`, `version`, `distribution`,
  `source`, `previewToken` and, when applied, `runtime`.

### Related skills
- `aiwc provider --help-all`

### Risk
Medium: `--yes` downloads the declared artifact, verifies it, and writes both the managed
runtimes directory and `control_plane.sqlite`. The desktop app picks the change up through its
`providers` doorbell without a restart.

## upgrade

Preview, then upgrade an app-managed ACP runtime.

### Use this when
- The marketplace publishes a newer version of an installed runtime and you want to move to it.
- You want to switch an already-managed runtime between distribution forms.

### Avoid when
- The runtime is not app-managed: upgrading a manually maintained runtime fails with `RUNTIME_MANUAL_ONLY`.
- The runtime is not installed at all (use `aiwc provider install <id>`).

### Examples
- `aiwc provider upgrade mock-acp --dry-run`
- `aiwc provider upgrade mock-acp --yes`

### Output notes
- Shares the `install` surface and JSON shape; `action` is `upgrade`.
- The default distribution form follows the installed runtime's form unless `--distribution` overrides it.

### Related skills
- `aiwc provider --help-all`

### Risk
Medium: `--yes` replaces the managed version directory and rewrites the runtime ledger row.

## uninstall

Preview, then remove an app-managed ACP runtime.

### Use this when
- Reclaiming disk space after moving to a different ACP agent.
- Retiring a runtime you no longer want the app to manage.

### Avoid when
- Instances still use the runtime: the command refuses with `RUNTIME_IN_USE`; disable them first with `aiwc provider disable <id>`.
- The runtime was discovered on `PATH` or registered as a custom command: it refuses with `RUNTIME_MANUAL_ONLY` and never deletes external files.

### Examples
- `aiwc provider uninstall mock-acp`
- `aiwc provider uninstall mock-acp --yes`

### Output notes
- Preview lists the managed directory and the count of enabled instances still bound to the driver.
- JSON emits `action` (`uninstall`), `dryRun`, `applied`, `id`, `driver`, `managedDir`,
  `enabledInstances` and `previewToken`.

### Related skills
- `aiwc provider --help-all`

### Risk
High: `--yes` deletes the managed version directory and the ledger row. Provider instances and
credentials are never touched.

## enable

Enable one provider instance.

### Use this when
- Restoring a provider you disabled so it participates in runtime selection and health probes again.

### Avoid when
- The runtime is missing; enabling only flips the flag and the row stays `error` until a runtime exists.
- You want to uninstall the runtime (use `aiwc provider uninstall <id> --yes`).

### Examples
- `aiwc provider enable claude`
- `aiwc provider enable claude --format json`

### Output notes
- Writes the `enabled` flag in `control_plane.sqlite` and rehydrates the cached status row.
- JSON emits `id`, `driver`, `enabled` and `status` (the persisted result, never a local guess).

### Related skills
- `aiwc provider --help-all`

### Risk
Low: reversible declaration change; no files or credentials are touched.

## disable

Disable one provider instance.

### Use this when
- Pausing a provider without removing its runtime, credentials or history.
- Freeing a runtime for `provider uninstall`, which refuses while an enabled instance still uses it.

### Avoid when
- You want the runtime gone too (disable first, then `aiwc provider uninstall <id> --yes`).
- The instance is already disabled; the command is idempotent.

### Examples
- `aiwc provider disable claude`
- `aiwc provider disable claude --format json`

### Output notes
- JSON shape matches `enable`: `id`, `driver`, `enabled`, `status`.

### Related skills
- `aiwc provider --help-all`

### Risk
Low: reversible declaration change; runtime files are preserved.

## check

Actively handshake-probe provider health.

### Use this when
- Confirming that a provider can actually be reached before running AI work through it.
- Refreshing the health badge of every enabled instance at once (omit `<id>`).
- Running model re-discovery and usage reads alongside probing with `--deep`.

### Avoid when
- You only need the last cached status (use `aiwc provider list`).
- You have not installed any runtime; the probe reports `error` with `provider_unavailable` or `runtime_unavailable`.

### Examples
- `aiwc provider check`
- `aiwc provider check claude`
- `aiwc provider check claude --deep --format json`

### Output notes
- Default mode runs an active handshake probe (`probe_active`); `--deep` runs full model-catalog
  re-discovery and usage reads (`refresh_status`).
- The command always exits 0 because it is a report: JSON emits `checked`, `healthy`, `mode`
  (`active` | `deep`) and `items[]` with `id`, `driver`, `status`, `authStatus`, `installed`,
  `version`, `errorCode` and `message`. Automation should assert on `healthy` and the item statuses.
- Probe failures are reported per item instead of aborting the whole run, so one broken provider
  cannot hide the others.

### Related skills
- `aiwc provider --help-all`

### Risk
Low to Medium: may spawn a short-lived provider handshake and rewrites the cached status rows.

## models

List the model catalog of one provider instance.

### Use this when
- Picking a `defaultModel` value or checking which models a provider currently advertises.
- Confirming the effect of `provider check <id> --deep` without re-probing.

### Avoid when
- The catalog looks incomplete and you have not probed yet (add `--refresh`).
- You need capability flags or runtime paths (use `aiwc provider inspect <id>`).

### Examples
- `aiwc provider models claude`
- `aiwc provider models claude --refresh`
- `aiwc provider models claude --refresh --format json`

### Output notes
- Default serves the cached catalog merged with the offline manifest; `--refresh` performs an
  active probe first and writes the new catalog back.
- JSON emits `id`, `driver`, `source` (`cache` | `probe`), `count` and `models[]`
  (`slug`, `name`, `isDefault`, `contextWindow`).

### Related skills
- `aiwc provider --help-all`

### Risk
Low: `--refresh` rewrites the cached status row; nothing outside the control plane changes.
