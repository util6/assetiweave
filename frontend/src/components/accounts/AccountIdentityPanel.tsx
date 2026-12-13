import { Check, Save } from "lucide-react";
import { useState } from "react";

import { Panel } from "../foundation/Panel";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { Textarea } from "../ui/textarea";
import { isHexColor } from "../../theme/colorValidation";
import type { UpdateProviderInstanceInput } from "../../types/agentProviders";
import type { AccountRow } from "./accountsModel";

interface IdentityDraft {
  displayName: string;
  accentColor: string;
  planLabel: string;
  roleNotes: string;
}

function draftFromRow(row: AccountRow): IdentityDraft {
  return {
    displayName: row.displayName,
    accentColor: row.accentColor ?? "",
    planLabel: row.planLabel ?? "",
    roleNotes: row.roleNotes ?? "",
  };
}

function draftKey(draft: IdentityDraft): string {
  return JSON.stringify(draft);
}

/**
 * 账号身份与职责面板：显示名 / 强调色 / 自然语言职责与成本备注。
 *
 * 备注是**账号资产**而不是运行时配置：它回答「这把钥匙该干什么活、算谁的成本」，
 * 因此只写账号行，绝不下沉到引擎级默认参数。
 */
export function AccountIdentityPanel({
  busy,
  onSave,
  row,
}: {
  busy: boolean;
  onSave: (input: UpdateProviderInstanceInput) => void;
  row: AccountRow;
}) {
  const persisted = draftFromRow(row);
  const [state, setState] = useState({
    instanceId: row.instanceId,
    draft: persisted,
  });
  if (state.instanceId !== row.instanceId) {
    setState({ instanceId: row.instanceId, draft: persisted });
  }
  const draft = state.draft;
  const patch = (next: Partial<IdentityDraft>) =>
    setState((current) => ({
      instanceId: current.instanceId,
      draft: { ...current.draft, ...next },
    }));

  const accentTrimmed = draft.accentColor.trim();
  const accentInvalid =
    accentTrimmed.length > 0 && !isHexColor(accentTrimmed);
  const dirty = draftKey(draft) !== draftKey(persisted);
  const canSave = !busy && dirty && !accentInvalid;

  return (
    <Panel className="shrink-0" padding="md">
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          账号身份与职责
        </h3>
        <span className="text-label-caps text-on-surface-variant">
          账号资产 · 写入控制面实例表
        </span>
      </div>

      <div className="mt-3 flex flex-col gap-3">
        <label className="flex flex-col gap-1.5">
          <span className="text-label-caps uppercase text-on-surface-variant">
            显示名
          </span>
          <Input
            aria-label="账号显示名"
            disabled={busy}
            onChange={(event) => patch({ displayName: event.target.value })}
            placeholder="例如：Claude 工作号"
            spellCheck={false}
            value={draft.displayName}
          />
        </label>

        <label className="flex flex-col gap-1.5">
          <span className="text-label-caps uppercase text-on-surface-variant">
            强调色
          </span>
          <Input
            aria-label="账号强调色"
            className={accentInvalid ? "border-status-remove/60" : undefined}
            disabled={busy}
            onChange={(event) => patch({ accentColor: event.target.value })}
            placeholder="#RRGGBB（留空表示不设置）"
            spellCheck={false}
            value={draft.accentColor}
          />
          {accentInvalid ? (
            <span className="text-label-caps text-status-remove">
              强调色必须是 #RRGGBB 形式的十六进制色值。
            </span>
          ) : null}
        </label>

        <label className="flex flex-col gap-1.5">
          <span className="text-label-caps uppercase text-on-surface-variant">
            订阅标签
          </span>
          <Input
            aria-label="订阅标签"
            disabled={busy}
            onChange={(event) => patch({ planLabel: event.target.value })}
            placeholder="订阅标签，如 Pro / Plus / Team，可留空"
            spellCheck={false}
            value={draft.planLabel}
          />
        </label>

        <label className="flex flex-col gap-1.5">
          <span className="text-label-caps uppercase text-on-surface-variant">
            职责与成本备注
          </span>
          <Textarea
            aria-label="职责与成本备注"
            disabled={busy}
            onChange={(event) => patch({ roleNotes: event.target.value })}
            placeholder="用自然语言写清这把钥匙负责什么活、成本算在哪个池子上。"
            value={draft.roleNotes}
          />
        </label>
      </div>

      <div className="mt-3 flex flex-wrap items-center justify-end gap-2">
        {!dirty ? (
          <span className="flex items-center gap-1 text-label-caps text-on-surface-variant">
            <Check aria-hidden className="size-3.5" />
            与已保存一致
          </span>
        ) : null}
        <Button
          disabled={!canSave}
          onClick={() => {
            const payload: UpdateProviderInstanceInput = {
              instanceId: row.instanceId,
              displayName: draft.displayName,
              accentColor: accentTrimmed,
              roleNotes: draft.roleNotes,
            };
            if (draft.planLabel.trim() !== persisted.planLabel.trim()) {
              payload.planLabel = draft.planLabel.trim();
            }
            onSave(payload);
          }}
          size="sm"
          variant="default"
        >
          <Save aria-hidden className="mr-1.5 size-4" />
          保存账号资产
        </Button>
      </div>
    </Panel>
  );
}
