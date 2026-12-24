import { Input } from "../ui/input";
import { SimpleSelect } from "../ui/select";
import type { DirectHttpWireApi } from "../../types/agentProviders";

const WIRE_API_OPTIONS: { label: string; value: DirectHttpWireApi }[] = [
  { label: "Chat Completions (/chat/completions)", value: "openai_chat" },
  { label: "Responses (/responses)", value: "openai_responses" },
];

export interface DirectHttpAccountFieldsProps {
  baseUrl: string;
  wireApi: DirectHttpWireApi;
  apiKey: string;
  defaultModel: string;
  onBaseUrlChange: (value: string) => void;
  onWireApiChange: (value: DirectHttpWireApi) => void;
  onApiKeyChange: (value: string) => void;
  onDefaultModelChange: (value: string) => void;
}

export function DirectHttpAccountFields({
  baseUrl,
  wireApi,
  apiKey,
  defaultModel,
  onBaseUrlChange,
  onWireApiChange,
  onApiKeyChange,
  onDefaultModelChange,
}: DirectHttpAccountFieldsProps) {
  return (
    <>
      <label className="flex flex-col gap-1.5">
        <span className="text-body-sm text-on-surface-variant">Base URL</span>
        <Input
          onChange={(event) => onBaseUrlChange(event.target.value)}
          placeholder="https://api.openai.com/v1"
          value={baseUrl}
        />
      </label>

      <label className="flex flex-col gap-1.5">
        <span className="text-body-sm text-on-surface-variant">协议方式</span>
        <SimpleSelect
          ariaLabel="直连 API 协议方式"
          onChange={(value) => onWireApiChange(value as DirectHttpWireApi)}
          options={WIRE_API_OPTIONS}
          placeholder="选择协议方式"
          value={wireApi}
        />
      </label>

      <label className="flex flex-col gap-1.5">
        <span className="text-body-sm text-on-surface-variant">
          API Key（本地 Ollama/vLLM 可留空）
        </span>
        <Input
          autoComplete="off"
          onChange={(event) => onApiKeyChange(event.target.value)}
          type="password"
          value={apiKey}
        />
      </label>

      <label className="flex flex-col gap-1.5">
        <span className="text-body-sm text-on-surface-variant">
          默认模型（可选）
        </span>
        <Input
          onChange={(event) => onDefaultModelChange(event.target.value)}
          placeholder="留空则跟随探活结果"
          value={defaultModel}
        />
      </label>
    </>
  );
}
