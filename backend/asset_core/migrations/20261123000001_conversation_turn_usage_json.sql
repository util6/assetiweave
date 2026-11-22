-- #239 turn-level usage: the per-turn Token ledger replaces the aggregate tables.
--
-- `conversation_turns.usage_json` stores a compact JSON object per turn:
--   {"in":1200,"cr":8000,"cw":500,"re":300,"out":400,"p":"anthropic","hc":1.23,"hcur":"USD"}
-- Token fields are non-negative integers; `p` / `hc` / `hcur` are optional. A turn whose
-- five token fields are all zero is written as SQL NULL, never as an all-zero object, so
-- the partial index below only ever covers turns that actually carry usage.
--
-- `web_record_turns` deliberately does NOT get this column: web records have no token
-- semantics. There is also no backfill: historical daily aggregates are not turned into
-- fake per-turn rows (see #239 contract).

ALTER TABLE conversation_turns ADD COLUMN usage_json TEXT;

-- Partial covering index: the dashboard reads (tenant, started_at) ranges and projects
-- session_id / model / usage_json straight out of the index.
CREATE INDEX idx_conversation_turns_usage
ON conversation_turns (tenant_id, started_at, session_id, model, usage_json)
WHERE usage_json IS NOT NULL;

-- #233 already dropped the legacy usage ledger. These idempotent drops keep databases that
-- never ran the #233 migrations (fresh/partial upgrades) converging to the same terminal
-- schema; `conversation_usage_daily` is intentionally left for the write-path cutover.
DROP INDEX IF EXISTS idx_usage_events_tenant_time;
DROP INDEX IF EXISTS idx_usage_events_source_time;
DROP INDEX IF EXISTS idx_usage_events_model_time;
DROP INDEX IF EXISTS idx_usage_events_adapter_time;
DROP INDEX IF EXISTS idx_usage_events_observation;
DROP INDEX IF EXISTS idx_conversation_usage_events_tenant_session_turn;
DROP TABLE IF EXISTS conversation_usage_events;
DROP TABLE IF EXISTS conversation_usage_source_states;
