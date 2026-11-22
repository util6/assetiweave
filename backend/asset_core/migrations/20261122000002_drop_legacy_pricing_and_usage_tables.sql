-- #238 (parent #233) contract stage: retire the legacy pricing / usage tables.
--
-- After #234–#236 the application reads and writes only `local_model_pricing`,
-- `local_model_bindings`, `conversation_usage_daily` and the `model_pricing_metadata`
-- KV table. The three tables below are now dead weight:
--
--   * `model_pricing_catalog`            — the single-table mixed catalog (magic prefixes)
--   * `conversation_usage_events`        — the per-event usage ledger
--   * `conversation_usage_source_states` — the adapter cursor / scan-state rows
--
-- `20261122000001_local_pricing_and_usage_daily.sql` already copied everything the app
-- needs into the converged tables, so this migration only tears the legacy shape down.
-- Every statement is `IF EXISTS` so a fresh database (where the tables were created by
-- earlier migrations) and an already-upgraded database converge to the same final schema,
-- and so the script is idempotent when re-run by the legacy-upgrade rehearsal test.

-- Explicit named indexes first so the intent survives even if a future SQLite changes
-- the implicit `DROP TABLE` cascade (the cascade already removes them, hence IF EXISTS).
DROP INDEX IF EXISTS idx_pricing_catalog_lookup;
DROP INDEX IF EXISTS idx_pricing_catalog_provider;

DROP INDEX IF EXISTS idx_usage_events_tenant_time;
DROP INDEX IF EXISTS idx_usage_events_source_time;
DROP INDEX IF EXISTS idx_usage_events_model_time;
DROP INDEX IF EXISTS idx_usage_events_adapter_time;
DROP INDEX IF EXISTS idx_usage_events_observation;
DROP INDEX IF EXISTS idx_conversation_usage_events_tenant_session_turn;

DROP TABLE IF EXISTS conversation_usage_source_states;
DROP TABLE IF EXISTS conversation_usage_events;
DROP TABLE IF EXISTS model_pricing_catalog;
