-- Migration: 20261227000001_skill_local_path_remappings.sql
-- Issue #534 / #538 [T05]:
-- Machine-local table mapping missing non-Git local/library Skill paths from
-- other devices onto enabled local tracked skills. NEVER merged across devices.

CREATE TABLE IF NOT EXISTS skill_local_path_remappings (
    raw_path_key     TEXT PRIMARY KEY NOT NULL,
    target_skill_id  TEXT NOT NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    FOREIGN KEY (target_skill_id)
        REFERENCES skills(id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_skill_local_path_remappings_target_skill_id
    ON skill_local_path_remappings (target_skill_id);
