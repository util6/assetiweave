-- Migration: 20261216000001_quantize_money_six_decimals.sql
-- Normalize every monetary column in local_model_pricing to at most 6 decimal places
-- and enforce that bound with CHECK constraints. Removes binary float tails from legacy
-- rows while keeping sub-cent cache prices (e.g. 0.005, 0.000725) intact.

CREATE TABLE local_model_pricing_new (
    base_model_id                     TEXT PRIMARY KEY,
    provider                          TEXT NOT NULL DEFAULT '',

    ref_source_channel                TEXT,
    ref_raw_currency                  TEXT,
    ref_raw_input_per_million         REAL CHECK (ref_raw_input_per_million IS NULL OR ABS(ref_raw_input_per_million - ROUND(ref_raw_input_per_million * 1000000.0) / 1000000.0) < 1e-9),
    ref_raw_cache_read_per_million    REAL CHECK (ref_raw_cache_read_per_million IS NULL OR ABS(ref_raw_cache_read_per_million - ROUND(ref_raw_cache_read_per_million * 1000000.0) / 1000000.0) < 1e-9),
    ref_raw_cache_write_per_million   REAL CHECK (ref_raw_cache_write_per_million IS NULL OR ABS(ref_raw_cache_write_per_million - ROUND(ref_raw_cache_write_per_million * 1000000.0) / 1000000.0) < 1e-9),
    ref_raw_reasoning_per_million     REAL CHECK (ref_raw_reasoning_per_million IS NULL OR ABS(ref_raw_reasoning_per_million - ROUND(ref_raw_reasoning_per_million * 1000000.0) / 1000000.0) < 1e-9),
    ref_raw_output_per_million        REAL CHECK (ref_raw_output_per_million IS NULL OR ABS(ref_raw_output_per_million - ROUND(ref_raw_output_per_million * 1000000.0) / 1000000.0) < 1e-9),
    ref_synced_at                     TEXT,

    price_locked                      INTEGER NOT NULL DEFAULT 0,
    override_currency                 TEXT,
    override_input_per_million        REAL CHECK (override_input_per_million IS NULL OR ABS(override_input_per_million - ROUND(override_input_per_million * 1000000.0) / 1000000.0) < 1e-9),
    override_cache_read_per_million   REAL CHECK (override_cache_read_per_million IS NULL OR ABS(override_cache_read_per_million - ROUND(override_cache_read_per_million * 1000000.0) / 1000000.0) < 1e-9),
    override_cache_write_per_million  REAL CHECK (override_cache_write_per_million IS NULL OR ABS(override_cache_write_per_million - ROUND(override_cache_write_per_million * 1000000.0) / 1000000.0) < 1e-9),
    override_reasoning_per_million    REAL CHECK (override_reasoning_per_million IS NULL OR ABS(override_reasoning_per_million - ROUND(override_reasoning_per_million * 1000000.0) / 1000000.0) < 1e-9),
    override_output_per_million       REAL CHECK (override_output_per_million IS NULL OR ABS(override_output_per_million - ROUND(override_output_per_million * 1000000.0) / 1000000.0) < 1e-9),

    created_at                        TEXT NOT NULL,
    updated_at                        TEXT NOT NULL,
    tag_ids_json                      TEXT
);

INSERT INTO local_model_pricing_new (
    base_model_id, provider,
    ref_source_channel, ref_raw_currency, ref_raw_input_per_million,
    ref_raw_cache_read_per_million, ref_raw_cache_write_per_million,
    ref_raw_reasoning_per_million, ref_raw_output_per_million, ref_synced_at,
    price_locked, override_currency, override_input_per_million,
    override_cache_read_per_million, override_cache_write_per_million,
    override_reasoning_per_million, override_output_per_million,
    created_at, updated_at, tag_ids_json
)
SELECT
    base_model_id, provider,
    ref_source_channel, ref_raw_currency,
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
    price_locked, override_currency,
    CASE WHEN override_input_per_million IS NULL THEN NULL
         ELSE ROUND(override_input_per_million * 1000000.0) / 1000000.0 END,
    CASE WHEN override_cache_read_per_million IS NULL THEN NULL
         ELSE ROUND(override_cache_read_per_million * 1000000.0) / 1000000.0 END,
    CASE WHEN override_cache_write_per_million IS NULL THEN NULL
         ELSE ROUND(override_cache_write_per_million * 1000000.0) / 1000000.0 END,
    CASE WHEN override_reasoning_per_million IS NULL THEN NULL
         ELSE ROUND(override_reasoning_per_million * 1000000.0) / 1000000.0 END,
    CASE WHEN override_output_per_million IS NULL THEN NULL
         ELSE ROUND(override_output_per_million * 1000000.0) / 1000000.0 END,
    created_at, updated_at, tag_ids_json
FROM local_model_pricing;

DROP TABLE local_model_pricing;
ALTER TABLE local_model_pricing_new RENAME TO local_model_pricing;
