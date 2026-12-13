import { Check, Loader2, Play, Save, X } from "lucide-react";
import { useState } from "react";

import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Input } from "../../ui/input";
import { Button } from "../../ui/button";
import { Textarea } from "../../ui/textarea";
import type {
  ProviderRuntimeParamsInput,
  ProviderRuntimeRow,
} from "../../../types/agentProviders";
import {
  driverConfigPayload,
  launchDraftFromRow,
  parseLaunchArgs,
  AccountDriverSpecificFields,
  type LaunchDraft,
} from "./AccountDriverSpecificFields";
import { AccountParamsField } from "./AccountParamsField";

export function buildRuntimeParamsInput(
  row: ProviderRuntimeRow,
  draft: LaunchDraft,
): ProviderRuntimeParamsInput {
  const binary = draft.binaryOverridePath.trim();
  const model = draft.defaultModel.trim();
  return {
    instanceId: row.instanceId,
    binaryOverridePath: binary ? binary : null,
    launchArgs: parseLaunchArgs(draft.launchArgsText),
    defaultModel: model ? model : null,
    driverConfig: driverConfigPayload(row, draft),
  };
}

/** 只读命令预览：程序路径 + 附加参数（驱动自身参数在保存后才拼接）。 */
export function commandPreview(row: ProviderRuntimeRow, draft: LaunchDraft) {
  const program =
    draft.binaryOverridePath.trim() ||
    row.binaryPath ||
    "（自动探测 / 受管路径）";
  return [program, ...parseLaunchArgs(draft.launchArgsText)];
}

function draftKey(row: ProviderRuntimeRow, draft: LaunchDraft): string {
  return JSON.stringify(buildRuntimeParamsInput(row, draft));
}

export function AccountLaunchParamsPanel({
  busy,
  onSave,
  onSaveAndProbe,
  row,
}: {
  busy: boolean;
  onSave: (input: ProviderRuntimeParamsInput) => void;
  onSaveAndProbe: (input: ProviderRuntimeParamsInput) => void;
  row: ProviderRuntimeRow;
}) {
  const persisted = launchDraftFromRow(row);
  const [state, setState] = useState({
    instanceId: row.instanceId,
    syncedDefaultModel: persisted.defaultModel,
    draft: persisted,
  });
  if (state.instanceId !== row.instanceId) {
    setState({
      instanceId: row.instanceId,
      syncedDefaultModel: persisted.defaultModel,
      draft: persisted,
    });
  } else if (state.syncedDefaultModel !== persisted.defaultModel) {
    setState((current) => ({
      instanceId: current.instanceId,
      syncedDefaultModel: persisted.defaultModel,
      draft:
        current.draft.defaultModel === current.syncedDefaultModel
          ? { ...current.draft, defaultModel: persisted.defaultModel }
          : current.draft,
    }));
  }
  const draft = state.draft;
  const patch = (next: Partial<LaunchDraft>) =>
    setState((current) => ({
      instanceId: current.instanceId,
      syncedDefaultModel: current.syncedDefaultModel,
      draft: { ...current.draft, ...next },
    }));
  const dirty = draftKey(row, draft) !== draftKey(row, persisted);
  const disabled = busy;

  return (
    <Panel className="shrink-0" padding="md">
      <div className="flex items-center justify-between">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          运行参数
        </h3>
        <span className="text-label-caps text-on-surface-variant">
          Schema 驱动 · 单项可重置
        </span>
      </div>

      <div className="mt-3 flex flex-col gap-3">
        <AccountParamsField
          dirty={draft.binaryOverridePath !== persisted.binaryOverridePath}
          disabled={disabled}
          hint={`留空即回退自动探测${row.binaryPath ? `（当前：${row.binaryPath}）` : ""}`}
          id="runtime-binary-override"
          label="可执行文件路径"
          onReset={() =>
            patch({ binaryOverridePath: persisted.binaryOverridePath })
          }
        >
          <Input
            disabled={disabled}
            id="runtime-binary-override"
            onChange={(event) =>
              patch({ binaryOverridePath: event.target.value })
            }
            placeholder={row.binaryPath ?? "例如：/usr/local/bin/claude"}
            spellCheck={false}
            value={draft.binaryOverridePath}
          />
        </AccountParamsField>

        <AccountParamsField
          dirty={draft.launchArgsText !== persisted.launchArgsText}
          disabled={disabled}
          hint="每行一个参数，按顺序追加到驱动自身参数之后"
          id="runtime-launch-args"
          label="附加启动参数"
          onReset={() => patch({ launchArgsText: persisted.launchArgsText })}
        >
          <Textarea
            disabled={disabled}
            id="runtime-launch-args"
            onChange={(event) => patch({ launchArgsText: event.target.value })}
            placeholder={"--debug\n--max-turns 5"}
            spellCheck={false}
            value={draft.launchArgsText}
          />
        </AccountParamsField>

        <AccountParamsField
          dirty={draft.defaultModel !== persisted.defaultModel}
          disabled={disabled}
          hint="留空表示跟随运行时默认模型"
          id="runtime-default-model"
          label="默认模型"
          onReset={() => patch({ defaultModel: persisted.defaultModel })}
        >
          <Input
            disabled={disabled}
            id="runtime-default-model"
            onChange={(event) => patch({ defaultModel: event.target.value })}
            placeholder="例如：claude-sonnet-4-5"
            spellCheck={false}
            value={draft.defaultModel}
          />
        </AccountParamsField>

        <AccountDriverSpecificFields
          disabled={disabled}
          draft={draft}
          patch={patch}
          persisted={persisted}
          row={row}
        />

        <div className="rounded-xl border border-theme-card-border/70 bg-theme-control/40 px-3 py-2">
          <p className="text-label-caps uppercase text-on-surface-variant">
            当前生效命令（只读预览）
          </p>
          <TruncatedText className="mt-1 font-mono text-label-caps text-on-surface">
            {commandPreview(row, draft).join(" ")}
          </TruncatedText>
        </div>
      </div>

      <div className="mt-3 flex flex-wrap items-center justify-end gap-2">
        <Button
          disabled={busy || !dirty}
          onClick={() =>
            setState({
              instanceId: row.instanceId,
              syncedDefaultModel: persisted.defaultModel,
              draft: persisted,
            })
          }
          size="sm"
          variant="ghost"
        >
          <X aria-hidden className="mr-1.5 size-4" />
          重置未保存修改
        </Button>
        <Button
          disabled={busy || !dirty}
          onClick={() => onSave(buildRuntimeParamsInput(row, draft))}
          size="sm"
          variant="outline"
        >
          {busy ? (
            <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
          ) : (
            <Save aria-hidden className="mr-1.5 size-4" />
          )}
          保存配置
        </Button>
        <Button
          disabled={busy || !dirty}
          onClick={() => onSaveAndProbe(buildRuntimeParamsInput(row, draft))}
          size="sm"
          variant="default"
        >
          {busy ? (
            <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
          ) : (
            <Play aria-hidden className="mr-1.5 size-4" />
          )}
          保存并立即探活
        </Button>
        {!busy && !dirty ? (
          <span className="flex items-center gap-1 text-label-caps text-on-surface-variant">
            <Check aria-hidden className="size-3.5" />
            与已保存一致
          </span>
        ) : null}
      </div>
    </Panel>
  );
}
