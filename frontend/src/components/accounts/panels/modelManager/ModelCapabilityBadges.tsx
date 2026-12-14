import { Badge } from "../../../foundation/Badge";
import type { ProviderModelDescriptor } from "../../../../types/agentProviders";
import { optionBadgeTone } from "./modelManagerDrafts";

/** 单条模型的能力徽章簇：驱动推荐 / 自定义 / 上游徽章 / 选项 / 上下文 / 文本能力。 */
export function ModelCapabilityBadges({
  hideDriverDefault,
  model,
}: {
  hideDriverDefault: boolean;
  model: ProviderModelDescriptor;
}) {
  return (
    <>
      {model.is_default && !hideDriverDefault ? (
        <Badge tone="primary">驱动推荐</Badge>
      ) : null}
      {model.is_custom ? <Badge tone="update">自定义</Badge> : null}
      {model.badge ? <Badge tone="neutral">{model.badge}</Badge> : null}
      {model.option_descriptors?.map((option) => (
        <Badge key={option.id} tone={optionBadgeTone(option)}>
          {option.label || option.id}
        </Badge>
      ))}
      {model.context_window ? (
        <Badge tone="neutral">
          {(model.context_window / 1000).toFixed(0)}k ctx
        </Badge>
      ) : null}
      {model.supports_text_generation ? (
        <Badge tone="create">文本</Badge>
      ) : null}
    </>
  );
}
