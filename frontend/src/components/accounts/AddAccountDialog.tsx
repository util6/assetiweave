import { useCallback, useEffect, useMemo, useState } from "react";
import { Plus } from "lucide-react";

import { PillTabs, type PillTabItem } from "../common/PillTabs";
import { DialogFrame } from "../foundation/DialogFrame";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { SimpleSelect } from "../ui/select";
import { notify } from "../../store/notifications/notificationStore";
import {
  createDirectHttpInstance,
  createGatewayInstance,
  listGatewayTemplates,
  startOfficialOAuthLogin,
} from "../../services/agentProviders";
import type { GatewayTemplateView } from "../../types/accountImport";
import type { DirectHttpWireApi } from "../../types/agentProviders";
import { DirectHttpAccountFields } from "./DirectHttpAccountFields";

export type AddAccountMode = "gateway" | "oauth" | "direct_http";

export interface AddAccountDialogProps {
  allowedModes?: readonly AddAccountMode[];
  onClose: () => void;
  onCreated: () => void;
}

const HOST_LABEL: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  antigravity: "Antigravity",
  codebuddy: "CodeBuddy",
};

const MODES: PillTabItem<AddAccountMode>[] = [
  { id: "gateway", label: "Coding Plan / 网关" },
  { id: "oauth", label: "官方 OAuth 隔离登录" },
  { id: "direct_http", label: "直连 API（OpenAI）" },
];

const DEFAULT_OPENAI_BASE_URL = "https://api.openai.com/v1";

/**
 * 后端只对「仓库内有据可查的原生授权入口」放行：Codex `login`、Claude Code `login`、
 * Antigravity `acp --login`。其余引擎会被后端明确拒绝，因此这里不渲染无法成功的选项。
 */
const OAUTH_DRIVERS: { label: string; value: string }[] = [
  { label: "Claude Code", value: "claude" },
  { label: "Codex", value: "codex" },
  { label: "Antigravity", value: "antigravity" },
];

/**
 * 「+ 添加账号」向导（工单 418）。
 *
 * 两条真实通路：Coding Plan / 兼容网关模板，以及官方 OAuth 隔离登录。后者提交后立即返回
 * ADR-0017 任务句柄，隔离凭证落盘后由后台任务回填身份与协议能力，绝不顶掉本机默认主号。
 */
