import { AlertTriangle, Loader2, Play } from "lucide-react";
import { useState } from "react";

import { Badge } from "../../../foundation/Badge";
import { Button } from "../../../ui/button";
import { SimpleSelect } from "../../../ui/select";
import type { ModelVerificationResult } from "../../../../types/agentProviders";
import type { TaskView } from "../../../../types/taskCenter";
import { formatCheckedAt } from "../../../runtime/runtimeModel";
import { formatTaskStageSummary } from "../../../runtime/useProviderTaskProgress";
import { modelVerifyOptions } from "./modelManagerDrafts";
import type { ProviderRuntimeRow } from "../../../../types/agentProviders";

/**
 * 「验证此账号与模型」实测区。
 *
 * 仅在手动点击时发一条严格禁用工具调用的最小 OneShot 请求（Reply with exactly OK.）
 * 并自动清理；组件**绝不**自动触发验证。
 */
export function ModelVerificationSection({
  busy,
  onVerifyModel,
  row,
  verificationResult,
  verifyTask,
  verifying,
}: {
  busy: boolean;
  onVerifyModel: (model: string) => void;
  row: ProviderRuntimeRow;
  verificationResult: ModelVerificationResult | null;
  verifyTask: TaskView | null;
  verifying: boolean;
}) {
  const modelOptions = modelVerifyOptions(row);
  const [state, setState] = useState({
    instanceId: row.instanceId,
    model: row.defaultModel?.trim() || row.models[0]?.slug || "",
  });
  if (state.instanceId !== row.instanceId) {
    setState({
      instanceId: row.instanceId,
      model: row.defaultModel?.trim() || row.models[0]?.slug || "",
    });
  }
  const verifyModel = modelOptions.some(
    (option) => option.value === state.model,
  )
    ? state.model
    : (modelOptions[0]?.value ?? "");
  const persistedRecord = verifyModel
    ? row.modelVerifications?.[verifyModel]
    : undefined;
  const displayedResult:
    (ModelVerificationResult & { checkedAt?: string }) | null =
    verificationResult &&
    (!verifyModel || verificationResult.requestedModel === verifyModel)
      ? verificationResult
      : persistedRecord
        ? {
            verified: persistedRecord.verified,
            instanceId: row.instanceId,
            requestedModel: verifyModel,
            elapsedMs: persistedRecord.elapsed_ms,
            responsePreview: null,
            sessionDeleted: persistedRecord.session_deleted ?? null,
            errorCode: persistedRecord.error_code ?? null,
            diagnostic: persistedRecord.diagnostic ?? null,
            checkedAt: persistedRecord.checked_at,
          }
        : null;
  const nonEphemeralWarning =
    !row.capabilities.supports_ephemeral_session &&
    !row.capabilities.supports_native_session_delete;

  return (
    <div className="mt-4 border-t border-theme-card-border/60 pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h4 className="text-label-caps uppercase text-on-surface-variant">
            验证此账号与模型
          </h4>
          <p className="mt-0.5 text-label-caps text-on-surface-variant">
            仅在手动点击时发送一条严格禁用工具调用的最小 OneShot 请求（Reply
            with exactly OK.）并自动清理。
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {modelOptions.length > 0 ? (
            <div className="min-w-48">
              <SimpleSelect
                ariaLabel="选择验证模型"
                disabled={busy || verifying || !row.enabled}
                onChange={(value) =>
                  setState({ instanceId: row.instanceId, model: value })
                }
                options={modelOptions}
                placeholder="选择待验证模型"
                size="sm"
                value={verifyModel}
              />
            </div>
          ) : null}
          <Button
            disabled={
              busy || verifying || !row.enabled || verifyModel.length === 0
            }
            onClick={() => onVerifyModel(verifyModel)}
            size="sm"
            variant="outline"
          >
            {verifying ? (
              <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
            ) : (
              <Play aria-hidden className="mr-1.5 size-4" />
            )}
            验证模型
          </Button>
        </div>
      </div>

      {!row.enabled ? (
        <p className="mt-2 text-label-caps text-on-surface-variant">
          账号已停用，请先启用后再验证模型可用性。
        </p>
      ) : modelOptions.length === 0 ? (
        <p className="mt-2 text-label-caps text-on-surface-variant">
          请先通过探活发现模型、配置默认模型或新增自定义补充模型。
        </p>
      ) : null}

      {nonEphemeralWarning ? (
        <div className="mt-2 flex items-start gap-2 rounded-xl border border-status-update/30 bg-status-update/10 px-3 py-2 text-label-caps text-status-update">
          <AlertTriangle aria-hidden className="mt-0.5 size-3.5 shrink-0" />
          <span>
            当前驱动不支持临时会话隔离或自动删除历史；触发手动验证后，原厂对话历史中可能保留
            1 条短测试会话。
          </span>
        </div>
      ) : null}

      {verifyTask ? (
        <div className="mt-2 flex items-center gap-2 rounded-xl border border-primary/30 bg-primary/10 px-3 py-1.5 text-body-sm text-primary">
          <Loader2 aria-hidden className="size-3.5 animate-spin" />
          <span>后台实测：{formatTaskStageSummary(verifyTask)}</span>
        </div>
      ) : null}

      {!verifyTask && displayedResult ? (
        <div className="mt-2 rounded-xl border border-theme-card-border/70 bg-theme-control/40 px-3 py-2 text-body-sm">
          <div className="flex flex-wrap items-center gap-2">
            <Badge tone={displayedResult.verified ? "create" : "remove"}>
              {displayedResult.verified ? "实测通过" : "实测失败"}
            </Badge>
            <span className="font-mono text-label-caps text-on-surface">
              {displayedResult.requestedModel}
            </span>
            <span className="text-label-caps text-on-surface-variant">
              耗时 {displayedResult.elapsedMs} ms
            </span>
            {displayedResult.checkedAt ? (
              <span className="text-label-caps text-on-surface-variant">
                上次实测 {formatCheckedAt(displayedResult.checkedAt)}
              </span>
            ) : null}
            {displayedResult.sessionDeleted === true ? (
              <Badge tone="neutral">测试会话已自动删除</Badge>
            ) : displayedResult.sessionDeleted === false ? (
              <Badge tone="update">原厂历史可能保留</Badge>
            ) : null}
          </div>
          {displayedResult.responsePreview ? (
            <p className="mt-1.5 font-mono text-label-caps text-on-surface">
              响应预览：{displayedResult.responsePreview}
            </p>
          ) : null}
          {displayedResult.errorCode || displayedResult.diagnostic ? (
            <p className="mt-1.5 text-label-caps text-status-remove">
              {displayedResult.errorCode
                ? `[${displayedResult.errorCode}] `
                : ""}
              {displayedResult.diagnostic ?? ""}
            </p>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
