import { useEffect, useRef, useState } from "react";
import { Loader2, LogIn, ShieldCheck } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import {
  cancelPublicTask,
  getPublicTask,
} from "../../../services/taskCenterService";
import { startWebAccountLogin } from "../../../services/accounts";
import type { WebAccountLoginResult } from "../../../types/accounts";
import { Badge } from "../../foundation/Badge";
import { Button } from "../../ui/button";
import { SimpleSelect } from "../../ui/select";
import {
  browserEngineLabelKey,
  formatErrorMessage,
  isWebAccountSiteId,
  siteLabelKey,
  WEB_ACCOUNT_SITES,
} from "./webAccountPresentation";

export interface WebAccountLoginTabProps {
  initialSiteId?: string | null;
  onCompleted: () => void | Promise<void>;
  onNotifyError: (message: string) => void;
  t: Translator;
}

type LoginPhase = "idle" | "waiting" | "succeeded";

const SITE_OPTIONS = WEB_ACCOUNT_SITES.map((siteId) => ({
  labelKey: siteLabelKey(siteId),
  value: siteId,
}));

export function WebAccountLoginTab({
  initialSiteId = null,
  onCompleted,
  onNotifyError,
  t,
}: WebAccountLoginTabProps) {
  const [siteId, setSiteId] = useState<string>(
    initialSiteId && isWebAccountSiteId(initialSiteId)
      ? initialSiteId
      : WEB_ACCOUNT_SITES[0],
  );
  const [taskId, setTaskId] = useState<string | null>(null);
  const [phase, setPhase] = useState<LoginPhase>("idle");
  const [result, setResult] = useState<WebAccountLoginResult | null>(null);
  const activeTaskIdRef = useRef<string | null>(null);
  const onCompletedRef = useRef(onCompleted);
  const onNotifyErrorRef = useRef(onNotifyError);
  const tRef = useRef(t);
  onCompletedRef.current = onCompleted;
  onNotifyErrorRef.current = onNotifyError;
  tRef.current = t;

  useEffect(() => {
    if (!taskId) {
      return;
    }
    const timer = window.setInterval(() => {
      void (async () => {
        let task;
        try {
          task = await getPublicTask(taskId);
        } catch {
          return;
        }
        if (!task) {
          return;
        }
        if (task.state === "succeeded") {
          const payload = (task.result ?? null) as WebAccountLoginResult | null;
          activeTaskIdRef.current = null;
          setTaskId(null);
          setResult(payload);
          setPhase("succeeded");
          await onCompletedRef.current();
          return;
        }
        if (task.state === "failed" || task.state === "canceled") {
          activeTaskIdRef.current = null;
          setTaskId(null);
          setPhase("idle");
          if (task.state === "failed") {
            onNotifyErrorRef.current(
              task.error_summary?.trim() ||
                task.errorSummary?.trim() ||
                tRef.current("conversation.webAccounts.wizard.loginFailed"),
            );
          }
        }
      })();
    }, 1000);

    return () => {
      window.clearInterval(timer);
      if (activeTaskIdRef.current === taskId) {
        activeTaskIdRef.current = null;
        void cancelPublicTask(taskId).catch(() => undefined);
      }
    };
  }, [taskId]);

  async function handleStart() {
    setResult(null);
    setPhase("idle");
    try {
      const task = await startWebAccountLogin({ site_id: siteId });
      activeTaskIdRef.current = task.id;
      setTaskId(task.id);
      setPhase("waiting");
    } catch (cause) {
      onNotifyError(formatErrorMessage(cause, t("conversation.webAccounts.common.actionFailed")));
    }
  }

  async function handleCancel() {
    if (!taskId) {
      return;
    }
    const currentTaskId = taskId;
    activeTaskIdRef.current = null;
    setTaskId(null);
    setPhase("idle");
    try {
      await cancelPublicTask(currentTaskId);
    } catch {
      // 取消是尽力而为：任务可能已进入终态。
    }
  }

  const waiting = phase === "waiting" && taskId !== null;

  return (
    <div className="grid gap-3">
      <div className="grid gap-1.5">
        <span className="text-label-caps uppercase text-outline">
          {t("conversation.webAccounts.wizard.siteLabel")}
        </span>
        <SimpleSelect
          ariaLabel={t("conversation.webAccounts.wizard.siteSelectAria")}
          disabled={waiting}
          onChange={(value) => setSiteId(value)}
          options={SITE_OPTIONS.map((option) => ({
            label: t(option.labelKey),
            value: option.value,
          }))}
          value={siteId}
        />
      </div>

      {!waiting ? (
        <Button
          className="h-10 justify-self-start"
          onClick={() => void handleStart()}
          type="button"
          variant="default"
        >
          <LogIn aria-hidden="true" className="size-4" />
          <span>{t("conversation.webAccounts.wizard.startLogin")}</span>
        </Button>
      ) : (
        <div
          className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-theme-card-border bg-theme-control/55 px-3 py-2.5"
          role="status"
        >
          <span className="flex min-w-0 items-center gap-2 text-body-sm text-on-surface-variant">
            <Loader2 aria-hidden="true" className="size-4 animate-spin" />
            <span>
              {t("conversation.webAccounts.wizard.waiting", {
                browser: t(browserEngineLabelKey("chrome")),
              })}
            </span>
          </span>
          <Button
            className="h-9"
            onClick={() => void handleCancel()}
            type="button"
            variant="outline"
          >
            {t("conversation.webAccounts.wizard.cancel")}
          </Button>
        </div>
      )}

      {phase === "succeeded" ? (
        <div
          className="grid gap-1.5 rounded-xl border border-status-create/35 bg-status-create/10 px-3 py-2.5"
          role="status"
        >
          <span className="flex items-center gap-2 text-body-sm font-semibold text-status-create">
            <ShieldCheck aria-hidden="true" className="size-4" />
            <span>{t("conversation.webAccounts.wizard.loginSuccess")}</span>
          </span>
          {result ? (
            <span className="flex flex-wrap items-center gap-2 text-body-sm text-on-surface-variant">
              <Badge className="px-2 py-0.5 normal-case" tone="neutral">
                {t(siteLabelKey(result.account.web_sync?.site_id ?? siteId))}
              </Badge>
              <span className="min-w-0 break-all">
                {result.account.account.account_identifier ||
                  result.account.account.display_name}
              </span>
            </span>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
