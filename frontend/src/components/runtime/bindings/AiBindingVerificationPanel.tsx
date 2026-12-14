/**
 * 「测试当前绑定」的触发区与结果呈现（工单 428）。
 *
 * 复用账号侧已有的实测编排与结果语义：耗时、确认回执、响应预览、错误码与诊断。
 * 对**未宣告原生无痕且不支持 `session/delete`** 的引擎，必须在点击之前就把「可能在该工具
 * 原生历史中留存 1 条极短测试记录」说清楚 —— 事后提示等于没提示。
 */
import { AlertTriangle, Loader2, Play } from "lucide-react";
import { Badge } from "@/components/foundation/Badge";
import { Button } from "@/components/ui/button";
import type { ModelVerificationResult } from "../../../types/agentProviders";
import type { AiBindingCandidateView } from "../../../store/settings/aiBindings";

export interface AiBindingVerificationPanelProps {
  boundCandidate: AiBindingCandidateView | undefined;
  busy: boolean;
  onVerify: () => void;
  result: ModelVerificationResult | null;
}

/** 该引擎既不声明原生无痕、也不支持 `session/delete` ⇒ 实测必然在原厂历史留痕。 */
export function leavesNativeTrace(
  candidate: AiBindingCandidateView | undefined,
): boolean {
  if (!candidate) return false;
  return (
    !candidate.supportsEphemeralSession &&
    !candidate.supportsNativeSessionDelete
  );
}

export function AiBindingVerificationPanel({
  boundCandidate,
  busy,
  onVerify,
  result,
}: AiBindingVerificationPanelProps) {
  if (!boundCandidate) return null;

  return (
    <div className="flex flex-col gap-2 border-t border-theme-card-border/60 pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-label-caps uppercase text-on-surface-variant">
          测试当前绑定
        </span>
        <Button
          disabled={busy || !boundCandidate.enabled}
          onClick={onVerify}
          size="sm"
          variant="outline"
        >
          {busy ? (
            <Loader2 aria-hidden className="size-3.5 animate-spin" />
          ) : (
            <Play aria-hidden className="size-3.5" />
          )}
          测试当前绑定
        </Button>
      </div>

      {!boundCandidate.enabled ? (
        <p className="text-label-caps text-on-surface-variant">
          账号已停用，请先启用后再实测。
        </p>
      ) : null}

      {leavesNativeTrace(boundCandidate) ? (
        <div className="flex items-start gap-2 rounded-xl border border-status-update/30 bg-status-update/10 px-3 py-2 text-label-caps text-status-update">
          <AlertTriangle aria-hidden className="mt-0.5 size-3.5 shrink-0" />
          <span>
            将发起一次轻量实测，可能在该工具原生历史中留存 1 条极短测试记录。
          </span>
        </div>
      ) : null}

      {busy ? (
        <div className="flex items-center gap-2 rounded-xl border border-primary/30 bg-primary/10 px-3 py-1.5 text-body-sm text-primary">
          <Loader2 aria-hidden className="size-3.5 animate-spin" />
          <span>后台实测进行中…</span>
        </div>
      ) : null}

      {!busy && result ? (
        <div className="rounded-xl border border-theme-card-border/70 bg-theme-control/40 px-3 py-2 text-body-sm">
          <div className="flex flex-wrap items-center gap-2">
            <Badge tone={result.verified ? "create" : "remove"}>
              {result.verified ? "实测通过" : "实测失败"}
            </Badge>
            <span className="font-mono text-label-caps text-on-surface">
              {result.requestedModel}
            </span>
            <span className="text-label-caps text-on-surface-variant">
              耗时 {result.elapsedMs} ms
            </span>
            {result.sessionDeleted === true ? (
              <Badge tone="neutral">测试会话已自动删除</Badge>
            ) : result.sessionDeleted === false ? (
              <Badge tone="update">原厂历史可能保留</Badge>
            ) : null}
          </div>
          {result.responsePreview ? (
            <p className="mt-1.5 font-mono text-label-caps text-on-surface">
              响应预览：{result.responsePreview}
            </p>
          ) : null}
          {result.errorCode || result.diagnostic ? (
            <p className="mt-1.5 text-label-caps text-status-remove">
              {result.errorCode ? `[${result.errorCode}] ` : ""}
              {result.diagnostic ?? ""}
            </p>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
