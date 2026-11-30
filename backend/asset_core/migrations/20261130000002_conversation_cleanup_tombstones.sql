-- 人工清理墓碑（#305）。
--
-- 会话导入路径只读适配器；一条会话被人工清理后，若来源仍然存在，下一次全量同步
-- 会把它重新 upsert 回来。墓碑按「租户 + 对话来源 + 外部标识」记录一次人工清理，
-- 导入路径在建会话前先查墓碑，命中则整会话跳过。
--
-- 刻意不加外键：来源行可以被删除/重建，而清理事实必须独立留存；会话行本身已不存在。
CREATE TABLE IF NOT EXISTS conversation_cleanup_tombstones (
    tenant_id TEXT NOT NULL DEFAULT 'default',
    source_id TEXT NOT NULL,
    external_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    category TEXT,
    reason TEXT,
    cleaned_at TEXT NOT NULL,
    PRIMARY KEY (tenant_id, source_id, external_id)
);

CREATE INDEX IF NOT EXISTS idx_conversation_cleanup_tombstones_tenant_cleaned
ON conversation_cleanup_tombstones (tenant_id, cleaned_at);
