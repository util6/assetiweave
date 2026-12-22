import { Badge } from "../foundation/Badge";
import { Panel } from "../foundation/Panel";
import { TruncatedText } from "../foundation/TruncatedText";
import type {
  CapabilityProbeState,
  ProviderCapabilities,
} from "../../types/agentProviders";
import {
  buildCapabilityMatrix,
  probeStateLabel,
  probeStateTone,
  verdictLabel,
  verdictTone,
  type CapabilityItem,
} from "./capabilityMatrix";

/**
 * 协议能力全景面板：三组能力项 + 顶部整体确认态。
 *
 * 每一项都同时呈现「支持态」与「探活确认态」。未探活一律显示「待探活确认」，即使底层
 * 布尔字段为 true 也不升级成「已支持」徽章 —— 静态默认值不是握手真值。
 */
export function RuntimeCapabilityMatrix({
  capabilities,
  probeState,
  probedVersion,
}: {
  capabilities: ProviderCapabilities | undefined;
  probeState: CapabilityProbeState;
  probedVersion: string | null;
}) {
  const matrix = buildCapabilityMatrix({ capabilities, probeState });

  return (
    <Panel className="shrink-0" padding="md">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="text-label-caps uppercase text-on-surface-variant">
          协议能力
        </h3>
        <Badge tone={probeStateTone(probeState)}>
          {probeStateLabel(probeState)}
        </Badge>
        {probedVersion ? (
          <span className="text-label-caps text-on-surface-variant">
            确认于 v{probedVersion}
          </span>
        ) : null}
      </div>

      {probeState === "unprobed" ? (
        <p className="mt-2 text-body-sm text-on-surface-variant">
          该运行时尚未完成握手探活，下面每一项都待确认；先做一次主动探活即可点亮真实能力。
        </p>
      ) : null}
      {probeState === "version_changed_needs_revalidation" ? (
        <p className="mt-2 rounded-xl border border-status-update/30 bg-status-update/10 px-3 py-2 text-body-sm text-status-update">
          本机运行时版本已变更，旧版本的能力结论不再可信；重新探活后即可自动点亮新能力。
        </p>
      ) : null}
      {probeState === "config_changed_needs_revalidation" ? (
        <p className="mt-2 rounded-xl border border-status-update/30 bg-status-update/10 px-3 py-2 text-body-sm text-status-update">
          连接配置或凭据已变更，旧的能力结论与模型验证结果已失效；重新探活后即可恢复。
        </p>
      ) : null}

      <div className="mt-3 flex flex-col gap-3">
        {matrix.map((entry) => (
          <section key={entry.id} className="flex flex-col gap-1.5">
            <h4 className="text-label-caps uppercase text-on-surface-variant">
              {entry.title}
            </h4>
            <ul className="flex flex-col gap-1">
              {entry.items.map((candidate) => (
                <CapabilityRow item={candidate} key={candidate.key} />
              ))}
            </ul>
          </section>
        ))}
      </div>
    </Panel>
  );
}

function CapabilityRow({ item }: { item: CapabilityItem }) {
  return (
    <li className="flex min-w-0 items-center gap-2">
      <TruncatedText className="min-w-0 flex-1 text-body-sm text-on-surface">
        {item.label}
      </TruncatedText>
      <Badge tone={verdictTone(item)}>{verdictLabel(item)}</Badge>
    </li>
  );
}
