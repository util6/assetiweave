import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AlertCircle, Loader2 } from "lucide-react";
import { Badge } from "../foundation/Badge";
import { Button } from "../ui/button";
import { useI18n } from "../../i18n/I18nProvider";
import {
  AgentSessionWorkspace,
  mapSessionItemSnapshotToView,
} from "../agent-session";
import {
  getAgentSession,
  subscribeAgentSessionUpdated,
} from "../../services/agentSessionService";
import {
  isAgentSessionAvailable,
  type AgentSessionGetResult,
  type AgentSessionRef,
} from "../../types/agentSession";

const POLL_INTERVAL_MS = 1500;

export interface TaskCenterSessionViewProps {
  /** 嵌入顶栏右侧的视图切换槽位（「拓扑 | 现场」）。 */
  headerRight?: ReactNode;
  /** 可选的多会话列表；多于一个时渲染 chip 选择器。 */
  sessionRefs: AgentSessionRef[];
  /** 初始定位的会话。 */
  initialSessionRef: AgentSessionRef;
}

/**
 * 执行现场视图：详情区一级视图（拓扑 | 现场），只读观察。
 *
 * 相比旧 `TaskAgentSessionObserver`：
 * - 去掉「返回任务」按钮（由外层视图切换承担）；
 * - 修复轮询 effect 闭包读旧 `result` 导致终态仍继续轮询的问题（改用 ref 读取最新值）。
 */
export function TaskCenterSessionView({
  headerRight,
  initialSessionRef,
  sessionRefs,
}: TaskCenterSessionViewProps) {
  const { t } = useI18n();
  const [activeRef, setActiveRef] =
    useState<AgentSessionRef>(initialSessionRef);
  const [result, setResult] = useState<AgentSessionGetResult | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setActiveRef((prev) =>
      prev.value === initialSessionRef.value ? prev : initialSessionRef,
    );
  }, [initialSessionRef]);

  // 轮询判定需要读取最新 result；用 ref 避免把 result 放进 effect 依赖导致反复重订阅。
  const resultRef = useRef<AgentSessionGetResult | null>(null);
  resultRef.current = result;

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;

    setResult(null);
    resultRef.current = null;
    setLoading(true);
    setError(null);

    const fetchSession = async () => {
      try {
        const data = await getAgentSession({ sessionRef: activeRef });
        if (!cancelled) {
          setResult(data);
          resultRef.current = data;
          setError(null);
        }
      } catch (err) {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : String(err));
        }
      } finally {
        if (!cancelled) {
          setLoading(false);
        }
      }
    };

    void fetchSession();

    void subscribeAgentSessionUpdated(activeRef, () => {
      void fetchSession();
    })
      .then((dispose) => {
        if (cancelled) {
          dispose();
        } else {
          unlisten = dispose;
        }
      })
      .catch(() => undefined);

    const timer = setInterval(() => {
      const latest = resultRef.current;
      // 终态或不可用时停止轮询（读 ref 而非闭包快照）。
      if (
        latest &&
        (!isAgentSessionAvailable(latest) || latest.state === "terminal")
      ) {
        return;
      }
      void fetchSession();
    }, POLL_INTERVAL_MS);

    return () => {
      cancelled = true;
      if (unlisten) unlisten();
      clearInterval(timer);
    };
  }, [activeRef]);

  const timelineItems = useMemo(() => {
    if (!result || !isAgentSessionAvailable(result)) return [];
    return result.items.map(mapSessionItemSnapshotToView);
  }, [result]);

  const recipientTitle = useMemo(() => {
    if (result && isAgentSessionAvailable(result)) {
      return (
        result.agent.displayName ||
        result.agent.id ||
        t("tasks.scene.agentFallback")
      );
    }
    return t("tasks.scene.agentFallback");
  }, [result, t]);

  const isAvailable = isAgentSessionAvailable(result);
  const isTerminal =
    result !== null &&
    isAgentSessionAvailable(result) &&
    result.state === "terminal";

  const showSessionPicker = sessionRefs.length > 1;

  return (
    <div
      className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-2xl border border-theme-control-border bg-theme-card/60"
      data-testid="task-agent-session-observer"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-theme-control-border/60 bg-theme-card-header/70 px-3.5 py-2">
        <div className="flex min-w-0 items-center gap-2.5">
          <span className="text-body-sm font-semibold text-on-surface">
            {t("tasks.scene.title")}
          </span>
          <Badge tone="primary">{t("tasks.scene.readOnly")}</Badge>
          {isTerminal ? (
            <span className="text-caption text-on-surface-variant">
              {t("tasks.scene.archived")}
            </span>
          ) : null}
        </div>

        {headerRight ? (
          <div className="flex shrink-0 items-center gap-2">{headerRight}</div>
        ) : null}
      </div>

      {showSessionPicker ? (
        <div
          className="flex flex-wrap items-center gap-1.5 border-b border-theme-control-border/40 px-4 py-2"
          data-testid="task-scene-session-picker"
        >
          <span className="text-caption text-on-surface-variant">
            {t("tasks.scene.sessions")}
          </span>
          {sessionRefs.map((ref, idx) => (
            <Button
              aria-pressed={ref.value === activeRef.value}
              className="h-6 px-2 font-mono text-code-xs"
              data-testid={`task-scene-session-${idx}`}
              key={ref.value}
              onClick={() => setActiveRef(ref)}
              size="sm"
              type="button"
              variant={ref.value === activeRef.value ? "secondary" : "ghost"}
            >
              #{idx + 1}
            </Button>
          ))}
        </div>
      ) : null}

      <div className="flex min-h-0 flex-1 flex-col">
        {loading && !result ? (
          <div
            className="flex flex-1 items-center justify-center gap-2 p-8 text-caption text-on-surface-variant"
            data-testid="task-observer-loading"
          >
            <Loader2 className="size-4 animate-spin text-primary" />
            <span>{t("tasks.scene.loading")}</span>
          </div>
        ) : error ? (
          <div
            className="flex flex-1 flex-col items-center justify-center p-8 text-center"
            data-testid="task-observer-error"
          >
            <AlertCircle className="size-8 text-status-remove" />
            <p className="mt-2 text-body-sm text-status-remove">{error}</p>
          </div>
        ) : (
          <AgentSessionWorkspace
            capabilities={{
              send: false,
              stop: false,
              retry: false,
              queue: false,
              interrupt: false,
              attach: false,
              mention: false,
              slashCommand: false,
              modelSelect: false,
              permissionResponse: false,
              copy: true,
              openArtifact: true,
            }}
            disabled={true}
            emptyDescription={t("tasks.scene.emptyDescription")}
            emptyTitle={t("tasks.scene.emptyTitle")}
            isReadOnly={true}
            items={timelineItems}
            recipientTitle={recipientTitle}
            status={
              isAvailable
                ? {
                    className:
                      result.state === "active"
                        ? "text-primary"
                        : "text-on-surface-variant",
                    label:
                      result.state === "active"
                        ? t("tasks.scene.stateActive")
                        : t("tasks.scene.stateFinished"),
                  }
                : undefined
            }
            testIdPrefix="task-agent-observer"
            unavailable={!isAvailable}
            unavailableDescription={
              !isAvailable && result
                ? result.reason === "notFoundOrExpired"
                  ? t("tasks.scene.expiredDetail")
                  : result.reason
                : undefined
            }
          />
        )}
      </div>
    </div>
  );
}
