-- M007: standardized per-account quota snapshots (`UsageSource`).
--
-- `provider_status_cache` already carries the raw driver `usage_limits` inside its
-- snapshot blob, but the accounts workspace needs a stable, queryable quota projection
-- that survives a status rewrite: the quota mode, the refresh policy, prepaid balances
-- and the moment the snapshot was last read from its source.
--
-- `refresh_policy` is persisted but never authoritative: it is re-derived from the driver
-- on every read, so a stored row can never downgrade a locked driver to auto refresh.

CREATE TABLE provider_usage_sources (
    instance_id TEXT PRIMARY KEY NOT NULL
        REFERENCES provider_instances (instance_id) ON DELETE CASCADE,
    quota_mode TEXT NOT NULL
        CHECK (quota_mode IN (
            'subscription_windows',
            'prepaid_balance',
            'pay_as_you_go_no_quota',
            'unsupported'
        )),
    refresh_policy TEXT NOT NULL
        CHECK (refresh_policy IN ('auto_with_cooldown', 'manual_only')),
    snapshot_json TEXT NOT NULL,
    checked_at TEXT,
    updated_at TEXT NOT NULL
);

CREATE INDEX provider_usage_sources_checked_at_idx
    ON provider_usage_sources (checked_at);
