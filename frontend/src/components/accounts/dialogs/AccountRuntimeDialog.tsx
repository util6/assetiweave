import { Cpu } from "lucide-react";
import { useState } from "react";

import { DialogFrame } from "../../foundation/DialogFrame";
import { PillTabs, type PillTabItem } from "../../common/PillTabs";
import { Button } from "../../ui/button";
import type {
  ProviderEnvVarInput,
  ProviderRuntimeParamsInput,
} from "../../../types/agentProviders";
import type { AccountRow } from "../accountsModel";
import { AccountEnvVarsPanel } from "../panels/AccountEnvVarsPanel";
import { AccountLaunchParamsPanel } from "../panels/AccountLaunchParamsPanel";

type RuntimeDialogTab = "params" | "env";

const TABS: PillTabItem<RuntimeDialogTab>[] = [
  { id: "params", label: "运行参数" },
  { id: "env", label: "环境变量" },
];

export interface AccountRuntimeDialogProps {
  busy: boolean;
  onClose: () => void;
  onSaveAndProbe: (input: ProviderRuntimeParamsInput) => void;
  onSaveEnvVars: (vars: ProviderEnvVarInput[]) => void;
  onSaveRuntimeParams: (input: ProviderRuntimeParamsInput) => void;
  row: AccountRow;
}

/**
 * 「运行参数与环境变量」弹窗：可执行路径覆盖、附加启动参数、驱动专有参数、
 * 只读命令预览与 `0600` 敏感环境变量。
 */
export function AccountRuntimeDialog({
  busy,
  onClose,
  onSaveAndProbe,
  onSaveEnvVars,
  onSaveRuntimeParams,
  row,
}: AccountRuntimeDialogProps) {
  const [tab, setTab] = useState<RuntimeDialogTab>("params");

  return (
    <DialogFrame
      closeLabel="关闭弹窗"
      description={`${row.displayName} · 实例级启动参数与 0600 敏感环境变量`}
      footer={
        <Button onClick={onClose} type="button" variant="outline">
          关闭
        </Button>
      }
      icon={<Cpu size={18} />}
      onClose={onClose}
      size="xl"
      title="运行参数与环境变量"
    >
      <div className="flex min-w-0 flex-col gap-3">
        <PillTabs<RuntimeDialogTab>
          activeId={tab}
          ariaLabel="运行参数与环境变量切换"
          items={TABS}
          onSelect={(id) => setTab(id)}
          size="sm"
        />
        {tab === "params" ? (
          <AccountLaunchParamsPanel
            busy={busy}
            onSave={onSaveRuntimeParams}
            onSaveAndProbe={onSaveAndProbe}
            row={row}
          />
        ) : (
          <AccountEnvVarsPanel busy={busy} onSave={onSaveEnvVars} row={row} />
        )}
      </div>
    </DialogFrame>
  );
}
