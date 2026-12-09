-- #390 / #391：统一图标中心的 SQLite 存储契约。
--
-- 目录缓存（全局）与用户覆盖（租户隔离）物理分离，确保远程刷新、ACP 市场缓存
-- 与用户手工定制互不干扰；`brand_icon_overrides` 永远是最高优先级的一层。
-- 两张表均归属主业务库，由 `AppService` 唯一收口（ADR-0024）。

CREATE TABLE IF NOT EXISTS brand_icon_catalog (
    brand_key      TEXT PRIMARY KEY,
    display_name   TEXT NOT NULL,
    aliases_json   TEXT NOT NULL DEFAULT '[]',
    accent_color   TEXT,
    legacy_icon    TEXT NOT NULL DEFAULT '',
    svg_content    TEXT NOT NULL,
    source         TEXT NOT NULL, -- 'builtin' | 'remote' | 'acp_market'
    source_url     TEXT,
    content_hash   TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS brand_icon_overrides (
    tenant_id      TEXT NOT NULL,
    brand_key      TEXT NOT NULL,
    display_icon   TEXT,
    svg_content    TEXT,
    accent_color   TEXT,
    updated_at     TEXT NOT NULL,
    PRIMARY KEY (tenant_id, brand_key)
);

CREATE INDEX IF NOT EXISTS idx_brand_icon_overrides_tenant
    ON brand_icon_overrides (tenant_id);

CREATE TABLE IF NOT EXISTS brand_icon_migrations (
    tenant_id      TEXT PRIMARY KEY,
    migrated_at    TEXT NOT NULL
);
