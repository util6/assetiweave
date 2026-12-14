import { Loader2 } from "lucide-react";

import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { abbreviateHomePath } from "../../../utils/path";
import type { TaskView } from "../../../types/taskCenter";
import { formatTaskStageSummary } from "../../runtime/useProviderTaskProgress";
import { healthLabel, healthTone } from "../../runtime/runtimeModel";
import { authMethodLabel, type AccountRow } from "../accountsModel";

function AccountFact({ label, value }: { label: string; value: string | null }) {
  return (
    <div className="flex min-w-0 items-baseline gap-2">
      <dt className="w-24 shrink-0 text-on-surface-variant">{label}</dt>
      <dd className="min-w-0 flex-1">
        <TruncatedText className="font-mono text-label-caps">
          {value ?? "—"}
        </TruncatedText>
      </dd>
    </div>
  );
}

/**
 * 账号概要：健康 / 目录策略 / 认证方式 / 受管与共享目录等**只读**事实。
 *
 * 本机默认槽位是这台机器该引擎唯一的原生凭据位：控制面会拒绝删除它，
 * 这里只如实说明，绝不假装删除可行。
 */
export function AccountOverviewPanel({
  activeTask,
  row,
}: {
  activeTask: TaskView | null;
  row: AccountRow;
}) {
  return (
    <Panel className="shrink-0" padding="md">
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <TruncatedText className="text-body-md font-semibold text-on-surface">
          {row.displayName}
        </TruncatedText>
        <Badge tone={healthTone(row.state)}>{healthLabel(row.state)}</Badge>
        {row.isDefaultForDriver ? (
          <Badge tone="create">默认账号</Badge>
        ) : null}
        {row.planLabel ? <Badge tone="neutral">{row.planLabel}</Badge> : null}
        <Badge tone={row.isNativeSlot ? "primary" : "neutral"}>
          {row.isNativeSlot ? "本机槽位" : "受管账号"}
        </Badge>
        <Badge tone="neutral">{authMethodLabel(row.authMethod)}</Badge>
        {!row.enabled ? <Badge tone="neutral">已停用</Badge> : null}
      </div>

      <dl className="mt-3 grid gap-1.5 text-body-sm">
        <AccountFact label="账号标识" value={row.accountIdentifier ?? "未登记"} />
        <AccountFact
          label="受管目录"
          value={row.isolatedDir ? abbreviateHomePath(row.isolatedDir) : null}
        />
        <AccountFact
          label="共享原厂目录"
          value={row.sharedHomeDir ? abbreviateHomePath(row.sharedHomeDir) : null}
        />
        <AccountFact label="导入来源" value={row.importSource ?? null} />
        <AccountFact label="区域" value={row.region ?? null} />
        <AccountFact label="运行时版本" value={row.runtimeVersion ?? null} />
        <AccountFact label="上次检查" value={row.checkedAt ?? null} />
      </dl>

      {row.isNativeSlot ? (
        <p className="mt-2 text-label-caps text-on-surface-variant">
          本机默认槽位是这台机器该引擎唯一的原生凭据位，不可删除；需要让位时请先停用。
        </p>
      ) : null}

      {activeTask ? (
        <div className="mt-3 rounded-xl border border-primary/30 bg-primary/10 px-3 py-2">
          <div className="flex items-center gap-2 text-body-sm font-medium text-primary">
            <Loader2 aria-hidden className="size-4 animate-spin" />
            <span>后台任务：{formatTaskStageSummary(activeTask)}</span>
          </div>
        </div>
      ) : null}

      {row.message ? (
        <p className="mt-3 rounded-xl border border-status-update/30 bg-status-update/10 px-3 py-2 text-body-sm text-status-update">
          {row.message}
        </p>
      ) : null}

      {row.errorCode ? (
        <p className="mt-2 text-label-caps text-status-remove">
          诊断码：{row.errorCode}
        </p>
      ) : null}
    </Panel>
  );
}
