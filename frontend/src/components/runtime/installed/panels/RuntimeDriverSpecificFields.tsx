import { Input } from "../../../ui/input";
import { SimpleSelect } from "../../../ui/select";
import type { ProviderRuntimeRow } from "../../../../types/agentProviders";
import { isFirstPartyDriver } from "../../runtimeModel";
import { RuntimeParamsField } from "./RuntimeParamsField";

export type CompactIdle = "off" | "auto" | "aggressive";
export type Distribution = "auto" | "binary" | "npx" | "uvx";
export type AcpSource = "registry" | "command";

/** 运行参数区的可编辑草稿（一切以字符串表示，保存时再收敛成契约类型）。 */
export interface LaunchDraft {
  binaryOverridePath: string;
  launchArgsText: string;
  defaultModel: string;
  autoCompactAfter: string;
  compactIdleThreads: CompactIdle;
  gcpProject: string;
  gcpLocation: string;
  acpSource: AcpSource;
  registryAgentId: string;
  localCommand: string;
  distributionPreference: Distribution;
  authMethod: string;
}

function configString(row: ProviderRuntimeRow, key: string): string {
  const value = row.driverConfig?.[key];
  return typeof value === "string" ? value : "";
}

export function isClaudeRow(row: ProviderRuntimeRow): boolean {
  return row.driver === "claude";
}

export function isAntigravityRow(row: ProviderRuntimeRow): boolean {
  return row.driver === "antigravity";
}

/** 通用 ACP：含 OpenCode（实例是 generic_acp、台账具名）与市场包。 */
export function isAcpRow(row: ProviderRuntimeRow): boolean {
  return (
    row.driver === "generic_acp" ||
    row.driver === "opencode" ||
    !isFirstPartyDriver(row.driver)
  );
}

