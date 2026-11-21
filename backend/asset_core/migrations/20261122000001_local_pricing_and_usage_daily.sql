-- Migration: 20261122000001_local_pricing_and_usage_daily.sql
-- Expand phase of #233: introduce the three converged local tables and losslessly
-- backfill them from model_pricing_catalog / conversation_usage_events /
-- conversation_usage_source_states. The legacy tables are intentionally NOT dropped
-- here (that is the收口 card #238). Every statement is re-runnable: table creation uses
-- IF NOT EXISTS and all backfills use upsert semantics.

CREATE TABLE IF NOT EXISTS local_model_pricing (
    tenant_id                         TEXT NOT NULL,
    base_model_id                     TEXT NOT NULL,
    provider                          TEXT NOT NULL DEFAULT '',

    ref_source_channel                TEXT,
    ref_raw_currency                  TEXT,
    ref_raw_input_per_million         REAL,
    ref_raw_cache_read_per_million    REAL,
    ref_raw_cache_write_per_million   REAL,
    ref_raw_reasoning_per_million     REAL,
    ref_raw_output_per_million        REAL,
    ref_synced_at                     TEXT,

    price_locked                      INTEGER NOT NULL DEFAULT 0,
    override_currency                 TEXT,
    override_input_per_million        REAL,
    override_cache_read_per_million   REAL,
    override_cache_write_per_million  REAL,
    override_reasoning_per_million    REAL,
    override_output_per_million       REAL,

    created_at                        TEXT NOT NULL,
    updated_at                        TEXT NOT NULL,
    PRIMARY KEY (tenant_id, base_model_id)
);

CREATE TABLE IF NOT EXISTS local_model_bindings (
    tenant_id            TEXT NOT NULL,
    raw_model_norm       TEXT NOT NULL,
    raw_model            TEXT NOT NULL,
    provider             TEXT NOT NULL DEFAULT '',
    action               TEXT NOT NULL CHECK (action IN ('rebind', 'ignore')),
    target_base_model_id TEXT,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL,
    PRIMARY KEY (tenant_id, raw_model_norm)
);

CREATE TABLE IF NOT EXISTS conversation_usage_daily (
    tenant_id              TEXT NOT NULL,
    usage_date             TEXT NOT NULL,
    source_id              TEXT NOT NULL,
    project_path           TEXT NOT NULL DEFAULT '',
    provider               TEXT NOT NULL DEFAULT '',
    model                  TEXT NOT NULL,
    requests_count         INTEGER NOT NULL DEFAULT 0,
    input_tokens           INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens      INTEGER NOT NULL DEFAULT 0,
    cache_write_tokens     INTEGER NOT NULL DEFAULT 0,
    reasoning_tokens       INTEGER NOT NULL DEFAULT 0,
    output_tokens          INTEGER NOT NULL DEFAULT 0,
    host_reported_cost     REAL,
    host_reported_currency TEXT,
    adapter_id             TEXT NOT NULL DEFAULT '',
    updated_at             TEXT NOT NULL,
    PRIMARY KEY (tenant_id, usage_date, source_id, project_path, provider, model)
);

CREATE INDEX IF NOT EXISTS idx_conversation_usage_daily_source
ON conversation_usage_daily (tenant_id, source_id);

-- ---------------------------------------------------------------------------
-- 1. Ignore bindings: `__ignore__::<hash>` rows keep their raw model names in
--    usage_aliases. Ignore rows are written first so rebind never overwrites them.
-- ---------------------------------------------------------------------------
INSERT INTO local_model_bindings (
    tenant_id, raw_model_norm, raw_model, provider, action, target_base_model_id,
    created_at, updated_at
)
SELECT
    c.tenant_id,
    LOWER(TRIM(j.value)) AS raw_model_norm,
    TRIM(j.value) AS raw_model,
    c.provider,
    'ignore',
    NULL,
    COALESCE(NULLIF(c.created_at, ''), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    COALESCE(NULLIF(c.updated_at, ''), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
FROM model_pricing_catalog c
JOIN json_each(CASE WHEN json_valid(c.usage_aliases) THEN c.usage_aliases ELSE '[]' END) j
WHERE c.model_id LIKE '__ignore__::%'
  AND LENGTH(TRIM(COALESCE(j.value, ''))) > 0
ON CONFLICT (tenant_id, raw_model_norm) DO UPDATE SET
    raw_model = excluded.raw_model,
    provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                    ELSE local_model_bindings.provider END,
    action = 'ignore',
    target_base_model_id = NULL,
    updated_at = excluded.updated_at;

-- ---------------------------------------------------------------------------
-- 2. Rebind bindings: every non-ignore row with non-empty usage_aliases maps each
--    alias to the clean base id of its owning row. An existing ignore binding wins.
-- ---------------------------------------------------------------------------
INSERT INTO local_model_bindings (
    tenant_id, raw_model_norm, raw_model, provider, action, target_base_model_id,
    created_at, updated_at
)
SELECT
    src.tenant_id,
    src.raw_model_norm,
    src.raw_model,
    src.provider,
    'rebind',
    src.target_base_model_id,
    src.created_at,
    src.updated_at
FROM (
    SELECT
        c.tenant_id,
        LOWER(TRIM(j.value)) AS raw_model_norm,
        TRIM(j.value) AS raw_model,
        c.provider,
        TRIM(TRIM(
            CASE WHEN c.model_id LIKE '__override__::%'
                 THEN SUBSTR(c.model_id, 15)
                 ELSE c.model_id END
        ), '*') AS target_base_model_id,
        COALESCE(NULLIF(c.created_at, ''), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) AS created_at,
        COALESCE(NULLIF(c.updated_at, ''), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) AS updated_at
    FROM model_pricing_catalog c
    JOIN json_each(CASE WHEN json_valid(c.usage_aliases) THEN c.usage_aliases ELSE '[]' END) j
    WHERE c.model_id NOT LIKE '__ignore__::%'
      AND LENGTH(TRIM(COALESCE(j.value, ''))) > 0
) src
WHERE LENGTH(src.raw_model_norm) > 0
  AND LENGTH(src.target_base_model_id) > 0
ON CONFLICT (tenant_id, raw_model_norm) DO UPDATE SET
    raw_model = excluded.raw_model,
    provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                    ELSE local_model_bindings.provider END,
    action = 'rebind',
    target_base_model_id = excluded.target_base_model_id,
    updated_at = excluded.updated_at
WHERE local_model_bindings.action <> 'ignore';

-- ---------------------------------------------------------------------------
-- 3. Locked override prices: `__override__::*`, price_locked = 1 and
--    source_channel = 'user_override' rows are folded into override_* + lock.
--    ref_* columns are never touched here.
-- ---------------------------------------------------------------------------
INSERT INTO local_model_pricing (
    tenant_id, base_model_id, provider,
    price_locked, override_currency,
    override_input_per_million, override_cache_read_per_million,
    override_cache_write_per_million, override_reasoning_per_million,
    override_output_per_million, created_at, updated_at
)
SELECT
    src.tenant_id,
    src.base_model_id,
    src.provider,
    1,
    'CNY',
    src.input_per_million,
    src.cache_read_per_million,
    src.cache_write_per_million,
    src.reasoning_per_million,
    src.output_per_million,
    src.created_at,
    src.updated_at
FROM (
    SELECT
        c.tenant_id,
        TRIM(TRIM(
            CASE WHEN c.model_id LIKE '__override__::%'
                 THEN SUBSTR(c.model_id, 15)
                 ELSE c.model_id END
        ), '*') AS base_model_id,
        c.provider,
        c.input_per_million,
        c.cache_read_per_million,
        c.cache_write_per_million,
        c.reasoning_per_million,
        c.output_per_million,
        COALESCE(NULLIF(c.created_at, ''), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) AS created_at,
        COALESCE(NULLIF(c.updated_at, ''), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) AS updated_at,
        ROW_NUMBER() OVER (
            PARTITION BY c.tenant_id, TRIM(TRIM(
                CASE WHEN c.model_id LIKE '__override__::%'
                     THEN SUBSTR(c.model_id, 15)
                     ELSE c.model_id END
            ), '*')
            ORDER BY c.price_locked DESC, c.id DESC
        ) AS rn
    FROM model_pricing_catalog c
    WHERE c.model_id NOT LIKE '__ignore__::%'
      AND (
          c.model_id LIKE '__override__::%'
          OR c.price_locked = 1
          OR c.source_channel = 'user_override'
      )
) src
WHERE src.rn = 1
  AND LENGTH(src.base_model_id) > 0
ON CONFLICT (tenant_id, base_model_id) DO UPDATE SET
    provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                    ELSE local_model_pricing.provider END,
    price_locked = 1,
    override_currency = 'CNY',
    override_input_per_million = excluded.override_input_per_million,
    override_cache_read_per_million = excluded.override_cache_read_per_million,
    override_cache_write_per_million = excluded.override_cache_write_per_million,
    override_reasoning_per_million = excluded.override_reasoning_per_million,
    override_output_per_million = excluded.override_output_per_million,
    updated_at = excluded.updated_at;

-- ---------------------------------------------------------------------------
-- 4. Reference prices: only for base ids that are actually relevant — already
--    locked, targeted by a rebind, or present in recorded usage. When the legacy
--    row carries only converted CNY values while claiming a foreign raw currency,
--    the snapshot is smooth-migrated as CNY so upgraded costs never jump.
--    override_* / price_locked are never touched here.
-- ---------------------------------------------------------------------------
INSERT INTO local_model_pricing (
    tenant_id, base_model_id, provider,
    ref_source_channel, ref_raw_currency,
    ref_raw_input_per_million, ref_raw_cache_read_per_million,
    ref_raw_cache_write_per_million, ref_raw_reasoning_per_million,
    ref_raw_output_per_million, ref_synced_at, created_at, updated_at
)
SELECT
    p.tenant_id,
    p.base_model_id,
    p.provider,
    NULLIF(TRIM(p.source_channel), ''),
    CASE WHEN p.cny_fallback = 1 THEN 'CNY'
         ELSE NULLIF(TRIM(p.raw_currency), '') END,
    CASE WHEN p.cny_fallback = 1 THEN p.input_per_million
         ELSE p.raw_input_per_million END,
    CASE WHEN p.cny_fallback = 1 THEN p.cache_read_per_million ELSE NULL END,
    CASE WHEN p.cny_fallback = 1 THEN p.cache_write_per_million ELSE NULL END,
    CASE WHEN p.cny_fallback = 1 THEN p.reasoning_per_million ELSE NULL END,
    CASE WHEN p.cny_fallback = 1 THEN p.output_per_million
         ELSE p.raw_output_per_million END,
    p.updated_at,
    p.created_at,
    p.updated_at
FROM (
    SELECT
        src.*,
        ROW_NUMBER() OVER (
            PARTITION BY src.tenant_id, src.base_model_id
            ORDER BY src.id DESC
        ) AS rn
    FROM (
        SELECT
            c.tenant_id,
            TRIM(TRIM(
                CASE WHEN c.model_id LIKE '__override__::%'
                     THEN SUBSTR(c.model_id, 15)
                     ELSE c.model_id END
            ), '*') AS base_model_id,
            c.id,
            c.provider,
            c.source_channel,
            c.raw_currency,
            c.raw_input_per_million,
            c.raw_output_per_million,
            c.input_per_million,
            c.cache_read_per_million,
            c.cache_write_per_million,
            c.reasoning_per_million,
            c.output_per_million,
            COALESCE(NULLIF(c.created_at, ''), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) AS created_at,
            COALESCE(NULLIF(c.updated_at, ''), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) AS updated_at,
            -- The legacy table only kept raw input/output prices, so a foreign-currency
            -- row that carries converted CNY cache-read / cache-write / reasoning prices
            -- cannot be expressed in its original currency without losing money. Such
            -- rows (and rows with no raw prices at all) are snapshotted as CNY so the
            -- effective price is byte-identical to the pre-upgrade catalog; the next
            -- online sync upgrades them to real original-currency snapshots.
            CASE WHEN UPPER(TRIM(c.raw_currency)) = 'USD'
                      AND (
                          c.cache_read_per_million > 0
                          OR c.cache_write_per_million > 0
                          OR c.reasoning_per_million > 0
                          OR (
                              c.raw_input_per_million <= 0
                              AND c.raw_output_per_million <= 0
                              AND (c.input_per_million > 0 OR c.output_per_million > 0)
                          )
                      )
                 THEN 1 ELSE 0 END AS cny_fallback
        FROM model_pricing_catalog c
        WHERE c.model_id NOT LIKE '__ignore__::%'
          AND c.model_id NOT LIKE '__override__::%'
          AND c.price_locked = 0
          AND c.source_channel <> 'user_override'
          AND (c.input_per_million > 0 OR c.output_per_million > 0)
    ) src
) p
WHERE p.rn = 1
  AND LENGTH(p.base_model_id) > 0
  AND (
      EXISTS (
          SELECT 1 FROM local_model_pricing lmp
          WHERE lmp.tenant_id = p.tenant_id
            AND lmp.base_model_id = p.base_model_id
            AND lmp.price_locked = 1
      )
      OR EXISTS (
          SELECT 1 FROM local_model_bindings b
          WHERE b.tenant_id = p.tenant_id
            AND b.action = 'rebind'
            AND b.target_base_model_id = p.base_model_id
      )
      OR EXISTS (
          SELECT 1 FROM conversation_usage_events e
          WHERE e.tenant_id = p.tenant_id
            AND LOWER(TRIM(e.model)) = LOWER(p.base_model_id)
      )
  )
ON CONFLICT (tenant_id, base_model_id) DO UPDATE SET
    provider = CASE WHEN local_model_pricing.provider = '' THEN excluded.provider
                    ELSE local_model_pricing.provider END,
    ref_source_channel = excluded.ref_source_channel,
    ref_raw_currency = excluded.ref_raw_currency,
    ref_raw_input_per_million = excluded.ref_raw_input_per_million,
    ref_raw_cache_read_per_million = excluded.ref_raw_cache_read_per_million,
    ref_raw_cache_write_per_million = excluded.ref_raw_cache_write_per_million,
    ref_raw_reasoning_per_million = excluded.ref_raw_reasoning_per_million,
    ref_raw_output_per_million = excluded.ref_raw_output_per_million,
    ref_synced_at = excluded.ref_synced_at,
    updated_at = excluded.updated_at;

-- ---------------------------------------------------------------------------
-- 5. Daily usage aggregate: bucket events by the machine's LOCAL calendar date so
--    migrated history matches the runtime scan (`chrono::Local`) and the dashboard
--    local-date filter. Costs are summed inside the dominant currency only; no cost
--    estimate is stored.
-- ---------------------------------------------------------------------------
WITH ev AS (
    SELECT
        u.tenant_id,
        date(u.timestamp, 'localtime') AS usage_date,
        u.source_id,
        COALESCE(NULLIF(TRIM(s.project_path), ''), '') AS project_path,
        u.provider,
        u.model,
        u.adapter_id,
        u.currency,
        u.host_reported_cost,
        u.input_tokens,
        u.cache_read_tokens,
        u.cache_write_tokens,
        u.reasoning_tokens,
        u.output_tokens
    FROM conversation_usage_events u
    LEFT JOIN conversation_sessions s
           ON s.tenant_id = u.tenant_id
          AND s.source_id = u.source_id
          AND (s.external_id = u.session_id OR s.id = u.session_id)
),
cost_by_currency AS (
    SELECT
        tenant_id, usage_date, source_id, project_path, provider, model, currency,
        SUM(host_reported_cost) AS cost_sum
    FROM ev
    WHERE host_reported_cost IS NOT NULL
    GROUP BY tenant_id, usage_date, source_id, project_path, provider, model, currency
),
dominant_cost AS (
    SELECT
        cost_by_currency.*,
        ROW_NUMBER() OVER (
            PARTITION BY tenant_id, usage_date, source_id, project_path, provider, model
            ORDER BY cost_sum DESC, currency ASC
        ) AS rn
    FROM cost_by_currency
),
agg AS (
    SELECT
        tenant_id, usage_date, source_id, project_path, provider, model,
        COUNT(*) AS requests_count,
        SUM(input_tokens) AS input_tokens,
        SUM(cache_read_tokens) AS cache_read_tokens,
        SUM(cache_write_tokens) AS cache_write_tokens,
        SUM(reasoning_tokens) AS reasoning_tokens,
        SUM(output_tokens) AS output_tokens,
        MAX(adapter_id) AS adapter_id
    FROM ev
    GROUP BY tenant_id, usage_date, source_id, project_path, provider, model
)
INSERT INTO conversation_usage_daily (
    tenant_id, usage_date, source_id, project_path, provider, model,
    requests_count, input_tokens, cache_read_tokens, cache_write_tokens,
    reasoning_tokens, output_tokens, host_reported_cost, host_reported_currency,
    adapter_id, updated_at
)
SELECT
    a.tenant_id,
    a.usage_date,
    a.source_id,
    a.project_path,
    a.provider,
    a.model,
    a.requests_count,
    a.input_tokens,
    a.cache_read_tokens,
    a.cache_write_tokens,
    a.reasoning_tokens,
    a.output_tokens,
    (
        SELECT d.cost_sum FROM dominant_cost d
        WHERE d.tenant_id = a.tenant_id
          AND d.usage_date = a.usage_date
          AND d.source_id = a.source_id
          AND d.project_path = a.project_path
          AND d.provider = a.provider
          AND d.model = a.model
          AND d.rn = 1
    ),
    (
        SELECT d.currency FROM dominant_cost d
        WHERE d.tenant_id = a.tenant_id
          AND d.usage_date = a.usage_date
          AND d.source_id = a.source_id
          AND d.project_path = a.project_path
          AND d.provider = a.provider
          AND d.model = a.model
          AND d.rn = 1
    ),
    a.adapter_id,
    strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
FROM agg a
WHERE a.usage_date IS NOT NULL
  AND a.usage_date <> ''
ON CONFLICT (tenant_id, usage_date, source_id, project_path, provider, model) DO UPDATE SET
    requests_count = excluded.requests_count,
    input_tokens = excluded.input_tokens,
    cache_read_tokens = excluded.cache_read_tokens,
    cache_write_tokens = excluded.cache_write_tokens,
    reasoning_tokens = excluded.reasoning_tokens,
    output_tokens = excluded.output_tokens,
    host_reported_cost = excluded.host_reported_cost,
    host_reported_currency = excluded.host_reported_currency,
    adapter_id = excluded.adapter_id,
    updated_at = excluded.updated_at;

-- ---------------------------------------------------------------------------
-- 6. Carry the latest successful usage scan timestamp into the metadata KV table.
-- ---------------------------------------------------------------------------
INSERT INTO model_pricing_metadata (tenant_id, key, value, updated_at)
SELECT
    tenant_id,
    'last_usage_scan_at',
    MAX(last_success_scan_at),
    strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
FROM conversation_usage_source_states
WHERE last_success_scan_at IS NOT NULL
  AND TRIM(last_success_scan_at) <> ''
GROUP BY tenant_id
ON CONFLICT (tenant_id, key) DO UPDATE SET
    value = excluded.value,
    updated_at = excluded.updated_at
WHERE excluded.value > model_pricing_metadata.value;
