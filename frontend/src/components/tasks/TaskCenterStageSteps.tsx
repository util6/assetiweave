import { useEffect, useRef, useState } from "react";
import { ChevronDown } from "lucide-react";
import clsx from "clsx";
import { TruncatedText } from "../foundation/TruncatedText";
import { Badge } from "../foundation/Badge";
import { Button } from "../ui/button";
import { useI18n } from "../../i18n/I18nProvider";
import type { TaskStageView } from "../../types/taskCenter";

/** 步骤自动滚底阈值（px）：距底部 ≤24px 才跟随。 */
const NEAR_BOTTOM_THRESHOLD = 24;

/** 失败步骤识别：兼容中英 operation / detail 文案，避免把 "0 errors" / "no error" 误判为失败。 */
function isFailureStep(operation: string, detail?: string | null): boolean {
  const opLower = operation.toLowerCase();
  if (
    operation.includes("失败") ||
    (!/\b(?:0|no)\s+errors?\b/i.test(opLower) && opLower.includes("failed"))
  ) {
    return true;
  }
  if (!detail) return false;
  const detailLower = detail.toLowerCase();
  if (/\b(?:0|no)\s+errors?\b/i.test(detailLower)) {
    return false;
  }
  return (
    detail.includes("失败") ||
    detail.includes("错误") ||
    detailLower.includes("error")
  );
}

/** 该阶段在检查器「步骤历史」分区中是否有可渲染内容。 */
export function hasRenderableSteps(stage: TaskStageView): boolean {
  const stepsCount = stage.steps?.length ?? 0;
  return (
    stepsCount > 0 || (stage.status !== "pending" && stage.status !== "skipped")
  );
}

export interface StageStepsProps {
  showStageHeading?: boolean;
  stage: TaskStageView;
}

export function StageSteps({
  showStageHeading = false,
  stage,
}: StageStepsProps) {
  const { t } = useI18n();
  const steps = stage.steps ?? [];
  const [expanded, setExpanded] = useState(false);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const isNearBottomRef = useRef(true);
  const prevExpandedRef = useRef(false);
  const prevStepsLengthRef = useRef(steps.length);

  const handleScroll = () => {
    const el = containerRef.current;
    if (!el) return;
    isNearBottomRef.current =
      el.scrollHeight - el.scrollTop - el.clientHeight <= NEAR_BOTTOM_THRESHOLD;
  };

  // 自动滚底：首次展开仅 running 才滚底；后续仅在贴近底部时跟随。
  useEffect(() => {
    const el = containerRef.current;
    const wasExpanded = prevExpandedRef.current;
    const prevLen = prevStepsLengthRef.current;
    prevExpandedRef.current = expanded;
    prevStepsLengthRef.current = steps.length;

    if (!expanded || !el) return;

    if (!wasExpanded) {
      isNearBottomRef.current = true;
      if (stage.status === "running") {
        el.scrollTop = el.scrollHeight;
      }
      return;
    }

    if (steps.length > prevLen && isNearBottomRef.current) {
      el.scrollTop = el.scrollHeight;
    }
  }, [expanded, steps.length, stage.status]);

  if (steps.length === 0) {
    if (stage.status === "pending" || stage.status === "skipped") return null;
    return (
      <div
        className="flex flex-col gap-1"
        data-testid={`stage-steps-wrapper-${stage.id}`}
      >
        {showStageHeading ? (
          <TruncatedText className="text-code-xs font-medium text-on-surface">
            {stage.name}
          </TruncatedText>
        ) : null}
        <p className="text-code-xs italic text-on-surface-variant">
          {t("tasks.inspector.stepsEmpty")}
        </p>
      </div>
    );
  }

  return (
    <div
      className="flex flex-col gap-2"
      data-testid={`stage-steps-wrapper-${stage.id}`}
    >
      {showStageHeading ? (
        <TruncatedText className="text-code-xs font-medium text-on-surface">
          {stage.name}
        </TruncatedText>
      ) : null}
      <Button
        aria-expanded={expanded}
        className="h-7 w-fit gap-1.5 px-2 text-caption font-medium"
        onClick={() => setExpanded((prev) => !prev)}
        size="sm"
        type="button"
        variant="ghost"
      >
        <ChevronDown
          className={clsx(
            "size-3.5 transition-transform duration-200",
            !expanded && "-rotate-90",
          )}
        />
        <span className="tabular-nums">
          {expanded
            ? t("tasks.inspector.stepsCollapse")
            : t("tasks.inspector.stepsExpand", { count: steps.length })}
        </span>
      </Button>

      {expanded ? (
        <div className="flex flex-col gap-1.5 rounded-xl border border-theme-control-border/60 bg-surface-low/60 p-2.5">
          <span className="px-1 text-code-xs font-medium tabular-nums text-on-surface-variant">
            {t("tasks.inspector.stepsSequence", { count: steps.length })}
          </span>
          <div
            className="flex h-56 flex-col gap-1.5 overflow-y-auto pr-1"
            data-testid={`stage-steps-list-${stage.id}`}
            onScroll={handleScroll}
            ref={containerRef}
          >
            {steps.map((step, idx) => {
              const timeStr = step.timestamp
                ? new Date(step.timestamp).toLocaleTimeString()
                : "";
              const failed = isFailureStep(step.operation, step.detail);
              return (
                <div
                  className={clsx(
                    "flex items-start justify-between gap-2 rounded-xl border px-2.5 py-1.5 text-caption transition-colors",
                    failed
                      ? "border-status-remove/30 bg-status-remove/10 text-status-remove"
                      : "border-theme-control-border/30 bg-theme-control/10 text-on-surface",
                  )}
                  key={`${step.timestamp}-${step.operation}-${idx}`}
                >
                  <div className="flex min-w-0 flex-1 items-start gap-2">
                    <span className="shrink-0 pt-0.5 font-mono text-code-xs tabular-nums text-on-surface-variant">
                      {timeStr || `#${idx + 1}`}
                    </span>
                    <Badge
                      className="shrink-0 font-mono text-code-xs"
                      tone={failed ? "remove" : "primary"}
                    >
                      {step.operation}
                    </Badge>
                    {step.detail ? (
                      <TruncatedText className="min-w-0 flex-1 font-mono text-code-xs text-on-surface-variant">
                        {step.detail}
                      </TruncatedText>
                    ) : null}
                  </div>
                  {step.current != null && step.total != null ? (
                    <span className="shrink-0 pt-0.5 font-mono text-code-xs tabular-nums text-on-surface-variant">
                      {step.current}/{step.total}
                    </span>
                  ) : null}
                </div>
              );
            })}
          </div>
        </div>
      ) : null}
    </div>
  );
}
