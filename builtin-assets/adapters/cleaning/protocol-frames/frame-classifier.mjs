/**
 * @file 声明式协议帧分类器（Wire-First 信号优先 + 词法 Profile + 默认人类输入）。
 *
 * 分类器不硬编码任何宿主标签分支：Wire 规则、标签处置、平面归属均读取调用方
 * 传入的 protocol profile；调用方可通过 profile.resolvePlane 或 event.resolvePlane
 * 回调补充基于来源的平面判定（例如区分 Agent Tool 回调与 Subagent 通信）。
 */

import { scanProtocolBlocks } from "./envelope-lexer.mjs";
import { PROTOCOL_PLANES, validateProfile } from "./profile-validator.mjs";

export { PROTOCOL_PLANES };

/** 多个 T3 Code 宿主可复用的通用包装标签，供各自声明式 Profile 引用。 */
export const SHARED_T3_WRAPPER_TAGS = Object.freeze([
  "t3_code_instructions",
  "t3_code_orchestration_instructions",
  "runtime_info",
  "ADDITIONAL_METADATA",
  "USER_SETTINGS_CHANGE",
]);

/** 多个宿主可复用的请求解包标签。 */
export const SHARED_REQUEST_TAGS = Object.freeze(["user_request", "user_query"]);

const PLANE_PRIORITY = Object.freeze({ subagent: 3, agent_tool: 2, harness: 1, human: 0 });
const STATE_DISPOSITION_KEY = {
  idle: "whenIdle",
  active_unanswered: "whenUnanswered",
  active_answered: "whenAnswered",
};
const SYSTEM_DEFAULT_RULE = Object.freeze({
  plane: "harness",
  whenIdle: "OpenSystemTurn",
  whenUnanswered: "AbsorbIntoActiveTurn",
  whenAnswered: "OpenSystemTurn",
});
const ENVELOPE_DEFAULT_RULE = Object.freeze({
  plane: "harness",
  whenIdle: "AttachToSession",
  whenUnanswered: "AbsorbIntoActiveTurn",
  whenAnswered: "AttachToSession",
});
const WIRE_DEFAULT_RULE = Object.freeze({
  plane: "harness",
  whenIdle: "AttachToSession",
  whenUnanswered: "AbsorbIntoActiveTurn",
  whenAnswered: "AttachToSession",
});
const MAX_REQUEST_DEPTH = 4;
const profileCache = new WeakMap();
const noRequestProfileCache = new WeakMap();

function requestlessProfile(profile) {
  if (!profile || typeof profile !== "object") return profile;
  const cached = noRequestProfileCache.get(profile);
  if (cached) return cached;
  const variant = { ...profile, requestTags: [] };
  noRequestProfileCache.set(profile, variant);
  return variant;
}

/**
 * 校验声明式 protocol profile 对象或 JSON 字符串（纯内存，零磁盘读取）。
 * @param {object|string} profileOrJson
 * @returns {object}
 */
export function loadProtocolProfile(profileOrJson) {
  const raw = typeof profileOrJson === "string"
    ? JSON.parse(profileOrJson)
    : profileOrJson;
  return validateProfile(raw);
}

function lowerSet(value) {
  return new Set(
    Array.isArray(value)
      ? value.filter((entry) => typeof entry === "string" && entry.trim()).map((entry) => entry.toLowerCase())
      : [],
  );
}

function profileEntry(profile) {
  if (!profile || typeof profile !== "object") throw new TypeError("classifyFrame requires a protocol profile object");
  const cached = profileCache.get(profile);
  if (cached) return cached;
  const tagDispositions = {};
  if (profile.tagDispositions && typeof profile.tagDispositions === "object" && !Array.isArray(profile.tagDispositions)) {
    for (const [tag, rule] of Object.entries(profile.tagDispositions)) {
      tagDispositions[tag.toLowerCase()] = rule;
    }
  }
  const entry = {
    raw: profile,
    wireRules: Array.isArray(profile.wireRules) ? profile.wireRules : [],
    tagDispositions,
    envelopeTags: lowerSet(profile.envelopeTags),
    systemTags: lowerSet(profile.systemTags),
    requestTags: lowerSet(profile.requestTags),
    localCommandPrefixes: lowerSet(profile.localCommandPrefixes),
  };
  profileCache.set(profile, entry);
  return entry;
}

