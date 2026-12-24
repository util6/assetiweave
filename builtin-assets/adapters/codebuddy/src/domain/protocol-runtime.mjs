/**
 * @file CodeBuddy 声明式协议帧运行时（薄包装 + teammate-message 标题派生与空 skipRun 丢弃钩子）。
 */
import { createProtocolRuntime, loadProtocolProfile } from "../../protocol-frames/index.mjs";

export const PROTOCOL_PROFILE = loadProtocolProfile(new URL("./protocol-profile.json", import.meta.url));

function truncateTitle(text, fallback) {
  const cleaned = String(text ?? "").replace(/\s+/g, " ").trim();
  if (!cleaned) return fallback;
  return cleaned.length <= 80 ? cleaned : `${cleaned.slice(0, 77).trim()}...`;
}

function readOpenTagAttribute(raw, attribute) {
  const match = String(raw ?? "").match(new RegExp(`\\b${attribute}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "i"));
  return (match?.[1] ?? match?.[2] ?? "").replace(/\s+/g, " ").trim();
}

function teammateMessageTitle(raw, attrs, fallback) {
  const summary = String(attrs?.summary ?? readOpenTagAttribute(raw, "summary") ?? "").trim();
  const teammateId = String(attrs?.teammate_id ?? readOpenTagAttribute(raw, "teammate_id") ?? "").trim();
  if (summary) {
    const combined = teammateId && teammateId !== "system" ? `${teammateId}: ${summary}` : summary;
    return truncateTitle(combined, fallback);
  }
  return fallback;
}

export const {
  classifyPromptText,
  promptEnvelopePart,
  isPromptEnvelopePart,
  hasSubstantiveTurnOutput,
  pruneEmptyTurns,
} = createProtocolRuntime(PROTOCOL_PROFILE, {
  handleEmpty(_rawText, wire, empty) {
    if (wire.skipRun === true || wire.ignored === true) {
      return { ...empty, dropped: true, disposition: "Drop", plane: "harness", source: "wire" };
    }
    return null;
  },
  deriveTitle(raw, result) {
    return (result.tag ?? null) === "teammate-message"
      ? teammateMessageTitle(raw, result.attrs, result.title ?? null)
      : (result.title ?? null);
  },
});
