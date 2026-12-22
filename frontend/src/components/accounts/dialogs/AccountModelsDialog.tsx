import { Sparkles } from "lucide-react";

import { DialogFrame } from "../../foundation/DialogFrame";
import { Button } from "../../ui/button";
import type {
  ModelVerificationResult,
  ProviderCustomModelInput,
  ProviderModelPreference,
} from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import type { AccountRow } from "../accountsModel";
import { AccountModelManagerPanel } from "../panels/AccountModelManagerPanel";

export interface AccountModelsDialogProps {
  activeProbeTask: TaskView | null;
  busy: boolean;
  onClose: () => void;
  onProbe: () => void;
  onSaveCustomModels: (models: ProviderCustomModelInput[]) => void;
  onSavePreferences: (preferences: ProviderModelPreference[]) => void;
  onSetDefaultModel: (slug: string) => void;
  onVerifyModel: (model: string) => void;
  probing: boolean;
  row: AccountRow;
  verificationResult: ModelVerificationResult | null;
  verifyTask: TaskView | null;
  verifying: boolean;
}

/**
 * 「模型管理与验证」弹窗：单一职责，只回答「这把钥匙现在能跑哪些模型、默认是哪个」。
 *
 * 可用模型永远来自探活真值；未探活时给空态与一键探活引导，绝不用静态假列表充数。
 */
export function AccountModelsDialog({
  activeProbeTask,
  busy,
  onClose,
  onProbe,
  onSaveCustomModels,
  onSavePreferences,
  onSetDefaultModel,
  onVerifyModel,
  probing,
  row,
  verificationResult,
  verifyTask,
  verifying,
}: AccountModelsDialogProps) {
  return (
    <DialogFrame
      closeLabel="关闭弹窗"
      description={`${row.displayName} · 探活真值模型清单、默认模型与手动实测`}
      footer={
        <Button onClick={onClose} type="button" variant="default">
          关闭
        </Button>
      }
      icon={<Sparkles size={18} />}
      onClose={onClose}
      size="xl"
      title="模型管理与验证"
    >
      <AccountModelManagerPanel
        activeProbeTask={activeProbeTask}
        busy={busy}
        onProbe={onProbe}
        onSaveCustomModels={onSaveCustomModels}
        onSavePreferences={onSavePreferences}
        onSetDefaultModel={onSetDefaultModel}
        onVerifyModel={onVerifyModel}
        probing={probing}
        row={row}
        verificationResult={verificationResult}
        verifyTask={verifyTask}
        verifying={verifying}
      />
    </DialogFrame>
  );
}
