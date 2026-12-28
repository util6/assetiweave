/**
 * @file 共享协议帧解析引擎统一出口。
 * 由 scripts/conversation-adapter-packages.mjs 同步到各内置代码适配器，
 * 保证各包内自包含且可独立运行。
 */

export { scanProtocolBlocks } from "./envelope-lexer.mjs";
export {
  PROTOCOL_PLANES,
  SHARED_REQUEST_TAGS,
  SHARED_T3_WRAPPER_TAGS,
  classifyFrame,
  loadProtocolProfile,
} from "./frame-classifier.mjs";
export {
  TURN_DISPOSITIONS,
  TURN_STATES,
  buildAbsorbedProtocolPart,
  buildPromptEnvelopePart,
  createTurnFsm,
  runTurnFsm,
} from "./turn-fsm.mjs";
export {
  createProtocolRuntime,
  hasSubstantiveTurnOutput,
  isPromptEnvelopePart,
  pruneEmptyTurns,
} from "./runtime-helpers.mjs";
