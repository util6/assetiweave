/**
 * @file 5 种处置（Disposition）驱动 3 态轮次有限状态机与卡片工厂。
 *
 * 状态：
 *   idle              尚无活跃轮次（会话开头 / 仅挂载会话级上下文）
 *   active_unanswered 存在活跃轮次且尚未产出最终回答（或正等待工具/用户交互）
 *   active_answered   存在活跃轮次且已产出最终回答、非等待交互状态
 *
 * 处置：
 *   Drop / AttachToSession / AbsorbIntoActiveTurn / StripAndOpenHumanTurn / OpenSystemTurn
 */

export const TURN_STATES = Object.freeze(["idle", "active_unanswered", "active_answered"]);
export const TURN_DISPOSITIONS = Object.freeze([
  "Drop",
  "AttachToSession",
  "AbsorbIntoActiveTurn",
  "StripAndOpenHumanTurn",
  "OpenSystemTurn",
]);

function compactObject(value) {
  const result = {};
  for (const [key, entry] of Object.entries(value)) {
    if (entry === undefined || entry === null) continue;
    if (typeof entry === "string" && !entry) continue;
    result[key] = entry;
  }
  return result;
}

function parseMetadata(metadata) {
  if (!metadata) return {};
  if (typeof metadata === "string") {
    try {
      const parsed = JSON.parse(metadata);
      return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
    } catch {
      return {};
    }
  }
  return typeof metadata === "object" && !Array.isArray(metadata) ? metadata : {};
}

/**
 * 把剥离出的宿主上下文包装成默认折叠的 `prompt_envelope` 卡片。
 * @param {string} text
 * @returns {object|null}
 */
export function buildPromptEnvelopePart(text) {
  if (!text || !String(text).trim()) return null;
  return {
    role: "system",
    kind: "metadata",
    text: String(text).trim(),
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: "宿主上下文",
    metadata_json: null,
    content_card: {
      schema_version: 1,
      kind: "prompt_envelope",
      semantic_role: "ambient",
      renderer: "accordion",
    },
  };
}

const ACCORDION_HARNESS_TAGS = new Set([
  "cb_summary",
  "context_summary",
  "conversation_history_summary",
  "t3_code_instructions",
  "t3_code_orchestration_instructions",
]);
const COMPACT_PROTOCOL_MAX_CHARS = 240;

/**
 * 把吸收进活跃轮次的协议帧投影为 `<adapterPrefix>.ambient` 卡片。
 * 短单行帧保持 `compact_action`；多行、超长或摘要/宿主指令类 harness 帧投影为 `accordion`。
 * @param {{adapterPrefix?:string, tag?:string, plane?:string, text?:string, metadata?:object}} input
 * @returns {object}
 */
export function buildAbsorbedProtocolPart(input = {}) {
  const adapterPrefix = typeof input.adapterPrefix === "string" && input.adapterPrefix.trim()
    ? input.adapterPrefix.trim()
    : "agent";
  const tag = typeof input.tag === "string" && input.tag.trim() ? input.tag.trim() : "protocol";
  const plane = typeof input.plane === "string" && input.plane.trim() ? input.plane.trim() : "harness";
  const text = input.text === undefined || input.text === null ? "" : String(input.text).trim();
  const loweredTag = tag.toLowerCase();
  const useAccordion = plane === "harness" && (
    ACCORDION_HARNESS_TAGS.has(loweredTag)
    || text.length > COMPACT_PROTOCOL_MAX_CHARS
    || text.includes("\n")
  );
  const commandLabel = useAccordion
    ? (ACCORDION_HARNESS_TAGS.has(loweredTag)
      ? (loweredTag.includes("summary") ? "上下文摘要" : "宿主上下文")
      : tag)
    : null;
  const metadata = compactObject({
    ...parseMetadata(input.metadata),
    type: "protocol_frame",
    tag,
    plane,
  });
  return {
    role: "system",
    kind: "metadata",
    text,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: commandLabel,
    metadata_json: JSON.stringify(metadata),
    content_card: {
      schema_version: 1,
      kind: `${adapterPrefix}.ambient`,
      semantic_role: "ambient",
      renderer: useAccordion ? "accordion" : "compact_action",
    },
  };
}

function eventText(event) {
  if (typeof event === "string") return event;
  if (event && typeof event === "object" && typeof event.text === "string") return event.text;
  return "";
}

function openTurn(turns, fields) {
  const previous = turns.length > 0 ? turns[turns.length - 1] : null;
  if (previous) previous.settled = true;
  const turn = {
    index: turns.length,
    kind: fields.kind,
    plane: fields.plane,
    source: fields.source,
    tag: fields.tag,
    prompt: fields.prompt,
    envelope: fields.envelope,
    title: fields.title,
    answered: false,
    settled: false,
    parts: [],
  };
  turns.push(turn);
  return turn;
}

/**
 * 创建轮次有限状态机实例。
 * @param {{adapterPrefix?:string}} options
 * @returns {object}
 */
