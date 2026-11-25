-- #249 清退旧版 SQLite 水位表 memory_session_watermarks
--
-- 记忆生成水位已全面收敛至单轨文件系统 `.state/watermarks.json`（见 #247），
-- SQLite 中的 `memory_session_watermarks` 成为僵尸遗留表，不再有任何业务读写。
-- 活跃的 Recall 与用量表（`memory_recall_sessions`、`memory_recall_turns`、`memory_usage_events`）
-- 保持完全独立不受影响。

DROP INDEX IF EXISTS idx_memory_session_watermarks_tenant_project;
DROP TABLE IF EXISTS memory_session_watermarks;
