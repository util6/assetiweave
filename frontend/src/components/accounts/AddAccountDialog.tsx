import { useCallback, useEffect, useMemo, useState } from "react";
import { Plus } from "lucide-react";

import { DialogFrame } from "../foundation/DialogFrame";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { SimpleSelect } from "../ui/select";
import { notify } from "../../store/notifications/notificationStore";
import {
  createGatewayInstance,
  listGatewayTemplates,
} from "../../services/agentProviders";
import type { GatewayTemplateView } from "../../types/accountImport";

export interface AddAccountDialogProps {
  onClose: () => void;
  onCreated: () => void;
}

const HOST_LABEL: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  antigravity: "Antigravity",
  codebuddy: "CodeBuddy",
};

/**
 * 「+ 添加账号」向导（工单 418）。
 *
 * 只提供本工单真正打通的通路：Coding Plan / 兼容网关模板与官方原生 API Key。
 * 官方 OAuth 隔离登录引导尚未落地，因此这里**不渲染任何占位入口**。
 */
export function AddAccountDialog({ onClose, onCreated }: AddAccountDialogProps) {
  const [templates, setTemplates] = useState<GatewayTemplateView[]>([]);
  const [templateId, setTemplateId] = useState("");
  const [host, setHost] = useState("");
  const [instanceId, setInstanceId] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [defaultModel, setDefaultModel] = useState("");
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

  const submit = useCallback(async () => {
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

  const canSubmit =
    !submitting &&
    Boolean(template) &&
    instanceId.trim().length > 0 &&
    apiKey.trim().length > 0 &&
    Boolean(host);

  return (
    <DialogFrame
      busy={submitting}
      closeLabel="关闭添加账号"
      description="API Key 只写入 0600 敏感环境文件，绝不明文进入控制面数据库。"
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
            onClick={() => void submit()}
            size="default"
            variant="default"
          >
            {submitting ? "创建中…" : "创建账号"}
          </Button>
        </>
      }
      icon={<Plus size={18} />}
      onClose={onClose}
      size="lg"
      title="添加账号"
    >
      <div className="flex flex-col gap-4">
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

        <Field label="实例 ID">
          <Input
            onChange={(event) => setInstanceId(event.target.value)}
            placeholder="glm-work"
            value={instanceId}
          />
        </Field>

        <Field label="显示名（可选）">
          <Input
            onChange={(event) => setDisplayName(event.target.value)}
            placeholder="GLM 编程套餐"
            value={displayName}
          />
        </Field>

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
