-- 对话适配器清单自声明品牌归属（#303 / #315）：可空单列投影，零新表，历史行保持 NULL 兼容。

ALTER TABLE conversation_adapters ADD COLUMN app_kind TEXT;
