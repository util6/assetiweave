import { useEffect, useRef, useState } from "react";
import { Loader2, LogIn, ShieldCheck } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { useOptionalTaskCenter } from "../../../app/backgroundTasks/TaskCenterProvider";
import { cancelPublicTask } from "../../../services/taskCenterService";
import {
  decodeWebAccountLoginResult,
  startWebAccountLogin,
} from "../../../services/accounts";
import type { WebAccountLoginResult } from "../../../types/accounts";
import { formatErrorMessage } from "../../../utils/error";
import { Badge } from "../../foundation/Badge";
import { Button } from "../../ui/button";
import { SimpleSelect } from "../../ui/select";
import {
  browserEngineLabelKey,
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
  /** 同一任务的终态只处理一次，避免任务中心多次快照导致重复上报。 */
  const handledTaskIdRef = useRef<string | null>(null);
  const onCompletedRef = useRef(onCompleted);
  const onNotifyErrorRef = useRef(onNotifyError);
  const tRef = useRef(t);
  onCompletedRef.current = onCompleted;
  onNotifyErrorRef.current = onNotifyError;
  tRef.current = t;

  // 统一任务中心按 `taskId` 读取状态；未挂 Provider（仅单测）时不追踪也不报错。
  const taskCenter = useOptionalTaskCenter();
  const trackedTask = taskId
    ? (taskCenter?.tasks.find((item) => item.id === taskId) ?? null)
    : null;

  useEffect(() => {
    if (!taskId || !trackedTask) {
      return;
    }
    if (handledTaskIdRef.current === taskId) {
      return;
    }
    if (trackedTask.state === "succeeded") {
      handledTaskIdRef.current = taskId;
      activeTaskIdRef.current = null;
      setTaskId(null);
      // 契约漂移时 `result` 可能是任意形状，经守卫窄化；非法时返回 null 走降级提示。
      setResult(decodeWebAccountLoginResult(trackedTask.result));
      setPhase("succeeded");
      void onCompletedRef.current();
      return;
    }
    if (trackedTask.state === "failed" || trackedTask.state === "canceled") {
      handledTaskIdRef.current = taskId;
      activeTaskIdRef.current = null;
      setTaskId(null);
      setPhase("idle");
      if (trackedTask.state === "failed") {
        onNotifyErrorRef.current(
          trackedTask.error_summary?.trim() ||
            trackedTask.errorSummary?.trim() ||
            tRef.current("conversation.webAccounts.wizard.loginFailed"),
        );
      }
    }
  }, [taskId, trackedTask]);

  // 卸载时仍处于运行态的任务尽力取消，避免遗留后台登录窗口。
  useEffect(() => {
    return () => {
      const activeTaskId = activeTaskIdRef.current;
      if (activeTaskId) {
        activeTaskIdRef.current = null;
        void cancelPublicTask(activeTaskId).catch(() => undefined);
      }
    };
  }, []);

  async function handleStart() {
    setResult(null);
    setPhase("idle");
    try {
      const task = await startWebAccountLogin({ site_id: siteId });
      handledTaskIdRef.current = null;
      activeTaskIdRef.current = task.id;
      setTaskId(task.id);
      setPhase("waiting");
    } catch (cause) {
      onNotifyError(
        formatErrorMessage(cause, t("conversation.webAccounts.common.actionFailed")),
      );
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
        result ? (
          <div
            className="grid gap-1.5 rounded-xl border border-status-create/35 bg-status-create/10 px-3 py-2.5"
            role="status"
          >
            <span className="flex items-center gap-2 text-body-sm font-semibold text-status-create">
              <ShieldCheck aria-hidden="true" className="size-4" />
              <span>{t("conversation.webAccounts.wizard.loginSuccess")}</span>
            </span>
            <span className="flex flex-wrap items-center gap-2 text-body-sm text-on-surface-variant">
              <Badge className="px-2 py-0.5 normal-case" tone="neutral">
                {t(siteLabelKey(result.account.web_sync?.site_id ?? siteId))}
              </Badge>
              <span className="min-w-0 break-all">
                {result.account.account.account_identifier ||
                  result.account.account.display_name}
              </span>
            </span>
          </div>
        ) : (
          <div
            className="rounded-xl border border-status-warning/35 bg-status-warning/10 px-3 py-2.5 text-body-sm text-status-warning"
            role="status"
          >
            {t("conversation.webAccounts.wizard.loginResultUnrecognized")}
          </div>
        )
      ) : null}
    </div>
  );
}
