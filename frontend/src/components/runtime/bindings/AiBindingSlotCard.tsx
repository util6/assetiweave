/**
 * 「AI 业务绑定」里单个业务槽位的行卡片（Issue 407，工单 428 升级为分层净列表）。
 *
 * 展示契约全部来自后端读模型：必需能力胶囊、净列表候选、隐藏计数、绑定失效告警。
 * 这里**不推理**任何驱动名——准入结论只读后端给出的 `selectable`。
 *
 * 工单 428 的三条硬规则：
 * 1. 下拉**只**包含满足「已启用 && 已探活确认 && 连通可用 && 满足该槽位必需能力」的账号，
 *    被过滤的账号不塞灰项，改在控件下方以一行温和文案说明隐藏数量并给出探活深链。
 * 2. 已绑定的历史账号若失活，卡片维持显式「绑定需修复」告警，**绝不自动改绑**。
 * 3. 「测试当前绑定」只在用户点击时触发 ADR-0017 实测流水线，绝不后台自动发起。
 */
import { AlertTriangle, Info, RefreshCw } from "lucide-react";
import { Badge } from "@/components/foundation/Badge";
import { Panel } from "@/components/foundation/Panel";
import { Button } from "@/components/ui/button";
import { SimpleSelect, type SelectOption } from "@/components/ui/select";
import type { ModelVerificationResult } from "../../../types/agentProviders";
import { probeStateLabel, probeStateTone } from "../capabilityMatrix";
import {
  AI_BUSINESS_SLOTS,
  FOLLOW_DEFAULT_MODEL,
  WORKLOAD_CLASS_LABELS,
  capabilityLabel,
  capabilityLabels,
  repairMessage,
  repairReasonLabel,
  selectableCandidates,
  slotNeedsRepair,
  type AiBindingCandidateView,
  type AiBindingHiddenCandidates,
  type AiBindingSlotView,
  type AiBusinessSlotId,
} from "../../../store/settings/aiBindings";
import {
  AiBindingAccountSelect,
  UNBOUND_OPTION,
} from "./AiBindingAccountSelect";
import { AiBindingVerificationPanel } from "./AiBindingVerificationPanel";

export interface AiBindingSlotCardProps {
  slot: AiBindingSlotView;
  externalNotice?: string | null;
  highlighted?: boolean;
  onSelectInstance: (slotId: AiBusinessSlotId, instanceId: string) => void;
  onSelectModel: (slotId: AiBusinessSlotId, modelId: string | null) => void;
  onReprobe: (instanceId: string) => void;
  /** 双向深链：跳到一级「账号」工作区；`null` 表示不带实例定位（用于探活入口）。 */
  onOpenAccount?: (instanceId: string | null, driver?: string | null) => void;
  /** 用户点击「测试当前绑定」时触发；`modelId` 为 `null` 表示跟随实例默认模型。 */
  onVerify?: (instanceId: string, modelId: string | null) => void;
  verifying?: boolean;
  verificationResult?: ModelVerificationResult | null;
}

function slotMeta(slotId: string) {
  return AI_BUSINESS_SLOTS.find((meta) => meta.id === slotId);
}

/**
 * 后端 `count_hidden` 的分桶顺序：停用 → 不可用（未安装/未就绪）→ 未连通 → 未探活 →
 * 能力不满足。归因文案必须按后端**实际**分桶渲染，绝不写死一份固定清单 —— 写死就会漏桶，
 * 让「准确的数量」配上「不准确的原因」。
 */
const HIDDEN_REASON_LABELS: ReadonlyArray<
  readonly [Exclude<keyof AiBindingHiddenCandidates, "total">, string]
> = [
  ["disabled", "已停用"],
  ["unavailable", "未安装或未就绪"],
  ["disconnected", "未连通"],
  ["unconfirmed", "未探活"],
  ["capabilityMissing", "能力不满足"],
];

function hiddenReasons(hidden: AiBindingHiddenCandidates): string {
  const reasons = HIDDEN_REASON_LABELS.filter(
    ([bucket]) => hidden[bucket] > 0,
  ).map(([, label]) => label);
  // 数量以 `total` 为准；分桶之和理论上恒等于它，兜底只为不渲染出空括号。
  return reasons.length > 0 ? reasons.join(" / ") : "原因未知";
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
  onVerify,
  verifying = false,
  verificationResult = null,
}: AiBindingSlotCardProps) {
  const meta = slotMeta(slot.slot);
  const needsRepair = slotNeedsRepair(slot);
  const boundCandidate = slot.candidates.find(
    (candidate) => candidate.instanceId === slot.providerInstanceId,
  );
  const netList = selectableCandidates(slot);
  const instanceValue = slot.providerInstanceId ?? UNBOUND_OPTION;
  const modelValue = slot.modelId ?? FOLLOW_DEFAULT_MODEL;
  const classLabel =
    WORKLOAD_CLASS_LABELS[slot.workloadClass] ?? slot.workloadClass;
  const hidden = slot.hiddenCandidates;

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
          <div className="flex min-w-0 flex-col gap-1">
            <span className="text-label-caps uppercase text-on-surface-variant">
              运行时实例
            </span>
            <AiBindingAccountSelect
              ariaLabel={`${meta?.label ?? slot.slot} 运行时实例`}
              candidates={netList}
              onChange={(instanceId) => onSelectInstance(slot.slot, instanceId)}
              selectedCandidate={boundCandidate ?? null}
              value={instanceValue}
            />
          </div>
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

        {hidden.total > 0 ? (
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-label-caps text-on-surface-variant">
              {`已隐藏 ${hidden.total} 个账号（${hiddenReasons(hidden)}），它们不会出现在下拉中。`}
            </span>
            {onOpenAccount ? (
              <Button
                onClick={() => onOpenAccount(null)}
                size="sm"
                variant="ghost"
              >
                前往「账号」探活
              </Button>
            ) : null}
          </div>
        ) : null}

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
              onClick={() =>
                onOpenAccount(
                  slot.providerInstanceId!,
                  boundCandidate?.driver ?? null,
                )
              }
              size="sm"
              variant="ghost"
            >
              在「账号」中查看
            </Button>
          ) : null}
        </div>

        {onVerify ? (
          <AiBindingVerificationPanel
            boundCandidate={boundCandidate}
            busy={verifying}
            onVerify={() =>
              boundCandidate &&
              onVerify(boundCandidate.instanceId, slot.modelId ?? null)
            }
            result={verificationResult}
          />
        ) : null}
      </div>
    </Panel>
  );
}
