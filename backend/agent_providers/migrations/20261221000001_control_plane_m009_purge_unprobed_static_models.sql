-- M009: purge unprobed static/manifest model lists left in `provider_status_cache`.
--
-- Available models must come strictly from live protocol/ACP discovery or explicit
-- user-added custom entries (`is_custom = true`). Historical snapshots written before
-- this invariant held may carry bundled manifest slugs while `probe_state` is still
-- `unprobed` (or missing), or retain legacy Antigravity static slugs after a
-- zero-session `initialize` handshake.

UPDATE provider_status_cache
SET snapshot_json = json_set(
    snapshot_json,
    '$.models',
    json(
        CASE
            WHEN json_type(snapshot_json, '$.models') = 'array' THEN COALESCE(
                (
                    SELECT json_group_array(json(value))
                    FROM json_each(provider_status_cache.snapshot_json, '$.models')
                    WHERE json_extract(value, '$.is_custom') = 1
                ),
                '[]'
            )
            ELSE '[]'
        END
    ),
    '$.models_retained',
    json('false')
)
WHERE json_valid(snapshot_json)
  AND (
      json_extract(snapshot_json, '$.capabilities.probe_state') IS NULL
      OR json_extract(snapshot_json, '$.capabilities.probe_state') = 'unprobed'
  )
  AND json_type(snapshot_json, '$.models') = 'array'
  AND EXISTS (
      SELECT 1
      FROM json_each(provider_status_cache.snapshot_json, '$.models')
      WHERE COALESCE(json_extract(value, '$.is_custom'), 0) != 1
  );

UPDATE provider_status_cache
SET snapshot_json = json_set(
    snapshot_json,
    '$.models',
    json(
        CASE
            WHEN json_type(snapshot_json, '$.models') = 'array' THEN COALESCE(
                (
                    SELECT json_group_array(json(value))
                    FROM json_each(provider_status_cache.snapshot_json, '$.models')
                    WHERE json_extract(value, '$.is_custom') = 1
                ),
                '[]'
            )
            ELSE '[]'
        END
    ),
    '$.models_retained',
    json('false'),
    '$.capabilities.probe_state',
    'unprobed'
)
WHERE json_valid(snapshot_json)
  AND json_extract(snapshot_json, '$.driver') = 'antigravity'
  AND json_extract(snapshot_json, '$.models_retained') = 1
  AND json_type(snapshot_json, '$.models') = 'array'
  AND json_type(snapshot_json, '$.capabilities') = 'object'
  AND EXISTS (
      SELECT 1
      FROM json_each(provider_status_cache.snapshot_json, '$.models')
      WHERE COALESCE(json_extract(value, '$.is_custom'), 0) != 1
  )
  AND NOT EXISTS (
      SELECT 1
      FROM json_each(provider_status_cache.snapshot_json, '$.models')
      WHERE COALESCE(json_extract(value, '$.is_custom'), 0) != 1
        AND json_extract(value, '$.slug') NOT IN (
            'gemini-3.8-flash-high',
            'gemini-3.8-flash',
            'gemini-4-carbon',
            'gemini-3.7-flash-high'
        )
  );