export function parseLaunchArgs(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

export function launchDraftFromRow(row: ProviderRuntimeRow): LaunchDraft {
  const compact = row.driverConfig?.autoCompactAfter;
  const idle = row.driverConfig?.compactIdleThreads;
  const preference = row.driverConfig?.distributionPreference;
  return {
    binaryOverridePath: row.binaryOverridePath ?? "",
    launchArgsText: row.launchArgs.join("\n"),
    defaultModel: row.defaultModel ?? "",
    autoCompactAfter:
      typeof compact === "number" || typeof compact === "string"
        ? String(compact)
        : "",
    compactIdleThreads: (idle === "auto" || idle === "aggressive"
      ? idle
      : "off") as CompactIdle,
    gcpProject: configString(row, "gcp_project"),
    gcpLocation: configString(row, "gcp_location"),
    acpSource: configString(row, "command") ? "command" : "registry",
    registryAgentId: configString(row, "agent"),
    localCommand: configString(row, "command"),
    distributionPreference: (preference === "binary" ||
    preference === "npx" ||
    preference === "uvx"
      ? preference
      : "auto") as Distribution,
    authMethod: configString(row, "authMethod"),
  };
}

/**
 * 驱动专属项 → `driver_config` 浅合并载荷。
 *
 * 命名风格刻意不统一（与 Rust 三个既有解析器对齐）：
 * - Claude：`camelCase`（`autoCompactAfter` / `compactIdleThreads`）
 * - Antigravity：手写 `snake_case`（`gcp_project` / `gcp_location`）
 * - 通用 ACP：`camelCase` 且 `deny_unknown_fields`（必须先声明字段）
 */
export function driverConfigPayload(
  row: ProviderRuntimeRow,
  draft: LaunchDraft,
): Record<string, unknown> | null {
  if (isClaudeRow(row)) {
    const threshold = draft.autoCompactAfter.trim();
    return {
      autoCompactAfter: threshold ? Number(threshold) : null,
      compactIdleThreads: draft.compactIdleThreads,
    };
  }
  if (isAntigravityRow(row)) {
    return {
      gcp_project: draft.gcpProject.trim(),
      gcp_location: draft.gcpLocation.trim(),
    };
  }
  if (isAcpRow(row)) {
    return {
      agent: draft.acpSource === "registry" ? draft.registryAgentId.trim() : null,
      command: draft.acpSource === "command" ? draft.localCommand.trim() : null,
      distributionPreference: draft.distributionPreference,
      authMethod: draft.authMethod.trim(),
    };
  }
  return null;
}

/** 驱动专属运行项区块：按 driver 分派，互不重叠。 */
export function RuntimeDriverSpecificFields({
  disabled,
  draft,
  patch,
  persisted,
  row,
}: {
  disabled: boolean;
  draft: LaunchDraft;
  patch: (next: Partial<LaunchDraft>) => void;
  persisted: LaunchDraft;
  row: ProviderRuntimeRow;
}) {
  if (isClaudeRow(row)) {
    return (
      <>
        <RuntimeParamsField
          dirty={draft.autoCompactAfter !== persisted.autoCompactAfter}
          disabled={disabled}
          hint="100,000 – 1,000,000 tokens；留空使用 Claude 默认（auto）"
          id="runtime-auto-compact"
          label="自动压缩阈值"
          onReset={() => patch({ autoCompactAfter: persisted.autoCompactAfter })}
        >
          <Input
            disabled={disabled}
            id="runtime-auto-compact"
            max={1_000_000}
            min={100_000}
            onChange={(event) =>
              patch({ autoCompactAfter: event.target.value })
            }
            placeholder="auto"
            step={10_000}
            type="number"
            value={draft.autoCompactAfter}
          />
        </RuntimeParamsField>
        <RuntimeParamsField
          dirty={draft.compactIdleThreads !== persisted.compactIdleThreads}
          disabled={disabled}
          hint="空闲会话压缩策略（off = 保持现状）"
          id="runtime-compact-idle"
          label="空闲会话压缩"
          onReset={() =>
            patch({ compactIdleThreads: persisted.compactIdleThreads })
          }
        >
          <SimpleSelect<CompactIdle>
            disabled={disabled}
            onChange={(value) => patch({ compactIdleThreads: value })}
            options={[
              { value: "off", label: "off（不压缩）" },
              { value: "auto", label: "auto（按阈值）" },
              { value: "aggressive", label: "aggressive（积极）" },
            ]}
            value={draft.compactIdleThreads}
          />
        </RuntimeParamsField>
      </>
    );
  }

  if (isAntigravityRow(row)) {
    return (
      <>
        <RuntimeParamsField
          dirty={draft.gcpProject !== persisted.gcpProject}
          disabled={disabled}
          id="runtime-gcp-project"
          label="GCP project"
          onReset={() => patch({ gcpProject: persisted.gcpProject })}
        >
          <Input
            disabled={disabled}
            id="runtime-gcp-project"
            onChange={(event) => patch({ gcpProject: event.target.value })}
            placeholder="my-gcp-project"
            spellCheck={false}
            value={draft.gcpProject}
          />
        </RuntimeParamsField>
        <RuntimeParamsField
          dirty={draft.gcpLocation !== persisted.gcpLocation}
          disabled={disabled}
          id="runtime-gcp-location"
          label="GCP location"
          onReset={() => patch({ gcpLocation: persisted.gcpLocation })}
        >
          <Input
            disabled={disabled}
            id="runtime-gcp-location"
            onChange={(event) => patch({ gcpLocation: event.target.value })}
            placeholder="us-central1"
            spellCheck={false}
            value={draft.gcpLocation}
          />
        </RuntimeParamsField>
      </>
    );
  }

  if (isAcpRow(row)) {
    return (
      <>
        <RuntimeParamsField
          dirty={draft.acpSource !== persisted.acpSource}
          disabled={disabled}
          hint="注册表 = 由 ACP 注册表解析；本地命令 = 直接指定可执行文件"
          id="runtime-acp-source"
          label="ACP source"
          onReset={() => patch({ acpSource: persisted.acpSource })}
        >
          <SimpleSelect<AcpSource>
            disabled={disabled}
            onChange={(value) => patch({ acpSource: value })}
            options={[
              { value: "registry", label: "注册表（registry）" },
              { value: "command", label: "本地命令（local command）" },
            ]}
            value={draft.acpSource}
          />
        </RuntimeParamsField>
        {draft.acpSource === "registry" ? (
          <RuntimeParamsField
            dirty={draft.registryAgentId !== persisted.registryAgentId}
            disabled={disabled}
            id="runtime-registry-agent"
            label="Registry agent ID"
            onReset={() =>
              patch({ registryAgentId: persisted.registryAgentId })
            }
          >
            <Input
              disabled={disabled}
              id="runtime-registry-agent"
              onChange={(event) =>
                patch({ registryAgentId: event.target.value })
              }
              placeholder="例如：opencode"
              spellCheck={false}
              value={draft.registryAgentId}
            />
          </RuntimeParamsField>
        ) : (
          <RuntimeParamsField
            dirty={draft.localCommand !== persisted.localCommand}
            disabled={disabled}
            id="runtime-local-command"
            label="本地命令"
            onReset={() => patch({ localCommand: persisted.localCommand })}
          >
            <Input
              disabled={disabled}
              id="runtime-local-command"
              onChange={(event) => patch({ localCommand: event.target.value })}
              placeholder="/usr/local/bin/my-acp"
              spellCheck={false}
              value={draft.localCommand}
            />
          </RuntimeParamsField>
        )}
        <RuntimeParamsField
          dirty={
            draft.distributionPreference !== persisted.distributionPreference
          }
          disabled={disabled}
          id="runtime-distribution"
          label="分发偏好"
          onReset={() =>
            patch({
              distributionPreference: persisted.distributionPreference,
            })
          }
        >
          <SimpleSelect<Distribution>
            disabled={disabled}
            onChange={(value) => patch({ distributionPreference: value })}
            options={[
              { value: "auto", label: "auto（npx → uvx → binary）" },
              { value: "binary", label: "binary（预编译产物）" },
              { value: "npx", label: "npx（Node 包）" },
              { value: "uvx", label: "uvx（Python 包）" },
            ]}
            value={draft.distributionPreference}
          />
        </RuntimeParamsField>
        <RuntimeParamsField
          dirty={draft.authMethod !== persisted.authMethod}
          disabled={disabled}
          hint="作为 ASSETIWEAVE_ACP_AUTH_METHOD 传给子进程"
          id="runtime-auth-method"
          label="Authentication method"
          onReset={() => patch({ authMethod: persisted.authMethod })}
        >
          <Input
            disabled={disabled}
            id="runtime-auth-method"
            onChange={(event) => patch({ authMethod: event.target.value })}
            placeholder="oauth / api_key / cli"
            spellCheck={false}
            value={draft.authMethod}
          />
        </RuntimeParamsField>
      </>
    );
  }

  return null;
}
