-- M008: Free-text plan_label on provider_instances and per-driver default account mapping.

ALTER TABLE provider_instances ADD COLUMN plan_label TEXT;
ALTER TABLE provider_instances ADD COLUMN plan_label_source TEXT;

CREATE TABLE IF NOT EXISTS provider_driver_defaults (
    driver_kind TEXT PRIMARY KEY,
    instance_id TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (instance_id) REFERENCES provider_instances(instance_id) ON DELETE CASCADE
);
