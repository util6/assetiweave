import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { sha256 } from "../../lib/protocol.mjs";
import { expandPath, toPortableProjectPath } from "../../lib/paths.mjs";
import { titleFromUserText } from "../../lib/text-budget.mjs";
import { isSyntheticWorkOrderText } from "../../domain/work-orders.mjs";
import { isAionUiTempWorkspace, loadAionUiMetadataIndex } from "./aionui-db.mjs";

const GENERIC_AIONUI_TITLES = new Set(["antigravity", "new chat", "untitled", "untitled session"]);

function shouldPreferAionUiTitle(meta) {
  const title = meta?.title?.trim();
  if (!title) return false;
  if (isSyntheticWorkOrderText(title)) return false;
  if (meta.nameSource === "user") return true;
  return !GENERIC_AIONUI_TITLES.has(title.toLowerCase());
}

export function stripTeamGovernancePrefix(text) {
  if (!text || typeof text !== "string") return text;
  const trimmed = text.trim();
  if (!/^##\s*Team Governance\b/i.test(trimmed) && !/#\s*You are a Team Member\b/i.test(trimmed)) {
    return text;
  }

  const newMessagesMatch = trimmed.match(/##\s*New Messages\s*\r?\n+([\s\S]*?)(?:\r?\n+##\s*Current Task Board Summary|\r?\n+You are \*\*[^*]+\*\* \(role:\s*teammate\)|$)/i);
  const proceedTailMatch = trimmed.match(/You are \*\*[^*]+\*\* \(role:\s*teammate\)\.\s*Proceed with your work\.\s*([\s\S]*)$/i);
  const parts = [];
  if (newMessagesMatch?.[1]?.trim()) {
    parts.push(newMessagesMatch[1].trim());
  }
  if (proceedTailMatch?.[1]?.trim()) {
    parts.push(proceedTailMatch[1].trim());
  }
  if (parts.length > 0) {
    return parts.join("\n\n").trim();
  }

  const fallbackMatch = trimmed.match(/Proceed with your work\.\s*([\s\S]*)$/i);
  if (fallbackMatch?.[1]?.trim()) {
    return fallbackMatch[1].trim();
  }

  return "Team teammate session";
}

function executionOriginFor(meta) {
  return meta.isTeamTeammate ? "antigravity-aionui-team" : "antigravity-aionui";
}

function mixVersionToken(baseToken, meta) {
  return sha256([
    baseToken ?? "",
    "aionui",
    String(meta.updatedAt ?? ""),
    meta.title ?? "",
    meta.realProjectPath ?? "",
    executionOriginFor(meta),
  ].join("\0"));
}

export function createAionUiOverlay() {
  function getMeta(externalId, context) {
    if (!externalId || !context._aionuiIndex) return null;
    return context._aionuiIndex.get(String(externalId).toLowerCase()) ?? null;
  }

  return {
    id: "aionui",

    loadIndex(context) {
      if (!context.isDefaultNativeScope) {
        context._aionuiIndex = new Map();
        return;
      }
      context._aionuiIndex = loadAionUiMetadataIndex();
    },

    enhanceDescriptor(descriptor, context) {
      const meta = getMeta(descriptor?.external_id, context);
      if (!meta) return descriptor;

      const updated = { ...descriptor };
      if (shouldPreferAionUiTitle(meta)) {
        updated.title = meta.title;
      }
      updated.version_token = appendPolicyFingerprint(mixVersionToken(descriptor.version_token, meta));
      return updated;
    },

    enhanceSession(session, context) {
      const meta = getMeta(session?.external_id, context);
      if (!meta) return session;

      session.execution_origin = executionOriginFor(meta);

      if (meta.isTeamTeammate && Array.isArray(session.turns) && session.turns.length > 0) {
        const firstTurn = session.turns[0];
        if (typeof firstTurn?.user_text === "string") {
          firstTurn.user_text = stripTeamGovernancePrefix(firstTurn.user_text);
        }
      }

      if (shouldPreferAionUiTitle(meta)) {
        session.title = meta.title;
      } else if (meta.isTeamTeammate && Array.isArray(session.turns) && session.turns[0]?.user_text) {
        session.title = titleFromUserText(session.turns[0].user_text);
      }

      if (meta.realProjectPath) {
        session.project_path = toPortableProjectPath(meta.realProjectPath);
      } else if (session.project_path) {
        const expanded = expandPath(session.project_path);
        if (isAionUiTempWorkspace(expanded) || isAionUiTempWorkspace(session.project_path)) {
          session.project_path = null;
        }
      }

      session.source_fingerprint = appendPolicyFingerprint(mixVersionToken(session.source_fingerprint, meta));
      return session;
    },
  };
}
