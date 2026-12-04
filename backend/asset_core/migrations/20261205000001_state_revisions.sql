-- #345 (T13): fixed-size per-tenant domain revision table.
--
-- "Did cross-process state change?" must be answerable with a single
-- primary-key read instead of polling business tables or appending to a
-- durable event log (see #331 / Spec 02). Every write path bumps its own
-- domain on the same transaction as the business write, so the revision
-- moves exactly when the business row does.
--
-- Shape is fixed: at most one row per (tenant, domain) pair — the table never
-- grows with the number of operations. Missing domains are read as revision 0.
CREATE TABLE state_revisions (
    tenant_id TEXT NOT NULL,
    domain TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (tenant_id, domain)
);
