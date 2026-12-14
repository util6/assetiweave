/**
 * 「模型实测」后台任务的纯解析与键命名（工单 427 落地，工单 431 抽出，工单 428 复用）。
 *
 * 验证是**手动触发**的后台长任务：提交后静默，终态才由左下角任务气泡与这里的解析器
 * 还原成 `ModelVerificationResult`。解析只认终态任务里的结构化结果，绝不把「任务还在跑」
 * 误读成「实测失败」。
 *
 * 放在 `components/common` 这一层，是因为「账号」域与「AI 业务绑定」域都要用同一份解析，
 * 而域之间互不依赖 —— 只能共同上提到下层，绝不允许其中一边反向 import 另一边。
 */
import type { ModelVerificationResult } from "../../types/agentProviders";
import type { TaskView } from "../../types/taskCenter";

/** 把任意抛出物收敛成一句可展示给用户的话。 */
export function toMessage(cause: unknown): string {
  if (typeof cause === "string") return cause;
  if (cause instanceof Error) return cause.message;
  return "操作失败，请稍后重试。";
}

/** 实测任务的忙碌锁键：按实例命名空间化。 */
export function verifyKey(instanceId: string): string {
  return `verify:${instanceId}`;
}

export function readVerifyTaskMeta(task: TaskView): {
  action?: string;
  instanceId?: string;
  model?: string;
} {
  const fromRoot = task.metadata as Record<string, unknown> | undefined;
  const fromStage = task.stages?.find((stage) => stage.metadata)?.metadata as
    Record<string, unknown> | undefined;
  const raw = fromRoot ?? fromStage ?? {};
  return {
    action: typeof raw.action === "string" ? raw.action : undefined,
    instanceId: typeof raw.instanceId === "string" ? raw.instanceId : undefined,
    model: typeof raw.model === "string" ? raw.model : undefined,
  };
}

/** 从终态任务还原实测结论；任务不属于该实例或仍在运行时返回 `null`。 */
export function parseVerificationResult(
  task: TaskView,
  instanceId: string,
): ModelVerificationResult | null {
  const result = task.result as Record<string, unknown> | undefined;
  if (
    result &&
    typeof result.verified === "boolean" &&
    result.instanceId === instanceId &&
    typeof result.requestedModel === "string"
  ) {
    return {
      verified: result.verified,
      instanceId: result.instanceId,
      requestedModel: result.requestedModel,
      elapsedMs: typeof result.elapsedMs === "number" ? result.elapsedMs : 0,
      responsePreview:
        typeof result.responsePreview === "string"
          ? result.responsePreview
          : null,
      sessionDeleted:
        typeof result.sessionDeleted === "boolean"
          ? result.sessionDeleted
          : null,
      errorCode: typeof result.errorCode === "string" ? result.errorCode : null,
      diagnostic:
        typeof result.diagnostic === "string" ? result.diagnostic : null,
    };
  }
  const meta = readVerifyTaskMeta(task);
  if (
    meta.action === "verify_model" &&
    meta.instanceId === instanceId &&
    task.state === "failed"
  ) {
    return {
      verified: false,
      instanceId,
      requestedModel: meta.model ?? "",
      elapsedMs: 0,
      responsePreview: null,
      sessionDeleted: null,
      errorCode: task.failures?.[0]?.code ?? "verification_failed",
      diagnostic:
        task.errorSummary ??
        task.error_summary ??
        task.failures?.[0]?.message ??
        "模型实测失败。",
    };
  }
  return null;
}