function readEventText(event) {
  if (typeof event === "string") return event;
  if (!event || typeof event !== "object") return "";
  for (const field of ["text", "rawText", "content", "message"]) {
    if (typeof event[field] === "string") return event[field];
  }
  return "";
}

function readEventField(event, field) {
  let current = event;
  for (const segment of String(field).split(".")) {
    if (current === null || current === undefined || typeof current !== "object") return undefined;
    current = current[segment];
  }
  return current;
}

function valueEquals(actual, expected) {
  if (actual === expected) return true;
  if (typeof actual === "string" && typeof expected === "string") {
    return actual.toLowerCase() === expected.toLowerCase();
  }
  return false;
}

function matchesWireRule(event, match) {
  const entries = Object.entries(match ?? {});
  if (entries.length === 0) return false;
  return entries.every(([field, expected]) => {
    const actual = readEventField(event, field);
    if (Array.isArray(expected)) return expected.some((candidate) => valueEquals(actual, candidate));
    return valueEquals(actual, expected);
  });
}

function normalizeState(fsmState) {
  const value = fsmState && typeof fsmState === "object" ? fsmState.state : fsmState;
  return STATE_DISPOSITION_KEY[value] ? value : "idle";
}

function dispositionForState(rule, state, fallbackRule) {
  const key = STATE_DISPOSITION_KEY[state] ?? "whenIdle";
  return rule?.[key] ?? fallbackRule[key] ?? "OpenSystemTurn";
}

function resolvePlane(profile, event, context) {
  let plane = context.plane;
  const resolvers = [];
  if (profile && typeof profile.resolvePlane === "function") resolvers.push(profile.resolvePlane);
  if (event && typeof event === "object" && typeof event.resolvePlane === "function") {
    resolvers.push(event.resolvePlane);
  }
  for (const resolver of resolvers) {
    const resolved = resolver({ ...context, plane });
    if (typeof resolved === "string" && PROTOCOL_PLANES.includes(resolved)) plane = resolved;
  }
  return plane;
}

function humanResult(text) {
  return {
    disposition: "StripAndOpenHumanTurn",
    plane: "human",
    source: "text",
    tag: null,
    attrs: {},
    prompt: String(text ?? "").trim(),
    envelope: null,
    title: null,
  };
}

function combineParts(parts) {
  const filtered = parts.filter((part) => typeof part === "string" && part.trim());
  return filtered.length > 0 ? filtered.join("\n\n") : null;
}

function classifyWire(event, state, entry) {
  for (const rule of entry.wireRules) {
    if (!matchesWireRule(event, rule.match)) continue;
    const disposition = dispositionForState(rule, state, WIRE_DEFAULT_RULE);
    const tag = typeof rule.tag === "string" ? rule.tag : (typeof event?.tag === "string" ? event.tag : null);
    const attrs = event && event.attrs && typeof event.attrs === "object" && !Array.isArray(event.attrs)
      ? { ...event.attrs }
      : {};
    const plane = resolvePlane(entry.raw, event, {
      plane: typeof rule.plane === "string" && PROTOCOL_PLANES.includes(rule.plane) ? rule.plane : "harness",
      rule,
      tag,
      attrs,
      event,
      disposition,
      source: "wire",
      fsmState: state,
    });
    return {
      disposition,
      plane,
      source: "wire",
      tag,
      attrs,
      prompt: disposition === "Drop" ? "" : readEventText(event).trim(),
      envelope: typeof event?.envelope === "string" ? event.envelope : null,
      title: typeof event?.title === "string" ? event.title : (typeof rule.title === "string" ? rule.title : null),
    };
  }
  return null;
}

function requestShell(block) {
  const raw = String(block.raw ?? "");
  const inner = String(block.innerText ?? "");
  if (!raw) return "";
  if (block.closed) {
    const closeStart = raw.lastIndexOf("</");
    if (closeStart >= 0 && raw.endsWith(">")) {
      const openEnd = closeStart - inner.length;
      if (openEnd >= 0) return `${raw.slice(0, openEnd)}${raw.slice(closeStart)}`;
    }
  }
  const openEnd = raw.length - inner.length;
  return openEnd > 0 && openEnd < raw.length ? raw.slice(0, openEnd) : raw;
}

function startsWithRequestTag(text, entry) {
  const match = String(text ?? "").trimStart().match(/^<\s*([A-Za-z][A-Za-z0-9_.:-]*)/);
  return Boolean(match && entry.requestTags.has(match[1].toLowerCase()));
}

