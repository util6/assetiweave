import { invoke } from "@tauri-apps/api/core";
import type {
  CapabilityRunDetail,
  CapabilityRunRecord,
  RunListParams,
} from "../types/orchestration";
import { isTauriRuntime } from "./runtime";

const DESKTOP_REQUIRED =
  "Orchestration controls are available only in the AssetIWeave desktop application.";

function requireDesktop(): void {
  if (!isTauriRuntime()) {
    throw new Error(DESKTOP_REQUIRED);
  }
}

export async function listOrchestrationRuns(
  params: RunListParams = {},
): Promise<CapabilityRunRecord[]> {
  if (!isTauriRuntime()) {
    return [];
  }
  return await invoke<CapabilityRunRecord[]>("list_orchestration_runs", {
    params: {
      capabilityId: params.capabilityId ?? null,
      status: params.status ?? null,
      limit: params.limit ?? null,
      offset: params.offset ?? null,
    },
  });
}

export async function getOrchestrationRun(
  runId: string,
): Promise<CapabilityRunDetail | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  const detail = await invoke<CapabilityRunDetail | null>(
    "get_orchestration_run",
    {
      params: { runId },
    },
  );
  return detail ?? null;
}

export async function cancelOrchestrationRun(
  runId: string,
): Promise<CapabilityRunRecord> {
  requireDesktop();
  return await invoke<CapabilityRunRecord>("cancel_orchestration_run", {
    params: { runId },
  });
}
