-- M005: per-instance model preferences (favorite / hidden / order).
--
-- The discovered catalog is owned by `provider_status_cache` and is rewritten on
-- every successful probe. User intent (pin, hide, order) must survive that
-- rewrite, so it lives in its own table keyed by instance rather than being
-- folded into the snapshot JSON.
--
-- There is intentionally no column for custom model supplements: those remain
-- `ModelDescriptor { is_custom: true }` entries inside the snapshot, which the
-- status cache already preserves across probes.

CREATE TABLE provider_model_preferences (
    instance_id TEXT PRIMARY KEY NOT NULL
        REFERENCES provider_instances (instance_id) ON DELETE CASCADE,
    preferences_json TEXT NOT NULL DEFAULT '{"models":[]}',
    updated_at TEXT NOT NULL
);
