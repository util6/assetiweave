import { Eraser, Eye, EyeOff, Lock, Plus, Save, Trash2 } from "lucide-react";
import { useCallback, useRef, useState } from "react";

import { Panel } from "../../../foundation/Panel";
import { Badge } from "../../../foundation/Badge";
import { Input } from "../../../ui/input";
import { Button } from "../../../ui/button";
import { Switch } from "../../../ui/switch";
import type {
  ProviderEnvVarInput,
  ProviderRuntimeRow,
} from "../../../../types/agentProviders";

/** 编辑态行：敏感且已存值的行保留空 `value`，保存时服务端会保留原密文。 */
interface EnvDraftRow {
  key: string;
  name: string;
  value: string;
  sensitive: boolean;
  hasSecret: boolean;
}

/**
 * 为编辑行发放稳定 key。
 *
 * 模块级可变计数器会在 render 期自增（`envDraftFromRow` 既在惰性初始化里跑，也在实例
 * 切换重算时跑），StrictMode 双渲染下会重复递增并产生重复 key。ref 只在本组件实例内
 * 递增，所以 key 稳定且不会跨渲染泄漏。
 */
function useRowKeys(prefix: string): () => string {
  const sequence = useRef(0);
  return useCallback(() => {
    sequence.current += 1;
    return `${prefix}-${sequence.current}`;
  }, [prefix]);
}

export function envDraftFromRow(
  row: ProviderRuntimeRow,
  nextKey: () => string,
): EnvDraftRow[] {
  return row.envVars.map((env) => ({
    key: nextKey(),
    name: env.name,
    value: env.value,
    sensitive: env.sensitive,
    hasSecret: env.hasSecret,
  }));
}

export function buildEnvInputs(rows: EnvDraftRow[]): ProviderEnvVarInput[] {
  return rows
    .map((row) => ({
      name: row.name.trim(),
      value: row.sensitive && row.hasSecret && !row.value ? "" : row.value,
      sensitive: row.sensitive,
    }))
    .filter((row) => row.name.length > 0);
}

const NAME_PATTERN = /^[A-Za-z_][A-Za-z0-9_]*$/;

/**
 * 名称规则与后端唯一实现保持一致：`agent_contracts::is_valid_env_var_name`
 * （见 `backend/agent_contracts/src/provider.rs`，服务层 `validate_env_identifier`
 * 直接复用它）。前端只做即时反馈，保存时以后端判定为准，改动这里必须同步那边。
 */