export function AddAccountDialog({
  allowedModes,
  onClose,
  onCreated,
}: AddAccountDialogProps) {
  const visibleModes = useMemo(
    () =>
      allowedModes && allowedModes.length > 0
        ? MODES.filter((entry) => allowedModes.includes(entry.id))
        : MODES,
    [allowedModes],
  );
  const [mode, setMode] = useState<AddAccountMode>(
    () => visibleModes[0]?.id ?? "gateway",
  );
  const [templates, setTemplates] = useState<GatewayTemplateView[]>([]);
  const [templateId, setTemplateId] = useState("");
  const [host, setHost] = useState("");
  const [instanceId, setInstanceId] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [defaultModel, setDefaultModel] = useState("");
  const [oauthDriver, setOauthDriver] = useState(OAUTH_DRIVERS[0]!.value);
  const [directBaseUrl, setDirectBaseUrl] = useState(DEFAULT_OPENAI_BASE_URL);
  const [directWireApi, setDirectWireApi] =
    useState<DirectHttpWireApi>("openai_chat");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const loaded = await listGatewayTemplates();
        if (cancelled) return;
        setTemplates(loaded);
        const first = loaded[0];
        if (first) {
          setTemplateId(first.id);
          setHost(first.hosts[0] ?? "");
          setBaseUrl(first.baseUrl);
          setDefaultModel(first.defaultModels[0] ?? "");
        }
      } catch (error) {
        notify.error(
          error instanceof Error ? error.message : "读取网关模板失败",
        );
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const template = useMemo(
    () => templates.find((entry) => entry.id === templateId) ?? null,
    [templateId, templates],
  );

  const selectTemplate = useCallback(
    (id: string) => {
      setTemplateId(id);
      const next = templates.find((entry) => entry.id === id);
      if (!next) return;
      setHost(next.hosts[0] ?? "");
      setBaseUrl(next.baseUrl);
      setDefaultModel(next.defaultModels[0] ?? "");
    },
    [templates],
  );

  const submitGateway = useCallback(async () => {
    setSubmitting(true);
    try {
      await createGatewayInstance({
        templateId,
        host,
        instanceId: instanceId.trim(),
        displayName: displayName.trim() || null,
        baseUrl: baseUrl.trim() || null,
        apiKey,
        defaultModel: defaultModel.trim() || null,
      });
      notify.success("账号已创建");
      onCreated();
      onClose();
    } catch (error) {
      notify.error(error instanceof Error ? error.message : "创建账号失败");
    } finally {
      setSubmitting(false);
    }
  }, [
    apiKey,
    baseUrl,
    defaultModel,
    displayName,
    host,
    instanceId,
    onClose,
    onCreated,
    templateId,
  ]);

  const submitOAuth = useCallback(async () => {
    setSubmitting(true);
    try {
      await startOfficialOAuthLogin({
        instanceId: instanceId.trim(),
        driver: oauthDriver,
        displayName: displayName.trim() || null,
      });
      notify.success(
        "官方 OAuth 隔离登录已在后台启动，请在任务中心查看授权进度",
      );
      onCreated();
      onClose();
    } catch (error) {
      notify.error(
        error instanceof Error ? error.message : "启动官方 OAuth 登录失败",
      );
    } finally {
      setSubmitting(false);
    }
  }, [displayName, instanceId, oauthDriver, onClose, onCreated]);

  const submitDirectHttp = useCallback(async () => {
    setSubmitting(true);
    try {
      await createDirectHttpInstance({
        instanceId: instanceId.trim(),
        displayName: displayName.trim() || null,
        baseUrl: directBaseUrl.trim() || DEFAULT_OPENAI_BASE_URL,
        wireApi: directWireApi,
        apiKey: apiKey.trim() || null,
        defaultModel: defaultModel.trim() || null,
      });
      notify.success("直连 API 账号已创建");
      onCreated();
      onClose();
    } catch (error) {
      notify.error(
        error instanceof Error ? error.message : "创建直连 API 账号失败",
      );
    } finally {
      setSubmitting(false);
    }
  }, [
    apiKey,
    defaultModel,
    directBaseUrl,
    directWireApi,
    displayName,
    instanceId,
    onClose,
    onCreated,
  ]);

  const canSubmit =
    !submitting &&
    instanceId.trim().length > 0 &&
    (mode === "gateway"
      ? Boolean(template) && apiKey.trim().length > 0 && Boolean(host)
      : mode === "direct_http"
        ? directBaseUrl.trim().length > 0
        : Boolean(oauthDriver));

  const handleSubmit = () => {
    if (mode === "gateway") void submitGateway();
    else if (mode === "direct_http") void submitDirectHttp();
    else void submitOAuth();
  };

  const isApiOnly =
    visibleModes.length === 1 && visibleModes[0]?.id === "direct_http";

  return (
    <DialogFrame
      busy={submitting}
      closeLabel={isApiOnly ? "关闭添加 API 端点" : "关闭添加账号"}
      description={
        mode === "gateway"
          ? "API Key 只写入 0600 敏感环境文件，绝不明文进入控制面数据库。"
          : mode === "direct_http"
            ? "一等 OpenAI 家族无状态 HTTP API 生产方；API Key 仅落盘 0600 敏感环境文件。"
            : "先物化隔离目录并剥离父进程认证变量，再引导原厂授权；绝不顶掉本机默认主号。"
      }
      footer={
        <>
          <Button
            disabled={submitting}
            onClick={onClose}
            size="default"
            variant="outline"
          >
            取消
          </Button>
          <Button
            disabled={!canSubmit}
            onClick={handleSubmit}
            size="default"
            variant="default"
          >
            {submitting
              ? "提交中…"
              : mode === "oauth"
                ? "开始官方登录"
                : isApiOnly
                  ? "创建 API 端点"
                  : "创建账号"}
          </Button>
        </>
      }
      icon={<Plus size={18} />}
      onClose={onClose}
      size="lg"
      title={isApiOnly ? "添加 API 端点" : "添加账号"}
    >
      <div className="flex flex-col gap-4">
        {visibleModes.length > 1 ? (
          <PillTabs<AddAccountMode>
            activeId={mode}
            ariaLabel="添加账号方式"
            items={visibleModes}
            onSelect={(id) => setMode(id)}
            size="sm"
          />
        ) : null}

        {mode === "gateway" ? (
          <>
            <Field label="模板">
              <SimpleSelect
                ariaLabel="网关模板"
                onChange={selectTemplate}
                options={templates.map((entry) => ({
                  label: entry.label,
                  value: entry.id,
                }))}
                placeholder="选择 Coding Plan / 网关模板"
                value={templateId}
              />
            </Field>

            {template ? (
              <p className="text-body-sm text-on-surface-variant">
                {template.description}
              </p>
            ) : null}

            <Field label="宿主引擎">
              <SimpleSelect
                ariaLabel="宿主引擎"
                onChange={setHost}
                options={(template?.hosts ?? []).map((entry) => ({
                  label: HOST_LABEL[entry] ?? entry,
                  value: entry,
                }))}
                placeholder="选择宿主引擎"
                value={host}
              />
            </Field>
          </>
        ) : mode === "oauth" ? (
          <Field label="引擎">
            <SimpleSelect
              ariaLabel="官方 OAuth 引擎"
              onChange={setOauthDriver}
              options={OAUTH_DRIVERS}
              placeholder="选择引擎"
              value={oauthDriver}
            />
          </Field>
        ) : null}

        <Field label="实例 ID">
          <Input
            onChange={(event) => setInstanceId(event.target.value)}
            placeholder={mode === "direct_http" ? "openai-api" : "glm-work"}
            value={instanceId}
          />
        </Field>

        <Field label="显示名（可选）">
          <Input
            onChange={(event) => setDisplayName(event.target.value)}
            placeholder={
              mode === "direct_http" ? "OpenAI 直连 API" : "GLM 编程套餐"
            }
            value={displayName}
          />
        </Field>

        {mode === "direct_http" ? (
          <DirectHttpAccountFields
            apiKey={apiKey}
            baseUrl={directBaseUrl}
            defaultModel={defaultModel}
            onApiKeyChange={setApiKey}
            onBaseUrlChange={setDirectBaseUrl}
            onDefaultModelChange={setDefaultModel}
            onWireApiChange={setDirectWireApi}
            wireApi={directWireApi}
          />
        ) : null}

        {mode === "gateway" ? (
          <>
            <Field label="Base URL">
              <Input
                onChange={(event) => setBaseUrl(event.target.value)}
                placeholder="https://…"
                value={baseUrl}
              />
            </Field>

            <Field label="默认模型（可选）">
              <Input
                onChange={(event) => setDefaultModel(event.target.value)}
                value={defaultModel}
              />
            </Field>

            <Field label="API Key">
              <Input
                autoComplete="off"
                onChange={(event) => setApiKey(event.target.value)}
                type="password"
                value={apiKey}
              />
            </Field>
          </>
        ) : null}
      </div>
    </DialogFrame>
  );
}

function Field({
  children,
  label,
}: {
  children: React.ReactNode;
  label: string;
}) {
  return (
    <label className="flex flex-col gap-1.5">
      <span className="text-body-sm text-on-surface-variant">{label}</span>
      {children}
    </label>
  );
}
