/**
 * @file Pass 02: Prune empty system turns and non-trailing empty human turns.
 */
import { hasSubstantiveTurnOutput, isPromptEnvelopePart } from "../shared/part-predicates.mjs";

export { hasSubstantiveTurnOutput, isPromptEnvelopePart };

export function pruneEmptyTurns(session, { keepTrailingHuman = true } = {}) {
  if (!session || typeof session !== "object" || !Array.isArray(session.turns)) return session;
  if (session.user_visible === false || session.execution_origin === "subagent") return session;
  const lastIndex = session.turns.length - 1;
  const kept = session.turns.filter((turn, index) => {
    if (hasSubstantiveTurnOutput(turn)) return true;
    const promptText = String(turn?.user_text ?? turn?.prompt ?? "").trim();
    return Boolean(keepTrailingHuman && index === lastIndex && turn?.prompt_kind !== "system" && promptText);
  });
  kept.forEach((turn, index) => {
    if (turn && typeof turn === "object") turn.turn_index = index;
  });
  session.turns = kept;
  return session;
}

export function run(sessions, ctx = {}) {
  const keepTrailingHuman = ctx.options?.keepTrailingHuman !== false;
  for (const session of sessions) {
    pruneEmptyTurns(session, { keepTrailingHuman });
  }
  return sessions;
}

export const pruneEmptyTurnsPass = Object.freeze({
  id: "prune-empty-turns",
  after: Object.freeze(["turn-continuation"]),
  run,
});
