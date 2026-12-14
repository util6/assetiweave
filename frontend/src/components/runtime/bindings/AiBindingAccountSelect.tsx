/**
 * 「AI 业务绑定」槽位的**分层净列表**账号选择器（工单 428）。
 *
 * 与旧实现的三点根本差异：
 * 1. **硬过滤**：调用方只把 `selectable` 的候选传进来 —— 未探活 / 未连通 / 停用 / 能力不满足
 *    的账号绝不渲染进下拉（不塞灰项），被隐藏的数量由控件下方的温和文案说明。
 * 2. **按引擎分组**：用 `SelectGroup` / `SelectLabel` 原语呈现，每个选项带品牌徽章、账号
 *    显示名、邮箱/标识、默认账号标记、自由文本订阅标签与紧凑余量。
 * 3. **零门控**：这里只做展示分组，绝不按驱动名推理任何准入结论；`planLabel` 是纯展示自由文本。
 */
import { AppBrandBadge } from "@/components/apps/AppBrandBadge";
import { Badge } from "@/components/foundation/Badge";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { AiBindingCandidateView } from "../../../store/settings/aiBindings";

export const UNBOUND_OPTION = "__unbound__";

export interface AiBindingAccountSelectProps {
  ariaLabel: string;
  /** 已硬过滤的可选候选。 */
  candidates: readonly AiBindingCandidateView[];
  onChange: (instanceId: string) => void;
  /**
   * 触发器要展示的候选。
   *
   * 已绑定但已失活的账号不在净列表里，仍必须如实显示在触发器上 —— 绝不因为它被过滤就
   * 把槽位伪装成「未绑定」。
   */
  selectedCandidate?: AiBindingCandidateView | null;
  value: string;
}

/** 紧凑余量文案：只读后端给出的最紧窗口，不做任何换算推理。 */
export function quotaDigest(candidate: AiBindingCandidateView): string | null {
  const quota = candidate.quotaSummary;
  if (!quota) return null;
  return `${quota.label} 余 ${quota.remainingPercent}%`;
}

/** 按引擎分组，组内保持后端给出的顺序。 */
function groupByDriver(
  candidates: readonly AiBindingCandidateView[],
): { driver: string; label: string; items: AiBindingCandidateView[] }[] {
  const groups: {
    driver: string;
    label: string;
    items: AiBindingCandidateView[];
  }[] = [];
  for (const candidate of candidates) {
    const existing = groups.find((group) => group.driver === candidate.driver);
    if (existing) {
      existing.items.push(candidate);
      continue;
    }
    groups.push({
      driver: candidate.driver,
      label: candidate.driverLabel || candidate.driver,
      items: [candidate],
    });
  }
  return groups;
}

function CandidateLabel({ candidate }: { candidate: AiBindingCandidateView }) {
  const digest = quotaDigest(candidate);
  return (
    <span className="flex min-w-0 items-center gap-2">
      <AppBrandBadge
        appKind={candidate.driver}
        className="size-6 shrink-0 rounded-xl"
        displayName={candidate.displayName}
        iconClassName="size-4"
      />
      <span className="flex min-w-0 flex-col">
        <span className="flex min-w-0 items-center gap-1.5">
          <TruncatedText className="text-body-sm text-on-surface">
            {candidate.displayName}
          </TruncatedText>
          {candidate.isDefaultForDriver ? (
            <Badge tone="primary">默认账号</Badge>
          ) : null}
          {candidate.planLabel ? (
            <Badge tone="neutral">{candidate.planLabel}</Badge>
          ) : null}
        </span>
        {candidate.accountIdentifier || digest ? (
          <span className="flex min-w-0 items-center gap-1.5">
            {candidate.accountIdentifier ? (
              <TruncatedText className="text-label-caps text-on-surface-variant">
                {candidate.accountIdentifier}
              </TruncatedText>
            ) : null}
            {digest ? (
              <TruncatedText className="text-label-caps text-on-surface-variant">
                {digest}
              </TruncatedText>
            ) : null}
          </span>
        ) : null}
      </span>
    </span>
  );
}

export function AiBindingAccountSelect({
  ariaLabel,
  candidates,
  onChange,
  selectedCandidate = null,
  value,
}: AiBindingAccountSelectProps) {
  const selected =
    selectedCandidate ??
    candidates.find((candidate) => candidate.instanceId === value) ??
    null;
  const groups = groupByDriver(candidates);

  return (
    <Select
      onValueChange={(next) =>
        onChange(next === UNBOUND_OPTION ? "" : next)
      }
      value={value}
    >
      <SelectTrigger aria-label={ariaLabel}>
        <span className="flex min-w-0 flex-1 items-center gap-2 text-left [&>span]:min-w-0">
          <SelectValue
            placeholder={
              <TruncatedText className="pointer-events-auto">
                未绑定
              </TruncatedText>
            }
          >
            {selected ? (
              <TruncatedText className="pointer-events-auto">
                <CandidateLabel candidate={selected} />
              </TruncatedText>
            ) : (
              <TruncatedText className="pointer-events-auto">未绑定</TruncatedText>
            )}
          </SelectValue>
        </span>
      </SelectTrigger>
      <SelectContent
        onCloseAutoFocus={(event) => {
          // 关闭后不强制归还焦点，避免父级滚动位置抖动。
          event.preventDefault();
        }}
      >
        <SelectItem value={UNBOUND_OPTION}>未绑定</SelectItem>
        {groups.map((group) => (
          <SelectGroup key={group.driver}>
            <SelectLabel>{group.label}</SelectLabel>
            {group.items.map((candidate) => (
              <SelectItem key={candidate.instanceId} value={candidate.instanceId}>
                <CandidateLabel candidate={candidate} />
              </SelectItem>
            ))}
          </SelectGroup>
        ))}
      </SelectContent>
    </Select>
  );
}
