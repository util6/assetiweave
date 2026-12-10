import { readFileSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

const root = path.resolve(__dirname, "..");
const manifest = JSON.parse(readFileSync(path.join(root, "manifest.json"), "utf8")) as Record<
  string,
  unknown
>;

function walk(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir)) {
    const full = path.join(dir, entry);
    if (statSync(full).isDirectory()) out.push(...walk(full));
    else if (/\.(ts|html)$/.test(entry)) out.push(full);
  }
  return out;
}

const sources = new Map(
  walk(path.join(root, "src")).map((file) => [
    path.relative(root, file),
    readFileSync(file, "utf8"),
  ]),
);
const backgroundSources = [...sources].filter(([file]) => !file.startsWith("src/popup"));

function offenders(pattern: RegExp, entries = [...sources]): string[] {
  return entries.filter(([, code]) => pattern.test(code)).map(([file]) => file);
}

describe("manifest stays zero-intrusion", () => {
  it("declares no content script", () => {
    expect(manifest.content_scripts).toBeUndefined();
    expect(manifest.web_accessible_resources).toBeUndefined();
  });

  it("requests only alarms, storage and tabs", () => {
    expect(manifest.permissions).toEqual(["alarms", "storage", "tabs"]);
    expect(manifest.optional_permissions).toBeUndefined();
  });

  it("requests only the Gemini origin and the loopback bridge host", () => {
    expect(manifest.host_permissions).toEqual([
      "https://gemini.google.com/*",
      "http://127.0.0.1/*",
    ]);
  });

  it("runs one module service worker plus a popup action", () => {
    expect(manifest.manifest_version).toBe(3);
    expect(manifest.background).toEqual({ service_worker: "background.js", type: "module" });
    expect((manifest.action as Record<string, unknown>).default_popup).toBe("popup.html");
  });
});

describe("sources never touch page globals", () => {
  it("never hijacks fetch or XMLHttpRequest anywhere", () => {
    expect(
      offenders(
        /(window|self|globalThis)\s*\.\s*(fetch|XMLHttpRequest)\s*=|XMLHttpRequest\.prototype|chrome\.scripting|chrome\.debugger/,
      ),
    ).toEqual([]);
  });

  it("never injects DOM or opens tabs from background code", () => {
    const pattern =
      /document\.createElement|document\.body|chrome\.tabs\.create|chrome\.windows\.create|chrome\.notifications/;
    expect(offenders(pattern, backgroundSources)).toEqual([]);
  });
});
