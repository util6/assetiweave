-- 修复内置目标 Profile 的默认 Skill 锚点（#389 一次性存量纠偏）。
--
-- 背景：早期两条迁移按错误的可移植锚点规则，把内置默认目标 Profile 改写成
-- `@config/...`（操作系统原生桌面应用配置根目录，macOS 下解析为
-- `~/Library/Application Support`）：
--   * 20261017000001_universal_portable_anchors.sql 将 opencode 改写为
--     `@config/opencode/skills`；
--   * 20260717000001_portable_path_anchors.sql 将 cursor 改写为
--     `@config/Cursor/skills`。
-- 但 OpenCode 遵循 XDG 约定读取 `~/.config/opencode/skills`，Cursor 读取
-- `~/.cursor/skills`，两者都不在系统配置根目录下，导致宿主 Agent 无法发现
-- 已挂载的 Skill。
--
-- 本迁移是该破坏的定向反转，仅当目标 Profile 仍精确等于内置错误默认值时
-- 才改写；多路径配置或任何用户自定义单路径一律保持原样。WHERE 不设租户
-- 过滤，故对所有租户生效。
--
-- 约束：历史默认路径演进此后只允许通过一次性数据库迁移完成；常驻启动流程
-- 严禁再对已保存的 `target_paths` 做任何覆写（详见 #389 决策 3）。

UPDATE profiles
SET payload = json_set(
    payload,
    '$.target_paths',
    json_array('~/.config/opencode/skills')
)
WHERE id = 'opencode'
  AND json_array_length(json_extract(payload, '$.target_paths')) = 1
  AND json_extract(payload, '$.target_paths[0]') = '@config/opencode/skills';

UPDATE profiles
SET payload = json_set(
    payload,
    '$.target_paths',
    json_array('~/.cursor/skills')
)
WHERE id = 'cursor'
  AND json_array_length(json_extract(payload, '$.target_paths')) = 1
  AND json_extract(payload, '$.target_paths[0]') = '@config/Cursor/skills';
