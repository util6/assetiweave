-- Declarative plugin enablement table (SQLite single truth source).
--
-- Keeps user enable/disable declarations completely separate from package
-- runtime health (`app_extensions.runtime_status`) and per-tenant adapter
-- projections (`conversation_adapters`). Reconciliation and broken-package checks
-- must never mutate this table.
CREATE TABLE IF NOT EXISTS plugin_enablements (
    plugin_id TEXT NOT NULL PRIMARY KEY,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    updated_at TEXT NOT NULL
);
