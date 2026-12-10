import { describe, expect, it } from "vitest";
import { parseDetailBody } from "@/drivers/gemini-web/normalize";

/** 构造一个带稀疏高序号字段的 candidate 数组。 */
function candidate(fields: Record<number, unknown>): unknown[] {
  const array: unknown[] = [];
  for (const [key, value] of Object.entries(fields)) {
    array[Number(key)] = value;
  }
  return array;
}

function rawTurn(options: {
  rid: string;
  userText?: string;
  answer?: string;
  thoughts?: string;
  research?: { id: string; title: string; content: string };
  artifact?: { filename: string; code: string };
  media?: string;
}): unknown[] {
  const fields: Record<number, unknown> = {
    0: [null, null, null],
    1: [options.answer ?? ""],
  };
  if (options.thoughts !== undefined) fields[37] = [[options.thoughts]];
  if (options.research) {
    const doc: unknown[] = [];
    doc[0] = options.research.id;
    doc[2] = options.research.title;
    doc[3] = "research-task-id";
    doc[4] = options.research.content;
    fields[30] = [doc];
  }
  if (options.artifact) fields[40] = [[options.artifact.filename, options.artifact.code]];
  if (options.media) fields[41] = [[options.media, "photo.png", "image/png"]];
  return [
    ["c_1", options.rid],
    null,
    [[options.userText ?? ""]],
    [[candidate(fields)]],
  ];
}

describe("parseDetailBody", () => {
  it("returns turns in chronological order with the gemini model tag", () => {
    const body = [
      [
        rawTurn({ rid: "r2", userText: "second", answer: "answer two" }),
        rawTurn({ rid: "r1", userText: "first", answer: "answer one" }),
      ],
    ];

    const turns = parseDetailBody("c_1", body);

    expect(turns.map((turn) => turn.external_id)).toEqual(["r1", "r2"]);
    expect(turns.map((turn) => turn.turn_index)).toEqual([0, 1]);
    expect(turns[0]).toMatchObject({
      user_text: "first",
      title: null,
      started_at: null,
      ended_at: null,
      model: "gemini",
    });
  });

  it("emits an answer part that the gemini-web projector maps to an answer card", () => {
    const turns = parseDetailBody("c_1", [[rawTurn({ rid: "r1", userText: "hi", answer: "hello" })]]);

    expect(turns[0].parts[0]).toEqual({
      role: "assistant",
      kind: "text",
      text: "hello",
      language: null,
      command: null,
      cwd: null,
      status: null,
      exit_code: null,
      metadata_json: JSON.stringify({ content_card: { type: "answer", format: "markdown" } }),
    });
  });

  it("emits a reasoning part that lands on the gemini-web.reasoning card kind", () => {
    const turns = parseDetailBody("c_1", [
      [rawTurn({ rid: "r1", userText: "why", answer: "because", thoughts: "step 1\nstep 2" })],
    ]);

    const reasoning = turns[0].parts[0];
    expect(reasoning.text).toBe("step 1\nstep 2");
    expect(reasoning.role).toBe("assistant");
    expect(JSON.parse(reasoning.metadata_json ?? "{}")).toEqual({
      content_card: { type: "reasoning", format: "markdown", semantic_role: "reasoning" },
    });
    expect(turns[0].parts[1].text).toBe("because");
  });

  it("emits the deep research report body as a markdown answer part", () => {
    const turns = parseDetailBody("c_1", [
      [
        rawTurn({
          rid: "r1",
          userText: "research this",
          answer: "I've completed your research",
          research: { id: "doc-1", title: "Report", content: "# Findings\n\nBody" },
        }),
      ],
    ]);

    const report = turns[0].parts.find((part) => part.text?.includes("# Findings"));
    expect(report).toBeDefined();
    expect(report?.role).toBe("assistant");
    expect(JSON.parse(report?.metadata_json ?? "{}").content_card).toEqual({
      type: "answer",
      format: "markdown",
    });
    expect(JSON.parse(report?.metadata_json ?? "{}").deep_research).toEqual({
      document_id: "doc-1",
      title: "Report",
    });
  });

  it("emits fenced code artifacts as code_block parts", () => {
    const turns = parseDetailBody("c_1", [
      [
        rawTurn({
          rid: "r1",
          userText: "build a page",
          answer: "here you go",
          artifact: { filename: "index.html", code: "```html\n<h1>hi</h1>\n```" },
        }),
      ],
    ]);

    const code = turns[0].parts.find((part) => part.kind === "code_block");
    expect(code).toMatchObject({ role: "assistant", text: "<h1>hi</h1>", language: "html" });
    expect(JSON.parse(code?.metadata_json ?? "{}")).toEqual({
      filename: "index.html",
      content_card: { type: "code", language: "html" },
    });
  });

  it("emits hosted media references as a completed tool part", () => {
    const turns = parseDetailBody("c_1", [
      [
        rawTurn({
          rid: "r1",
          userText: "draw a cat",
          answer: "done",
          media: "https://lh3.googleusercontent.com/gg/abc123",
        }),
      ],
    ]);

    const media = turns[0].parts.find((part) => part.role === "tool");
    expect(media).toMatchObject({ kind: "tool", status: "completed" });
    expect(media?.text).toContain("https://lh3.googleusercontent.com/gg/abc123");
  });

  it("drops turns that carry neither a prompt nor any part", () => {
    const body = [[rawTurn({ rid: "r1", userText: "", answer: "" })]];

    expect(parseDetailBody("c_1", body)).toEqual([]);
  });

  it("keeps a continuation turn with a placeholder prompt", () => {
    const body = [[rawTurn({ rid: "r1", userText: "", answer: "continued" })]];

    expect(parseDetailBody("c_1", body)[0].user_text).toBe(
      "[Gemini continuation without visible user prompt]",
    );
  });
});
