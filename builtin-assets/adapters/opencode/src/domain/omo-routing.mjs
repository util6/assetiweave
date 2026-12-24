/**
 * @file OpenCode Wire 标记与三平面协议帧路由辅助。
 */
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { updateSubagentAnchor } from "./subagents.mjs";
import { summarizeReport } from "./subagents.mjs";

/** 读取 SQL 提取或原始 JSON 中的布尔 Wire 标志。 */
export function wireFlagTrue(value) {
  return value === 1 || value === true || value === "1" || value === "true";
}

/**
 * 从消息原始 Part 行提取 synthetic / ignored 消息级 Wire 标志。
 * @param {Array<object>} rows
 */
export function messageWireFromParts(rows) {
  const list = Array.isArray(rows) ? rows : [];
  if (list.length === 0) return { synthetic: false, ignored: false };
  const activeRows = list.filter((row) => !wireFlagTrue(row?.ignored) && !wireFlagTrue(row?.data?.ignored));
  return {
    synthetic: activeRows.length > 0 && activeRows.every((row) => (
      wireFlagTrue(row?.synthetic) || wireFlagTrue(row?.data?.synthetic)
    )),
    ignored: activeRows.length === 0,
  };
}

export function isOmoFrameText(text) {
  const value = String(text ?? "");
  return /<!--\s*OMO_INTERNAL_INITIATOR\b/i.test(value)
    || /\[SYSTEM DIRECTIVE:\s*OH-MY-OPENCODE\b/i.test(value);
}

export function isOmoSubagentCallback(classification, text) {
  const tag = String(classification?.tag ?? "").toLowerCase();
  const isOmo = tag === "omo_internal_initiator"
    || tag === "system directive: oh-my-opencode"
    || isOmoFrameText(text);
  if (!isOmo) return false;
  return /subagent|task-notification|task notification|task completed|agent result|子代理/i.test(String(text ?? ""));
}

/** 判断该帧是否应走协议平面吸收而非开启人类/系统轮次。 */
export function shouldRouteProtocolFrame(classification, wire) {
  if (wire?.synthetic || wire?.ignored) return true;
  if (classification?.plane === "agent_tool" || classification?.plane === "subagent") return true;
  const tag = String(classification?.tag ?? "").toLowerCase();
  return tag === "omo_internal_initiator" || tag === "system directive: oh-my-opencode";
}

function findMatchingSubagentAnchor(parts, text) {
  const anchors = (parts ?? []).filter((part) => part?.kind === "subagent");
  if (anchors.length === 0) return null;
  const hay = String(text ?? "").toLowerCase();
  const byIdentity = [...anchors].reverse().find((part) => {
    try {
      const meta = JSON.parse(part.metadata_json ?? "{}");
      const keys = [meta.child_external_id, meta.spawn_anchor, meta.agent_role, meta.title]
        .filter((value) => typeof value === "string" && value.trim())
        .map((value) => value.trim().toLowerCase());
      return keys.some((key) => {
        if (key.length >= 2 && hay.includes(key)) return true;
        const leaf = key.split(/[:/\\]/).filter(Boolean).at(-1);
        return Boolean(leaf && leaf.length >= 2 && hay.includes(leaf));
      });
    } catch {
      return false;
    }
  });
  if (byIdentity) return byIdentity;
  const incomplete = [...anchors].reverse().find((part) => {
    const status = String(part?.status ?? "").toLowerCase();
    return status === "running" || status === "pending";
  });
  return incomplete ?? anchors[anchors.length - 1];
}

/**
 * 将协议帧吸收进当前活跃轮次；无活跃轮次时按会话前导语义静默丢弃。
 * @returns {boolean} 始终 true（表示该 message 已被协议路由消费）
 */
export function routeProtocolFrame({ current, classification, wire, text }) {
  if (!current) return true;
  const trimmed = String(text ?? "").trim();
  if (isOmoSubagentCallback(classification, trimmed)) {
    const anchor = findMatchingSubagentAnchor(current.parts, trimmed);
    if (anchor) {
      updateSubagentAnchor(anchor, { status: "completed", report_summary: summarizeReport(trimmed) });
    } else {
      current.parts.push(buildAbsorbedProtocolPart({
        adapterPrefix: "opencode",
        tag: classification?.tag ?? "omo_subagent_callback",
        plane: "subagent",
        text: trimmed,
        metadata: { route: "subagent_anchor", status: "completed", report_summary: summarizeReport(trimmed) },
      }));
    }
    return true;
  }
  const synthetic = Boolean(wire?.synthetic);
  current.parts.push(buildAbsorbedProtocolPart({
    adapterPrefix: "opencode",
    tag: classification?.tag ?? (synthetic ? "synthetic" : "omo_internal_initiator"),
    plane: synthetic ? "agent_tool" : (classification?.plane ?? "agent_tool"),
    text: trimmed,
    metadata: {
      source: "wire",
      ...(synthetic ? { synthetic: true } : {}),
      ...(wire?.ignored ? { ignored: true } : {}),
    },
  }));
  return true;
}
