//! #352: typed access to the structured conversation-sync diagnostics that the
//! backend started emitting in #349 (`outcome` + `skippedPlugins`).
//!
//! The sync task snapshot carries the raw result as `unknown`; this module is the
//! single place that turns it into a typed, actionable notice so the UI never has
//! to re-derive "did anything actually run" from source counts.

import type { TranslationKey, TranslationParams } from "../../i18n/messages";
import type { SettingsPanelId } from "../../store/settings/settingsSchema";

export const CONVERSATION_SYNC_OUTCOMES = [
  "ran",
  "no_installed_plugins",
  "no_enabled_plugins",
  "enabled_plugins_unavailable",
] as const;

export type ConversationSyncOutcome =
  (typeof CONVERSATION_SYNC_OUTCOMES)[number];

const OUTCOME_SET: ReadonlySet<string> = new Set(CONVERSATION_SYNC_OUTCOMES);

export interface ConversationSyncSkippedPlugin {
  pluginId: string;
  reason: string;
}

export interface ConversationSyncDiagnostics {
  outcome: ConversationSyncOutcome;
  skippedPlugins: ConversationSyncSkippedPlugin[];
}

/** Where the notice should send the user to resolve the empty run. */
export type ConversationSyncGuideTarget = SettingsPanelId;

export interface ConversationSyncNotice {
  outcome: ConversationSyncOutcome;
  tone: "info" | "warning" | "error";
  titleKey: TranslationKey;
  titleParams?: TranslationParams;
  bodyKey: TranslationKey;
  bodyParams?: TranslationParams;
  /** Compact single-line text reused by the settings task summary. */
  summaryKey: TranslationKey;
  summaryParams?: TranslationParams;
  guideTarget: ConversationSyncGuideTarget | null;
  guideLabelKey: TranslationKey | null;
  skippedPlugins: ConversationSyncSkippedPlugin[];
  /** True whenever nothing could take part (never a "success with 0"). */
  isEmptyRun: boolean;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Parse `task.result` into structured diagnostics, or `null` when the payload is
 * absent / not a recognised sync result.
 */
export function readConversationSyncDiagnostics(
  result: unknown,
): ConversationSyncDiagnostics | null {
  if (!isRecord(result)) {
    return null;
  }
  const outcome = result.outcome;
  if (typeof outcome !== "string" || !OUTCOME_SET.has(outcome)) {
    return null;
  }

  const rawSkips = Array.isArray(result.skippedPlugins)
    ? result.skippedPlugins
    : [];
  const skippedPlugins: ConversationSyncSkippedPlugin[] = [];
  for (const entry of rawSkips) {
    if (!isRecord(entry)) {
      continue;
    }
    const pluginId = entry.pluginId;
    if (typeof pluginId !== "string" || pluginId.length === 0) {
      continue;
    }
    const reason = typeof entry.reason === "string" ? entry.reason : "";
    skippedPlugins.push({ pluginId, reason });
  }

  return {
    outcome: outcome as ConversationSyncOutcome,
    skippedPlugins,
  };
}

function pluginListText(
  skippedPlugins: ConversationSyncSkippedPlugin[],
): string {
  return skippedPlugins.map((entry) => entry.pluginId).join(", ");
}

/**
 * Map diagnostics to an actionable, localised notice.
 *
 * Empty runs always produce a notice (the whole point of #352: no silent
 * "synced 0"); a real run only produces one when plugins were actually skipped.
 */
export function conversationSyncNotice(
  diagnostics: ConversationSyncDiagnostics,
): ConversationSyncNotice | null {
  const { outcome, skippedPlugins } = diagnostics;

  switch (outcome) {
    case "no_installed_plugins":
      return {
        outcome,
        tone: "warning",
        titleKey: "settings.conversation.syncEmptyNoInstalledTitle",
        bodyKey: "settings.conversation.syncEmptyNoInstalledBody",
        summaryKey: "settings.conversation.syncEmptyNoInstalledTitle",
        guideTarget: "conversations.adapters",
        guideLabelKey: "settings.conversation.syncGuideInstall",
        skippedPlugins,
        isEmptyRun: true,
      };
    case "no_enabled_plugins":
      return {
        outcome,
        tone: "warning",
        titleKey: "settings.conversation.syncEmptyNoEnabledTitle",
        bodyKey: "settings.conversation.syncEmptyNoEnabledBody",
        summaryKey: "settings.conversation.syncEmptyNoEnabledTitle",
        guideTarget: "conversations.adapters",
        guideLabelKey: "settings.conversation.syncGuideEnable",
        skippedPlugins,
        isEmptyRun: true,
      };
    case "enabled_plugins_unavailable":
      return {
        outcome,
        tone: "error",
        titleKey: "settings.conversation.syncEmptyUnavailableTitle",
        bodyKey: "settings.conversation.syncEmptyUnavailableBody",
        bodyParams: {
          count: skippedPlugins.length,
          plugins: pluginListText(skippedPlugins),
        },
        summaryKey: "settings.conversation.syncEmptyUnavailableTitle",
        guideTarget: "conversations.adapters",
        guideLabelKey: "settings.conversation.syncGuideRepair",
        skippedPlugins,
        isEmptyRun: true,
      };
    case "ran":
      if (skippedPlugins.length === 0) {
        return null;
      }
      return {
        outcome,
        tone: "warning",
        titleKey: "settings.conversation.syncSkippedTitle",
        titleParams: { count: skippedPlugins.length },
        bodyKey: "settings.conversation.syncSkippedBody",
        bodyParams: { count: skippedPlugins.length },
        summaryKey: "settings.conversation.syncSkippedTitle",
        summaryParams: { count: skippedPlugins.length },
        guideTarget: "conversations.adapters",
        guideLabelKey: "settings.conversation.syncGuideOpen",
        skippedPlugins,
        isEmptyRun: false,
      };
    default:
      return null;
  }
}
