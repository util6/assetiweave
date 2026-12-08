import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  Copy,
  Info,
  X,
  XCircle,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { useI18n } from "../../i18n/I18nProvider";
import {
  MAX_VISIBLE_NOTIFICATIONS,
  resolveNotificationDurationMs,
  STARTUP_NOTIFICATION_ID,
  useNotificationStore,
  type NotificationAction,
  type NotificationMessage,
  type NotificationRecord,
  type NotificationTone,
} from "../../store/notifications/notificationStore";
import { useAppSettings } from "../../store/settings/useAppSettings";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { LazyTooltip } from "../ui/tooltip";

export type { NotificationAction, NotificationMessage, NotificationTone };

export interface NotificationBannerProps {
  notification?: NotificationMessage | null;
  onDismiss?: (id: string) => void;
}

const toneClass: Record<NotificationTone, string> = {
  success: "border-status-create/50 text-status-create",
  info: "border-status-update/50 text-status-update",
  warning: "border-status-conflict/50 text-status-conflict",
  error: "border-status-remove/50 text-status-remove",
};

const toneIcon = {
  success: CheckCircle2,
  info: Info,
  warning: AlertTriangle,
  error: XCircle,
} satisfies Record<NotificationTone, typeof CheckCircle2>;

const LONG_MESSAGE_THRESHOLD = 90;
const COPY_FEEDBACK_MS = 1500;

function toControlledRecord(
  notification: NotificationMessage,
): NotificationRecord {
  return {
    ...notification,
    durationMs: resolveNotificationDurationMs(notification),
    createdAt: 0,
    updatedAt: 0,
    revision: 1,
  };
}

export function NotificationBanner({
  notification,
  onDismiss,
}: NotificationBannerProps = {}) {
  const { t } = useI18n();
  const { settings } = useAppSettings();
  const storeNotifications = useNotificationStore(
    (state) => state.notifications,
  );
  const storeDismiss = useNotificationStore((state) => state.dismiss);

  const isControlled = notification !== undefined;

  useEffect(() => {
    if (isControlled || settings.showStartupNotification) {
      return;
    }
    storeDismiss(STARTUP_NOTIFICATION_ID);
  }, [isControlled, settings.showStartupNotification, storeDismiss]);

  const controlledRecords = useMemo(
    () => (notification ? [toControlledRecord(notification)] : []),
    [notification],
  );

  const items = isControlled
    ? controlledRecords
    : storeNotifications.slice(0, MAX_VISIBLE_NOTIFICATIONS);
  const handleDismiss = onDismiss ?? storeDismiss;

  if (items.length === 0) {
    return null;
  }

  return (
    <section
      aria-label={t("notification.aria")}
      className="ui-notification-shell pointer-events-none fixed right-[var(--app-page-x)] top-[calc(var(--app-window-titlebar-height)+12px)] z-[95] flex w-[min(30rem,calc(100vw-2*var(--app-page-x)))] flex-col items-end gap-2.5"
    >
      {items.map((item) => (
        <NotificationCard item={item} key={item.id} onDismiss={handleDismiss} />
      ))}
    </section>
  );
}

