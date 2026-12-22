import {
  ArrowDown,
  ArrowUp,
  Check,
  Eye,
  EyeOff,
  Search,
  Star,
} from "lucide-react";
import { useMemo } from "react";

import { Badge } from "../../../foundation/Badge";
import { TruncatedText } from "../../../foundation/TruncatedText";
import { Button } from "../../../ui/button";
import { Input } from "../../../ui/input";
import type {
  ModelVerificationRecord,
  ProviderModelDescriptor,
} from "../../../../types/agentProviders";
import type { PreferenceDraft } from "./modelManagerDrafts";
import { ModelCapabilityBadges } from "./ModelCapabilityBadges";

export interface ModelPreferenceListProps {
  busy: boolean;
  defaultModel: string | null;
  /** 已经按搜索词过滤好的可见顺序；父组件负责过滤以便排序时能定位真实位置。 */
  entries: PreferenceDraft[];
  isUnprobed: boolean;
  modelCount: number;
  modelVerifications?: Record<string, ModelVerificationRecord>;
  models: ProviderModelDescriptor[];
  onMove: (slug: string, delta: number) => void;
  onPatch: (slug: string, patch: Partial<PreferenceDraft>) => void;
  onQueryChange: (value: string) => void;
  onSetDefaultModel?: (slug: string) => void;
  query: string;
}

/**
 * 探活真值模型清单：收藏 / 隐藏 / 排序 / 一键设为默认。
 *
 * 未探活时**绝不**用静态猜测列表充数，只给出空态与引导文案。
 */
export function ModelPreferenceList({
  busy,
  defaultModel,
  entries,
  isUnprobed,
  modelCount,
  modelVerifications,
  models,
  onMove,
  onPatch,
  onQueryChange,
  onSetDefaultModel,
  query,
}: ModelPreferenceListProps) {
  const modelBySlug = useMemo(
    () => new Map(models.map((model) => [model.slug, model])),
    [models],
  );

  return (
    <>
      {modelCount >= 8 ? (
        <div className="mt-2 flex items-center gap-2">
          <Search
            aria-hidden
            className="size-3.5 shrink-0 text-on-surface-variant"
          />
          <Input
            aria-label="搜索模型"
            onChange={(event) => onQueryChange(event.target.value)}
            placeholder="搜索模型 slug / 名称"
            spellCheck={false}
            value={query}
          />
        </div>
      ) : null}

      <div className="mt-2 flex max-h-72 flex-col gap-1 overflow-y-auto pr-1">
        {entries.length === 0 ? (
          <p className="text-body-sm text-on-surface-variant">
            {modelCount === 0
              ? isUnprobed
                ? "还没有可用模型，请先点击「立即探活」或添加自定义补充模型。"
                : "探活未返回可用模型，可尝试重新探活或添加自定义补充模型。"
              : "没有匹配的模型。"}
          </p>
        ) : (
          entries.map((entry, index) => {
            const model = modelBySlug.get(entry.slug);
            const isAccountDefault = defaultModel === entry.slug;
            const verification = modelVerifications?.[entry.slug];
            return (
              <div
                className="flex flex-wrap items-center gap-1.5 rounded-xl border border-transparent px-2 py-1.5 hover:border-theme-control-border hover:bg-theme-nav-hover"
                key={entry.slug}
              >
                <Button
                  aria-label={`${entry.favorite ? "取消收藏" : "收藏"} ${entry.slug}`}
                  disabled={busy}
                  onClick={() =>
                    onPatch(entry.slug, { favorite: !entry.favorite })
                  }
                  size="icon-sm"
                  variant="ghost"
                >
                  <Star
                    aria-hidden
                    className={`size-3.5 ${entry.favorite ? "text-primary" : "text-on-surface-variant"}`}
                  />
                </Button>
                <TruncatedText className="min-w-0 flex-[1_1_8rem] text-body-sm">
                  {model?.name || entry.slug}
                </TruncatedText>
                <span className="text-label-caps text-on-surface-variant">
                  {entry.slug}
                </span>
                {isAccountDefault ? (
                  <Badge tone="create">当前默认</Badge>
                ) : null}
                {verification ? (
                  <Badge tone={verification.verified ? "create" : "remove"}>
                    {verification.verified ? "已实测" : "实测失败"}
                  </Badge>
                ) : null}
                {model ? (
                  <ModelCapabilityBadges
                    hideDriverDefault={Boolean(defaultModel)}
                    model={model}
                  />
                ) : null}
                <div className="ml-auto flex items-center gap-1">
                  {onSetDefaultModel && !isAccountDefault ? (
                    <Button
                      disabled={busy}
                      onClick={() => onSetDefaultModel(entry.slug)}
                      size="sm"
                      variant="ghost"
                    >
                      <Check aria-hidden className="mr-1 size-3.5" />
                      设为默认
                    </Button>
                  ) : null}
                  <Button
                    aria-label={`${entry.hidden ? "显示" : "隐藏"} ${entry.slug}`}
                    disabled={busy}
                    onClick={() =>
                      onPatch(entry.slug, { hidden: !entry.hidden })
                    }
                    size="icon-sm"
                    variant="ghost"
                  >
                    {entry.hidden ? (
                      <EyeOff aria-hidden className="size-3.5" />
                    ) : (
                      <Eye aria-hidden className="size-3.5" />
                    )}
                  </Button>
                  <Button
                    aria-label={`上移 ${entry.slug}`}
                    disabled={busy || index === 0}
                    onClick={() => onMove(entry.slug, -1)}
                    size="icon-sm"
                    variant="ghost"
                  >
                    <ArrowUp aria-hidden className="size-3.5" />
                  </Button>
                  <Button
                    aria-label={`下移 ${entry.slug}`}
                    disabled={busy || index === entries.length - 1}
                    onClick={() => onMove(entry.slug, 1)}
                    size="icon-sm"
                    variant="ghost"
                  >
                    <ArrowDown aria-hidden className="size-3.5" />
                  </Button>
                </div>
              </div>
            );
          })
        )}
      </div>
    </>
  );
}
