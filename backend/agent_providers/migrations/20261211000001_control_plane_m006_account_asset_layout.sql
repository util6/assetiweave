-- M006: account-asset storage-layout upgrade and extension columns.
--
-- Two things change on `provider_instances`:
--
--   1. `storage_layout` gains two values and loses one. The old two-value set
--      (`t3_isolated` | `native_primary`) cannot express "isolate only the credentials"
--      versus "share config, isolate data", which are the two managed layouts the
--      drivers actually implement. SQLite cannot `ALTER` a CHECK, so the table is
--      rebuilt.
--   2. Four account-asset columns are added: `role_notes`, `gateway_template_id`,
--      `import_source` and `region`.
--
-- ## Why the child tables are stashed and restored
--
-- `provider_status_cache`, `provider_quota_sources` and `provider_model_preferences`
-- all declare `REFERENCES provider_instances (instance_id) ON DELETE CASCADE`, and the
-- pool opens with `foreign_keys = ON`. Dropping the parent therefore performs an
-- implicit `DELETE FROM` that cascades into all three children — a naive
-- create/copy/drop/rename would silently erase every cached status snapshot, quota
-- endpoint and model preference in the database.
--
-- `PRAGMA foreign_keys` is a no-op inside a transaction, and sqlx runs each migration
-- in one, so the pragma cannot be used to suppress the cascade. The rows are therefore
-- copied into connection-local temp tables *before* the drop and written back after the
-- rename. The whole sequence is transactional: a failure anywhere rolls the database
-- back to its pre-migration state, children included.
--
-- `open_control_plane_pool` additionally runs `PRAGMA foreign_key_check` after the
-- migrator and refuses to hand out a pool that reports any violation.

-- ------------------------------------------------------------------------------------
-- 1. The replacement table.
-- ------------------------------------------------------------------------------------
CREATE TABLE provider_instances_new (
    instance_id TEXT PRIMARY KEY NOT NULL,
    driver_kind TEXT NOT NULL,
    display_name TEXT,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    storage_layout TEXT NOT NULL DEFAULT 'auth_overlay'
        CHECK (storage_layout IN ('native_primary', 'auth_overlay', 'isolated_data')),
    auth_method TEXT,
    account_identifier TEXT,
    isolated_dir TEXT,
    shared_home_dir TEXT,
    binary_override_path TEXT,
    launch_args_json TEXT NOT NULL DEFAULT '[]',
    env_overrides_json TEXT NOT NULL DEFAULT '[]',
    default_model TEXT,
    credential_ref TEXT,
    accent_color TEXT,
    driver_config_json TEXT,
    role_notes TEXT,
    gateway_template_id TEXT,
    import_source TEXT,
    region TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

-- ------------------------------------------------------------------------------------
-- 2. Copy every row, mapping the retired wire value onto its replacement.
--
--    `t3_isolated` never meant "pin HOME and every XDG root" in intent — it meant
--    "this is a managed account". The managed default is `auth_overlay`.
--    The single exception is OpenCode, whose driver pins `XDG_CONFIG_HOME` to the
--    native root and redirects only `XDG_DATA_HOME`: for that engine a managed
--    instance is `isolated_data` by construction, so mapping it to `auth_overlay`
--    would describe a directory policy the driver does not implement.
-- ------------------------------------------------------------------------------------
INSERT INTO provider_instances_new (
    instance_id, driver_kind, display_name, enabled, storage_layout, auth_method,
    account_identifier, isolated_dir, shared_home_dir, binary_override_path,
    launch_args_json, env_overrides_json, default_model, credential_ref, accent_color,
    driver_config_json, role_notes, gateway_template_id, import_source, region,
    created_at, updated_at
)
SELECT
    instance_id, driver_kind, display_name, enabled,
    CASE
        WHEN storage_layout = 'native_primary' THEN 'native_primary'
        WHEN storage_layout = 't3_isolated'
             AND driver_kind IN ('opencode', 'opencode-v2') THEN 'isolated_data'
        ELSE 'auth_overlay'
    END,
    auth_method, account_identifier, isolated_dir, shared_home_dir, binary_override_path,
    launch_args_json, env_overrides_json, default_model, credential_ref, accent_color,
    driver_config_json, NULL, NULL, NULL, NULL,
    created_at, updated_at
FROM provider_instances;

-- ------------------------------------------------------------------------------------
-- 3. Stash the cascade children before the parent is dropped.
-- ------------------------------------------------------------------------------------
CREATE TEMP TABLE m006_status_cache AS SELECT * FROM provider_status_cache;
CREATE TEMP TABLE m006_quota_sources AS SELECT * FROM provider_quota_sources;
CREATE TEMP TABLE m006_model_preferences AS SELECT * FROM provider_model_preferences;

-- ------------------------------------------------------------------------------------
-- 4. Swap the tables. The DROP cascades into the three children; step 5 puts them back.
-- ------------------------------------------------------------------------------------
DROP TABLE provider_instances;
ALTER TABLE provider_instances_new RENAME TO provider_instances;

CREATE INDEX provider_instances_driver_kind_idx
    ON provider_instances (driver_kind);

-- ------------------------------------------------------------------------------------
-- 5. Restore the children. Every stashed row points at an instance id that survived
--    step 2 verbatim, so the restore cannot introduce an orphan.
-- ------------------------------------------------------------------------------------
INSERT INTO provider_status_cache SELECT * FROM m006_status_cache;
INSERT INTO provider_quota_sources SELECT * FROM m006_quota_sources;
INSERT INTO provider_model_preferences SELECT * FROM m006_model_preferences;

DROP TABLE m006_status_cache;
DROP TABLE m006_quota_sources;
DROP TABLE m006_model_preferences;
