-- #351 (T17 contract)：把「用户概念」conversation_sources 彻底拔除。
--
-- 本迁移只处理数据流身份表：
--   * 历史游标字段（last_synced_at / last_sync_status / synced_* 四列）已在 #347
--     下沉到 conversation_sync_cursors，不再需要本表承载；
--   * 用户可见的启停（enabled）已由 plugins.json 唯一真相源接管（#346）；
--   * 剩下真正需要持久化的只有「数据流身份」：id / adapter_id / name / kind /
--     location / config_json 以及创建更新时间。
--
-- 因此把 conversation_sources 重命名语义迁移到 conversation_streams（保留每一条
-- 行的 id 与 location，历史会话的 source_id 分区键 100% 不变），随后 DROP 旧表。
-- 任何引用 source_id 的大表（conversation_sessions / web_record_sessions /
-- conversation_session_observations / conversation_cleanup_tombstones /
-- conversation_usage_daily）都不触碰。

CREATE TABLE conversation_streams (
    tenant_id TEXT NOT NULL,
    id TEXT NOT NULL,
    adapter_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    location TEXT NOT NULL,
    config_json TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (tenant_id, id)
);

INSERT INTO conversation_streams (
    tenant_id,
    id,
    adapter_id,
    name,
    kind,
    location,
    config_json,
    created_at,
    updated_at
)
SELECT
    tenant_id,
    id,
    adapter_id,
    name,
    kind,
    location,
    config_json,
    created_at,
    updated_at
FROM conversation_sources;

DROP TABLE IF EXISTS conversation_sources;
