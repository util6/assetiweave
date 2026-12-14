import { Info, Trash2 } from "lucide-react";
import { useMemo } from "react";

import { DialogFrame } from "../../foundation/DialogFrame";
import { Button } from "../../ui/button";
import type { AccountUsageSource } from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import type { UpdateProviderInstanceInput } from "../../../types/agentProviders";
import type { AccountRow } from "../accountsModel";
import { AccountIdentityPanel } from "../AccountIdentityPanel";
import { AccountQuotaPanel } from "../quota/AccountQuotaPanel";
import { AccountBoundSlotsPanel } from "./AccountBoundSlotsPanel";
import { AccountOverviewPanel } from "./AccountOverviewPanel";

export interface AccountInfoDialogProps {
  activeTask: TaskView | null;
  busy: boolean;
  onClose: () => void;
  onRefreshQuota: () => void;
  onRequestDelete: () => void;
  onSaveIdentity: (input: UpdateProviderInstanceInput) => void;
  quotaRefreshing: boolean;
  row: AccountRow;
  usage: AccountUsageSource | null;
}

/**
 * 「账号信息与绑定」弹窗：身份与职责编辑、受管/共享目录只读事实、配额全景、
 * 当前账号承载的 AI 业务槽位，以及带二次确认的删除受管账号入口。
 */
export function AccountInfoDialog({
  activeTask,
  busy,
  onClose,
  onRefreshQuota,
  onRequestDelete,
  onSaveIdentity,
  quotaRefreshing,
  row,
  usage,
}: AccountInfoDialogProps) {
  const locked = busy || Boolean(activeTask);
  // 倒计时按分钟粒度展示即可：整页不需要为秒级跳动付出重渲染成本。
  const now = useMemo(() => new Date(), [activeTask, usage]);

  return (
    <DialogFrame
      closeLabel="关闭弹窗"
      description={`${row.displayName} · 账号资产、只读目录事实与 AI 业务槽位`}
      footer={
        <>
          <Button
            disabled={locked || row.isNativeSlot}
            onClick={onRequestDelete}
            type="button"
            variant="destructive"
          >
            <Trash2 aria-hidden className="mr-1.5 size-4" />
            删除受管账号
          </Button>
          <Button onClick={onClose} type="button" variant="outline">
            关闭
          </Button>
        </>
      }
      icon={<Info size={18} />}
      onClose={onClose}
      size="xl"
      title="账号信息与绑定"
    >
      <div className="flex min-w-0 flex-col gap-3">
        <AccountOverviewPanel activeTask={activeTask} row={row} />

        <AccountQuotaPanel
          busy={locked}
          now={now}
          onRefresh={onRefreshQuota}
          refreshing={quotaRefreshing}
          source={usage}
        />

        <AccountIdentityPanel busy={locked} onSave={onSaveIdentity} row={row} />

        <AccountBoundSlotsPanel instanceId={row.instanceId} />
      </div>
    </DialogFrame>
  );
}
