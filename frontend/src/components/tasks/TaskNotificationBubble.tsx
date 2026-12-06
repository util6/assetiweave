import { useContext, useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  AlertCircle,
  AlertTriangle,
  X,
  ChevronDown,
  Copy,
  Check,
} from "lucide-react";
import clsx from "clsx";
import { useNavigate } from "@tanstack/react-router";
import {
  useOptionalTaskCenter,
  type TaskNotificationItem,
} from "../../app/backgroundTasks/TaskCenterProvider";
import { useOptionalConversationSearch } from "../../app/backgroundTasks/ConversationSearchProvider";
import { useAppUiStore } from "../../store/ui/appUiStore";
import { Button } from "../ui/button";
import { WorkspaceContext } from "../../router/WorkspaceContext";
import { TruncatedText } from "../foundation/TruncatedText";

export function TaskNotificationBubble() {
  const taskCenter = useOptionalTaskCenter();
  const taskCenterOpen = useAppUiStore((state) => state.taskCenterOpen);

  if (!taskCenter || !taskCenter.currentNotification || taskCenterOpen) {
    return null;
  }

  return (
    <TaskNotificationBubbleContent
      currentNotification={taskCenter.currentNotification}
      dismissNotification={taskCenter.dismissNotification}
      setSelectedTaskId={taskCenter.setSelectedTaskId}
    />
  );
}

function TaskNotificationBubbleContent({
  currentNotification,
  dismissNotification,
  setSelectedTaskId,
}: {
  currentNotification: TaskNotificationItem;
  dismissNotification: (id: string) => void;
  setSelectedTaskId: (id: string | null) => void;
}) {
  const setTaskCenterOpen = useAppUiStore((state) => state.setTaskCenterOpen);
  const openSettings = useAppUiStore((state) => state.openSettings);
  const openScriptMarket = useAppUiStore((state) => state.openScriptMarket);
  const setConversationSearchDialogOpen = useAppUiStore(
    (state) => state.setConversationSearchDialogOpen,
  );
  const navigate = useNavigate();
  const conversationSearch = useOptionalConversationSearch();
  // 可选读取：单测/独立渲染时无 WorkspaceContext，降级到原始 useNavigate。
  const workspace = useContext(WorkspaceContext);

  return (
    <NotificationItem
      key={currentNotification.id}
      notification={currentNotification}
      onAction={
        currentNotification.action
          ? () => {
              const action = currentNotification.action!;
              dismissNotification(currentNotification.id);
              if (action.kind === "scriptMarket") {
                openScriptMarket(action.recordKind ?? "session");
              } else {
                openSettings(action.panel);
              }
            }
          : undefined
      }
      onDismiss={() => dismissNotification(currentNotification.id)}
      onSelect={() => {
        dismissNotification(currentNotification.id);
        if (currentNotification.task.kind === "conversationcontentsearch") {
          const recordKind =
            conversationSearch?.getTaskRecordKind(
              currentNotification.task.id,
            ) ?? "session";
          if (workspace) {
            workspace.navigateToWorkspaceRoute({
              headerTabId: "conversations",
              subNavId: recordKind === "web" ? "web-records" : "sessions",
            });
          } else {
            const targetPath =
              recordKind === "web"
                ? "/conversations/web-records"
                : "/conversations/sessions";
            void navigate({ to: targetPath });
          }
          if (conversationSearch) {
            void conversationSearch.openResultForTask(
              currentNotification.task.id,
            );
          } else {
            setConversationSearchDialogOpen(true);
          }
          return;
        }
        setSelectedTaskId(currentNotification.task.id);
        setTaskCenterOpen(true);
      }}
    />
  );
}

