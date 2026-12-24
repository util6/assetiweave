import { emit, emitProgress } from "../lib/protocol.mjs";
import { expandPath, isDefaultNativeScope } from "../lib/paths.mjs";
import { applyTextBudgets } from "../lib/text-budget.mjs";
import { finalizeStructuredContentCards } from "../domain/content-cards.mjs";
import { syncChildParentTurnIndices } from "../../payload-policy.mjs";

export function createHostRegistry({ hosts = [], overlays = [] } = {}) {
  function resolveLocationHosts(context) {
    const matched = [];
    for (const host of hosts) {
      const result = host.matchesLocation(context.location, context);
      if (!result?.matched) continue;
      if (result.exclusive) {
        return { hosts: [host], exclusiveHostId: host.id };
      }
      matched.push(host);
    }
    return { hosts: matched, exclusiveHostId: null };
  }

  function prepareContext(input) {
    const source = input?.source ?? null;
    const defaultNativeScope = isDefaultNativeScope(source);
    const context = {
      input,
      source,
      location: expandPath(source?.location),
      isDefaultNativeScope: defaultNativeScope,
      overlays: [],
      locationHosts: [],
      exclusiveHostId: null,
    };
    const locationMatch = resolveLocationHosts(context);
    context.locationHosts = locationMatch.hosts;
    context.exclusiveHostId = locationMatch.exclusiveHostId;
    if (defaultNativeScope) {
      for (const overlay of overlays) {
        if (typeof overlay.loadIndex === "function") {
          overlay.loadIndex(context);
        }
        context.overlays.push(overlay);
      }
    }
    return context;
  }

  function listSessions(input) {
    emitProgress({ stage: "reading", operation: "list_sessions" });
    const context = prepareContext(input);
    const activeHosts = context.locationHosts;
    const seenExternalIds = new Set();
    let count = 0;

    for (const host of activeHosts) {
      const descriptors = host.listDescriptors(context) ?? [];
      for (const descriptor of descriptors) {
        if (!descriptor?.external_id || seenExternalIds.has(descriptor.external_id)) continue;
        seenExternalIds.add(descriptor.external_id);
        emit("item", { item: { kind: "session_descriptor", ...descriptor } });
        count += 1;
      }
    }

    emit("complete", { item: { snapshot_complete: true, session_count: count } });
  }

  function readSession(input) {
    emitProgress({ stage: "reading", operation: "read_session" });
    const context = prepareContext(input);
    const params = input?.params ?? {};

    let selectedHosts = hosts.filter((host) => host.matchesTarget(params, context));
    if (selectedHosts.length === 0) {
      selectedHosts = context.locationHosts;
    }

    let emittedCount = 0;
    let lastSkipReason = null;

    for (const host of selectedHosts) {
      const result = host.readSession(params, context);
      const batch = Array.isArray(result?.sessions) ? result.sessions : [];
      if (batch.length > 0) {
        const total = batch.length;
        const finalizedBatch = syncChildParentTurnIndices(
          batch.map((session) => applyTextBudgets(finalizeStructuredContentCards(session))),
        );
        finalizedBatch.forEach((session, offset) => {
          emittedCount += 1;
          emitProgress({
            stage: "reading",
            operation: "read_session",
            current: offset + 1,
            total,
            path: session.external_id,
          });
          emit("item", { item: { kind: "session", session } });
        });
        break;
      }
      if (result?.skipReason) {
        lastSkipReason = result.skipReason;
      }
    }

    const requestedSessionId = params?.session_id ?? null;
    if (emittedCount === 0 && requestedSessionId) {
      emit("item", {
        item: {
          kind: "session_skipped",
          external_id: requestedSessionId,
          reason: lastSkipReason || "no_turns",
        },
      });
    }
    emit("complete", { item: { session_count: emittedCount } });
  }

  return { listSessions, readSession };
}