export function RuntimeEnvVarsPanel({
  busy,
  onSave,
  row,
}: {
  busy: boolean;
  onSave: (vars: ProviderEnvVarInput[]) => void;
  row: ProviderRuntimeRow;
}) {
  const nextKey = useRowKeys("env-row");
  const [state, setState] = useState(() => ({
    instanceId: row.instanceId,
    rows: envDraftFromRow(row, nextKey),
  }));
  if (state.instanceId !== row.instanceId) {
    setState({ instanceId: row.instanceId, rows: envDraftFromRow(row, nextKey) });
  }
  const rows = state.rows;
  const setRows = (next: EnvDraftRow[]) =>
    setState({ instanceId: state.instanceId, rows: next });
  const update = (key: string, patch: Partial<EnvDraftRow>) =>
    setRows(rows.map((row) => (row.key === key ? { ...row, ...patch } : row)));

  const invalidNames = rows.filter(
    (row) => row.name.trim() !== "" && !NAME_PATTERN.test(row.name.trim()),
  );
  const canSave = !busy && invalidNames.length === 0;

  return (
    <Panel className="shrink-0" padding="md">
      <div className="flex items-center justify-between">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          环境变量
        </h3>
        <span className="text-label-caps text-on-surface-variant">
          敏感值掩码存储 · 读接口不回传明文
        </span>
      </div>

      <div className="mt-3 flex flex-col gap-2">
        {rows.length === 0 ? (
          <p className="text-body-sm text-on-surface-variant">
            还没有环境变量。按行添加 `VARIABLE_NAME` 键值对。
          </p>
        ) : (
          rows.map((row) => {
            const invalid =
              row.name.trim() !== "" && !NAME_PATTERN.test(row.name.trim());
            return (
              <div
                className="flex flex-wrap items-center gap-2 rounded-xl border border-theme-card-border/60 bg-theme-control/35 px-2 py-2"
                key={row.key}
              >
                <Input
                  aria-label="环境变量名"
                  className={
                    invalid ? "border-status-remove/60" : undefined
                  }
                  onChange={(event) =>
                    update(row.key, { name: event.target.value })
                  }
                  placeholder="VARIABLE_NAME"
                  spellCheck={false}
                  value={row.name}
                />
                <Input
                  aria-label="环境变量值"
                  onChange={(event) =>
                    update(row.key, { value: event.target.value })
                  }
                  placeholder={
                    row.sensitive && row.hasSecret
                      ? "已保存（留空则保留原值）"
                      : row.sensitive
                        ? "输入敏感值"
                        : "value"
                  }
                  spellCheck={false}
                  type={row.sensitive ? "password" : "text"}
                  value={row.value}
                />
                <div className="flex shrink-0 items-center gap-1.5">
                  <Switch
                    aria-label="敏感值锁"
                    checked={row.sensitive}
                    disabled={busy}
                    onCheckedChange={(checked) =>
                      update(row.key, { sensitive: checked })
                    }
                  />
                  {row.sensitive ? (
                    <Badge tone="primary">
                      <Lock aria-hidden className="mr-1 size-3" />
                      敏感
                    </Badge>
                  ) : (
                    <Badge tone="neutral">明文</Badge>
                  )}
                </div>
                <Button
                  aria-label={`删除环境变量 ${row.name || "未命名"}`}
                  disabled={busy}
                  onClick={() =>
                    setRows(rows.filter((item) => item.key !== row.key))
                  }
                  size="icon-sm"
                  variant="ghost"
                >
                  <Trash2 aria-hidden className="size-3.5" />
                </Button>
              </div>
            );
          })
        )}
      </div>

      {invalidNames.length > 0 ? (
        <p className="mt-2 text-label-caps text-status-remove">
          名称必须是合法标识符（[A-Za-z_][A-Za-z0-9_]*）：
          {invalidNames.map((row) => row.name).join("、")}
        </p>
      ) : null}

      <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Button
            disabled={busy}
            onClick={() =>
              setRows([
                ...rows,
                {
                  key: nextKey(),
                  name: "",
                  value: "",
                  sensitive: false,
                  hasSecret: false,
                },
              ])
            }
            size="sm"
            variant="outline"
          >
            <Plus aria-hidden className="mr-1.5 size-4" />
            添加一行
          </Button>
          <Button
            disabled={busy || rows.length === 0}
            onClick={() => setRows([])}
            size="sm"
            variant="ghost"
          >
            <Eraser aria-hidden className="mr-1.5 size-4" />
            一键清空
          </Button>
        </div>
        <Button
          disabled={!canSave}
          onClick={() => onSave(buildEnvInputs(rows))}
          size="sm"
          variant="default"
        >
          <Save aria-hidden className="mr-1.5 size-4" />
          保存环境变量
        </Button>
      </div>

      {rows.some((row) => row.sensitive) ? (
        <p className="mt-2 flex items-center gap-1 text-label-caps text-on-surface-variant">
          {rows.some((row) => row.sensitive && row.hasSecret) ? (
            <EyeOff aria-hidden className="size-3.5" />
          ) : (
            <Eye aria-hidden className="size-3.5" />
          )}
          敏感值只写入实例凭证存储（0600 原子写），界面永不回显。
        </p>
      ) : null}
    </Panel>
  );
}
