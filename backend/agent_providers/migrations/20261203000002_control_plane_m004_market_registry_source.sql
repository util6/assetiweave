-- M004: a lightweight key/value settings table for the control plane.
--
-- The ACP marketplace needs exactly one persisted user preference (a custom
-- registry source URL), and more small preferences are expected to follow. A
-- generic key/value table avoids a schema migration per setting while keeping
-- every row inside `control_plane.sqlite` — which is what lets the `providers`
-- domain bell (`PRAGMA data_version`) invalidate the market automatically after
-- a write, without touching the six-domain `state_revisions` table in app.db.
--
-- Red lines:
-- * `updated_at` is an RFC3339 millisecond string stored as TEXT, matching the
--   timestamp convention used by every other M001-era table.
-- * No foreign keys: settings are global to the control plane, not per instance.

CREATE TABLE control_plane_settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