/**
 * 递归剥除“整段仅由请求标签（及纯宿主外壳）包裹”的多层请求壳；
 * 人类正文中夹带的 `<user_request>` 示例不会被解包。
 */
function peelNestedRequestInner(text, entry) {
  let current = text;
  const removedOutside = [];
  for (let guard = 0; guard < MAX_REQUEST_DEPTH; guard += 1) {
    if (!startsWithRequestTag(current, entry)) break;
    const probe = scanProtocolBlocks(current, entry.raw);
    const requestBlocks = probe.blocks.filter((block) => block.kind === "request_tag");
    if (requestBlocks.length !== 1) break;
    const requestBlock = requestBlocks[0];
    const leading = current.length - current.trimStart().length;
    if (requestBlock.start !== leading) break;
    const outside = `${current.slice(0, requestBlock.start)} ${current.slice(requestBlock.end)}`.trim();
    if (outside) {
      const outsideScan = scanProtocolBlocks(outside, requestlessProfile(entry.raw));
      if (outsideScan.remainderText.trim()) break;
      removedOutside.push(outside);
    }
    current = requestBlock.innerText;
  }
  return { inner: current, removedOutside };
}

function collectBlocks(blocks, entry, acc, depth) {
  for (const block of blocks) {
    const lower = String(block.name ?? "").toLowerCase();
    const isRequest = block.kind === "request_tag" || entry.requestTags.has(lower);
    if (isRequest && depth < MAX_REQUEST_DEPTH) {
      const shell = requestShell(block);
      if (shell) acc.requestShells.push(shell);
      if (block.innerText) {
        // 人类正文中引用的 `<user_request>` 示例必须原样保留，不再递归解包。
        const peeled = peelNestedRequestInner(block.innerText, entry);
        for (const outside of peeled.removedOutside) acc.requestShells.push(outside);
        const inner = scanProtocolBlocks(peeled.inner, requestlessProfile(entry.raw));
        if (inner.remainderText.trim()) acc.humanTexts.push(inner.remainderText.trim());
        collectBlocks(inner.blocks, entry, acc, depth + 1);
      }
      continue;
    }
    acc.removedBlocks.push(block);
    const explicit = entry.tagDispositions[lower] ?? null;
    if (explicit || entry.systemTags.has(lower)) {
      const fallback = entry.envelopeTags.has(lower) ? ENVELOPE_DEFAULT_RULE : SYSTEM_DEFAULT_RULE;
      acc.protocolBlocks.push({ block, lower, rule: explicit, fallback });
    } else {
      acc.envelopeBlocks.push({ block, lower });
    }
  }
}

function deriveTitle(block) {
  const inner = String(block.innerText ?? "");
  const preferred = inner.match(/<(summary|title|message)>([\s\S]*?)<\/\1>/i);
  let body = preferred ? preferred[2] : inner.replace(/<[^>]*>/g, " ");
  body = body.replace(/\s+/g, " ").trim();
  if (!body) body = String(block.name ?? "").trim() || "system";
  return body.length <= 80 ? body : `${body.slice(0, 77).trim()}...`;
}

function classifyLocalCommand(event, entry) {
  if (entry.localCommandPrefixes.size === 0) return null;
  const trimmed = readEventText(event).trim().toLowerCase();
  if (!trimmed) return null;
  const matched = [...entry.localCommandPrefixes].some((prefix) => trimmed === prefix
    || (trimmed.startsWith(prefix) && /\s/.test(trimmed.charAt(prefix.length))));
  if (!matched) return null;
  return {
    disposition: "Drop",
    plane: "harness",
    source: "profile",
    tag: null,
    attrs: {},
    prompt: "",
    envelope: null,
    title: null,
  };
}

function pickPrimaryProtocolBlock(protocolBlocks, entry) {
  let best = protocolBlocks[0];
  let bestScore = -1;
  for (const item of protocolBlocks) {
    const rule = item.rule ?? item.fallback ?? SYSTEM_DEFAULT_RULE;
    const plane = typeof rule.plane === "string" && PROTOCOL_PLANES.includes(rule.plane)
      ? rule.plane
      : "harness";
    const planeScore = PLANE_PRIORITY[plane] ?? 0;
    const nonEnvelopeBonus = entry.envelopeTags.has(item.lower) ? 0 : 1;
    const score = planeScore * 10 + nonEnvelopeBonus;
    if (score > bestScore) {
      best = item;
      bestScore = score;
    }
  }
  return best;
}

