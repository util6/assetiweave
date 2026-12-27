/**
 * @file AssetIWeave shared 8-step pure cleaning pipeline.
 * Zero host I/O, zero node:* imports, zero single-host branches.
 */
import * as pass01 from "./passes/01-turn-continuation.mjs";
import * as pass02 from "./passes/02-prune-empty-turns.mjs";
import * as pass03 from "./passes/03-terminal-text.mjs";
import * as pass04 from "./passes/04-execution-and-diff.mjs";
import * as pass05 from "./passes/05-ambient-and-reasoning.mjs";
import * as pass06 from "./passes/06-skill-mentions.mjs";
import * as pass07 from "./passes/07-text-budget.mjs";
import * as pass08 from "./passes/08-subagent-indices.mjs";
import { loadContinuationPolicy, appendPolicyFingerprint } from "./shared/continuation-policy.mjs";
import { parseMetadata } from "./shared/meta-and-diff.mjs";
import {
  buildAbsorbedProtocolPart,
  createProtocolRuntime,
  loadProtocolProfile,
} from "./protocol-frames/index.mjs";

export const PIPELINE_STEPS = Object.freeze([
  { name: "01-turn-continuation", run: pass01.run },
  { name: "02-prune-empty-turns", run: pass02.run },
  { name: "03-terminal-text", run: pass03.run },
  { name: "04-execution-and-diff", run: pass04.run },
  { name: "05-ambient-and-reasoning", run: pass05.run },
  { name: "06-skill-mentions", run: pass06.run },
  { name: "07-text-budget", run: pass07.run },
  { name: "08-subagent-indices", run: pass08.run },
]);

function applyProtocolFramesToSession(session, adapterPrefix, runtime) {
  if (!session || typeof session !== "object" || !Array.isArray(session.turns)) return session;
  const turns = [];
  let current = null;

  for (const rawTurn of session.turns) {
    if (!rawTurn || typeof rawTurn !== "object") continue;
    const wire = rawTurn.wire && typeof rawTurn.wire === "object" ? { ...rawTurn.wire } : {};
    const syntheticTexts = Array.isArray(rawTurn.synthetic_texts)
      ? rawTurn.synthetic_texts.filter((entry) => typeof entry === "string" && entry.trim())
      : [];
    const prompt = String(rawTurn.user_text ?? rawTurn.prompt ?? "").trim();

    if (wire.ignored === true) continue;

    // Classify synthetic or raw protocol prompts through the declarative profile.
    const shouldClassify = wire.synthetic === true || (!rawTurn.prompt_kind && prompt.length > 0 && rawTurn._protocol_classified !== true);
    if (!shouldClassify) {
      const cleaned = { ...rawTurn };
      delete cleaned.wire;
      delete cleaned.synthetic_texts;
      delete cleaned._protocol_classified;
      turns.push(cleaned);
      current = cleaned;
      continue;
    }

    const fsmState = !current
      ? "idle"
      : (pass01.turnHasAnswer(current) ? "active_answered" : "active_unanswered");
    const classification = runtime.classifyPromptText(prompt, wire, fsmState);
    if (classification.dropped) continue;

    if (wire.synthetic === true) {
      if (current) {
        current.parts = Array.isArray(current.parts) ? current.parts : [];
        current.parts.push(
          buildAbsorbedProtocolPart({
            adapterPrefix,
            tag: classification.tag ?? "synthetic",
            plane: classification.plane ?? "agent_tool",
            text: classification.prompt || prompt,
            metadata: { synthetic: true, source: "wire" },
          }),
        );
        current.ended_at = rawTurn.started_at ?? rawTurn.ended_at ?? current.ended_at ?? null;
      }
      continue;
    }

    const envelope = runtime.promptEnvelopePart(classification.envelope);
    const syntheticParts = syntheticTexts.map((syntheticText) =>
      buildAbsorbedProtocolPart({
        adapterPrefix,
        tag: "synthetic",
        plane: "agent_tool",
        text: syntheticText.trim(),
        metadata: { synthetic: true, source: "wire" },
      }),
    );

    const existingParts = [];
    for (const part of Array.isArray(rawTurn.parts) ? rawTurn.parts : []) {
      const meta = parseMetadata(part?.metadata_json);
      if (meta.synthetic === true && meta.source === "wire" && part?.kind === "text" && typeof part?.text === "string") {
        existingParts.push(
          buildAbsorbedProtocolPart({
            adapterPrefix,
            tag: "synthetic",
            plane: "agent_tool",
            text: part.text.trim(),
            metadata: { synthetic: true, source: "wire" },
          }),
        );
      } else {
        existingParts.push(part);
      }
    }

    const nextTurn = {
      ...rawTurn,
      user_text: classification.prompt,
      title: classification.title ?? rawTurn.title ?? null,
      parts: [...(envelope ? [envelope] : []), ...syntheticParts, ...existingParts],
      ...(classification.promptKind
        ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
        : {}),
    };
    delete nextTurn.prompt;
    delete nextTurn.wire;
    delete nextTurn.synthetic_texts;
    delete nextTurn._protocol_classified;
    turns.push(nextTurn);
    current = nextTurn;
  }

  session.turns = turns.map((turn, index) => ({
    ...turn,
    turn_index: index,
  }));
  return session;
}

/**
 * Cleans an array of RawSession or NormalizedSession objects through the
 * explicit 8-step pure pass pipeline.
 */
export function cleanSessions(
  sessions,
  { adapterPrefix = "agent", protocolProfile = null, continuationRulesOverride = null, ...options } = {},
) {
  const list = Array.isArray(sessions) ? sessions : [];
  if (list.length === 0) return [];

  const resolvedPrefix = String(adapterPrefix || list[0]?.adapter_id || "agent").trim() || "agent";
  const policy = loadContinuationPolicy({ continuationRulesOverride });

  const validatedProfile = protocolProfile
    ? loadProtocolProfile(protocolProfile)
    : null;
  if (validatedProfile) {
    const runtime = createProtocolRuntime(validatedProfile);
    for (const session of list) {
      applyProtocolFramesToSession(session, resolvedPrefix, runtime);
    }
  }

  const ctx = {
    adapterPrefix: resolvedPrefix,
    rawCommands: new WeakMap(),
    rules: policy.rules,
    policyHash: policy.policyHash,
    protocolProfile: validatedProfile,
    options,
  };

  let current = list;
  for (const step of PIPELINE_STEPS) {
    current = step.run(current, ctx);
  }

  if (options.appendPolicyFingerprint === true) {
    for (const session of current) {
      if (session && typeof session === "object" && session.source_fingerprint != null) {
        session.source_fingerprint = appendPolicyFingerprint(session.source_fingerprint, {
          policyHash: policy.policyHash,
        });
      }
    }
  }

  return current;
}
