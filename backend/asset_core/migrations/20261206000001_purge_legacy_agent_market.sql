-- Spec 03B (#358 / #382): 安全无损清理旧版 agent_market 历史数据与废弃旧执行绑定表。
--
-- 约束：
-- 1. 仅按 capability_kind = 'agent' 精确删除 app_extensions / app_extension_versions /
--    app_extension_catalog_releases 中的历史代理记录；
-- 2. 严禁 DROP 通用扩展三表（conversation.adapter 市场仍活跃使用）；
-- 3. 严禁触碰 conversation.adapter 行及网页同步账号表（accounts / web_sync_account_configs）；
-- 4. 移除已彻底退场的 legacy agent_execution_bindings 表。

DELETE FROM app_extension_versions
WHERE extension_id IN (
    SELECT extension_id
    FROM app_extensions
    WHERE capability_kind = 'agent'
);

DELETE FROM app_extensions
WHERE capability_kind = 'agent';

DELETE FROM app_extension_catalog_releases
WHERE capability_kind = 'agent';

DROP TABLE IF EXISTS agent_execution_bindings;
