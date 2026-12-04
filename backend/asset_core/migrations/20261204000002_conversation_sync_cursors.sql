-- #347 (T16 expand)：把「内部同步游标」从被过度暴露的 conversation_sources 表里拆出来。
--
-- 本表是无 enabled 列的纯内部游标载体，承载原表的 6 个纯内部字段：
--   last_synced_at / last_sync_status / synced_adapter_hash /
--   synced_card_contract_version / synced_payload_policy_version / synced_projection_version
--
-- stream_key 保持今天的分区键语义（即 conversation_sources.id）：
--   * 本地适配器：`<adapter_id>-live`
--   * 网页账号绑定：`<site_id>-<account_id>`
--
-- 本工单是 expand 半步：新载体上线、旧表保留，对外行为不变；
-- conversation_sources 的 DROP 由后续 contract 工单负责。

CREATE TABLE conversation_sync_cursors (
    tenant_id TEXT NOT NULL,
    stream_key TEXT NOT NULL,
    adapter_id TEXT NOT NULL,
    last_synced_at TEXT,
    last_sync_status TEXT,
    synced_adapter_hash TEXT,
    synced_card_contract_version INTEGER,
    synced_payload_policy_version INTEGER,
    synced_projection_version INTEGER,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (tenant_id, stream_key)
);

-- 回填：旧库中每条 conversation_sources 行都生成一条逐字段一致的游标行。
-- enabled 是来源启停语义，不属于游标，故意不复制。
INSERT INTO conversation_sync_cursors (
    tenant_id,
    stream_key,
    adapter_id,
    last_synced_at,
    last_sync_status,
    synced_adapter_hash,
    synced_card_contract_version,
    synced_payload_policy_version,
    synced_projection_version,
    updated_at
)
SELECT
    tenant_id,
    id,
    adapter_id,
    last_synced_at,
    last_sync_status,
    synced_adapter_hash,
    synced_card_contract_version,
    synced_payload_policy_version,
    synced_projection_version,
    updated_at
FROM conversation_sources;
