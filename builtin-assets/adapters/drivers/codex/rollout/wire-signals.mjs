/**
 * @file Codex rollout native wire signal decoding (provenance and protocol frame markers).
 */

const PROTOCOL_PROVENANCE = new Set(["agents_md", "harness", "tool", "skills"]);
const HUMAN_PROVENANCE = new Set(["user", "user.text"]);

export function codexWireFromPayload(payload) {
  const passthrough = payload?.internal_chat_message_metadata_passthrough;
  const metadata = Array.isArray(passthrough?.content_item_metadata) ? passthrough.content_item_metadata : [];
  const provenanceTypes = metadata
    .map((item) => String(item?.provenance?.type ?? "").trim().toLowerCase())
    .filter(Boolean);
  const contentKinds = Array.isArray(passthrough?.content_item_kinds)
    ? passthrough.content_item_kinds.map((kind) => String(kind ?? "").trim().toLowerCase()).filter(Boolean)
    : [];
  const tokens = [...provenanceTypes, ...contentKinds];
  const hasHuman = tokens.some((token) => HUMAN_PROVENANCE.has(token));
  const allHuman = tokens.length > 0 && tokens.every((token) => HUMAN_PROVENANCE.has(token));
  const hasProtocol = tokens.some((token) => PROTOCOL_PROVENANCE.has(token));
  return {
    developerRole: payload?.role === "developer",
    protocolProvenance: hasProtocol && !hasHuman,
    humanProvenance: allHuman,
    provenanceTypes: tokens,
  };
}

export function innerTagText(text, tag) {
  const match = String(text ?? "").match(new RegExp(`<${tag}[^>]*>([\\s\\S]*?)<\\/${tag}>`, "i"));
  return match ? match[1].trim() : null;
}

export function tagAttribute(text, tag, attribute) {
  const open = String(text ?? "").match(new RegExp(`<${tag}\\b([^>]*)>`, "i"));
  if (!open) return null;
  const match = open[1].match(new RegExp(`\\b${attribute}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "i"));
  return (match?.[1] ?? match?.[2] ?? "").trim() || null;
}

export function subagentNotificationSummary(text) {
  return innerTagText(text, "summary")
    ?? innerTagText(text, "result")
    ?? innerTagText(text, "report")
    ?? String(text ?? "").trim();
}

export function isAgentToolNotificationText(text) {
  const value = String(text ?? "").trim();
  if (!value) return false;
  if (/^Background task completed\./i.test(value)) return true;
  return /<task-notification\b/i.test(value) && /<tool-use-id\b/i.test(value);
}
