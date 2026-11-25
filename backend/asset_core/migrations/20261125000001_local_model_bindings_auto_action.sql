-- Migration: 20261125000001_local_model_bindings_auto_action.sql
-- #254: `local_model_bindings` 从「人工特例表」升级为三态全量映射台账。
--
-- 目的：把 `action` 的 CHECK 约束从 ('rebind', 'ignore') 扩展为
-- ('auto', 'rebind', 'ignore')，让对话同步可以把每个出现过的原始模型名以
-- `auto` 落表（target_base_model_id 为空表示脏文本未归并），同时 100% 无损保留
-- 既有手工 `rebind` / `ignore` 行。
--
-- SQLite 不支持就地修改 CHECK 约束，因此按官方推荐的「新建表 -> 搬数据 ->
-- 删旧表 -> 重命名」流程重建。列顺序、默认值与主键 (tenant_id, raw_model_norm)
-- 必须与 20261122000001 中的现行定义逐字保持一致；created_at / updated_at
-- 原值直接搬运，不新增、不删除任何列。
--
-- 防漂移约束：模型名规范化只来自 Rust 领域纯函数（pricing_normalize），本迁移
-- 不重复实现任何规范化逻辑，也不在此收敛底座价格表中的非规范行——
-- 数据收敛由应用层幂等校准服务负责，避免 SQL 与 Rust 维护两套规则。

CREATE TABLE local_model_bindings_new (
    tenant_id            TEXT NOT NULL,
    raw_model_norm       TEXT NOT NULL,
    raw_model            TEXT NOT NULL,
    provider             TEXT NOT NULL DEFAULT '',
    action               TEXT NOT NULL CHECK (action IN ('auto', 'rebind', 'ignore')),
    target_base_model_id TEXT,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL,
    PRIMARY KEY (tenant_id, raw_model_norm)
);

INSERT INTO local_model_bindings_new (
    tenant_id,
    raw_model_norm,
    raw_model,
    provider,
    action,
    target_base_model_id,
    created_at,
    updated_at
)
SELECT
    tenant_id,
    raw_model_norm,
    raw_model,
    provider,
    action,
    target_base_model_id,
    created_at,
    updated_at
FROM local_model_bindings;

DROP TABLE local_model_bindings;

ALTER TABLE local_model_bindings_new RENAME TO local_model_bindings;
