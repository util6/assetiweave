-- M002: record how a managed ACP runtime was obtained and how to launch it.
--
-- `source` keeps its M001 meaning: *ownership* (`system_path` = externally owned
-- / manually maintained, `managed` = app-owned under the runtimes directory).
-- The three new columns add the orthogonal dimensions the four install forms
-- need without rewriting the existing table or relaxing its CHECK constraint:
--
-- * `runtime_form` distinguishes binary archive / npx / uvx / custom command.
--   Legacy rows (discovered PATH runtimes) and the pre-M002 managed binary copy
--   keep `NULL`, which is treated as "unspecified".
-- * `launch_args_json` / `env_json` persist the shell-free launch vector that
--   `npx` / `uvx` and archive entries declare, so the ledger alone can rebuild a
--   controlled launch without consulting a registry again.

ALTER TABLE provider_runtimes ADD COLUMN runtime_form TEXT
    CHECK (runtime_form IS NULL OR runtime_form IN (
        'binary_archive', 'npx', 'uvx', 'custom_command'
    ));

ALTER TABLE provider_runtimes ADD COLUMN launch_args_json TEXT NOT NULL DEFAULT '[]';

ALTER TABLE provider_runtimes ADD COLUMN env_json TEXT NOT NULL DEFAULT '{}';
