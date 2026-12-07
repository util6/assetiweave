-- M003: self-heal the built-in default primary instance onto NativePrimary.
--
-- Before this release every boot seeded one default instance per first-class driver
-- with `ProviderInstanceConfig::new`, whose storage layout defaults to `t3_isolated`.
-- Those instances pointed the provider CLI at an empty isolation tree, so the real
-- `~/.codex` / `~/.claude` login state was invisible and every live probe failed.
--
-- The seed now creates `native_primary` instances. This migration repairs the rows an
-- earlier boot already wrote, but *only* the untouched built-in default: an instance
-- whose id is the driver id, still `t3_isolated`, and with no user customisation
-- (no isolated/shared home, no binary override, no launch args, no env overrides, no
-- custom default model, no driver config, no account identity). Anything the user
-- touched is left alone.
--
-- The stale error snapshot caused by probing that empty directory is dropped as well so
-- first paint after the upgrade does not show a cached "runtime_unavailable" banner.
-- Both statements read the *same* materialised row set: an earlier revision re-derived
-- a looser predicate for the DELETE and could clear the error snapshot of an instance
-- the UPDATE had deliberately skipped.

CREATE TEMP TABLE m003_default_primary AS
SELECT instance_id
FROM provider_instances
WHERE instance_id = driver_kind
  AND driver_kind IN ('claude', 'codex', 'antigravity')
  AND storage_layout = 't3_isolated'
  AND isolated_dir IS NULL
  AND shared_home_dir IS NULL
  AND binary_override_path IS NULL
  AND launch_args_json = '[]'
  AND env_overrides_json = '[]'
  AND default_model IS NULL
  AND (driver_config_json IS NULL OR driver_config_json IN ('null', '{}'))
  AND account_identifier IS NULL;

DELETE FROM provider_status_cache
WHERE error_code IS NOT NULL
  AND instance_id IN (SELECT instance_id FROM m003_default_primary);

UPDATE provider_instances
SET storage_layout = 'native_primary',
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE instance_id IN (SELECT instance_id FROM m003_default_primary);

DROP TABLE m003_default_primary;