export function createTurnFsm(options = {}) {
  const adapterPrefix = typeof options.adapterPrefix === "string" && options.adapterPrefix.trim()
    ? options.adapterPrefix.trim()
    : "agent";
  const turns = [];
  const attachments = [];
  const transitions = [];

  const fsm = {
    adapterPrefix,
    state: "idle",
    turns,
    attachments,
    transitions,

    currentTurn() {
      return turns.length > 0 ? turns[turns.length - 1] : null;
    },

    markAnswered() {
      const turn = turns[turns.length - 1];
      if (!turn || fsm.state === "idle") return fsm.state;
      if (fsm.state === "active_unanswered") {
        const from = fsm.state;
        fsm.state = "active_answered";
        turn.answered = true;
        transitions.push({
          from,
          disposition: "FinalAnswer",
          to: fsm.state,
          plane: turn.plane ?? null,
          tag: turn.tag ?? null,
          source: null,
        });
      }
      return fsm.state;
    },

    markUnanswered() {
      const turn = turns[turns.length - 1];
      if (!turn || fsm.state === "idle") return fsm.state;
      if (fsm.state === "active_answered") {
        const from = fsm.state;
        fsm.state = "active_unanswered";
        turn.answered = false;
        transitions.push({
          from,
          disposition: "AwaitInput",
          to: fsm.state,
          plane: turn.plane ?? null,
          tag: turn.tag ?? null,
          source: null,
        });
      }
      return fsm.state;
    },

    applyClassification(classification, event = null) {
      if (!classification || typeof classification !== "object") {
        throw new TypeError("applyClassification requires a classification object");
      }
      const disposition = classification.disposition;
      if (!TURN_DISPOSITIONS.includes(disposition)) {
        throw new Error(`unsupported disposition: ${disposition}`);
      }
      const from = fsm.state;
      const plane = typeof classification.plane === "string" ? classification.plane : "harness";
      const source = typeof classification.source === "string" ? classification.source : "profile";
      const tag = typeof classification.tag === "string" ? classification.tag : null;
      const attrs = classification.attrs && typeof classification.attrs === "object" ? classification.attrs : {};
      const prompt = typeof classification.prompt === "string" ? classification.prompt : "";
      const envelope = typeof classification.envelope === "string" ? classification.envelope : null;
      const title = typeof classification.title === "string" ? classification.title : null;

      if (disposition === "Drop") {
        transitions.push({ from, disposition, to: from, plane, tag, source });
        return transitions[transitions.length - 1];
      }

      if (disposition === "AttachToSession") {
        attachments.push({
          plane,
          source,
          tag,
          attrs: { ...attrs },
          prompt,
          envelope,
          title,
        });
        transitions.push({ from, disposition, to: from, plane, tag, source });
        return transitions[transitions.length - 1];
      }

      if (disposition === "AbsorbIntoActiveTurn") {
        let turn = turns.length > 0 ? turns[turns.length - 1] : null;
        if (!turn || from === "idle") {
          turn = openTurn(turns, {
            kind: "protocol",
            plane,
            source,
            tag,
            prompt,
            envelope: null,
            title,
          });
          fsm.state = "active_unanswered";
        }
        const part = buildAbsorbedProtocolPart({
          adapterPrefix,
          tag: tag ?? "protocol",
          plane,
          text: prompt || eventText(event),
          metadata: {
            source,
            route: plane === "subagent" ? "subagent_anchor" : "process_card",
          },
        });
        turn.parts.push(part);
        transitions.push({ from, disposition, to: fsm.state, plane, tag, source });
        return transitions[transitions.length - 1];
      }

      if (disposition === "StripAndOpenHumanTurn") {
        const turn = openTurn(turns, {
          kind: "human",
          plane: "human",
          source,
          tag,
          prompt,
          envelope,
          title: null,
        });
        if (envelope) {
          const envelopePart = buildPromptEnvelopePart(envelope);
          if (envelopePart) turn.parts.push(envelopePart);
        }
        fsm.state = "active_unanswered";
        transitions.push({ from, disposition, to: fsm.state, plane: "human", tag, source });
        return transitions[transitions.length - 1];
      }

      const turn = openTurn(turns, {
        kind: "system",
        plane,
        source,
        tag,
        prompt,
        envelope,
        title,
      });
      if (envelope) {
        const envelopePart = buildPromptEnvelopePart(envelope);
        if (envelopePart) turn.parts.push(envelopePart);
      }
      turn.parts.push(buildAbsorbedProtocolPart({
        adapterPrefix,
        tag: tag ?? "protocol",
        plane,
        text: prompt,
        metadata: {
          source,
          route: plane === "subagent" ? "subagent_anchor" : "process_card",
          system_turn: true,
        },
      }));
      fsm.state = "active_unanswered";
      transitions.push({ from, disposition, to: fsm.state, plane, tag, source });
      return transitions[transitions.length - 1];
    },

    apply(event, classify) {
      if (typeof classify !== "function") throw new TypeError("apply requires a classifyFrame function");
      const classification = classify(event, fsm.state);
      return fsm.applyClassification(classification, event);
    },
  };

  return fsm;
}

/**
 * 顺序驱动事件流通过分类器与状态机。
 * @param {Array<object|string>} events
 * @param {(event:any, state:string)=>object} classifyFrame
 * @param {{adapterPrefix?:string}} options
 * @returns {object} 状态机实例（含 state / turns / attachments / transitions）
 */
export function runTurnFsm(events, classifyFrame, options = {}) {
  if (typeof classifyFrame !== "function") {
    throw new TypeError("runTurnFsm requires a classifyFrame function");
  }
  const fsm = createTurnFsm(options);
  const list = Array.isArray(events) ? events : [];
  for (const event of list) {
    fsm.apply(event, classifyFrame);
  }
  return fsm;
}