function NotificationCard({
  item,
  onDismiss,
}: {
  item: NotificationRecord;
  onDismiss: (id: string) => void;
}) {
  const { t } = useI18n();
  const message = item.messageKey
    ? t(item.messageKey, item.messageParams)
    : (item.message ?? "");
  const Icon = toneIcon[item.tone];
  const isAlertTone = item.tone === "error" || item.tone === "warning";

  const resetKey = `${item.id}:${item.revision}:${item.durationMs}`;
  const [isHovered, setIsHovered] = useState(false);
  const [isFocused, setIsFocused] = useState(false);
  const [expandedState, setExpandedState] = useState<{
    key: string;
    value: boolean;
  }>({ key: resetKey, value: false });
  const [copied, setCopied] = useState(false);
  const [isOverflowing, setIsOverflowing] = useState(false);

  const messageRef = useRef<HTMLParagraphElement | null>(null);
  const copyTimerRef = useRef<number | null>(null);
  const onDismissRef = useRef(onDismiss);
  onDismissRef.current = onDismiss;

  const remainingMsRef = useRef<number>(item.durationMs);
  const startedAtRef = useRef<number | null>(null);
  const lastResetKeyRef = useRef<string>(resetKey);

  const expanded = expandedState.key === resetKey ? expandedState.value : false;
  const isLongByContent =
    message.length > LONG_MESSAGE_THRESHOLD ||
    message.split(/\r?\n/).length > 3;
  const canExpand = isLongByContent || isOverflowing;
  const effectiveExpanded = canExpand && expanded;
  const isPaused = isHovered || isFocused || effectiveExpanded;

  useEffect(() => {
    setIsOverflowing(false);
  }, [message]);

  useEffect(() => {
    if (effectiveExpanded) {
      return;
    }
    const element = messageRef.current;
    if (!element) {
      return;
    }
    const overflowing =
      element.scrollHeight - element.clientHeight > 1 ||
      element.scrollWidth - element.clientWidth > 1;
    setIsOverflowing((prev) => (prev === overflowing ? prev : overflowing));
  }, [effectiveExpanded, message]);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null && typeof window !== "undefined") {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (lastResetKeyRef.current !== resetKey) {
      lastResetKeyRef.current = resetKey;
      remainingMsRef.current = item.durationMs;
      startedAtRef.current = null;
    }

    if (item.durationMs <= 0) {
      return;
    }

    const pauseRemaining = () => {
      if (startedAtRef.current !== null) {
        const elapsed = Date.now() - startedAtRef.current;
        remainingMsRef.current = Math.max(0, remainingMsRef.current - elapsed);
        startedAtRef.current = null;
      }
    };

    if (isPaused) {
      pauseRemaining();
      return;
    }

    if (remainingMsRef.current <= 0) {
      onDismissRef.current(item.id);
      return;
    }

    startedAtRef.current = Date.now();
    const timer = window.setTimeout(() => {
      startedAtRef.current = null;
      remainingMsRef.current = 0;
      onDismissRef.current(item.id);
    }, remainingMsRef.current);

    return () => {
      window.clearTimeout(timer);
      pauseRemaining();
    };
  }, [isPaused, item.durationMs, item.id, resetKey]);

  const handleCopy = async () => {
    try {
      await navigator.clipboard?.writeText(message);
      setCopied(true);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        copyTimerRef.current = null;
        setCopied(false);
      }, COPY_FEEDBACK_MS);
    } catch {
      // Ignore clipboard permission errors in restricted contexts
    }
  };

  const actionLabel = item.action
    ? item.action.labelKey
      ? t(item.action.labelKey, item.action.labelParams)
      : item.action.label
    : null;

  return (
    <div
      aria-atomic="true"
      aria-live={isAlertTone ? "assertive" : "polite"}
      className={cn(
        "ui-notification pointer-events-auto flex w-full items-start gap-3 rounded-2xl border px-3.5 py-2.5",
        toneClass[item.tone],
      )}
      data-tone={item.tone}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
          setIsFocused(false);
        }
      }}
      onFocus={() => setIsFocused(true)}
      onMouseEnter={() => setIsHovered(true)}
      onMouseLeave={() => setIsHovered(false)}
      role={isAlertTone ? "alert" : "status"}
    >
      <span
        aria-hidden="true"
        className="grid size-8 shrink-0 place-items-center rounded-xl bg-current/10"
      >
        <Icon size={17} />
      </span>

      <div className="min-w-0 flex-1">
        <TruncatedText
          as="p"
          className={cn(
            "min-w-0 whitespace-pre-wrap break-words text-body-md font-medium leading-relaxed text-on-surface",
            effectiveExpanded && "max-h-[min(40vh,18rem)] overflow-y-auto pr-1",
          )}
          lines={effectiveExpanded ? false : 3}
          ref={messageRef}
        >
          {message}
        </TruncatedText>

        {canExpand || (item.action && actionLabel) ? (
          <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2">
            <div>
              {canExpand ? (
                <Button
                  aria-expanded={effectiveExpanded}
                  className="h-7 rounded-full px-2.5 text-caption text-on-surface-variant hover:text-on-surface"
                  onClick={() =>
                    setExpandedState((prev) => ({
                      key: resetKey,
                      value: prev.key === resetKey ? !prev.value : true,
                    }))
                  }
                  size="sm"
                  type="button"
                  variant="ghost"
                >
                  <ChevronDown
                    className={cn(
                      "size-3.5 transition-transform duration-200",
                      effectiveExpanded && "rotate-180",
                    )}
                  />
                  <span>
                    {effectiveExpanded
                      ? t("notification.collapse")
                      : t("notification.expand")}
                  </span>
                </Button>
              ) : null}
            </div>

            {item.action && actionLabel ? (
              <Button
                className="h-7 rounded-full px-3 text-caption"
                onClick={() => {
                  const action = item.action;
                  onDismissRef.current(item.id);
                  void action?.onClick();
                }}
                size="sm"
                type="button"
                variant="outline"
              >
                {actionLabel}
              </Button>
            ) : null}
          </div>
        ) : null}
      </div>

      <div className="flex shrink-0 items-center gap-1">
        <LazyTooltip
          content={copied ? t("notification.copied") : t("notification.copy")}
        >
          <Button
            aria-label={
              copied ? t("notification.copied") : t("notification.copy")
            }
            className="size-7 rounded-xl text-on-surface-variant hover:text-on-surface"
            onClick={() => {
              void handleCopy();
            }}
            size="icon-sm"
            type="button"
            variant="ghost"
          >
            {copied ? (
              <Check className="size-3.5 text-status-create" />
            ) : (
              <Copy className="size-3.5" />
            )}
          </Button>
        </LazyTooltip>

        <LazyTooltip content={t("notification.close")}>
          <Button
            aria-label={t("notification.close")}
            className="size-7 rounded-xl text-on-surface-variant hover:text-on-surface"
            onClick={() => onDismissRef.current(item.id)}
            size="icon-sm"
            type="button"
            variant="ghost"
          >
            <X className="size-4" />
          </Button>
        </LazyTooltip>
      </div>
    </div>
  );
}
