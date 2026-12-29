export type OrchestrationRunStatus =
  | "queued"
  | "running"
  | "awaiting_gate"
  | "succeeded"
  | "failed"
  | "cancelled";

export type OrchestrationRunTriggerKind =
  | "manual"
  | "cli"
  | "automation"
  | "internal";

export type OrchestrationRunTaskStatus =
  | "pending"
  | "running"
  | "succeeded"
  | "failed"
  | "skipped"
  | "cancelled";

export type OrchestrationGateStatus =
  | "pending"
  | "approved"
  | "rejected"
  | "expired";

export interface CapabilityRunRecord {
  id: string;
  capabilityId: string;
  status: OrchestrationRunStatus;
  triggerKind: OrchestrationRunTriggerKind;
  providerInstanceId?: string | null;
  modelId?: string | null;
  summaryJson: Record<string, unknown>;
  errorCode?: string | null;
  errorMessage?: string | null;
  createdAt: string;
  updatedAt: string;
  finishedAt?: string | null;
}

export interface CapabilityRunTaskRecord {
  id: string;
  runId: string;
  taskKey: string;
  ordinal: number;
  status: OrchestrationRunTaskStatus;
  cursorJson?: Record<string, unknown> | null;
  payloadJson: Record<string, unknown>;
  errorCode?: string | null;
  errorMessage?: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface CapabilityRunAttemptRecord {
  id: string;
  runId: string;
  taskId?: string | null;
  attemptNo: number;
  providerInstanceId?: string | null;
  modelId?: string | null;
  structuredOutputMode?: string | null;
  stopReason?: string | null;
  repairCount: number;
  elapsedMs?: number | null;
  usageJson?: Record<string, unknown> | null;
  errorCode?: string | null;
  errorMessage?: string | null;
  createdAt: string;
}

export interface CapabilityRunGateRecord {
  id: string;
  runId: string;
  taskId?: string | null;
  gateKind: string;
  status: OrchestrationGateStatus;
  proposalJson: Record<string, unknown>;
  decisionNote?: string | null;
  idempotencyKey: string;
  decidedAt?: string | null;
  createdAt: string;
}

export interface CapabilityRunDetail {
  run: CapabilityRunRecord;
  tasks: CapabilityRunTaskRecord[];
  attempts: CapabilityRunAttemptRecord[];
  gates: CapabilityRunGateRecord[];
}

export interface RunListParams {
  capabilityId?: string | null;
  status?: OrchestrationRunStatus | null;
  limit?: number | null;
  offset?: number | null;
}
