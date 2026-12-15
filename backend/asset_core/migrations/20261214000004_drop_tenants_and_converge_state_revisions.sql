-- #438 (T05): drop multi-tenant identity tables and converge state_revisions to 5 global domains.

CREATE TABLE state_revisions_new (
    domain TEXT NOT NULL PRIMARY KEY,
    revision INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

INSERT INTO state_revisions_new (domain, revision, updated_at)
SELECT
    domain,
    COALESCE(MAX(revision), 0),
    COALESCE(MAX(updated_at), '')
FROM state_revisions
WHERE domain IN ('conversations', 'adapters', 'accounts', 'asset_sources', 'settings')
GROUP BY domain;

DROP TABLE state_revisions;
ALTER TABLE state_revisions_new RENAME TO state_revisions;

DROP TABLE IF EXISTS tenant_state;
DROP TABLE IF EXISTS tenant_memberships;
DROP TABLE IF EXISTS tenants;
DROP TABLE IF EXISTS principals;