function classifyLexical(event, state, entry) {
  const text = readEventText(event);
  let scanned = scanProtocolBlocks(text, entry.raw);
  // 请求标签仅在其外侧不存在其他人类正文时才剥壳；普通提问里引用的
  // `<user_request>` 示例必须原样保留为人类正文。
  if (scanned.blocks.some((block) => block.kind === "request_tag") && scanned.remainderText.trim()) {
    scanned = scanProtocolBlocks(text, requestlessProfile(entry.raw));
  }
  if (scanned.blocks.length === 0) return humanResult(text);

  const acc = {
    humanTexts: [],
    requestShells: [],
    protocolBlocks: [],
    envelopeBlocks: [],
    removedBlocks: [],
  };
  const remainder = scanned.remainderText.trim();
  if (remainder) acc.humanTexts.push(remainder);
  collectBlocks(scanned.blocks, entry, acc, 0);
  const humanText = acc.humanTexts.join("\n\n").trim();

  if (humanText) {
    const firstInfo = acc.protocolBlocks[0] ?? acc.envelopeBlocks[0] ?? null;
    return {
      disposition: "StripAndOpenHumanTurn",
      plane: "human",
      source: "profile",
      tag: firstInfo ? firstInfo.lower : null,
      attrs: firstInfo ? { ...firstInfo.block.attrs } : {},
      prompt: humanText,
      envelope: combineParts([...acc.requestShells, ...acc.removedBlocks.map((block) => block.raw)]),
      title: null,
    };
  }

  if (acc.protocolBlocks.length === 0 && acc.envelopeBlocks.length === 0) {
    return {
      disposition: "StripAndOpenHumanTurn",
      plane: "human",
      source: "profile",
      tag: null,
      attrs: {},
      prompt: "",
      envelope: combineParts([...acc.requestShells, ...acc.removedBlocks.map((block) => block.raw)]),
      title: null,
    };
  }

  const usingProtocol = acc.protocolBlocks.length > 0;
  const info = usingProtocol ? pickPrimaryProtocolBlock(acc.protocolBlocks, entry) : acc.envelopeBlocks[0];
  const fallbackRule = usingProtocol ? (info.fallback ?? SYSTEM_DEFAULT_RULE) : ENVELOPE_DEFAULT_RULE;
  const rule = usingProtocol
    ? (info.rule ?? fallbackRule)
    : (entry.tagDispositions[info.lower] ?? ENVELOPE_DEFAULT_RULE);
  const disposition = dispositionForState(rule, state, fallbackRule);
  const tag = info.lower;
  const attrs = { ...info.block.attrs };
  const planeCandidate = typeof rule.plane === "string" && PROTOCOL_PLANES.includes(rule.plane)
    ? rule.plane
    : "harness";
  const plane = resolvePlane(entry.raw, event, {
    plane: planeCandidate,
    rule,
    tag,
    attrs,
    block: info.block,
    event,
    disposition,
    source: "profile",
    fsmState: state,
  });
  const prompt = disposition === "Drop"
    ? ""
    : (info.block.innerText.trim() || info.block.raw.trim());
  const envelope = disposition === "Drop"
    ? null
    : usingProtocol
      ? combineParts([
        ...acc.requestShells,
        ...acc.removedBlocks.filter((block) => block !== info.block).map((block) => block.raw),
      ])
      : combineParts([...acc.requestShells, ...acc.removedBlocks.map((block) => block.raw)]);

  return {
    disposition,
    plane,
    source: "profile",
    tag,
    attrs,
    prompt,
    envelope,
    title: disposition === "Drop" ? null : deriveTitle(info.block),
  };
}

/**
 * 分类单个协议事件帧。
 * @param {object|string} event 宿主事件对象（含 text 等字段）或纯文本
 * @param {string|{state:string}} fsmState 当前轮次状态
 * @param {object} profile 声明式 protocol profile
 * @returns {{disposition:string, plane:string, source:string, tag:string|null, attrs:object, prompt:string, envelope:string|null, title:string|null}}
 */
export function classifyFrame(event, fsmState, profile) {
  const entry = profileEntry(profile);
  const state = normalizeState(fsmState);
  const wire = classifyWire(event, state, entry);
  if (wire) return wire;
  const localCommand = classifyLocalCommand(event, entry);
  if (localCommand) return localCommand;
  return classifyLexical(event, state, entry);
}
