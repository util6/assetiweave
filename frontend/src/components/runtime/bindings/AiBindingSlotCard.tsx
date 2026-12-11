/**
 * 「AI 业务绑定」里单个业务槽位的行卡片（Issue 407）。
 *
 * 展示契约全部来自后端读模型：必需能力胶囊、候选实例（含置灰原因）、绑定失效告警。
 * 这里**不推理**任何驱动名——置灰原因只读 `missingCapabilities` / `unconfirmed` /
 * `enabled` / `available`，因此「尚未探活确认能力」与「实测不支持」天然可区分。
 */
import { AlertTriangle, Info, RefreshCw } from "lucide-react";
import { Badge } from "@/components/foundation/Badge";
import { Panel } from "@/components/foundation/Panel";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import { Button } from "@/components/ui/button";
import { SimpleSelect, type SelectOption } from "@/components/ui/select";
import { probeStateLabel, probeStateTone } from "../capabilityMatrix";
import {
  AI_BUSINESS_SLOTS,
  FOLLOW_DEFAULT_MODEL,
  WORKLOAD_CLASS_LABELS,
  candidateDisabledReason,
  capabilityLabel,
  capabilityLabels,
  repairMessage,
  repairReasonLabel,
  slotNeedsRepair,
  type AiBindingCandidateView,
  type AiBindingSlotView,
  type AiBusinessSlotId,
} from "../../../store/settings/aiBindings";

const UNBOUND_OPTION = "__unbound__";

export interface AiBindingSlotCardProps {
  slot: AiBindingSlotView;
  externalNotice?: string | null;
  highlighted?: boolean;
  onSelectInstance: (slotId: AiBusinessSlotId, instanceId: string) => void;
  onSelectModel: (slotId: AiBusinessSlotId, modelId: string | null) => void;
  onReprobe: (instanceId: string) => void;
  /** 双向深链：跳到一级「账号」工作区并定位到目标账号实例。 */
  onOpenAccount?: (instanceId: string) => void;
}

function slotMeta(slotId: string) {
  return AI_BUSINESS_SLOTS.find((meta) => meta.id === slotId);
}

function instanceOptions(slot: AiBindingSlotView): SelectOption<string>[] {
  const options: SelectOption<string>[] = [
    { value: UNBOUND_OPTION, label: "未绑定" },
  ];
  for (const candidate of slot.candidates) {
    const reason = candidateDisabledReason(candidate);
    options.push({
      value: candidate.instanceId,
      disabled: !candidate.selectable,
      label: (
        <span className="flex min-w-0 flex-col">
          <TruncatedText className="text-body-sm text-on-surface">
            {candidate.displayName}
          </TruncatedText>
          {reason ? (
            <TruncatedText className="text-label-caps text-on-surface-variant">
              {reason}
            </TruncatedText>
          ) : null}
        </span>
      ),
    });
  }
  return options;
}

function modelOptions(candidate: AiBindingCandidateView | undefined) {
  const options: SelectOption<string>[] = [
    {
      value: FOLLOW_DEFAULT_MODEL,
      label: candidate?.defaultModel
        ? `跟随实例默认模型（${candidate.defaultModel}）`
        : "跟随实例默认模型",
    },
  ];
  for (const model of candidate?.models ?? []) {
    options.push({
      value: model.slug,
      label: model.isDefault ? `${model.name}（默认）` : model.name,
    });
  }
  return options;
}

