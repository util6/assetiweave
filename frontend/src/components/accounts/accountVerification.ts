/**
 * 「模型管理与验证」弹窗的纯解析与键命名（工单 427 落地、工单 431 抽出）。
 *
 * 实测任务的解析实现已上提到 `components/common/verificationTask`（账号域与 AI 业务绑定域
 * 共用同一份），这里只保留账号域自己的探活锁键，并原样转发其余导出，避免两个域各留一份
 * 逐字重复的实现。
 */
export {
  parseVerificationResult,
  readVerifyTaskMeta,
  toMessage,
  verifyKey,
} from "../common/verificationTask";

export function probeKey(instanceId: string): string {
  return `probe:${instanceId}`;
}
