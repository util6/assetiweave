/**
 * @file AssetIWeave shared 8-step pure cleaning pipeline.
 * Zero host I/O, zero node:* imports, zero single-host branches.
 */
import { turnContinuationPass } from "./passes/turn-continuation.mjs";
import { pruneEmptyTurnsPass } from "./passes/prune-empty-turns.mjs";
import { terminalTextPass } from "./passes/terminal-text.mjs";
import { executionAndDiffPass } from "./passes/execution-and-diff.mjs";
import { ambientAndReasoningPass } from "./passes/ambient-and-reasoning.mjs";
import { skillMentionsPass } from "./passes/skill-mentions.mjs";
import { textBudgetPass } from "./passes/text-budget.mjs";
import { subagentIndicesPass } from "./passes/subagent-indices.mjs";
import { loadContinuationPolicy, appendPolicyFingerprint } from "./shared/continuation-policy.mjs";
import { parseMetadata } from "./shared/meta-and-diff.mjs";
import { turnHasAnswer } from "./shared/part-predicates.mjs";
import {
  buildAbsorbedProtocolPart,
  createProtocolRuntime,
  loadProtocolProfile,
} from "./protocol-frames/index.mjs";

/**
 * Validate declarative Pipes-and-Filters ordering invariants:
 * unique non-empty ids, valid `run` functions, and every `after` dependency
 * executed strictly earlier in `steps`.
 */
export function validatePipelineOrder(steps) {
  if (!Array.isArray(steps) || steps.length === 0) {
    throw new Error("cleaning pipeline steps must be a non-empty array");
  }
  const seen = new Set();
  for (let i = 0; i < steps.length; i += 1) {
    const step = steps[i];
    if (!step || typeof step !== "object" || typeof step.id !== "string" || !step.id.trim()) {
      throw new Error(`cleaning pipeline step at index ${i} must declare a non-empty string id`);
    }
    if (seen.has(step.id)) {
      throw new Error(`duplicate cleaning pipeline step id: ${step.id}`);
    }
    if (typeof step.run !== "function") {
      throw new Error(`cleaning pipeline step ${step.id} must export a run function`);
    }
    if (!Array.isArray(step.after)) {
      throw new Error(`cleaning pipeline step ${step.id} must declare an after array`);
    }
    for (const dep of step.after) {
      if (typeof dep !== "string" || !dep.trim()) {
        throw new Error(`cleaning pipeline step ${step.id} has invalid after dependency: ${String(dep)}`);
      }
      if (!seen.has(dep)) {
        throw new Error(
          `cleaning pipeline order violation: step "${step.id}" requires "${dep}" to run earlier`,
        );
      }
    }
    seen.add(step.id);
  }
  return steps;
}

export const PIPELINE_STEPS = Object.freeze([
  turnContinuationPass,
  pruneEmptyTurnsPass,
  terminalTextPass,
  executionAndDiffPass,
  ambientAndReasoningPass,
  skillMentionsPass,
  textBudgetPass,
  subagentIndicesPass,
]);

validatePipelineOrder(PIPELINE_STEPS);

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
      : (turnHasAnswer(current) ? "active_answered" : "active_unanswered");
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
