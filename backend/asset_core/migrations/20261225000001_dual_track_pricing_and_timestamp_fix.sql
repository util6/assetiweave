-- Migration: 20261225000001_dual_track_pricing_and_timestamp_fix.sql
-- Issue #531:
-- 1. Rebuild `local_model_pricing` into symmetric dual-track columns (`api_*` / `custom_*`)
--    and retire `price_locked` while keeping the 6-decimal CHECK constraints.
--    - Legacy unlocked rows (`price_locked = 0`) drop stale `override_*` values to NULL.
--    - Legacy locked rows (`price_locked = 1`) migrate into `custom_*` (currency defaulting to CNY):
--      * explicit free (input <= 0 AND output <= 0) sets all five custom rates to 0.0;
--      * otherwise reasoning tracks output, and cache_write follows the API cache_write/input ratio
--        (or falls back to input when no usable ratio exists).
--    - Legacy `litellm` rows mistakenly tagged as `CNY` are corrected to `USD`.
-- 2. Normalize numeric Unix second / millisecond / microsecond `conversation_turns.started_at`
--    strings into UTC RFC3339 so `julianday()` filtering in the usage dashboard never drops them.

CREATE TABLE local_model_pricing_new (
    base_model_id                     TEXT PRIMARY KEY,
    provider                          TEXT NOT NULL DEFAULT '',

    api_source_channel                TEXT,
    api_raw_currency                  TEXT,
    api_raw_input_per_million         REAL CHECK (api_raw_input_per_million IS NULL OR ABS(api_raw_input_per_million - ROUND(api_raw_input_per_million * 1000000.0) / 1000000.0) < 1e-9),
    api_raw_cache_read_per_million    REAL CHECK (api_raw_cache_read_per_million IS NULL OR ABS(api_raw_cache_read_per_million - ROUND(api_raw_cache_read_per_million * 1000000.0) / 1000000.0) < 1e-9),
    api_raw_cache_write_per_million   REAL CHECK (api_raw_cache_write_per_million IS NULL OR ABS(api_raw_cache_write_per_million - ROUND(api_raw_cache_write_per_million * 1000000.0) / 1000000.0) < 1e-9),
    api_raw_reasoning_per_million     REAL CHECK (api_raw_reasoning_per_million IS NULL OR ABS(api_raw_reasoning_per_million - ROUND(api_raw_reasoning_per_million * 1000000.0) / 1000000.0) < 1e-9),
    api_raw_output_per_million        REAL CHECK (api_raw_output_per_million IS NULL OR ABS(api_raw_output_per_million - ROUND(api_raw_output_per_million * 1000000.0) / 1000000.0) < 1e-9),
    api_synced_at                     TEXT,

    custom_currency                   TEXT,
    custom_input_per_million          REAL CHECK (custom_input_per_million IS NULL OR ABS(custom_input_per_million - ROUND(custom_input_per_million * 1000000.0) / 1000000.0) < 1e-9),
    custom_cache_read_per_million     REAL CHECK (custom_cache_read_per_million IS NULL OR ABS(custom_cache_read_per_million - ROUND(custom_cache_read_per_million * 1000000.0) / 1000000.0) < 1e-9),
    custom_cache_write_per_million    REAL CHECK (custom_cache_write_per_million IS NULL OR ABS(custom_cache_write_per_million - ROUND(custom_cache_write_per_million * 1000000.0) / 1000000.0) < 1e-9),
    custom_reasoning_per_million      REAL CHECK (custom_reasoning_per_million IS NULL OR ABS(custom_reasoning_per_million - ROUND(custom_reasoning_per_million * 1000000.0) / 1000000.0) < 1e-9),
    custom_output_per_million         REAL CHECK (custom_output_per_million IS NULL OR ABS(custom_output_per_million - ROUND(custom_output_per_million * 1000000.0) / 1000000.0) < 1e-9),

    created_at                        TEXT NOT NULL,
    updated_at                        TEXT NOT NULL,
    tag_ids_json                      TEXT
);

