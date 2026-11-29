-- 零新表底座模型标签：复用 local_model_pricing 稀疏存储 tag_ids_json，
-- 标签词典复用 model_pricing_metadata (key = 'model_tags_v1')。

ALTER TABLE local_model_pricing ADD COLUMN tag_ids_json TEXT;

CREATE INDEX IF NOT EXISTS idx_conversation_turns_tenant_session_model
ON conversation_turns (tenant_id, session_id, model)
WHERE model IS NOT NULL AND TRIM(model) != '';

CREATE INDEX IF NOT EXISTS idx_web_record_turns_tenant_session_model
ON web_record_turns (tenant_id, session_id, model)
WHERE model IS NOT NULL AND TRIM(model) != '';
