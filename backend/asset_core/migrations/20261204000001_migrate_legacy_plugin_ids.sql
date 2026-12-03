-- #338: one-time, idempotent migration of legacy `io.github.util6.*` plugin ids
-- to the brand namespace `com.assetiweave.*` (issue #336 renamed the publisher).
--
-- Scope: the three `app_extension*` tables only carry ids, urls and free-form
-- metadata, so they are rewritable here. Local install paths and the on-disk
-- `conversation-adapters/packages/<id>/` directories are *paired* by the startup
-- step (`application::system::legacy_plugin_ids`), which runs right after this
-- migration and therefore already sees branded ids.
--
-- Predicates are strictly prefix-scoped (`LIKE 'io.github.util6.%'`); a publisher
-- id that merely *contains* the legacy prefix (`io.github.util6x.*`) or any
-- unrelated agent row is never touched. Re-running the file is a no-op: the
-- brand prefix is never itself the legacy prefix.

-- The parent key and its child FKs change inside the same transaction, so the
-- reference check resolves at COMMIT instead of mid-statement. No row is deleted,
-- so `ON DELETE CASCADE` semantics are untouched.
PRAGMA defer_foreign_keys = ON;

-- 1. Parent rows. A branded row that already exists wins (the unique
--    `(capability_kind, target_id)` index makes the two spellings of one plugin
--    unable to coexist anyway); the stale legacy row is left for the cleanup
--    below to keep the child FK graph consistent.
UPDATE app_extensions
SET extension_id = replace(extension_id, 'io.github.util6.', 'com.assetiweave.')
WHERE extension_id LIKE 'io.github.util6.%'
  AND NOT EXISTS (
      SELECT 1
      FROM app_extensions AS branded
      WHERE branded.extension_id =
            replace(app_extensions.extension_id, 'io.github.util6.', 'com.assetiweave.')
  );

-- 2. Installed versions follow their parent, and only when the parent actually
--    moved (the legacy parent row no longer exists).
UPDATE app_extension_versions
SET extension_id = replace(extension_id, 'io.github.util6.', 'com.assetiweave.')
WHERE extension_id LIKE 'io.github.util6.%'
  AND NOT EXISTS (
      SELECT 1
      FROM app_extensions AS legacy
      WHERE legacy.extension_id = app_extension_versions.extension_id
  );

-- 3. Catalog release cache rows carry no FK; `OR REPLACE` collapses a release
--    that is already cached under the brand id onto the surviving row.
UPDATE OR REPLACE app_extension_catalog_releases
SET extension_id = replace(extension_id, 'io.github.util6.', 'com.assetiweave.')
WHERE extension_id LIKE 'io.github.util6.%';

-- 4. Pointers into the published catalog inside `capability_meta_json`. Only the
--    two url fields are rewritten here; the local `manifest_path` /
--    `adapter_manifest_path` follow the on-disk rename in the startup step.
UPDATE app_extensions
SET capability_meta_json = json_set(
        capability_meta_json,
        '$.source_url',
        replace(
            json_extract(capability_meta_json, '$.source_url'),
            'io.github.util6.',
            'com.assetiweave.'
        )
    )
WHERE extension_id LIKE 'com.assetiweave.%'
  AND json_extract(capability_meta_json, '$.source_url') LIKE '%io.github.util6.%';

UPDATE app_extensions
SET capability_meta_json = json_set(
        capability_meta_json,
        '$.catalog_url',
        replace(
            json_extract(capability_meta_json, '$.catalog_url'),
            'io.github.util6.',
            'com.assetiweave.'
        )
    )
WHERE extension_id LIKE 'com.assetiweave.%'
  AND json_extract(capability_meta_json, '$.catalog_url') LIKE '%io.github.util6.%';
