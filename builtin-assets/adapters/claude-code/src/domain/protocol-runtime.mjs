/**
 * @file Claude Code 声明式协议帧运行时（薄包装，共享实现位于 protocol-frames/runtime-helpers.mjs）。
 */
import { createProtocolRuntime, loadProtocolProfile } from "../../protocol-frames/index.mjs";

export const PROTOCOL_PROFILE = loadProtocolProfile(new URL("./protocol-profile.json", import.meta.url));
export const {
  classifyPromptText,
  promptEnvelopePart,
  isPromptEnvelopePart,
  hasSubstantiveTurnOutput,
  pruneEmptyTurns,
} = createProtocolRuntime(PROTOCOL_PROFILE);
