-- #239 终态收口：用量真相源收敛到 `conversation_turns.usage_json`，日聚合表不再有读写方。
--
-- #233 引入的 `conversation_usage_daily` 只是旧扫描流水线的中间产物；#239 之后看板直接读
-- 轮次级 `usage_json`，历史日汇总按契约不迁移，因此这里直接删表。
-- 每条语句都是幂等的：fresh DB（表由 20261122000001 建出）与已升级 DB 收敛到同一 schema，
-- 重复执行不会报错。

DROP INDEX IF EXISTS idx_conversation_usage_daily_source;
DROP TABLE IF EXISTS conversation_usage_daily;

-- 旧扫描流水线的水位键一并清掉，避免残留「上次扫描」语义。
DELETE FROM model_pricing_metadata WHERE key = 'last_usage_scan_at';
