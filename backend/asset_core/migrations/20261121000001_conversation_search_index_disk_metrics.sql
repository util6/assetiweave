-- Migration: 20261121000001_conversation_search_index_disk_metrics.sql
--
-- 会话搜索索引状态从「只报活跃代体积」升级为三口径磁盘观测：
--
-- - active_size_bytes       当前活跃代目录内全部文件字节数；
-- - total_disk_bytes        该租户索引根目录（含所有代际与 `.tmp`）全部文件字节数；
-- - orphan_generation_count 既非活跃代、也非保留上一代的 `generation-*` 目录数。
--
-- `size_bytes` 保留为兼容别名继续写入活跃代体积，新代码统一读 `active_size_bytes`。
-- 存量行的活跃代体积历史上只可能来自 `size_bytes`，因此直接回填，保证升级后
-- 双口径立即可比，而不是先显示 0 再等下一次重建。

ALTER TABLE conversation_search_index_state
    ADD COLUMN active_size_bytes INTEGER NOT NULL DEFAULT 0;

ALTER TABLE conversation_search_index_state
    ADD COLUMN total_disk_bytes INTEGER NOT NULL DEFAULT 0;

ALTER TABLE conversation_search_index_state
    ADD COLUMN orphan_generation_count INTEGER NOT NULL DEFAULT 0;

UPDATE conversation_search_index_state
SET active_size_bytes = size_bytes;
