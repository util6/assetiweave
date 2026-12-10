-- #410：本地网页桥接（companion_bridge）Expand 半步。
--
-- 本迁移只做两件事，且对既有会话事实零破坏：
--   1. 建立伴侣配对注册表（本机全局作用域，无 tenant_id）。令牌只存 SHA-256
--      十六进制摘要，严禁落明文；首次配对时锁定的浏览器扩展 Origin 随行保存，
--      之后每个 `/v1/ext/*` 请求都必须与该值精确一致。
--   2. 存量 `domain = 'web'` 账号的无损升级：
--        * `account_identifier` 非空 → 原地转 `companion_bridge`，清空旧错误态，
--          非 `disabled` 状态统一复位为 `active`（覆盖 active / expiring /
--          needs_reauth / error 四个变体），**保留原 `source_id`**（`web_sync_account_configs`
--          行不动），以便配对后同邮箱无缝续接同一历史流；
--        * `account_identifier` 为空 → 删除 `web_sync_account_configs` 与 `accounts`
--          中的空壳行。`web_record_sessions` / `conversation_streams` 与账号之间
--          没有外键，因此其关联历史会话与数据流身份 100% 保留。
--
-- 明确不触碰：`conversation_sessions` / `conversation_turns` / `conversation_parts` /
-- `web_record_sessions` / `web_record_turns` / `web_record_parts` /
-- `conversation_streams` / `conversation_sync_cursors` 与任何全文检索派生状态。

CREATE TABLE IF NOT EXISTS web_companion_pairings (
    instance_id TEXT NOT NULL PRIMARY KEY,
    -- 32 字节随机 Bearer 令牌的 SHA-256 十六进制摘要；明文令牌永不落盘。
    token_sha256 TEXT NOT NULL,
    -- 首次配对时锁定的浏览器扩展 Origin（chrome-extension://<32 位 a-p> 或 moz-extension://<UUID>）。
    locked_origin TEXT NOT NULL,
    browser TEXT NOT NULL,
    profile_label TEXT,
    extension_version TEXT NOT NULL,
    paired_at TEXT NOT NULL,
    last_seen_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_web_companion_pairings_token_sha256
    ON web_companion_pairings(token_sha256);

-- 非空邮箱的存量网页账号：原地升级为 companion_bridge，保留原 source_id。
UPDATE accounts
SET auth_type = 'companion_bridge',
    last_error_code = NULL,
    last_error_message = NULL,
    status = CASE WHEN status = 'disabled' THEN 'disabled' ELSE 'active' END
WHERE domain = 'web'
  AND account_identifier IS NOT NULL
  AND TRIM(account_identifier) <> '';

-- 空邮箱的瘫痪网页账号壳：先删扩展配置，再删主表行（外键本身也是 CASCADE，
-- 这里显式删除以保证迁移在 foreign_keys 关闭的连接上也确定生效）。
DELETE FROM web_sync_account_configs
WHERE account_id IN (
    SELECT id
    FROM accounts
    WHERE domain = 'web'
      AND (account_identifier IS NULL OR TRIM(account_identifier) = '')
);

DELETE FROM accounts
WHERE domain = 'web'
  AND (account_identifier IS NULL OR TRIM(account_identifier) = '');
