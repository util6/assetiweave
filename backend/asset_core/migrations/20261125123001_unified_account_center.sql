-- #260 统一账号中心底座：账号主表 + 网页同步扩展配置
--
-- 设计要点：
-- 1. `accounts` 是跨业务域（web / acp …）的统一账号真相源，按 `tenant_id` 隔离；
--    同一 `(tenant_id, domain, provider)` 允许多条记录，同平台多账号各自独立。
-- 2. `web_sync_account_configs` 与 `accounts` 1:1（外键级联删除），承载网页同步专属配置，
--    不污染未来 `acp` 账号字段。
-- 3. 所有路径列以 ADR-0020 便携路径锚点形态落盘（`~` / `@config` / `@local-data` …），
--    由 Rust 侧写入前折叠、I/O 前展开；SQL 层不做任何路径拼装。
-- 4. `source_id` 唯一索引保证「一个网页账号 ↔ 一个对话来源」的 1:1 绑定，
--    且同一来源不会被两个账号重复纳管（存量迁移幂等的数据库层兜底）。

CREATE TABLE IF NOT EXISTS accounts (
    tenant_id TEXT NOT NULL DEFAULT 'default',
    id TEXT NOT NULL,
    domain TEXT NOT NULL,
    provider TEXT NOT NULL,
    auth_type TEXT NOT NULL,
    display_name TEXT NOT NULL,
    account_identifier TEXT,
    avatar_url TEXT,
    status TEXT NOT NULL,
    last_verified_at TEXT,
    expires_at TEXT,
    last_error_code TEXT,
    last_error_message TEXT,
    metadata_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (tenant_id, id)
);

CREATE INDEX IF NOT EXISTS idx_accounts_tenant_domain_provider
ON accounts(tenant_id, domain, provider);

CREATE INDEX IF NOT EXISTS idx_accounts_tenant_status
ON accounts(tenant_id, status);

CREATE TABLE IF NOT EXISTS web_sync_account_configs (
    tenant_id TEXT NOT NULL DEFAULT 'default',
    account_id TEXT NOT NULL,
    site_id TEXT NOT NULL,
    browser_engine TEXT,
    browser_binary_stored_path TEXT,
    profile_stored_path TEXT NOT NULL,
    source_id TEXT NOT NULL,
    keep_alive_enabled INTEGER NOT NULL DEFAULT 0,
    keep_alive_interval_hours INTEGER NOT NULL DEFAULT 24,
    last_synced_at TEXT,
    PRIMARY KEY (tenant_id, account_id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES accounts(tenant_id, id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_web_sync_account_configs_tenant_source
ON web_sync_account_configs(tenant_id, source_id);

CREATE INDEX IF NOT EXISTS idx_web_sync_account_configs_tenant_site
ON web_sync_account_configs(tenant_id, site_id);