INSERT INTO local_model_pricing_new (
    base_model_id, provider,
    api_source_channel, api_raw_currency, api_raw_input_per_million,
    api_raw_cache_read_per_million, api_raw_cache_write_per_million,
    api_raw_reasoning_per_million, api_raw_output_per_million, api_synced_at,
    custom_currency, custom_input_per_million,
    custom_cache_read_per_million, custom_cache_write_per_million,
    custom_reasoning_per_million, custom_output_per_million,
    created_at, updated_at, tag_ids_json
)
SELECT
    base_model_id,
    provider,
    ref_source_channel,
    CASE
        WHEN LOWER(TRIM(COALESCE(ref_source_channel, ''))) = 'litellm'
             AND UPPER(TRIM(COALESCE(ref_raw_currency, ''))) = 'CNY'
            THEN 'USD'
        ELSE ref_raw_currency
    END,
    CASE WHEN ref_raw_input_per_million IS NULL THEN NULL
         ELSE ROUND(ref_raw_input_per_million * 1000000.0) / 1000000.0 END,
    CASE WHEN ref_raw_cache_read_per_million IS NULL THEN NULL
         ELSE ROUND(ref_raw_cache_read_per_million * 1000000.0) / 1000000.0 END,
    CASE WHEN ref_raw_cache_write_per_million IS NULL THEN NULL
         ELSE ROUND(ref_raw_cache_write_per_million * 1000000.0) / 1000000.0 END,
    CASE WHEN ref_raw_reasoning_per_million IS NULL THEN NULL
         ELSE ROUND(ref_raw_reasoning_per_million * 1000000.0) / 1000000.0 END,
    CASE WHEN ref_raw_output_per_million IS NULL THEN NULL
         ELSE ROUND(ref_raw_output_per_million * 1000000.0) / 1000000.0 END,
    ref_synced_at,
    CASE
        WHEN price_locked = 1 THEN
            CASE WHEN UPPER(TRIM(COALESCE(override_currency, ''))) = 'USD' THEN 'USD' ELSE 'CNY' END
        ELSE NULL
    END,
    CASE
        WHEN price_locked = 1 THEN ROUND(COALESCE(override_input_per_million, 0.0) * 1000000.0) / 1000000.0
        ELSE NULL
    END,
    CASE
        WHEN price_locked = 1 THEN
            CASE
                WHEN COALESCE(override_input_per_million, 0.0) <= 0.0
                     AND COALESCE(override_output_per_million, 0.0) <= 0.0
                    THEN 0.0
                ELSE ROUND(COALESCE(override_cache_read_per_million, 0.0) * 1000000.0) / 1000000.0
            END
        ELSE NULL
    END,
    CASE
        WHEN price_locked = 1 THEN
            CASE
                WHEN COALESCE(override_input_per_million, 0.0) <= 0.0
                     AND COALESCE(override_output_per_million, 0.0) <= 0.0
                    THEN 0.0
                WHEN COALESCE(ref_raw_cache_write_per_million, 0.0) > 0.0
                     AND COALESCE(ref_raw_input_per_million, 0.0) > 0.0
                    THEN ROUND((COALESCE(override_input_per_million, 0.0) * (ref_raw_cache_write_per_million / ref_raw_input_per_million)) * 1000000.0) / 1000000.0
                ELSE ROUND(COALESCE(override_input_per_million, 0.0) * 1000000.0) / 1000000.0
            END
        ELSE NULL
    END,
    CASE
        WHEN price_locked = 1 THEN
            CASE
                WHEN COALESCE(override_input_per_million, 0.0) <= 0.0
                     AND COALESCE(override_output_per_million, 0.0) <= 0.0
                    THEN 0.0
                ELSE ROUND(COALESCE(override_output_per_million, 0.0) * 1000000.0) / 1000000.0
            END
        ELSE NULL
    END,
    CASE
        WHEN price_locked = 1 THEN ROUND(COALESCE(override_output_per_million, 0.0) * 1000000.0) / 1000000.0
        ELSE NULL
    END,
    created_at,
    updated_at,
    tag_ids_json
FROM local_model_pricing;

DROP TABLE local_model_pricing;
ALTER TABLE local_model_pricing_new RENAME TO local_model_pricing;

UPDATE conversation_turns
SET started_at = CASE
    WHEN LENGTH(TRIM(started_at)) <= 10 THEN
        COALESCE(strftime('%Y-%m-%dT%H:%M:%SZ', CAST(TRIM(started_at) AS INTEGER), 'unixepoch'), started_at)
    WHEN LENGTH(TRIM(started_at)) <= 13 THEN
        COALESCE(strftime('%Y-%m-%dT%H:%M:%SZ', CAST(TRIM(started_at) AS REAL) / 1000.0, 'unixepoch'), started_at)
    ELSE
        COALESCE(strftime('%Y-%m-%dT%H:%M:%SZ', CAST(TRIM(started_at) AS REAL) / 1000000.0, 'unixepoch'), started_at)
END
WHERE started_at IS NOT NULL
  AND TRIM(started_at) <> ''
  AND TRIM(started_at) NOT GLOB '*[^0-9]*'
  AND LENGTH(TRIM(started_at)) BETWEEN 9 AND 16;
