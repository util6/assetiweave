export function resolvePrompt(...candidates) {
  for (const c of candidates) {
    if (typeof c === "string" && c.trim().length > 0) return c.trim();
  }
  return "Subagent execution";
}

export function extractToolOutputText(rawOutput) {
  if (rawOutput == null) return "";
  if (typeof rawOutput === "string") return rawOutput;
  if (Array.isArray(rawOutput)) {
    return rawOutput
      .map((item) => {
        if (!item) return "";
        if (typeof item === "string") return item;
        const text = item.text || item.content || item.output || "";
        if (typeof text === "string" && text.trim().startsWith("{")) {
          try {
            const parsed = JSON.parse(text);
            if (parsed.type === "present_files_result") {
              const expl = parsed.explanation || parsed.message || "";
              const files = Array.isArray(parsed.files) ? parsed.files.join("\n") : "";
              return [expl, files].filter(Boolean).join("\n");
            }
          } catch {}
        }
        return typeof text === "string" ? text : JSON.stringify(item);
      })
      .filter(Boolean)
      .join("\n");
  }
  if (typeof rawOutput === "object") {
    if (typeof rawOutput.text === "string") return rawOutput.text;
    if (typeof rawOutput.content === "string") return rawOutput.content;
    return JSON.stringify(rawOutput);
  }
  return String(rawOutput);
}

export function extractReasoningText(entry) {
  if (!entry) return null;
  if (Array.isArray(entry.rawContent)) {
    const texts = entry.rawContent
      .filter((c) => c && (c.type === "reasoning_text" || c.type === "thinking" || c.text))
      .map((c) => c.text || c.thinking || "")
      .filter(Boolean);
    if (texts.length) return texts.join("\n\n");
  }
  if (Array.isArray(entry.content)) {
    const texts = entry.content
      .filter((c) => c && (c.type === "reasoning" || c.type === "thinking" || c.text))
      .map((c) => c.text || c.thinking || "")
      .filter(Boolean);
    if (texts.length) return texts.join("\n\n");
  }
  if (typeof entry.text === "string" && entry.text.trim()) return entry.text.trim();
  return null;
}

export function extractUserContentText(entry) {
  if (!entry) return "";
  if (typeof entry.content === "string") return entry.content;
  if (Array.isArray(entry.content)) {
    return entry.content
      .map((c) => (typeof c === "string" ? c : c?.text || c?.content || ""))
      .join("");
  }
  if (typeof entry.text === "string") return entry.text;
  return "";
}

export function extractUserPrompt(text) {
  if (!text || typeof text !== "string") return "";
  const queryMatch = text.match(/<user_query>([\s\S]*?)<\/user_query>/i);
  if (queryMatch) return queryMatch[1].trim();

  const cleaned = text
    .replace(/<system-reminder[\s\S]*?<\/system-reminder>/gi, "")
    .replace(/<user-context[\s\S]*?<\/user-context>/gi, "")
    .replace(/<command-name>[\s\S]*?<\/command-name>/gi, "")
    .replace(/<local-command-stdout>[\s\S]*?<\/local-command-stdout>/gi, "");
  return cleaned.trim();
}
