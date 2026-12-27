/**
 * @file OpenCode wire flag routing and OMO protocol frame convergence (driver-local beforeClean hook).
 * Keeps OpenCode-specific routing strictly inside the driver, never inside shared `cleaning/`.
 */
import { summarizeReport, updateSubagentAnchor } from "./subagents.mjs";

const COMPACT_PROTOCOL_MAX_CHARS = 160;
const ACCORDION_HARNESS_TAGS = new Set([
  "context_summary",
  "environment_context",
  "user_instructions",
  "recommended_plugins",
  "t3_code_instructions",
  "t3_code_orchestration_instructions",
]);
const USAGE_FIELDS = [
  "input_tokens",
  "output_tokens",
  "cache_read_tokens",
  "cache_write_tokens",
  "reasoning_tokens",
];

function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

export function wireFlagTrue(value) {
  return value === 1 || value === true || value === "1" || value === "true";
}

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

export function omoTagOf(text) {
  const value = String(text ?? "");
  if (/<!--\s*OMO_INTERNAL_INITIATOR\b/i.test(value)) return "omo_internal_initiator";
  if (/\[SYSTEM DIRECTIVE:\s*OH-MY-OPENCODE\b/i.test(value)) return "system directive: oh-my-opencode";
  return null;
}

export function isOmoSubagentCallback(classification, text) {
  const tag = String(classification?.tag ?? "").toLowerCase();
  const isOmo = tag === "omo_internal_initiator"
    || tag === "system directive: oh-my-opencode"
    || isOmoFrameText(text);
  if (!isOmo) return false;
  return /subagent|task-notification|task notification|task completed|agent result|子代理/i.test(String(text ?? ""));
}

export function shouldRouteProtocolFrame(classification, wire) {
  if (wire?.synthetic || wire?.ignored) return true;
  if (classification?.plane === "agent_tool" || classification?.plane === "subagent") return true;
  const tag = String(classification?.tag ?? "").toLowerCase();
  return tag === "omo_internal_initiator" || tag === "system directive: oh-my-opencode";
}

export function buildProtocolFramePart({
  adapterPrefix = "opencode",
  tag = "protocol",
  plane = "agent_tool",
  text = "",
  metadata = {},
} = {}) {
  const normalizedTag = String(tag || "protocol").trim() || "protocol";
  const normalizedPlane = String(plane || "agent_tool").trim() || "agent_tool";
  const trimmed = String(text ?? "").trim();
  const loweredTag = normalizedTag.toLowerCase();
  const useAccordion = normalizedPlane === "harness" && (
    ACCORDION_HARNESS_TAGS.has(loweredTag)
    || trimmed.length > COMPACT_PROTOCOL_MAX_CHARS
    || trimmed.includes("\n")
  );
  const commandLabel = useAccordion
    ? (ACCORDION_HARNESS_TAGS.has(loweredTag)
      ? (loweredTag.includes("summary") ? "上下文摘要" : "宿主上下文")
      : normalizedTag)
    : null;
  const mergedMeta = compactObject({
    ...(metadata && typeof metadata === "object" && !Array.isArray(metadata) ? metadata : {}),
    type: "protocol_frame",
    tag: normalizedTag,
    plane: normalizedPlane,
  });
  return {
    role: "system",
    kind: "metadata",
    text: trimmed,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: commandLabel,
    metadata_json: JSON.stringify(mergedMeta),
    content_card: {
      schema_version: 1,
      kind: `${adapterPrefix}.ambient`,
      semantic_role: "ambient",
      renderer: useAccordion ? "accordion" : "compact_action",
    },
  };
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

export function routeProtocolFrame({ current, classification, wire, text }) {
  if (!current) return true;
  current.parts = Array.isArray(current.parts) ? current.parts : [];
  const trimmed = String(text ?? "").trim();
  if (isOmoSubagentCallback(classification, trimmed)) {
    const anchor = findMatchingSubagentAnchor(current.parts, trimmed);
    if (anchor) {
      updateSubagentAnchor(anchor, { status: "completed", report_summary: summarizeReport(trimmed) });
    } else {
      current.parts.push(buildProtocolFramePart({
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
  current.parts.push(buildProtocolFramePart({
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

function mergeUsage(target, source) {
  if (!source || typeof source !== "object") return;
  if (!target.usage) {
    target.usage = { ...source };
    return;
  }
  for (const field of USAGE_FIELDS) {
    target.usage[field] = (Number(target.usage[field]) || 0) + (Number(source[field]) || 0);
  }
  if (typeof source.host_reported_cost === "number" && source.host_reported_cost > 0) {
    target.usage.host_reported_cost = (Number(target.usage.host_reported_cost) || 0) + source.host_reported_cost;
    if (!target.usage.host_reported_currency && source.host_reported_currency) {
      target.usage.host_reported_currency = source.host_reported_currency;
    }
  }
}

function mergeTurnTailInto(target, absorbed) {
  if (Array.isArray(absorbed.parts) && absorbed.parts.length > 0) {
    target.parts = Array.isArray(target.parts) ? target.parts : [];
    target.parts.push(...absorbed.parts);
  }
  mergeUsage(target, absorbed.usage);
  if (absorbed.model && !target.model) target.model = absorbed.model;
  if (absorbed.ended_at) target.ended_at = absorbed.ended_at;
}

/**
 * Apply OpenCode wire & OMO protocol frame routing across a raw session's turns.
 */
export function applyOmoRoutingToSession(session) {
  if (!session || typeof session !== "object" || !Array.isArray(session.turns)) return session;
  const outTurns = [];
  let current = null;

  for (const rawTurn of session.turns) {
    if (!rawTurn || typeof rawTurn !== "object") continue;
    const wire = rawTurn.wire && typeof rawTurn.wire === "object" ? rawTurn.wire : { synthetic: false, ignored: false };
    const text = String(rawTurn.user_text ?? rawTurn.prompt ?? "").trim();

    if (wire.ignored === true) continue;

    const omoTag = omoTagOf(text);
    const classification = omoTag
      ? { tag: omoTag, plane: "agent_tool" }
      : (wire.synthetic ? { tag: "synthetic", plane: "agent_tool" } : null);

    if (classification && shouldRouteProtocolFrame(classification, wire)) {
      if (current) {
        routeProtocolFrame({ current, classification, wire, text });
        mergeTurnTailInto(current, rawTurn);
      } else {
        const standalone = {
          ...rawTurn,
          turn_index: outTurns.length,
          user_text: text,
          parts: Array.isArray(rawTurn.parts) ? [...rawTurn.parts] : [],
          prompt_kind: "system",
          prompt_tag: classification.tag ?? (wire.synthetic ? "synthetic" : "omo_internal_initiator"),
          _protocol_classified: true,
        };
        delete standalone.wire;
        delete standalone.synthetic_texts;
        outTurns.push(standalone);
        current = standalone;
      }
      continue;
    }

    const syntheticParts = Array.isArray(rawTurn.synthetic_texts)
      ? rawTurn.synthetic_texts
        .map((entry) => String(entry ?? "").trim())
        .filter(Boolean)
        .map((entry) => buildProtocolFramePart({
          adapterPrefix: "opencode",
          tag: "synthetic",
          plane: "agent_tool",
          text: entry,
          metadata: { synthetic: true, source: "wire" },
        }))
      : [];

    const existingParts = Array.isArray(rawTurn.parts) ? [...rawTurn.parts] : [];
    const nextTurn = {
      ...rawTurn,
      turn_index: outTurns.length,
      parts: [...syntheticParts, ...existingParts],
    };
    delete nextTurn.wire;
    delete nextTurn.synthetic_texts;
    outTurns.push(nextTurn);
    current = nextTurn;
  }

  session.turns = outTurns;
  return session;
}