function NotificationItem({
  notification,
  onAction,
  onDismiss,
  onSelect,
}: {
  notification: TaskNotificationItem;
  onAction?: () => void;
  onDismiss: () => void;
  onSelect: () => void;
}) {
  const [isPaused, setIsPaused] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [copied, setCopied] = useState(false);
  const startTimeRef = useRef<number>(Date.now());
  const remainingMsRef = useRef<number>(notification.durationMs);

  useEffect(() => {
    if (isPaused || expanded) {
      // 展开或鼠标悬停时暂停自动消失倒计时，确保用户有充分时间查看和复制错误
      const elapsed = Date.now() - startTimeRef.current;
      remainingMsRef.current = Math.max(0, remainingMsRef.current - elapsed);
      return;
    }

    startTimeRef.current = Date.now();
    const timer = setTimeout(() => {
      onDismiss();
    }, remainingMsRef.current);

    return () => clearTimeout(timer);
  }, [isPaused, expanded, onDismiss]);

  const copyError = (e: React.MouseEvent) => {
    e.stopPropagation();
    void navigator.clipboard.writeText(notification.message);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  const isError = notification.isFailure || notification.tone === "error";
  const isWarning =
    !isError &&
    (notification.task.outcome === "partial_success" ||
      notification.tone === "warning");
  const hasLongMessage =
    notification.message && notification.message.length > 50;

  return (
    <div
      role="status"
      aria-live="polite"
      className={clsx(
        "pointer-events-auto fixed bottom-24 left-[calc(var(--app-sidebar-width)+12px)] z-50",
        "flex w-[min(26rem,calc(100vw-6rem))] flex-col gap-1.5 rounded-2xl border p-3.5 shadow-2xl backdrop-blur-xl transition-all duration-200",
        "cursor-pointer animate-in fade-in slide-in-from-left-4 select-none",
        isError
          ? "border-status-remove/40 bg-surface-container/95 text-on-surface shadow-[0_4px_20px_rgb(var(--theme-panel-shadow)/0.2)]"
          : isWarning
            ? "border-status-conflict/40 bg-surface-container/95 text-on-surface shadow-[0_4px_20px_rgb(var(--theme-panel-shadow)/0.2)]"
            : "border-theme-nav-active-border/70 bg-surface-container/95 text-on-surface shadow-primary/10",
      )}
      onMouseEnter={() => setIsPaused(true)}
      onMouseLeave={() => setIsPaused(false)}
      onFocus={() => setIsPaused(true)}
      onBlur={() => setIsPaused(false)}
      onClick={onSelect}
      tabIndex={0}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onSelect();
        }
      }}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2 overflow-hidden">
          {isError ? (
            <AlertCircle className="size-4 shrink-0 text-status-remove" />
          ) : isWarning ? (
            <AlertTriangle className="size-4 shrink-0 text-status-conflict" />
          ) : (
            <CheckCircle2 className="size-4 shrink-0 text-status-create" />
          )}
          <TruncatedText className="text-body-sm font-semibold leading-tight">
            {notification.title}
          </TruncatedText>
        </div>
        <button
          aria-label="关闭通知"
          className="grid size-5 shrink-0 place-items-center rounded-full text-on-surface-variant/70 hover:bg-theme-control-hover hover:text-on-surface transition-colors"
          onClick={(e) => {
            e.stopPropagation();
            onDismiss();
          }}
          type="button"
        >
          <X size={14} />
        </button>
      </div>

      <div className="flex flex-col gap-1 pl-6">
        <TruncatedText
          as="p"
          className="text-body-xs text-on-surface-variant break-all leading-relaxed whitespace-pre-wrap font-mono"
          lines={expanded ? false : 2}
        >
          {notification.message}
        </TruncatedText>

        {hasLongMessage ? (
          <div className="flex items-center justify-between pt-1">
            <button
              className="inline-flex items-center gap-1 text-[11px] font-medium text-primary hover:text-primary-hover transition-colors"
              onClick={(e) => {
                e.stopPropagation();
                setExpanded((prev) => !prev);
              }}
              type="button"
            >
              <ChevronDown
                className={clsx(
                  "size-3 transition-transform duration-200",
                  expanded && "rotate-180",
                )}
              />
              <span>{expanded ? "收起详情" : "展开完整信息"}</span>
            </button>

            {isError || isWarning ? (
              <button
                className="inline-flex items-center gap-1 rounded-full bg-theme-control/30 px-2 py-0.5 text-[11px] font-medium text-on-surface-variant hover:text-on-surface transition-colors"
                onClick={copyError}
                title="复制错误信息"
                type="button"
              >
                {copied ? (
                  <>
                    <Check className="size-3 text-status-create" />
                    <span className="text-status-create">已复制</span>
                  </>
                ) : (
                  <>
                    <Copy className="size-3" />
                    <span>复制错误</span>
                  </>
                )}
              </button>
            ) : null}
          </div>
        ) : null}
      </div>

      {notification.action && onAction ? (
        <div className="flex justify-end pl-6">
          <Button
            onClick={(event) => {
              event.stopPropagation();
              onAction();
            }}
            size="sm"
            type="button"
            variant="outline"
          >
            {notification.action.label}
          </Button>
        </div>
      ) : null}

      <div className="flex items-center justify-between pl-6 pt-1 text-[11px] text-on-surface-variant/60 font-mono">
        <span>点击进入任务中心</span>
        <span>{isPaused || expanded ? "自动关闭已暂停" : ""}</span>
      </div>
    </div>
  );
}