export function AiBindingSlotCard({
  slot,
  externalNotice = null,
  highlighted = false,
  onSelectInstance,
  onSelectModel,
  onReprobe,
  onOpenAccount,
}: AiBindingSlotCardProps) {
  const meta = slotMeta(slot.slot);
  const needsRepair = slotNeedsRepair(slot);
  const boundCandidate = slot.candidates.find(
    (candidate) => candidate.instanceId === slot.providerInstanceId,
  );
  const instanceValue = slot.providerInstanceId ?? UNBOUND_OPTION;
  const modelValue = slot.modelId ?? FOLLOW_DEFAULT_MODEL;
  const classLabel =
    WORKLOAD_CLASS_LABELS[slot.workloadClass] ?? slot.workloadClass;

  return (
    <Panel
      className={
        highlighted
          ? "border-primary/60 ring-2 ring-primary-strong/35"
          : undefined
      }
      data-slot-id={slot.slot}
      padding="md"
      variant={needsRepair ? "muted" : "default"}
    >
      <div className="flex flex-col gap-3">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex min-w-0 flex-col gap-1">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-title-sm font-semibold text-on-surface">
                {meta?.label ?? slot.slot}
              </span>
              <Badge tone="neutral">{classLabel}</Badge>
              {needsRepair ? (
                <Badge tone="conflict">
                  绑定需修复 · {repairReasonLabel(slot.repairReason!)}
                </Badge>
              ) : (
                <Badge tone="create">绑定就绪</Badge>
              )}
            </div>
            <p className="text-body-sm text-on-surface-variant">
              {meta?.description ?? slot.slot}
            </p>
          </div>
          {boundCandidate ? (
            <Badge tone={probeStateTone(boundCandidate.probeState)}>
              {probeStateLabel(boundCandidate.probeState)}
            </Badge>
          ) : null}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <span className="text-label-caps uppercase text-on-surface-variant">
            必需能力
          </span>
          {slot.requiredCapabilities.length === 0 ? (
            <Badge tone="neutral">无硬性要求</Badge>
          ) : (
            slot.requiredCapabilities.map((capability) => (
              <Badge key={capability} tone="primary">
                {capabilityLabel(capability)}
              </Badge>
            ))
          )}
        </div>

        {needsRepair ? (
          <div
            className="flex flex-wrap items-start gap-2 rounded-xl border border-status-conflict/35 bg-status-conflict/10 px-3 py-2"
            role="alert"
          >
            <AlertTriangle className="mt-0.5 size-4 shrink-0 text-status-conflict" />
            <div className="flex min-w-0 flex-col gap-1">
              <span className="text-body-sm font-semibold text-status-conflict">
                绑定需修复
              </span>
              <span className="text-body-sm text-on-surface-variant">
                {repairMessage(slot)}
              </span>
              {slot.missingCapabilities.length > 0 ? (
                <span className="text-body-sm text-on-surface-variant">
                  缺失能力：
                  {capabilityLabels(slot.missingCapabilities).join("、")}
                </span>
              ) : null}
            </div>
          </div>
        ) : null}

        {externalNotice ? (
          <Panel
            className="flex items-start gap-2 text-body-sm text-on-surface-variant"
            padding="sm"
            variant="inset"
          >
            <Info className="mt-0.5 size-4 shrink-0 text-on-surface-variant" />
            <span>{externalNotice}</span>
          </Panel>
        ) : null}

        <div className="grid gap-3 md:grid-cols-2">
          <label className="flex min-w-0 flex-col gap-1">
            <span className="text-label-caps uppercase text-on-surface-variant">
              运行时实例
            </span>
            <SimpleSelect<string>
              ariaLabel={`${meta?.label ?? slot.slot} 运行时实例`}
              onChange={(value) =>
                onSelectInstance(
                  slot.slot,
                  value === UNBOUND_OPTION ? "" : value,
                )
              }
              options={instanceOptions(slot)}
              value={instanceValue}
            />
          </label>
          <label className="flex min-w-0 flex-col gap-1">
            <span className="text-label-caps uppercase text-on-surface-variant">
              目标模型
            </span>
            <SimpleSelect<string>
              ariaLabel={`${meta?.label ?? slot.slot} 目标模型`}
              disabled={!boundCandidate}
              onChange={(value) =>
                onSelectModel(
                  slot.slot,
                  value === FOLLOW_DEFAULT_MODEL ? null : value,
                )
              }
              options={modelOptions(boundCandidate)}
              value={modelValue}
            />
          </label>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-body-sm text-on-surface-variant">
            {boundCandidate
              ? `当前绑定：${boundCandidate.displayName}`
              : "尚未绑定任何运行时实例"}
          </span>
          <Button
            disabled={!boundCandidate}
            onClick={() =>
              boundCandidate && onReprobe(boundCandidate.instanceId)
            }
            size="sm"
            variant="outline"
          >
            <RefreshCw className="size-3.5" />
            重新探活
          </Button>
          {onOpenAccount && slot.providerInstanceId ? (
            <Button
              onClick={() => onOpenAccount(slot.providerInstanceId!)}
              size="sm"
              variant="ghost"
            >
              在「账号」中查看
            </Button>
          ) : null}
        </div>
      </div>
    </Panel>
  );
}
